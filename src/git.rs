//! Read-only Git engine + pure-FS repository root discovery.
//!
//! Shells out to `git diff` / `git ls-files` and parses the unified diff into
//! [`FileChange`] / [`Hunk`] / [`DiffLine`]. Handles unborn `HEAD`, untracked
//! files, binary blobs, renames and `> MAX_FILE_BYTES` lockfiles. The
//! single-hunk patch layer ([`crate::patch`]) reuses the captured headers.

use std::collections::HashSet;
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// Empty tree object id, the diff base for repositories with an unborn `HEAD`.
pub const EMPTY_TREE: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// Files larger than this render a placeholder row, not hunks.
pub const MAX_FILE_BYTES: u64 = 512 * 1024;

/// Context lines around each hunk (`git diff -U2`).
const CONTEXT_LINES: &str = "2";

/// Untracked files are capped at this many lines (`note: truncated`).
pub const UNTRACKED_LINE_CAP: usize = 2000;

/// The four review scopes cycled with `Tab`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Scope {
    /// Unstaged worktree changes plus untracked files.
    Unreviewed,
    /// All changes relative to `HEAD` (staged + unstaged).
    All,
    /// The last commit (`HEAD~1..HEAD`, or the root commit itself).
    LastCommit,
    /// Changes since the latest turn checkpoint (`tinydiff/turns/<oid>`).
    Turn,
}

impl Scope {
    /// Scopes in the order `Tab` cycles them.
    pub const CYCLE: [Scope; 4] = [
        Scope::Turn,
        Scope::Unreviewed,
        Scope::All,
        Scope::LastCommit,
    ];

    /// Human label rendered in the header pill.
    pub const fn label(self) -> &'static str {
        match self {
            Scope::Unreviewed => "Unreviewed",
            Scope::All => "All (HEAD)",
            Scope::LastCommit => "Last Commit",
            Scope::Turn => "Turn",
        }
    }

    /// The scope `Tab` advances to.
    pub const fn next_scope(self) -> Scope {
        match self {
            Scope::Turn => Scope::Unreviewed,
            Scope::Unreviewed => Scope::All,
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
    /// User-facing validation or distilled command error message.
    Message(String),
    /// Path is not inside a Git repository.
    NotARepo(PathBuf),
    /// I/O error reading a file.
    Io(io::Error),
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            GitError::Spawn(err) => write!(f, "cannot run git: {err}"),
            GitError::Git { args, stderr } => {
                write!(f, "git {} failed: {}", args.join(" "), stderr.trim())
            }
            GitError::Message(msg) => f.write_str(msg),
            GitError::NotARepo(path) => write!(f, "not a git repository: {}", path.display()),
            GitError::Io(err) => write!(f, "io error: {err}"),
        }
    }
}

/// Summary of the current branch and remote push target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PushTarget {
    pub branch: String,
    pub remote: String,
    /// `Some(n)` when an upstream tracking branch exists (`@{u}..HEAD`),
    /// `None` for a new local branch without an upstream yet.
    pub ahead_count: Option<usize>,
}

impl std::error::Error for GitError {}

impl From<io::Error> for GitError {
    fn from(err: io::Error) -> Self {
        GitError::Io(err)
    }
}

/// An opened repository; cheap to clone.
#[derive(Clone, Debug)]
pub struct Repo {
    root: PathBuf,
}

impl Repo {
    /// Open the repository containing `start`.
    pub fn open<P: AsRef<Path>>(start: P) -> Result<Self, GitError> {
        let start = start.as_ref();
        let output = Command::new("git")
            .current_dir(start)
            .env("GIT_TERMINAL_PROMPT", "0")
            .arg("-c")
            .arg("core.quotepath=false")
            .args(["rev-parse", "--show-toplevel"])
            .stdin(Stdio::null())
            .output()
            .map_err(GitError::Spawn)?;
        if !output.status.success() {
            return Err(GitError::NotARepo(start.to_path_buf()));
        }
        let root = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if root.is_empty() {
            return Err(GitError::NotARepo(start.to_path_buf()));
        }
        Ok(Repo {
            root: PathBuf::from(root),
        })
    }

    /// `true` when `HEAD` does not resolve to a commit (unborn branch).
    pub fn is_unborn(&self) -> Result<bool, GitError> {
        Ok(self.head_oid()?.is_none())
    }

    /// Pure-filesystem repository root discovery: walk parents for `.git`.
    pub fn find_root(start: &Path) -> Option<PathBuf> {
        let mut current = start.to_path_buf();
        loop {
            if current.join(".git").exists() {
                return Some(current);
            }
            if !current.pop() {
                return None;
            }
        }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Run `git` in this repo, returning trimmed stdout.
    pub fn git(&self, args: &[&str]) -> Result<String, GitError> {
        let output = self.command(args).output().map_err(GitError::Spawn)?;
        if !output.status.success() {
            return Err(GitError::Git {
                args: args.iter().map(|s| s.to_string()).collect(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Run `git` feeding `stdin`, returning stdout.
    pub fn git_with_stdin(&self, args: &[&str], stdin: &[u8]) -> Result<String, GitError> {
        use std::io::Write;
        let mut child = self
            .command(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(GitError::Spawn)?;
        if let Some(mut pipe) = child.stdin.take() {
            let _ = pipe.write_all(stdin);
        }
        let output = child.wait_with_output().map_err(GitError::Spawn)?;
        if !output.status.success() {
            return Err(GitError::Git {
                args: args.iter().map(|s| s.to_string()).collect(),
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            });
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command
            .current_dir(&self.root)
            .env("GIT_TERMINAL_PROMPT", "0")
            .arg("-c")
            .arg("core.quotepath=false")
            .args(args)
            .stdin(Stdio::null());
        command
    }

    /// `HEAD` oid, or `None` for an unborn branch.
    pub fn head_oid(&self) -> Result<Option<String>, GitError> {
        match self.git(&["rev-parse", "--verify", "HEAD"]) {
            Ok(sha) => {
                let sha = sha.trim().to_string();
                Ok(if sha.is_empty() { None } else { Some(sha) })
            }
            Err(_) => Ok(None),
        }
    }

    /// Changed files + hunks for `scope`.
    pub fn changes(&self, scope: Scope) -> Result<Vec<FileChange>, GitError> {
        let mut changes = match scope {
            // Unstaged worktree changes only; untracked listed separately.
            Scope::Unreviewed => self.diff(None, None, false)?,
            // Staged + unstaged vs `HEAD`; empty tree when `HEAD` is unborn.
            Scope::All => {
                let base = if self.head_oid().ok().flatten().is_some() {
                    "HEAD"
                } else {
                    EMPTY_TREE
                };
                self.diff(Some(base), None, true)?
            }
            Scope::LastCommit => self.last_commit()?,
            Scope::Turn => self.turn_changes()?,
        };
        if scope == Scope::Unreviewed {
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

    fn diff(
        &self,
        from: Option<&str>,
        to: Option<&str>,
        _staged_too: bool,
    ) -> Result<Vec<FileChange>, GitError> {
        let unified = format!("-U{CONTEXT_LINES}");
        let mut owned: Vec<String> = vec![
            "diff".to_string(),
            "--no-color".to_string(),
            "--no-ext-diff".to_string(),
            "-M".to_string(),
            unified,
        ];
        if let Some(base) = from {
            owned.push(base.to_string());
        }
        if let Some(to) = to {
            owned.push(to.to_string());
        }
        let args: Vec<&str> = owned.iter().map(String::as_str).collect();
        let out = self.git(&args)?;
        Ok(self.apply_guards(parse_diff(&out)))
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
            };
        }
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
        }
    }

    /// Count files currently staged in the index.
    pub fn staged_file_count(&self) -> Result<usize, GitError> {
        let out = self.git(&["diff", "--cached", "--name-only"])?;
        Ok(out.lines().filter(|line| !line.trim().is_empty()).count())
    }

    /// Count modified and untracked files not yet staged in the index.
    pub fn unstaged_file_count(&self) -> Result<usize, GitError> {
        let tracked = self.git(&["diff", "--name-only"])?;
        let untracked = self.git(&["ls-files", "--others", "--exclude-standard"])?;
        let tracked_count = tracked
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        let untracked_count = untracked
            .lines()
            .filter(|line| !line.trim().is_empty())
            .count();
        Ok(tracked_count + untracked_count)
    }

    /// Stage every working-tree change (`git add -A`) and return the staged file count.
    pub fn stage_all(&self) -> Result<usize, GitError> {
        self.git(&["add", "-A"])?;
        self.staged_file_count()
    }

    /// Commit staged changes with `message`, returning the short commit hash.
    pub fn commit_staged(&self, message: &str) -> Result<String, GitError> {
        let trimmed = message.trim();
        if trimmed.is_empty() {
            return Err(GitError::Message(
                "Commit message cannot be empty".to_string(),
            ));
        }
        if self.staged_file_count()? == 0 {
            return Err(GitError::Message(
                "Nothing staged — press a or A first".to_string(),
            ));
        }
        if let Err(err) = self.git(&["commit", "-m", trimmed]) {
            return Err(distill_git_error(err));
        }
        let sha = self.git(&["rev-parse", "--short", "HEAD"])?;
        Ok(sha.trim().to_string())
    }

    /// Resolve current branch, remote, and ahead count without touching the network.
    pub fn push_preview(&self) -> Result<PushTarget, GitError> {
        let branch = match self.git(&["symbolic-ref", "--quiet", "--short", "HEAD"]) {
            Ok(name) => {
                let name = name.trim().to_string();
                if name.is_empty() {
                    return Err(GitError::Message(
                        "Detached HEAD — switch to a branch first".to_string(),
                    ));
                }
                name
            }
            Err(_) => {
                return Err(GitError::Message(
                    "Detached HEAD — switch to a branch first".to_string(),
                ));
            }
        };
        if self.head_oid()?.is_none() {
            return Err(GitError::Message(
                "No commits yet — commit before pushing".to_string(),
            ));
        }

        let configured_remote = self
            .git(&["config", &format!("branch.{branch}.remote")])
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty());

        if let Ok(upstream) =
            self.git(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
        {
            let upstream = upstream.trim();
            let remote = configured_remote.unwrap_or_else(|| {
                upstream
                    .split('/')
                    .next()
                    .filter(|part| !part.is_empty())
                    .unwrap_or("origin")
                    .to_string()
            });
            let ahead_raw = self.git(&["rev-list", "--count", "@{u}..HEAD"])?;
            let ahead = ahead_raw.trim().parse::<usize>().unwrap_or(0);
            Ok(PushTarget {
                branch,
                remote,
                ahead_count: Some(ahead),
            })
        } else {
            let remote = configured_remote.unwrap_or_else(|| "origin".to_string());
            Ok(PushTarget {
                branch,
                remote,
                ahead_count: None,
            })
        }
    }

    /// Push the active branch non-interactively (never `--force`).
    pub fn push_current(&self) -> Result<String, GitError> {
        let target = self.push_preview()?;
        let res = if target.ahead_count.is_some() {
            self.git(&["push"])
        } else {
            self.git(&["push", "-u", &target.remote, &target.branch])
        };
        match res {
            Ok(_) => Ok(format!("Pushed to {}/{}", target.remote, target.branch)),
            Err(err) => Err(distill_git_error(err)),
        }
    }

    /// Currently checked-out branch name, or `None` when `HEAD` is detached.
    pub fn current_branch(&self) -> Result<Option<String>, GitError> {
        match self.git(&["symbolic-ref", "--quiet", "--short", "HEAD"]) {
            Ok(name) => {
                let trimmed = name.trim().to_string();
                Ok(if trimmed.is_empty() {
                    None
                } else {
                    Some(trimmed)
                })
            }
            Err(_) => Ok(None),
        }
    }

    /// Sorted list of local branch names under `refs/heads/`.
    pub fn list_local_branches(&self) -> Result<Vec<String>, GitError> {
        let out = self.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"])?;
        let mut branches: Vec<String> = out
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToString::to_string)
            .collect();
        branches.sort();
        branches.dedup();
        Ok(branches)
    }

    /// Safely switch to `target` without discarding local edits.
    pub fn switch_branch(&self, target: &str, carry_changes: bool) -> Result<String, GitError> {
        let trimmed = target.trim();
        if trimmed.is_empty() {
            return Err(GitError::Message("Branch name cannot be empty".to_string()));
        }
        if self.current_branch()?.as_deref() == Some(trimmed) {
            return Err(GitError::Message(format!("Already on {trimmed}")));
        }
        let args = if carry_changes {
            vec!["switch", "--merge", trimmed]
        } else {
            vec!["switch", trimmed]
        };
        match self.git(&args) {
            Ok(_) => Ok(format!("Switched to {trimmed}")),
            Err(err) => Err(distill_git_error(err)),
        }
    }

    /// Return `true` when `path` is matched by `.gitignore` rules (`--no-index`).
    pub fn is_path_ignored(&self, path: &str) -> Result<bool, GitError> {
        let output = self
            .command(&["check-ignore", "-q", "--no-index", "--", path])
            .output()
            .map_err(GitError::Spawn)?;
        match output.status.code() {
            Some(0) => Ok(true),
            Some(1) => Ok(false),
            _ => Err(GitError::Git {
                args: vec![
                    "check-ignore".into(),
                    "-q".into(),
                    "--no-index".into(),
                    "--".into(),
                    path.into(),
                ],
                stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            }),
        }
    }

    /// Working-tree `.env`-style paths that are NOT ignored by Git (excluding templates).
    pub fn find_unignored_env_paths(&self) -> Result<Vec<String>, GitError> {
        let tracked = self.git(&["diff", "--name-only", "-z"])?;
        let untracked = self.git(&["ls-files", "--others", "--exclude-standard", "-z"])?;
        let mut candidates: Vec<String> = tracked
            .split('\0')
            .chain(untracked.split('\0'))
            .map(str::trim)
            .filter(|path| !path.is_empty() && is_sensitive_env_path(path))
            .map(ToString::to_string)
            .collect();
        self.filter_unignored_paths(&mut candidates)?;
        Ok(candidates)
    }

    /// Staged `.env`-style paths in the index that are NOT ignored by Git.
    pub fn find_staged_unignored_env_paths(&self) -> Result<Vec<String>, GitError> {
        let staged = self.git(&["diff", "--cached", "--name-only", "-z"])?;
        let mut candidates: Vec<String> = staged
            .split('\0')
            .map(str::trim)
            .filter(|path| !path.is_empty() && is_sensitive_env_path(path))
            .map(ToString::to_string)
            .collect();
        self.filter_unignored_paths(&mut candidates)?;
        Ok(candidates)
    }

    fn filter_unignored_paths(&self, candidates: &mut Vec<String>) -> Result<(), GitError> {
        candidates.sort();
        candidates.dedup();
        let mut unignored = Vec::with_capacity(candidates.len());
        for path in candidates.iter() {
            if !self.is_path_ignored(path)? {
                unignored.push(path.clone());
            }
        }
        *candidates = unignored;
        Ok(())
    }
}

fn is_sensitive_env_path(path: &str) -> bool {
    let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if name != ".env" && !name.starts_with(".env.") {
        return false;
    }
    !matches!(
        name,
        ".env.example" | ".env.sample" | ".env.template" | ".env.dist"
    )
}

fn first_error_line(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("hint:"))
        .or_else(|| stderr.lines().map(str::trim).find(|line| !line.is_empty()))
        .unwrap_or("git command failed")
        .to_string()
}

fn distill_git_error(err: GitError) -> GitError {
    match err {
        GitError::Git { stderr, .. } => GitError::Message(first_error_line(&stderr)),
        other => other,
    }
}

fn is_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8192).any(|byte| *byte == 0)
}

fn split_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<&str> = text.split('\n').collect();
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

/// Parse `git diff` output into per-file changes.
fn parse_diff(output: &str) -> Vec<FileChange> {
    let mut changes: Vec<FileChange> = Vec::new();
    let lines: Vec<&str> = output.split('\n').collect();
    let mut i = 0usize;

    while i < lines.len() {
        let line = lines[i];
        if !line.starts_with("diff --git ") {
            i += 1;
            continue;
        }
        // File header region until first hunk `@@`.
        let mut header: Vec<String> = vec![line.to_string()];
        let mut path: Option<String> = None;
        let mut old_path: Option<String> = None;
        let mut status = FileStatus::Modified;
        let mut note: Option<String> = None;
        let mut j = i + 1;
        while j < lines.len() && !lines[j].starts_with("@@ ") {
            let h = lines[j];
            header.push(h.to_string());
            if h.starts_with("new file mode") {
                status = FileStatus::Added;
            } else if h.starts_with("deleted file mode") {
                status = FileStatus::Deleted;
            } else if h.starts_with("rename from ") {
                old_path = Some(h.trim_start_matches("rename from ").to_string());
                status = FileStatus::Renamed;
            } else if h.starts_with("rename to ") {
                path = Some(h.trim_start_matches("rename to ").to_string());
            } else if h.starts_with("Binary files") || h.starts_with("GIT binary patch") {
                status = FileStatus::Binary;
                note = Some("binary file".to_string());
            } else if h.starts_with("--- ") {
                let p = h.trim_start_matches("--- ");
                if p != "/dev/null" {
                    old_path = Some(strip_prefix(p));
                }
            } else if h.starts_with("+++ ") {
                let p = h.trim_start_matches("+++ ");
                if p != "/dev/null" {
                    path = Some(strip_prefix(p));
                }
            }
            // Stop at next file.
            if h.starts_with("diff --git ") {
                break;
            }
            j += 1;
        }

        // `diff --git a/X b/Y` fallback names.
        if let Some(rest) = line.strip_prefix("diff --git ") {
            let mut parts = rest.splitn(2, ' ');
            let a = parts.next().unwrap_or("").to_string();
            let b = parts.next().unwrap_or("").to_string();
            if old_path.is_none() {
                old_path = Some(strip_prefix(&a));
            }
            if path.is_none() {
                path = Some(strip_prefix(&b));
            }
        }
        let path =
            path.unwrap_or_else(|| strip_prefix(old_path.clone().unwrap_or_default().as_str()));
        let old_path_field = if old_path.as_deref() == Some(path.as_str()) {
            Some(path.clone())
        } else {
            old_path
        };

        // Hunks.
        let mut hunks: Vec<Hunk> = Vec::new();
        let mut k = j;
        while k < lines.len() && lines[k].starts_with("@@ ") {
            let (hunk, next) = parse_hunk(&lines, k);
            hunks.push(hunk);
            k = next;
        }

        if status == FileStatus::Binary {
            // binary
        } else if hunks.is_empty() && status == FileStatus::Modified && note.is_none() {
            // No textual changes (mode-only); still listed.
        }

        changes.push(FileChange {
            path,
            old_path: old_path_field,
            status,
            header,
            hunks,
            note,
        });

        i = k.max(j).max(i + 1);
    }

    changes
}

fn strip_prefix(name: &str) -> String {
    let name = name.trim();
    let name = name
        .strip_prefix("a/")
        .or_else(|| name.strip_prefix("b/"))
        .unwrap_or(name);
    // Unquote git's C-style quoted paths minimally.
    name.trim_matches('"').to_string()
}

fn parse_hunk(lines: &[&str], start: usize) -> (Hunk, usize) {
    let header = lines[start];
    let (old_start, old_len, new_start, new_len, section) = parse_hunk_header(header);
    let mut old_lineno = old_start;
    let mut new_lineno = new_start;
    let mut diff_lines = Vec::new();
    let mut k = start + 1;
    while k < lines.len() {
        let line = lines[k];
        if line.starts_with("@@ ") || line.starts_with("diff --git ") {
            break;
        }
        let (tag, content) = line.split_at(line.chars().next().map(|c| c.len_utf8()).unwrap_or(0));
        match tag {
            "+" => {
                diff_lines.push(DiffLine {
                    kind: LineKind::Add,
                    old_lineno: None,
                    new_lineno: Some(new_lineno),
                    content: content.to_string(),
                    no_newline: false,
                });
                new_lineno += 1;
            }
            "-" => {
                diff_lines.push(DiffLine {
                    kind: LineKind::Remove,
                    old_lineno: Some(old_lineno),
                    new_lineno: None,
                    content: content.to_string(),
                    no_newline: false,
                });
                old_lineno += 1;
            }
            " " | "" => {
                diff_lines.push(DiffLine {
                    kind: LineKind::Context,
                    old_lineno: Some(old_lineno),
                    new_lineno: Some(new_lineno),
                    content: content.to_string(),
                    no_newline: false,
                });
                old_lineno += 1;
                new_lineno += 1;
            }
            "\\" => {
                // `\ No newline at end of file` applies to previous line.
                if let Some(last) = diff_lines.last_mut() {
                    last.no_newline = true;
                }
            }
            _ => break,
        }
        k += 1;
    }
    (
        Hunk {
            old_start,
            old_len,
            new_start,
            new_len,
            section,
            lines: diff_lines,
        },
        k,
    )
}

fn parse_hunk_header(header: &str) -> (u32, u32, u32, u32, String) {
    // `@@ -a,b +c,d @@ section`
    let mut old_start = 0;
    let mut old_len = 1;
    let mut new_start = 0;
    let mut new_len = 1;
    let mut section = String::new();
    let body = header.trim_start_matches("@@").trim();
    let mut rest = body;
    if let Some(end) = body.find("@@") {
        let section_part = body[end + 2..].trim();
        section = section_part.to_string();
        rest = body[..end].trim();
    }
    let mut parts = rest.split_whitespace();
    if let Some(old) = parts.next() {
        let old = old.trim_start_matches('-');
        let mut nums = old.splitn(2, ',');
        old_start = nums.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if let Some(len) = nums.next() {
            old_len = len.parse().unwrap_or(1);
        }
    }
    if let Some(new) = parts.next() {
        let new = new.trim_start_matches('+');
        let mut nums = new.splitn(2, ',');
        new_start = nums.next().and_then(|n| n.parse().ok()).unwrap_or(0);
        if let Some(len) = nums.next() {
            new_len = len.parse().unwrap_or(1);
        }
    }
    (old_start, old_len, new_start, new_len, section)
}
