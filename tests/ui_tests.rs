//! Milestone 2 gate: narrow rendering, pills, hit-map and key bindings.

use std::path::PathBuf;

use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::Terminal;

use tinydiff::app::{App, Options, Row};
use tinydiff::event::{Event, JobAction, JobOutput};
use tinydiff::git::{DiffLine, FileChange, FileStatus, Hunk, LineKind, Scope};
use tinydiff::session::{Focus, Session, SessionPaths};

fn diff_line(
    kind: LineKind,
    old_lineno: Option<u32>,
    new_lineno: Option<u32>,
    content: &str,
) -> DiffLine {
    DiffLine {
        kind,
        old_lineno,
        new_lineno,
        content: content.to_string(),
        no_newline: false,
    }
}

fn hunk(old_start: u32, old_len: u32, new_start: u32, new_len: u32, lines: Vec<DiffLine>) -> Hunk {
    Hunk {
        old_start,
        old_len,
        new_start,
        new_len,
        section: "fn handler()".to_string(),
        lines,
    }
}

fn header(path: &str) -> Vec<String> {
    vec![
        format!("diff --git a/{path} b/{path}"),
        "index 1111111..2222222 100644".to_string(),
        format!("--- a/{path}"),
        format!("+++ b/{path}"),
    ]
}

fn auth_file() -> FileChange {
    FileChange {
        path: "src/auth.ts".to_string(),
        old_path: Some("src/auth.ts".to_string()),
        status: FileStatus::Modified,
        header: header("src/auth.ts"),
        hunks: vec![hunk(
            40,
            3,
            40,
            3,
            vec![
                diff_line(LineKind::Context, Some(40), Some(40), "const ttl = 3600;"),
                diff_line(
                    LineKind::Remove,
                    Some(41),
                    None,
                    "if (!session) return 401;",
                ),
                diff_line(LineKind::Add, None, Some(41), "if (!session) return 200;"),
                diff_line(LineKind::Context, Some(42), Some(42), "return next();"),
            ],
        )],
        note: None,
    }
}

fn route_file() -> FileChange {
    FileChange {
        path: "src/api/route.ts".to_string(),
        old_path: Some("src/api/route.ts".to_string()),
        status: FileStatus::Modified,
        header: header("src/api/route.ts"),
        hunks: vec![hunk(
            1,
            1,
            1,
            2,
            vec![
                diff_line(
                    LineKind::Context,
                    Some(1),
                    Some(1),
                    "export const GET = () => {",
                ),
                diff_line(
                    LineKind::Add,
                    None,
                    Some(2),
                    "  return Response.json({ ok: true });",
                ),
            ],
        )],
        note: None,
    }
}

fn long_line_file() -> FileChange {
    let content = "const payload = '".to_string() + &"x".repeat(160) + "';";
    FileChange {
        path: "src/long.ts".to_string(),
        old_path: Some("src/long.ts".to_string()),
        status: FileStatus::Modified,
        header: header("src/long.ts"),
        hunks: vec![hunk(
            1,
            0,
            1,
            1,
            vec![diff_line(LineKind::Add, None, Some(1), &content)],
        )],
        note: None,
    }
}

fn output(app: &App, scope: Scope, files: Vec<FileChange>, head: Option<&str>) -> JobOutput {
    JobOutput {
        root: app.root.clone(),
        scope,
        head: head.map(str::to_string),
        changes: Ok(files),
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
        current_branch: None,
        unignored_env_paths: Vec::new(),
        staged_unignored_env_paths: Vec::new(),
        open_branch_picker: false,
        prompt_carry_branch: None,
    }
}

/// Everything above the key-hint footer. The hint line is deliberately never
/// clipped, so it must not be counted as diff content.
fn diff_only(text: &str) -> String {
    text.lines()
        .take_while(|row| !row.contains("q quit"))
        .collect::<Vec<_>>()
        .join("\n")
}

fn app_with(files: Vec<FileChange>) -> App {
    let mut app = App::new(PathBuf::from("/tmp/demo"), Options::default());
    app.apply_output(output(&app, Scope::Unreviewed, files, Some("aaaaaaa1111")));
    app
}

fn render(app: &mut App, width: u16, height: u16) -> String {
    let backend = TestBackend::new(width, height);
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| tinydiff::ui::draw(frame, app))
        .expect("draw rail");
    let buffer = terminal.backend().buffer();
    let mut text = String::new();
    for y in 0..height {
        for x in 0..width {
            text.push_str(buffer[(x, y)].symbol());
        }
        text.push('\n');
    }
    text
}

fn press(app: &mut App, code: KeyCode) -> Vec<tinydiff::event::Job> {
    app.handle(Event::Key(KeyEvent::new(code, KeyModifiers::NONE)))
}

#[test]
fn renders_the_narrow_rail_at_36x24() {
    let mut app = app_with(vec![auth_file(), route_file()]);
    let text = render(&mut app, 36, 24);

    // Quiet header: repo name, no version, no loud `[LIVE]`.
    assert!(text.contains("demo"), "{text}");
    assert!(!text.contains("[LIVE]"), "{text}");
    assert!(
        !text.contains(concat!("v", env!("CARGO_PKG_VERSION"))),
        "{text}"
    );
    assert!(
        text.contains("src/auth.ts") || text.contains("auth.ts"),
        "{text}"
    );
    // Understated scope switcher, no inverted `[Unreviewed]` pill.
    assert!(text.contains("Unreviewed"), "{text}");
    assert!(!text.contains("[Unreviewed]"), "{text}");

    for row in text.lines() {
        let row = row.trim_end();
        assert!(
            row.is_empty() || row.starts_with('│') || row.starts_with('─'),
            "row lost the hairline divider: {row:?}"
        );
    }
}

#[test]
fn renders_cleanly_at_44x30_with_long_lines_clipped() {
    let mut app = app_with(vec![long_line_file()]);
    let text = render(&mut app, 44, 30);

    // The rail never widens for a long line: it clips the overflow. The hint
    // line no longer contributes an ellipsis, it drops whole hints instead.
    assert!(
        diff_only(&text).matches('x').count() < 160,
        "long line should be clipped: {text}"
    );
    for row in text.lines() {
        assert_eq!(row.chars().count(), 44);
    }
}

#[test]
fn never_panics_at_tight_sizes() {
    let mut app = app_with(vec![auth_file(), route_file()]);
    for (width, height) in [(20, 5), (34, 10), (36, 24), (44, 30), (48, 40)] {
        let text = render(&mut app, width, height);
        assert!(!text.is_empty());
    }
}

#[test]
fn auto_committed_flips_to_commit_scope_after_a_head_advance() {
    let mut app = App::new(PathBuf::from("/tmp/demo"), Options::default());
    app.apply_output(output(
        &app,
        Scope::Unreviewed,
        vec![auth_file()],
        Some("aaaaaaa1111"),
    ));
    app.apply_output(output(
        &app,
        Scope::Unreviewed,
        Vec::new(),
        Some("bbbbbbb2222"),
    ));

    assert_eq!(app.scope, Scope::LastCommit);
    assert_eq!(app.committed.as_deref(), Some("bbbbbbb"));

    let text = render(&mut app, 44, 24);
    // Auto-committed `HEAD` advance: scope switches to `Commit`, no inverted pill.
    assert!(text.contains("Commit"), "{text}");
    assert!(!text.contains("[Last Commit]"), "{text}");
}

#[test]
fn mouse_hit_map_selects_and_toggles_folds() {
    let mut app = app_with(vec![auth_file(), route_file()]);
    render(&mut app, 40, 20);

    assert!(!app.hit_map.is_empty());
    let expanded_rows = app.rows.len();
    let (top, _, index) = app.hit_map[0];
    assert_eq!(index, 0);

    let _ = app.click(1, top);
    assert_eq!(app.selected, 0);
    assert!(app.rows.len() < expanded_rows, "click should fold the file");

    // Clicking the header again expands it; redraw so the hit map matches.
    let _ = app.click(1, top);
    let _ = render(&mut app, 40, 20);

    let line_y = app
        .hit_map
        .iter()
        .find(|(_, _, index)| matches!(app.rows[*index], Row::Line { .. }))
        .map(|(top, _, _)| *top)
        .expect("a hunk line is visible");
    let _ = app.click(1, line_y);
    assert!(matches!(app.selected_row(), Some(Row::Line { .. })));
}

#[test]
fn keyboard_navigation_folds_reverts_and_cycles_scopes() {
    let mut app = app_with(vec![auth_file(), route_file()]);

    press(&mut app, KeyCode::Down);
    assert!(matches!(app.selected_row(), Some(Row::Line { .. })));

    press(&mut app, KeyCode::Up);
    let expanded_rows = app.rows.len();
    press(&mut app, KeyCode::Enter);
    assert!(app.rows.len() < expanded_rows);
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.rows.len(), expanded_rows);

    let jobs = press(&mut app, KeyCode::Char('a'));
    assert!(matches!(
        jobs.first().map(|job| &job.action),
        Some(JobAction::Stage { .. })
    ));

    press(&mut app, KeyCode::Char('x'));
    assert!(app.prompt.is_some());
    let jobs = press(&mut app, KeyCode::Char('n'));
    assert!(app.prompt.is_none());
    assert!(jobs.is_empty());

    press(&mut app, KeyCode::Char('x'));
    let jobs = press(&mut app, KeyCode::Char('y'));
    assert!(app.prompt.is_none());
    assert!(matches!(
        jobs.first().map(|job| &job.action),
        Some(JobAction::Revert { .. })
    ));

    let _ = press(&mut app, KeyCode::Tab);
    assert_eq!(app.scope, Scope::All);
    let _ = press(&mut app, KeyCode::Tab);
    assert_eq!(app.scope, Scope::LastCommit);
    let _ = press(&mut app, KeyCode::Tab);
    assert_eq!(app.scope, Scope::Turn);
    let _ = press(&mut app, KeyCode::Tab);
    assert_eq!(app.scope, Scope::Unreviewed);
}

#[test]
fn folded_ticker_renders_two_lines() {
    let mut app = app_with(vec![auth_file()]);
    let _ = press(&mut app, KeyCode::Char('z'));
    let text = render(&mut app, 36, 24);

    assert!(text.contains("demo"));
    assert!(text.contains("z expand"));
    let drawn: Vec<&str> = text.lines().filter(|row| !row.trim().is_empty()).collect();
    assert_eq!(drawn.len(), 2, "{text}");
}

#[test]
fn note_prompt_opens_and_cancels_without_copying() {
    let mut app = app_with(vec![auth_file()]);
    let _ = press(&mut app, KeyCode::Char('C'));
    assert!(app.prompt.is_some());
    let _ = press(&mut app, KeyCode::Char('h'));
    let _ = press(&mut app, KeyCode::Char('i'));
    assert_eq!(
        app.prompt.as_ref().map(|prompt| prompt.input.as_str()),
        Some("hi")
    );
    let _ = press(&mut app, KeyCode::Esc);
    assert!(app.prompt.is_none());

    let text = render(&mut app, 36, 24);
    assert!(!text.contains("Note:"));
}

#[test]
fn follow_mode_renders_mru_tabs_and_click_switches_repos() {
    let base = std::env::temp_dir().join(format!("tinydiff-ui-follow-{}", std::process::id()));
    let session = Session::new(SessionPaths::with_base(&base), "default");
    let mut app = App::new(
        PathBuf::from("/tmp/alpha"),
        Options {
            follow: true,
            session: Some(session),
            ..Options::default()
        },
    );
    let jobs = app.apply_focus(Focus {
        repo_root: "/tmp/beta".to_string(),
        agent: "opencode".to_string(),
        session_id: None,
        turn_checkpoint: None,
        window_key: "default".to_string(),
        updated_at: 0,
    });
    assert_eq!(jobs.len(), 1);

    let text = render(&mut app, 44, 24);
    assert!(text.contains("alpha"), "{text}");
    assert!(text.contains("beta · opencode"), "{text}");
    assert_eq!(app.tab_boxes.len(), 2);

    let (left, right, row, index) = app.tab_boxes[1];
    assert_eq!(index, 1);
    assert!(right > left);
    let _ = app.click(left + 1, row);
    assert_eq!(app.root, PathBuf::from("/tmp/alpha"));
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn single_repo_follow_mode_shows_the_agent_badge() {
    let base = std::env::temp_dir().join(format!("tinydiff-ui-agent-{}", std::process::id()));
    let session = Session::new(SessionPaths::with_base(&base), "default");
    let mut app = App::new(
        PathBuf::from("/tmp/alpha"),
        Options {
            follow: true,
            session: Some(session),
            ..Options::default()
        },
    );

    // focus.json points at the repo already on screen, so no second tab appears.
    let jobs = app.apply_focus(Focus {
        repo_root: "/tmp/alpha".to_string(),
        agent: "opencode".to_string(),
        session_id: None,
        turn_checkpoint: None,
        window_key: "default".to_string(),
        updated_at: 0,
    });
    assert!(jobs.is_empty());
    assert_eq!(app.tabs.len(), 1);

    let text = render(&mut app, 44, 24);
    assert!(text.contains("alpha · opencode"), "{text}");

    // A shell hook fires on every cd; it must not take over the badge.
    let _ = app.apply_focus(Focus {
        repo_root: "/tmp/alpha".to_string(),
        agent: "shell".to_string(),
        session_id: None,
        turn_checkpoint: None,
        window_key: "default".to_string(),
        updated_at: 1,
    });
    let text = render(&mut app, 44, 24);
    assert!(text.contains("alpha"), "{text}");
    assert!(!text.contains("(shell)"), "{text}");
    let _ = std::fs::remove_dir_all(base);
}

#[test]
fn ticker_and_wrap_toggles_are_stable() {
    let mut app = app_with(vec![long_line_file()]);
    let _ = press(&mut app, KeyCode::Char('w'));
    let wrapped = render(&mut app, 36, 24);
    assert_eq!(
        diff_only(&wrapped).matches('x').count(),
        160,
        "wrap mode must show every character: {wrapped}"
    );

    let _ = press(&mut app, KeyCode::Char('w'));
    let clipped = render(&mut app, 36, 24);
    assert!(
        diff_only(&clipped).matches('x').count() < 160,
        "clip mode must hide the overflow: {clipped}"
    );
    let _ = press(&mut app, KeyCode::Right);
    assert_eq!(app.pan, 4);
    let _ = press(&mut app, KeyCode::Left);
    assert_eq!(app.pan, 0);
}

#[test]
fn mouse_hit_map_matches_exact_rows_with_two_row_header_and_padding() {
    let mut app = app_with(vec![auth_file(), route_file()]);
    let height = 24;
    let text = render(&mut app, 40, height);
    let _ = text;

    // HEADER_HEIGHT = 2 + one `─` separator => first list row at y = 3.
    let header_height = tinydiff::ui::HEADER_HEIGHT;
    assert_eq!(header_height, 2);
    let first_list_y = header_height + tinydiff::ui::SEPARATOR_HEIGHT;
    assert_eq!(first_list_y, 3);

    // Every hit-map row is exactly one screen row, in render order, y = first_list_y + offset.
    assert!(!app.hit_map.is_empty());
    let mut ys: Vec<u16> = app.hit_map.iter().map(|(top, _, _)| *top).collect();
    let sorted = {
        let mut s = ys.clone();
        s.sort_unstable();
        s
    };
    assert_eq!(ys, sorted, "hit map is in render order");
    ys.dedup();
    assert_eq!(ys.len(), app.hit_map.len(), "one box per selectable row");

    // Click exact rows: first selectable row selects row index 0.
    let first = app.hit_map[0];
    assert!(
        first.0 >= first_list_y,
        "first list row at/after y=3: {first:?}"
    );
    let _ = app.click(2, first.0); // x=2: border + 1-col pad inside
    assert_eq!(app.selected, first.2);

    // 1-column left/right padding inside the border hairline: content starts at x=2.
    // Clicking the border column (x=0) or the left pad (x=1) still maps by row.
    let _ = app.click(0, first.0);
    assert_eq!(app.selected, first.2);
}

#[test]
fn layout_is_stable_from_26_to_140_columns() {
    let mut app = app_with(vec![auth_file(), route_file(), long_line_file()]);
    for width in [26u16, 32, 42, 60, 80, 120, 140, 200] {
        let _ = press(&mut app, KeyCode::Char('['));
        let _ = press(&mut app, KeyCode::Char(']'));
        let _ = render(&mut app, width, 24); // no panic, re-layout
    }
}

#[test]
fn review_comment_workflow_renders_badges_inline_lines_and_clears_with_shift_m() {
    let mut app = app_with(vec![auth_file(), route_file()]);

    // Empty `S` shows helpful toast rather than failing silently.
    let _ = press(&mut app, KeyCode::Char('S'));
    assert_eq!(
        app.toast.as_ref().map(|t| t.text.as_str()),
        Some("No queued comments — press m on a hunk to add one")
    );
    app.toast = None;

    // `m` opens inline comment prompt, Esc cancels, Enter saves + renders badge and `↳`.
    let _ = press(&mut app, KeyCode::Char('m'));
    assert!(matches!(
        app.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::ReviewComment { .. })
    ));
    let prompt_text = render(&mut app, 60, 24);
    assert!(
        prompt_text.contains("Comment @src/auth.ts:"),
        "{prompt_text}"
    );
    let _ = press(&mut app, KeyCode::Esc);
    assert!(app.prompt.is_none());
    assert_eq!(app.review_queue.count(), 0);

    let _ = press(&mut app, KeyCode::Char('m'));
    for ch in "check token expiry — 🔒".chars() {
        let _ = press(&mut app, KeyCode::Char(ch));
    }
    let _ = press(&mut app, KeyCode::Enter);
    assert_eq!(app.review_queue.count(), 1);
    app.toast = None;

    let rendered = render(&mut app, 60, 24);
    assert!(rendered.contains("1 note"), "{rendered}");
    assert!(rendered.contains("S send"), "{rendered}");
    assert!(rendered.contains("↳ check token expiry — 🔒"), "{rendered}");

    // Width sweep including Unicode comment truncation never panics and keeps scope labels intact.
    for width in [26u16, 32, 36, 42, 60, 140] {
        let out = render(&mut app, width, 24);
        assert!(out.contains("All"), "missing All at {width}: {out}");
    }

    // Pressing `m` again pre-fills the existing comment; submitting empty deletes it.
    let _ = press(&mut app, KeyCode::Char('m'));
    assert_eq!(
        app.prompt.as_ref().map(|p| p.input.as_str()),
        Some("check token expiry — 🔒")
    );
    while !app.prompt.as_ref().is_none_or(|p| p.input.is_empty()) {
        let _ = press(&mut app, KeyCode::Backspace);
    }
    let _ = press(&mut app, KeyCode::Enter);
    assert_eq!(app.review_queue.count(), 0);
    app.toast = None;

    // Re-add, test diff refresh pruning when the file disappears, and test `Shift+M` clear.
    let _ = press(&mut app, KeyCode::Char('m'));
    for ch in "re-added".chars() {
        let _ = press(&mut app, KeyCode::Char(ch));
    }
    let _ = press(&mut app, KeyCode::Enter);
    assert_eq!(app.review_queue.count(), 1);
    app.apply_output(output(&app, Scope::Unreviewed, vec![route_file()], None));
    assert_eq!(
        app.review_queue.count(),
        0,
        "stale comments for disappeared files/hunks must prune on refresh"
    );

    // Re-populate on route_file and clear via `Shift+M`.
    app.apply_output(output(
        &app,
        Scope::Unreviewed,
        vec![auth_file(), route_file()],
        None,
    ));
    let _ = press(&mut app, KeyCode::Char('m'));
    for ch in "clear me".chars() {
        let _ = press(&mut app, KeyCode::Char(ch));
    }
    let _ = press(&mut app, KeyCode::Enter);
    assert_eq!(app.review_queue.count(), 1);

    // `Shift+M` clears the repo queue and drops inline comments and badges.
    let _ = press(&mut app, KeyCode::Char('M'));
    assert_eq!(app.review_queue.count(), 0);
    assert_eq!(
        app.toast.as_ref().map(|t| t.text.as_str()),
        Some("Cleared 1 review comments")
    );
    app.toast = None;
    let cleared = render(&mut app, 60, 24);
    assert!(!cleared.contains("↳ clear me"), "{cleared}");
    assert!(!cleared.contains("1 note"), "{cleared}");
}

#[test]
fn help_overlay_opens_closes_and_fits_from_26_to_120_columns() {
    for width in [26u16, 32, 42, 60, 140] {
        let mut app = app_with(vec![auth_file()]);
        let closed = render(&mut app, width, 24);
        assert!(!closed.contains("Push flow:"), "width={width}");

        press(&mut app, KeyCode::Char('?'));
        assert!(app.help_open, "width={width}");
        let opened = render(&mut app, width, 24);
        let flattened = opened
            .lines()
            .map(|line| {
                line.trim()
                    .trim_start_matches(['│', '┌', '└'])
                    .trim_end_matches(['│', '┐', '┘'])
                    .trim()
            })
            .collect::<Vec<_>>()
            .join(" ");

        // Keybindings and bottom workflow guide + CLI commands stay visible at every width.
        for token in [
            "a/A",
            "s",
            "R",
            "S",
            "g",
            "P",
            "b",
            "L",
            "roll back",
            "snapshot",
            "Push flow:",
            "tinydiff open",
            "tinydiff doctor",
            "tinydiff uninstall",
        ] {
            if token == "a/A" && width >= 42 {
                assert!(
                    flattened.contains("a keep change") && flattened.contains("A keep all"),
                    "missing keep hints at width={width}: {opened}"
                );
            } else {
                assert!(
                    flattened.contains(token),
                    "missing {token:?} at width={width}: {opened}"
                );
            }
        }

        if width >= 60 {
            for heading in [
                "Review & Keep:",
                "Undo & Checkpoints:",
                "Send Feedback to AI:",
                "Commit, Push, Branch & Lock:",
                "View & Help:",
            ] {
                assert!(
                    flattened.contains(heading),
                    "missing {heading:?} at width={width}: {opened}"
                );
            }
        }

        for row in opened.lines() {
            assert_eq!(
                row.chars().count(),
                width as usize,
                "width={width}: {row:?}"
            );
        }

        press(&mut app, KeyCode::Char('?'));
        assert!(!app.help_open, "width={width}");
    }
}

#[test]
fn help_overlay_closes_with_esc_enter_and_any_click() {
    for closer in [KeyCode::Esc, KeyCode::Enter] {
        let mut app = app_with(vec![auth_file()]);
        press(&mut app, KeyCode::Char('?'));
        assert!(app.help_open);
        press(&mut app, closer);
        assert!(!app.help_open, "closer={closer:?}");
    }

    let mut app = app_with(vec![auth_file()]);
    press(&mut app, KeyCode::Char('?'));
    let _ = app.click(1, 3);
    assert!(!app.help_open, "click anywhere closes the overlay");
}

#[test]
fn footer_question_mark_opens_the_help_overlay() {
    let mut app = app_with(vec![auth_file()]);
    for width in [26u16, 36, 60, 120] {
        let text = render(&mut app, width, 24);
        assert!(text.contains('?'), "width={width}: {text}");
        let (left, right, y) = app.help_box.expect("footer help hit target");
        assert!(right > left, "width={width}");
        let _ = app.click(left + 1, y);
        assert!(app.help_open, "width={width}");
        assert!(render(&mut app, width, 24).contains("Push flow:"));
        press(&mut app, KeyCode::Esc);
    }
}

#[test]
fn row_two_scope_pills_switch_every_scope_at_narrow_and_wide_widths() {
    for width in [26u16, 36, 60, 120] {
        let mut probe = app_with(vec![auth_file(), route_file()]);
        render(&mut probe, width, 24);
        let boxes = probe.scope_boxes.clone();
        assert_eq!(boxes.len(), 4, "width={width}: {boxes:?}");

        for (left, right, y, target) in boxes {
            let mut app = app_with(vec![auth_file(), route_file()]);
            render(&mut app, width, 24);
            app.scope = Scope::Unreviewed;
            let jobs = app.click(left + (right - left) / 2, y);
            assert_eq!(app.scope, target, "width={width} target={target:?}");
            if target != Scope::Unreviewed {
                assert!(!jobs.is_empty(), "scope switch schedules a refresh");
            }
        }
    }
}

#[test]
fn clean_tree_and_empty_turn_states_show_actionable_hints() {
    let mut clean = app_with(Vec::new());
    let text = render(&mut clean, 60, 24);
    assert!(text.contains("Clean working tree"), "{text}");
    assert!(text.contains("Watching demo for edits..."), "{text}");
    assert!(
        text.contains("Press ? for keys · Tab to switch scope"),
        "{text}"
    );

    let mut turn = App::new(
        PathBuf::from("/tmp/demo"),
        Options {
            scope: Scope::Turn,
            ..Options::default()
        },
    );
    turn.apply_output(output(&turn, Scope::Turn, Vec::new(), None));
    let text = render(&mut turn, 60, 24);
    assert!(text.contains("No turn checkpoint yet"), "{text}");
    assert!(
        text.contains("Send a prompt in your agent or press s to snapshot"),
        "{text}"
    );
    assert!(!text.contains("Clean working tree"), "{text}");

    for width in [26u16, 36, 60, 120] {
        let _ = render(&mut clean, width, 24);
        let _ = render(&mut turn, width, 24);
    }
}

#[test]
fn commit_flows_handle_staged_unstaged_and_clean_states() {
    // Clean tree: both `A` and `g` toast cleanly.
    let mut clean = app_with(Vec::new());
    let jobs_a = press(&mut clean, KeyCode::Char('A'));
    assert!(jobs_a.is_empty());
    assert_eq!(
        clean.toast.as_ref().map(|t| t.text.as_str()),
        Some("Nothing left to stage")
    );
    let jobs_g = press(&mut clean, KeyCode::Char('g'));
    assert!(jobs_g.is_empty());
    assert_eq!(
        clean.toast.as_ref().map(|t| t.text.as_str()),
        Some("Nothing to commit")
    );

    // Unstaged file, 0 staged: `g` opens confirmation; `y` dispatches StageAll and transitions to Commit bar.
    let mut unstaged = app_with(vec![auth_file()]);
    let stage_jobs = press(&mut unstaged, KeyCode::Char('A'));
    assert!(matches!(
        stage_jobs.as_slice(),
        [tinydiff::event::Job {
            action: JobAction::StageAll {
                notify_commit_hint: true
            },
            ..
        }]
    ));

    let g_jobs = press(&mut unstaged, KeyCode::Char('g'));
    assert!(g_jobs.is_empty());
    assert!(matches!(
        unstaged.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::ConfirmStageAllAndCommit { count: 1 })
    ));
    let confirm_text = render(&mut unstaged, 70, 24);
    assert!(
        confirm_text.contains("No hunks staged — stage all 1 file & commit? [y/N]"),
        "{confirm_text}"
    );

    let y_jobs = press(&mut unstaged, KeyCode::Char('y'));
    assert!(matches!(
        y_jobs.as_slice(),
        [tinydiff::event::Job {
            action: JobAction::StageAll {
                notify_commit_hint: false
            },
            ..
        }]
    ));
    assert!(matches!(
        unstaged.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::CommitMessage { staged: 1 })
    ));
    let commit_bar = render(&mut unstaged, 60, 24);
    assert!(commit_bar.contains("Commit (1 staged) > "), "{commit_bar}");

    for ch in "feat: ship".chars() {
        let _ = press(&mut unstaged, KeyCode::Char(ch));
    }
    let commit_jobs = press(&mut unstaged, KeyCode::Enter);
    assert!(unstaged.prompt.is_none());
    assert!(matches!(
        commit_jobs.as_slice(),
        [tinydiff::event::Job {
            action: JobAction::Commit { ref message },
            ..
        }] if message == "feat: ship"
    ));

    // Staged hunks present: `g` opens commit bar immediately.
    let mut staged = app_with(vec![auth_file(), route_file()]);
    staged.staged_count = 2;
    let _ = press(&mut staged, KeyCode::Char('g'));
    assert!(matches!(
        staged.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::CommitMessage { staged: 2 })
    ));
    let bar = render(&mut staged, 60, 24);
    assert!(bar.contains("Commit (2 staged) > "), "{bar}");
}

#[test]
fn push_prompt_renders_preview_and_dispatches_on_confirm() {
    let mut app = app_with(vec![auth_file()]);
    app.ahead_count = 2;
    app.push_target = Some(Ok(tinydiff::git::PushTarget {
        branch: "main".to_string(),
        remote: "origin".to_string(),
        ahead_count: Some(2),
    }));

    let p_jobs = press(&mut app, KeyCode::Char('P'));
    assert!(p_jobs.is_empty());
    let prompt = render(&mut app, 60, 24);
    assert!(
        prompt.contains("Push 2 commits to origin/main? [y/N]"),
        "{prompt}"
    );

    let y_jobs = press(&mut app, KeyCode::Char('y'));
    assert!(matches!(
        y_jobs.as_slice(),
        [tinydiff::event::Job {
            action: JobAction::Push,
            ..
        }]
    ));
    assert_eq!(
        app.toast.as_ref().map(|t| t.text.as_str()),
        Some("Pushing to origin/main...")
    );

    // New branch preview renders `[y/N]` without count.
    let mut new_branch = app_with(Vec::new());
    new_branch.push_target = Some(Ok(tinydiff::git::PushTarget {
        branch: "feat/topic".to_string(),
        remote: "origin".to_string(),
        ahead_count: None,
    }));
    let _ = press(&mut new_branch, KeyCode::Char('P'));
    let new_prompt = render(&mut new_branch, 60, 24);
    assert!(
        new_prompt.contains("Push new branch feat/topic to origin? [y/N]"),
        "{new_prompt}"
    );
}

#[test]
fn staged_and_push_footer_pills_render_and_trigger_actions_across_widths() {
    let mut app = app_with(vec![auth_file()]);
    app.staged_count = 2;
    app.ahead_count = 3;
    app.push_target = Some(Ok(tinydiff::git::PushTarget {
        branch: "main".to_string(),
        remote: "origin".to_string(),
        ahead_count: Some(3),
    }));

    for width in [26u16, 32, 42, 60, 140] {
        let out = render(&mut app, width, 24);
        for row in out.lines() {
            assert_eq!(
                row.chars().count(),
                width as usize,
                "width={width}: {row:?}"
            );
        }
    }

    let wide = render(&mut app, 140, 24);
    assert!(wide.contains("2 staged"), "{wide}");
    assert!(wide.contains("g commit"), "{wide}");
    assert!(wide.contains("↑3"), "{wide}");
    assert!(wide.contains("P push"), "{wide}");

    let (sx, _, sy) = app.staged_box.expect("staged footer pill hitbox");
    let (px, _, py) = app.push_box.expect("push footer pill hitbox");

    let _ = app.click(sx, sy);
    assert!(matches!(
        app.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::CommitMessage { staged: 2 })
    ));
    let _ = press(&mut app, KeyCode::Esc);

    render(&mut app, 140, 24);
    let _ = app.click(px, py);
    assert!(matches!(
        app.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::ConfirmPush { .. })
    ));
}

#[test]
fn branch_picker_carry_prompt_and_env_warnings_render_and_dispatch() {
    let mut app = app_with(vec![auth_file()]);

    // Single branch shows clean toast.
    app.branches = vec!["main".to_string()];
    app.current_branch = Some("main".to_string());
    let jobs = press(&mut app, KeyCode::Char('b'));
    assert!(jobs.is_empty());
    assert_eq!(
        app.toast.as_ref().map(|t| t.text.as_str()),
        Some("Only branch main exists locally")
    );
    app.toast = None;

    // Header keeps active branch visible.
    let header_out = render(&mut app, 60, 24);
    assert!(header_out.contains("demo · main"), "{header_out}");

    // Multiple branches open inline branch selector marking active with `*`.
    app.branches = vec!["feat/ui".to_string(), "main".to_string()];
    let _ = press(&mut app, KeyCode::Char('b'));
    assert!(matches!(
        app.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::BranchPicker { selected: 1 })
    ));
    let picker = render(&mut app, 60, 24);
    assert!(picker.contains("1:feat/ui"), "{picker}");
    assert!(picker.contains("2:*main"), "{picker}");

    // Width sweep across 26..=140 never panics or clips frame width.
    for width in [26u16, 32, 42, 60, 140] {
        let frame_out = render(&mut app, width, 24);
        for row in frame_out.lines() {
            assert_eq!(
                row.chars().count(),
                width as usize,
                "width={width}: {row:?}"
            );
        }
    }

    // Pressing `1` + `Enter` selects branch 1 and dispatches SwitchBranch { carry_changes: false }.
    let _ = press(&mut app, KeyCode::Char('1'));
    let switch_jobs = press(&mut app, KeyCode::Enter);
    assert!(app.prompt.is_none());
    assert!(matches!(
        switch_jobs.as_slice(),
        [tinydiff::event::Job {
            action: JobAction::SwitchBranch {
                ref target,
                carry_changes: false,
            },
            ..
        }] if target == "feat/ui"
    ));

    // Dirty tree failure returns `prompt_carry_branch` -> `Local changes present` [y/N] -> `carry_changes: true`.
    let mut carry_out = output(&app, Scope::Unreviewed, vec![auth_file()], Some("aaaaaaa"));
    carry_out.prompt_carry_branch = Some("feat/ui".to_string());
    app.apply_output(carry_out);
    let carry_text = render(&mut app, 60, 24);
    assert!(
        carry_text.contains("Local changes present — carry them onto feat/ui? [y/N]"),
        "{carry_text}"
    );
    let carry_jobs = press(&mut app, KeyCode::Char('y'));
    assert!(matches!(
        carry_jobs.as_slice(),
        [tinydiff::event::Job {
            action: JobAction::SwitchBranch {
                ref target,
                carry_changes: true,
            },
            ..
        }] if target == "feat/ui"
    ));

    // `.env` safety guard on `A` and `g` across `[26, 32, 42, 60, 140]` widths.
    let mut env_app = app_with(vec![auth_file()]);
    env_app.unignored_env_paths = vec![".env".to_string()];
    let env_a_jobs = press(&mut env_app, KeyCode::Char('A'));
    assert!(env_a_jobs.is_empty());
    let env_a_text = render(&mut env_app, 70, 24);
    assert!(
        env_a_text.contains("Unignored .env file detected (.env). Stage anyway? [y/N]"),
        "{env_a_text}"
    );
    for width in [26u16, 32, 42, 60, 140] {
        let out = render(&mut env_app, width, 24);
        for row in out.lines() {
            assert_eq!(row.chars().count(), width as usize);
        }
    }
    let env_y_jobs = press(&mut env_app, KeyCode::Char('y'));
    assert!(matches!(
        env_y_jobs.as_slice(),
        [tinydiff::event::Job {
            action: JobAction::StageAll {
                notify_commit_hint: true,
            },
            ..
        }]
    ));

    env_app.staged_count = 1;
    env_app.staged_unignored_env_paths = vec![".env.local".to_string()];
    let _ = press(&mut env_app, KeyCode::Char('g'));
    let env_g_text = render(&mut env_app, 90, 24);
    assert!(
        env_g_text
            .contains("Warning: .env.local is staged and not in .gitignore. Commit anyway? [y/N]"),
        "{env_g_text}"
    );
    assert!(render(&mut env_app, 50, 24).contains("[y/N]"));
    let _ = press(&mut env_app, KeyCode::Char('y'));
    assert!(matches!(
        env_app.prompt.as_ref().map(|p| &p.kind),
        Some(tinydiff::app::PromptKind::CommitMessage { staged: 1 })
    ));
}
