use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use super::GitError;

pub(super) fn friendly_stderr(stderr: &str) -> String {
    let lower = stderr.to_ascii_lowercase();
    if lower.contains("user.name") || lower.contains("user.email") || lower.contains("empty ident")
    {
        return "Set git user.name and user.email, then press g again".to_string();
    }
    if lower.contains("non-fast-forward")
        || lower.contains("fetch first")
        || lower.contains("stale info")
        || lower.contains("rejected")
    {
        return "Push rejected — pull or rebase, then press P again".to_string();
    }
    if lower.contains("authentication failed")
        || lower.contains("could not read username")
        || lower.contains("permission denied")
        || lower.contains("terminal prompts disabled")
    {
        return "Push authentication failed — check your Git credentials".to_string();
    }
    if lower.contains("detached head") {
        return "Detached HEAD — switch to a branch first".to_string();
    }
    first_error_line(stderr)
}

pub(super) fn first_error_line(stderr: &str) -> String {
    stderr
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("hint:"))
        .or_else(|| stderr.lines().map(str::trim).find(|line| !line.is_empty()))
        .unwrap_or("git command failed")
        .to_string()
}

pub(super) fn distill_git_error(err: GitError) -> GitError {
    match err {
        GitError::Git { stderr, .. } => GitError::Message(first_error_line(&stderr)),
        other => other,
    }
}

/// An opened repository; cheap to clone.
#[derive(Clone, Debug)]
pub struct Repo {
    pub(super) root: PathBuf,
}

impl Repo {
    /// Open the repository containing `start`.
    pub fn open<P: AsRef<Path>>(start: P) -> Result<Self, GitError> {
        let start = start.as_ref();
        let output = crate::gitcmd::command(start)
            .args(["rev-parse", "--show-toplevel"])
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

    pub(super) fn command(&self, args: &[&str]) -> Command {
        let mut command = crate::gitcmd::command(&self.root);
        command.args(args);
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
}
