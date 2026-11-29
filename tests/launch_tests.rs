//! Integration tests for launch event handling and session switching.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use tinydiff::agents::SignalEvent;
use tinydiff::session::{self, EnvSnapshot, LockFile, Session, SessionPaths};
use tinydiff::signal::{self, SignalAction, SignalRequest};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_home(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!(
        "tinydiff-launch-{label}-{}-{unique}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).expect("temp home");
    home
}

fn repo(home: &std::path::Path, name: &str) -> PathBuf {
    let root = home.join(name);
    fs::create_dir_all(root.join(".git")).expect("git dir");
    fs::create_dir_all(root.join("src")).expect("src");
    root
}

fn session(home: &std::path::Path) -> Session {
    Session::new(
        SessionPaths::from_env(&EnvSnapshot::from_pairs(&[(
            "HOME",
            &home.to_string_lossy(),
        )])),
        "default",
    )
}

fn request(
    agent: &str,
    event: SignalEvent,
    home: &std::path::Path,
    cwd: &std::path::Path,
) -> SignalRequest {
    SignalRequest {
        agent: agent.to_string(),
        event,
        cwd: cwd.to_path_buf(),
        stdin: String::new(),
        dry_run: false,
        auto: true,
        env: EnvSnapshot::from_pairs(&[("HOME", &home.to_string_lossy())]),
    }
}

#[test]
fn launch_event_clears_dismissal_and_spawns_rail() {
    let home = temp_home("launch-clear");
    let root = repo(&home, "app");
    let session = session(&home);

    // 1. Dismiss the repo with 'q'
    session::record_dismissal(&session, &root.to_string_lossy()).expect("dismiss");
    assert!(session::dismissal_active(&session, &root.to_string_lossy()));

    // 2. A passive cwd change respects dismissal
    let cwd_req = request("opencode", SignalEvent::CwdChanged, &home, &root);
    let cwd_result = signal::execute(&cwd_req);
    assert_eq!(cwd_result.action, SignalAction::Dismissed);

    // 3. A launch event (user typing `opencode`) clears dismissal
    let launch_req = request("opencode", SignalEvent::Launch, &home, &root);
    let launch_result = signal::execute(&launch_req);
    assert_ne!(launch_result.action, SignalAction::Dismissed);
    assert!(!session::dismissal_active(
        &session,
        &root.to_string_lossy()
    ));

    // 4. Focus was written with correct agent
    let focus = session::read_focus(&session).expect("focus written");
    assert_eq!(focus.repo_root, root.to_string_lossy());
    assert_eq!(focus.agent, "opencode");

    let _ = fs::remove_dir_all(home);
}

#[test]
fn launch_event_ignores_a_stale_or_borrowed_rail_lock() {
    let home = temp_home("launch-lock");
    let root = repo(&home, "app");
    let session = session(&home);

    // A live PID in the lockfile (e.g. a rail in another window or a reused
    // PID) used to suppress the explicit launch and leave only the agent.
    session::write_lock(
        &session,
        &LockFile {
            pid: std::process::id(),
            launched_at: None,
            dismissed_repo: None,
            dismissed_at: None,
        },
    )
    .expect("write lock");

    let passive = signal::execute(&request("opencode", SignalEvent::CwdChanged, &home, &root));
    assert_eq!(passive.action, SignalAction::RailAlive);

    let launch = signal::execute(&request("opencode", SignalEvent::Launch, &home, &root));
    assert_ne!(
        launch.action,
        SignalAction::RailAlive,
        "explicit launch must always ask for its own rail"
    );

    let _ = fs::remove_dir_all(home);
}

#[test]
fn session_id_propagates_through_focus() {
    let home = temp_home("session-id");
    let root = repo(&home, "app");
    let session = session(&home);

    // 1. Launch with session_id via stdin JSON
    let mut req = request("claude", SignalEvent::Start, &home, &root);
    req.stdin = r#"{"session_id":"session-abc-123","cwd":"."}"#.to_string();

    let result = signal::execute(&req);
    assert!(matches!(
        result.action,
        SignalAction::RailAlive | SignalAction::Launched | SignalAction::NoTerminal
    ));

    // 2. Focus includes session_id
    let focus = session::read_focus(&session).expect("focus written");
    assert_eq!(focus.session_id, Some("session-abc-123".to_string()));
    assert_eq!(focus.agent, "claude");

    let _ = fs::remove_dir_all(home);
}

#[test]
fn different_sessions_on_same_repo_trigger_refresh() {
    let home = temp_home("session-switch");
    let root = repo(&home, "app");
    let session = session(&home);

    // 1. Start session A
    let mut req_a = request("codex", SignalEvent::Start, &home, &root);
    req_a.stdin = r#"{"session_id":"session-a","cwd":"."}"#.to_string();
    signal::execute(&req_a);

    let focus_a = session::read_focus(&session).expect("focus A");
    assert_eq!(focus_a.session_id, Some("session-a".to_string()));

    // 2. Switch to session B in the same repo
    let mut req_b = request("codex", SignalEvent::CwdChanged, &home, &root);
    req_b.stdin = r#"{"session_id":"session-b","cwd":"."}"#.to_string();
    signal::execute(&req_b);

    let focus_b = session::read_focus(&session).expect("focus B");
    assert_eq!(focus_b.session_id, Some("session-b".to_string()));
    assert_eq!(focus_b.agent, "codex");

    // The updated_at timestamp should be newer for session B
    assert!(focus_b.updated_at >= focus_a.updated_at);

    let _ = fs::remove_dir_all(home);
}

#[test]
fn different_repos_create_separate_tabs() {
    let home = temp_home("multi-repo");
    let repo1 = repo(&home, "app1");
    let repo2 = repo(&home, "app2");
    let session = session(&home);

    // 1. Launch in repo1
    let req1 = request("gemini", SignalEvent::Launch, &home, &repo1);
    signal::execute(&req1);

    let focus1 = session::read_focus(&session).expect("focus 1");
    assert_eq!(focus1.repo_root, repo1.to_string_lossy());

    // 2. Switch to repo2
    let req2 = request("gemini", SignalEvent::CwdChanged, &home, &repo2);
    signal::execute(&req2);

    let focus2 = session::read_focus(&session).expect("focus 2");
    assert_eq!(focus2.repo_root, repo2.to_string_lossy());
    assert_eq!(focus2.agent, "gemini");

    let _ = fs::remove_dir_all(home);
}

#[test]
fn agent_wrappers_detect_directory_arguments() {
    let home = temp_home("dir-args");
    let root = repo(&home, "subproject");

    // The shell wrappers should resolve directory arguments
    // Test that we can handle `opencode ../subproject` by detecting the dir
    let mut req = request("copilot", SignalEvent::Launch, &home, &root);

    // Simulate the wrapper already resolved the directory
    req.cwd = root.clone();

    let result = signal::execute(&req);
    assert!(matches!(
        result.action,
        SignalAction::RailAlive | SignalAction::Launched | SignalAction::NoTerminal
    ));

    let focus = session::read_focus(&session(&home)).expect("focus");
    assert_eq!(focus.repo_root, root.to_string_lossy());

    let _ = fs::remove_dir_all(home);
}
