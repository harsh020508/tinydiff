//! Per-repository Push Lock.
//!
//! The lock is a marker inside `<git_dir>` (never the worktree, so `git status`
//! stays clean). While the marker exists, a managed `pre-push` hook blocks
//! agent pushes. A confirmed `P` in the rail does not use a permanent escape
//! hatch: it mints a single-use nonce in `<git_dir>/tinydiff-push-allow`, sets
//! `TINYDIFF_PUSH_TOKEN` only on its own `git push` child, and removes the file
//! through a drop guard whether the push succeeds, fails, or panics.
//!
//! The agent guard is a defense-in-depth rail, not an OS sandbox: it inspects
//! shell commands for `git push` through env assignments, wrappers, nested
//! shells, aliases and `git submodule foreach`. See `SECURITY.md` for the
//! documented limits.
//!
//! A repository with a custom `core.hooksPath` is never modified: the marker
//! still drives the agent guard and the `tinydiff run` PATH shim, and
//! [`HookStatus::CustomHooksPathPreserved`] tells the caller why no hook file
//! was touched.

use std::collections::hash_map::DefaultHasher;
use std::fmt;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Marker file name inside the resolved Git directory.
pub const LOCK_FILE: &str = "tinydiff-push-lock";
/// Short-lived one-time allow file inside the resolved Git directory.
pub const ALLOW_FILE: &str = "tinydiff-push-allow";
/// Environment variable carrying the one-time nonce.
pub const TOKEN_ENV: &str = "TINYDIFF_PUSH_TOKEN";
/// Removed escape hatch: still detected and always rejected.
pub const LEGACY_ENV: &str = "TINYDIFF_ALLOW_PUSH";
/// Start fence of the managed `pre-push` block (v2).
pub const FENCE_START: &str = "# tinydiff:push-lock:v2:start";
/// End fence of the managed `pre-push` block (v2).
pub const FENCE_END: &str = "# tinydiff:push-lock:v2:end";
/// Pre-v2 fences, refreshed away by `tinydiff setup` and lock toggles.
const OLD_FENCE_START: &str = "# tinydiff:push-lock:start";
const OLD_FENCE_END: &str = "# tinydiff:push-lock:end";
/// How long an allow-file nonce stays valid.
pub const TOKEN_TTL_SECS: i64 = 30;
/// Reason shown by the agent guard and the hook when a push is blocked.
pub const BLOCK_REASON: &str =
    "tinydiff: Push Lock is ON — AI push blocked. Press P in the rail to push, or L to unlock.";

const HOOK_BLOCK: &str = r#"# tinydiff:push-lock:v2:start
# Managed by tinydiff: only a fresh one-time token minted by the rail's
# confirmed push may pass. TINYDIFF_ALLOW_PUSH is rejected on purpose.
# Every variable is expanded with `:-` so a hook running under `set -u`
# (for example `#!/bin/sh -eu`) does not fail before the checks run.
if [ -n "${TINYDIFF_ALLOW_PUSH:-}" ]; then
  echo "tinydiff: push blocked by Push Lock (the TINYDIFF_ALLOW_PUSH escape hatch was removed)" >&2
  exit 1
fi
# The allow file lives in the common git directory, so a linked worktree
# reads the same one-time token the rail minted.
tinydiff_git_dir=$(git rev-parse --git-common-dir 2>/dev/null)
[ -n "$tinydiff_git_dir" ] || tinydiff_git_dir=.git
tinydiff_allow="$tinydiff_git_dir/tinydiff-push-allow"
if [ -z "${TINYDIFF_PUSH_TOKEN:-}" ] || [ ! -f "$tinydiff_allow" ]; then
  if command -v tinydiff >/dev/null 2>&1 && tinydiff guard pre-push --agent hook --remote "${1:-}" >/dev/null 2>&1; then
    :
  else
    echo "tinydiff: push blocked by Push Lock (press P in tinydiff, or L to unlock)" >&2
    exit 1
  fi
else
  tinydiff_file_token=$(cut -f1 "$tinydiff_allow" 2>/dev/null)
  tinydiff_file_time=$(cut -f2 "$tinydiff_allow" 2>/dev/null)
  if [ "$tinydiff_file_token" != "$TINYDIFF_PUSH_TOKEN" ]; then
    echo "tinydiff: push blocked by Push Lock (token mismatch; press P in tinydiff)" >&2
    exit 1
  fi
  tinydiff_now=$(date +%s 2>/dev/null || echo 0)
  case "$tinydiff_file_time" in ''|*[!0-9]*) tinydiff_file_time=0 ;; esac
  case "$tinydiff_now" in ''|*[!0-9]*) tinydiff_now=0 ;; esac
  tinydiff_age=$((tinydiff_now - tinydiff_file_time))
  if [ "$tinydiff_now" -eq 0 ] || [ "$tinydiff_age" -lt 0 ] || [ "$tinydiff_age" -ge 30 ]; then
    echo "tinydiff: push blocked by Push Lock (token expired; press P in tinydiff)" >&2
    exit 1
  fi
fi
# tinydiff:push-lock:v2:end
"#;

/// What happened to the `pre-push` hook while applying the lock state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookStatus {
    /// The managed fenced block was installed or refreshed.
    Installed,
    /// The managed fenced block was removed.
    Removed,
    /// `core.hooksPath` is custom: no hook file was touched.
    CustomHooksPathPreserved,
    /// The existing hook is not a POSIX-shell script: it was left untouched.
    UnsupportedHook,
}

/// Failures raised while resolving or editing repository state.
#[derive(Debug)]
pub enum PushLockError {
    /// `git` could not be spawned.
    Spawn(io::Error),
    /// A Git command failed with this one-line reason.
    Git(String),
    /// `start` is not inside a repository.
    NotARepo(PathBuf),
    /// Filesystem error.
    Io(io::Error),
}

impl fmt::Display for PushLockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PushLockError::Spawn(err) => write!(f, "cannot run git: {err}"),
            PushLockError::Git(message) => f.write_str(message),
            PushLockError::NotARepo(path) => {
                write!(f, "not a git repository: {}", path.display())
            }
            PushLockError::Io(err) => write!(f, "io error: {err}"),
        }
    }
}

impl std::error::Error for PushLockError {}

impl From<io::Error> for PushLockError {
    fn from(err: io::Error) -> Self {
        PushLockError::Io(err)
    }
}

fn git_output(root: &Path, args: &[&str]) -> Result<String, PushLockError> {
    let output = crate::gitcmd::command(root)
        .args(args)
        .output()
        .map_err(PushLockError::Spawn)?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let message = stderr
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or("git command failed");
        return Err(PushLockError::Git(message.to_string()));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Resolve `<git_dir>` with Git. In a linked worktree this is the per-worktree
/// directory under `<main>/.git/worktrees/<name>`.
pub fn git_dir(root: &Path) -> Result<PathBuf, PushLockError> {
    let raw = git_output(root, &["rev-parse", "--git-dir"])?;
    if raw.is_empty() {
        return Err(PushLockError::NotARepo(root.to_path_buf()));
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(root.join(path))
    }
}

/// Resolve the *common* git directory: the shared `.git` that every linked
/// worktree of a repository points at.
///
/// Hooks and the lock marker live here, because that is the single directory
/// git reads `pre-push` from and the only place where one lock state can cover
/// every worktree of the repository.
pub fn common_dir(root: &Path) -> Result<PathBuf, PushLockError> {
    let raw = git_output(root, &["rev-parse", "--git-common-dir"])?;
    if raw.is_empty() {
        return Err(PushLockError::NotARepo(root.to_path_buf()));
    }
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(root.join(path))
    }
}

/// Path of the lock marker for `root` (repository-wide, shared by worktrees).
pub fn marker_path(root: &Path) -> Result<PathBuf, PushLockError> {
    Ok(common_dir(root)?.join(LOCK_FILE))
}

/// Path of the short-lived allow file for `root`.
pub fn allow_path(root: &Path) -> Result<PathBuf, PushLockError> {
    Ok(common_dir(root)?.join(ALLOW_FILE))
}

/// `true` when Push Lock is active for this repository.
pub fn is_push_locked(root: &Path) -> bool {
    marker_path(root).is_ok_and(|path| path.is_file())
}

/// `true` when the repository redirects hooks away from `.git/hooks`.
pub fn uses_custom_hooks_path(root: &Path) -> bool {
    custom_hooks_path(root).unwrap_or(false)
}

/// Path of the managed `pre-push` hook, when git would read one at all.
pub fn pre_push_hook_path(root: &Path) -> Option<PathBuf> {
    common_dir(root)
        .ok()
        .map(|dir| dir.join("hooks").join("pre-push"))
}

/// Optional branch/remote scoping for Push Lock (from `config.toml`).
///
/// When both lists are empty, Push Lock applies to every push. When either is
/// non-empty, non-force pushes targeting unprotected branches/remotes are
/// allowed while force-pushes and ambiguous pushes stay blocked.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PushPolicy {
    pub protected_branches: Vec<String>,
    pub protected_remotes: Vec<String>,
}

impl PushPolicy {
    pub fn from_config(config: &crate::config::Config) -> Self {
        PushPolicy {
            protected_branches: config.protected_branches.clone(),
            protected_remotes: config.protected_remotes.clone(),
        }
    }

    pub fn is_unscoped(&self) -> bool {
        self.protected_branches.is_empty() && self.protected_remotes.is_empty()
    }

    pub fn blocks_target(&self, remote: Option<&str>, branch: Option<&str>) -> bool {
        if self.is_unscoped() {
            return true;
        }
        let remote_matches = if self.protected_remotes.is_empty() {
            true
        } else {
            remote.is_none_or(|r| {
                self.protected_remotes
                    .iter()
                    .any(|pat| crate::config::glob_match(pat, r))
            })
        };
        let branch_matches = if self.protected_branches.is_empty() {
            true
        } else {
            branch.is_none_or(|b| {
                self.protected_branches
                    .iter()
                    .any(|pat| crate::config::glob_match(pat, b))
            })
        };
        remote_matches && branch_matches
    }
}

/// The guard `--command`/argv entry point: returns a block reason when `args`
/// would perform a protected push while the lock is on.
pub fn guard_argv_reason(root: &Path, args: &[String]) -> Option<String> {
    guard_argv_reason_with_policy(root, args, &PushPolicy::default())
}

/// Branch-aware variant of [`guard_argv_reason`].
pub fn guard_argv_reason_with_policy(
    root: &Path,
    args: &[String],
    policy: &PushPolicy,
) -> Option<String> {
    if !is_push_locked(root) {
        return None;
    }
    if args
        .iter()
        .any(|arg| arg.contains(LEGACY_ENV) || arg.contains(TOKEN_ENV))
    {
        return Some(format!(
            "{BLOCK_REASON} (token or legacy env tampering is blocked)"
        ));
    }
    if token_allows(root) {
        return None;
    }
    // The `git` shim passes the arguments it received, without the program
    // name (it *is* `git`); a caller may also include a leading `git`.
    let first = args.first()?;
    let rest = if is_git_word(first) { &args[1..] } else { args };
    let aliases = git_aliases(root);
    if !git_args_push(rest, &aliases) {
        return None;
    }
    if push_args_blocked_by_policy(root, rest, &aliases, policy) {
        Some(BLOCK_REASON.to_string())
    } else {
        None
    }
}

/// `true` when an existing `pre-push` hook is not a shell script tinydiff may
/// edit (Python, Node, Ruby, ...), so Push Lock cannot add its layer there.
pub fn has_unsupported_hook(root: &Path) -> bool {
    let Some(hook) = pre_push_hook_path(root) else {
        return false;
    };
    let Ok(text) = fs::read_to_string(hook) else {
        return false;
    };
    !text.trim().is_empty() && !is_sh_hook(&text)
}

fn custom_hooks_path(root: &Path) -> Result<bool, PushLockError> {
    match git_output(root, &["config", "--get", "core.hooksPath"]) {
        Ok(value) => Ok(!value.trim().is_empty()),
        Err(PushLockError::Git(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

fn set_executable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn set_private(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

fn after_fence(text: &str, end: usize) -> usize {
    let rest = &text[end..];
    if rest.starts_with("\r\n") {
        end + 2
    } else if rest.starts_with('\n') {
        end + 1
    } else {
        end
    }
}

fn strip_block(text: &str, start_marker: &str, end_marker: &str) -> String {
    let Some(start) = text.find(start_marker) else {
        return text.to_string();
    };
    let Some(end) = text.find(end_marker) else {
        return text.to_string();
    };
    let end = after_fence(text, end + end_marker.len());
    format!("{}{}", &text[..start], &text[end..])
}

/// Interpreter named by a `#!` line, with `env` indirection resolved.
///
/// `None` means the file has no shebang (POSIX shells read those as `sh`).
fn shebang_program(first: &str) -> Option<String> {
    let body = first.strip_prefix("#!")?;
    let mut words = body.split_whitespace();
    let mut name = Path::new(words.next()?)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())?;
    if name == "env" {
        // `#!/usr/bin/env -S bash -eu` and `#!/usr/bin/env FOO=1 node`.
        let target = words.find(|word| !word.starts_with('-') && !word.contains('='))?;
        name = Path::new(target)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())?;
    }
    Some(name)
}

fn is_sh_hook(text: &str) -> bool {
    let Some(first) = text.lines().next() else {
        return true;
    };
    match shebang_program(first) {
        // No shebang: git runs it through `sh`, so appending shell is safe.
        None => true,
        Some(name) => matches!(name.as_str(), "sh" | "bash" | "dash" | "zsh" | "ksh"),
    }
}

/// Insert (or refresh) the managed block.
///
/// Returns `None` when the existing hook runs under a non-shell interpreter:
/// injecting shell code under a Python shebang would break every push, so the
/// file is left byte-for-byte untouched and the caller reports
/// [`HookStatus::UnsupportedHook`] instead.
fn with_block(text: &str) -> Option<String> {
    // Refresh away every older managed block before inserting the current one.
    let cleaned = strip_block(
        &strip_block(text, OLD_FENCE_START, OLD_FENCE_END),
        FENCE_START,
        FENCE_END,
    );
    if !cleaned.trim().is_empty() && !is_sh_hook(&cleaned) {
        return None;
    }
    let first = cleaned.lines().next();
    if let Some(shebang) = first.filter(|line| line.starts_with("#!")) {
        let rest_start = if cleaned[shebang.len()..].starts_with("\r\n") {
            shebang.len() + 2
        } else if cleaned[shebang.len()..].starts_with('\n') {
            shebang.len() + 1
        } else {
            cleaned.len()
        };
        let rest = &cleaned[rest_start..];
        Some(format!("{shebang}\n{HOOK_BLOCK}{rest}"))
    } else if cleaned.trim().is_empty() {
        Some(format!("#!/bin/sh\n{HOOK_BLOCK}"))
    } else {
        Some(format!("#!/bin/sh\n{HOOK_BLOCK}{cleaned}"))
    }
}

fn without_block(text: &str) -> String {
    strip_block(
        &strip_block(text, OLD_FENCE_START, OLD_FENCE_END),
        FENCE_START,
        FENCE_END,
    )
}

fn only_shebang(text: &str) -> bool {
    let mut lines = text
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .peekable();
    match lines.peek() {
        None => true,
        Some(first) if first.starts_with("#!") => {
            let shell = is_sh_hook(first);
            lines.next();
            shell && lines.next().is_none()
        }
        Some(_) => false,
    }
}

fn install_hook(root: &Path, common: &Path, locked: bool) -> Result<HookStatus, PushLockError> {
    if custom_hooks_path(root)? {
        return Ok(HookStatus::CustomHooksPathPreserved);
    }
    // Hooks live in the common directory: git never reads a per-worktree
    // `<git_dir>/hooks/pre-push` for a linked worktree.
    let hooks_dir = common.join("hooks");
    fs::create_dir_all(&hooks_dir)?;
    let hook = hooks_dir.join("pre-push");
    if !locked {
        if let Ok(text) = fs::read_to_string(&hook) {
            let stripped = without_block(&text);
            if stripped == text {
                return Ok(HookStatus::Removed);
            }
            if only_shebang(&stripped) {
                // Never leave an empty hook behind after unlocking.
                fs::remove_file(&hook)?;
                return Ok(HookStatus::Removed);
            }
            fs::write(&hook, stripped)?;
            let _ = set_executable(&hook);
        }
        return Ok(HookStatus::Removed);
    }
    let existing = fs::read_to_string(&hook).unwrap_or_default();
    let Some(updated) = with_block(&existing) else {
        return Ok(HookStatus::UnsupportedHook);
    };
    if updated != existing {
        fs::write(&hook, updated)?;
        set_executable(&hook)?;
    }
    Ok(HookStatus::Installed)
}

/// Set (or clear) the lock marker and manage the `pre-push` hook.
pub fn set_push_lock(root: &Path, locked: bool) -> Result<HookStatus, PushLockError> {
    let common = common_dir(root)?;
    let marker = common.join(LOCK_FILE);
    if locked {
        if !marker.exists() {
            fs::write(&marker, b"1\n")?;
        }
    } else if marker.exists() {
        fs::remove_file(&marker)?;
        let allow = common.join(ALLOW_FILE);
        if allow.exists() {
            let _ = fs::remove_file(&allow);
        }
    }
    install_hook(root, &common, locked)
}

/// Flip the lock state and return `(is_locked, hook_status)`.
pub fn toggle_push_lock(root: &Path) -> Result<(bool, HookStatus), PushLockError> {
    let next = !is_push_locked(root);
    let status = set_push_lock(root, next)?;
    Ok((next, status))
}

/// Strip the fenced hook block and clear the marker (`tinydiff uninstall`).
pub fn uninstall(root: &Path) -> Result<HookStatus, PushLockError> {
    set_push_lock(root, false)
}

// ---------------------------------------------------------------------------
// One-time push token

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(0);

fn nonce() -> String {
    // `RandomState` is seeded from the OS per process, so a token is not
    // predictable from the clock and pid on platforms without /dev/urandom
    // (Windows in particular).
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    let mut hasher = DefaultHasher::new();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    nanos.hash(&mut hasher);
    std::process::id().hash(&mut hasher);
    TOKEN_SEQ.fetch_add(1, Ordering::Relaxed).hash(&mut hasher);
    let stack = 0u8;
    (&stack as *const u8).hash(&mut hasher);
    if let Ok(mut file) = fs::File::open("/dev/urandom") {
        let mut bytes = [0u8; 16];
        if file.read_exact(&mut bytes).is_ok() {
            bytes.hash(&mut hasher);
        }
    }
    let salt = RandomState::new().build_hasher().finish();
    let low = hasher.finish() ^ salt;
    let high = salt.rotate_left(31) ^ (nanos as u64).rotate_left(7) ^ u64::from(std::process::id());
    format!("{low:016x}{high:016x}")
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// RAII handle that removes the allow file on drop (success, failure, panic).
#[derive(Debug)]
pub struct PushToken {
    path: PathBuf,
    nonce: String,
}

impl PushToken {
    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PushToken {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn read_allow(path: &Path) -> Option<(String, i64)> {
    let text = fs::read_to_string(path).ok()?;
    let line = text.lines().next()?;
    let mut fields = line.split_whitespace();
    let nonce = fields.next()?.to_string();
    let stamp = fields.next()?.parse::<i64>().ok()?;
    Some((nonce, stamp))
}

fn allow_is_fresh(path: &Path, candidate: &str) -> bool {
    let Some((nonce, stamp)) = read_allow(path) else {
        return false;
    };
    let age = now_secs() - stamp;
    nonce == candidate && (0..TOKEN_TTL_SECS).contains(&age)
}

/// Mint a one-time token when the repository is locked; `None` when unlocked.
///
/// The returned guard owns the allow file and deletes it on drop.
pub fn begin_owned_push(root: &Path) -> Result<Option<PushToken>, PushLockError> {
    if !is_push_locked(root) {
        return Ok(None);
    }
    let path = allow_path(root)?;
    let nonce = nonce();
    let payload = format!("{nonce}\t{}\n", now_secs());
    fs::write(&path, payload)?;
    set_private(&path)?;
    Ok(Some(PushToken { path, nonce }))
}

/// Whether the process environment carries a fresh, matching token.
fn token_allows(root: &Path) -> bool {
    let Some(candidate) = std::env::var_os(TOKEN_ENV) else {
        return false;
    };
    let candidate = candidate.to_string_lossy();
    match allow_path(root) {
        Ok(path) => allow_is_fresh(&path, &candidate),
        Err(_) => false,
    }
}

// ---------------------------------------------------------------------------
// Command inspection

/// One shell token, with command separators kept as boundaries.
#[derive(Clone, Debug, PartialEq, Eq)]
enum CommandToken {
    Word(String),
    Separator,
}

/// Split a shell command on whitespace and operators, ignoring quoted text.
fn command_tokens(command: &str) -> Vec<CommandToken> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    // A backslash-newline is a line continuation: the shell deletes both
    // bytes, so `git \`+newline+`push` is the command `git push`. Dropping them
    // here keeps the two words adjacent instead of splitting the segment.
    let mut chars = command.chars().peekable();
    let flush = |tokens: &mut Vec<CommandToken>, current: &mut String| {
        if !current.is_empty() {
            tokens.push(CommandToken::Word(std::mem::take(current)));
        }
    };
    while let Some(ch) = chars.next() {
        if escaped {
            if ch == '\n' {
                escaped = false;
                continue;
            }
            if ch == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
                escaped = false;
                continue;
            }
            current.push(ch);
            escaped = false;
            continue;
        }
        if ch == '\\' && quote != Some('\'') {
            escaped = true;
            continue;
        }
        if let Some(mark) = quote {
            if ch == mark {
                quote = None;
            } else {
                current.push(ch);
            }
            continue;
        }
        match ch {
            '\'' | '"' => quote = Some(ch),
            ' ' | '\t' => flush(&mut tokens, &mut current),
            '\n' | ';' | '|' | '&' | '(' | ')' => {
                flush(&mut tokens, &mut current);
                tokens.push(CommandToken::Separator);
            }
            _ => current.push(ch),
        }
    }
    flush(&mut tokens, &mut current);
    tokens
}

fn segments(command: &str) -> Vec<Vec<String>> {
    let mut out = Vec::new();
    let mut current = Vec::new();
    for token in command_tokens(command) {
        match token {
            CommandToken::Separator => {
                if !current.is_empty() {
                    out.push(std::mem::take(&mut current));
                }
            }
            CommandToken::Word(word) => current.push(word),
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

fn basename(word: &str) -> &str {
    word.rsplit(['/', '\\']).next().unwrap_or(word)
}

fn is_git_word(word: &str) -> bool {
    basename(word).eq_ignore_ascii_case("git")
        || basename(word).eq_ignore_ascii_case("git.exe")
        || basename(word).eq_ignore_ascii_case("git.cmd")
}

fn is_env_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    if name.is_empty() {
        return false;
    }
    let mut chars = name.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

/// Wrapper flags that consume the following token.
fn wrapper_value_flag(word: &str) -> bool {
    matches!(
        word,
        "-u" | "-g"
            | "-p"
            | "-C"
            | "-h"
            | "-U"
            | "-r"
            | "-t"
            | "-T"
            | "-n"
            | "-I"
            | "-L"
            | "-s"
            | "-P"
            | "-E"
            | "-d"
            | "-a"
            | "-o"
            | "-f"
            | "--user"
            | "--group"
            | "--prompt"
            | "--chdir"
            | "--close-from"
            | "--host"
            | "--role"
            | "--type"
            | "--command-timeout"
            | "--unset"
            | "--max-args"
            | "--max-lines"
            | "--max-chars"
            | "--max-procs"
            | "--delimiter"
            | "--arg-file"
            | "--eof"
            | "--replace"
    )
}

fn is_wrapper(word: &str) -> bool {
    matches!(
        basename(word),
        "env"
            | "command"
            | "sudo"
            | "doas"
            | "time"
            | "nice"
            | "nohup"
            | "exec"
            | "builtin"
            | "xargs"
            | "env.exe"
            | "sudo.exe"
            | "xargs.exe"
    )
}

/// Strip leading env assignments and wrapper commands, recursively.
fn strip_wrappers(mut words: &[String]) -> Vec<String> {
    loop {
        while words.first().is_some_and(|word| is_env_assignment(word)) {
            words = &words[1..];
        }
        let Some(first) = words.first() else {
            return Vec::new();
        };
        if !is_wrapper(first) {
            return words.to_vec();
        }
        let mut placeholder = false;
        let mut cursor = 1;
        // `env -i FOO=bar cmd`, `sudo -u root cmd`, `xargs -n 1 cmd`, ...
        while cursor < words.len() {
            let word = &words[cursor];
            if word == "--" {
                cursor += 1;
                break;
            }
            if is_env_assignment(word) {
                cursor += 1;
                continue;
            }
            if word.starts_with('-') {
                // `xargs -I{} git {} origin` runs `git <line> origin`, so the
                // `{}` that follows the wrapper's command must not look like a
                // git subcommand.
                if word == "-I{}" || word == "--replace={}" {
                    placeholder = true;
                }
                if wrapper_value_flag(word) {
                    cursor += 2;
                } else {
                    cursor += 1;
                }
                continue;
            }
            break;
        }
        if cursor >= words.len() {
            return Vec::new();
        }
        words = &words[cursor..];
        if placeholder {
            // The line `xargs` substitutes is unknowable, so a `{}` in the
            // command position is treated like a shell expansion (`$var`).
            let mut owned = words.to_vec();
            for word in owned.iter_mut().skip(1) {
                if word == "{}" {
                    *word = "$xargs".to_string();
                }
            }
            return owned;
        }
    }
}

fn shell_payload(words: &[String]) -> Option<String> {
    let shell = basename(&words[0]).to_ascii_lowercase();
    let shell = shell.strip_suffix(".exe").unwrap_or(&shell);
    match shell {
        "sh" | "bash" | "zsh" | "dash" | "fish" | "ksh" => {
            let mut cursor = 1;
            while cursor < words.len() {
                let word = &words[cursor];
                if word == "-c" || (word.starts_with('-') && word.contains('c') && word.len() > 1) {
                    if word == "-c" {
                        return words.get(cursor + 1).cloned();
                    }
                    // `bash -lc "..."`: the payload follows.
                    if let Some(next) = words.get(cursor + 1) {
                        return Some(next.clone());
                    }
                }
                cursor += 1;
            }
            None
        }
        "pwsh" | "powershell" => {
            for (index, word) in words.iter().enumerate().skip(1) {
                let lower = word.to_ascii_lowercase();
                if lower == "-command" || lower == "-c" || lower == "/command" || lower == "/c" {
                    return words.get(index + 1).cloned();
                }
            }
            None
        }
        "cmd" => {
            for (index, word) in words.iter().enumerate().skip(1) {
                let lower = word.to_ascii_lowercase();
                if lower == "/c" || lower == "/k" {
                    return words.get(index + 1).cloned();
                }
            }
            None
        }
        _ => None,
    }
}

fn is_shell(word: &str) -> bool {
    matches!(
        basename(word).to_ascii_lowercase().as_str(),
        "sh" | "bash"
            | "zsh"
            | "dash"
            | "fish"
            | "ksh"
            | "sh.exe"
            | "bash.exe"
            | "zsh.exe"
            | "pwsh"
            | "pwsh.exe"
            | "powershell"
            | "powershell.exe"
            | "cmd"
            | "cmd.exe"
    )
}

fn alias_push(expansion: &str) -> bool {
    let trimmed = expansion.trim();
    let body = trimmed.strip_prefix('!').unwrap_or(trimmed);
    let words: Vec<String> = body.split_whitespace().map(str::to_string).collect();
    let stripped = strip_wrappers(&words);
    if stripped.first().is_some_and(|word| is_git_word(word)) {
        return git_args_push(&stripped[1..], &[]);
    }
    stripped.first().is_some_and(|word| {
        basename(word).eq_ignore_ascii_case("push")
            || basename(word).eq_ignore_ascii_case("push.exe")
    })
}

/// Parse `alias.<name>=<expansion>` from a `git -c` argument.
fn inline_alias(spec: &str) -> Option<(String, String)> {
    let (name, expansion) = spec.strip_prefix("alias.")?.split_once('=')?;
    if name.is_empty() || expansion.is_empty() {
        return None;
    }
    Some((name.to_string(), expansion.to_string()))
}

/// Git's builtin subcommands.
///
/// A path with a space arrives split on that space, so the words after the
/// first one sit exactly where the subcommand belongs. The first word from
/// this list is where the real subcommand starts: everything before it is
/// path residue, and a `push` after it is an argument (`git tag push`), not a
/// verb.
const GIT_SUBCOMMANDS: &[&str] = &[
    "add",
    "am",
    "annotate",
    "apply",
    "archive",
    "bisect",
    "blame",
    "branch",
    "bugreport",
    "bundle",
    "cat-file",
    "check-attr",
    "check-ignore",
    "check-mailmap",
    "check-ref-format",
    "checkout",
    "cherry",
    "cherry-pick",
    "citool",
    "clean",
    "clone",
    "column",
    "commit",
    "commit-graph",
    "commit-tree",
    "config",
    "count-objects",
    "credential",
    "daemon",
    "describe",
    "diagnose",
    "diff",
    "diff-files",
    "diff-index",
    "diff-tree",
    "difftool",
    "fast-export",
    "fast-import",
    "fetch",
    "filter-branch",
    "fmt-merge-msg",
    "for-each-ref",
    "for-each-repo",
    "format-patch",
    "fsck",
    "gc",
    "get-tar-commit-id",
    "grep",
    "gui",
    "hash-object",
    "help",
    "hook",
    "http-backend",
    "http-fetch",
    "index-pack",
    "init",
    "instaweb",
    "interpret-trailers",
    "log",
    "ls-files",
    "ls-remote",
    "ls-tree",
    "maintenance",
    "merge",
    "merge-base",
    "merge-file",
    "merge-index",
    "merge-one-file",
    "merge-tree",
    "mergetool",
    "mktag",
    "mktree",
    "multi-pack-index",
    "mv",
    "name-rev",
    "notes",
    "pack-objects",
    "pack-redundant",
    "pack-refs",
    "patch-id",
    "prune",
    "prune-packed",
    "pull",
    "range-diff",
    "read-tree",
    "rebase",
    "receive-pack",
    "reflog",
    "remote",
    "repack",
    "replace",
    "request-pull",
    "rerere",
    "reset",
    "restore",
    "rev-list",
    "rev-parse",
    "revert",
    "rm",
    "shortlog",
    "show",
    "show-branch",
    "show-index",
    "show-ref",
    "sparse-checkout",
    "stash",
    "status",
    "stripspace",
    "submodule",
    "switch",
    "symbolic-ref",
    "tag",
    "unpack-file",
    "unpack-objects",
    "update-index",
    "update-ref",
    "update-server-info",
    "upload-archive",
    "upload-pack",
    "var",
    "verify-commit",
    "verify-pack",
    "verify-tag",
    "version",
    "whatchanged",
    "worktree",
    "write-tree",
];

/// Path-valued global flags that also take the path attached to the flag:
/// `--git-dir=<path>`, `--work-tree=<path>` and `-C<path>`.
fn path_flag_prefix(word: &str) -> bool {
    if word.starts_with("-C") && word.len() > 2 {
        return true;
    }
    [
        "--git-dir=",
        "--work-tree=",
        "--exec-path=",
        "--namespace=",
        "--config-env=",
        "--super-prefix=",
    ]
    .iter()
    .any(|prefix| word.starts_with(prefix))
}

fn git_args_push(args: &[String], aliases: &[(String, String)]) -> bool {
    // `git -c alias.p=push p` declares an alias for one invocation only.
    let mut aliases = aliases.to_vec();
    let mut cursor = 0;
    // A path-valued flag can swallow only the first word of a path containing
    // a space, so the rest of the path lands where the subcommand should be.
    let mut path_flag_seen = false;
    while cursor < args.len() {
        let word = &args[cursor];
        match word.as_str() {
            // Global options that consume the following token.
            "-c" => {
                if let Some(pair) = args.get(cursor + 1).and_then(|spec| inline_alias(spec)) {
                    aliases.push(pair);
                }
                cursor += 2;
            }
            "-C" | "--git-dir" | "--work-tree" | "--exec-path" | "--namespace" | "--config-env"
            | "--super-prefix" => {
                path_flag_seen = true;
                cursor += 2;
            }
            // `git --git-dir=/tmp/my\ repo push` splits the same way as
            // `-C` and used to skip the residue check entirely.
            _ if path_flag_prefix(word) => {
                path_flag_seen = true;
                cursor += 1;
            }
            "--no-pager" | "--no-optional-locks" | "--paginate" => cursor += 1,
            // `git -C dir ${IFS}push` (and an `xargs` line standing where the
            // subcommand belongs) is whitespace or an unknowable expansion:
            // the next word is the real verb, so keep walking.
            _ if word == "$IFS" || word == "${IFS}" || word == "{}" => cursor += 1,
            _ if word.starts_with('-') => cursor += 1,
            // `send-pack`/`http-push` reach the same remote without running
            // `pre-push`, so the managed hook would never see them.
            "send-pack" | "http-push" => return true,
            "push" => return true,
            // `x=push; git $x`: the expansion result is unknowable here, so a
            // `$` in the subcommand position is blocked while the lock is on.
            word if word.starts_with('$') => return true,
            "submodule" => {
                if args.get(cursor + 1).is_some_and(|next| next == "foreach") {
                    let rest = &args[cursor + 2..];
                    if rest.iter().any(|word| word == "push")
                        || rest
                            .iter()
                            .any(|word| aliases.iter().any(|(name, _)| word == name))
                    {
                        return true;
                    }
                    if let Some(git_index) = rest.iter().position(|word| is_git_word(word)) {
                        if git_args_push(&rest[git_index + 1..], &aliases) {
                            return true;
                        }
                    }
                    return false;
                }
                return false;
            }
            name => {
                if let Some((_, expansion)) = aliases.iter().find(|(alias, _)| alias == name) {
                    if alias_push(expansion) {
                        return true;
                    }
                }
                // `git -C /tmp/my repo dir push` arrives as a flattened
                // command string, so the path splits on its spaces and every
                // word but the first sits where the subcommand belongs. Keep
                // walking the residue until a real subcommand appears; a push
                // verb standing there means the path was truncated.
                if path_flag_seen && !GIT_SUBCOMMANDS.contains(&name) {
                    cursor += 1;
                    continue;
                }
                return false;
            }
        }
    }
    false
}

fn segment_pushes(words: &[String], aliases: &[(String, String)]) -> bool {
    let words = strip_wrappers(words);
    let Some(first) = words.first() else {
        return false;
    };
    // `g=git; $g push` and `$(echo git) push`: the command word comes from an
    // expansion, so a following push verb is treated as a push.
    if (first.starts_with('$') || first.contains("$(") || first.contains('$'))
        && words[1..].iter().any(|word| {
            let name = basename(word);
            name.eq_ignore_ascii_case("push")
                || name.eq_ignore_ascii_case("push.exe")
                || name == "send-pack"
                || name == "http-push"
        })
    {
        return true;
    }
    if is_git_word(first) {
        return git_args_push(&words[1..], aliases);
    }
    if basename(first).eq_ignore_ascii_case("eval") {
        return contains_push_full(&words[1..].join(" "), aliases);
    }
    if is_shell(first) {
        if let Some(payload) = shell_payload(&words) {
            return contains_push_full(&payload, aliases);
        }
    }
    false
}

/// Rewrite the shell's own separators so the tokenizer sees the real words.
///
/// `$IFS` is whitespace at runtime, so `git${IFS}push` would run `git push`.
/// Splitting on it is the conservative reading (the lock should block).
fn normalize_ifs(command: &str) -> String {
    let mut out = command.to_string();
    for shape in ["${IFS}", "$IFS", "${IFS//}", "${IFS%}"] {
        if out.contains(shape) {
            out = out.replace(shape, " ");
        }
    }
    out
}

/// Substitute `name=value` assignments back into later `$name` uses.
///
/// `g=git; p=push; $g $p` runs `git push`, and reading the literal text alone
/// misses it. Only simple alphanumeric values are substituted; anything with
/// whitespace or an expansion is left for the conservative rules below.
fn expand_assignments(command: &str) -> String {
    let mut assignments: Vec<(String, String)> = Vec::new();
    for word in command.split(|ch: char| ch.is_whitespace() || matches!(ch, ';' | '&' | '|')) {
        let Some((name, value)) = word.split_once('=') else {
            continue;
        };
        if !is_env_assignment(word) || name.is_empty() {
            continue;
        }
        let value = value.trim_matches(|ch| ch == '"' || ch == '\'');
        if value.is_empty()
            || value.contains('$')
            || value.contains('/')
            || !value
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | ':' | '+'))
        {
            continue;
        }
        assignments.retain(|(existing, _)| existing != name);
        assignments.push((name.to_string(), value.to_string()));
    }
    if assignments.is_empty() {
        return command.to_string();
    }
    // Longest names first so `$GIT_DIR` is not half-replaced by `$GIT`.
    assignments.sort_by_key(|assignment| std::cmp::Reverse(assignment.0.len()));
    let mut out = String::with_capacity(command.len());
    let mut rest = command;
    'scan: while let Some(index) = rest.find('$') {
        out.push_str(&rest[..index]);
        let after = &rest[index + 1..];
        for (name, value) in &assignments {
            for candidate in [format!("{{{name}}}"), name.clone()] {
                if after.starts_with(&candidate) {
                    let tail = &after[candidate.len()..];
                    let boundary = tail
                        .chars()
                        .next()
                        .is_none_or(|ch| !ch.is_ascii_alphanumeric() && ch != '_');
                    if boundary {
                        out.push_str(value);
                        rest = tail;
                        continue 'scan;
                    }
                }
            }
        }
        out.push('$');
        rest = after;
    }
    out.push_str(rest);
    out
}

/// Conservative raw scan: `git` (optionally `.exe`) followed by global flags
/// and `push`, even inside quotes. Catches `python -c "os.system('git push')"`.
fn raw_push_scan(command: &str) -> bool {
    let lower = command.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut index = 0;
    while let Some(found) = lower[index..].find("git") {
        let start = index + found;
        let before_ok =
            start == 0 || !bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'_';
        let mut end = start + 3;
        if lower[end..].starts_with(".exe") || lower[end..].starts_with(".cmd") {
            end += 4;
        }
        let after_ok = end >= bytes.len() || !bytes[end].is_ascii_alphanumeric();
        if before_ok && after_ok {
            let mut rest = lower[end..].trim_start();
            loop {
                if !rest.starts_with('-') {
                    break;
                }
                let token_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let token = &rest[..token_end];
                let consumes = matches!(
                    token,
                    "-c" | "-C"
                        | "--git-dir"
                        | "--work-tree"
                        | "--exec-path"
                        | "--namespace"
                        | "--config-env"
                        | "--super-prefix"
                );
                rest = rest[token_end..].trim_start();
                if consumes {
                    let value_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                    rest = rest[value_end..].trim_start();
                }
            }
            // A backslash, backtick or closing paren ends the word too:
            // `python -c "os.system(\"git push\")"` escapes its quotes, and
            // `$(git push)` wraps the verb.
            let word_end = rest
                .find(|ch: char| {
                    ch.is_whitespace()
                        || matches!(ch, '"' | '\'' | ';' | '|' | '&' | '\\' | '`' | ')')
                })
                .unwrap_or(rest.len());
            if &rest[..word_end] == "push" {
                return true;
            }
        }
        index = start + 3;
        if index >= lower.len() {
            break;
        }
    }
    false
}

fn contains_push_full(command: &str, aliases: &[(String, String)]) -> bool {
    let command = expand_assignments(&normalize_ifs(command));
    // `git$IFS` is `git ` once the shell expands it: split anywhere, even
    // without a literal space before the expansion.
    let spaced = command.replace("$IFS", " ").replace("${IFS}", " ");
    let command = spaced.as_str();
    if raw_push_scan(command) {
        return true;
    }
    // Command substitution can hide the program name (`$(echo git) push`), and
    // a remaining `$` next to a push verb means an expansion the guard cannot
    // evaluate (`git$X push`, `$g push`).
    let lower = command.to_ascii_lowercase();
    if (command.contains("$(") || command.contains('$')) && lower.contains("push") {
        return true;
    }
    segments(command)
        .iter()
        .any(|words| segment_pushes(words, aliases))
}

/// Whether `command` contains `git push` through common evasion shapes.
///
/// Covers env assignments, wrappers, nested shells, `eval`, aliases and
/// `git submodule foreach`. Deliberately conservative: quoted text such as
/// `echo "git push"` is treated as a push.
pub fn contains_push_command(command: &str) -> bool {
    contains_push_full(command, &[])
}

/// Read the repository's configured git aliases (`alias.<name>`).
pub fn git_aliases(root: &Path) -> Vec<(String, String)> {
    let Ok(output) = crate::gitcmd::command(root)
        .args(["config", "--get-regexp", "^alias\\."])
        .output()
    else {
        return Vec::new();
    };
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .filter_map(|line| {
            let (key, value) = line.split_once(' ')?;
            Some((
                key.trim_start_matches("alias.").to_string(),
                value.to_string(),
            ))
        })
        .collect()
}

/// Block reason when this repository is locked and `command` pushes.
pub fn guard_reason(root: &Path, command: &str) -> Option<String> {
    guard_reason_with_policy(root, command, &PushPolicy::default())
}

/// Branch-aware variant of [`guard_reason`].
pub fn guard_reason_with_policy(root: &Path, command: &str, policy: &PushPolicy) -> Option<String> {
    if !is_push_locked(root) {
        return None;
    }
    if command.contains(LEGACY_ENV) || command.contains(TOKEN_ENV) {
        return Some(format!(
            "{BLOCK_REASON} (token or legacy env tampering is blocked)"
        ));
    }
    if token_allows(root) {
        return None;
    }
    let aliases = git_aliases(root);
    if !contains_push_full(command, &aliases) {
        return None;
    }
    if policy.is_unscoped() || command_blocked_by_policy(root, command, &aliases, policy) {
        Some(BLOCK_REASON.to_string())
    } else {
        None
    }
}

/// `pre-push` hook guard: inspect `<local_ref> <local_sha> <remote_ref> <remote_sha>`
/// lines from Git's stdin against `policy`.
pub fn guard_pre_push_hook(
    root: &Path,
    remote: Option<&str>,
    stdin: &str,
    policy: &PushPolicy,
) -> Option<String> {
    if !is_push_locked(root) || token_allows(root) {
        return None;
    }
    if policy.is_unscoped() {
        return Some(BLOCK_REASON.to_string());
    }
    let remote = remote.map(str::trim).filter(|s| !s.is_empty());
    let mut saw_ref = false;
    for line in stdin.lines().map(str::trim).filter(|l| !l.is_empty()) {
        saw_ref = true;
        let mut fields = line.split_whitespace();
        let _local_ref = fields.next();
        let _local_sha = fields.next();
        let remote_ref = fields.next();
        let branch = remote_ref.map(|r| r.strip_prefix("refs/heads/").unwrap_or(r));
        if policy.blocks_target(remote, branch) {
            return Some(BLOCK_REASON.to_string());
        }
    }
    if !saw_ref && policy.blocks_target(remote, None) {
        return Some(BLOCK_REASON.to_string());
    }
    None
}

fn current_branch_name(root: &Path) -> Option<String> {
    let branch = git_output(root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok()?;
    if branch.is_empty() || branch == "HEAD" {
        None
    } else {
        Some(branch)
    }
}

fn default_remote_for_branch(root: &Path, branch: Option<&str>) -> Option<String> {
    if let Some(branch) = branch {
        if let Ok(remote) = git_output(
            root,
            &["config", "--get", &format!("branch.{branch}.remote")],
        ) {
            if !remote.is_empty() {
                return Some(remote);
            }
        }
    }
    Some("origin".to_string())
}

fn push_args_blocked_by_policy(
    root: &Path,
    args: &[String],
    aliases: &[(String, String)],
    policy: &PushPolicy,
) -> bool {
    if policy.is_unscoped() {
        return true;
    }
    let mut effective_root = root.to_path_buf();
    let mut cursor = 0usize;
    let mut push_index: Option<usize> = None;

    while cursor < args.len() {
        let word = &args[cursor];
        match word.as_str() {
            "-C" => {
                if let Some(dir) = args.get(cursor + 1) {
                    let p = PathBuf::from(dir);
                    effective_root = if p.is_absolute() {
                        p
                    } else {
                        effective_root.join(p)
                    };
                }
                cursor += 2;
            }
            w if w.starts_with("-C") && w.len() > 2 => {
                let p = PathBuf::from(&w[2..]);
                effective_root = if p.is_absolute() {
                    p
                } else {
                    effective_root.join(p)
                };
                cursor += 1;
            }
            "-c" | "--git-dir" | "--work-tree" | "--exec-path" | "--namespace" | "--config-env"
            | "--super-prefix" => {
                cursor += 2;
            }
            w if path_flag_prefix(w) => cursor += 1,
            "--no-pager" | "--no-optional-locks" | "--paginate" => cursor += 1,
            w if w.starts_with('-') => cursor += 1,
            "push" => {
                push_index = Some(cursor);
                break;
            }
            "send-pack" | "http-push" | "submodule" => return true,
            name => {
                if aliases.iter().any(|(alias, _)| alias == name) {
                    return true;
                }
                return true;
            }
        }
    }

    let Some(start) = push_index else {
        return true;
    };
    let push_args = &args[start + 1..];
    let mut end_of_opts = false;
    let mut remote_opt: Option<String> = None;
    let mut positionals: Vec<&str> = Vec::new();
    let mut i = 0usize;
    while i < push_args.len() {
        let arg = push_args[i].as_str();
        if !end_of_opts {
            if arg == "--" {
                end_of_opts = true;
                i += 1;
                continue;
            }
            if arg == "--force"
                || arg == "-f"
                || arg == "--force-with-lease"
                || arg.starts_with("--force-with-lease=")
                || arg == "--force-if-includes"
                || (arg.starts_with('-') && !arg.starts_with("--") && arg.contains('f'))
            {
                return true;
            }
            if matches!(arg, "--all" | "--mirror" | "--tags" | "--delete" | "-d") {
                return true;
            }
            if let Some(repo) = arg.strip_prefix("--repo=") {
                remote_opt = Some(repo.to_string());
                i += 1;
                continue;
            }
            if matches!(
                arg,
                "-o" | "--push-option" | "--receive-pack" | "--exec" | "--repo"
            ) {
                if arg == "--repo" {
                    remote_opt = push_args.get(i + 1).cloned();
                }
                i += 2;
                continue;
            }
            if arg.starts_with('-') {
                i += 1;
                continue;
            }
        }
        positionals.push(arg);
        i += 1;
    }

    let (remote, refspecs) = if let Some(remote) = remote_opt {
        (Some(remote), &positionals[..])
    } else if let Some((first, rest)) = positionals.split_first() {
        (Some((*first).to_string()), rest)
    } else {
        let cur = current_branch_name(&effective_root);
        let remote = default_remote_for_branch(&effective_root, cur.as_deref());
        (remote, &positionals[..])
    };

    if refspecs.is_empty() {
        let cur = current_branch_name(&effective_root);
        return policy.blocks_target(remote.as_deref(), cur.as_deref());
    }

    for spec in refspecs {
        if spec.starts_with('+') || spec.starts_with(':') {
            return true;
        }
        let target = spec
            .split_once(':')
            .map(|(src, dst)| if dst.is_empty() { src } else { dst })
            .unwrap_or(*spec);
        let resolved_branch = if target == "HEAD" {
            current_branch_name(&effective_root)
        } else {
            Some(
                target
                    .strip_prefix("refs/heads/")
                    .unwrap_or(target)
                    .to_string(),
            )
        };
        if policy.blocks_target(remote.as_deref(), resolved_branch.as_deref()) {
            return true;
        }
    }
    false
}

fn command_blocked_by_policy(
    root: &Path,
    command: &str,
    aliases: &[(String, String)],
    policy: &PushPolicy,
) -> bool {
    // Any dynamic expansion, eval, or subshell is conservatively blocked.
    if command.contains('$') {
        return true;
    }
    let segs = segments(command);
    if segs.is_empty() {
        return true;
    }
    let mut verified_git_push = false;
    for raw_words in segs {
        let words = strip_wrappers(&raw_words);
        let Some(first) = words.first() else {
            continue;
        };
        if basename(first).eq_ignore_ascii_case("eval") {
            return true;
        }
        if is_shell(first) {
            let Some(payload) = shell_payload(&words) else {
                return true;
            };
            if contains_push_full(&payload, aliases) {
                verified_git_push = true;
                if command_blocked_by_policy(root, &payload, aliases, policy) {
                    return true;
                }
            }
            continue;
        }
        if is_git_word(first) {
            if git_args_push(&words[1..], aliases) {
                verified_git_push = true;
                if push_args_blocked_by_policy(root, &words[1..], aliases, policy) {
                    return true;
                }
            }
            continue;
        }
        // Embedded push inside a non-shell/non-git command (e.g. `python -c "os.system('git push')"`).
        let joined = raw_words.join(" ");
        if raw_push_scan(&joined) {
            return true;
        }
    }
    !verified_git_push
}

/// Inspect a `git` argument slice for destructive operations (`reset --hard`,
/// `clean -fd`, `checkout -- .`, `restore .`, `branch -D`, `push --force*`,
/// `stash drop/clear`).
pub fn destructive_argv_reason(root: &Path, args: &[String]) -> Option<String> {
    let first = args.first()?;
    let rest = if is_git_word(first) { &args[1..] } else { args };
    let aliases = git_aliases(root);
    destructive_git_args(rest, &aliases)
}

/// Inspect a shell command string for opt-in destructive operations.
pub fn destructive_command_reason(root: &Path, command: &str) -> Option<String> {
    let aliases = git_aliases(root);
    let expanded = expand_assignments(&normalize_ifs(command));
    destructive_in_command(root, &expanded, &aliases)
}

fn destructive_in_command(
    root: &Path,
    command: &str,
    aliases: &[(String, String)],
) -> Option<String> {
    for raw_words in segments(command) {
        let words = strip_wrappers(&raw_words);
        let Some(first) = words.first() else {
            continue;
        };
        if basename(first).eq_ignore_ascii_case("eval") {
            if let Some(reason) = destructive_in_command(root, &words[1..].join(" "), aliases) {
                return Some(reason);
            }
            continue;
        }
        if is_shell(first) {
            if let Some(payload) = shell_payload(&words) {
                if let Some(reason) = destructive_in_command(root, &payload, aliases) {
                    return Some(reason);
                }
            }
            continue;
        }
        if is_git_word(first) {
            if let Some(reason) = destructive_git_args(&words[1..], aliases) {
                return Some(reason);
            }
            continue;
        }
        if matches!(
            basename(first).to_ascii_lowercase().as_str(),
            "rm" | "rm.exe"
        ) {
            if let Some(reason) = destructive_rm_args(root, &words[1..]) {
                return Some(reason);
            }
            // On Windows, unquoted `C:\repo\path` loses backslashes under POSIX
            // backslash escaping; check the raw whitespace-split tokens too.
            let raw_fallback: Vec<String> = command
                .split_whitespace()
                .map(|w| w.trim_matches(|c| c == '"' || c == '\'').to_string())
                .collect();
            if let Some(pos) = raw_fallback
                .iter()
                .position(|w| matches!(basename(w).to_ascii_lowercase().as_str(), "rm" | "rm.exe"))
            {
                if let Some(reason) = destructive_rm_args(root, &raw_fallback[pos + 1..]) {
                    return Some(reason);
                }
            }
        }
    }
    None
}

fn destructive_git_args(args: &[String], aliases: &[(String, String)]) -> Option<String> {
    let mut aliases = aliases.to_vec();
    let mut cursor = 0usize;
    while cursor < args.len() {
        let word = args[cursor].as_str();
        match word {
            "-c" => {
                if let Some(pair) = args.get(cursor + 1).and_then(|spec| inline_alias(spec)) {
                    aliases.push(pair);
                }
                cursor += 2;
            }
            "-C" | "--git-dir" | "--work-tree" | "--exec-path" | "--namespace" | "--config-env"
            | "--super-prefix" => {
                cursor += 2;
            }
            w if path_flag_prefix(w) => cursor += 1,
            "--no-pager" | "--no-optional-locks" | "--paginate" => cursor += 1,
            w if w.starts_with('-') => cursor += 1,
            sub => {
                let rest = &args[cursor + 1..];
                return match sub {
                    "reset" if rest.iter().any(|a| a == "--hard") => {
                        Some("tinydiff: destructive guard blocked `git reset --hard`".to_string())
                    }
                    "clean" if is_destructive_clean(rest) => {
                        Some("tinydiff: destructive guard blocked `git clean -fd`".to_string())
                    }
                    "checkout" if targets_repo_dot(rest, true) => {
                        Some("tinydiff: destructive guard blocked `git checkout -- .`".to_string())
                    }
                    "restore" if targets_repo_dot(rest, false) => {
                        Some("tinydiff: destructive guard blocked `git restore .`".to_string())
                    }
                    "branch" if is_destructive_branch(rest) => {
                        Some("tinydiff: destructive guard blocked `git branch -D`".to_string())
                    }
                    "push" if is_force_push(rest) => Some(
                        "tinydiff: destructive guard blocked force push (`git push --force`)"
                            .to_string(),
                    ),
                    "stash" if rest.first().is_some_and(|a| a == "drop" || a == "clear") => {
                        Some(format!(
                            "tinydiff: destructive guard blocked `git stash {}`",
                            rest[0]
                        ))
                    }
                    other => {
                        if let Some((_, expansion)) =
                            aliases.iter().find(|(alias, _)| alias == other)
                        {
                            let body = expansion.trim().strip_prefix('!').unwrap_or(expansion);
                            let words: Vec<String> =
                                body.split_whitespace().map(str::to_string).collect();
                            let stripped = strip_wrappers(&words);
                            if stripped.first().is_some_and(|w| is_git_word(w)) {
                                return destructive_git_args(&stripped[1..], &aliases);
                            }
                            return destructive_git_args(&stripped, &aliases);
                        }
                        None
                    }
                };
            }
        }
    }
    None
}

fn is_destructive_clean(args: &[String]) -> bool {
    let mut force = false;
    let mut dirs = false;
    let mut dry_run = false;
    for arg in args {
        if arg == "--" {
            break;
        }
        if arg == "--dry-run" {
            dry_run = true;
        } else if arg == "--force" {
            force = true;
        } else if arg.starts_with('-') && !arg.starts_with("--") {
            let flags = &arg[1..];
            if flags.contains('n') {
                dry_run = true;
            }
            if flags.contains('f') {
                force = true;
            }
            if flags.contains('d') {
                dirs = true;
            }
        }
    }
    !dry_run && force && dirs
}

fn targets_repo_dot(args: &[String], require_dash_dash_or_dot_only: bool) -> bool {
    let mut after_sep = false;
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if !after_sep {
            if arg == "--" {
                after_sep = true;
                continue;
            }
            if matches!(arg.as_str(), "-b" | "-B" | "--orphan" | "-s" | "--source") {
                skip_next = true;
                continue;
            }
            if arg.starts_with('-') {
                continue;
            }
        }
        let cleaned = arg.trim_end_matches(['/', '\\']);
        if cleaned == "." && (after_sep || !require_dash_dash_or_dot_only || args.len() == 1) {
            return true;
        }
    }
    false
}

fn is_destructive_branch(args: &[String]) -> bool {
    let mut delete = false;
    let mut force = false;
    for arg in args {
        if arg == "--" {
            break;
        }
        if arg == "--delete" || arg == "-d" {
            delete = true;
        } else if arg == "--force" || arg == "-f" {
            force = true;
        } else if arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('D') {
            return true;
        }
    }
    delete && force
}

fn is_force_push(args: &[String]) -> bool {
    let mut end_of_opts = false;
    let mut skip_next = false;
    for arg in args {
        if skip_next {
            skip_next = false;
            continue;
        }
        if !end_of_opts {
            if arg == "--" {
                end_of_opts = true;
                continue;
            }
            if matches!(
                arg.as_str(),
                "-o" | "--push-option" | "--receive-pack" | "--exec" | "--repo"
            ) {
                skip_next = true;
                continue;
            }
            if arg == "--force"
                || arg == "-f"
                || arg == "--force-with-lease"
                || arg.starts_with("--force-with-lease=")
                || arg == "--force-if-includes"
                || (arg.starts_with('-') && !arg.starts_with("--") && arg[1..].contains('f'))
            {
                return true;
            }
            if arg.starts_with('-') {
                continue;
            }
        }
        if arg.starts_with('+') {
            return true;
        }
    }
    false
}

fn destructive_rm_args(root: &Path, args: &[String]) -> Option<String> {
    let mut recursive = false;
    let mut force = false;
    let mut end_of_opts = false;
    let mut targets = Vec::new();
    for arg in args {
        if !end_of_opts {
            if arg == "--" {
                end_of_opts = true;
                continue;
            }
            if arg == "--recursive" {
                recursive = true;
                continue;
            }
            if arg == "--force" {
                force = true;
                continue;
            }
            if arg.starts_with('-') && !arg.starts_with("--") {
                let flags = &arg[1..];
                if flags.contains('r') || flags.contains('R') {
                    recursive = true;
                }
                if flags.contains('f') {
                    force = true;
                }
                continue;
            }
            if arg.starts_with('-') {
                continue;
            }
        }
        targets.push(arg.as_str());
    }
    if !(recursive && force) {
        return None;
    }
    let root_norm = normalize_path_str(&root.to_string_lossy());
    let root_canon = fs::canonicalize(root)
        .ok()
        .map(|p| normalize_path_str(&p.to_string_lossy()));
    for target in targets {
        let cleaned = target.trim_end_matches(['/', '\\']);
        if cleaned == "." {
            return Some("tinydiff: destructive guard blocked `rm -rf .`".to_string());
        }
        let target_norm = normalize_path_str(cleaned);
        if target_norm == root_norm
            || root_canon
                .as_ref()
                .is_some_and(|canon| canon == &target_norm)
        {
            return Some(format!(
                "tinydiff: destructive guard blocked `rm -rf {target}`"
            ));
        }
    }
    None
}

fn normalize_path_str(raw: &str) -> String {
    let trimmed = raw
        .trim()
        .trim_start_matches(r"\\?\")
        .trim_end_matches(['/', '\\'])
        .replace('\\', "/");
    if cfg!(windows) {
        trimmed.to_ascii_lowercase()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_push_commands_including_chains_and_options() {
        for command in [
            "git push",
            "git -C /tmp/repo push",
            "git -c push.default=current push --no-verify",
            "git status && git push",
            "git status; git push origin main",
            "git diff | git push",
            "git --no-pager push --no-verify",
            "env git push",
            "env -i FOO=bar git push",
            "FOO=1 git push",
            "command git push",
            "sudo -u root git push",
            "time git push",
            "nice -n 5 git push",
            "xargs -n 1 git push",
            "/usr/bin/git push",
            "C:\\Program Files\\Git\\cmd\\git.exe push",
            "bash -c \"git push\"",
            "sh -lc 'cd repo && git push'",
            "eval \"git push\"",
            "python -c \"os.system('git push')\"",
            "node -e \"require('child_process').execSync('git push')\"",
            "git submodule foreach git push",
        ] {
            assert!(contains_push_command(command), "should block: {command}");
        }
        for command in [
            "git status",
            "git commit -m git",
            "git stash push",
            "git push-ish",
            "git pull",
            "npm run push",
            "echo \"no git here\"",
            "digit",
            "",
        ] {
            assert!(!contains_push_command(command), "should allow: {command}");
        }
    }

    #[test]
    fn aliases_are_resolved_through_the_expansion() {
        let aliases = vec![
            ("p".to_string(), "push".to_string()),
            ("ship".to_string(), "!git push origin main".to_string()),
            ("st".to_string(), "status".to_string()),
        ];
        assert!(contains_push_full("git p", &aliases));
        assert!(contains_push_full("git ship", &aliases));
        assert!(!contains_push_full("git st", &aliases));
    }

    #[test]
    fn fences_are_idempotent_and_user_hooks_survive() {
        let original = "#!/bin/sh\necho user-hook\n";
        let locked = with_block(original).expect("shell hook");
        assert!(locked.contains(FENCE_START));
        assert!(locked.starts_with("#!/bin/sh\n"));
        assert!(locked.contains("echo user-hook"));
        assert!(!locked.contains(OLD_FENCE_START));
        let refreshed = with_block(&locked).expect("shell hook");
        assert_eq!(refreshed, locked);
        let unlocked = without_block(&locked);
        assert!(!unlocked.contains(FENCE_START));
        assert!(unlocked.contains("echo user-hook"));
    }

    #[test]
    fn legacy_fences_are_migrated_away() {
        let legacy = format!("#!/bin/sh\n{OLD_FENCE_START}\nexit 1\n{OLD_FENCE_END}\necho keep\n");
        let locked = with_block(&legacy).expect("shell hook");
        assert!(!locked.contains(OLD_FENCE_START));
        assert!(locked.contains(FENCE_START));
        assert!(locked.contains("echo keep"));
    }

    #[test]
    fn non_shell_hooks_are_never_edited() {
        for original in [
            "#!/usr/bin/env python3\nimport sys\nprint('pre-push')\n",
            "#!/usr/bin/env node\nprocess.exit(0)\n",
            "#!/usr/bin/env ruby\nputs 'hi'\n",
        ] {
            assert!(with_block(original).is_none(), "edited: {original}");
            assert!(!is_sh_hook(original));
        }
        for shell in [
            "#!/bin/sh\necho hi\n",
            "#!/bin/bash -eu\necho hi\n",
            "#!/bin/sh -eu\necho hi\n",
            "#!/usr/bin/env bash\necho hi\n",
            "#!/usr/bin/env -S sh -eu\necho hi\n",
            "echo hi\n",
        ] {
            assert!(with_block(shell).is_some(), "rejected: {shell}");
        }
    }

    #[test]
    fn hook_block_survives_strict_shells() {
        assert!(HOOK_BLOCK.contains("${TINYDIFF_ALLOW_PUSH:-}"));
        assert!(HOOK_BLOCK.contains("${TINYDIFF_PUSH_TOKEN:-}"));
        assert!(!HOOK_BLOCK.contains("${TINYDIFF_ALLOW_PUSH}"));
        assert!(!HOOK_BLOCK.contains("${TINYDIFF_PUSH_TOKEN}"));
        assert!(HOOK_BLOCK.contains("--git-common-dir"));
    }

    #[test]
    fn inline_aliases_and_alternate_push_commands_are_blocked() {
        assert!(contains_push_command("git -c alias.p=push p"));
        assert!(contains_push_command("git -c alias.p='!git push' p"));
        assert!(!contains_push_command("git -c push.default=current status"));
        assert!(contains_push_command("git send-pack origin main"));
        assert!(contains_push_command("git http-push origin main"));
        assert!(contains_push_command("g=git; $g push"));
        assert!(contains_push_command("x=push; git $x"));
        assert!(contains_push_command("$(echo git) push"));
    }
}
