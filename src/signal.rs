//! `tinydiff signal`: the hot path every agent hook calls.
//!
//! No Git subprocess, no terminal work and exactly one stdout payload: the
//! adapter's [`StdoutProtocol`]. Repo discovery is a pure filesystem walk, so
//! the process stays in the single-digit millisecond range.

use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::agents::{self, SignalContext, SignalEvent, StdoutProtocol};
use crate::launcher;
use crate::session::{
    detect_window_key, dismissal_active, now_secs, rail_alive, read_focus, read_lock, write_focus,
    write_lock, EnvSnapshot, Focus, Session, SessionPaths,
};

/// One hook invocation, fully injectable for tests.
#[derive(Clone, Debug)]
pub struct SignalRequest {
    pub agent: String,
    pub event: SignalEvent,
    pub cwd: PathBuf,
    pub stdin: String,
    pub dry_run: bool,
    /// `false` models `TINYDIFF_AUTO=0`.
    pub auto: bool,
    pub env: EnvSnapshot,
}

impl SignalRequest {
    pub fn from_env(agent: String, event: SignalEvent, stdin: String) -> Self {
        SignalRequest {
            agent,
            event,
            cwd: std::env::current_dir().unwrap_or_default(),
            stdin,
            dry_run: false,
            auto: true,
            env: EnvSnapshot::from_process(),
        }
    }
}

/// What the signal decided to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalAction {
    Disabled,
    NotARepo,
    Dismissed,
    Ended,
    RailAlive,
    Launched,
    NoTerminal,
    DryRun,
    Failed,
}

impl SignalAction {
    pub fn as_str(self) -> &'static str {
        match self {
            SignalAction::Disabled => "auto-open disabled",
            SignalAction::NotARepo => "not a repository",
            SignalAction::Dismissed => "dismissed in this window",
            SignalAction::Ended => "session ended",
            SignalAction::RailAlive => "rail already running",
            SignalAction::Launched => "rail launched",
            SignalAction::NoTerminal => "terminal has no split API",
            SignalAction::DryRun => "dry run",
            SignalAction::Failed => "failed",
        }
    }
}

pub struct SignalOutcome {
    pub protocol: StdoutProtocol,
    pub action: SignalAction,
    pub repo: Option<PathBuf>,
    pub elapsed: Duration,
    pub error: Option<String>,
}

impl SignalOutcome {
    /// Exact bytes to write to stdout, and nothing else.
    pub fn stdout(&self) -> &'static str {
        self.protocol.bytes()
    }
}

fn outcome(
    protocol: StdoutProtocol,
    action: SignalAction,
    repo: Option<PathBuf>,
    started: Instant,
    error: Option<String>,
) -> SignalOutcome {
    SignalOutcome {
        protocol,
        action,
        repo,
        elapsed: started.elapsed(),
        error,
    }
}

/// Walk up from `start` looking for a `.git` entry, without spawning Git.
pub fn find_git_root(start: &Path) -> Option<PathBuf> {
    let mut current = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(start)
    };
    loop {
        if current.join(".git").exists() {
            return Some(current);
        }
        if !current.pop() {
            return None;
        }
    }
}

fn checkpoint_label(agent: &str, session_id: Option<&str>) -> String {
    match session_id.map(str::trim).filter(|s| !s.is_empty()) {
        Some(sid) => {
            let short: String = sid.chars().take(8).collect();
            format!("{agent}:{short}")
        }
        None => agent.to_string(),
    }
}

/// Run one signal. Never panics and never writes anything but the protocol.
pub fn execute(request: &SignalRequest) -> SignalOutcome {
    let started = Instant::now();
    let protocol = agents::protocol_for(&request.agent);
    if !request.auto || request.env.auto_disabled() {
        return outcome(protocol, SignalAction::Disabled, None, started, None);
    }

    let context: SignalContext = agents::by_id(&request.agent)
        .map(|adapter| adapter.parse_signal(&request.stdin, &request.cwd))
        .unwrap_or_else(|| {
            agents::parse_common_signal(&request.agent, &request.stdin, &request.cwd)
        });
    let repo = find_git_root(&context.cwd);

    if request.dry_run {
        return outcome(protocol, SignalAction::DryRun, repo, started, None);
    }
    let Some(repo) = repo else {
        return outcome(protocol, SignalAction::NotARepo, None, started, None);
    };
    if request.event.is_end() {
        return outcome(protocol, SignalAction::Ended, Some(repo), started, None);
    }

    let session = Session::new(
        SessionPaths::from_env(&request.env),
        detect_window_key(&request.env),
    );

    // Launch events (explicit agent invocation) clear any prior dismissal so
    // the rail reliably appears beside the agent. Passive `cwd` events honor
    // dismissal so browsing folders doesn't re-pop a closed rail.
    if request.event.is_launch() {
        if let Err(error) = crate::session::clear_dismissal(&session) {
            return outcome(
                protocol,
                SignalAction::Failed,
                Some(repo),
                started,
                Some(format!("cannot clear dismissal: {error}")),
            );
        }
    }

    let root = repo.to_string_lossy().into_owned();
    let real_repo = repo.join(".git").join("HEAD").exists() || repo.join(".git").is_file();

    let cp_label = checkpoint_label(&request.agent, context.session_id.as_deref());
    let mut turn_checkpoint_override: Option<String> = None;
    if request.event.is_turn_start() && real_repo {
        if let Ok(Some(cp)) = crate::checkpoint::create_checkpoint(&repo, &cp_label) {
            turn_checkpoint_override = Some(cp.oid);
        }
    }

    if !request.event.is_launch() && dismissal_active(&session, &root) {
        return outcome(protocol, SignalAction::Dismissed, Some(repo), started, None);
    }

    let current_focus = read_focus(&session);
    let mut turn_checkpoint = turn_checkpoint_override.or_else(|| {
        current_focus
            .as_ref()
            .filter(|current| current.repo_root == root && current.session_id == context.session_id)
            .and_then(|current| current.turn_checkpoint.clone())
    });

    if request.event.is_launch() && real_repo {
        let missing_repo_checkpoint =
            matches!(crate::checkpoint::latest_checkpoint(&repo), Ok(None));
        if turn_checkpoint.is_none() || missing_repo_checkpoint {
            if let Ok(Some(cp)) = crate::checkpoint::create_checkpoint(&repo, &cp_label) {
                turn_checkpoint = Some(cp.oid);
            }
        }
    }

    // A passive shell `cd` / prompt signal on the same repository should not
    // erase the coding agent that is already paired with this window.
    let agent = if request.agent == "shell" {
        current_focus
            .as_ref()
            .filter(|current| current.repo_root == root && current.agent != "shell")
            .map(|current| current.agent.clone())
            .unwrap_or_else(|| request.agent.clone())
    } else {
        request.agent.clone()
    };

    let focus = Focus {
        repo_root: root.clone(),
        agent,
        session_id: context.session_id.clone(),
        turn_checkpoint,
        window_key: session.window_key.clone(),
        updated_at: now_secs(),
    };
    let unchanged = current_focus.is_some_and(|current| {
        current.repo_root == focus.repo_root
            && current.agent == focus.agent
            && current.session_id == focus.session_id
            && current.turn_checkpoint == focus.turn_checkpoint
    });
    if !unchanged {
        if let Err(error) = write_focus(&session, &focus) {
            return outcome(
                protocol,
                SignalAction::Failed,
                Some(repo),
                started,
                Some(format!("cannot write focus state: {error}")),
            );
        }
    }

    // An explicit launch (`tinydiff <agent>` / `tinydiff run`) always asks for
    // a fresh rail beside this agent. A stale lock from another window — or a
    // reused PID — must not silently suppress it and leave only the agent
    // visible. Passive hook events still honor a live rail.
    if !request.event.is_launch() && rail_alive(&session) {
        return outcome(protocol, SignalAction::RailAlive, Some(repo), started, None);
    }

    // Pair the split with this agent so the rail loads its theme immediately.
    let launched = launcher::launch_paired(
        &request.env,
        &repo,
        &session.window_key,
        Some(&request.agent),
    );
    if launched.spawned {
        // Grace window so a second hook in the same burst does not split again
        // before the rail registers its own PID.
        let mut lock = read_lock(&session).unwrap_or_default();
        lock.launched_at = Some(now_secs());
        if let Err(error) = write_lock(&session, &lock) {
            return outcome(
                protocol,
                SignalAction::Failed,
                Some(repo),
                started,
                Some(format!("cannot write lock state: {error}")),
            );
        }
        return outcome(protocol, SignalAction::Launched, Some(repo), started, None);
    }
    if let Some(error) = launched.error {
        return outcome(
            protocol,
            SignalAction::Failed,
            Some(repo),
            started,
            Some(error),
        );
    }
    outcome(
        protocol,
        SignalAction::NoTerminal,
        Some(repo),
        started,
        None,
    )
}

/// Convenience for shell hooks: read stdin only when it is a pipe.
pub fn read_stdin(reader: &mut impl io::Read) -> String {
    let mut text = String::new();
    let _ = reader.read_to_string(&mut text);
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session;
    use std::fs;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    fn temp_home(label: &str) -> PathBuf {
        let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
        let home = std::env::temp_dir().join(format!(
            "tinydiff-signal-{label}-{}-{unique}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&home);
        fs::create_dir_all(&home).expect("temp home");
        home
    }

    fn repo(home: &Path) -> PathBuf {
        let root = home.join("app");
        fs::create_dir_all(root.join(".git")).expect("git dir");
        fs::create_dir_all(root.join("src/nested")).expect("nested");
        root
    }

    fn request(agent: &str, home: &Path, cwd: &Path, dry_run: bool) -> SignalRequest {
        SignalRequest {
            agent: agent.to_string(),
            event: SignalEvent::Start,
            cwd: cwd.to_path_buf(),
            stdin: String::new(),
            dry_run,
            auto: true,
            env: EnvSnapshot::from_pairs(&[("HOME", &home.to_string_lossy())]),
        }
    }

    fn session(home: &Path) -> Session {
        Session::new(
            SessionPaths::from_env(&EnvSnapshot::from_pairs(&[(
                "HOME",
                &home.to_string_lossy(),
            )])),
            "default",
        )
    }

    #[test]
    fn git_discovery_is_a_pure_filesystem_walk() {
        let home = temp_home("walk");
        let root = repo(&home);
        assert_eq!(find_git_root(&root.join("src/nested")), Some(root.clone()));
        assert_eq!(find_git_root(&home), None);
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn dry_run_emits_the_protocol_without_touching_state() {
        let home = temp_home("dry");
        let root = repo(&home);
        let request = request("gemini", &home, &root, true);
        let result = execute(&request);
        assert_eq!(result.action, SignalAction::DryRun);
        assert_eq!(result.stdout(), "{}\n");
        assert_eq!(result.protocol, StdoutProtocol::EmptyJson);
        assert!(!session(&home).paths.base().exists());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn instrumentation_switch_disables_auto_open() {
        let home = temp_home("disabled");
        let root = repo(&home);
        let mut request = request("claude", &home, &root, false);
        request.auto = false;
        let result = execute(&request);
        assert_eq!(result.action, SignalAction::Disabled);
        assert_eq!(result.stdout(), "");
        assert!(!session(&home).paths.base().exists());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn dismissed_repositories_stay_quiet() {
        let home = temp_home("dismissed");
        let root = repo(&home);
        let session = session(&home);
        session::record_dismissal(&session, &root.to_string_lossy()).expect("dismiss");
        let result = execute(&request("cursor", &home, &root, false));
        assert_eq!(result.action, SignalAction::Dismissed);
        assert_eq!(result.stdout(), "{}\n");
        assert!(read_focus(&session).is_none());
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn launch_event_clears_dismissal_cooldown() {
        let home = temp_home("launch");
        let root = repo(&home);
        let session = session(&home);
        session::record_dismissal(&session, &root.to_string_lossy()).expect("dismiss");

        // A cwd event (passive directory change) honors dismissal
        let cwd_result = execute(&request("opencode", &home, &root, false));
        assert_eq!(cwd_result.action, SignalAction::Dismissed);

        // A launch event (explicit agent invocation) clears dismissal
        let mut launch_req = request("opencode", &home, &root, false);
        launch_req.event = SignalEvent::Launch;
        let launch_result = execute(&launch_req);
        assert_ne!(launch_result.action, SignalAction::Dismissed);

        // Verify dismissal was actually cleared
        assert!(!session::dismissal_active(
            &session,
            &root.to_string_lossy()
        ));

        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn a_live_rail_receives_focus_instead_of_a_second_split() {
        let home = temp_home("alive");
        let root = repo(&home);
        let session = session(&home);
        session::register_rail(&session, "/tmp/other").expect("register");
        let result = execute(&request("codex", &home, &root, false));
        assert_eq!(result.action, SignalAction::RailAlive);
        let focus = read_focus(&session).expect("focus written");
        assert_eq!(focus.repo_root, root.to_string_lossy());
        assert_eq!(focus.agent, "codex");
        let _ = fs::remove_dir_all(home);
    }

    #[test]
    fn the_fast_path_stays_within_the_doctor_budget() {
        let home = temp_home("latency");
        let root = repo(&home);
        let result = execute(&request("opencode", &home, &root, true));
        assert!(
            result.elapsed < std::time::Duration::from_millis(50),
            "signal took {:?}",
            result.elapsed
        );
        let _ = fs::remove_dir_all(home);
    }
}
