//! Milestone 3 gate: adapter install/idempotency/uninstall, stdout contracts,
//! focus hot-swap and the `q` dismissal cooldown.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use serde_json::{json, Map, Value};

use tinydiff::agents::{self, AdapterContext, CheckStatus};
use tinydiff::app::{App, Options};
use tinydiff::event::Event;
use tinydiff::launcher::{self, TerminalKind};
use tinydiff::session::{self, EnvSnapshot, Focus, Session, SessionPaths};

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp_home(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let home = std::env::temp_dir().join(format!(
        "tinydiff-agents-{label}-{}-{unique}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).expect("temp home");
    home
}

fn context(home: &Path) -> AdapterContext {
    AdapterContext::new(
        home.to_path_buf(),
        PathBuf::from("/opt/tinydiff/bin/tinydiff"),
    )
}

struct JsonCase {
    id: &'static str,
    file: &'static str,
    event: &'static str,
    wrapped: bool,
    managed: usize,
}

const JSON_CASES: [JsonCase; 6] = [
    JsonCase {
        id: "claude",
        file: ".claude/settings.json",
        event: "SessionStart",
        wrapped: true,
        managed: 5,
    },
    JsonCase {
        id: "codex",
        file: ".codex/hooks.json",
        event: "SessionStart",
        wrapped: true,
        managed: 3,
    },
    JsonCase {
        id: "gemini",
        file: ".gemini/settings.json",
        event: "SessionStart",
        wrapped: true,
        managed: 4,
    },
    JsonCase {
        id: "droid",
        file: ".factory/settings.json",
        event: "SessionStart",
        wrapped: true,
        managed: 3,
    },
    JsonCase {
        id: "copilot",
        file: ".copilot/hooks/tinydiff.json",
        event: "sessionStart",
        wrapped: false,
        managed: 3,
    },
    JsonCase {
        id: "cursor",
        file: ".cursor/hooks.json",
        event: "sessionStart",
        wrapped: false,
        managed: 3,
    },
];

fn managed_event_entries(text: &str, agent: &str) -> usize {
    fn contains_managed(value: &Value, agent: &str) -> bool {
        match value {
            Value::String(text) => agents::is_managed_command(text, agent),
            Value::Array(items) => items.iter().any(|item| contains_managed(item, agent)),
            Value::Object(map) => map.values().any(|value| contains_managed(value, agent)),
            _ => false,
        }
    }
    let root: Value = serde_json::from_str(text).expect("adapter wrote valid JSON");
    root.get("hooks")
        .and_then(Value::as_object)
        .map(|hooks| {
            hooks
                .values()
                .filter(|entries| contains_managed(entries, agent))
                .count()
        })
        .unwrap_or(0)
}

fn seed(path: &Path, event: &str, wrapped: bool) {
    let mut root = Map::new();
    if wrapped {
        root.insert("model".to_string(), json!("keep-me"));
        let mut hooks = Map::new();
        hooks.insert(
            event.to_string(),
            json!([{
                "matcher": "",
                "hooks": [{"type": "command", "command": "echo user-hook"}]
            }]),
        );
        root.insert("hooks".to_string(), Value::Object(hooks));
    } else {
        root.insert("version".to_string(), json!(1));
        root.insert("settings".to_string(), json!({"theme": "keep"}));
        let mut hooks = Map::new();
        hooks.insert(event.to_string(), json!([{"command": "echo user-hook"}]));
        root.insert("hooks".to_string(), Value::Object(hooks));
    }
    let text = serde_json::to_string_pretty(&Value::Object(root)).expect("seed json");
    session::write_atomic(path, text.as_bytes()).expect("seed write");
}

#[test]
fn json_adapters_merge_idempotently_and_preserve_user_hooks() {
    for case in JSON_CASES {
        let home = temp_home(case.id);
        let ctx = context(&home);
        let adapter = agents::by_id(case.id).expect("adapter registered");
        let path = home.join(case.file);
        seed(&path, case.event, case.wrapped);

        let first = adapter.install(&ctx).expect("install");
        assert!(first.changed, "{} should change the seeded file", case.id);

        let text = fs::read_to_string(&path).expect("installed file");
        assert!(
            text.contains(&format!("--agent {}", case.id)),
            "{} missing its managed command: {text}",
            case.id
        );
        if case.id == "claude" {
            assert!(text.contains("PreToolUse"), "missing guard event: {text}");
            assert!(
                text.contains("\"matcher\": \"Bash\""),
                "missing Bash matcher: {text}"
            );
            assert!(
                text.contains("guard push --agent claude"),
                "missing guard command: {text}"
            );
        }
        assert_eq!(
            managed_event_entries(&text, case.id),
            case.managed,
            "{} registered the wrong event count: {text}",
            case.id
        );
        assert!(
            text.contains("user-hook"),
            "{} dropped a user hook",
            case.id
        );
        assert!(
            text.contains("keep-me") || text.contains("keep"),
            "{} dropped unrelated keys",
            case.id
        );

        let second = adapter.install(&ctx).expect("second install");
        assert!(!second.changed, "{} install is not idempotent", case.id);
        assert_eq!(
            fs::read_to_string(&path).expect("stable file"),
            text,
            "{} duplicated a hook",
            case.id
        );

        assert!(adapter.uninstall(&ctx).expect("uninstall"), "{}", case.id);
        let after = fs::read_to_string(&path).unwrap_or_default();
        assert!(
            !after.contains(&format!("--agent {}", case.id)),
            "{} left a managed hook: {after}",
            case.id
        );
        assert!(
            after.contains("user-hook"),
            "{} removed a user hook",
            case.id
        );
        assert!(
            after.contains("keep-me") || after.contains("keep"),
            "{} removed unrelated keys",
            case.id
        );
        let _ = fs::remove_dir_all(home);
    }
}

#[test]
fn cline_chains_and_restores_the_users_task_start_script() {
    let home = temp_home("cline");
    let ctx = context(&home);
    let adapter = agents::by_id("cline").expect("cline");
    let path = home.join(".cline/hooks/TaskStart");
    let chain = home.join(".cline/hooks/TaskStart.tinydiff-chain");
    let original = "#!/bin/sh\necho user-task\n";
    fs::create_dir_all(path.parent().expect("hooks dir")).expect("mkdir");
    fs::write(&path, original).expect("seed script");

    let first = adapter.install(&ctx).expect("install");
    assert!(first.changed);
    let text = fs::read_to_string(&path).expect("script");
    assert!(text.contains("tinydiff-managed"));
    assert!(text.contains("--agent cline"));
    assert_eq!(fs::read_to_string(&chain).expect("chain"), original);

    let second = adapter.install(&ctx).expect("second install");
    assert!(!second.changed);
    assert_eq!(fs::read_to_string(&path).expect("stable script"), text);

    assert!(adapter.uninstall(&ctx).expect("uninstall"));
    assert_eq!(fs::read_to_string(&path).expect("restored"), original);
    assert!(!chain.exists());
    let _ = fs::remove_dir_all(home);
}

#[test]
fn opencode_plugin_is_a_v2_default_definition() {
    let home = temp_home("opencode");
    let ctx = context(&home);
    let adapter = agents::by_id("opencode").expect("opencode");
    let path = home.join(".config/opencode/plugins/tinydiff.js");

    adapter.install(&ctx).expect("install");
    let text = fs::read_to_string(&path).expect("plugin");
    // OpenCode 2 rejects anything else: no default export with an id and setup
    // is the exact "Plugin must export a default definition" failure.
    assert!(text.contains("export default {"));
    assert!(text.contains("id: \"tinydiff\""));
    assert!(text.contains("setup(ctx)"));
    assert!(text.contains("ctx.event.subscribe()"));
    assert!(text.contains("\"session.created\": \"start\""));
    assert!(text.contains("\"file.edited\": \"file\""));
    assert!(text.contains("\"session.deleted\": \"end\""));
    assert!(text.contains("stdio: \"ignore\""));
    // Events carry their own location: the signal must not run in OpenCode's dir.
    assert!(text.contains("cwd: typeof directory"));
    assert!(text.contains("event.location?.directory"));
    // tool.execute.before throws before a locked push reaches the agent.
    assert!(text.contains("tool.execute.before"), "{text}");
    assert!(text.contains("spawnSync(\"tinydiff\""), "{text}");
    assert!(
        text.contains("[\"guard\", \"push\", \"--agent\", \"opencode\"]"),
        "{text}"
    );
    assert!(text.contains("throw new Error(reason)"), "{text}");

    let second = adapter.install(&ctx).expect("second install");
    assert!(!second.changed);
    assert_eq!(fs::read_to_string(&path).expect("stable plugin"), text);

    assert!(adapter.uninstall(&ctx).expect("uninstall"));
    assert!(!path.exists());
    let _ = fs::remove_dir_all(home);
}

#[test]
fn shell_blocks_are_fenced_async_and_reversible() {
    let home = temp_home("shell");
    let ctx = context(&home);
    let adapter = agents::by_id("shell").expect("shell");
    let bashrc = home.join(".bashrc");
    let fish = home.join(".config/fish/config.fish");
    fs::create_dir_all(fish.parent().expect("fish dir")).expect("mkdir");
    fs::write(&bashrc, "export PATH=$PATH:/opt/bin\n").expect("bashrc");
    fs::write(&fish, "set -gx EDITOR vim\n").expect("fish");

    let report = adapter.install(&ctx).expect("install");
    assert_eq!(report.files.len(), 2, "both rc files should be updated");
    let bash = fs::read_to_string(&bashrc).expect("bash");
    assert!(bash.contains("# >>> tinydiff shell hook >>>"));
    assert!(bash.contains("tinydiff signal --agent shell"));
    assert!(bash.contains("& )"));
    assert!(bash.contains("export PATH=$PATH:/opt/bin"));
    let fish_text = fs::read_to_string(&fish).expect("fish");
    assert!(fish_text.contains("--on-event fish_prompt"));
    assert!(fish_text.contains("set -gx EDITOR vim"));

    let second = adapter.install(&ctx).expect("second install");
    assert!(!second.changed);
    assert_eq!(fs::read_to_string(&bashrc).expect("stable bash"), bash);
    assert_eq!(fs::read_to_string(&fish).expect("stable fish"), fish_text);

    assert!(adapter.uninstall(&ctx).expect("uninstall"));
    assert_eq!(
        fs::read_to_string(&bashrc).expect("bash restored"),
        "export PATH=$PATH:/opt/bin\n"
    );
    assert_eq!(
        fs::read_to_string(&fish).expect("fish restored"),
        "set -gx EDITOR vim\n"
    );
    let _ = fs::remove_dir_all(home);
}

#[test]
fn powershell_hook_lands_in_the_5_1_profile_and_fires_on_cd() {
    let home = temp_home("powershell");
    let ctx = context(&home);
    let dir = home.join("Documents/WindowsPowerShell");
    fs::create_dir_all(&dir).expect("mkdir");
    let profile = dir.join("Microsoft.PowerShell_profile.ps1");
    fs::write(&profile, "Set-Alias ll Get-ChildItem\n").expect("seed");

    let adapter = agents::by_id("shell").expect("shell");
    let report = adapter.install(&ctx).expect("install");
    assert_eq!(report.files, vec![profile.clone()]);

    let text = fs::read_to_string(&profile).expect("profile");
    assert!(
        text.contains("Set-Alias ll Get-ChildItem"),
        "the user's own profile lines survive"
    );
    assert!(
        text.contains("function global:prompt"),
        "the hook has to run on every prompt, not once at load"
    );
    assert!(text.contains("$here -ne $global:TinydiffLastLocation"));
    assert!(text.contains("signal --agent shell --event cwd"));

    let second = adapter.install(&ctx).expect("second install");
    assert!(!second.changed, "re-running setup must not duplicate");

    assert!(adapter.uninstall(&ctx).expect("uninstall"));
    assert_eq!(
        fs::read_to_string(&profile).expect("restored"),
        "Set-Alias ll Get-ChildItem\n"
    );
    let _ = fs::remove_dir_all(home);
}

#[test]
fn powershell_profile_follows_a_redirected_documents_folder() {
    let home = temp_home("onedrive");
    let ctx = context(&home);
    let dir = home.join("OneDrive/Documents/PowerShell");
    fs::create_dir_all(&dir).expect("mkdir");

    let adapter = agents::by_id("shell").expect("shell");
    let report = adapter.install(&ctx).expect("install");
    let profile = dir.join("Microsoft.PowerShell_profile.ps1");
    assert_eq!(report.files, vec![profile.clone()]);
    assert!(fs::read_to_string(&profile)
        .expect("profile")
        .contains("function global:prompt"));
    let _ = fs::remove_dir_all(home);
}

#[test]
fn every_adapter_signal_process_matches_its_stdout_contract() {
    let home = temp_home("contract");
    let repo = home.join("repo");
    fs::create_dir_all(repo.join(".git")).expect("repo");

    for adapter in agents::all() {
        let output = Command::new(env!("CARGO_BIN_EXE_tinydiff"))
            .args(["signal", "--agent", adapter.id(), "--event", "start"])
            .current_dir(&repo)
            .env("HOME", &home)
            .env("USERPROFILE", &home)
            .env("TINYDIFF_AUTO", "0")
            .output()
            .expect("run tinydiff signal");
        assert_eq!(
            output.status.code(),
            Some(0),
            "{} must exit 0: {}",
            adapter.id(),
            String::from_utf8_lossy(&output.stderr)
        );
        let expected = adapter.stdout_protocol().bytes();
        assert_eq!(
            output.stdout,
            expected.as_bytes(),
            "{} stdout must be exactly {expected:?}, got {:?}",
            adapter.id(),
            String::from_utf8_lossy(&output.stdout)
        );
    }
    let _ = fs::remove_dir_all(home);
}

fn make_repo(home: &Path, name: &str) -> PathBuf {
    let root = home.join(name);
    fs::create_dir_all(root.join("src")).expect("src");
    let status = Command::new("git")
        .args(["-c", "init.defaultBranch=main", "init", "-q"])
        .current_dir(&root)
        .status()
        .expect("git init");
    assert!(status.success(), "git init failed");
    root
}

fn focus(repo: &Path, agent: &str, window_key: &str) -> Focus {
    Focus {
        repo_root: repo.to_string_lossy().into_owned(),
        agent: agent.to_string(),
        session_id: Some(format!("session-{agent}")),
        turn_checkpoint: None,
        window_key: window_key.to_string(),
        updated_at: session::now_secs(),
    }
}

#[test]
fn focus_hot_swaps_tabs_and_q_starts_the_dismissal_cooldown() {
    let home = temp_home("focus");
    let alpha = make_repo(&home, "alpha");
    let beta = make_repo(&home, "beta");
    let session = Session::new(SessionPaths::with_base(home.join("state")), "default");

    let options = Options {
        follow: true,
        session: Some(session.clone()),
        ..Options::default()
    };
    let mut app = App::new(alpha.clone(), options);

    app.expanded.insert("src/alpha.ts".to_string());
    app.order.push("src/alpha.ts".to_string());
    app.selected = 2;
    app.scroll = 5;
    app.pan = 4;

    session::write_focus(&session, &focus(&beta, "opencode", "default")).expect("focus beta");
    let jobs = app.handle(Event::FocusChanged);
    assert_eq!(app.root, beta);
    assert_eq!(app.agent.as_deref(), Some("opencode"));
    assert_eq!(app.tabs.len(), 2);
    assert_eq!(app.tabs[1].root, alpha);
    assert_eq!(app.tabs[1].scroll, 5);
    assert!(app.tabs[1].expanded.contains("src/alpha.ts"));
    assert!(
        jobs.iter().any(|job| job.root == beta),
        "a focus switch must refresh the new repository"
    );

    session::write_focus(&session, &focus(&alpha, "claude", "default")).expect("focus alpha");
    let _ = app.handle(Event::FocusChanged);
    assert_eq!(app.root, alpha);
    assert_eq!(app.agent.as_deref(), Some("claude"));
    assert_eq!(app.selected, 2);
    assert_eq!(app.scroll, 5);
    assert_eq!(app.pan, 4);
    assert!(app.expanded.contains("src/alpha.ts"));

    session::write_focus(&session, &focus(&beta, "gemini", "other-window")).expect("other window");
    let _ = app.handle(Event::FocusChanged);
    assert_eq!(app.root, alpha, "focus from another window must be ignored");

    let _ = app.handle(Event::Key(KeyEvent::new(
        KeyCode::Char('q'),
        KeyModifiers::NONE,
    )));
    assert!(app.should_quit());
    assert!(session::dismissal_active(
        &session,
        &alpha.to_string_lossy()
    ));
    assert!(!session::dismissal_active(
        &session,
        &beta.to_string_lossy()
    ));

    session::clear_dismissal(&session).expect("manual launch clears");
    assert!(!session::dismissal_active(
        &session,
        &alpha.to_string_lossy()
    ));
    let _ = fs::remove_dir_all(home);
}

#[test]
fn split_panes_share_focus_and_lock_files_via_explicit_key() {
    let home = temp_home("panes");
    let home_value = home.to_string_lossy().into_owned();

    // WT and tmux pane markers are per-pane; the derived keys must still match.
    let wt_left = EnvSnapshot::from_pairs(&[("HOME", &home_value), ("WT_SESSION", "guid-left")]);
    let wt_right = EnvSnapshot::from_pairs(&[("HOME", &home_value), ("WT_SESSION", "guid-right")]);
    assert_eq!(Session::from_env(&wt_left, None).window_key, "wt");
    assert_eq!(Session::from_env(&wt_right, None).window_key, "wt");

    let tmux_left = EnvSnapshot::from_pairs(&[
        ("HOME", &home_value),
        ("TMUX", "/tmp/tmux-501/default,1,0"),
        ("TMUX_PANE", "%1"),
    ]);
    let tmux_right = EnvSnapshot::from_pairs(&[
        ("HOME", &home_value),
        ("TMUX", "/tmp/tmux-501/default,1,0"),
        ("TMUX_PANE", "%2"),
    ]);
    assert_eq!(
        Session::from_env(&tmux_left, None).window_key,
        Session::from_env(&tmux_right, None).window_key
    );

    // The launcher hands the spawning pane's key to the new `--follow` process.
    let plan = launcher::split_plan(
        TerminalKind::WindowsTerminal { wsl: false },
        &home,
        Path::new("/opt/tinydiff/bin/tinydiff"),
        "pane-shared",
        None,
    )
    .expect("wt split plan");
    assert!(
        plan.args
            .windows(2)
            .any(|pair| pair == ["--window-key", "pane-shared"]),
        "{:?}",
        plan.args
    );
    assert_eq!(
        plan.args[plan.args.len() - 3..].join(" "),
        "; move-focus left"
    );

    // Even with different WT_SESSION values, the explicit key selects the same
    // focus and lock files and the state written by one pane is visible to the
    // other.
    let left = Session::from_env(&wt_left, Some("pane-shared"));
    let right = Session::from_env(&wt_right, Some("pane-shared"));
    assert_eq!(
        left.paths.focus_file(&left.window_key),
        right.paths.focus_file(&right.window_key)
    );
    assert_eq!(
        left.paths.lock_file(&left.window_key),
        right.paths.lock_file(&right.window_key)
    );

    session::write_focus(&left, &focus(&home, "claude", "pane-shared"))
        .expect("write focus from the left pane");
    session::register_rail(&left, &home.to_string_lossy()).expect("register rail");
    let seen = session::read_focus(&right).expect("right pane sees the focus");
    assert_eq!(seen.window_key, "pane-shared");
    assert_eq!(seen.agent, "claude");
    assert!(session::rail_alive(&right), "the same lockfile is shared");
    let _ = fs::remove_dir_all(home);
}

#[test]
fn spawned_follow_process_honours_the_window_key_across_panes() {
    let home = temp_home("follow-key");
    let repo = make_repo(&home, "app");
    let status = Command::new("git")
        .args(["-c", "init.defaultBranch=main", "init", "-q"])
        .current_dir(&repo)
        .status()
        .expect("run git init");
    assert!(status.success(), "git init failed");
    let home_value = home.to_string_lossy().into_owned();
    let env = EnvSnapshot::from_pairs(&[("HOME", &home_value)]);
    let shared = Session::from_env(&env, Some("pane-shared"));
    session::record_dismissal(&shared, &repo.to_string_lossy()).expect("seed dismissal");

    // The child gets a different WT_SESSION, exactly like a freshly split pane.
    // `XDG_RUNTIME_DIR` is cleared so the child's runtime base matches `shared`
    // (`$HOME/.tinydiff`); otherwise on Linux CI the child reads a different
    // lockfile dir and never sees the `--window-key` dismissal.
    let mut child = Command::new(env!("CARGO_BIN_EXE_tinydiff"))
        .args(["--follow", "--window-key", "pane-shared"])
        .current_dir(&repo)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("WT_SESSION", "guid-right-pane")
        .env_remove("XDG_RUNTIME_DIR")
        .env_remove("TINYDIFF_DIR")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn the follow rail");

    // The rail clears the dismissal before entering its event loop, so poll
    // for that state and then stop the child instead of driving the TUI.
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut cleared = false;
    while Instant::now() < deadline {
        if !session::dismissal_active(&shared, &repo.to_string_lossy()) {
            cleared = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(25));
    }
    let _ = child.kill();
    let exit = child.wait();
    // Capture the child's exit status + stderr for diagnostics if it failed.
    let mut stderr = String::new();
    if let Some(mut pipe) = child.stderr.take() {
        use std::io::Read;
        let _ = pipe.read_to_string(&mut stderr);
    }
    let lock = shared.paths.lock_file("pane-shared");
    assert!(
        cleared,
        "the spawned --follow process ignored --window-key\n  exit={exit:?}\n  stderr={stderr}\n  lock={}\n  home={}",
        lock.display(),
        home.display()
    );

    // Guard the premise: without the flag the same child would derive "wt".
    let derived = Session::from_env(
        &EnvSnapshot::from_pairs(&[("HOME", &home_value), ("WT_SESSION", "guid-right-pane")]),
        None,
    );
    assert_eq!(derived.window_key, "wt");
    let _ = fs::remove_dir_all(home);
}

#[test]
fn driver_runs_every_signal_contract_and_reports_configs() {
    let home = temp_home("doctor");
    let ctx = context(&home);
    let env = EnvSnapshot::from_pairs(&[("HOME", &home.to_string_lossy())]);
    let report = agents::run_doctor(&ctx, &env, &home);

    for adapter in agents::all() {
        let name = format!("signal {}", adapter.id());
        let check = report
            .checks
            .iter()
            .find(|check| check.name == name)
            .expect("signal check");
        assert_eq!(
            check.status,
            CheckStatus::Ok,
            "{} contract: {}",
            adapter.id(),
            check.detail
        );
    }
    assert!(report
        .checks
        .iter()
        .any(|check| check.name == "terminal split"));
    let _ = fs::remove_dir_all(home);
}

#[test]
fn guard_coverage_is_honest_about_hook_only_adapters() {
    for id in ["claude", "opencode", "gemini", "qwen"] {
        assert!(agents::guard_is_full(id), "{id} sees every command");
    }
    for id in ["codex", "copilot", "cursor", "droid", "cline", "shell"] {
        assert!(
            !agents::guard_is_full(id),
            "{id} only has the pre-push hook + run shim"
        );
    }
}

#[test]
fn p1_preserves_key_order_indent_backup_and_jsonc_safety() {
    let home = temp_home("p1-json");
    let ctx = context(&home);
    let claude = agents::by_id("claude").unwrap();
    let settings = home.join(".claude/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();

    // Unsorted keys + 4-space indent + no trailing newline.
    let original = "{\n    \"zebra\": true,\n    \"alpha\": 1,\n    \"middle\": \"keep\"\n}";
    fs::write(&settings, original).unwrap();

    claude.install(&ctx).unwrap();
    let after = fs::read_to_string(&settings).unwrap();
    let z = after.find("\"zebra\"").unwrap();
    let a = after.find("\"alpha\"").unwrap();
    let m = after.find("\"middle\"").unwrap();
    assert!(z < a && a < m, "key order lost:\n{after}");
    assert!(
        after.contains("    \"zebra\""),
        "4-space indent lost:\n{after}"
    );
    assert!(!after.ends_with('\n'), "trailing newline preference lost");
    let backup = home.join(".claude/settings.json.tinydiff.bak");
    assert_eq!(fs::read_to_string(&backup).unwrap(), original);

    // JSONC comments parse cleanly in `read_json_object` (for doctor) and are not
    // silently stripped on write.
    let gemini_path = home.join(".gemini/settings.json");
    fs::create_dir_all(gemini_path.parent().unwrap()).unwrap();
    fs::write(
        &gemini_path,
        "{\n  // keep my comment\n  \"ui\": { \"theme\": \"nord\" },\n}\n",
    )
    .unwrap();
    assert!(agents::read_json_object(&gemini_path).is_ok());
    let gemini = agents::by_id("gemini").unwrap();
    assert!(gemini.install(&ctx).is_err());

    let _ = fs::remove_dir_all(home);
}

// ---------------------------------------------------------------------------
// Phase 1: turn-start signal hooks for Claude, Gemini, OpenCode.
// ---------------------------------------------------------------------------

#[test]
fn claude_user_prompt_submit_emits_turn_start() {
    let home = temp_home("claude-turn");
    let repo = make_repo(&home, "repo");

    let ctx = context(&home);
    let adapter = agents::by_id("claude").expect("claude");
    adapter.install(&ctx).expect("install claude");

    let output = Command::new(env!("CARGO_BIN_EXE_tinydiff"))
        .args(["signal", "--agent", "claude", "--event", "turn-start"])
        .current_dir(&repo)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TINYDIFF_AUTO", "1")
        .output()
        .expect("run signal turn-start");

    assert_eq!(
        output.status.code(),
        Some(0),
        "claude turn-start must exit 0"
    );
    assert_eq!(output.stdout, b"", "claude stdout must be empty");

    let cp = tinydiff::checkpoint::latest_checkpoint(&repo)
        .expect("list checkpoints")
        .expect("checkpoint exists");
    assert_eq!(cp.label, "claude", "label must be the agent name");

    let _ = fs::remove_dir_all(home);
}

#[test]
fn gemini_before_agent_emits_strict_json_stdout() {
    let home = temp_home("gemini-turn");
    let repo = make_repo(&home, "repo");

    let ctx = context(&home);
    let adapter = agents::by_id("gemini").expect("gemini");
    adapter.install(&ctx).expect("install gemini");

    let output = Command::new(env!("CARGO_BIN_EXE_tinydiff"))
        .args(["signal", "--agent", "gemini", "--event", "turn-start"])
        .current_dir(&repo)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TINYDIFF_AUTO", "1")
        .output()
        .expect("run signal turn-start");

    assert_eq!(
        output.status.code(),
        Some(0),
        "gemini turn-start must exit 0"
    );
    assert_eq!(output.stdout.len(), 3, "gemini stdout must be 3 bytes");
    assert_eq!(
        output.stdout,
        b"{}
",
        "gemini stdout mismatch"
    );
    let stdout_str = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout_str.lines().count(),
        1,
        "gemini stdout must be exactly one line"
    );

    let _ = fs::remove_dir_all(home);
}

#[test]
fn opencode_plugin_debounces_turn_start() {
    let home = temp_home("opencode-turn");
    let ctx = context(&home);
    let adapter = agents::by_id("opencode").expect("opencode");
    let path = home.join(".config/opencode/plugins/tinydiff.js");

    adapter.install(&ctx).expect("install opencode");
    let text = fs::read_to_string(&path).expect("plugin");

    assert!(
        text.contains("activeTurns"),
        "plugin must track active turns"
    );
    assert!(
        text.contains("lastTurnAt"),
        "plugin must track last turn time"
    );
    assert!(
        text.contains("TURN_DEBOUNCE_MS"),
        "plugin must define debounce window"
    );
    assert!(
        text.contains("emitTurnStart"),
        "plugin must have emitTurnStart"
    );
    assert!(
        text.contains("session.status"),
        "plugin must listen to session.status"
    );
    assert!(
        text.contains("statusType === \"busy\""),
        "plugin must emit on busy"
    );
    assert!(
        text.contains("statusType === \"idle\""),
        "plugin must clear on idle"
    );
    assert!(
        text.contains("message.updated"),
        "plugin must listen to message.updated"
    );
    assert!(
        text.contains("role === \"user\""),
        "plugin must filter user messages"
    );

    let _ = fs::remove_dir_all(home);
}

#[test]
fn turn_start_signal_captures_checkpoint_in_focus() {
    let home = temp_home("turn-focus");
    let repo = make_repo(&home, "repo");

    let runtime = home.join(".tinydiff");
    let runtime_text = runtime.to_string_lossy().into_owned();
    let home_text = home.to_string_lossy().into_owned();
    let session = tinydiff::session::Session::new(
        tinydiff::session::SessionPaths::from_env(&tinydiff::session::EnvSnapshot::from_pairs(&[
            ("HOME", &home_text),
            ("TINYDIFF_DIR", &runtime_text),
        ])),
        "default",
    );

    let output = Command::new(env!("CARGO_BIN_EXE_tinydiff"))
        .args(["signal", "--agent", "claude", "--event", "launch"])
        .current_dir(&repo)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TINYDIFF_DIR", &runtime)
        .env("TINYDIFF_AUTO", "1")
        .output()
        .expect("run signal launch");

    assert_eq!(output.status.code(), Some(0));

    let focus = tinydiff::session::read_focus(&session).expect("focus written");
    assert!(
        focus.turn_checkpoint.is_some(),
        "focus must have turn_checkpoint"
    );
    assert!(!focus.turn_checkpoint.as_deref().unwrap().is_empty());

    let cp = tinydiff::checkpoint::latest_checkpoint(&repo)
        .expect("list checkpoints")
        .expect("checkpoint exists");
    assert_eq!(focus.turn_checkpoint.as_deref().unwrap(), cp.oid);

    let _ = fs::remove_dir_all(home);
}

#[test]
fn p1_relocation_env_vars_and_exact_token_matching() {
    let home = temp_home("p1-reloc");
    let custom_claude = home.join("custom-claude");
    let custom_codex = home.join("custom-codex");
    let custom_gemini = home.join("custom-gemini");
    let custom_xdg = home.join("custom-xdg");
    let env = EnvSnapshot::from_pairs(&[
        ("HOME", home.to_str().unwrap()),
        ("CLAUDE_CONFIG_DIR", custom_claude.to_str().unwrap()),
        ("CODEX_HOME", custom_codex.to_str().unwrap()),
        ("GEMINI_CLI_HOME", custom_gemini.to_str().unwrap()),
        ("XDG_CONFIG_HOME", custom_xdg.to_str().unwrap()),
    ]);
    let mut ctx = AdapterContext::from_env(&env);
    ctx.binary = PathBuf::from("/opt/tinydiff/bin/tinydiff");

    let batch = agents::run_setup(
        &ctx,
        &[
            "claude".into(),
            "codex".into(),
            "gemini".into(),
            "opencode".into(),
        ],
        false,
    )
    .unwrap();
    assert!(batch.errors.is_empty(), "{:?}", batch.errors);
    assert!(custom_claude.join("settings.json").is_file());
    assert!(custom_codex.join("hooks.json").is_file());
    assert!(custom_gemini.join(".gemini/settings.json").is_file());
    assert!(custom_xdg.join("opencode/plugins/tinydiff.js").is_file());

    // Exact token match: `claude` must not match `--agent claude-code`.
    assert!(agents::is_managed_command(
        "\"C:\\Program Files\\tinydiff.exe\" signal --agent claude --event start",
        "claude"
    ));
    assert!(!agents::is_managed_command(
        "tinydiff signal --agent claude-code --event start",
        "claude"
    ));

    // P2: iTerm2 / Ghostty / VS Code detection + Qwen adapter.
    assert_eq!(
        launcher::detect(&EnvSnapshot::from_pairs(&[("TERM_PROGRAM", "iTerm.app")])),
        TerminalKind::ITerm2
    );
    assert_eq!(
        launcher::detect(&EnvSnapshot::from_pairs(&[("TERM_PROGRAM", "vscode")])),
        TerminalKind::VsCode
    );
    assert_eq!(
        launcher::detect(&EnvSnapshot::from_pairs(&[("TERM_PROGRAM", "ghostty")])),
        TerminalKind::Ghostty
    );
    assert!(agents::by_id("qwen").is_some());

    let _ = fs::remove_dir_all(home);
}
