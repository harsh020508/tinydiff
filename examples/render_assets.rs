//! Render the real `tinydiff` rail into HTML for the 2x PNG asset pipeline.
//!
//! Every rail view below is produced by the shipping `ui::draw` on a
//! `ratatui::backend::TestBackend`, with the real diff structs, the real review
//! queue and palettes from `src/theme.rs`. The HTML mirrors each buffer cell
//! (symbol, RGB fg/bg, bold/dim/italic) so the screenshots contain no hand-drawn
//! fake terminal art.
//!
//! Run with `cargo run --example render_assets`, then
//! `node scripts/capture-assets.mjs`.
//!
//! Animated demo GIF instead of the VHS tape (no tmux needed):
//!   cargo run --example render_assets -- --demo
//!   node scripts/capture-demo.mjs   # screenshots frames, ffmpeg -> assets/demo.gif

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::Instant;

use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use tinydiff::app::{App, Options, Prompt, PromptKind, Toast};
use tinydiff::event::JobOutput;
use tinydiff::git::{DiffLine, FileChange, FileStatus, Hunk, LineKind, PushTarget, Scope};
use tinydiff::review::ReviewComment;
use tinydiff::theme::{self, Mode, Theme};
use tinydiff::ui;

fn main() {
    if std::env::args().any(|arg| arg == "--demo") {
        demo_frames();
        return;
    }
    let out = Path::new("target/asset-html");
    std::fs::create_dir_all(out).expect("create target/asset-html");

    let binary_size = release_size();
    write_page(
        out,
        "hero-preview.html",
        800,
        450,
        &hero(&binary_size, &repo_root()),
    );
    write_page(out, "feature-push-lock.html", 640, 210, &push_lock());
    write_page(out, "feature-workflow.html", 720, 260, &workflow());
    write_page(out, "themes-showcase.html", 720, 280, &themes());
    write_page(out, "social-preview.html", 640, 320, &social(&binary_size));
    println!("rendered real Ratatui buffers into {}", out.display());
}

fn write_page(out: &Path, name: &str, width: u32, height: u32, body: &str) {
    let html = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\">\
         <style>{STYLE}html,body{{width:{width}px;height:{height}px;}}\
         .canvas{{width:{width}px;height:{height}px;}}</style></head>\
         <body><div class=\"canvas\">{body}</div></body></html>"
    );
    std::fs::write(out.join(name), html).expect("write html");
}

fn repo_root() -> PathBuf {
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}

/// Measured stripped release binary size, e.g. `1.84 MB`.
fn release_size() -> String {
    let name = if cfg!(windows) {
        "tinydiff.exe"
    } else {
        "tinydiff"
    };
    let path = Path::new("target/release").join(name);
    let bytes = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
    if bytes == 0 {
        return "1.8 MB".to_string();
    }
    format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
}

const STYLE: &str = r#"
*{box-sizing:border-box}
html,body{margin:0;padding:0;background:#0d0e11;overflow:hidden}
body{font-family:'Segoe UI',system-ui,-apple-system,sans-serif;color:#c8ccd4}
.canvas{position:relative;background:#0d0e11;border:1px solid #1c1e22;border-radius:10px;overflow:hidden}
.tui{font-family:'Cascadia Mono','JetBrains Mono',Consolas,'SFMono-Regular','Liberation Mono',monospace;
     font-size:12px;line-height:18px;font-variant-ligatures:none;white-space:pre;letter-spacing:0;
     background:#0d0e11;padding:0;margin:0}
.tui.small{font-size:10px;line-height:15px}
.tui.tiny{font-size:9px;line-height:12px}
.tui.micro{font-size:8px;line-height:11px}
.tui.tight{font-size:8px;line-height:12px}
.row{height:18px;white-space:pre;overflow:hidden}
.tui.small .row{height:15px}
.tui.tiny .row{height:12px}
.tui.micro .row{height:11px}
.tui.tight .row{height:12px}
.c{display:inline-block;height:100%;line-height:inherit;white-space:pre}
.rail{border:1px solid #2a2d33;border-radius:6px;overflow:hidden;background:#0d0e11}
.agent{background:#101114;border:1px solid #26292f;border-radius:6px;
       font-family:'Cascadia Mono','JetBrains Mono',Consolas,monospace;
       font-size:11.5px;line-height:18px;color:#b9bec7;white-space:pre;padding:12px 14px;overflow:hidden}
.agent .dim{color:#6f747d}
.agent .accent{color:#e0a458}
.agent .green{color:#7fb88a}
.agent .head{color:#e6e7ea;font-weight:600}
.card{position:absolute;border:1px solid #2a2d33;border-radius:7px;background:#111216;overflow:hidden}
.caption{position:absolute;font-size:11px;color:#8b9099;letter-spacing:.02em}
.title{position:absolute;font-size:11px;color:#e3e5e8;font-weight:600;letter-spacing:.02em}
"#;

// ---------------------------------------------------------------------------
// HTML export of a real Buffer

fn render(app: &mut App, cols: u16, rows: u16) -> Buffer {
    let backend = TestBackend::new(cols.max(4), rows.max(3));
    let mut terminal = Terminal::new(backend).expect("test terminal");
    terminal
        .draw(|frame| ui::draw(frame, app))
        .expect("draw real ui");
    terminal.backend().buffer().clone()
}

#[derive(Clone, PartialEq)]
struct CellStyle {
    fg: Option<(u8, u8, u8)>,
    bg: Option<(u8, u8, u8)>,
    bold: bool,
    dim: bool,
    italic: bool,
}

fn rgb(color: Color) -> Option<(u8, u8, u8)> {
    match color {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        Color::Reset => None,
        Color::Black => Some((0x1c, 0x1c, 0x1c)),
        Color::Red => Some((0xe0, 0x55, 0x61)),
        Color::Green => Some((0x4f, 0xa6, 0x6a)),
        Color::Yellow => Some((0xd6, 0xb4, 0x5a)),
        Color::Blue => Some((0x5a, 0x8f, 0xd6)),
        Color::Magenta => Some((0xb5, 0x7e, 0xdc)),
        Color::Cyan => Some((0x4f, 0xb3, 0xbf)),
        Color::Gray => Some((0xc8, 0xcc, 0xd4)),
        Color::DarkGray => Some((0x6b, 0x70, 0x79)),
        Color::LightRed => Some((0xff, 0x7b, 0x85)),
        Color::LightGreen => Some((0x8c, 0xd9, 0x9a)),
        Color::LightYellow => Some((0xf0, 0xd0, 0x7a)),
        Color::LightBlue => Some((0x82, 0xb4, 0xff)),
        Color::LightMagenta => Some((0xd7, 0xa6, 0xff)),
        Color::LightCyan => Some((0x8f, 0xdc, 0xdf)),
        Color::White => Some((0xf2, 0xf3, 0xf5)),
        Color::Indexed(index) => Some(indexed_rgb(index)),
    }
}

fn indexed_rgb(index: u8) -> (u8, u8, u8) {
    const BASIC: [(u8, u8, u8); 16] = [
        (0x1c, 0x1c, 0x1c),
        (0xe0, 0x55, 0x61),
        (0x4f, 0xa6, 0x6a),
        (0xd6, 0xb4, 0x5a),
        (0x5a, 0x8f, 0xd6),
        (0xb5, 0x7e, 0xdc),
        (0x4f, 0xb3, 0xbf),
        (0xc8, 0xcc, 0xd4),
        (0x6b, 0x70, 0x79),
        (0xff, 0x7b, 0x85),
        (0x8c, 0xd9, 0x9a),
        (0xf0, 0xd0, 0x7a),
        (0x82, 0xb4, 0xff),
        (0xd7, 0xa6, 0xff),
        (0x8f, 0xdc, 0xdf),
        (0xf2, 0xf3, 0xf5),
    ];
    match index {
        0..=15 => BASIC[index as usize],
        16..=231 => {
            let n = index - 16;
            let steps = [0u8, 0x5f, 0x87, 0xaf, 0xd7, 0xff];
            (
                steps[(n / 36) as usize],
                steps[((n % 36) / 6) as usize],
                steps[(n % 6) as usize],
            )
        }
        _ => {
            let level = 8 + (index - 232) * 10;
            (level, level, level)
        }
    }
}

fn style_of(cell: &ratatui::buffer::Cell) -> CellStyle {
    let modifier = cell.modifier;
    CellStyle {
        fg: rgb(cell.fg),
        bg: rgb(cell.bg),
        bold: modifier.contains(Modifier::BOLD),
        dim: modifier.contains(Modifier::DIM),
        italic: modifier.contains(Modifier::ITALIC),
    }
}

fn css_style(style: &CellStyle) -> String {
    let mut css = String::new();
    if let Some((r, g, b)) = style.fg {
        let _ = write!(css, "color:#{r:02x}{g:02x}{b:02x};");
    }
    if let Some((r, g, b)) = style.bg {
        let _ = write!(css, "background:#{r:02x}{g:02x}{b:02x};");
    }
    if style.bold {
        css.push_str("font-weight:700;");
    }
    if style.italic {
        css.push_str("font-style:italic;");
    }
    if style.dim {
        css.push_str("opacity:.62;");
    }
    css
}

fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            ' ' => out.push_str("&nbsp;"),
            _ => out.push(ch),
        }
    }
    out
}

fn buffer_html(buffer: &Buffer, class: &str) -> String {
    let width = buffer.area.width;
    let height = buffer.area.height;
    let mut html = format!("<div class=\"tui {class}\">");
    for y in 0..height {
        html.push_str("<div class=\"row\">");
        let mut run = String::new();
        let mut run_style: Option<CellStyle> = None;
        for x in 0..width {
            let cell = &buffer.content[y as usize * width as usize + x as usize];
            let style = style_of(cell);
            if run_style.as_ref() != Some(&style) {
                if let Some(previous) = &run_style {
                    if !run.is_empty() {
                        let _ = write!(
                            html,
                            "<span class=\"c\" style=\"{}\">{run}</span>",
                            css_style(previous)
                        );
                    }
                }
                run.clear();
                run_style = Some(style);
            }
            run.push_str(&escape(cell.symbol()));
        }
        if let Some(previous) = &run_style {
            if !run.is_empty() {
                let _ = write!(
                    html,
                    "<span class=\"c\" style=\"{}\">{run}</span>",
                    css_style(previous)
                );
            }
        }
        html.push_str("</div>");
    }
    html.push_str("</div>");
    html
}

// ---------------------------------------------------------------------------
// Real app fixtures

fn line(kind: LineKind, old: Option<u32>, new: Option<u32>, content: &str) -> DiffLine {
    DiffLine {
        kind,
        old_lineno: old,
        new_lineno: new,
        content: content.to_string(),
        no_newline: false,
    }
}

fn hunk(old_start: u32, new_start: u32, rows: &[(char, &str)]) -> Hunk {
    let mut lines = Vec::new();
    let mut old_lineno = old_start;
    let mut new_lineno = new_start;
    for (sign, content) in rows {
        match *sign {
            '+' => {
                lines.push(line(LineKind::Add, None, Some(new_lineno), content));
                new_lineno += 1;
            }
            '-' => {
                lines.push(line(LineKind::Remove, Some(old_lineno), None, content));
                old_lineno += 1;
            }
            _ => {
                lines.push(line(
                    LineKind::Context,
                    Some(old_lineno),
                    Some(new_lineno),
                    content,
                ));
                old_lineno += 1;
                new_lineno += 1;
            }
        }
    }
    Hunk {
        old_start,
        old_len: old_lineno.saturating_sub(old_start).max(lines.len() as u32),
        new_start,
        new_len: new_lineno.saturating_sub(new_start).max(lines.len() as u32),
        section: "fn set_push_lock(root: &Path)".to_string(),
        lines,
    }
}

fn file(path: &str, status: FileStatus, hunk: Hunk) -> FileChange {
    FileChange {
        path: path.to_string(),
        old_path: Some(path.to_string()),
        status,
        header: vec![
            format!("diff --git a/{path} b/{path}"),
            "index 8b3a1f2..4c9de01 100644".to_string(),
            format!("--- a/{path}"),
            format!("+++ b/{path}"),
        ],
        hunks: vec![hunk],
        note: None,
        non_utf8: false,
    }
}

fn demo_files() -> Vec<FileChange> {
    vec![
        file(
            "src/push_lock.rs",
            FileStatus::Modified,
            hunk(
                12,
                12,
                &[
                    (' ', "pub fn set_push_lock(root: &Path, locked: bool)"),
                    (' ', "    -> Result<HookStatus, PushLockError> {"),
                    ('-', "    if locked {"),
                    ('+', "    if locked && !is_locked(root) {"),
                    ('+', "        let token = mint_push_token(root)?;"),
                    ('+', "        write_allow_file(root, &token)?;"),
                    (' ', "        write_marker(root)?;"),
                    (' ', "    }"),
                    (' ', "    install_hook(root, locked)"),
                    (' ', "}"),
                ],
            ),
        ),
        file(
            "src/guard.rs",
            FileStatus::Added,
            hunk(
                0,
                1,
                &[
                    ('+', "//! Shell command inspection for agent hooks."),
                    ('+', ""),
                    ('+', "pub fn contains_push_command(command: &str) -> bool {"),
                    ('+', "    let words = strip_wrappers(command);"),
                    ('+', "    words.iter().any(|word| word == \"push\")"),
                    ('+', "}"),
                ],
            ),
        ),
        file(
            "README.md",
            FileStatus::Modified,
            hunk(
                48,
                48,
                &[
                    ('-', "Press `P` to push with `TINYDIFF_ALLOW_PUSH=1`."),
                    ('+', "Press `P` to push with a one-time token."),
                    (' ', ""),
                    (' ', "Press `L` to lock AI pushes."),
                ],
            ),
        ),
    ]
}

fn output(root: &Path, scope: Scope, files: Vec<FileChange>) -> JobOutput {
    JobOutput {
        root: root.to_path_buf(),
        scope,
        head: Some("8bcb2b2a1f0c9de0147a6f3b2c5d8e9f0a1b2c3d".to_string()),
        changes: Ok(files),
        message: None,
        error: None,
        undo_len: 2,
        unreviewed_dirty: true,
        staged_count: 2,
        unstaged_count: 3,
        ahead_count: 1,
        push_target: Some(Ok(PushTarget {
            remote: "origin".to_string(),
            branch: "feat/push-lock".to_string(),
            ahead: 1,
            is_new: false,
        })),
        open_push_prompt: false,
        branches: vec![
            "main".to_string(),
            "feat/push-lock".to_string(),
            "fix/env-guard".to_string(),
        ],
        current_branch: Some("feat/push-lock".to_string()),
        unignored_env_paths: vec![".env".to_string()],
        staged_unignored_env_paths: Vec::new(),
        open_branch_picker: false,
        prompt_carry_branch: None,
        latest_turn_label: None,
        latest_turn_oid: None,
    }
}

fn base_app(theme: Theme, agent: &str) -> App {
    let root = repo_root();
    let mut app = App::new(
        root,
        Options {
            scope: Scope::Turn,
            ..Options::default()
        },
    );
    app.theme = theme;
    app.theme_source = "capture".to_string();
    app.agent = Some(agent.to_string());
    app.follow = false;
    app.push_locked = true;
    app.hooks_path_custom = false;
    app.staged_count = 2;
    app.ahead_count = 1;
    app.undo_len = 2;
    app
}

fn populate(app: &mut App, scope: Scope, files: Vec<FileChange>) {
    let root = app.root.clone();
    app.scope = scope;
    let _ = app.apply_output(output(&root, scope, files));
}

fn add_note(app: &mut App) {
    let Some(change) = app.files.first().cloned() else {
        return;
    };
    if let Some(hunk) = change.hunks.first() {
        app.review_queue.upsert(ReviewComment {
            repo: app.root.clone(),
            file_path: change.path.clone(),
            hunk_header: hunk.header(),
            start_line: hunk.new_start as usize,
            end_line: (hunk.new_start + hunk.new_len).saturating_sub(1) as usize,
            snippet: "if locked && !is_locked(root)".to_string(),
            comment_text: "Token must expire after 30s — reuse is a bypass.".to_string(),
        });
    }
    let files = app.files.clone();
    let scope = app.scope;
    let root = app.root.clone();
    let _ = app.apply_output(output(&root, scope, files));
}

// ---------------------------------------------------------------------------
// Assets

fn hero(binary_size: &str, root: &Path) -> String {
    let mut app = base_app(theme::agent_default("opencode", Mode::Dark), "claude");
    populate(&mut app, Scope::Turn, demo_files());
    add_note(&mut app);
    app.selected = 2;
    app.push_locked = true;
    app.staged_count = 2;
    app.ahead_count = 1;
    let buffer = render(&mut app, 44, 22);
    let rail = buffer_html(&buffer, "");
    let _ = (binary_size, root);

    let agent = AGENT_FULL;
    format!(
        r#"<div class="agent" style="position:absolute;left:22px;top:22px;width:420px;height:406px">{agent}</div>
<div class="rail" style="position:absolute;left:456px;top:22px;width:322px;height:406px">{rail}</div>"#
    )
}

const AGENT_FULL: &str = r#"<span class="head">● claude code</span><span class="dim"> · tinydiff</span>
<span class="dim">  feat/push-lock · ~/Downloads/tinydiff</span>

<span class="accent">&gt;</span> harden push lock and add a regression test

<span class="dim">●</span> Read<span class="dim">(src/push_lock.rs)</span>
<span class="dim">●</span> Edit<span class="dim">(src/push_lock.rs)</span>
<span class="dim">  ⎿  Updated with 24 additions and 6 removals</span>

<span class="dim">●</span> Write<span class="dim">(src/guard.rs)</span>
<span class="dim">  ⎿  Wrote 6 lines</span>

<span class="dim">●</span> Bash<span class="dim">(cargo test push_lock)</span>
<span class="dim">  ⎿  running 5 tests</span>
<span class="green">     test result: ok. 5 passed; 0 failed</span>

The permanent escape hatch is gone. A confirmed push now
mints a one-time token, and the hook rejects legacy env,
forged tokens and expired allow files.

Next: run the full gate and commit.

<span class="accent">&gt;</span> <span class="dim">cargo clippy --all-targets -- -D warnings</span>
"#;

/// Animated demo timeline: 120 frames at 10 fps = 12s. Every frame is a
/// real `ui::draw` buffer; the motion interpolates app/agent state per
/// frame — typed prompt, braille spinners, diff lines revealing one by
/// one, the selection stepping down — plus caption/progress overlays
/// with strong ease-out entrances (250ms in, faster out).
const DEMO_FPS: f32 = 10.0;
const DEMO_FRAMES: usize = 120;
const SPINNER: [char; 10] = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];

fn seg(t: f32, a: f32, b: f32) -> f32 {
    ((t - a) / (b - a)).clamp(0.0, 1.0)
}

fn ease_out(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

/// Count of items revealed in window `a..b`: 0 before, `max` after.
fn reveal(t: f32, a: f32, b: f32, max: usize) -> usize {
    if t <= a || max == 0 {
        return 0;
    }
    (1.0 + seg(t, a, b) * (max - 1) as f32).round() as usize
}

const CAPTIONS: [(f32, f32, &str, &str); 8] = [
    (0.0, 1.7, "tinydiff", "Live diff rail for your coding agent"),
    (
        1.7,
        3.4,
        "agent edits",
        "This turn's hunks land in the rail — live",
    ),
    (3.4, 4.7, "a · x", "Keep a hunk with a — revert it with x"),
    (
        4.7,
        6.8,
        "tests",
        "Shell edits included — nothing hides in scrollback",
    ),
    (
        6.8,
        7.8,
        "m → S",
        "Note this hunk, then send it to the agent",
    ),
    (
        7.8,
        8.8,
        "L",
        "Push locked — agents blocked, your P still pushes",
    ),
    (8.8, 10.4, "g Tab", "Commit with the offline suggestion"),
    (
        10.4,
        12.0,
        "tinydiff",
        "Review · revert · roll back — without leaving the terminal",
    ),
];

fn agent_html(t: f32, frame: usize) -> String {
    let spin = SPINNER[frame % SPINNER.len()];
    let cursor = if frame % 6 < 3 {
        "<span class=\"accent\">▌</span>"
    } else {
        ""
    };
    let mut lines: Vec<String> = vec![
        "<span class=\"head\">● claude code</span><span class=\"dim\"> · tinydiff</span>"
            .to_string(),
        "<span class=\"dim\">  feat/push-lock · ~/Downloads/tinydiff</span>".to_string(),
    ];
    if t >= 0.3 {
        lines.push(String::new());
        let full = "harden push lock and add a regression test";
        let n = (seg(t, 0.3, 1.4) * full.len() as f32) as usize;
        let tail = if n < full.len() || t < 2.0 {
            cursor
        } else {
            ""
        };
        lines.push(format!(
            "<span class=\"accent\">&gt;</span> {}{tail}",
            escape(&full[..n])
        ));
    }
    if t >= 1.5 {
        lines.push(String::new());
        if t < 2.1 {
            lines.push(format!(
                "<span class=\"accent\">{spin}</span> Read<span class=\"dim\">(src/push_lock.rs)</span>"
            ));
        } else {
            lines.push(
                "<span class=\"dim\">●</span> Read<span class=\"dim\">(src/push_lock.rs)</span>"
                    .to_string(),
            );
        }
    }
    if t >= 2.0 {
        if t < 2.8 {
            lines.push(format!(
                "<span class=\"accent\">{spin}</span> Edit<span class=\"dim\">(src/push_lock.rs)</span>"
            ));
        } else {
            lines.push(
                "<span class=\"dim\">●</span> Edit<span class=\"dim\">(src/push_lock.rs)</span>"
                    .to_string(),
            );
            lines.push(
                "<span class=\"dim\">  ⎿  Updated with 24 additions and 6 removals</span>"
                    .to_string(),
            );
        }
    }
    if t >= 3.3 {
        lines.push(String::new());
        if t < 4.0 {
            lines.push(format!(
                "<span class=\"accent\">{spin}</span> Write<span class=\"dim\">(src/guard.rs)</span>"
            ));
        } else {
            lines.push(
                "<span class=\"dim\">●</span> Write<span class=\"dim\">(src/guard.rs)</span>"
                    .to_string(),
            );
            lines.push("<span class=\"dim\">  ⎿  Wrote 6 lines</span>".to_string());
        }
    }
    if t >= 4.6 {
        lines.push(String::new());
        if t < 5.6 {
            lines.push(format!(
                "<span class=\"accent\">{spin}</span> Bash<span class=\"dim\">(cargo test push_lock)</span>"
            ));
            lines.push("<span class=\"dim\">  ⎿  running 5 tests</span>".to_string());
        } else {
            lines.push(
                "<span class=\"dim\">●</span> Bash<span class=\"dim\">(cargo test push_lock)</span>"
                    .to_string(),
            );
            lines.push(
                "<span class=\"green\">     test result: ok. 5 passed; 0 failed</span>".to_string(),
            );
        }
    }
    for (i, text) in [
        "The permanent escape hatch is gone. A confirmed push now",
        "mints a one-time token, and the hook rejects legacy env,",
        "forged tokens and expired allow files.",
    ]
    .iter()
    .enumerate()
    {
        if t >= 6.1 + i as f32 * 0.25 {
            if i == 0 {
                lines.push(String::new());
            }
            lines.push(text.to_string());
        }
    }
    if t >= 10.7 {
        lines.push(String::new());
        lines.push("Next: run the full gate and commit.".to_string());
    }
    if t >= 11.1 {
        lines.push(String::new());
        lines.push(format!(
            "<span class=\"accent\">&gt;</span> <span class=\"dim\">cargo clippy --all-targets -- -D warnings</span>{cursor}"
        ));
    }
    lines.join("\n")
}

fn caption_html(t: f32) -> String {
    let (start, end, badge, text) = CAPTIONS
        .iter()
        .find(|(a, b, _, _)| t >= *a && t < *b)
        .copied()
        .unwrap_or(CAPTIONS[CAPTIONS.len() - 1]);
    let inn = ease_out(seg(t, start, start + 0.25));
    let out = if end - t < 0.2 {
        ((end - t) / 0.2).clamp(0.0, 1.0)
    } else {
        1.0
    };
    let opacity = inn * out;
    let x = (1.0 - inn) * 26.0;
    format!(
        r#"<div style="position:absolute;left:16px;top:376px;width:768px;height:34px;opacity:{opacity:.2};transform:translateX({x:.0}px)"><span style="display:inline-block;padding:3px 10px;border:1px solid #2a2d33;border-radius:999px;background:#15171c;color:#e0a458;font-size:12px;font-weight:600;margin-right:12px">{badge}</span><span style="font-size:15px;color:#e3e5e8;font-weight:600">{text}</span></div>"#
    )
}

fn rail_ring(t: f32) -> String {
    const BEATS: [(f32, f32, &str); 3] = [
        (6.8, 7.8, "224,164,88"),
        (7.8, 8.8, "224,164,88"),
        (8.8, 10.4, "79,166,106"),
    ];
    for (a, b, rgb) in BEATS {
        if t >= a && t < b {
            let alpha = 0.45 + 0.35 * (t * 7.0).sin();
            return format!(
                ";box-shadow:0 0 0 2px rgba({rgb},{alpha:.2}),0 0 26px rgba({rgb},{:.2})",
                alpha * 0.55
            );
        }
    }
    String::new()
}

fn demo_frame(frame: usize) -> String {
    let t = frame as f32 / DEMO_FPS;
    let mut app = base_app(theme::agent_default("opencode", Mode::Dark), "claude");
    let all = demo_files();
    let mut files = Vec::new();
    let r1 = reveal(t, 1.7, 3.3, all[0].hunks[0].lines.len());
    if r1 > 0 {
        let mut f = all[0].clone();
        f.hunks[0].lines.truncate(r1);
        files.push(f);
    }
    let r2 = reveal(t, 3.4, 4.5, all[1].hunks[0].lines.len());
    if r2 > 0 {
        let mut f = all[1].clone();
        f.hunks[0].lines.truncate(r2);
        files.push(f);
    }
    let r3 = reveal(t, 4.7, 5.3, all[2].hunks[0].lines.len());
    if r3 > 0 {
        let mut f = all[2].clone();
        f.hunks[0].lines.truncate(r3);
        files.push(f);
    }
    populate(&mut app, Scope::Turn, files);
    app.selected = if t < 1.7 {
        0
    } else if t < 3.3 {
        3 + r1.saturating_sub(1)
    } else if t < 4.7 {
        13
    } else {
        6
    };
    app.staged_count = if t >= 5.6 { 2 } else { 0 };
    app.ahead_count = if t >= 10.4 { 1 } else { 0 };
    app.undo_len = if t >= 6.8 { 2 } else { 0 };
    if t >= 6.8 {
        add_note(&mut app);
    }
    if (7.8..8.8).contains(&t) {
        app.toast = Some(Toast {
            text: "Push locked — AI blocked (P still pushes)".to_string(),
            at: Instant::now(),
            error: false,
        });
    }
    if (8.8..10.4).contains(&t) {
        let suggestion = "harden push lock token handling";
        let n = (seg(t, 9.5, 10.1) * suggestion.len() as f32) as usize;
        app.prompt = Some(Prompt {
            kind: PromptKind::CommitMessage {
                staged: 2,
                suggestion: suggestion.to_string(),
            },
            input: suggestion[..n].to_string(),
        });
    }
    let buffer = render(&mut app, 48, 18);
    let rail = buffer_html(&buffer, "");
    let agent = agent_html(t, frame);
    let caption = caption_html(t);
    let ring = rail_ring(t);
    let pct = t / 12.0 * 100.0;
    format!(
        r#"<div class="agent" style="position:absolute;left:16px;top:16px;width:400px;height:336px;font-size:11px;line-height:16px">{agent}</div>
<div class="rail" style="position:absolute;left:428px;top:16px;width:356px;height:336px{ring}">{rail}</div>
{caption}
<div style="position:absolute;left:16px;top:430px;width:768px;height:3px;background:#1c1e22;border-radius:2px"><div style="height:100%;width:{pct:.1}%;background:#e0a458;border-radius:2px"></div></div>"#
    )
}

fn demo_frames() {
    let out = Path::new("target/demo-html");
    std::fs::create_dir_all(out).expect("create target/demo-html");
    for frame in 0..DEMO_FRAMES {
        write_page(
            out,
            &format!("demo-{frame:03}.html"),
            800,
            450,
            &demo_frame(frame),
        );
    }
    println!("rendered {DEMO_FRAMES} demo frames into {}", out.display());
}

fn push_state(locked: bool, toast: &str) -> String {
    let mut app = base_app(theme::agent_default("opencode", Mode::Dark), "claude");
    populate(&mut app, Scope::Unreviewed, demo_files());
    app.push_locked = locked;
    app.toast = Some(Toast {
        text: toast.to_string(),
        at: Instant::now(),
        error: false,
    });
    let buffer = render(&mut app, 44, 8);
    buffer_html(&buffer, "small")
}

fn push_lock() -> String {
    let locked = push_state(true, "Push locked — AI blocked (P still pushes)");
    let open = push_state(false, "Push unlocked — agents may push");
    format!(
        r#"<div class="card" style="left:24px;top:24px;width:288px;height:162px">
<div class="title" style="left:12px;top:8px">● Push: Locked</div>
<div class="rail" style="position:absolute;left:10px;top:30px;width:268px;height:126px">{locked}</div>
</div>
<div class="card" style="left:328px;top:24px;width:288px;height:162px">
<div class="title" style="left:12px;top:8px;color:#8b9099">○ Push: Open</div>
<div class="rail" style="position:absolute;left:10px;top:30px;width:268px;height:126px">{open}</div>
</div>
<div class="caption" style="left:24px;top:190px;width:600px">Locked: one-time token + fenced pre-push hook + pre-tool guard + PATH shim. Open: agents may push.</div>"#
    )
}

fn prompt_state(kind: PromptKind, input: &str, cols: u16, rows: u16) -> String {
    let mut app = base_app(theme::agent_default("claude", Mode::Dark), "claude");
    populate(&mut app, Scope::Unreviewed, demo_files());
    app.push_locked = true;
    app.prompt = Some(Prompt {
        kind,
        input: input.to_string(),
    });
    app.toast = None;
    let buffer = render(&mut app, cols, rows);
    buffer_html(&buffer, "tight")
}

fn workflow() -> String {
    let commit = prompt_state(
        PromptKind::CommitMessage {
            staged: 2,
            suggestion: "harden push lock token handling".to_string(),
        },
        "",
        58,
        10,
    );
    let branch = prompt_state(PromptKind::BranchPicker { selected: 1 }, "", 40, 10);
    let env = prompt_state(
        PromptKind::ConfirmStageEnv {
            name: ".env".to_string(),
            commit_after: false,
        },
        "",
        40,
        10,
    );
    let card = |left: u32, width: u32, rail: u32, title: &str, body: &str| {
        format!(
            r#"<div class="card" style="left:{left}px;top:24px;width:{width}px;height:184px">
<div class="title" style="left:10px;top:7px">{title}</div>
<div class="rail" style="position:absolute;left:8px;top:26px;width:{rail}px;height:148px">{body}</div>
</div>"#
        )
    };
    format!(
        "{}{}{}<div class=\"caption\" style=\"left:12px;top:216px\">Smart commit with Tab suggestion · branch switch with dirty-tree carry · unignored .env guard.</div>",
        card(12, 280, 264, "g  commit", &commit),
        card(300, 200, 186, "b  branch", &branch),
        card(508, 200, 186, ".env guard", &env)
    )
}

fn theme_files() -> Vec<FileChange> {
    vec![file(
        "src/push_lock.rs",
        FileStatus::Modified,
        hunk(
            12,
            12,
            &[
                ('-', "if locked {"),
                ('+', "if locked && !is_locked(root) {"),
                ('+', "let token = mint_push_token(root)?;"),
                ('+', "write_allow_file(root, &token)?;"),
                (' ', "write_marker(root)?;"),
                (' ', "}"),
            ],
        ),
    )]
}

fn theme_card(left: u32, top: u32, theme: Theme, caption: &str) -> String {
    let mut app = base_app(theme, "claude");
    populate(&mut app, Scope::Unreviewed, theme_files());
    add_note(&mut app);
    let buffer = render(&mut app, 58, 8);
    let rail = buffer_html(&buffer, "micro");
    format!(
        r#"<div class="card" style="left:{left}px;top:{top}px;width:330px;height:104px">
<div class="rail" style="position:absolute;left:7px;top:7px;width:316px;height:90px">{rail}</div>
</div>
<div class="caption" style="left:{caption_left}px;top:{caption_top}px">{caption}</div>"#,
        caption_left = left + 2,
        caption_top = top + 108
    )
}

fn themes() -> String {
    format!(
        "{}{}{}{}",
        theme_card(
            24,
            18,
            theme::agent_default("opencode", Mode::Dark),
            "Dark — OpenCode"
        ),
        theme_card(
            366,
            18,
            theme::preset("github-light", Mode::Light)
                .unwrap_or_else(|| theme::agent_default("opencode", Mode::Light)),
            "Light — GitHub Light"
        ),
        theme_card(
            24,
            144,
            theme::agent_default("claude", Mode::Dark),
            "Warm Dark — Claude"
        ),
        theme_card(
            366,
            144,
            theme::preset("everforest", Mode::Dark)
                .unwrap_or_else(|| theme::agent_default("claude", Mode::Dark)),
            "Accent — Everforest"
        )
    )
}

fn social(binary_size: &str) -> String {
    let mut app = base_app(theme::agent_default("opencode", Mode::Dark), "claude");
    populate(&mut app, Scope::Unreviewed, demo_files());
    app.push_locked = true;
    app.toast = None;
    let buffer = render(&mut app, 44, 16);
    let rail = buffer_html(&buffer, "small");
    format!(
        r#"<div style="position:absolute;left:46px;top:52px;width:280px">
<div style="font-size:38px;font-weight:700;letter-spacing:-.02em;color:#f0f1f3">tinydiff</div>
<div style="margin-top:12px;font-size:14px;line-height:21px;color:#a9aeb7">Live git diff rail for terminal<br>coding agents.</div>
<div style="margin-top:18px;font-size:12px;color:#7f858e;letter-spacing:.02em">Rust · {binary_size} · MIT</div>
<div style="margin-top:26px;font-size:11.5px;line-height:19px;color:#8f959e">review turn diffs · lock AI pushes<br>guard .env · commit with Tab</div>
</div>
<div class="rail" style="position:absolute;left:342px;top:34px;width:276px;height:252px;overflow:hidden">{rail}</div>"#
    )
}
