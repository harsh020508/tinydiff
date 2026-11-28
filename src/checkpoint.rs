//! Shadow snapshot engine using isolated git plumbing and `refs/tinydiff/...`.
//!
//! Captures working-tree snapshots (tracked + non-ignored untracked files)
//! into a temporary `GIT_INDEX_FILE` and commits them under
//! `refs/tinydiff/turns/<epoch_ms>-<seq>` without ever touching the user's
//! real `HEAD`, `.git/index`, `git log`, or `git stash`.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::git::GitError;

/// Hidden ref prefix for per-turn snapshots.
pub const TURN_REF_PREFIX: &str = "refs/tinydiff/turns/";
/// Hidden ref prefix for pre-rollback safety snapshots.
pub const UNDO_REF_PREFIX: &str = "refs/tinydiff/undo/";
/// Maximum retained turn snapshots per repository.
pub const MAX_TURN_REFS: usize = 20;
/// Maximum retained pre-rollback undo snapshots per repository.
pub const MAX_UNDO_REFS: usize = 5;

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
static REF_SEQ: AtomicU64 = AtomicU64::new(0);

/// Metadata for one shadow checkpoint commit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checkpoint {
    pub oid: String,
    pub tree_oid: String,
    pub ref_name: String,
    pub timestamp_ms: u128,
    pub label: String,
}

/// Unique temporary index file deleted automatically on drop.
struct TempIndex {
    path: PathBuf,
}

impl TempIndex {
    /// Allocate a unique temp index path; optionally seed from `seed_from` if it exists.
    fn new(seed_from: Option<&Path>) -> io::Result<Self> {
        let seq = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let path = std::env::temp_dir().join(format!(
            "tinydiff-index-{}-{nanos}-{seq}",
            std::process::id()
        ));
        if let Some(source) = seed_from {
            if source.is_file() {
                fs::copy(source, &path)?;
            }
        }
        Ok(TempIndex { path })
    }
}

impl Drop for TempIndex {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn epoch_ms() -> u128 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default()
}

fn git_cmd(repo_root: &Path, args: &[&str], index_file: Option<&Path>) -> Command {
    let mut cmd = Command::new("git");
    cmd.current_dir(repo_root)
        .arg("-c")
        .arg("core.quotepath=false")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(index) = index_file {
        cmd.env("GIT_INDEX_FILE", index);
    }
    cmd
}

fn run_git(repo_root: &Path, args: &[&str], index_file: Option<&Path>) -> Result<String, GitError> {
    let output = git_cmd(repo_root, args, index_file)
        .output()
        .map_err(GitError::Spawn)?;
    if !output.status.success() {
        return Err(GitError::Git {
            args: args.iter().map(|s| (*s).to_string()).collect(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn resolve_git_dir(repo_root: &Path) -> Result<PathBuf, GitError> {
    let dot_git = repo_root.join(".git");
    if dot_git.is_dir() {
        return Ok(dot_git);
    }
    let raw = run_git(repo_root, &["rev-parse", "--git-dir"], None)?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(GitError::NotARepo(repo_root.to_path_buf()));
    }
    let path = PathBuf::from(trimmed);
    if path.is_absolute() {
        Ok(path)
    } else {
        Ok(repo_root.join(path))
    }
}

fn lock_or_in_progress(git_dir: &Path) -> Option<&'static str> {
    [
        "index.lock",
        "MERGE_HEAD",
        "REBASE_HEAD",
        "rebase-merge",
        "rebase-apply",
    ]
    .into_iter()
    .find(|entry| git_dir.join(entry).exists())
}

fn sanitize_label(label: &str) -> String {
    let cleaned: String = label
        .trim()
        .chars()
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    if cleaned.is_empty() {
        "manual".to_string()
    } else {
        cleaned
    }
}

fn commit_tree_plumbing(
    repo_root: &Path,
    tree_oid: &str,
    message: &str,
) -> Result<String, GitError> {
    let mut cmd = git_cmd(
        repo_root,
        &[
            "-c",
            "commit.gpgsign=false",
            "commit-tree",
            tree_oid,
            "-m",
            message,
        ],
        None,
    );
    cmd.env("GIT_AUTHOR_NAME", "tinydiff")
        .env("GIT_AUTHOR_EMAIL", "tinydiff@local")
        .env("GIT_COMMITTER_NAME", "tinydiff")
        .env("GIT_COMMITTER_EMAIL", "tinydiff@local");
    let output = cmd.output().map_err(GitError::Spawn)?;
    if !output.status.success() {
        return Err(GitError::Git {
            args: vec!["commit-tree".to_string(), tree_oid.to_string()],
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn snapshot_tree(repo_root: &Path, git_dir: &Path) -> Result<String, GitError> {
    let real_index = git_dir.join("index");
    let temp = TempIndex::new(Some(&real_index))?;
    run_git(repo_root, &["add", "-A"], Some(&temp.path))?;
    let tree_oid = run_git(repo_root, &["write-tree"], Some(&temp.path))?;
    Ok(tree_oid.trim().to_string())
}

fn parse_ref_key(ref_name: &str, prefix: &str) -> (u128, u64) {
    let suffix = ref_name.strip_prefix(prefix).unwrap_or(ref_name);
    let mut parts = suffix.splitn(2, '-');
    let ts = parts
        .next()
        .and_then(|s| s.parse::<u128>().ok())
        .unwrap_or(0);
    let seq = parts
        .next()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0);
    (ts, seq)
}

fn list_refs_under(repo_root: &Path, prefix: &str) -> Result<Vec<Checkpoint>, GitError> {
    let out = run_git(
        repo_root,
        &[
            "for-each-ref",
            "--format=%(refname)%09%(objectname)%09%(tree)%09%(contents:subject)",
            prefix,
        ],
        None,
    )?;
    let mut items = Vec::new();
    for line in out.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let mut cols = line.splitn(4, '\t');
        let ref_name = cols.next().unwrap_or("").trim().to_string();
        let oid = cols.next().unwrap_or("").trim().to_string();
        let tree_oid = cols.next().unwrap_or("").trim().to_string();
        let subject = cols.next().unwrap_or("").trim();
        let label = subject
            .strip_prefix("tinydiff:")
            .unwrap_or(subject)
            .to_string();
        let (timestamp_ms, _) = parse_ref_key(&ref_name, prefix);
        if !ref_name.is_empty() && !oid.is_empty() {
            items.push(Checkpoint {
                oid,
                tree_oid,
                ref_name,
                timestamp_ms,
                label,
            });
        }
    }
    items.sort_by(|a, b| {
        let ka = parse_ref_key(&a.ref_name, prefix);
        let kb = parse_ref_key(&b.ref_name, prefix);
        kb.cmp(&ka).then_with(|| b.ref_name.cmp(&a.ref_name))
    });
    Ok(items)
}

fn prune_refs(repo_root: &Path, prefix: &str, keep: usize) -> Result<(), GitError> {
    let items = list_refs_under(repo_root, prefix)?;
    for stale in items.into_iter().skip(keep) {
        let _ = run_git(repo_root, &["update-ref", "-d", &stale.ref_name], None);
    }
    Ok(())
}

/// Capture a non-invasive shadow snapshot of the current working tree under
/// `refs/tinydiff/turns/<epoch_ms>-<seq>`.
///
/// Returns `Ok(None)` without failing when `.git/index.lock` or a merge/rebase
/// is active. Deduplicates against the latest turn checkpoint when the tree OID
/// is unchanged.
pub fn create_checkpoint(repo_root: &Path, label: &str) -> Result<Option<Checkpoint>, GitError> {
    let git_dir = resolve_git_dir(repo_root)?;
    if lock_or_in_progress(&git_dir).is_some() {
        return Ok(None);
    }

    let tree_oid = snapshot_tree(repo_root, &git_dir)?;
    if let Some(latest) = latest_checkpoint(repo_root)? {
        if latest.tree_oid == tree_oid {
            return Ok(Some(latest));
        }
    }

    let clean_label = sanitize_label(label);
    let message = format!("tinydiff:{clean_label}");
    let oid = commit_tree_plumbing(repo_root, &tree_oid, &message)?;

    let ts = epoch_ms();
    let mut ref_name = String::new();
    for _ in 0..8 {
        let seq = REF_SEQ.fetch_add(1, Ordering::Relaxed);
        let candidate = format!("{TURN_REF_PREFIX}{ts}-{seq}");
        if run_git(repo_root, &["update-ref", &candidate, &oid, ""], None).is_ok() {
            ref_name = candidate;
            break;
        }
    }
    if ref_name.is_empty() {
        let seq = REF_SEQ.fetch_add(1, Ordering::Relaxed);
        ref_name = format!("{TURN_REF_PREFIX}{ts}-{seq}");
        run_git(repo_root, &["update-ref", &ref_name, &oid], None)?;
    }

    prune_refs(repo_root, TURN_REF_PREFIX, MAX_TURN_REFS)?;

    Ok(Some(Checkpoint {
        oid,
        tree_oid,
        ref_name,
        timestamp_ms: ts,
        label: clean_label,
    }))
}

/// List turn checkpoints sorted newest-first.
pub fn list_checkpoints(repo_root: &Path) -> Result<Vec<Checkpoint>, GitError> {
    list_refs_under(repo_root, TURN_REF_PREFIX)
}

/// Return the newest turn checkpoint, if any.
pub fn latest_checkpoint(repo_root: &Path) -> Result<Option<Checkpoint>, GitError> {
    Ok(list_checkpoints(repo_root)?.into_iter().next())
}

fn create_undo_snapshot(repo_root: &Path, git_dir: &Path) -> Result<String, GitError> {
    let tree_oid = snapshot_tree(repo_root, git_dir)?;
    let oid = commit_tree_plumbing(repo_root, &tree_oid, "tinydiff:undo")?;
    let ts = epoch_ms();
    let primary = format!("{UNDO_REF_PREFIX}{ts}");
    if run_git(repo_root, &["update-ref", &primary, &oid, ""], None).is_err() {
        let seq = REF_SEQ.fetch_add(1, Ordering::Relaxed);
        let fallback = format!("{UNDO_REF_PREFIX}{ts}-{seq}");
        run_git(repo_root, &["update-ref", &fallback, &oid], None)?;
    }
    prune_refs(repo_root, UNDO_REF_PREFIX, MAX_UNDO_REFS)?;
    Ok(oid)
}

fn list_null_delimited(repo_root: &Path, args: &[&str]) -> Result<Vec<String>, GitError> {
    let out = run_git(repo_root, args, None)?;
    Ok(out
        .split('\0')
        .filter(|item| !item.is_empty())
        .map(ToString::to_string)
        .collect())
}

fn prune_empty_parents(repo_root: &Path, rel_path: &str) {
    let mut current = repo_root.join(rel_path);
    while let Some(parent) = current.parent() {
        if parent == repo_root || !parent.starts_with(repo_root) {
            break;
        }
        if parent.file_name().is_some_and(|n| n == ".git") {
            break;
        }
        if fs::remove_dir(parent).is_err() {
            break;
        }
        current = parent.to_path_buf();
    }
}

/// Restore the working tree to `target_oid` without mutating `.git/index` or
/// touching `.gitignore`d files.
pub fn restore_tree_from_oid(repo_root: &Path, target_oid: &str) -> Result<(), GitError> {
    let git_dir = resolve_git_dir(repo_root)?;
    if let Some(reason) = lock_or_in_progress(&git_dir) {
        return Err(GitError::Io(io::Error::other(format!(
            "cannot restore tree while {reason} is present"
        ))));
    }

    let target_spec = format!("{target_oid}^{{tree}}");
    run_git(repo_root, &["rev-parse", "--verify", &target_spec], None)?;

    let current_files = list_null_delimited(
        repo_root,
        &[
            "ls-files",
            "--cached",
            "--others",
            "--exclude-standard",
            "-z",
        ],
    )?;
    let target_files = list_null_delimited(
        repo_root,
        &["ls-tree", "-r", "--name-only", "-z", target_oid],
    )?;
    let target_set: HashSet<&str> = target_files.iter().map(String::as_str).collect();

    // Remove non-ignored working-tree files that did not exist in `target_oid`
    // before checking out target files so file/directory swaps cannot collide.
    for rel in &current_files {
        if !target_set.contains(rel.as_str()) {
            let full = repo_root.join(rel);
            match fs::remove_file(&full) {
                Ok(()) => prune_empty_parents(repo_root, rel),
                Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                Err(err) => return Err(GitError::Io(err)),
            }
        }
    }

    if !target_files.is_empty() {
        let temp = TempIndex::new(None)?;
        run_git(repo_root, &["read-tree", target_oid], Some(&temp.path))?;
        run_git(repo_root, &["checkout-index", "-a", "-f"], Some(&temp.path))?;
    }

    Ok(())
}

/// Safely roll back the working tree to `target_oid` while saving a
/// pre-rollback safety snapshot under `refs/tinydiff/undo/<epoch_ms>`.
///
/// Returns the saved safety-undo OID so `u` can restore the pre-rollback state.
pub fn rollback_to_checkpoint(repo_root: &Path, target_oid: &str) -> Result<String, GitError> {
    let git_dir = resolve_git_dir(repo_root)?;
    if let Some(reason) = lock_or_in_progress(&git_dir) {
        return Err(GitError::Io(io::Error::other(format!(
            "cannot rollback while {reason} is present"
        ))));
    }

    let target_spec = format!("{target_oid}^{{tree}}");
    run_git(repo_root, &["rev-parse", "--verify", &target_spec], None)?;

    let safety_oid = create_undo_snapshot(repo_root, &git_dir)?;
    restore_tree_from_oid(repo_root, target_oid)?;
    Ok(safety_oid)
}
