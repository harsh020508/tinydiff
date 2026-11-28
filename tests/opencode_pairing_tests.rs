//! OpenCode background-service pairing: a `--window-key wt` rail must adopt
//! updates OpenCode writes to the shared `focus/default.json`, and live-reload
//! its theme (`everforest` / `evergreen`).

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use tinydiff::app::{App, Options};
use tinydiff::session::{self, EnvSnapshot, Focus, Session, SessionPaths};
use tinydiff::theme::{self, Mode};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tinydiff-pair-{label}-{}-{unique}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn window_key_wt_rail_adopts_opencode_default_focus_and_reloads_theme() {
    let base = temp("base");
    let repo = temp("repo");
    let home = temp("home");
    let session = Session::new(SessionPaths::with_base(&base), "wt");

    // OpenCode (background service) writes the shared `focus/default.json`.
    let focus = Focus {
        repo_root: repo.to_string_lossy().into_owned(),
        agent: "opencode".to_string(),
        session_id: None,
        turn_checkpoint: None,
        window_key: "default".to_string(),
        updated_at: 1_795_860_000,
    };
    session::write_atomic(
        &session.paths.focus_file("default"),
        serde_json::to_vec_pretty(&focus).unwrap().as_slice(),
    )
    .expect("write default focus");

    let mut app = App::new(
        PathBuf::from("/tmp/other"),
        Options {
            follow: true,
            session: Some(session.clone()),
            ..Options::default()
        },
    );

    // `--window-key wt` still picks up the `default`-keyed opencode update.
    let _ = app.poll_focus();
    assert_eq!(
        app.agent.as_deref(),
        Some("opencode"),
        "agent adopted from focus/default.json"
    );
    assert_eq!(app.root, repo, "repo adopted from focus/default.json");
    // This window's lockfile + key are intact.
    assert_eq!(session.window_key, "wt");

    // Live-reload OpenCode's theme incl. `everforest` / `evergreen`.
    let kv_dir = home.join(".local/state/opencode");
    fs::create_dir_all(&kv_dir).unwrap();
    let kv = kv_dir.join("kv.json");
    for theme_name in ["everforest", "evergreen"] {
        fs::write(&kv, format!("{{\"theme\":\"{}\"}}", theme_name)).unwrap();
        let env = EnvSnapshot::from_pairs(&[("HOME", home.to_string_lossy().as_ref())]);
        app.refresh_theme_with(&env);
        assert_eq!(
            app.theme,
            theme::preset("everforest", Mode::Dark).unwrap(),
            "kv.json theme={theme_name} hot-reloads everforest"
        );
    }

    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn window_key_mismatch_without_default_is_ignored() {
    let base = temp("base2");
    let session = Session::new(SessionPaths::with_base(&base), "wt");
    let mut app = App::new(
        PathBuf::from("/tmp/other"),
        Options {
            follow: true,
            session: Some(session),
            ..Options::default()
        },
    );
    let focus = Focus {
        repo_root: "/tmp/x".to_string(),
        agent: "opencode".to_string(),
        session_id: None,
        turn_checkpoint: None,
        window_key: "kitty-999".to_string(),
        updated_at: 1,
    };
    let jobs = app.apply_focus(focus);
    assert!(jobs.is_empty());
    assert_eq!(
        app.agent, None,
        "non-matching, non-default window_key is ignored"
    );
    let _ = fs::remove_dir_all(&base);
}

#[test]
fn q_dismissal_still_holds_for_adopted_default_focus() {
    let base = temp("base3");
    let session = Session::new(SessionPaths::with_base(&base), "wt");
    let repo = temp("repo3");
    // `q` on this window records dismissal for the repo.
    session::record_dismissal(&session, &repo.to_string_lossy()).expect("dismiss");
    let mut app = App::new(
        PathBuf::from("/tmp/other"),
        Options {
            follow: true,
            session: Some(session.clone()),
            ..Options::default()
        },
    );
    let focus = Focus {
        repo_root: repo.to_string_lossy().into_owned(),
        agent: "opencode".to_string(),
        session_id: None,
        turn_checkpoint: None,
        window_key: "default".to_string(),
        updated_at: u64::MAX,
    };
    let jobs = app.apply_focus(focus);
    assert!(jobs.is_empty(), "dismissed repo is not re-opened");
    assert_ne!(app.root, repo);
    let _ = fs::remove_dir_all(&base);
    let _ = fs::remove_dir_all(&repo);
}
