//! Milestone 2 gate: narrow rendering, pills, hit-map and key bindings.

mod support;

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
        non_utf8: false,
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
        non_utf8: false,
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
        non_utf8: false,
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
        latest_turn_label: None,
        latest_turn_oid: None,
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
    // Understated scope switcher (abbreviated beside the lock pill), no
    // inverted `[Unreviewed]` pill.
    let row_two = text.lines().nth(1).unwrap_or_default();
    assert!(
        row_two.contains("Unreviewed") || row_two.contains("Unrev") || row_two.contains(" U "),
        "{text}"
    );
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
    // Auto-committed `HEAD` advance: scope switches to `Commit` (abbreviated
    // at this width), no inverted pill.
    let row_two = text.lines().nth(1).unwrap_or_default();
    assert!(
        row_two.contains("Commit") || row_two.contains("Cmt") || row_two.contains(" C "),
        "{text}"
    );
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
    assert_eq!(app.scope, Scope::Staged);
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
fn staged_scope_unstages_on_x_without_revert_prompt() {
    let mut app = app_with(vec![auth_file()]);
    app.scope = Scope::Staged;

    let stage_jobs = press(&mut app, KeyCode::Char('a'));
    assert!(stage_jobs.is_empty());
    assert!(app.toast.is_some());

    let jobs = press(&mut app, KeyCode::Char('x'));
    assert!(app.prompt.is_none());
    assert!(matches!(
        jobs.first().map(|job| &job.action),
        Some(JobAction::Unstage { .. })
    ));

    let mut empty = App::new(
        PathBuf::from("/tmp/demo"),
        Options {
            scope: Scope::Staged,
            ..Options::default()
        },
    );
    empty.apply_output(output(&empty, Scope::Staged, Vec::new(), None));
    let text = render(&mut empty, 60, 24);
    assert!(text.contains("Nothing staged"), "{text}");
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
        let row_two = out.lines().nth(1).unwrap_or_default();
        assert!(
            row_two.contains("All") || row_two.contains(" A ") || row_two.contains("·A·"),
            "missing All scope at {width}: {out}"
        );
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
    for width in [26u16, 36, 60, 120] {
        let mut app = app_with(vec![auth_file()]);
        let closed = render(&mut app, width, 24);
        assert!(!closed.contains("Navigate:"), "width={width}");

        press(&mut app, KeyCode::Char('?'));
        assert!(app.help_open, "width={width}");
        let opened = render(&mut app, width, 24);
        assert!(opened.contains("Navigate:"), "width={width}");
        if width >= 40 {
            for label in ["Review:", "Turn:", "Notes:", "Git:"] {
                assert!(opened.contains(label), "width={width}: missing {label}");
            }
            for phrase in [
                "a keep",
                "x revert",
                "u undo",
                "A keep all",
                "s save",
                "R rollback",
                "m note",
                "S send",
                "M clear",
                "g commit",
                "P push",
                "b branch",
                "L lock",
            ] {
                assert!(
                    opened.contains(phrase),
                    "width={width}: missing {phrase:?}: {opened}"
                );
            }
        }
        if width >= 60 {
            assert!(opened.contains("View:"), "width={width}: {opened}");
            assert!(opened.contains("CLI:"), "width={width}: {opened}");
        }
        if width >= 120 {
            for group in [
                "Review: a keep · x revert · u undo · A keep all",
                "Turn: s save checkpoint · R rollback · m note · S send",
                "Notes: M clear · g commit (Tab suggests) · P push",
                "Git: b branch · L lock · c copy · C copy note",
                "View: w wrap · z expand · ← → pan · [ ] resize · ? help · q quit",
            ] {
                assert!(opened.contains(group), "width={width}: {opened}");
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
        assert!(render(&mut app, width, 24).contains("Navigate:"));
        press(&mut app, KeyCode::Esc);
    }
}

#[test]
fn row_two_scope_pills_switch_every_scope_at_narrow_and_wide_widths() {
    for width in [26u16, 36, 60, 120] {
        let mut probe = app_with(vec![auth_file(), route_file()]);
        render(&mut probe, width, 24);
        let boxes = probe.scope_boxes.clone();
        assert_eq!(boxes.len(), 5, "width={width}: {boxes:?}");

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
fn push_lock_pill_is_always_visible_and_clickable() {
    let fixture = support::repo("ui-lock");
    let mut app = App::new(fixture.path().to_path_buf(), Options::default());

    for width in [26u16, 32, 42, 60, 140] {
        app.push_locked = false;
        let open = render(&mut app, width, 24);
        let open_row = open.lines().nth(1).unwrap_or_default();
        app.push_locked = true;
        let locked = render(&mut app, width, 24);
        let locked_row = locked.lines().nth(1).unwrap_or_default();

        match width {
            26 => {
                assert!(
                    open_row.contains(" ○ L ") || open_row.contains(" ○ Open "),
                    "width={width}: {open_row:?}"
                );
                assert!(
                    locked_row.contains(" ● L ") || locked_row.contains(" ● Locked "),
                    "width={width}: {locked_row:?}"
                );
            }
            32 => {
                assert!(
                    open_row.contains(" ○ Open ") || open_row.contains(" ○ Push: Open "),
                    "width={width}: {open_row:?}"
                );
                assert!(
                    locked_row.contains(" ● Locked ") || locked_row.contains(" ● Push: Locked "),
                    "width={width}: {locked_row:?}"
                );
            }
            42 => {
                assert!(
                    open_row.contains(" ○ Open ") || open_row.contains(" ○ Push: Open "),
                    "width={width}: {open_row:?}"
                );
                assert!(
                    locked_row.contains(" ● Locked ") || locked_row.contains(" ● Push: Locked "),
                    "width={width}: {locked_row:?}"
                );
            }
            _ => {
                assert!(
                    open_row.contains(" ○ Push: Open "),
                    "width={width}: {open_row:?}"
                );
                assert!(
                    locked_row.contains(" ● Push: Locked "),
                    "width={width}: {locked_row:?}"
                );
            }
        }
    }

    app.push_locked = false;
    render(&mut app, 60, 24);
    let (left, _right, row) = app.lock_box.expect("lock pill hit box");
    let jobs = app.click(left + 1, row);
    assert!(jobs.is_empty());
    assert!(app.push_locked);
    assert_eq!(
        app.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("Push locked — AI blocked (P still pushes)")
    );
    press(&mut app, KeyCode::Char('L'));
    assert!(!app.push_locked);
    assert_eq!(
        app.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("Push unlocked")
    );
}

#[test]
fn workflow_pills_appear_at_gate_widths_without_clipping() {
    let fixture = support::repo("ui-footer");
    let mut app = App::new(fixture.path().to_path_buf(), Options::default());
    app.apply_output(output(
        &app,
        Scope::Unreviewed,
        Vec::new(),
        Some("aaaaaaa1111"),
    ));
    app.staged_count = 2;
    app.ahead_count = 3;

    for width in [26u16, 32, 42, 60, 140] {
        let text = render(&mut app, width, 24);
        let footer = text
            .lines()
            .rev()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default();
        assert_eq!(footer.chars().count(), width as usize, "{footer:?}");
        assert!(footer.contains('?'), "width={width}: {footer:?}");
        if width >= 42 {
            assert!(
                footer.contains("2 staged · g commit"),
                "width={width}: {footer:?}"
            );
        }
        if width >= 60 {
            assert!(footer.contains("↑3 · P push"), "width={width}: {footer:?}");
        }
    }
}

#[test]
fn commit_prompt_shows_ghost_suggestion_accepts_tab_and_refuses_blank() {
    let fixture = support::repo("ui-commit");
    support::write(fixture.path(), "app.rs", "fn main() {}\n");
    support::git_ok(fixture.path(), &["add", "app.rs"]);
    let mut app = App::new(fixture.path().to_path_buf(), Options::default());

    press(&mut app, KeyCode::Char('g'));
    assert!(matches!(
        app.prompt.as_ref().map(|prompt| &prompt.kind),
        Some(tinydiff::app::PromptKind::CommitMessage { staged: 1, .. })
    ));
    let text = render(&mut app, 60, 24);
    assert!(text.contains("Commit message (1 files) > "), "{text}");
    assert!(text.contains("Update app.rs [Tab]"), "{text}");

    press(&mut app, KeyCode::Tab);
    assert_eq!(
        app.prompt.as_ref().map(|p| p.input.as_str()),
        Some("Update app.rs")
    );
    assert!(!render(&mut app, 60, 24).contains("[Tab]"));

    press(&mut app, KeyCode::Esc);
    press(&mut app, KeyCode::Char('g'));
    press(&mut app, KeyCode::Char('X'));
    assert_eq!(app.prompt.as_ref().map(|p| p.input.as_str()), Some("X"));
    assert!(!render(&mut app, 60, 24).contains("[Tab]"));

    press(&mut app, KeyCode::Backspace);
    press(&mut app, KeyCode::Enter);
    assert!(app.prompt.is_some(), "blank commit must be refused");
    assert_eq!(
        app.toast.as_ref().map(|toast| toast.text.as_str()),
        Some("Commit message required")
    );
}

#[test]
fn stage_all_confirmation_uses_plain_english_and_suggests_a_message() {
    let fixture = support::repo("ui-stage-all");
    support::write(fixture.path(), "README.md", "base\nupdated\n");
    support::write(fixture.path(), "new.txt", "new\n");
    let mut app = App::new(fixture.path().to_path_buf(), Options::default());

    press(&mut app, KeyCode::Char('A'));
    assert!(matches!(
        app.prompt.as_ref().map(|prompt| &prompt.kind),
        Some(tinydiff::app::PromptKind::ConfirmStageAllAndCommit { count: 2, .. })
    ));
    assert!(render(&mut app, 60, 24).contains("Stage all 2 files and save a commit? [y/N]"));

    let jobs = press(&mut app, KeyCode::Char('y'));
    assert!(jobs
        .iter()
        .any(|job| matches!(job.action, JobAction::StageAll)));
    assert!(matches!(
        app.prompt.as_ref().map(|prompt| &prompt.kind),
        Some(tinydiff::app::PromptKind::CommitMessage { .. })
    ));
}

#[test]
fn push_confirmation_names_upstream_or_new_branch() {
    let fixture = support::repo("ui-push-prompt");
    let remote = support::bare_repo("ui-push-remote");
    let root = fixture.path();
    support::add_origin(root, remote.path.as_path());
    support::write(root, "feature.txt", "feature\n");
    support::commit_all(root, "Add feature");

    let mut app = App::new(root.to_path_buf(), Options::default());
    press(&mut app, KeyCode::Char('P'));
    assert!(matches!(
        app.prompt.as_ref().map(|prompt| &prompt.kind),
        Some(tinydiff::app::PromptKind::ConfirmPush { .. })
    ));
    assert!(render(&mut app, 60, 24).contains("Push new branch main to origin? [y/N]"));
    press(&mut app, KeyCode::Char('n'));

    support::git_ok(root, &["push", "-q", "-u", "origin", "main"]);
    support::write(root, "feature.txt", "feature\nmore\n");
    support::commit_all(root, "Extend feature");
    let mut app = App::new(root.to_path_buf(), Options::default());
    press(&mut app, KeyCode::Char('P'));
    assert!(render(&mut app, 60, 24).contains("Push 1 commit(s) to origin/main? [y/N]"));
    let jobs = press(&mut app, KeyCode::Char('y'));
    assert!(jobs.iter().any(|job| matches!(job.action, JobAction::Push)));
}

#[test]
fn hunk_file_note_navigation_and_slash_filter() {
    let mut multi_hunk = auth_file();
    multi_hunk.hunks.push(Hunk {
        old_start: 80,
        old_len: 1,
        new_start: 80,
        new_len: 2,
        section: "fn refresh()".to_string(),
        lines: vec![DiffLine {
            kind: LineKind::Add,
            old_lineno: None,
            new_lineno: Some(81),
            content: "return refreshToken();".to_string(),
            no_newline: false,
        }],
    });
    let mut app = app_with(vec![multi_hunk, route_file()]);

    // `n` / `p` jump across hunks, expanding collapsed files automatically.
    assert_eq!(app.hunk_at_selection(), Some((0, 0)));
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.hunk_at_selection(), Some((0, 1)));
    press(&mut app, KeyCode::Char('n'));
    assert_eq!(app.hunk_at_selection(), Some((1, 0)));
    assert!(app.expanded.contains("src/api/route.ts"));
    press(&mut app, KeyCode::Char('p'));
    assert_eq!(app.hunk_at_selection(), Some((0, 1)));

    // `f` / `F` jump between file headers.
    press(&mut app, KeyCode::Char('f'));
    assert_eq!(app.selected_row(), Some(Row::File { file: 1 }));
    press(&mut app, KeyCode::Char('F'));
    assert_eq!(app.selected_row(), Some(Row::File { file: 0 }));

    // `@` jumps to the first hunk that has a queued review note.
    press(&mut app, KeyCode::Char('@'));
    assert!(app
        .toast
        .as_ref()
        .is_some_and(|t| t.text.contains("No review notes")));

    // Attach a note on file 1, hunk 0, jump back to file 0, then `@` jumps to file 1 hunk 0.
    press(&mut app, KeyCode::Char('f'));
    press(&mut app, KeyCode::Char('m'));
    for ch in "check route".chars() {
        press(&mut app, KeyCode::Char(ch));
    }
    press(&mut app, KeyCode::Enter);
    press(&mut app, KeyCode::Char('F'));
    assert_eq!(app.selected_row(), Some(Row::File { file: 0 }));
    press(&mut app, KeyCode::Char('@'));
    assert_eq!(app.hunk_at_selection(), Some((1, 0)));

    // `/` filters files live; Enter keeps filter; Esc clears filter.
    press(&mut app, KeyCode::Char('/'));
    for ch in "auth".chars() {
        press(&mut app, KeyCode::Char(ch));
    }
    let filtered = render(&mut app, 60, 24);
    assert!(filtered.contains("src/auth.ts"), "{filtered}");
    assert!(!filtered.contains("src/api/route.ts"), "{filtered}");
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.search_query.as_deref(), Some("auth"));
    press(&mut app, KeyCode::Esc);
    assert!(app.search_query.is_none());
    let restored = render(&mut app, 60, 24);
    assert!(restored.contains("src/api/route.ts"), "{restored}");

    // Filtering to a nonexistent path renders a clear empty state.
    press(&mut app, KeyCode::Char('/'));
    for ch in "zzz".chars() {
        press(&mut app, KeyCode::Char(ch));
    }
    press(&mut app, KeyCode::Enter);
    let none_text = render(&mut app, 60, 24);
    assert!(none_text.contains("No files matching"), "{none_text}");
    press(&mut app, KeyCode::Esc);
    assert!(app.search_query.is_none());
}

#[test]
fn reviewed_marks_persist_across_restarts_and_dim_rows() {
    let fixture = support::repo("ui-reviewed");
    support::write(fixture.path(), "a.txt", "one\ntwo\n");
    support::write(fixture.path(), "b.txt", "alpha\nbeta\n");
    support::commit_all(fixture.path(), "base");
    support::write(fixture.path(), "a.txt", "one\nTWO\n");
    support::write(fixture.path(), "b.txt", "alpha\nBETA\n");

    let repo = tinydiff::git::Repo::open(fixture.path()).expect("open");
    let changes = repo.changes(Scope::Unreviewed).expect("scan");
    assert_eq!(changes.len(), 2);

    let mut app = App::new(fixture.path().to_path_buf(), Options::default());
    app.apply_output(output(&app, Scope::Unreviewed, changes.clone(), None));
    assert!(!app.is_hunk_reviewed(0, 0));

    // Mark file 0 hunk 0 reviewed with `r`.
    press(&mut app, KeyCode::Char('r'));
    assert!(app.is_hunk_reviewed(0, 0));
    assert!(app.is_file_reviewed(0));
    assert!(!app.is_file_reviewed(1));

    // `U` jumps to the next unreviewed file (file 1).
    press(&mut app, KeyCode::Char('U'));
    assert_eq!(app.selected_row(), Some(Row::File { file: 1 }));

    // Fresh App instance reloads the persisted reviewed mark from `<git_dir>/tinydiff/reviewed`.
    let mut restarted = App::new(fixture.path().to_path_buf(), Options::default());
    restarted.apply_output(output(&restarted, Scope::Unreviewed, changes, None));
    assert!(restarted.is_hunk_reviewed(0, 0));
    assert!(!restarted.is_hunk_reviewed(1, 0));

    // Toggle off with `r` persists removal too.
    press(&mut restarted, KeyCode::Char('r'));
    assert!(!restarted.is_hunk_reviewed(0, 0));
    let restarted_again = App::new(fixture.path().to_path_buf(), Options::default());
    assert!(restarted_again.reviewed.is_empty());
}
