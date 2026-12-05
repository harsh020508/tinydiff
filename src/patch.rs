//! Single-hunk patch layer: stage, revert and in-memory undo.
//!
//! Patches are synthesised from the header and hunk lines captured by
//! [`crate::git`] and handed to `git apply` on stdin, so a review action never
//! touches surrounding hunks. Untracked files are staged whole with `git add`,
//! as there is no baseline to apply against.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::{FileChange, FileStatus, GitError, LineKind, Repo};

/// Journal directory under `<git_dir>/tinydiff/undo`.
const JOURNAL_DIR: &str = "tinydiff/undo";
/// Newest journal entries kept on disk.
const JOURNAL_MAX: usize = 50;
/// Journal entries older than this many days are pruned.
const JOURNAL_MAX_AGE_MS: u128 = 7 * 24 * 60 * 60 * 1000;
static JOURNAL_SEQ: AtomicU64 = AtomicU64::new(0);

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
    /// The file changed on disk after the diff was captured; the revert was
    /// skipped without touching the worktree.
    StaleHunk {
        path: String,
    },
    /// The file's bytes are not valid UTF-8, so the captured patch could only
    /// be replayed lossily: the action is refused with a direct-git hint.
    NonUtf8 {
        path: String,
    },
    /// `git apply` rejected the synthesised patch for a reason other than a
    /// stale pre-image (that stays [`PatchError::StaleHunk`]).
    PatchRejected {
        path: String,
        reason: String,
    },
    /// No persisted journal entry matches the requested id.
    JournalMissing {
        id: String,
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
            PatchError::StaleHunk { path } => {
                write!(f, "{path} changed, refreshed (revert skipped)")
            }
            PatchError::NonUtf8 { path } => {
                write!(
                    f,
                    "{path} is not valid UTF-8 — stage or revert it with git directly"
                )
            }
            PatchError::PatchRejected { path, reason } => {
                write!(f, "cannot apply the hunk to {path}: {reason}")
            }
            PatchError::JournalMissing { id } => {
                write!(f, "no undo journal entry `{id}`")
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
            | PatchError::PartialUntracked { .. }
            | PatchError::StaleHunk { .. }
            | PatchError::NonUtf8 { .. }
            | PatchError::PatchRejected { .. }
            | PatchError::JournalMissing { .. } => None,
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

/// Refuse a hunk whose captured bytes were decoded lossily: replaying the
/// `U+FFFD` replacement would never match the file on disk.
fn ensure_utf8(change: &FileChange) -> Result<(), PatchError> {
    if change.non_utf8 {
        return Err(PatchError::NonUtf8 {
            path: change.path.clone(),
        });
    }
    Ok(())
}

/// A rejected `git apply` is a patch failure, not a stale-file race.
fn rejected(change: &FileChange, error: GitError) -> PatchError {
    match error {
        GitError::Git { stderr, .. } => PatchError::PatchRejected {
            path: change.path.clone(),
            reason: stderr
                .lines()
                .map(str::trim)
                .find(|line| !line.is_empty())
                .unwrap_or("git apply rejected the hunk")
                .to_string(),
        },
        other => PatchError::Git(other),
    }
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
    ensure_utf8(change)?;
    let patch = hunk_patch(change, index)?;
    if change.status == FileStatus::Untracked {
        repo.git(&["add", "--", change.path.as_str()])?;
    } else {
        repo.git_with_stdin(
            &["apply", "--cached", "--unidiff-zero", "-"],
            patch.as_bytes(),
        )
        .map_err(|error| rejected(change, error))?;
    }
    Ok(AppliedHunk {
        path: change.path.clone(),
        hunk_index: index,
        patch,
    })
}

/// Unstage only the focused hunk (`git apply -R --cached --unidiff-zero -`).
///
/// Removes the hunk from the index while leaving the worktree untouched.
pub fn unstage_hunk(
    repo: &Repo,
    change: &FileChange,
    index: usize,
) -> Result<AppliedHunk, PatchError> {
    ensure_utf8(change)?;
    let patch = hunk_patch(change, index)?;
    repo.git_with_stdin(
        &["apply", "-R", "--cached", "--unidiff-zero", "-"],
        patch.as_bytes(),
    )
    .map_err(|error| rejected(change, error))?;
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
    ensure_utf8(change)?;
    if change.status == FileStatus::Untracked {
        ensure_full_new_file(repo, change, index)?;
    }
    let patch = hunk_patch(change, index)?;
    // Re-diff this single file through `git apply -R --check`: it replays the
    // captured pre-image against the current worktree, so a hunk whose context
    // changed underneath the rail is rejected before anything is written.
    if repo
        .git_with_stdin(
            &["apply", "-R", "--check", "--unidiff-zero", "-"],
            patch.as_bytes(),
        )
        .is_err()
    {
        return Err(PatchError::StaleHunk {
            path: change.path.clone(),
        });
    }
    let action = UndoAction {
        path: change.path.clone(),
        patch: patch.clone(),
    };
    // Persist before the write so a crash mid-revert is still recoverable.
    record_revert(repo, &action)?;
    repo.git_with_stdin(&["apply", "-R", "--unidiff-zero", "-"], patch.as_bytes())?;
    undo.push(action);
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

// ---------------------------------------------------------------------------
// Persistent revert journal (`<git_dir>/tinydiff/undo`)

/// One persisted revert that can be restored in a later session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct JournalEntry {
    pub id: String,
    pub path: String,
    pub created_ms: u128,
    pub restored: bool,
}

fn now_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis())
        .unwrap_or(0)
}

fn journal_dir(repo: &Repo) -> Result<PathBuf, PatchError> {
    let git_dir = crate::push_lock::git_dir(repo.root())
        .map_err(|error| io::Error::other(format!("cannot resolve the undo journal: {error}")))?;
    Ok(git_dir.join(JOURNAL_DIR))
}

fn private(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn journal_body(action: &UndoAction, created_ms: u128, restored: bool) -> String {
    let path = serde_json::to_string(&action.path).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        "{{\"path\":{path},\"created_ms\":{created_ms},\"restored\":{restored}}}\n{}",
        action.patch
    )
}

fn parse_journal(id: &str, text: &str) -> Option<(JournalEntry, String)> {
    let (header, patch) = text.split_once('\n')?;
    let value: serde_json::Value = serde_json::from_str(header).ok()?;
    let entry = JournalEntry {
        id: id.to_string(),
        path: value.get("path")?.as_str()?.to_string(),
        created_ms: value.get("created_ms")?.as_u64()? as u128,
        restored: value.get("restored")?.as_bool()?,
    };
    Some((entry, patch.to_string()))
}

/// Persist `action` before it is applied. Returns the journal path.
pub fn record_revert(repo: &Repo, action: &UndoAction) -> Result<PathBuf, PatchError> {
    let dir = journal_dir(repo)?;
    fs::create_dir_all(&dir)?;
    let seq = JOURNAL_SEQ.fetch_add(1, Ordering::Relaxed);
    let path = dir.join(format!("{}-{:04}.patch", now_ms(), seq));
    fs::write(&path, journal_body(action, now_ms(), false))?;
    private(&path);
    prune_journal(repo);
    Ok(path)
}

/// Journal entries, newest first.
pub fn journal_entries(repo: &Repo) -> Vec<JournalEntry> {
    let Ok(dir) = journal_dir(repo) else {
        return Vec::new();
    };
    let Ok(read_dir) = fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut entries: Vec<JournalEntry> = read_dir
        .filter_map(Result::ok)
        .filter_map(|item| {
            let name = item.file_name().to_string_lossy().into_owned();
            let id = name.strip_suffix(".patch")?.to_string();
            let text = fs::read_to_string(item.path()).ok()?;
            parse_journal(&id, &text).map(|(entry, _)| entry)
        })
        .collect();
    entries.sort_by(|a, b| b.id.cmp(&a.id));
    entries
}

/// Number of journal entries that have not been restored yet.
pub fn journal_len(repo: &Repo) -> usize {
    journal_entries(repo)
        .iter()
        .filter(|entry| !entry.restored)
        .count()
}

fn restore_entry(repo: &Repo, id: &str) -> Result<UndoAction, PatchError> {
    let dir = journal_dir(repo)?;
    let path = dir.join(format!("{id}.patch"));
    let text =
        fs::read_to_string(&path).map_err(|_| PatchError::JournalMissing { id: id.to_string() })?;
    let (entry, patch) = parse_journal(id, &text)
        .ok_or_else(|| PatchError::JournalMissing { id: id.to_string() })?;
    if entry.restored {
        return Err(PatchError::JournalMissing { id: id.to_string() });
    }
    let action = UndoAction {
        path: entry.path,
        patch,
    };
    repo.git_with_stdin(&["apply", "--unidiff-zero", "-"], action.patch.as_bytes())?;
    fs::write(&path, journal_body(&action, entry.created_ms, true))?;
    private(&path);
    Ok(action)
}

/// Restore the newest journal entry that has not been consumed yet.
pub fn restore_latest_journal(repo: &Repo) -> Result<Option<UndoAction>, PatchError> {
    let Some(entry) = journal_entries(repo)
        .into_iter()
        .find(|entry| !entry.restored)
    else {
        return Ok(None);
    };
    restore_entry(repo, &entry.id).map(Some)
}

/// Restore one journal entry by id (`tinydiff undo --restore <id>`).
pub fn restore_journal(repo: &Repo, id: &str) -> Result<UndoAction, PatchError> {
    restore_entry(repo, id)
}

fn prune_journal(repo: &Repo) {
    let Ok(dir) = journal_dir(repo) else {
        return;
    };
    let Ok(read_dir) = fs::read_dir(&dir) else {
        return;
    };
    let now = now_ms();
    let mut files: Vec<(String, u128, PathBuf)> = read_dir
        .filter_map(Result::ok)
        .filter_map(|item| {
            let name = item.file_name().to_string_lossy().into_owned();
            name.strip_suffix(".patch")?;
            let text = fs::read_to_string(item.path()).ok()?;
            let (entry, _) = parse_journal(name.strip_suffix(".patch")?, &text)?;
            Some((entry.id, entry.created_ms, item.path()))
        })
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (index, (_, created_ms, path)) in files.iter().enumerate() {
        let too_old = now.saturating_sub(*created_ms) > JOURNAL_MAX_AGE_MS;
        if index >= JOURNAL_MAX || too_old {
            let _ = fs::remove_file(path);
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
            non_utf8: false,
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
