//! Persistent revert journal: cross-session undo, untracked files, CLI and pruning.

mod support;

use std::process::Command;

use tinydiff::git::{Repo, Scope};
use tinydiff::patch::{
    journal_entries, journal_len, record_revert, restore_journal, restore_latest_journal,
    revert_hunk, undo_last, UndoAction, UndoStack,
};

fn numbered() -> String {
    (1..=30).map(|line| format!("line {line:02}\n")).collect()
}

fn edited(text: &str, lines: &[usize]) -> String {
    lines.iter().fold(text.to_string(), |acc, line| {
        acc.replace(
            &format!("line {line:02}\n"),
            &format!("line {line:02} CHANGED\n"),
        )
    })
}

#[test]
fn tracked_revert_survives_a_fresh_session_and_the_cli() {
    let fixture = support::repo("journal-tracked");
    let root = fixture.path();
    let base = numbered();
    support::write(root, "src/app.rs", &base);
    support::commit_all(root, "base");
    let working = edited(&base, &[6, 15, 25]);
    support::write(root, "src/app.rs", &working);

    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "src/app.rs")
        .expect("app.rs change");
    let mut stack = UndoStack::new();
    revert_hunk(&repo, change, 1, &mut stack).expect("revert middle hunk");
    assert!(!support::read(root, "src/app.rs").contains("line 15 CHANGED"));

    let entries = journal_entries(&repo);
    assert_eq!(entries.len(), 1, "{entries:?}");
    let id = entries[0].id.clone();
    assert_eq!(journal_len(&repo), 1);

    // A fresh session has an empty in-memory stack and must fall back to disk.
    drop(repo);
    let fresh = Repo::open(root).expect("reopen");
    let mut stack = UndoStack::new();
    assert!(undo_last(&fresh, &mut stack).expect("undo").is_none());
    let restored = restore_latest_journal(&fresh)
        .expect("journal restore")
        .expect("entry");
    assert_eq!(restored.path, "src/app.rs");
    assert_eq!(support::read(root, "src/app.rs"), working);
    assert_eq!(journal_len(&fresh), 0, "entry is marked restored");

    let exe = env!("CARGO_BIN_EXE_tinydiff");
    let listed = Command::new(exe)
        .args(["undo", "--list"])
        .current_dir(root)
        .output()
        .expect("undo --list");
    assert!(listed.status.success());
    let stdout = String::from_utf8_lossy(&listed.stdout);
    assert!(stdout.contains(&id), "{stdout}");
    assert!(stdout.contains("restored"), "{stdout}");

    // Re-revert, then restore by id from the CLI.
    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "src/app.rs")
        .expect("app.rs change");
    let mut stack = UndoStack::new();
    revert_hunk(&repo, change, 1, &mut stack).expect("revert again");
    let id = journal_entries(&repo)
        .into_iter()
        .find(|entry| !entry.restored)
        .expect("pending entry")
        .id;
    drop(repo);

    let restore = Command::new(exe)
        .args(["undo", "--restore", &id])
        .current_dir(root)
        .output()
        .expect("undo --restore");
    assert!(
        restore.status.success(),
        "{}",
        String::from_utf8_lossy(&restore.stderr)
    );
    assert_eq!(support::read(root, "src/app.rs"), working);
    assert!(restore_journal(&Repo::open(root).expect("repo"), &id).is_err());
}

#[test]
fn untracked_revert_restores_the_full_file_from_the_journal() {
    let fixture = support::repo("journal-untracked");
    let root = fixture.path();
    support::write(root, "scratch.txt", "alpha\nbeta");

    let repo = Repo::open(root).expect("repo");
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "scratch.txt")
        .expect("untracked change");
    let mut stack = UndoStack::new();
    revert_hunk(&repo, change, 0, &mut stack).expect("revert untracked");
    assert!(!root.join("scratch.txt").exists());
    drop(repo);

    let fresh = Repo::open(root).expect("reopen");
    restore_latest_journal(&fresh)
        .expect("restore")
        .expect("entry");
    assert_eq!(support::read(root, "scratch.txt"), "alpha\nbeta");
}

#[test]
fn journal_is_pruned_to_the_newest_fifty_entries() {
    let fixture = support::repo("journal-prune");
    let repo = Repo::open(fixture.path()).expect("repo");
    for index in 0..55 {
        record_revert(
            &repo,
            &UndoAction {
                path: "src/app.rs".to_string(),
                patch: format!("dummy patch {index}\n"),
            },
        )
        .expect("record");
    }
    assert_eq!(journal_entries(&repo).len(), 50);
}
