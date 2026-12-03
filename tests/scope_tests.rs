//! Review scopes in a repository without commits (B4).

mod support;

use tinydiff::git::{FileStatus, Repo, Scope};

#[test]
fn all_scope_lists_untracked_files_before_the_first_commit() {
    let dir = support::unique_dir("scope-unborn");
    let root = dir.path.clone();
    support::git_ok(&root, &["init", "-q"]);
    support::git_ok(&root, &["config", "user.name", "Tinydiff Test"]);
    support::git_ok(&root, &["config", "user.email", "test@example.test"]);
    support::write(&root, "fresh.txt", "hello\n");

    let repo = Repo::open(&root).expect("repo");
    assert!(repo.is_unborn().expect("unborn head"));

    let unreviewed = repo.changes(Scope::Unreviewed).expect("scan unreviewed");
    assert_eq!(unreviewed.len(), 1);
    assert_eq!(unreviewed[0].path, "fresh.txt");
    assert_eq!(unreviewed[0].status, FileStatus::Untracked);

    let all = repo.changes(Scope::All).expect("scan all");
    assert_eq!(all.len(), 1, "All is not blank before the first commit");
    assert_eq!(all[0].path, "fresh.txt");
    assert_eq!(all[0].status, FileStatus::Untracked);

    let last = repo.changes(Scope::LastCommit).expect("scan last commit");
    assert!(last.is_empty());

    let staged_empty = repo.changes(Scope::Staged).expect("scan staged empty");
    assert!(staged_empty.is_empty());

    support::git_ok(&root, &["add", "fresh.txt"]);
    let staged = repo.changes(Scope::Staged).expect("scan staged unborn");
    assert_eq!(staged.len(), 1);
    assert_eq!(staged[0].path, "fresh.txt");
    assert_eq!(staged[0].status, FileStatus::Added);

    let turn = repo.changes(Scope::Turn).expect("scan turn");
    assert_eq!(turn.len(), 1);
    assert!(
        turn[0]
            .note
            .as_deref()
            .unwrap_or_default()
            .contains("checkpoint"),
        "{:?}",
        turn[0].note
    );
}
