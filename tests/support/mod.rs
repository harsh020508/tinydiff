#![allow(dead_code)]

//! Std-only Git fixtures: no new dev dependency, no `tempfile` direct dep.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

/// A temporary directory removed on drop.
pub struct TempDir {
    pub path: PathBuf,
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub fn unique_dir(label: &str) -> TempDir {
    let seq = COUNTER.fetch_add(1, Ordering::Relaxed);
    let path = std::env::temp_dir().join(format!(
        "tinydiff-flow-{label}-{}-{seq}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).expect("create temp dir");
    TempDir { path }
}

pub fn git(repo: &Path, args: &[&str]) -> Output {
    Command::new("git")
        .current_dir(repo)
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .expect("run git")
}

pub fn git_ok(repo: &Path, args: &[&str]) -> String {
    let output = git(repo, args);
    assert!(
        output.status.success(),
        "git {} failed: {}",
        args.join(" "),
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

pub struct TestRepo {
    pub dir: TempDir,
}

impl TestRepo {
    pub fn path(&self) -> &Path {
        &self.dir.path
    }
}

/// Initialized worktree on `main` with one commit and a local identity.
pub fn repo(label: &str) -> TestRepo {
    let dir = unique_dir(label);
    let root = &dir.path;
    git_ok(root, &["init", "-q"]);
    git_ok(root, &["checkout", "-q", "-b", "main"]);
    git_ok(root, &["config", "user.name", "Tinydiff Test"]);
    git_ok(root, &["config", "user.email", "test@example.test"]);
    git_ok(root, &["config", "commit.gpgsign", "false"]);
    git_ok(root, &["config", "core.autocrlf", "false"]);
    write(root, "README.md", "base\n");
    git_ok(root, &["add", "-A"]);
    git_ok(root, &["commit", "-q", "-m", "Initial commit"]);
    TestRepo { dir }
}

/// Empty bare repository suitable for a local `origin`.
pub fn bare_repo(label: &str) -> TempDir {
    let dir = unique_dir(label);
    git_ok(&dir.path, &["init", "-q", "--bare"]);
    dir
}

pub fn add_origin(repo: &Path, remote: &Path) {
    let remote = remote.to_string_lossy();
    git_ok(repo, &["remote", "add", "origin", remote.as_ref()]);
}

pub fn write(repo: &Path, relative: &str, content: &str) {
    let path = repo.join(relative);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create parent dir");
    }
    fs::write(path, content).expect("write file");
}

pub fn read(repo: &Path, relative: &str) -> String {
    fs::read_to_string(repo.join(relative)).expect("read file")
}

pub fn head_short(repo: &Path) -> String {
    git_ok(repo, &["rev-parse", "--short", "HEAD"])
}

pub fn head_full(repo: &Path) -> String {
    git_ok(repo, &["rev-parse", "HEAD"])
}

pub fn commit_all(repo: &Path, message: &str) {
    git_ok(repo, &["add", "-A"]);
    git_ok(repo, &["commit", "-q", "-m", message]);
}

pub fn remote_head(remote: &Path, branch: &str) -> String {
    git_ok(remote, &["rev-parse", &format!("refs/heads/{branch}")])
}
