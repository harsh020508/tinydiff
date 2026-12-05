mod support;

use std::process::Command;

use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;
use tinydiff::agents::SignalEvent;
use tinydiff::app::{App, Options};
use tinydiff::checkpoint;
use tinydiff::event::JobOutput;
use tinydiff::git::Scope;
use tinydiff::session::EnvSnapshot;
use tinydiff::signal::{self, SignalRequest};
use tinydiff::ui;

fn press(app: &mut App, code: KeyCode) {
    let _ = app.handle(tinydiff::event::Event::Key(KeyEvent::new(
        code,
        KeyModifiers::NONE,
    )));
}

#[test]
fn turns_list_prints_newest_first_and_signal_records_attribution() {
    let fixture = support::repo("turns-list");
    let root = fixture.path();
    support::write(root, "a.txt", "v1\n");
    support::commit_all(root, "init");

    let home = support::unique_dir("turns-home");
    let runtime = home.path.join(".tinydiff");
    let env = EnvSnapshot::from_pairs(&[
        ("HOME", home.path.to_str().unwrap()),
        ("USERPROFILE", home.path.to_str().unwrap()),
        ("TINYDIFF_DIR", runtime.to_str().unwrap()),
        ("TINYDIFF_AUTO", "1"),
    ]);

    // Turn 1 via signal with session_id.
    let out1 = signal::execute(&SignalRequest {
        agent: "claude".to_string(),
        event: SignalEvent::TurnStart,
        cwd: root.to_path_buf(),
        stdin: r#"{"session_id":"sess-alpha-1234"}"#.to_string(),
        dry_run: false,
        auto: true,
        env: env.clone(),
    });
    assert_eq!(out1.error, None);

    // Modify file and record Turn 2.
    support::write(root, "a.txt", "v2\n");
    let cp2 = checkpoint::create_checkpoint(root, "opencode:turn-2")
        .expect("cp2")
        .expect("some cp2");

    let exe = env!("CARGO_BIN_EXE_tinydiff");
    let cli = Command::new(exe)
        .args(["turns", "--list"])
        .arg(root)
        .output()
        .expect("run tinydiff turns --list");
    assert!(
        cli.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&cli.stderr)
    );
    let stdout = String::from_utf8_lossy(&cli.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(lines.len() >= 2, "stdout: {stdout}");
    assert!(lines[0].contains("opencode:turn-2"), "stdout: {stdout}");
    assert!(lines[0].contains(&cp2.oid[..7]), "stdout: {stdout}");
    assert!(lines[1].contains("claude:sess-alp"), "stdout: {stdout}");
}

#[test]
fn rollback_prompt_can_target_an_older_turn_and_header_shows_attribution() {
    let fixture = support::repo("turns-ui");
    let root = fixture.path();
    support::write(root, "a.txt", "base\n");
    support::commit_all(root, "init");

    // Turn 1: base
    let cp1 = checkpoint::create_checkpoint(root, "claude:t1")
        .expect("cp1")
        .expect("some cp1");
    // Turn 2: intermediate
    support::write(root, "a.txt", "turn2\n");
    let cp2 = checkpoint::create_checkpoint(root, "claude:t2")
        .expect("cp2")
        .expect("some cp2");
    // Current dirty worktree
    support::write(root, "a.txt", "turn3\n");

    let mut app = App::new(
        root.to_path_buf(),
        Options {
            scope: Scope::Turn,
            ..Options::default()
        },
    );
    app.apply_output(JobOutput {
        root: root.to_path_buf(),
        scope: Scope::Turn,
        head: None,
        changes: Ok(Vec::new()),
        message: None,
        error: None,
        undo_len: 0,
        unreviewed_dirty: false,
        staged_count: 0,
        unstaged_count: 0,
        ahead_count: 0,
        push_target: None,
        open_push_prompt: false,
        branches: Vec::new(),
        current_branch: Some("main".to_string()),
        unignored_env_paths: Vec::new(),
        staged_unignored_env_paths: Vec::new(),
        open_branch_picker: false,
        prompt_carry_branch: None,
        latest_turn_label: Some(cp2.label.clone()),
        latest_turn_oid: Some(cp2.oid.clone()),
    });

    // Header renders turn attribution on Turn scope.
    let backend = TestBackend::new(90, 20);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
    let row0: String = (0..90)
        .map(|x| terminal.backend().buffer()[(x, 0)].symbol().to_string())
        .collect();
    assert!(row0.contains("claude:t2"), "header row0: {row0}");

    // Press `R`, move down to index 1 (older turn cp1), confirm with `y`.
    press(&mut app, KeyCode::Char('R'));
    assert!(app.prompt.is_some());
    press(&mut app, KeyCode::Down);
    press(&mut app, KeyCode::Char('y'));

    let content = std::fs::read_to_string(root.join("a.txt")).unwrap();
    assert_eq!(
        content, "base\n",
        "rolled back to older turn cp1 ({})",
        cp1.oid
    );
}
