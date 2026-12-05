//! Milestone 1 gate: single-hunk staging, revert/undo, and the Git scope engine.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tinydiff::git::{FileStatus, Repo, Scope};
use tinydiff::patch::{
    hunk_patch, revert_hunk, stage_hunk, undo_last, unstage_hunk, PatchError, UndoStack,
};

static COUNTER: AtomicU32 = AtomicU32::new(0);

struct TestRepo {
    dir: PathBuf,
}

impl TestRepo {
    fn new(label: &str) -> Self {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or_default();
        let dir = std::env::temp_dir().join(format!(
            "tinydiff-{label}-{}-{nanos}-{unique}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).expect("create temp repo");
        let repo = Self { dir };
        repo.git(&["init", "-q", "-b", "main"]);
        repo.git(&["config", "user.name", "tinydiff tests"]);
        repo.git(&["config", "user.email", "tests@tinydiff.invalid"]);
        repo.git(&["config", "commit.gpgsign", "false"]);
        repo.git(&["config", "core.autocrlf", "false"]);
        repo
    }

    fn git(&self, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(&self.dir)
            .args(args)
            .output()
            .expect("spawn git");
        assert!(
            output.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    fn write(&self, path: &str, contents: &str) {
        let target = self.dir.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("create parent directory");
        }
        fs::write(target, contents).expect("write file");
    }

    fn write_bytes(&self, path: &str, bytes: &[u8]) {
        let target = self.dir.join(path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).expect("create parent directory");
        }
        fs::write(target, bytes).expect("write file");
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.dir.join(path)).expect("read file")
    }

    fn remove(&self, path: &str) {
        fs::remove_file(self.dir.join(path)).expect("remove file");
    }

    fn exists(&self, path: &str) -> bool {
        self.dir.join(path).exists()
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "-A"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn repo(&self) -> Repo {
        Repo::open(&self.dir).expect("open repository")
    }

    fn index(&self, path: &str) -> String {
        self.git(&["show", &format!(":{path}")])
    }

    fn head(&self, path: &str) -> String {
        self.git(&["show", &format!("HEAD:{path}")])
    }
}

impl Drop for TestRepo {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn numbered_file() -> String {
    (1..=30).map(|line| format!("line {line:02}\n")).collect()
}

/// Rewrite the given 1-based line numbers with a `CHANGED` suffix.
fn edited(text: &str, lines: &[usize]) -> String {
    lines.iter().fold(text.to_string(), |acc, line| {
        acc.replace(
            &format!("line {line:02}\n"),
            &format!("line {line:02} CHANGED\n"),
        )
    })
}

#[test]
fn stage_hunk_accepts_only_the_focused_hunk_of_three() {
    let working = TestRepo::new("stage");
    let base = numbered_file();
    working.write("src/app.rs", &base);
    working.commit("base");

    let modified = edited(&base, &[3, 15, 27]);
    working.write("src/app.rs", &modified);

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan unreviewed");
    assert_eq!(files.len(), 1, "expected one changed file: {files:?}");
    let change = &files[0];
    assert_eq!(change.path, "src/app.rs");
    assert_eq!(change.status, FileStatus::Modified);
    assert_eq!(
        change.hunks.len(),
        3,
        "expected three hunks, got {:?}",
        change
            .hunks
            .iter()
            .map(|hunk| hunk.header())
            .collect::<Vec<_>>()
    );
    assert_eq!(change.added(), 3);
    assert_eq!(change.removed(), 3);

    let patch = hunk_patch(change, 1).expect("build single-hunk patch");
    assert_eq!(
        patch.lines().filter(|line| line.starts_with("@@ ")).count(),
        1
    );

    let applied = stage_hunk(&repo, change, 1).expect("stage hunk 2");
    assert_eq!(applied.hunk_index, 1);
    assert_eq!(applied.path, "src/app.rs");

    let staged = working.git(&["diff", "--cached", "--unified=0"]);
    assert!(staged.contains("line 15 CHANGED"), "staged: {staged}");
    assert!(!staged.contains("line 03 CHANGED"));
    assert!(!staged.contains("line 27 CHANGED"));

    let index = working.index("src/app.rs");
    assert!(index.contains("line 15 CHANGED"));
    assert!(!index.contains("line 03 CHANGED"));
    assert!(index.contains("line 03\n"));

    // The worktree keeps every edit; only the index was touched.
    assert_eq!(working.read("src/app.rs"), modified);

    let remaining = repo.changes(Scope::Unreviewed).expect("rescan unreviewed");
    assert_eq!(remaining[0].hunks.len(), 2);

    let all = repo.changes(Scope::All).expect("scan all");
    assert_eq!(all[0].hunks.len(), 3);
    assert_eq!(all[0].added(), 3);
}

#[test]
fn stale_hunk_revert_aborts_without_touching_the_file() {
    let working = TestRepo::new("stale-hunk");
    let base = numbered_file();
    working.write("src/app.rs", &base);
    working.commit("base");
    working.write("src/app.rs", &edited(&base, &[6, 15, 25]));

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = &files[0];
    assert_eq!(change.hunks.len(), 3);

    // Mutate a context line inside the captured hunk behind the rail's back.
    let moved = edited(&base, &[6, 15, 25]).replace("line 14\n", "line 14 MOVED\n");
    working.write("src/app.rs", &moved);

    let mut undo = UndoStack::new();
    match revert_hunk(&repo, change, 1, &mut undo) {
        Err(PatchError::StaleHunk { path }) => assert_eq!(path, "src/app.rs"),
        other => panic!("expected StaleHunk, got {other:?}"),
    }
    assert_eq!(working.read("src/app.rs"), moved, "file must be untouched");
    assert!(undo.is_empty(), "nothing is recorded for a skipped revert");
}

#[test]
fn revert_hunk_touches_one_hunk_and_undo_restores_it() {
    let working = TestRepo::new("revert");
    let base = numbered_file();
    working.write("src/app.rs", &base);
    working.commit("base");
    let modified = edited(&base, &[3, 15, 27]);
    working.write("src/app.rs", &modified);

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = &files[0];
    assert_eq!(change.hunks.len(), 3);

    let mut undo = UndoStack::new();
    let applied = revert_hunk(&repo, change, 1, &mut undo).expect("revert hunk 2");
    assert_eq!(applied.hunk_index, 1);
    assert_eq!(undo.len(), 1);

    let expected = edited(&base, &[3, 27]);
    assert_eq!(working.read("src/app.rs"), expected);

    let diff = working.git(&["diff", "--unified=0"]);
    assert!(!diff.contains("line 15"));

    let undone = undo_last(&repo, &mut undo).expect("undo revert");
    assert!(undone.is_some());
    assert!(undo.is_empty());
    assert_eq!(working.read("src/app.rs"), modified);

    assert!(undo_last(&repo, &mut undo).expect("empty undo").is_none());
}

#[test]
fn last_commit_scope_reverts_a_single_hunk_after_an_auto_commit() {
    let working = TestRepo::new("auto-commit");
    let base = numbered_file();
    working.write("src/app.rs", &base);
    working.commit("base");

    // Aider-style: edit, stage and commit in one go, emptying the worktree diff.
    let committed = edited(&base, &[3, 27]);
    working.write("src/app.rs", &committed);
    working.commit("aider auto-commit");

    let repo = working.repo();
    assert!(
        repo.changes(Scope::Unreviewed)
            .expect("scan unreviewed")
            .is_empty(),
        "an auto-commit leaves no unstaged diff"
    );

    let files = repo.changes(Scope::LastCommit).expect("scan last commit");
    assert_eq!(files.len(), 1);
    let change = &files[0];
    assert_eq!(change.path, "src/app.rs");
    assert_eq!(change.hunks.len(), 2);
    assert_eq!(change.added(), 2);
    assert_eq!(change.removed(), 2);

    let mut undo = UndoStack::new();
    revert_hunk(&repo, change, 0, &mut undo).expect("revert first committed hunk");

    let expected = edited(&base, &[27]);
    assert_eq!(working.read("src/app.rs"), expected);
    assert_eq!(
        working.git(&["status", "--porcelain"]).trim(),
        "M src/app.rs"
    );
    assert!(working.git(&["diff", "--cached"]).trim().is_empty());

    undo_last(&repo, &mut undo).expect("undo commit revert");
    assert_eq!(working.read("src/app.rs"), working.head("src/app.rs"));
}

#[test]
fn untracked_files_are_listed_and_staged_whole() {
    let working = TestRepo::new("untracked");
    working.write("README.md", "# base\n");
    working.commit("base");
    working.write("notes/todo.md", "alpha\nbeta\n");
    working.write("notes/other.md", "gamma\n");

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    assert_eq!(files.len(), 2, "files: {files:?}");
    let todo = files
        .iter()
        .find(|file| file.path == "notes/todo.md")
        .expect("untracked file listed");
    assert_eq!(todo.status, FileStatus::Untracked);
    assert_eq!(todo.added(), 2);
    assert_eq!(todo.removed(), 0);
    assert_eq!(todo.hunks.len(), 1);

    stage_hunk(&repo, todo, 0).expect("stage untracked file");

    let status = working.git(&["status", "--porcelain"]);
    assert!(status.contains("A  notes/todo.md"), "status: {status}");
    assert!(status.contains("?? notes/other.md"), "status: {status}");

    let remaining = repo.changes(Scope::Unreviewed).expect("rescan");
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].path, "notes/other.md");
}

#[test]
fn reverting_an_untracked_file_is_reversible() {
    let working = TestRepo::new("untracked-revert");
    working.write("README.md", "# base\n");
    working.commit("base");
    working.write("scratch.txt", "alpha\nbeta");

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = &files[0];
    assert_eq!(change.status, FileStatus::Untracked);
    assert!(change.hunks[0].lines.last().expect("hunk lines").no_newline);

    let mut undo = UndoStack::new();
    revert_hunk(&repo, change, 0, &mut undo).expect("revert untracked file");
    assert!(!working.exists("scratch.txt"));

    undo_last(&repo, &mut undo).expect("undo untracked revert");
    assert_eq!(
        fs::read(working.dir.join("scratch.txt")).expect("restored file"),
        b"alpha\nbeta"
    );
}

#[test]
fn binary_and_oversized_files_become_placeholder_rows() {
    let working = TestRepo::new("guards");
    working.write("README.md", "# base\n");
    working.commit("base");

    working.write_bytes("assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00\x00IEND");
    let lockfile = "0123456789abcdef\n".repeat(40_000);
    working.write("package-lock.json", &lockfile);

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");

    let binary = files
        .iter()
        .find(|file| file.path == "assets/logo.png")
        .expect("binary row");
    assert_eq!(binary.status, FileStatus::Binary);
    assert!(binary.hunks.is_empty());
    assert_eq!(binary.note.as_deref(), Some("binary file"));

    let oversized = files
        .iter()
        .find(|file| file.path == "package-lock.json")
        .expect("oversized row");
    assert_eq!(oversized.status, FileStatus::TooLarge);
    assert!(oversized.hunks.is_empty());
    assert!(oversized
        .note
        .as_deref()
        .unwrap_or_default()
        .contains("skipped"));
}

#[test]
fn tracked_binary_and_oversized_files_are_guarded_too() {
    let working = TestRepo::new("tracked-guards");
    working.write_bytes("assets/logo.png", b"\x89PNG\r\n\x1a\n\x00\x00\x00\x00IEND");
    working.write("package-lock.json", &"0123456789abcdef\n".repeat(40_000));
    working.commit("base");

    working.write_bytes(
        "assets/logo.png",
        b"\x89PNG\r\n\x1a\n\x00\x00\x00\x01UPDATED",
    );
    working.write("package-lock.json", &"0123456789abcdef\n".repeat(40_001));

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    assert_eq!(files.len(), 2, "files: {files:?}");

    let binary = files
        .iter()
        .find(|file| file.path == "assets/logo.png")
        .expect("binary row");
    assert_eq!(binary.status, FileStatus::Binary);
    assert!(binary.hunks.is_empty());

    let oversized = files
        .iter()
        .find(|file| file.path == "package-lock.json")
        .expect("lockfile row");
    assert_eq!(oversized.status, FileStatus::TooLarge);
    assert!(oversized.hunks.is_empty());
}

#[test]
fn unborn_head_repositories_scan_without_failing() {
    let working = TestRepo::new("unborn");
    working.write("hello.txt", "one\ntwo\n");
    working.git(&["add", "-A"]);

    let repo = working.repo();
    assert!(repo.is_unborn().expect("head state"));
    assert!(repo.head_oid().expect("head oid").is_none());

    let all = repo.changes(Scope::All).expect("scan all");
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].path, "hello.txt");
    assert_eq!(all[0].status, FileStatus::Added);
    assert_eq!(all[0].added(), 2);

    assert!(repo
        .changes(Scope::LastCommit)
        .expect("scan last commit")
        .is_empty());
    assert!(repo
        .changes(Scope::Unreviewed)
        .expect("scan unreviewed")
        .is_empty());

    working.write("hello.txt", "one\ntwo\nthree\n");
    let unreviewed = repo.changes(Scope::Unreviewed).expect("rescan unreviewed");
    assert_eq!(unreviewed.len(), 1);
    assert_eq!(unreviewed[0].added(), 1);
    assert_eq!(unreviewed[0].removed(), 0);

    let all = repo.changes(Scope::All).expect("rescan all");
    assert_eq!(all[0].added(), 3);
}

#[test]
fn deleted_files_report_removals_and_restore_on_revert() {
    let working = TestRepo::new("deleted");
    let contents = "fn one() {}\nfn two() {}\nfn three() {}\n";
    working.write("src/gone.rs", contents);
    working.commit("base");
    working.remove("src/gone.rs");

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    assert_eq!(files.len(), 1);
    let change = &files[0];
    assert_eq!(change.status, FileStatus::Deleted);
    assert_eq!(change.added(), 0);
    assert_eq!(change.removed(), 3);

    let mut undo = UndoStack::new();
    revert_hunk(&repo, change, 0, &mut undo).expect("restore deleted file");
    assert_eq!(working.read("src/gone.rs"), contents);
    assert!(working.git(&["status", "--porcelain"]).trim().is_empty());

    undo_last(&repo, &mut undo).expect("undo restore");
    assert!(!working.exists("src/gone.rs"));
}

#[test]
fn truncated_untracked_files_are_never_partially_reverted() {
    let working = TestRepo::new("untracked-truncated");
    working.write("README.md", "# base\n");
    working.commit("base");
    let body: String = (1..=2500).map(|line| format!("row {line:04}\n")).collect();
    working.write("huge.txt", &body);

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "huge.txt")
        .expect("truncated file listed");
    assert_eq!(change.status, FileStatus::Untracked);
    assert!(change
        .note
        .as_deref()
        .unwrap_or_default()
        .contains("truncated"));

    let mut undo = UndoStack::new();
    match revert_hunk(&repo, change, 0, &mut undo) {
        Err(PatchError::PartialUntracked { path }) => assert_eq!(path, "huge.txt"),
        other => panic!("expected PartialUntracked, got {other:?}"),
    }
    assert_eq!(working.read("huge.txt"), body);
    assert!(undo.is_empty());
}

#[test]
fn non_utf8_files_are_refused_without_a_stale_message() {
    let working = TestRepo::new("non-utf8");
    working.write("latin.txt", "one\n");
    working.commit("base");
    working.write_bytes("latin.txt", b"caf\xe9 one\ntwo\n");

    let repo = working.repo();
    let files = repo.changes(Scope::Unreviewed).expect("scan");
    let change = files
        .iter()
        .find(|file| file.path == "latin.txt")
        .expect("latin.txt listed");
    assert!(change.non_utf8, "non-UTF-8 files are flagged");

    let mut undo = UndoStack::new();
    match revert_hunk(&repo, change, 0, &mut undo) {
        Err(PatchError::NonUtf8 { path }) => assert_eq!(path, "latin.txt"),
        other => panic!("expected NonUtf8, got {other:?}"),
    }
    match stage_hunk(&repo, change, 0) {
        Err(PatchError::NonUtf8 { path }) => assert_eq!(path, "latin.txt"),
        other => panic!("expected NonUtf8, got {other:?}"),
    }
    assert!(undo.is_empty());
    assert_eq!(
        fs::read(working.dir.join("latin.txt")).expect("read"),
        b"caf\xe9 one\ntwo\n"
    );

    let message = PatchError::NonUtf8 {
        path: "latin.txt".to_string(),
    }
    .to_string();
    assert!(message.contains("not valid UTF-8"), "{message}");
    assert!(!message.contains("changed"), "{message}");
}

#[test]
fn scanning_works_from_a_subdirectory() {
    let working = TestRepo::new("subdir");
    working.write("src/deep/app.rs", "one\n");
    working.commit("base");
    working.write("src/deep/app.rs", "one\ntwo\n");

    let nested = Repo::open(working.dir.join("src/deep")).expect("open nested directory");
    assert_eq!(
        nested.root().canonicalize().expect("root"),
        working.dir.canonicalize().expect("dir")
    );
    let files = nested.changes(Scope::Unreviewed).expect("scan");
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, "src/deep/app.rs");
    assert_eq!(files[0].added(), 1);
}

#[test]
fn staged_scope_lists_only_staged_hunks_and_unstage_reverses_one_hunk() {
    let working = TestRepo::new("staged-scope");
    let mut lines: Vec<String> = (1..=30).map(|n| format!("line {n}")).collect();
    working.write("notes.txt", &(lines.join("\n") + "\n"));
    working.commit("base");

    lines[1] = "line 2 staged".to_string();
    lines[25] = "line 26 unstaged".to_string();
    let edited = lines.join("\n") + "\n";
    working.write("notes.txt", &edited);

    let repo = working.repo();
    let unreviewed = repo.changes(Scope::Unreviewed).expect("unreviewed");
    assert_eq!(unreviewed[0].hunks.len(), 2);

    stage_hunk(&repo, &unreviewed[0], 0).expect("stage first hunk");

    let staged = repo.changes(Scope::Staged).expect("staged");
    assert_eq!(staged.len(), 1);
    assert_eq!(staged[0].hunks.len(), 1);
    assert_eq!(staged[0].added(), 1);

    let still_unreviewed = repo
        .changes(Scope::Unreviewed)
        .expect("unreviewed after stage");
    assert_eq!(still_unreviewed[0].hunks.len(), 1);

    unstage_hunk(&repo, &staged[0], 0).expect("unstage first hunk");
    assert!(repo
        .changes(Scope::Staged)
        .expect("staged after unstage")
        .is_empty());
    let restored_unreviewed = repo
        .changes(Scope::Unreviewed)
        .expect("unreviewed after unstage");
    assert_eq!(restored_unreviewed[0].hunks.len(), 2);
    assert_eq!(working.read("notes.txt"), edited);
}
