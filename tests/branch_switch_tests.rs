//! Integration tests for local branch switching, carrying edits, and `.env` guards.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tinydiff::git::Repo;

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
            "tinydiff-branch-{label}-{}-{nanos}-{unique}",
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
    fs::write(dir.join("app.txt"), "base line\n").expect("write app.txt");
    run_git(dir, &["add", "-A"]);
    run_git(dir, &["commit", "-q", "-m", "chore: base"]);
    Repo::open(dir).expect("open repo")
}

#[test]
fn list_local_branches_returns_sorted_branches_and_current() {
    let tmp = TempDir::new("list");
    let repo = init_work_repo(tmp.path());

    assert_eq!(repo.list_local_branches().expect("list"), vec!["main"]);
    assert_eq!(repo.current_branch().expect("cur").as_deref(), Some("main"));

    run_git(tmp.path(), &["branch", "zeta"]);
    run_git(tmp.path(), &["branch", "alpha"]);

    assert_eq!(
        repo.list_local_branches().expect("list all"),
        vec!["alpha", "main", "zeta"]
    );
    assert_eq!(repo.current_branch().expect("cur").as_deref(), Some("main"));
}

#[test]
fn switch_branch_switches_cleanly_and_rejects_already_active() {
    let tmp = TempDir::new("switch-clean");
    let repo = init_work_repo(tmp.path());

    run_git(tmp.path(), &["checkout", "-q", "-b", "feat/ui"]);
    fs::write(tmp.path().join("feature.txt"), "feature only\n").expect("write feature");
    repo.stage_all().expect("stage");
    repo.commit_staged("feat: add feature.txt").expect("commit");

    run_git(tmp.path(), &["checkout", "-q", "main"]);
    assert!(!tmp.path().join("feature.txt").exists());

    let msg = repo.switch_branch("feat/ui", false).expect("switch");
    assert_eq!(msg, "Switched to feat/ui");
    assert_eq!(
        repo.current_branch().expect("cur").as_deref(),
        Some("feat/ui")
    );
    assert!(tmp.path().join("feature.txt").exists());

    let same_err = repo
        .switch_branch("feat/ui", false)
        .expect_err("already active must error cleanly");
    assert_eq!(same_err.to_string(), "Already on feat/ui");
}

#[test]
fn switch_branch_preserves_conflicts_and_carries_non_conflicting_edits() {
    let tmp = TempDir::new("switch-dirty");
    let repo = init_work_repo(tmp.path());

    // Branch `other` diverges on `shared.txt`.
    run_git(tmp.path(), &["checkout", "-q", "-b", "other"]);
    fs::write(tmp.path().join("shared.txt"), "other version\n").expect("write shared");
    repo.stage_all().expect("stage shared");
    repo.commit_staged("feat: add shared on other")
        .expect("commit shared");

    // Back to `main`, create a conflicting untracked `shared.txt` and switch with carry=false.
    run_git(tmp.path(), &["checkout", "-q", "main"]);
    fs::write(tmp.path().join("shared.txt"), "local uncommitted edit\n")
        .expect("write local shared");

    let conflict_err = repo
        .switch_branch("other", false)
        .expect_err("conflicting local file must fail cleanly");
    assert!(!conflict_err.to_string().is_empty());
    assert_eq!(
        repo.current_branch().expect("still on main").as_deref(),
        Some("main")
    );
    assert_eq!(
        fs::read_to_string(tmp.path().join("shared.txt")).expect("read shared"),
        "local uncommitted edit\n",
        "local edits must never be discarded"
    );

    // Non-conflicting edit in `app.txt` carries over cleanly when `carry_changes = true`.
    fs::remove_file(tmp.path().join("shared.txt")).expect("remove conflict file");
    fs::write(tmp.path().join("app.txt"), "carried modification\n").expect("modify app.txt");
    let carried = repo
        .switch_branch("other", true)
        .expect("carry non-conflicting modification");
    assert_eq!(carried, "Switched to other");
    assert_eq!(
        repo.current_branch().expect("on other").as_deref(),
        Some("other")
    );
    assert_eq!(
        fs::read_to_string(tmp.path().join("app.txt")).expect("read carried app.txt"),
        "carried modification\n"
    );
}

#[test]
fn unignored_env_detection_flags_secrets_and_ignores_templates_and_gitignore() {
    let tmp = TempDir::new("env-guard");
    let repo = init_work_repo(tmp.path());

    fs::write(tmp.path().join(".gitignore"), ".env.ignored\nconfig/.env\n")
        .expect("write gitignore");
    fs::write(tmp.path().join(".env"), "API_KEY=secret\n").expect("write .env");
    fs::write(tmp.path().join(".env.local"), "LOCAL_SECRET=1\n").expect("write .env.local");
    fs::write(tmp.path().join(".env.ignored"), "SAFE_IGNORED=1\n").expect("write .env.ignored");
    fs::create_dir_all(tmp.path().join("config")).expect("create config dir");
    fs::write(tmp.path().join("config/.env"), "IGNORED_SUB=1\n").expect("write config/.env");

    // Templates must never be flagged.
    fs::write(tmp.path().join(".env.example"), "API_KEY=\n").expect("write example");
    fs::write(tmp.path().join(".env.sample"), "API_KEY=\n").expect("write sample");
    fs::write(tmp.path().join(".env.template"), "API_KEY=\n").expect("write template");
    fs::write(tmp.path().join(".env.dist"), "API_KEY=\n").expect("write dist");

    let found = repo.find_unignored_env_paths().expect("scan unignored env");
    assert_eq!(found, vec![".env", ".env.local"]);
    assert!(repo
        .find_staged_unignored_env_paths()
        .expect("staged before add")
        .is_empty());

    // Staging stages unignored `.env` and `.env.local`, and `find_staged_unignored_env_paths` flags them.
    repo.stage_all().expect("stage all");
    let staged = repo
        .find_staged_unignored_env_paths()
        .expect("staged unignored env");
    assert_eq!(staged, vec![".env", ".env.local"]);
    assert!(repo
        .find_unignored_env_paths()
        .expect("unstaged after add")
        .is_empty());
}
