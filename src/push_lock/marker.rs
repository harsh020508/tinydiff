use std::io;
use std::path::{Path, PathBuf};

use super::{git_output, PushLockError, ALLOW_FILE, LOCK_FILE};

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

pub(super) fn custom_hooks_path(root: &Path) -> Result<bool, PushLockError> {
    match git_output(root, &["config", "--get", "core.hooksPath"]) {
        Ok(value) => Ok(!value.trim().is_empty()),
        Err(PushLockError::Git(_)) => Ok(false),
        Err(error) => Err(error),
    }
}

pub(super) fn set_executable(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

pub(super) fn set_private(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}
