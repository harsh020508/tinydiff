//! Beginner commit/push flow: stage all, commit, preview and push locally.

mod support;

use std::path::Path;

use tinydiff::git::{suggest_commit_message, Repo};

fn repo_at(root: &Path) -> Repo {
    Repo::open(root).expect("open repo")
}

#[test]
fn stage_all_then_commit_updates_the_index_and_head() {
    let fixture = support::repo("stage-commit");
    let root = fixture.path();
    support::write(root, "README.md", "base\nupdated\n");
    support::write(root, "notes.md", "new note\n");

    let repo = repo_at(root);
    assert_eq!(repo.staged_file_count().unwrap(), 0);
    assert_eq!(repo.stage_all().unwrap(), 2);
    assert_eq!(repo.staged_file_count().unwrap(), 2);

    let before = support::head_short(root);
    let short_oid = repo.commit_staged("Update docs").expect("commit");
    assert_eq!(short_oid.len(), 7);
    assert_ne!(support::head_short(root), before);
    assert_eq!(repo.staged_file_count().unwrap(), 0);
    assert!(repo.commit_staged("   ").is_err());
}

#[test]
fn suggestions_are_offline_deterministic_and_read_the_staged_diff() {
    let fixture = support::repo("suggest");
    let root = fixture.path();

    support::write(root, "docs/guide.md", "guide\n");
    support::write(root, "CHANGELOG.md", "changes\n");
    let repo = repo_at(root);
    repo.stage_all().unwrap();
    assert_eq!(suggest_commit_message(root, None), "Update documentation");

    support::git_ok(root, &["reset", "-q", "--hard", "HEAD"]);
    support::git_ok(root, &["clean", "-fdq"]);
    support::write(root, "tests/push.rs", "test\n");
    support::write(root, "src/patch_spec.rs", "spec\n");
    let repo = repo_at(root);
    repo.stage_all().unwrap();
    assert_eq!(suggest_commit_message(root, None), "Update tests");

    support::git_ok(root, &["reset", "-q", "--hard", "HEAD"]);
    support::git_ok(root, &["clean", "-fdq"]);
    support::write(root, "src/app.rs", "fn main() {}\n");
    let repo = repo_at(root);
    repo.stage_all().unwrap();
    assert_eq!(suggest_commit_message(root, None), "Update app.rs");

    support::git_ok(root, &["reset", "-q", "--hard", "HEAD"]);
    support::git_ok(root, &["clean", "-fdq"]);
    support::write(root, "one.rs", "one\n");
    support::write(root, "two.rs", "two\n");
    let repo = repo_at(root);
    repo.stage_all().unwrap();
    assert_eq!(suggest_commit_message(root, None), "Update 2 files");
    assert!(suggest_commit_message(root, None).chars().count() < 60);
}

#[test]
fn push_preview_and_push_use_upstream_and_clear_ahead_count() {
    let fixture = support::repo("push");
    let remote = support::bare_repo("push-remote");
    let root = fixture.path();
    support::add_origin(root, remote.path.as_path());

    support::write(root, "feature.txt", "one\n");
    support::commit_all(root, "Add feature");
    support::git_ok(root, &["push", "-q", "-u", "origin", "main"]);

    let repo = repo_at(root);
    let target = repo.push_preview().expect("preview");
    assert_eq!(target.remote, "origin");
    assert_eq!(target.branch, "main");
    assert_eq!(target.ahead, 0);
    assert!(!target.is_new);
    assert_eq!(target.label(), "origin/main");

    support::write(root, "feature.txt", "one\ntwo\n");
    support::commit_all(root, "Extend feature");
    let target = repo.push_preview().expect("preview");
    assert_eq!(target.ahead, 1, "{target:?}");

    assert_eq!(repo.push_current().expect("push"), "Pushed to origin/main");
    assert_eq!(repo.push_preview().unwrap().ahead, 0);
    assert_eq!(
        support::remote_head(remote.path.as_path(), "main"),
        support::head_full(root)
    );
}

#[test]
fn new_branch_preview_reports_ahead_from_all_local_commits() {
    let fixture = support::repo("new-branch");
    let remote = support::bare_repo("new-branch-remote");
    let root = fixture.path();
    support::add_origin(root, remote.path.as_path());

    let target = repo_at(root).push_preview().expect("preview");
    assert_eq!(target.remote, "origin");
    assert_eq!(target.branch, "main");
    assert!(target.is_new);
    assert_eq!(target.ahead, 1);
}

#[test]
fn detached_head_and_missing_remote_are_friendly() {
    let fixture = support::repo("detached");
    let root = fixture.path();
    let oid = support::head_full(root);
    support::git_ok(root, &["checkout", "-q", "--detach", &oid]);
    let error = repo_at(root).push_preview().unwrap_err();
    assert_eq!(error.friendly(), "Detached HEAD — switch to a branch first");

    let fixture = support::repo("no-remote");
    let error = repo_at(fixture.path()).push_preview().unwrap_err();
    assert_eq!(error.friendly(), "No remote configured — add origin first");
}

#[test]
fn non_fast_forward_push_is_friendly_and_never_forces() {
    let fixture = support::repo("rejected");
    let remote = support::bare_repo("rejected-remote");
    let root = fixture.path();
    support::add_origin(root, remote.path.as_path());
    support::git_ok(root, &["push", "-q", "-u", "origin", "main"]);

    let clone_dir = support::unique_dir("rejected-clone");
    let clone = clone_dir.path.join("clone");
    support::git_ok(
        clone_dir.path.as_path(),
        &[
            "clone",
            "-q",
            "-b",
            "main",
            &remote.path.as_path().to_string_lossy(),
            "clone",
        ],
    );
    support::git_ok(&clone, &["config", "user.name", "Tinydiff Test"]);
    support::git_ok(&clone, &["config", "user.email", "test@example.test"]);
    support::git_ok(&clone, &["config", "commit.gpgsign", "false"]);
    support::git_ok(&clone, &["config", "core.autocrlf", "false"]);

    support::write(&clone, "other.txt", "other\n");
    support::commit_all(&clone, "Other change");
    support::git_ok(&clone, &["push", "-q", "origin", "main"]);

    support::write(root, "mine.txt", "mine\n");
    support::commit_all(root, "My change");
    let error = repo_at(root).push_current().unwrap_err();
    assert_eq!(
        error.friendly(),
        "Push rejected — pull or rebase, then press P again"
    );
    assert_eq!(
        support::remote_head(remote.path.as_path(), "main"),
        support::head_full(&clone)
    );
}
