use std::collections::HashSet;

use super::diff_parse::{is_binary, mark_non_utf8, parse_diff, split_lines};
use super::repo::Repo;
use super::{
    DiffLine, FileChange, FileStatus, GitError, Hunk, LineKind, Scope, CONTEXT_LINES, EMPTY_TREE,
    MAX_FILE_BYTES, UNTRACKED_LINE_CAP,
};

impl Repo {
    /// Changed files + hunks for `scope`.
    pub fn changes(&self, scope: Scope) -> Result<Vec<FileChange>, GitError> {
        let head = self.head_oid()?;
        let mut changes = match scope {
            // Unstaged worktree changes only; untracked listed separately.
            Scope::Unreviewed => self.diff(None, None, false)?,
            // Staged changes in the index relative to HEAD (or empty tree).
            Scope::Staged => self.diff_cached()?,
            // Staged + unstaged vs `HEAD`; empty tree when `HEAD` is unborn.
            Scope::All => {
                let base = if head.is_some() { "HEAD" } else { EMPTY_TREE };
                self.diff(Some(base), None, true)?
            }
            Scope::LastCommit => self.last_commit()?,
            Scope::Turn => self.turn_changes()?,
        };
        // `All` diffs against the empty tree on an unborn `HEAD`, which only
        // lists tracked files: add the untracked ones so a fresh repository
        // is not blank in that scope on day one.
        if scope == Scope::Unreviewed || (scope == Scope::All && head.is_none()) {
            changes.extend(self.untracked()?);
        }
        if scope == Scope::Turn {
            changes.extend(self.turn_untracked()?);
        }
        Ok(changes)
    }

    fn last_commit(&self) -> Result<Vec<FileChange>, GitError> {
        match self.head_oid()? {
            Some(_) => {
                // Root commit (no HEAD~1): diff against the empty tree.
                if self.git(&["rev-parse", "--verify", "HEAD~1"]).is_ok() {
                    self.diff(Some("HEAD~1"), Some("HEAD"), true)
                } else {
                    self.diff(Some(EMPTY_TREE), Some("HEAD"), true)
                }
            }
            None => Ok(Vec::new()),
        }
    }

    /// Changes since the latest turn checkpoint: only modifications and
    /// deletions (`git diff <checkpoint>`), plus new non-ignored untracked
    /// files that were not in the checkpoint tree.
    fn turn_changes(&self) -> Result<Vec<FileChange>, GitError> {
        match crate::checkpoint::latest_checkpoint(self.root())? {
            None => {
                // Return a single placeholder file so the rail shows the
                // empty-state message instead of an empty list.
                let header = vec![
                    "diff --git a/.tinydiff-turn b/.tinydiff-turn".to_string(),
                    "index 0000000..0000000 100644".to_string(),
                    "--- /dev/null".to_string(),
                    "+++ b/.tinydiff-turn".to_string(),
                ];
                Ok(vec![FileChange {
                    path: ".tinydiff-turn".to_string(),
                    old_path: None,
                    status: FileStatus::Untracked,
                    header,
                    hunks: Vec::new(),
                    note: Some(
                        "No turn checkpoint yet — start a prompt or press s to snapshot"
                            .to_string(),
                    ),
                    non_utf8: false,
                }])
            }
            Some(checkpoint) => self.diff(Some(checkpoint.oid.as_str()), None, false),
        }
    }

    /// New non-ignored untracked files that are absent from the checkpoint tree.
    fn turn_untracked(&self) -> Result<Vec<FileChange>, GitError> {
        let checkpoint = match crate::checkpoint::latest_checkpoint(self.root())? {
            Some(cp) => cp,
            None => return Ok(Vec::new()),
        };
        let target_files = self.git(&["ls-tree", "-r", "--name-only", &checkpoint.oid])?;
        let target_set: HashSet<&str> = target_files
            .lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .collect();

        let out = self.git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        let mut changes = Vec::new();
        for path in out.split('\0').filter(|p| !p.is_empty()) {
            if target_set.contains(path) {
                continue;
            }
            changes.push(self.untracked_change(path));
        }
        Ok(changes)
    }

    fn diff_cached(&self) -> Result<Vec<FileChange>, GitError> {
        self.run_diff(&["--cached"])
    }

    fn diff(
        &self,
        from: Option<&str>,
        to: Option<&str>,
        _staged_too: bool,
    ) -> Result<Vec<FileChange>, GitError> {
        let mut extra = Vec::new();
        if let Some(base) = from {
            extra.push(base);
        }
        if let Some(to) = to {
            extra.push(to);
        }
        self.run_diff(&extra)
    }

    fn run_diff(&self, extra_args: &[&str]) -> Result<Vec<FileChange>, GitError> {
        let mut owned: Vec<String> = vec![
            "diff".to_string(),
            "--no-color".to_string(),
            "--no-ext-diff".to_string(),
            "-M".to_string(),
        ];
        owned.extend(
            crate::gitcmd::DIFF_OPTIONS
                .iter()
                .map(|option| (*option).to_string()),
        );
        owned.push(format!("-U{CONTEXT_LINES}"));
        owned.extend(extra_args.iter().map(|arg| (*arg).to_string()));
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        let output = self.command(&args).output().map_err(GitError::Spawn)?;
        if !output.status.success() {
            return Err(GitError::Git {
                args: owned,
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        let mut changes = self.apply_guards(parse_diff(&String::from_utf8_lossy(&output.stdout)));
        mark_non_utf8(&mut changes, &output.stdout);
        Ok(changes)
    }

    /// Binary + `> MAX_FILE_BYTES` tracked files become placeholder rows.
    fn apply_guards(&self, changes: Vec<FileChange>) -> Vec<FileChange> {
        changes
            .into_iter()
            .map(|mut change| {
                if change.status.is_placeholder() {
                    return change;
                }
                let full = self.root.join(&change.path);
                // Oversized tracked file.
                if change.status != FileStatus::Deleted
                    && std::fs::metadata(&full)
                        .map(|m| m.len() > MAX_FILE_BYTES)
                        .unwrap_or(false)
                {
                    change.status = FileStatus::TooLarge;
                    change.hunks.clear();
                    change.note = Some("file too large · skipped".to_string());
                    return change;
                }
                // Binary tracked file (NUL in first 8 KB) not already flagged.
                if change.status != FileStatus::Deleted
                    && std::fs::read(&full).map(|b| is_binary(&b)).unwrap_or(false)
                {
                    change.status = FileStatus::Binary;
                    change.hunks.clear();
                    change.note = Some("binary file".to_string());
                    return change;
                }
                change
            })
            .collect()
    }

    fn untracked(&self) -> Result<Vec<FileChange>, GitError> {
        let out = self.git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        let mut changes = Vec::new();
        for path in out.split('\0').filter(|p| !p.is_empty()) {
            changes.push(self.untracked_change(path));
        }
        Ok(changes)
    }

    fn untracked_change(&self, path: &str) -> FileChange {
        let full = self.root.join(path);
        let too_large = std::fs::metadata(&full)
            .map(|m| m.len() > MAX_FILE_BYTES)
            .unwrap_or(false);
        let header = vec![
            format!("diff --git a/{path} b/{path}"),
            "new file mode 100644".to_string(),
            "--- /dev/null".to_string(),
            format!("+++ b/{path}"),
        ];
        if too_large {
            return FileChange {
                path: path.to_string(),
                old_path: None,
                status: FileStatus::TooLarge,
                header,
                hunks: Vec::new(),
                note: Some("file too large · skipped".to_string()),
                non_utf8: false,
            };
        }
        let bytes = std::fs::read(&full).unwrap_or_default();
        if is_binary(&bytes) {
            return FileChange {
                path: path.to_string(),
                old_path: None,
                status: FileStatus::Binary,
                header,
                hunks: Vec::new(),
                note: Some("binary file".to_string()),
                non_utf8: false,
            };
        }
        let non_utf8 = std::str::from_utf8(&bytes).is_err();
        let text = String::from_utf8_lossy(&bytes).into_owned();
        let all_lines: Vec<&str> = split_lines(&text);
        let no_newline = !text.is_empty() && !text.ends_with('\n');
        let total = all_lines.len();
        let truncated = total > UNTRACKED_LINE_CAP;
        let shown = if truncated {
            &all_lines[..UNTRACKED_LINE_CAP]
        } else {
            &all_lines[..]
        };
        let count = shown.len() as u32;
        let mut diff_lines = Vec::with_capacity(shown.len());
        for (index, line) in shown.iter().enumerate() {
            diff_lines.push(DiffLine {
                kind: LineKind::Add,
                old_lineno: None,
                new_lineno: Some(index as u32 + 1),
                content: (*line).to_string(),
                no_newline: no_newline && !truncated && index + 1 == shown.len(),
            });
        }
        let hunks = if count == 0 {
            Vec::new()
        } else {
            vec![Hunk {
                old_start: 0,
                old_len: 0,
                new_start: 1,
                new_len: count,
                section: String::new(),
                lines: diff_lines,
            }]
        };
        FileChange {
            path: path.to_string(),
            old_path: None,
            status: FileStatus::Untracked,
            header,
            hunks,
            note: if truncated {
                Some("truncated".to_string())
            } else {
                None
            },
            non_utf8,
        }
    }
}
