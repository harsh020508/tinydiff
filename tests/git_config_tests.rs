//! Diff parsing must not depend on the user's `diff.*` config (B1, B2).
//!
//! `git diff` runs with `--src-prefix=a/ --dst-prefix=b/`, so a repo with
//! `diff.noprefix` or `diff.mnemonicPrefix` set still lists plain paths and
//! still replays single-hunk patches.

mod support;

use tinydiff::git::{FileChange, FileStatus, Repo, Scope};
use tinydiff::patch::{revert_hunk, stage_hunk, UndoStack};

/// A committed `a.txt` with `two` edited under `config = true`.
fn edited_repo(label: &str, config: &str) -> support::TestRepo {
    let fixture = support::repo(label);
    let root = fixture.path();
    support::write(root, "a.txt", "one\ntwo\nthree\n");
    support::commit_all(root, "add a.txt");
    support::git_ok(root, &["config", config, "true"]);
    support::write(root, "a.txt", "one\nTWO\nthree\n");
    fixture
}

fn edited_change(fixture: &support::TestRepo) -> (Repo, FileChange) {
    let repo = Repo::open(fixture.path()).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "a.txt")
        .expect("a.txt change")
        .clone();
    (repo, change)
}

#[test]
fn revert_ignores_diff_noprefix() {
    let fixture = edited_repo("cfg-noprefix-revert", "diff.noprefix");
    let (repo, change) = edited_change(&fixture);
    assert_eq!(change.status, FileStatus::Modified);
    assert!(!change.non_utf8);

    let mut stack = UndoStack::new();
    revert_hunk(&repo, &change, 0, &mut stack).expect("revert under diff.noprefix");
    assert_eq!(support::read(fixture.path(), "a.txt"), "one\ntwo\nthree\n");
}

#[test]
fn stage_ignores_diff_noprefix() {
    let fixture = edited_repo("cfg-noprefix-stage", "diff.noprefix");
    let (repo, change) = edited_change(&fixture);

    stage_hunk(&repo, &change, 0).expect("stage under diff.noprefix");
    assert_eq!(
        support::git_ok(fixture.path(), &["show", ":a.txt"]),
        "one\nTWO\nthree"
    );
}

#[test]
fn paths_and_revert_ignore_diff_mnemonic_prefix() {
    let fixture = edited_repo("cfg-mnemonic", "diff.mnemonicPrefix");
    let (repo, change) = edited_change(&fixture);
    assert_eq!(change.path, "a.txt");
    assert_eq!(change.old_path.as_deref(), Some("a.txt"));

    let mut stack = UndoStack::new();
    revert_hunk(&repo, &change, 0, &mut stack).expect("revert under diff.mnemonicPrefix");
    assert_eq!(support::read(fixture.path(), "a.txt"), "one\ntwo\nthree\n");
}

#[test]
fn untracked_paths_ignore_diff_mnemonic_prefix() {
    let fixture = support::repo("cfg-mnemonic-untracked");
    let root = fixture.path();
    support::git_ok(root, &["config", "diff.mnemonicPrefix", "true"]);
    support::write(root, "fresh.txt", "new\n");

    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.status == FileStatus::Untracked)
        .expect("untracked file");
    assert_eq!(change.path, "fresh.txt");
}
