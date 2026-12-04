use std::fs;
use std::path::Path;

use super::marker::{
    common_dir, custom_hooks_path, is_push_locked, pre_push_hook_path, set_executable,
};
use super::{
    HookStatus, PushLockError, ALLOW_FILE, FENCE_END, FENCE_START, LOCK_FILE, OLD_FENCE_END,
    OLD_FENCE_START,
};

pub(super) const HOOK_BLOCK: &str = r#"# tinydiff:push-lock:v2:start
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

pub(super) fn is_sh_hook(text: &str) -> bool {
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
pub(super) fn with_block(text: &str) -> Option<String> {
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

pub(super) fn without_block(text: &str) -> String {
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
