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

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

mod guard;
mod hook;
mod marker;
mod token;

pub use guard::{
    contains_push_command, destructive_argv_reason, destructive_command_reason, git_aliases,
    guard_argv_reason, guard_argv_reason_with_policy, guard_pre_push_hook, guard_reason,
    guard_reason_with_policy,
};
pub use hook::{has_unsupported_hook, set_push_lock, toggle_push_lock, uninstall};
pub use marker::{
    allow_path, common_dir, git_dir, is_push_locked, marker_path, pre_push_hook_path,
    uses_custom_hooks_path,
};
pub use token::{begin_owned_push, PushToken};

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

#[cfg(test)]
mod tests {
    use super::*;

    use super::guard::contains_push_full;
    use super::hook::{is_sh_hook, with_block, without_block, HOOK_BLOCK};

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
