//! Single-hunk patch layer: stage, revert and in-memory undo.
//!
//! Patches are synthesised from the header and hunk lines captured by
//! [`crate::git`] and handed to `git apply` on stdin, so a review action never
//! touches surrounding hunks. Untracked files are staged whole with `git add`,
//! as there is no baseline to apply against.

use std::fmt;
use std::fs;
use std::io;

use crate::git::{FileChange, FileStatus, GitError, LineKind, Repo};

/// A hunk that was successfully applied to the index or the worktree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppliedHunk {
    /// Repository-relative path the patch targeted.
    pub path: String,
    /// Index of the hunk inside its [`FileChange`].
    pub hunk_index: usize,
    /// Unified patch that was applied (reused by the copy-back action).
    pub patch: String,
}

/// A revert that can be undone from memory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UndoAction {
    pub path: String,
    /// Forward patch that restores the reverted hunk.
    pub patch: String,
}

/// LIFO stack of reverted hunks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UndoStack {
    actions: Vec<UndoAction>,
}

impl UndoStack {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    pub fn len(&self) -> usize {
        self.actions.len()
    }

    pub fn clear(&mut self) {
        self.actions.clear();
    }

    /// Most recent revert, without consuming it.
    pub fn peek(&self) -> Option<&UndoAction> {
        self.actions.last()
    }

    fn push(&mut self, action: UndoAction) {
        self.actions.push(action);
    }
}

/// Failures raised while staging, reverting or undoing a hunk.
#[derive(Debug)]
pub enum PatchError {
    Git(GitError),
    Io(io::Error),
    /// The requested hunk index does not exist on the file.
    MissingHunk {
        file: String,
        index: usize,
    },
    /// The diff header cannot be replayed (no `diff --git`/`---`/`+++` lines).
    IncompleteDiff(String),
    /// The untracked file is only partially shown, so reverting it would
    /// delete or rewrite more content than the user can see.
    PartialUntracked {
        path: String,
    },
}

impl fmt::Display for PatchError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            PatchError::Git(err) => write!(f, "{err}"),
            PatchError::Io(err) => write!(f, "io error: {err}"),
            PatchError::MissingHunk { file, index } => {
                write!(f, "hunk {index} does not exist in {file}")
            }
            PatchError::IncompleteDiff(file) => {
                write!(f, "diff header for {file} cannot be replayed")
            }
            PatchError::PartialUntracked { path } => {
                write!(f, "refusing to revert {path}: only part of it is shown")
            }
        }
    }
}

impl std::error::Error for PatchError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            PatchError::Git(err) => Some(err),
            PatchError::Io(err) => Some(err),
            PatchError::MissingHunk { .. }
            | PatchError::IncompleteDiff(_)
            | PatchError::PartialUntracked { .. } => None,
        }
    }
}

impl From<GitError> for PatchError {
    fn from(err: GitError) -> Self {
        PatchError::Git(err)
    }
}

impl From<io::Error> for PatchError {
    fn from(err: io::Error) -> Self {
        PatchError::Io(err)
    }
}

/// Build the unified patch for exactly one hunk of `change`.
pub fn hunk_patch(change: &FileChange, index: usize) -> Result<String, PatchError> {
    let hunk = change
        .hunks
        .get(index)
        .ok_or_else(|| PatchError::MissingHunk {
            file: change.path.clone(),
            index,
        })?;
    if !has_patch_header(&change.header) {
        return Err(PatchError::IncompleteDiff(change.path.clone()));
    }

    let mut patch = String::with_capacity(256);
    for line in &change.header {
        patch.push_str(line);
        patch.push('\n');
    }
    patch.push_str(&hunk.header());
    patch.push('\n');
    for line in &hunk.lines {
        patch.push(match line.kind {
            LineKind::Context => ' ',
            LineKind::Add => '+',
            LineKind::Remove => '-',
        });
        patch.push_str(&line.content);
        patch.push('\n');
        if line.no_newline {
            patch.push_str("\\ No newline at end of file\n");
        }
    }
    Ok(patch)
}

fn has_patch_header(header: &[String]) -> bool {
    let has_minus = header
        .iter()
        .any(|line| line.starts_with("--- ") || line == "--- /dev/null");
    let has_plus = header
        .iter()
        .any(|line| line.starts_with("+++ ") || line == "+++ /dev/null");
    has_minus && has_plus
}

/// Stage only the focused hunk.
///
/// Tracked files replay a single-hunk patch through
/// `git apply --cached --unidiff-zero -`; untracked files are staged whole with
/// `git add -- <file>` because they have no pre-image to apply against.
pub fn stage_hunk(
    repo: &Repo,
    change: &FileChange,
    index: usize,
) -> Result<AppliedHunk, PatchError> {
    let patch = hunk_patch(change, index)?;
    if change.status == FileStatus::Untracked {
        repo.git(&["add", "--", change.path.as_str()])?;
    } else {
        repo.git_with_stdin(
            &["apply", "--cached", "--unidiff-zero", "-"],
            patch.as_bytes(),
        )?;
    }
    Ok(AppliedHunk {
        path: change.path.clone(),
        hunk_index: index,
        patch,
    })
}

/// Revert only the focused hunk, recording the inverse on `undo`.
///
/// Reverse-applies the single-hunk patch with `git apply -R --unidiff-zero -`.
/// Reverting an untracked addition removes the file, which the undo stack
/// restores byte for byte.
pub fn revert_hunk(
    repo: &Repo,
    change: &FileChange,
    index: usize,
    undo: &mut UndoStack,
) -> Result<AppliedHunk, PatchError> {
    if change.status == FileStatus::Untracked {
        ensure_full_new_file(repo, change, index)?;
    }
    let patch = hunk_patch(change, index)?;
    repo.git_with_stdin(&["apply", "-R", "--unidiff-zero", "-"], patch.as_bytes())?;
    undo.push(UndoAction {
        path: change.path.clone(),
        patch: patch.clone(),
    });
    Ok(AppliedHunk {
        path: change.path.clone(),
        hunk_index: index,
        patch,
    })
}

/// A new-file patch may only be reversed when it recreates/deletes the whole
/// file. Truncated or split untracked diffs are refused so a partial
/// `git apply -R` can never leave the worktree with silently missing content.
fn ensure_full_new_file(repo: &Repo, change: &FileChange, index: usize) -> Result<(), PatchError> {
    let hunk = change
        .hunks
        .get(index)
        .ok_or_else(|| PatchError::MissingHunk {
            file: change.path.clone(),
            index,
        })?;
    let covers_file = change.hunks.len() == 1 && index == 0 && hunk.new_start == 1;
    if !covers_file {
        return Err(PatchError::PartialUntracked {
            path: change.path.clone(),
        });
    }
    let bytes = fs::read(repo.root().join(&change.path))?;
    let on_disk = line_count(&String::from_utf8_lossy(&bytes));
    if hunk.new_len as usize != on_disk {
        return Err(PatchError::PartialUntracked {
            path: change.path.clone(),
        });
    }
    Ok(())
}

fn line_count(text: &str) -> usize {
    if text.is_empty() {
        0
    } else {
        text.matches('\n').count() + usize::from(!text.ends_with('\n'))
    }
}

/// Re-apply the most recently reverted hunk.
///
/// Returns `None` when the stack is empty. On failure the action stays on the
/// stack so the revert can still be undone later.
pub fn undo_last(repo: &Repo, undo: &mut UndoStack) -> Result<Option<UndoAction>, PatchError> {
    let Some(action) = undo.actions.pop() else {
        return Ok(None);
    };
    let applied = repo.git_with_stdin(&["apply", "--unidiff-zero", "-"], action.patch.as_bytes());
    match applied {
        Ok(_) => Ok(Some(action)),
        Err(err) => {
            undo.actions.push(action);
            Err(PatchError::Git(err))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::{DiffLine, Hunk};

    fn change_with_hunks() -> FileChange {
        let hunk = |new_start: u32| Hunk {
            old_start: new_start,
            old_len: 1,
            new_start,
            new_len: 1,
            section: String::new(),
            lines: vec![DiffLine {
                kind: LineKind::Add,
                old_lineno: None,
                new_lineno: Some(new_start),
                content: format!("line {new_start}"),
                no_newline: false,
            }],
        };
        FileChange {
            path: "src/app.rs".to_string(),
            old_path: Some("src/app.rs".to_string()),
            status: FileStatus::Modified,
            header: vec![
                "diff --git a/src/app.rs b/src/app.rs".to_string(),
                "index 1111111..2222222 100644".to_string(),
                "--- a/src/app.rs".to_string(),
                "+++ b/src/app.rs".to_string(),
            ],
            hunks: vec![hunk(3), hunk(27)],
            note: None,
        }
    }

    #[test]
    fn patch_contains_only_the_requested_hunk() {
        let change = change_with_hunks();
        let patch = hunk_patch(&change, 1).unwrap();
        assert!(patch.starts_with("diff --git a/src/app.rs b/src/app.rs\n"));
        assert_eq!(
            patch.lines().filter(|line| line.starts_with("@@ ")).count(),
            1
        );
        assert!(patch.contains("+line 27"));
        assert!(!patch.contains("+line 3"));
        assert!(patch.ends_with("+line 27\n"));
    }

    #[test]
    fn missing_hunk_and_header_are_reported() {
        let mut change = change_with_hunks();
        match hunk_patch(&change, 9) {
            Err(PatchError::MissingHunk { index, .. }) => assert_eq!(index, 9),
            other => panic!("expected MissingHunk, got {other:?}"),
        }

        change.header.clear();
        assert!(matches!(
            hunk_patch(&change, 0),
            Err(PatchError::IncompleteDiff(_))
        ));
    }
}
