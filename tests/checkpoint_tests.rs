//! Phase 1 gate: shadow checkpoint engine — capture, dedup, prune, skip, rollback.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use tinydiff::checkpoint;
use tinydiff::git::Repo;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_repo(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or_default();
    let dir = std::env::temp_dir().join(format!(
        "tinydiff-checkpoint-{label}-{nanos}-{unique}-{pid}",
        pid = std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp repo");
    Command::new("git")
        .arg("-c")
        .arg("init.defaultBranch=main")
        .arg("init")
        .arg("-q")
        .current_dir(&dir)
        .status()
        .expect("git init");
    dir
}

fn write_file(repo: &Path, path: &str, contents: &str) {
    let target = repo.join(path);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).expect("parent dir");
    }
    fs::write(target, contents).expect("write file");
}

fn commit_all(repo: &Path, message: &str) {
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("add")
        .arg("-A")
        .status()
        .expect("git add");
    Command::new("git")
        .arg("-C")
        .arg(repo)
        .arg("commit")
        .arg("-q")
        .arg("-m")
        .arg(message)
        .status()
        .expect("git commit");
}

fn git_status(repo: &Path) -> String {
    String::from_utf8_lossy(
        &Command::new("git")
            .arg("-C")
            .arg(repo)
            .arg("status")
            .arg("--porcelain")
            .output()
            .expect("git status")
            .stdout,
    )
    .into_owned()
}

fn git_cmd(repo: &Path, args: &[&str]) -> String {
    String::from_utf8_lossy(
        &Command::new("git")
            .arg("-C")
            .arg(repo)
            .args(args)
            .output()
            .expect("git command")
            .stdout,
    )
    .into_owned()
}

// ---------------------------------------------------------------------------
// 1. Shadow checkpoint captures dirty tracked + untracked files without
//    altering real HEAD, .git/index, or git status.
// ---------------------------------------------------------------------------

#[test]
fn checkpoint_captures_dirty_tracked_and_untracked_without_mutation() {
    let repo = temp_repo("capture");
    write_file(&repo, "README.md", "# base\n");
    commit_all(&repo, "base");

    write_file(&repo, "README.md", "# base\n# changed\n");
    write_file(&repo, "new.txt", "untracked\n");

    let status_before = git_status(&repo);
    assert!(!status_before.trim().is_empty(), "expected dirty status");

    let head_before = git_cmd(&repo, &["rev-parse", "HEAD"]);
    let index_before = fs::read(repo.join(".git/index"))
        .expect("read index")
        .to_vec();

    let cp = checkpoint::create_checkpoint(&repo, "test").expect("create checkpoint");
    let Some(cp) = cp else {
        panic!("expected a checkpoint");
    };

    let head_after = git_cmd(&repo, &["rev-parse", "HEAD"]);
    assert_eq!(head_before, head_after, "HEAD must not move");

    let index_after = fs::read(repo.join(".git/index")).expect("read index");
    assert_eq!(index_before, index_after, "real index must not change");

    let status_after = git_status(&repo);
    assert_eq!(status_before, status_after, "git status must not change");

    // The checkpoint ref must resolve to the commit oid.
    let ref_oid = git_cmd(&repo, &["rev-parse", &cp.ref_name]);
    assert!(
        ref_oid.starts_with(&cp.oid),
        "checkpoint ref must resolve: {} -> {:?}",
        cp.ref_name,
        ref_oid
    );

    let commit_msg = git_cmd(&repo, &["log", "-1", "--format=%s", &cp.oid]);
    assert!(
        commit_msg.contains("tinydiff:test"),
        "commit message: {commit_msg}"
    );

    let tree_files = git_cmd(&repo, &["ls-tree", "-r", "--name-only", &cp.oid]);
    let tree_set: HashSet<_> = tree_files.lines().collect();
    assert!(tree_set.contains("README.md"), "tree: {tree_files}");
    assert!(tree_set.contains("new.txt"), "tree: {tree_files}");

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------
// 2. Works in a temp repo with NO user.name / user.email.
// ---------------------------------------------------------------------------

#[test]
fn checkpoint_works_without_user_config() {
    let repo = temp_repo("no-user");
    write_file(&repo, "hello.txt", "hello\n");
    commit_all(&repo, "base");
    write_file(&repo, "hello.txt", "hello\nworld\n");

    // Verify there is no LOCAL user.name set (global may exist).
    let local_user_name = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .arg("config")
        .arg("--local")
        .arg("user.name")
        .output()
        .expect("git config --local user.name");
    assert!(
        !local_user_name.status.success(),
        "local user.name should not be set"
    );

    // Verify the commit-tree plumbing works without user config by checking
    // that the checkpoint commit was created with tinydiff author/committer.
    let cp = checkpoint::create_checkpoint(&repo, "no-user-test")
        .expect("create checkpoint without user config")
        .expect("checkpoint must succeed without user.name/email");

    let commit_msg = git_cmd(&repo, &["log", "-1", "--format=%an", &cp.oid]);
    assert_eq!(commit_msg.trim(), "tinydiff", "author must be tinydiff");
    let committer = git_cmd(&repo, &["log", "-1", "--format=%cn", &cp.oid]);
    assert_eq!(committer.trim(), "tinydiff", "committer must be tinydiff");

    let cp = checkpoint::create_checkpoint(&repo, "no-user-test")
        .expect("create checkpoint without user config");
    assert!(
        cp.is_some(),
        "checkpoint must succeed without user.name/email"
    );

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------
// 3. Skips cleanly when .git/index.lock exists.
// ---------------------------------------------------------------------------

#[test]
fn checkpoint_skips_when_index_lock_exists() {
    let repo = temp_repo("lock");
    write_file(&repo, "README.md", "# base\n");
    commit_all(&repo, "base");

    fs::write(repo.join(".git/index.lock"), b"locked").expect("write lock");

    let result = checkpoint::create_checkpoint(&repo, "should-skip");
    assert!(result.is_ok(), "must not error");
    assert!(
        result.unwrap().is_none(),
        "must return None when index.lock exists"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn checkpoint_skips_when_merge_or_rebase_state_exists() {
    for state in &["MERGE_HEAD", "REBASE_HEAD", "rebase-merge", "rebase-apply"] {
        let repo = temp_repo("state");
        write_file(&repo, "README.md", "# base\n");
        commit_all(&repo, "base");

        fs::write(repo.join(format!(".git/{state}")), b"active").expect("write state");

        let result = checkpoint::create_checkpoint(&repo, "skip");
        assert!(result.is_ok());
        assert!(result.unwrap().is_none(), "skip {state}");

        let _ = fs::remove_dir_all(&repo);
    }
}

// ---------------------------------------------------------------------------
// 4. Prunes turn refs past the 20-checkpoint cap.
// ---------------------------------------------------------------------------

#[test]
fn checkpoint_prunes_past_twenty_turn_refs() {
    let repo = temp_repo("prune");
    write_file(&repo, "README.md", "# base\n");
    commit_all(&repo, "base");

    for i in 0..25 {
        write_file(&repo, "README.md", &format!("# base\n# edit {i}\n"));
        let cp =
            checkpoint::create_checkpoint(&repo, &format!("edit-{i}")).expect("create checkpoint");
        assert!(cp.is_some(), "checkpoint {i} must succeed");
    }

    let refs = checkpoint::list_checkpoints(&repo).expect("list checkpoints");
    assert!(
        refs.len() <= 20,
        "must prune to at most 20, got {len}",
        len = refs.len()
    );
    assert_eq!(refs.len(), 20, "expected exactly 20 after pruning");

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn checkpoint_prunes_past_five_undo_refs() {
    let repo = temp_repo("undo-prune");
    write_file(&repo, "README.md", "# base\n");
    commit_all(&repo, "base");
    write_file(&repo, "README.md", "# base\n# edit\n");
    checkpoint::create_checkpoint(&repo, "edit")
        .expect("checkpoint")
        .expect("exists");

    for _ in 0..6 {
        let cp = checkpoint::latest_checkpoint(&repo)
            .expect("latest")
            .expect("exists");
        let _ = checkpoint::rollback_to_checkpoint(&repo, &cp.oid);
        write_file(&repo, "README.md", "# base\n# edit\n");
    }

    let undo_out = Command::new("git")
        .arg("-C")
        .arg(&repo)
        .arg("for-each-ref")
        .arg("--format=%(refname)")
        .arg("refs/tinydiff/undo/")
        .output()
        .expect("for-each-ref");
    let undo_text = String::from_utf8_lossy(&undo_out.stdout);
    let undo_refs: Vec<_> = undo_text.lines().filter(|l| !l.is_empty()).collect();
    assert!(
        undo_refs.len() <= 5,
        "must prune undo refs to at most 5, got {len}",
        len = undo_refs.len()
    );

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------
// 5. Scope::Turn shows ONLY post-checkpoint edits/new files and hides
//    unchanged pre-existing dirty files.
// ---------------------------------------------------------------------------

#[test]
fn turn_scope_shows_only_post_checkpoint_changes() {
    let repo = temp_repo("turn-scope");
    write_file(&repo, "base.txt", "original\n");
    commit_all(&repo, "base");

    write_file(&repo, "pre.txt", "pre-checkpoint dirty\n");

    let _ = checkpoint::create_checkpoint(&repo, "turn-baseline")
        .expect("checkpoint")
        .expect("exists");

    write_file(&repo, "base.txt", "original\nmodified\n");
    write_file(&repo, "new-after.txt", "new file after checkpoint\n");
    fs::remove_file(repo.join("pre.txt")).expect("remove pre.txt");

    let repo_obj = Repo::open(&repo).expect("open repo");

    let unreviewed = repo_obj
        .changes(tinydiff::git::Scope::Unreviewed)
        .expect("unreviewed");
    let unreviewed_paths: HashSet<_> = unreviewed.iter().map(|f| f.path.as_str()).collect();
    assert!(unreviewed_paths.contains("base.txt"));
    assert!(unreviewed_paths.contains("new-after.txt"));
    // `pre.txt` was untracked before the checkpoint, so its deletion is only
    // visible relative to the checkpoint tree (Scope::Turn), not plain `git diff`.
    assert!(!unreviewed_paths.contains("pre.txt"));

    let turn = repo_obj.changes(tinydiff::git::Scope::Turn).expect("turn");
    let turn_paths: HashSet<_> = turn.iter().map(|f| f.path.as_str()).collect();

    assert!(turn_paths.contains("base.txt"), "turn: {:?}", turn_paths);
    assert!(
        turn_paths.contains("new-after.txt"),
        "turn: {:?}",
        turn_paths
    );
    assert!(turn_paths.contains("pre.txt"), "turn: {:?}", turn_paths);

    let base_change = turn
        .iter()
        .find(|f| f.path == "base.txt")
        .expect("base.txt in turn");
    assert_eq!(base_change.status, tinydiff::git::FileStatus::Modified);
    assert!(base_change.added() > 0);

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn turn_scope_empty_when_no_checkpoint() {
    let repo = temp_repo("turn-empty");
    write_file(&repo, "dirty.txt", "dirty\n");

    let repo_obj = Repo::open(&repo).expect("open repo");
    let turn = repo_obj.changes(tinydiff::git::Scope::Turn).expect("turn");

    assert_eq!(turn.len(), 1);
    assert_eq!(turn[0].path, ".tinydiff-turn");
    assert!(
        turn[0]
            .note
            .as_deref()
            .unwrap_or_default()
            .contains("No turn checkpoint yet"),
        "note: {:?}",
        turn[0].note
    );

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------
// 6. rollback_to_checkpoint restores modified/deleted files, removes new
//    files created during the turn, preserves pre-turn dirty files AND
//    .gitignore'd files, and `u` restores the pre-rollback state.
// ---------------------------------------------------------------------------

#[test]
fn rollback_restores_modified_deletes_new_preserves_ignored() {
    let repo = temp_repo("rollback");
    write_file(&repo, "base.txt", "original\n");
    write_file(&repo, "ignored.txt", "should stay ignored\n");
    fs::write(repo.join(".gitignore"), "ignored.txt\n").expect("gitignore");
    commit_all(&repo, "base");

    write_file(&repo, "pre-dirty.txt", "pre-turn dirty\n");

    let cp = checkpoint::create_checkpoint(&repo, "turn-start")
        .expect("checkpoint")
        .expect("exists");

    write_file(&repo, "base.txt", "original\nmodified during turn\n");
    fs::remove_file(repo.join("pre-dirty.txt")).expect("remove pre-dirty");
    write_file(&repo, "new-during-turn.txt", "new file\n");

    assert!(repo.join("base.txt").exists());
    assert!(repo.join("new-during-turn.txt").exists());
    assert!(!repo.join("pre-dirty.txt").exists());

    let safety_oid = checkpoint::rollback_to_checkpoint(&repo, &cp.oid).expect("rollback");

    let base_content = fs::read_to_string(repo.join("base.txt")).expect("read base");
    assert_eq!(
        base_content.replace("\r\n", "\n"),
        "original\n",
        "base.txt should be restored"
    );

    assert!(
        !repo.join("new-during-turn.txt").exists(),
        "new file must be removed"
    );

    assert!(
        repo.join("pre-dirty.txt").exists(),
        "pre-turn file should be restored"
    );

    assert!(
        repo.join("ignored.txt").exists(),
        "ignored file must be preserved"
    );

    checkpoint::restore_tree_from_oid(&repo, &safety_oid).expect("undo rollback");

    let base_after_undo = fs::read_to_string(repo.join("base.txt")).expect("read base");
    assert_eq!(
        base_after_undo.replace("\r\n", "\n"),
        "original\nmodified during turn\n",
        "undo should restore pre-rollback state"
    );

    assert!(
        repo.join("new-during-turn.txt").exists(),
        "undo should restore new file"
    );

    assert!(
        !repo.join("pre-dirty.txt").exists(),
        "undo should restore deleted pre-turn file state"
    );

    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn rollback_errors_cleanly_when_index_lock_exists() {
    let repo = temp_repo("rollback-lock");
    write_file(&repo, "README.md", "# base\n");
    commit_all(&repo, "base");
    let cp = checkpoint::create_checkpoint(&repo, "cp")
        .expect("checkpoint")
        .expect("exists");

    fs::write(repo.join(".git/index.lock"), b"locked").expect("write lock");

    let result = checkpoint::rollback_to_checkpoint(&repo, &cp.oid);
    assert!(result.is_err(), "must error when index.lock exists");

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------
// Dedup: creating a checkpoint with the same tree returns the existing one.
// ---------------------------------------------------------------------------

#[test]
fn checkpoint_deduplicates_unchanged_tree() {
    let repo = temp_repo("dedup");
    write_file(&repo, "README.md", "# base\n");
    commit_all(&repo, "base");

    let first = checkpoint::create_checkpoint(&repo, "first")
        .expect("first")
        .expect("exists");
    let second = checkpoint::create_checkpoint(&repo, "second")
        .expect("second")
        .expect("exists");

    assert_eq!(first.oid, second.oid, "dedup: same tree oid");
    assert_eq!(first.ref_name, second.ref_name, "dedup: same existing ref");

    let _ = fs::remove_dir_all(&repo);
}

// ---------------------------------------------------------------------------
// Works in a worktree (git dir is not .git).
// ---------------------------------------------------------------------------

#[test]
fn checkpoint_works_in_worktree() {
    let main_repo = temp_repo("worktree-main");
    write_file(&main_repo, "README.md", "# main\n");
    commit_all(&main_repo, "base");

    let worktree_dir = main_repo.join("worktree");
    Command::new("git")
        .arg("-C")
        .arg(&main_repo)
        .arg("worktree")
        .arg("add")
        .arg(&worktree_dir)
        .arg("HEAD")
        .status()
        .expect("git worktree add");

    write_file(&worktree_dir, "wt.txt", "worktree file\n");

    let _cp = checkpoint::create_checkpoint(&worktree_dir, "worktree-checkpoint")
        .expect("checkpoint in worktree")
        .expect("exists");

    Command::new("git")
        .arg("-C")
        .arg(&main_repo)
        .arg("worktree")
        .arg("remove")
        .arg(&worktree_dir)
        .arg("--force")
        .status()
        .expect("git worktree remove");

    let _ = fs::remove_dir_all(&main_repo);
}
