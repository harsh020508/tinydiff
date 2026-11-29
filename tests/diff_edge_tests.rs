//! Diff parser edge cases: renames, CRLF, missing EOF newline and odd paths.

mod support;

use tinydiff::git::{FileStatus, Repo, Scope};
use tinydiff::patch::{revert_hunk, UndoStack};

#[test]
fn rename_is_reported_with_the_new_path() {
    let fixture = support::repo("diff-rename");
    let root = fixture.path();
    support::write(root, "src/old.rs", "fn main() {}\n");
    support::commit_all(root, "add old");
    support::git_ok(root, &["mv", "src/old.rs", "src/new.rs"]);
    support::commit_all(root, "rename");

    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::LastCommit).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path.contains("new.rs"))
        .expect("renamed file");
    assert_eq!(change.status, FileStatus::Renamed);
    if let Some(old) = &change.old_path {
        assert!(old.contains("old.rs"), "{old}");
    }
}

#[test]
fn crlf_lines_revert_without_corrupting_the_file() {
    let fixture = support::repo("diff-crlf");
    let root = fixture.path();
    let base = "alpha\r\nbeta\r\ngamma\r\ndelta\r\nepsilon\r\n";
    support::write(root, "notes.txt", base);
    support::commit_all(root, "crlf base");
    let working = "alpha\r\nBETA\r\ngamma\r\ndelta\r\nepsilon\r\n";
    support::write(root, "notes.txt", working);

    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "notes.txt")
        .expect("notes change");
    let mut stack = UndoStack::new();
    revert_hunk(&repo, change, 0, &mut stack).expect("revert crlf hunk");
    let restored = support::read(root, "notes.txt");
    assert_eq!(restored, base);
    assert!(restored.contains("\r\n"), "CRLF endings must survive");
}

#[test]
fn missing_newline_at_eof_is_preserved_and_revertible() {
    let fixture = support::repo("diff-no-newline");
    let root = fixture.path();
    support::write(root, "tail.txt", "one\ntwo");
    support::commit_all(root, "no newline");
    support::write(root, "tail.txt", "one\ntwo\nthree");

    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "tail.txt")
        .expect("tail change");
    assert!(
        change
            .hunks
            .iter()
            .flat_map(|hunk| &hunk.lines)
            .any(|line| line.no_newline),
        "the missing EOF newline is surfaced"
    );
    let mut stack = UndoStack::new();
    revert_hunk(&repo, change, 0, &mut stack).expect("revert");
    assert_eq!(support::read(root, "tail.txt"), "one\ntwo");
}

#[test]
fn unusual_paths_with_spaces_and_unicode_round_trip() {
    let fixture = support::repo("diff-paths");
    let root = fixture.path();
    let path = "docs/a b — ü.txt";
    support::write(root, path, "plate\n");
    support::commit_all(root, "odd path");
    support::write(root, path, "plate\nupdated\n");

    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == path)
        .expect("unicode path change");
    assert_eq!(change.status, FileStatus::Modified);
    let mut stack = UndoStack::new();
    revert_hunk(&repo, change, 0, &mut stack).expect("revert odd path");
    assert_eq!(support::read(root, path), "plate\n");
}
