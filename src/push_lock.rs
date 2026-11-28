//! Per-repository Push Lock.
//!
//! The lock is a marker inside `<git_dir>` (never the worktree, so `git status`
//! stays clean). While the marker exists, a `pre-push` hook blocks agent pushes;
//! `tinydiff` itself sets `TINYDIFF_ALLOW_PUSH=1` for a confirmed `P` push.
//!
//! A repository with a custom `core.hooksPath` is never modified: the marker
//! still drives the agent guard, and [`HookStatus::CustomHooksPathPreserved`]
//! tells the caller why no hook file was touched.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Marker file name inside the resolved Git directory.
pub const LOCK_FILE: &str = "tinydiff-push-lock";
/// Start fence of the managed `pre-push` block.
pub const FENCE_START: &str = "# tinydiff:push-lock:start";
/// End fence of the managed `pre-push` block.
pub const FENCE_END: &str = "# tinydiff:push-lock:end";
/// Reason shown by the agent guard and the hook when a push is blocked.
pub const BLOCK_REASON: &str =
    "tinydiff: Push Lock is ON — AI push blocked. Press P in the rail to push, or L to unlock.";

const HOOK_BLOCK: &str = r#"# tinydiff:push-lock:start
if [ "$TINYDIFF_ALLOW_PUSH" != "1" ]; then
  echo "tinydiff: push blocked by Push Lock (press P in tinydiff, or L to unlock)" >&2
  exit 1
fi
# tinydiff:push-lock:end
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

/// `true` when Push Lock is active for this repository.
pub fn is_push_locked(root: &Path) -> bool {
    marker_path(root).is_ok_and(|path| path.is_file())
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

fn with_block(text: &str) -> String {
    if let (Some(start), Some(end)) = (text.find(FENCE_START), text.find(FENCE_END)) {
        let end = after_fence(text, end + FENCE_END.len());
        return format!("{}{}{}", &text[..start], HOOK_BLOCK, &text[end..]);
    }
    let mut lines = text.lines();
    let first = lines.next();
    if first.is_some_and(|line| line.starts_with("#!")) {
        let shebang = first.expect("shebang");
        let rest_start = if text[shebang.len()..].starts_with("\r\n") {
            shebang.len() + 2
        } else if text[shebang.len()..].starts_with('\n') {
            shebang.len() + 1
        } else {
            text.len()
        };
        let rest = &text[rest_start..];
        format!("{shebang}\n{HOOK_BLOCK}{rest}")
    } else if text.is_empty() {
        format!("#!/bin/sh\n{HOOK_BLOCK}")
    } else {
        format!("#!/bin/sh\n{HOOK_BLOCK}{text}")
    }
}

fn without_block(text: &str) -> String {
    let Some(start) = text.find(FENCE_START) else {
        return text.to_string();
    };
    let Some(end) = text.find(FENCE_END) else {
        return text.to_string();
    };
    let end = after_fence(text, end + FENCE_END.len());
    format!("{}{}", &text[..start], &text[end..])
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

/// `true` for `git push`, `git -C … push`, chained commands, and `--no-verify`.
pub fn contains_push_command(command: &str) -> bool {
    let tokens = command_tokens(command);
    let mut boundary = true;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            CommandToken::Separator => boundary = true,
            CommandToken::Word(word)
                if boundary
                    && matches!(word.as_str(), "git" | "git.exe" | "git.cmd" | "Git" | "GIT") =>
            {
                let mut cursor = index + 1;
                while cursor < tokens.len() {
                    match &tokens[cursor] {
                        // Global options that consume the following token.
                        CommandToken::Word(value)
                            if matches!(
                                value.as_str(),
                                "-C" | "-c"
                                    | "--git-dir"
                                    | "--work-tree"
                                    | "--exec-path"
                                    | "--namespace"
                                    | "--config-env"
                                    | "--super-prefix"
                            ) =>
                        {
                            cursor += 2;
                        }
                        // Global flags with no value.
                        CommandToken::Word(value)
                            if matches!(
                                value.as_str(),
                                "--no-pager" | "--no-optional-locks" | "--paginate"
                            ) =>
                        {
                            cursor += 1;
                        }
                        CommandToken::Word(value) if value == "push" => return true,
                        _ => break,
                    }
                }
                boundary = false;
            }
            CommandToken::Word(_) => boundary = false,
        }
    }
    false
}

/// Block reason when this repository is locked and `command` pushes.
pub fn guard_reason(root: &Path, command: &str) -> Option<String> {
    if is_push_locked(root) && contains_push_command(command) {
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
        ] {
            assert!(contains_push_command(command), "{command}");
        }
        for command in [
            "git status",
            "git commit -m git push",
            "echo \"git push\"",
            "npm run push",
            "",
        ] {
            assert!(!contains_push_command(command), "{command}");
        }
    }

    #[test]
    fn fences_are_idempotent_and_user_hooks_survive() {
        let original = "#!/bin/sh\necho user-hook\n";
        let locked = with_block(original);
        assert!(locked.contains(FENCE_START));
        assert!(locked.starts_with("#!/bin/sh\n"));
        assert!(locked.contains("echo user-hook"));
        let refreshed = with_block(&locked);
        assert_eq!(refreshed, locked);
        let unlocked = without_block(&locked);
        assert!(!unlocked.contains(FENCE_START));
        assert!(unlocked.contains("echo user-hook"));
    }
}
