//! Per-window session state: window keys, atomic `focus.json`, PID lock and
//! the `q` dismissal cooldown.
//!
//! State lives in `$XDG_RUNTIME_DIR/tinydiff/` on Linux and `~/.tinydiff/`
//! everywhere else. Every write is a temp file followed by a rename, so a
//! reader never observes a partial document.

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// A lock younger than this is treated as a rail that is still starting up.
const LAUNCH_GRACE_SECS: u64 = 2;

/// Unique Windows Terminal id set by `tinydiff <agent>`. Without it every WT
/// window shares the generic `wt` key, so a rail in one window suppresses the
/// split in another.
pub const WT_WINDOW_ENV: &str = "TINYDIFF_WT_WINDOW";

/// Windows environment keys are case-insensitive (`Path` and `PATH` are the
/// same variable); Unix keys are not. Normalising here keeps every lookup in
/// the app consistent regardless of how the shell spelled the key.
fn env_key(key: &str) -> String {
    #[cfg(windows)]
    {
        key.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        key.to_string()
    }
}

/// Snapshot of the process environment, injectable for tests.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EnvSnapshot {
    vars: HashMap<String, String>,
}

impl EnvSnapshot {
    pub fn from_process() -> Self {
        let vars = std::env::vars()
            .map(|(key, value)| (env_key(&key), value))
            .collect();
        EnvSnapshot { vars }
    }

    pub fn from_pairs(pairs: &[(&str, &str)]) -> Self {
        let vars = pairs
            .iter()
            .map(|(key, value)| (env_key(key), (*value).to_string()))
            .collect();
        EnvSnapshot { vars }
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.vars.get(&env_key(key)).map(String::as_str)
    }

    /// A copy without `key`, for running an installer against a sandbox.
    pub fn without(&self, key: &str) -> Self {
        let mut vars = self.vars.clone();
        vars.remove(&env_key(key));
        EnvSnapshot { vars }
    }

    /// A copy with `key` set, for pointing an installer at a sandbox path.
    pub fn with(&self, key: &str, value: &str) -> Self {
        let mut vars = self.vars.clone();
        vars.insert(env_key(key), value.to_string());
        EnvSnapshot { vars }
    }

    /// Global pause switch from the PRD.
    pub fn auto_disabled(&self) -> bool {
        matches!(self.get("TINYDIFF_AUTO"), Some("0"))
    }

    pub fn home(&self) -> Option<PathBuf> {
        self.get("HOME")
            .or_else(|| self.get("USERPROFILE"))
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
    }

    /// Runtime root: `$TINYDIFF_DIR`, else `$XDG_RUNTIME_DIR/tinydiff` on
    /// Linux, else `~/.tinydiff`.
    pub fn runtime_base(&self) -> PathBuf {
        // Explicit override always wins (and propagates to spawned children).
        if let Some(dir) = self.get("TINYDIFF_DIR").filter(|value| !value.is_empty()) {
            return PathBuf::from(dir);
        }
        #[cfg(target_os = "linux")]
        if let Some(runtime) = self.get("XDG_RUNTIME_DIR") {
            if !runtime.is_empty() {
                return PathBuf::from(runtime).join("tinydiff");
            }
        }
        if let Some(home) = self.home() {
            home.join(".tinydiff")
        } else {
            std::env::temp_dir().join("tinydiff")
        }
    }
}

/// Filesystem layout for the focus directory and lock files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionPaths {
    base: PathBuf,
}

impl SessionPaths {
    pub fn from_env(env: &EnvSnapshot) -> Self {
        SessionPaths {
            base: env.runtime_base(),
        }
    }

    pub fn discover() -> Self {
        Self::from_env(&EnvSnapshot::from_process())
    }

    pub fn with_base(base: impl Into<PathBuf>) -> Self {
        SessionPaths { base: base.into() }
    }

    pub fn base(&self) -> &Path {
        &self.base
    }

    pub fn focus_dir(&self) -> PathBuf {
        self.base.join("focus")
    }

    pub fn state_dir(&self) -> PathBuf {
        self.base.join("state")
    }

    pub fn focus_file(&self, window_key: &str) -> PathBuf {
        self.focus_dir().join(format!("{window_key}.json"))
    }

    pub fn lock_file(&self, window_key: &str) -> PathBuf {
        self.state_dir().join(format!("{window_key}.lock"))
    }
}

/// Window key plus its runtime paths.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Session {
    pub paths: SessionPaths,
    pub window_key: String,
}

impl Session {
    pub fn discover() -> Self {
        Self::discover_with_key(None)
    }

    /// Discover from the process environment, optionally overriding the window
    /// key. The launcher passes `--window-key` so a freshly split pane, whose
    /// `WT_SESSION`/`TMUX_PANE`/`KITTY_WINDOW_ID` differ, shares the rail state
    /// of the pane that spawned it.
    pub fn discover_with_key(window_key: Option<&str>) -> Self {
        Self::from_env(&EnvSnapshot::from_process(), window_key)
    }

    pub fn from_env(env: &EnvSnapshot, window_key: Option<&str>) -> Self {
        Session {
            paths: SessionPaths::from_env(env),
            window_key: window_key
                .map(str::to_string)
                .unwrap_or_else(|| detect_window_key(env)),
        }
    }

    pub fn new(paths: SessionPaths, window_key: impl Into<String>) -> Self {
        Session {
            paths,
            window_key: window_key.into(),
        }
    }
}

/// Currently focused repository for one terminal window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    pub repo_root: String,
    pub agent: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub turn_checkpoint: Option<String>,
    pub window_key: String,
    pub updated_at: u64,
}

/// Rail registration and dismissal cooldown for one window.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LockFile {
    #[serde(default)]
    pub pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed_repo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dismissed_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launched_at: Option<u64>,
}

/// Resolve the active window key from the first recognised environment marker.
pub fn detect_window_key(env: &EnvSnapshot) -> String {
    // Pane identifiers (`TMUX_PANE`, `WT_SESSION`, `KITTY_WINDOW_ID`) must
    // never reach the key: a spawned split pane has a different value than the
    // pane that launched it, and both must share one focus/lock file.
    let candidate = if let Some(tmux) = env.get("TMUX").filter(|value| !value.is_empty()) {
        // `$TMUX` is `socket,pid,session`; drop the pane entirely.
        Some(("tmux", tmux.to_string()))
    } else if env.get("TMUX_PANE").is_some_and(|value| !value.is_empty()) {
        Some(("tmux", "tmux".to_string()))
    } else if let Some(socket) = env
        .get("WEZTERM_UNIX_SOCKET")
        .filter(|value| !value.is_empty())
    {
        Some(("wezterm", socket.to_string()))
    } else if let Some(session) = env
        .get("ZELLIJ_SESSION_NAME")
        .filter(|value| !value.is_empty())
    {
        Some(("zellij", session.to_string()))
    } else if let Some(listen) = env.get("KITTY_LISTEN_ON").filter(|value| !value.is_empty()) {
        Some(("kitty", listen.to_string()))
    } else if env
        .get("ITERM_SESSION_ID")
        .is_some_and(|value| !value.is_empty())
    {
        Some(("iterm", "iterm".to_string()))
    } else {
        env.get("KITTY_WINDOW_ID")
            .filter(|value| !value.is_empty())
            .map(|_| ("kitty", "kitty".to_string()))
    };

    // A launcher-created WT window gets a unique id that every pane inherits.
    if let Some(id) = env.get(WT_WINDOW_ENV).filter(|value| !value.is_empty()) {
        return format!("wt-{id}");
    }

    // Windows Terminal has no stable session-scoped marker other than the fact
    // that it exists; every tab/pane of one WT window shares this key.
    if env.get("WT_SESSION").is_some_and(|value| !value.is_empty())
        && candidate.as_ref().is_none_or(|(kind, _)| *kind != "tmux")
    {
        return "wt".to_string();
    }

    match candidate {
        Some((kind, value)) => format!("{kind}-{:016x}", fnv1a(value.as_bytes())),
        None => "default".to_string(),
    }
}

/// Create `dir` and its parents private to this user.
///
/// The `std::env::temp_dir()` fallback (no `$HOME`) is shared with every
/// user on the machine, so the tree is created `0700` and a pre-existing
/// directory owned by another user is refused instead of written into.
fn ensure_private_dir(dir: &Path) -> io::Result<()> {
    if let Ok(metadata) = fs::metadata(dir) {
        // Only the target directory must be ours: ancestors such as `/tmp` are
        // shared and root-owned on purpose.
        #[cfg(unix)]
        if owned_by_another_user(&metadata) {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                format!("{} is owned by another user", dir.display()),
            ));
        }
        #[cfg(not(unix))]
        let _ = metadata;
        return Ok(());
    }
    if let Some(parent) = dir.parent() {
        if fs::metadata(parent).is_err() {
            ensure_private_dir(parent)?;
        }
    }
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(dir)
}

#[cfg(unix)]
fn owned_by_another_user(metadata: &fs::Metadata) -> bool {
    use std::os::unix::fs::MetadataExt;
    // Safety: geteuid has no preconditions and cannot fail.
    let current = unsafe { libc::geteuid() };
    metadata.uid() != current
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default()
}

/// Write `bytes` through a temp file and an atomic rename.
pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        ensure_private_dir(parent)?;
    }
    let file_name = path
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "state".to_string());
    let temp = path.with_file_name(format!(".{file_name}.{}.tmp", std::process::id()));
    fs::write(&temp, bytes)?;
    fs::rename(&temp, path).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })
}

pub fn read_focus(session: &Session) -> Option<Focus> {
    read_focus_at(&session.paths.focus_file(&session.window_key))
}

/// Read `focus/<window_key>.json`.
pub fn read_focus_at(path: &Path) -> Option<Focus> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Read the shared `focus/default.json` (background-service agents like
/// OpenCode often signal under `window_key == "default"`).
pub fn read_default_focus(session: &Session) -> Option<Focus> {
    read_focus_at(&session.paths.focus_file("default"))
}

pub fn write_focus(session: &Session, focus: &Focus) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(focus).map_err(io::Error::other)?;
    write_atomic(&session.paths.focus_file(&session.window_key), &bytes)
}

pub fn read_lock(session: &Session) -> Option<LockFile> {
    let text = fs::read_to_string(session.paths.lock_file(&session.window_key)).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_lock(session: &Session, lock: &LockFile) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(lock).map_err(io::Error::other)?;
    write_atomic(&session.paths.lock_file(&session.window_key), &bytes)
}

/// Whether a live rail (or one that just launched) owns this window.
pub fn rail_alive(session: &Session) -> bool {
    let Some(lock) = read_lock(session) else {
        return false;
    };
    if pid_alive(lock.pid) {
        return true;
    }
    lock.launched_at
        .is_some_and(|at| now_secs().saturating_sub(at) <= LAUNCH_GRACE_SECS)
}

/// Register this process as the rail for `repo_root`.
pub fn register_rail(session: &Session, repo_root: &str) -> io::Result<()> {
    let mut lock = read_lock(session).unwrap_or_default();
    lock.pid = std::process::id();
    lock.launched_at = Some(now_secs());
    if lock.dismissed_repo.as_deref() != Some(repo_root) {
        lock.dismissed_repo = None;
        lock.dismissed_at = None;
    }
    write_lock(session, &lock)
}

/// `q` was pressed: keep this repo from re-opening the rail in this window.
pub fn record_dismissal(session: &Session, repo_root: &str) -> io::Result<()> {
    let mut lock = read_lock(session).unwrap_or_default();
    lock.pid = 0;
    lock.dismissed_repo = Some(repo_root.to_string());
    lock.dismissed_at = Some(now_secs());
    write_lock(session, &lock)
}

pub fn dismissal_active(session: &Session, repo_root: &str) -> bool {
    read_lock(session)
        .and_then(|lock| lock.dismissed_repo)
        .is_some_and(|dismissed| dismissed == repo_root)
}

/// Launching manually (or entering a different repo) clears the cooldown.
pub fn clear_dismissal(session: &Session) -> io::Result<()> {
    let Some(mut lock) = read_lock(session) else {
        return Ok(());
    };
    if lock.dismissed_repo.is_none() {
        return Ok(());
    }
    lock.dismissed_repo = None;
    lock.dismissed_at = None;
    write_lock(session, &lock)
}

/// Real OS liveness check for a recorded rail PID.
///
/// `0` and PIDs outside POSIX `pid_t` range (e.g. `u32::MAX`, which would cast
/// to `-1` and signal *all* processes) are never alive. On Unix, `kill(pid, 0)`
/// returns `0` for an alive process, `-1/EPERM` for an alive process we cannot
/// signal, and `-1/ESRCH` only when no such process exists — matching
/// `kill -0` semantics across macOS and Linux.
pub fn pid_alive(pid: u32) -> bool {
    // Never treat PID 0 or an out-of-range value as a live process.
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
        use windows_sys::Win32::System::Threading::{OpenProcess, WaitForSingleObject};
        // SYNCHRONIZE access right (windows-sys exposes it only behind a
        // storage feature; the Win32 value is stable).
        const SYNCHRONIZE: u32 = 0x0010_0000;
        let handle = unsafe { OpenProcess(SYNCHRONIZE, 0, pid) };
        if handle.is_null() {
            return false;
        }
        let status = unsafe { WaitForSingleObject(handle, 0) };
        unsafe { CloseHandle(handle) };
        status == WAIT_TIMEOUT
    }
    #[cfg(unix)]
    {
        let result = unsafe { libc::kill(pid as i32, 0) };
        if result == 0 {
            return true; // process exists and we can signal it
        }
        // `EPERM`: process exists but we lack permission; `ESRCH`: no process.
        std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_paths(label: &str) -> SessionPaths {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        SessionPaths::with_base(std::env::temp_dir().join(format!(
            "tinydiff-session-{label}-{}-{unique}",
            std::process::id()
        )))
    }

    #[test]
    fn session_directory_is_created_private() {
        let paths = temp_paths("private-dir");
        write_atomic(&paths.focus_file("pane"), b"{}").expect("write focus");
        assert!(paths.base().is_dir());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(paths.base())
                .expect("metadata")
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o700, "mode {mode:o}");
        }
        let _ = fs::remove_dir_all(paths.base());
    }

    #[test]
    fn window_keys_are_pane_independent() {
        let pane_one = EnvSnapshot::from_pairs(&[("TMUX", "/tmp/tmux,1,0"), ("TMUX_PANE", "%1")]);
        let pane_two = EnvSnapshot::from_pairs(&[("TMUX", "/tmp/tmux,1,0"), ("TMUX_PANE", "%2")]);
        let other_session =
            EnvSnapshot::from_pairs(&[("TMUX", "/tmp/tmux,1,1"), ("TMUX_PANE", "%1")]);
        assert!(detect_window_key(&pane_one).starts_with("tmux-"));
        assert_eq!(
            detect_window_key(&pane_one),
            detect_window_key(&pane_two),
            "panes in one tmux session must share a key"
        );
        assert_ne!(
            detect_window_key(&pane_one),
            detect_window_key(&other_session)
        );

        let wt_one = EnvSnapshot::from_pairs(&[("WT_SESSION", "guid-a")]);
        let wt_two = EnvSnapshot::from_pairs(&[("WT_SESSION", "guid-b")]);
        assert_eq!(detect_window_key(&wt_one), "wt");
        assert_eq!(detect_window_key(&wt_two), "wt");

        let kitty_one = EnvSnapshot::from_pairs(&[("KITTY_WINDOW_ID", "1")]);
        let kitty_two = EnvSnapshot::from_pairs(&[("KITTY_WINDOW_ID", "2")]);
        assert_eq!(detect_window_key(&kitty_one), detect_window_key(&kitty_two));
        assert_eq!(detect_window_key(&EnvSnapshot::default()), "default");
    }

    #[test]
    fn explicit_window_key_overrides_pane_markers() {
        let env_a = EnvSnapshot::from_pairs(&[("HOME", "/tmp/home"), ("WT_SESSION", "a")]);
        let env_b = EnvSnapshot::from_pairs(&[
            ("HOME", "/tmp/home"),
            ("TMUX", "/tmp/tmux,1,0"),
            ("TMUX_PANE", "%9"),
        ]);
        let a = Session::from_env(&env_a, Some("pane-shared"));
        let b = Session::from_env(&env_b, Some("pane-shared"));
        assert_eq!(a.window_key, "pane-shared");
        assert_eq!(a.window_key, b.window_key);
        assert_eq!(
            a.paths.focus_file(&a.window_key),
            b.paths.focus_file(&b.window_key)
        );
        assert_eq!(
            a.paths.lock_file(&a.window_key),
            b.paths.lock_file(&b.window_key)
        );
    }

    #[test]
    fn focus_round_trips_atomically() {
        let paths = temp_paths("focus");
        let session = Session::new(paths.clone(), "default");
        assert!(read_focus(&session).is_none());
        let focus = Focus {
            repo_root: "/tmp/app".to_string(),
            agent: "claude".to_string(),
            session_id: Some("sess_1".to_string()),
            turn_checkpoint: None,
            window_key: "default".to_string(),
            updated_at: now_secs(),
        };
        write_focus(&session, &focus).expect("write focus");
        assert_eq!(read_focus(&session), Some(focus));
        let leftovers: Vec<_> = fs::read_dir(paths.focus_dir())
            .expect("focus dir")
            .filter_map(Result::ok)
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "temp files must be renamed away");
        let _ = fs::remove_dir_all(paths.base());
    }

    #[test]
    fn pid_liveness_and_launch_grace() {
        assert!(pid_alive(std::process::id()));
        assert!(!pid_alive(0));
        assert!(!pid_alive(u32::MAX));

        let paths = temp_paths("lock");
        let session = Session::new(paths.clone(), "default");
        assert!(!rail_alive(&session));
        write_lock(
            &session,
            &LockFile {
                pid: 0,
                dismissed_repo: None,
                dismissed_at: None,
                launched_at: Some(now_secs()),
            },
        )
        .expect("write lock");
        assert!(rail_alive(&session), "a fresh launch is still starting");
        let _ = fs::remove_dir_all(paths.base());
    }

    #[test]
    fn dismissal_is_scoped_to_one_repository() {
        let paths = temp_paths("dismiss");
        let session = Session::new(paths.clone(), "default");
        record_dismissal(&session, "/tmp/app").expect("dismiss");
        assert!(dismissal_active(&session, "/tmp/app"));
        assert!(!dismissal_active(&session, "/tmp/api"));
        register_rail(&session, "/tmp/api").expect("register rail");
        assert!(!dismissal_active(&session, "/tmp/app"));
        assert_eq!(
            read_lock(&session).map(|lock| lock.pid),
            Some(std::process::id())
        );
        let _ = fs::remove_dir_all(paths.base());
    }

    #[test]
    fn runtime_base_prefers_home_without_xdg() {
        let env = EnvSnapshot::from_pairs(&[("HOME", "/tmp/home")]);
        assert_eq!(
            SessionPaths::from_env(&env).base(),
            Path::new("/tmp/home/.tinydiff")
        );
    }
}
