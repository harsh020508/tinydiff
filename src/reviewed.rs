//! Persistent reviewed-hunk marks stored under `<git_dir>/tinydiff/reviewed`.
//!
//! Pressing `r` on a hunk toggles its deterministic content hash in this store
//! so "I already looked at this" state survives restarts without touching Git's
//! index. Editing a hunk changes its hash, automatically marking it unreviewed.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::Path;

use crate::git::{Hunk, LineKind};

const REVIEWED_FILE: &str = "tinydiff/reviewed";

/// Deterministic 128-bit FNV-1a hash of a hunk's path, header, and lines.
pub fn hunk_hash(path: &str, hunk: &Hunk) -> String {
    const OFFSET: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
    const PRIME: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;
    let mut hash = OFFSET;
    let mut feed = |bytes: &[u8]| {
        for &byte in bytes {
            hash ^= u128::from(byte);
            hash = hash.wrapping_mul(PRIME);
        }
    };
    feed(path.as_bytes());
    feed(b"\0");
    feed(hunk.header().as_bytes());
    feed(b"\0");
    for line in &hunk.lines {
        let tag = match line.kind {
            LineKind::Add => b"+",
            LineKind::Remove => b"-",
            LineKind::Context => b" ",
        };
        feed(tag);
        feed(line.content.as_bytes());
        feed(b"\n");
    }
    format!("{hash:032x}")
}

/// Set of reviewed hunk hashes for one repository.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewedStore {
    hashes: HashSet<String>,
}

impl ReviewedStore {
    /// Load `<git_dir>/tinydiff/reviewed` if present; non-repos return an empty store.
    pub fn load(repo_root: &Path) -> Self {
        let Ok(git_dir) = crate::push_lock::git_dir(repo_root) else {
            return Self::default();
        };
        let path = git_dir.join(REVIEWED_FILE);
        let Ok(body) = fs::read_to_string(path) else {
            return Self::default();
        };
        let hashes = body
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(ToString::to_string)
            .collect();
        Self { hashes }
    }

    /// Persist the reviewed hashes atomically under `<git_dir>/tinydiff/reviewed`.
    pub fn save(&self, repo_root: &Path) -> io::Result<()> {
        let git_dir = crate::push_lock::git_dir(repo_root)
            .map_err(|err| io::Error::other(format!("cannot resolve git dir: {err}")))?;
        let target = git_dir.join(REVIEWED_FILE);
        let Some(parent) = target.parent() else {
            return Ok(());
        };
        fs::create_dir_all(parent)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }

        let mut sorted: Vec<&str> = self.hashes.iter().map(String::as_str).collect();
        sorted.sort_unstable();
        let mut content = sorted.join("\n");
        if !content.is_empty() {
            content.push('\n');
        }

        let tmp = parent.join(format!("reviewed.tmp.{}", std::process::id()));
        fs::write(&tmp, content.as_bytes())?;
        if target.exists() {
            let _ = fs::remove_file(&target);
        }
        fs::rename(&tmp, &target)?;
        Ok(())
    }

    pub fn contains(&self, hash: &str) -> bool {
        self.hashes.contains(hash)
    }

    pub fn is_empty(&self) -> bool {
        self.hashes.is_empty()
    }

    pub fn len(&self) -> usize {
        self.hashes.len()
    }

    /// Toggle `hash`, returning `true` if it is now marked reviewed.
    pub fn toggle(&mut self, hash: String) -> bool {
        if self.hashes.remove(&hash) {
            false
        } else {
            self.hashes.insert(hash);
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::git::DiffLine;

    fn sample_hunk(content: &str) -> Hunk {
        Hunk {
            old_start: 1,
            old_len: 1,
            new_start: 1,
            new_len: 1,
            section: String::new(),
            lines: vec![DiffLine {
                kind: LineKind::Add,
                old_lineno: None,
                new_lineno: Some(1),
                content: content.to_string(),
                no_newline: false,
            }],
        }
    }

    #[test]
    fn hash_is_deterministic_and_sensitive_to_edits() {
        let a = hunk_hash("src/lib.rs", &sample_hunk("let x = 1;"));
        let b = hunk_hash("src/lib.rs", &sample_hunk("let x = 1;"));
        let c = hunk_hash("src/lib.rs", &sample_hunk("let x = 2;"));
        let d = hunk_hash("src/main.rs", &sample_hunk("let x = 1;"));
        assert_eq!(a, b);
        assert_eq!(a.len(), 32);
        assert_ne!(a, c);
        assert_ne!(a, d);
    }

    #[test]
    fn toggle_flips_membership() {
        let mut store = ReviewedStore::default();
        let hash = hunk_hash("a.rs", &sample_hunk("hi"));
        assert!(store.toggle(hash.clone()));
        assert!(store.contains(&hash));
        assert!(!store.toggle(hash.clone()));
        assert!(!store.contains(&hash));
    }
}
