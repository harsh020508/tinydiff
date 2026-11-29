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
use std::process::{Command, Stdio};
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
if [ -n "${TINYDIFF_ALLOW_PUSH}" ]; then
  echo "tinydiff: push blocked by Push Lock (the TINYDIFF_ALLOW_PUSH escape hatch was removed)" >&2
  exit 1
fi
tinydiff_git_dir=$(git rev-parse --git-dir 2>/dev/null)
[ -n "$tinydiff_git_dir" ] || tinydiff_git_dir=.git
tinydiff_allow="$tinydiff_git_dir/tinydiff-push-allow"
if [ -z "${TINYDIFF_PUSH_TOKEN}" ] || [ ! -f "$tinydiff_allow" ]; then
  echo "tinydiff: push blocked by Push Lock (press P in tinydiff, or L to unlock)" >&2
  exit 1
fi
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
    let output = Command::new("git")
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .stdin(Stdio::null())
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

/// Resolve `<git_dir>` with Git, including linked worktrees.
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

/// Path of the lock marker for `root`.
pub fn marker_path(root: &Path) -> Result<PathBuf, PushLockError> {
    Ok(git_dir(root)?.join(LOCK_FILE))
}

/// Path of the short-lived allow file for `root`.
pub fn allow_path(root: &Path) -> Result<PathBuf, PushLockError> {
    Ok(git_dir(root)?.join(ALLOW_FILE))
}

/// `true` when Push Lock is active for this repository.
pub fn is_push_locked(root: &Path) -> bool {
    marker_path(root).is_ok_and(|path| path.is_file())
}

/// `true` when the repository redirects hooks away from `.git/hooks`.
pub fn uses_custom_hooks_path(root: &Path) -> bool {
    custom_hooks_path(root).unwrap_or(false)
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

fn with_block(text: &str) -> String {
    // Refresh away every older managed block before inserting the current one.
    let cleaned = strip_block(
        &strip_block(text, OLD_FENCE_START, OLD_FENCE_END),
        FENCE_START,
        FENCE_END,
    );
    let mut lines = cleaned.lines();
    let first = lines.next();
    if first.is_some_and(|line| line.starts_with("#!")) {
        let shebang = first.expect("shebang");
        let rest_start = if cleaned[shebang.len()..].starts_with("\r\n") {
            shebang.len() + 2
        } else if cleaned[shebang.len()..].starts_with('\n') {
            shebang.len() + 1
        } else {
            cleaned.len()
        };
        let rest = &cleaned[rest_start..];
        format!("{shebang}\n{HOOK_BLOCK}{rest}")
    } else if cleaned.trim().is_empty() {
        format!("#!/bin/sh\n{HOOK_BLOCK}")
    } else {
        format!("#!/bin/sh\n{HOOK_BLOCK}{cleaned}")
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
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .all(|line| line == "#!/bin/sh" || line == "#!/usr/bin/env sh")
}

fn install_hook(root: &Path, git_dir: &Path, locked: bool) -> Result<HookStatus, PushLockError> {
    if custom_hooks_path(root)? {
        return Ok(HookStatus::CustomHooksPathPreserved);
    }
    let hooks_dir = git_dir.join("hooks");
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
    let updated = with_block(&existing);
    if updated != existing {
        fs::write(&hook, updated)?;
        set_executable(&hook)?;
    }
    Ok(HookStatus::Installed)
}

/// Set (or clear) the lock marker and manage the `pre-push` hook.
pub fn set_push_lock(root: &Path, locked: bool) -> Result<HookStatus, PushLockError> {
    let git_dir = git_dir(root)?;
    let marker = git_dir.join(LOCK_FILE);
    if locked {
        if !marker.exists() {
            fs::write(&marker, b"1\n")?;
        }
    } else if marker.exists() {
        fs::remove_file(&marker)?;
        let allow = git_dir.join(ALLOW_FILE);
        if allow.exists() {
            let _ = fs::remove_file(&allow);
        }
    }
    install_hook(root, &git_dir, locked)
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
    format!("{:016x}{:016x}", hasher.finish(), {
        let mut second = DefaultHasher::new();
        (nanos ^ 0x9e37_79b9_7f4a_7c15).hash(&mut second);
        second.finish()
    })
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
    let flush = |tokens: &mut Vec<CommandToken>, current: &mut String| {
        if !current.is_empty() {
            tokens.push(CommandToken::Word(std::mem::take(current)));
        }
    };
    for ch in command.chars() {
        if escaped {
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

fn git_args_push(args: &[String], aliases: &[(String, String)]) -> bool {
    let mut cursor = 0;
    while cursor < args.len() {
        let word = &args[cursor];
        match word.as_str() {
            // Global options that consume the following token.
            "-C" | "-c" | "--git-dir" | "--work-tree" | "--exec-path" | "--namespace"
            | "--config-env" | "--super-prefix" => cursor += 2,
            "--no-pager" | "--no-optional-locks" | "--paginate" => cursor += 1,
            _ if word.starts_with('-') => cursor += 1,
            "push" => return true,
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
                        if git_args_push(&rest[git_index + 1..], aliases) {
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
            let word_end = rest
                .find(|ch: char| ch.is_whitespace() || matches!(ch, '"' | '\'' | ';' | '|' | '&'))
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
    if raw_push_scan(command) {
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
    let Ok(output) = Command::new("git")
        .current_dir(root)
        .args(["config", "--get-regexp", "^alias\\."])
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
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
    if contains_push_full(command, &aliases) {
        Some(BLOCK_REASON.to_string())
    } else {
        None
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
        let locked = with_block(original);
        assert!(locked.contains(FENCE_START));
        assert!(locked.starts_with("#!/bin/sh\n"));
        assert!(locked.contains("echo user-hook"));
        assert!(!locked.contains(OLD_FENCE_START));
        let refreshed = with_block(&locked);
        assert_eq!(refreshed, locked);
        let unlocked = without_block(&locked);
        assert!(!unlocked.contains(FENCE_START));
        assert!(unlocked.contains("echo user-hook"));
    }

    #[test]
    fn legacy_fences_are_migrated_away() {
        let legacy = format!("#!/bin/sh\n{OLD_FENCE_START}\nexit 1\n{OLD_FENCE_END}\necho keep\n");
        let locked = with_block(&legacy);
        assert!(!locked.contains(OLD_FENCE_START));
        assert!(locked.contains(FENCE_START));
        assert!(locked.contains("echo keep"));
    }
}
