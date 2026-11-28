//! Integration tests for non-interactive stage-all, commit, push preview, and push.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tinydiff::git::{PushTarget, Repo};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TempDir {
    dir: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!(
            "tinydiff-commit-push-{label}-{}-{nanos}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp dir");
        Self { dir }
    }

    fn path(&self) -> &Path {
        &self.dir
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn run_git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .expect("spawn git");
    assert!(
        out.status.success(),
        "git {args:?} in {} failed: {}",
        dir.display(),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn init_work_repo(dir: &Path) -> Repo {
    run_git(dir, &["init", "-q", "-b", "main"]);
    run_git(dir, &["config", "user.name", "tinydiff tests"]);
    run_git(dir, &["config", "user.email", "tests@tinydiff.invalid"]);
    run_git(dir, &["config", "commit.gpgsign", "false"]);
    run_git(dir, &["config", "core.autocrlf", "false"]);
    fs::write(dir.join("README.md"), "hello\n").expect("write base file");
    run_git(dir, &["add", "-A"]);
    run_git(dir, &["commit", "-q", "-m", "chore: initial"]);
    Repo::open(dir).expect("open work repo")
}

#[test]
fn commit_staged_rejects_empty_message_and_nothing_staged() {
    let tmp = TempDir::new("reject");
    let repo = init_work_repo(tmp.path());

    // Modified worktree file, nothing staged yet.
    fs::write(tmp.path().join("README.md"), "hello world\n").expect("modify file");

    let empty_err = repo
        .commit_staged("   \n\t ")
        .expect_err("whitespace-only message must fail");
    assert!(
        empty_err.to_string().contains("empty"),
        "unexpected error: {empty_err}"
    );

    let unstaged_err = repo
        .commit_staged("feat: nothing staged")
        .expect_err("empty index must fail");
    assert!(
        unstaged_err.to_string().contains("Nothing staged"),
        "unexpected error: {unstaged_err}"
    );
}

#[test]
fn stage_all_and_commit_staged_creates_commit_and_clears_staged_count() {
    let tmp = TempDir::new("stage-commit");
    let repo = init_work_repo(tmp.path());

    fs::write(tmp.path().join("README.md"), "updated\n").expect("modify file");
    fs::write(tmp.path().join("new.txt"), "brand new\n").expect("create untracked file");
    assert_eq!(repo.unstaged_file_count().expect("unstaged"), 2);

    let staged = repo.stage_all().expect("stage all");
    assert_eq!(staged, 2);
    assert_eq!(repo.staged_file_count().expect("staged"), 2);

    let short_oid = repo.commit_staged("feat: test").expect("commit staged");
    assert!(!short_oid.is_empty());
    assert_eq!(repo.staged_file_count().expect("staged after commit"), 0);
    assert_eq!(
        run_git(tmp.path(), &["log", "-1", "--pretty=%s"]).trim(),
        "feat: test"
    );
}

#[test]
fn push_preview_reports_ahead_count_and_push_current_updates_bare_remote() {
    let bare = TempDir::new("bare");
    run_git(bare.path(), &["init", "--bare", "-q", "-b", "main"]);

    let work = TempDir::new("work");
    let repo = init_work_repo(work.path());
    let bare_url = bare.path().to_string_lossy().into_owned();
    run_git(work.path(), &["remote", "add", "origin", &bare_url]);
    run_git(work.path(), &["push", "-q", "-u", "origin", "main"]);

    let initial = repo.push_preview().expect("preview up-to-date");
    assert_eq!(
        initial,
        PushTarget {
            branch: "main".to_string(),
            remote: "origin".to_string(),
            ahead_count: Some(0),
        }
    );

    // Make 2 local commits.
    fs::write(work.path().join("one.txt"), "1\n").expect("write one");
    repo.stage_all().expect("stage one");
    repo.commit_staged("feat: one").expect("commit one");

    fs::write(work.path().join("two.txt"), "2\n").expect("write two");
    repo.stage_all().expect("stage two");
    repo.commit_staged("feat: two").expect("commit two");

    let ahead = repo.push_preview().expect("preview ahead");
    assert_eq!(ahead.ahead_count, Some(2));
    assert_eq!(ahead.branch, "main");
    assert_eq!(ahead.remote, "origin");

    let status = repo.push_current().expect("push to local bare remote");
    assert_eq!(status, "Pushed to origin/main");

    let local_head = repo.head_oid().expect("head").expect("oid");
    let remote_head = run_git(bare.path(), &["rev-parse", "refs/heads/main"]);
    assert_eq!(remote_head.trim(), local_head);

    let synced = repo.push_preview().expect("preview synced");
    assert_eq!(synced.ahead_count, Some(0));

    // New local branch pushes with `-u origin <branch>`.
    run_git(work.path(), &["checkout", "-q", "-b", "feat/topic"]);
    fs::write(work.path().join("topic.txt"), "topic\n").expect("write topic");
    repo.stage_all().expect("stage topic");
    repo.commit_staged("feat: topic").expect("commit topic");

    let topic_preview = repo.push_preview().expect("preview new branch");
    assert_eq!(
        topic_preview,
        PushTarget {
            branch: "feat/topic".to_string(),
            remote: "origin".to_string(),
            ahead_count: None,
        }
    );
    let topic_push = repo.push_current().expect("push new branch");
    assert_eq!(topic_push, "Pushed to origin/feat/topic");
    let topic_head = repo.head_oid().expect("topic head").expect("oid");
    let remote_topic = run_git(bare.path(), &["rev-parse", "refs/heads/feat/topic"]);
    assert_eq!(remote_topic.trim(), topic_head);

    // Detached HEAD is rejected cleanly.
    run_git(work.path(), &["checkout", "-q", "--detach", "HEAD"]);
    let detached_err = repo.push_preview().expect_err("detached HEAD must fail");
    assert!(
        detached_err.to_string().contains("Detached HEAD"),
        "unexpected error: {detached_err}"
    );
}

#[test]
fn push_current_fails_cleanly_without_hanging_when_remote_is_invalid() {
    let missing_path = TempDir::new("missing");
    let bogus_remote = missing_path
        .path()
        .join("does-not-exist.git")
        .to_string_lossy()
        .into_owned();

    let work = TempDir::new("invalid-remote");
    let repo = init_work_repo(work.path());
    run_git(work.path(), &["remote", "add", "origin", &bogus_remote]);

    let err = repo
        .push_current()
        .expect_err("push to invalid remote must fail");
    let msg = err.to_string();
    assert!(!msg.trim().is_empty());
    assert!(
        !msg.contains('\n'),
        "push error should be distilled to a single line: {msg:?}"
    );
}
