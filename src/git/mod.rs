//! Read-only Git engine + pure-FS repository root discovery.
//!
//! Shells out to `git diff` / `git ls-files` and parses the unified diff into
//! [`FileChange`] / [`Hunk`] / [`DiffLine`]. Handles unborn `HEAD`, untracked
//! files, binary blobs, renames and `> MAX_FILE_BYTES` lockfiles. The
//! single-hunk patch layer ([`crate::patch`]) reuses the captured headers.

use std::fmt;
use std::io;
use std::path::PathBuf;

/// Empty tree object id, the diff base for repositories with an unborn `HEAD`.
mod commit_suggest;
mod diff_parse;
mod push;
mod repo;
mod scopes;

pub use commit_suggest::suggest_commit_message;
pub use repo::Repo;

use repo::friendly_stderr;

/// Empty tree object id, the diff base for repositories with an unborn `HEAD`.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Files larger than this render a placeholder row, not hunks.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;

/// Context lines around each hunk (`git diff -U2`).
const CONTEXT_LINES: &str = "2";

/// Untracked files are capped at this many lines (`note: truncated`).
pub const UNTRACKED_LINE_CAP: usize = 2000;

/// The five review scopes cycled with `Tab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Unstaged worktree changes plus untracked files.
    Unreviewed,
    /// Staged index changes (`git diff --cached`).
    Staged,
    /// All changes relative to `HEAD` (staged + unstaged).
    All,
    /// The last commit (`HEAD~1..HEAD`, or the root commit itself).
    LastCommit,
    /// Changes since the latest turn checkpoint (`tinydiff/turns/<oid>`).
    Turn,
}

impl Scope {
    /// Scopes in the order `Tab` cycles them.
    pub const CYCLE: [Scope; 5] = [
        Scope::Turn,
        Scope::Unreviewed,
        Scope::Staged,
        Scope::All,
        Scope::LastCommit,
    ];

    /// Human label rendered in the header pill.
    pub const fn label(self) -> &'static str {
        match self {
            Scope::Unreviewed => "Unreviewed",
            Scope::Staged => "Staged",
            Scope::All => "All (HEAD)",
            Scope::LastCommit => "Last Commit",
            Scope::Turn => "Turn",
        }
    }

    /// The scope `Tab` advances to.
    pub const fn next_scope(self) -> Scope {
        match self {
            Scope::Turn => Scope::Unreviewed,
            Scope::Unreviewed => Scope::Staged,
            Scope::Staged => Scope::All,
            Scope::All => Scope::LastCommit,
            Scope::LastCommit => Scope::Turn,
        }
    }
}

/// How a file changed between the diff base and the worktree.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FileStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    Untracked,
    /// Binary content, rendered as a placeholder row.
    Binary,
    /// Larger than [`MAX_FILE_BYTES`], rendered as a placeholder row.
    TooLarge,
}

impl FileStatus {
    /// Short status letter used by the rail.
    pub const fn label(self) -> &'static str {
        match self {
            FileStatus::Added => "A",
            FileStatus::Modified => "M",
            FileStatus::Deleted => "D",
            FileStatus::Renamed => "R",
            FileStatus::Untracked => "??",
            FileStatus::Binary => "bin",
            FileStatus::TooLarge => "big",
        }
    }

    /// Placeholder statuses render one note row, not hunks.
    pub const fn is_placeholder(self) -> bool {
        matches!(self, FileStatus::Binary | FileStatus::TooLarge)
    }
}

/// One changed file with its hunks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub path: String,
    pub old_path: Option<String>,
    pub status: FileStatus,
    /// `diff --git` / `index` / `---` / `+++` lines, replayed for `git apply`.
    pub header: Vec<String>,
    pub hunks: Vec<Hunk>,
    /// Placeholder note for binary / too-large / untracked rows.
    pub note: Option<String>,
    /// `true` when this file's bytes are not valid UTF-8, so the captured
    /// patch could only be replayed lossily: stage/revert are refused.
    pub non_utf8: bool,
}

impl FileChange {
    pub fn added(&self) -> usize {
        self.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .filter(|line| line.kind == LineKind::Add)
            .count()
    }

    pub fn removed(&self) -> usize {
        self.hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .filter(|line| line.kind == LineKind::Remove)
            .count()
    }
}

/// One `@@` hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub old_start: u32,
    pub old_len: u32,
    pub new_start: u32,
    pub new_len: u32,
    /// Trailing section heading from `@@ ... @@ <section>`.
    pub section: String,
    pub lines: Vec<DiffLine>,
}

impl Hunk {
    /// Unified `@@ -old_start,old_len +new_start,new_len @@` header.
    pub fn header(&self) -> String {
        format!(
            "@@ -{} +{} @@{}",
            range(self.old_start, self.old_len),
            range(self.new_start, self.new_len),
            if self.section.is_empty() {
                String::new()
            } else {
                format!(" {}", self.section)
            }
        )
    }
}

fn range(start: u32, len: u32) -> String {
    if len == 1 {
        start.to_string()
    } else {
        format!("{start},{len}")
    }
}

/// A single diff line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: LineKind,
    pub old_lineno: Option<u32>,
    pub new_lineno: Option<u32>,
    /// Line content without the `+`/`-`/` ` prefix.
    pub content: String,
    /// `\ No newline at end of file`.
    pub no_newline: bool,
}

/// Diff line kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineKind {
    Add,
    Remove,
    Context,
}

/// Failures raised by the Git engine.
#[derive(Debug)]
pub enum GitError {
    /// `git` could not be spawned.
    Spawn(io::Error),
    /// `git` exited non-zero.
    Git { args: Vec<String>, stderr: String },
    /// Path is not inside a Git repository.
    NotARepo(PathBuf),
    /// I/O error reading a file.
    Io(io::Error),
    /// A friendly, already-distilled one-line message.
    Message(String),
}

impl GitError {
    /// One-line message safe to show in the footer.
    pub fn friendly(&self) -> String {
        match self {
            GitError::Message(message) => message.clone(),
            GitError::Git { stderr, .. } => friendly_stderr(stderr),
            GitError::Spawn(err) => format!("cannot run git: {err}"),
            GitError::NotARepo(path) => format!("not a git repository: {}", path.display()),
            GitError::Io(err) => format!("io error: {err}"),
        }
    }
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::Spawn(err) => write!(f, "cannot run git: {err}"),
            GitError::Git { args, stderr } => {
                write!(f, "git {} failed: {}", args.join(" "), stderr.trim())
            }
            GitError::NotARepo(path) => write!(f, "not a git repository: {}", path.display()),
            GitError::Io(err) => write!(f, "io error: {err}"),
            GitError::Message(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for GitError {}

impl From<io::Error> for GitError {
    fn from(err: io::Error) -> Self {
        GitError::Io(err)
    }
}

/// Where a confirmed `P` would push, resolved before asking for confirmation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    pub remote: String,
    pub branch: String,
    /// Commits that would be sent; `0` after a successful push.
    pub ahead: usize,
    /// `true` when the remote branch does not have an upstream yet.
    pub is_new: bool,
}

impl PushTarget {
    /// `origin/main`, for prompts and toasts.
    pub fn label(&self) -> String {
        format!("{}/{}", self.remote, self.branch)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn commit_suggestions_are_deterministic_and_short() {
        let docs = vec!["README.md".to_string(), "docs/usage.md".to_string()];
        let tests = vec![
            "tests/ui_tests.rs".to_string(),
            "src/patch_test.rs".to_string(),
        ];
        let one = vec!["src/git.rs".to_string()];
        let many = vec!["src/a.rs".to_string(), "src/b.rs".to_string()];
        assert_eq!(
            suggest_commit_message(Path::new("."), Some(&docs)),
            "Update documentation"
        );
        assert_eq!(
            suggest_commit_message(Path::new("."), Some(&tests)),
            "Update tests"
        );
        assert_eq!(
            suggest_commit_message(Path::new("."), Some(&one)),
            "Update git.rs"
        );
        assert_eq!(
            suggest_commit_message(Path::new("."), Some(&many)),
            "Update 2 files"
        );
        for path in [&docs, &tests, &one, &many] {
            let message = suggest_commit_message(Path::new("."), Some(path));
            assert!(message.chars().count() < 60, "{message}");
        }
    }

    #[test]
    fn long_suggestions_fit_under_sixty_characters() {
        let paths = vec!["a/very-long-file-name-that-goes-on-and-on.rs".to_string()];
        let message = suggest_commit_message(Path::new("."), Some(&paths));
        assert!(message.chars().count() < 60, "{message}");
    }

    #[test]
    fn git_errors_are_distilled_to_one_line() {
        let identity = GitError::Git {
            args: vec!["commit".to_string()],
            stderr: "Author identity unknown\n  git config user.email".to_string(),
        };
        assert_eq!(
            identity.friendly(),
            "Set git user.name and user.email, then press g again"
        );
        let rejected = GitError::Git {
            args: vec!["push".to_string()],
            stderr: "! [rejected] main -> main (non-fast-forward)".to_string(),
        };
        assert_eq!(
            rejected.friendly(),
            "Push rejected — pull or rebase, then press P again"
        );
        let auth = GitError::Git {
            args: vec!["push".to_string()],
            stderr: "fatal: Authentication failed for 'https://example.test/repo'".to_string(),
        };
        assert_eq!(
            auth.friendly(),
            "Push authentication failed — check your Git credentials"
        );
    }
}
