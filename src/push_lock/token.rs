use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use super::marker::{allow_path, is_push_locked, set_private};
use super::{PushLockError, TOKEN_ENV, TOKEN_TTL_SECS};

static TOKEN_SEQ: AtomicU64 = AtomicU64::new(0);

fn nonce() -> String {
    // `RandomState` is seeded from the OS per process, so a token is not
    // predictable from the clock and pid on platforms without /dev/urandom
    // (Windows in particular).
    use std::collections::hash_map::RandomState;
    use std::hash::BuildHasher;
    let mut hasher = DefaultHasher::new();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    nanos.hash(&mut hasher);
    std::process::id().hash(&mut hasher);
    TOKEN_SEQ.fetch_add(1, Ordering::Relaxed).hash(&mut hasher);
    let stack = 0u8;
    (&stack as *const u8).hash(&mut hasher);
    if let Ok(mut file) = fs::File::open("/dev/urandom") {
        let mut bytes = [0u8; 16];
        if file.read_exact(&mut bytes).is_ok() {
            bytes.hash(&mut hasher);
        }
    }
    let salt = RandomState::new().build_hasher().finish();
    let low = hasher.finish() ^ salt;
    let high = salt.rotate_left(31) ^ (nanos as u64).rotate_left(7) ^ u64::from(std::process::id());
    format!("{low:016x}{high:016x}")
}

fn now_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// RAII handle that removes the allow file on drop (success, failure, panic).
#[derive(Debug)]
pub struct PushToken {
    path: PathBuf,
    nonce: String,
}

impl PushToken {
    pub fn nonce(&self) -> &str {
        &self.nonce
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for PushToken {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn read_allow(path: &Path) -> Option<(String, i64)> {
    let text = fs::read_to_string(path).ok()?;
    let line = text.lines().next()?;
    let mut fields = line.split_whitespace();
    let nonce = fields.next()?.to_string();
    let stamp = fields.next()?.parse::<i64>().ok()?;
    Some((nonce, stamp))
}

fn allow_is_fresh(path: &Path, candidate: &str) -> bool {
    let Some((nonce, stamp)) = read_allow(path) else {
        return false;
    };
    let age = now_secs() - stamp;
    nonce == candidate && (0..TOKEN_TTL_SECS).contains(&age)
}

/// Mint a one-time token when the repository is locked; `None` when unlocked.
///
/// The returned guard owns the allow file and deletes it on drop.
pub fn begin_owned_push(root: &Path) -> Result<Option<PushToken>, PushLockError> {
    if !is_push_locked(root) {
        return Ok(None);
    }
    let path = allow_path(root)?;
    let nonce = nonce();
    let payload = format!("{nonce}\t{}\n", now_secs());
    fs::write(&path, payload)?;
    set_private(&path)?;
    Ok(Some(PushToken { path, nonce }))
}

/// Whether the process environment carries a fresh, matching token.
pub(super) fn token_allows(root: &Path) -> bool {
    let Some(candidate) = std::env::var_os(TOKEN_ENV) else {
        return false;
    };
    let candidate = candidate.to_string_lossy();
    match allow_path(root) {
        Ok(path) => allow_is_fresh(&path, &candidate),
        Err(_) => false,
    }
}
