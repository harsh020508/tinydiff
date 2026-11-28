//! Multi-hunk review comment queue: per-repo, keyed by hunk identity.
//!
//! Queued comments are formatted deterministically for any CLI coding agent
//! via [`ReviewQueue::format_review_prompt`]. The queue is in-memory only and
//! resets on restart; it is not persisted to disk.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};

/// One queued review comment attached to a specific hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReviewComment {
    pub repo: PathBuf,
    pub file_path: String,
    pub hunk_header: String,
    pub start_line: usize,
    pub end_line: usize,
    pub snippet: String,
    pub comment_text: String,
}

#[derive(Clone, Debug, Hash, Ord, PartialOrd, PartialEq, Eq)]
struct HunkKey {
    file_path: String,
    hunk_header: String,
    start_line: usize,
    end_line: usize,
}

pub struct ReviewQueue {
    per_repo: HashMap<PathBuf, BTreeMap<HunkKey, ReviewComment>>,
}

impl ReviewQueue {
    pub fn new() -> Self {
        Self {
            per_repo: HashMap::new(),
        }
    }

    pub fn upsert(&mut self, comment: ReviewComment) {
        let repo = comment.repo.clone();
        let key = HunkKey {
            file_path: comment.file_path.clone(),
            hunk_header: comment.hunk_header.clone(),
            start_line: comment.start_line,
            end_line: comment.end_line,
        };
        self.per_repo.entry(repo).or_default().insert(key, comment);
    }

    pub fn remove(
        &mut self,
        file_path: &str,
        hunk_header: &str,
        start_line: usize,
        end_line: usize,
    ) {
        let key = HunkKey {
            file_path: file_path.to_string(),
            hunk_header: hunk_header.to_string(),
            start_line,
            end_line,
        };
        for comments in self.per_repo.values_mut() {
            comments.remove(&key);
        }
    }

    pub fn clear(&mut self, repo: &PathBuf) {
        self.per_repo.remove(repo);
    }

    pub fn clear_all(&mut self) {
        self.per_repo.clear();
    }

    pub fn count_for_repo(&self, repo: &Path) -> usize {
        self.per_repo.get(repo).map_or(0, |comments| comments.len())
    }

    /// Prune stale comments for `repo` whose file or hunk disappeared from the active diff.
    pub fn prune_repo_files(&mut self, repo: &Path, files: &[crate::git::FileChange]) {
        let Some(comments) = self.per_repo.get_mut(repo) else {
            return;
        };
        comments.retain(|key, _| {
            files.iter().any(|file| {
                file.path == key.file_path
                    && file
                        .hunks
                        .iter()
                        .any(|hunk| hunk.header() == key.hunk_header)
            })
        });
        if comments.is_empty() {
            self.per_repo.remove(repo);
        }
    }

    pub fn prune_missing(&mut self, current_files: &[PathBuf]) {
        let present: std::collections::HashSet<PathBuf> = current_files.iter().cloned().collect();
        self.per_repo.retain(|repo, comments| {
            let repo_has_any_present = comments.iter().any(|(_, c)| {
                let absolute = normalize_repo_path(repo, &c.file_path);
                present.contains(&absolute)
            });
            if !repo_has_any_present {
                return false;
            }
            comments.retain(|key, _comment| {
                let absolute = normalize_repo_path(repo, &key.file_path);
                present.contains(&absolute)
            });
            !comments.is_empty()
        });
    }

    pub fn count(&self) -> usize {
        self.per_repo.values().map(|comments| comments.len()).sum()
    }

    pub fn count_for_file(&self, repo: &PathBuf, path: &str) -> usize {
        self.per_repo.get(repo).map_or(0, |comments| {
            comments.values().filter(|c| c.file_path == path).count()
        })
    }

    pub fn get_for_hunk(
        &self,
        repo: &PathBuf,
        file_path: &str,
        hunk_header: &str,
    ) -> Vec<ReviewComment> {
        let comments = match self.per_repo.get(repo) {
            None => return Vec::new(),
            Some(c) => c,
        };
        let matching: Vec<&ReviewComment> = comments
            .values()
            .filter(|c| c.file_path == file_path && c.hunk_header == hunk_header)
            .collect();
        matching.into_iter().cloned().collect()
    }

    pub fn format_review_prompt(&self) -> Option<String> {
        let total = self.count();
        if total == 0 {
            return None;
        }

        let mut all: Vec<&ReviewComment> = self
            .per_repo
            .values()
            .flat_map(|comments| comments.values())
            .collect();
        all.sort_by(|a, b| {
            a.file_path
                .cmp(&b.file_path)
                .then(a.start_line.cmp(&b.start_line))
        });

        let mut out = String::from("Please address these review comments from the current diff:\n");
        for (i, comment) in all.iter().enumerate() {
            let range = if comment.start_line == comment.end_line {
                comment.start_line.to_string()
            } else {
                format!("{}-{}", comment.start_line, comment.end_line)
            };
            let file = docket_path(&comment.file_path);
            out.push_str(&format!(
                "\n{}. @{file}:{range} — {text}\n",
                i + 1,
                file = file,
                text = comment.comment_text,
            ));
        }
        Some(out)
    }
}

impl Default for ReviewQueue {
    fn default() -> Self {
        Self::new()
    }
}

fn normalize_repo_path(repo: &Path, relative: &str) -> PathBuf {
    let candidate = PathBuf::from(relative);
    if candidate.is_absolute() {
        return candidate;
    }
    if repo.as_os_str().is_empty() {
        return candidate;
    }
    repo.join(candidate)
}

fn docket_path(path: &str) -> String {
    let p = PathBuf::from(path);
    if p.is_absolute() {
        return p
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| p.to_string_lossy().into_owned());
    }
    p.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> PathBuf {
        PathBuf::from("/tmp/app")
    }

    fn comment(
        file_path: &str,
        hunk_header: &str,
        start_line: usize,
        end_line: usize,
        comment_text: &str,
    ) -> ReviewComment {
        ReviewComment {
            repo: repo(),
            file_path: file_path.to_string(),
            hunk_header: hunk_header.to_string(),
            start_line,
            end_line,
            snippet: String::new(),
            comment_text: comment_text.to_string(),
        }
    }

    #[test]
    fn upsert_and_count() {
        let mut q = ReviewQueue::new();
        assert_eq!(q.count(), 0);
        q.upsert(comment(
            "src/auth.ts",
            "@@ -38,6 +38,8 @@",
            41,
            45,
            "return JSON error body instead of plain text",
        ));
        assert_eq!(q.count(), 1);
        q.upsert(comment(
            "src/api/route.ts",
            "@@ -15,7 +15,9 @@",
            18,
            22,
            "guard against null session before reading role",
        ));
        assert_eq!(q.count(), 2);
    }

    #[test]
    fn upsert_replaces_same_hunk() {
        let mut q = ReviewQueue::new();
        q.upsert(comment("src/auth.ts", "@@ -38,6 +38,8 @@", 41, 45, "first"));
        assert_eq!(q.count(), 1);
        q.upsert(comment(
            "src/auth.ts",
            "@@ -38,6 +38,8 @@",
            41,
            45,
            "second",
        ));
        assert_eq!(q.count(), 1);
        let comments = q.get_for_hunk(&repo(), "src/auth.ts", "@@ -38,6 +38,8 @@");
        assert_eq!(comments.len(), 1);
        assert_eq!(comments[0].comment_text, "second");
    }

    #[test]
    fn remove_clears_one_hunk() {
        let mut q = ReviewQueue::new();
        q.upsert(comment(
            "src/auth.ts",
            "@@ -38,6 +38,8 @@",
            41,
            45,
            "remove me",
        ));
        q.upsert(comment(
            "src/api/route.ts",
            "@@ -15,7 +15,9 @@",
            18,
            22,
            "keep",
        ));
        assert_eq!(q.count(), 2);
        q.remove("src/auth.ts", "@@ -38,6 +38,8 @@", 41, 45);
        assert_eq!(q.count(), 1);
        assert_eq!(q.count_for_file(&repo(), "src/auth.ts"), 0);
    }

    #[test]
    fn clear_clears_one_repo() {
        let mut q = ReviewQueue::new();
        let other = PathBuf::from("/tmp/other");
        q.upsert(comment("src/auth.ts", "@@ -38,6 +38,8 @@", 41, 45, "one"));
        q.upsert(ReviewComment {
            repo: other.clone(),
            file_path: "src/api.ts".to_string(),
            hunk_header: "@@ -1,3 +1,4 @@".to_string(),
            start_line: 1,
            end_line: 4,
            snippet: String::new(),
            comment_text: "other".to_string(),
        });
        assert_eq!(q.count(), 2);
        q.clear(&repo());
        assert_eq!(q.count(), 1);
    }

    #[test]
    fn prune_missing_removes_comments_for_deleted_files() {
        let mut q = ReviewQueue::new();
        q.upsert(comment("src/auth.ts", "@@ -38,6 +38,8 @@", 41, 45, "gone"));
        q.upsert(comment(
            "src/api/route.ts",
            "@@ -15,7 +15,9 @@",
            18,
            22,
            "still here",
        ));
        let current = vec![PathBuf::from("/tmp/app/src/api/route.ts")];
        q.prune_missing(&current);
        assert_eq!(q.count(), 1);
        assert_eq!(q.count_for_file(&repo(), "src/api/route.ts"), 1);
    }

    #[test]
    fn prune_missing_keeps_absolute_paths_that_exist() {
        let mut q = ReviewQueue::new();
        q.upsert(ReviewComment {
            repo: repo(),
            file_path: "/tmp/app/src/auth.ts".to_string(),
            hunk_header: "@@ -38,6 +38,8 @@".to_string(),
            start_line: 41,
            end_line: 45,
            snippet: String::new(),
            comment_text: "absolute".to_string(),
        });
        let current = vec![PathBuf::from("/tmp/app/src/auth.ts")];
        q.prune_missing(&current);
        assert_eq!(q.count(), 1);
    }

    #[test]
    fn format_review_prompt_is_deterministic_and_sorted() {
        let mut q = ReviewQueue::new();
        q.upsert(comment(
            "src/api/route.ts",
            "@@ -15,7 +15,9 @@",
            18,
            22,
            "guard against null session before reading role",
        ));
        q.upsert(comment(
            "src/auth.ts",
            "@@ -38,6 +38,8 @@",
            41,
            45,
            "return JSON error body instead of plain text",
        ));
        let prompt = q.format_review_prompt().unwrap();
        let first_line = "Please address these review comments from the current diff:";
        assert!(prompt.starts_with(first_line));
        assert!(prompt.contains(
            "\n1. @src/api/route.ts:18-22 — guard against null session before reading role\n"
        ));
        assert!(prompt
            .contains("\n2. @src/auth.ts:41-45 — return JSON error body instead of plain text\n"));
    }

    #[test]
    fn format_review_prompt_returns_none_when_empty() {
        let q = ReviewQueue::new();
        assert!(q.format_review_prompt().is_none());
    }

    #[test]
    fn get_for_hunk_matches_header_only_not_line_range() {
        let mut q = ReviewQueue::new();
        q.upsert(comment(
            "src/auth.ts",
            "@@ -38,6 +38,8 @@",
            41,
            45,
            "first range",
        ));
        q.upsert(comment(
            "src/auth.ts",
            "@@ -38,6 +38,8 @@",
            50,
            55,
            "second range",
        ));
        let comments = q.get_for_hunk(&repo(), "src/auth.ts", "@@ -38,6 +38,8 @@");
        assert_eq!(comments.len(), 2);
    }
}
