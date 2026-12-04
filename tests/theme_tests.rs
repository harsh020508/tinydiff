//! Universal automatic agent theme engine: integration tests.
//!
//! Every supported agent resolves a full palette; live hot-reload fires on
//! atomic temp-file + rename writes; `Event::ThemeChanged` retargets.

use std::fs;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;

use ratatui::style::Color;

use tinydiff::event::Event;
use tinydiff::session::EnvSnapshot;
use tinydiff::theme::{self, Mode, Theme};
use tinydiff::watcher;

static COUNTER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

fn temp(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tinydiff-it-{label}-{}-{unique}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write(path: &std::path::Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent");
    }
    fs::write(path, contents).expect("write");
}

fn home_env(home: &std::path::Path, extra: &[(&str, &str)]) -> EnvSnapshot {
    let mut pairs = vec![("HOME".to_string(), home.to_string_lossy().into_owned())];
    pairs.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    EnvSnapshot::from_pairs(&refs)
}

#[test]
fn opencode_nested_theme_name_resolves_from_disk() {
    // OpenCode v2 writes `"theme": {"name": "..."}` in `cli.json`; the rail
    // must read that shape, not only a bare string.
    let home = temp("nested");
    let repo = temp("nested-repo");
    write(
        &home.join(".config/opencode/cli.json"),
        r##"{ "$schema": "https://opencode.ai/v2/cli.json", "theme": { "name": "dracula" } }"##,
    );
    let env = home_env(&home, &[]);
    let resolved = theme::resolve(Some("opencode"), &repo, &env);
    assert!(
        resolved.source.contains("dracula"),
        "source was {}",
        resolved.source
    );
    assert_eq!(resolved.theme.bg, Color::Rgb(0x28, 0x2a, 0x36));
    assert_eq!(resolved.theme.accent, Color::Rgb(0xbd, 0x93, 0xf9));
    assert!(
        resolved
            .watch_files
            .iter()
            .any(|path| path.ends_with("cli.json")),
        "cli.json must be watched: {:?}",
        resolved.watch_files
    );
    assert!(
        resolved.watch.iter().any(|path| path.ends_with("opencode")),
        "the opencode config dir must be watched: {:?}",
        resolved.watch
    );
}

#[test]
fn opencode_legacy_kv_string_theme_still_resolves() {
    let home = temp("legacy-kv");
    let repo = temp("legacy-kv-repo");
    write(
        &home.join(".local/state/opencode/kv.json"),
        r##"{ "theme": "tokyonight" }"##,
    );
    let env = home_env(&home, &[]);
    let resolved = theme::resolve(Some("opencode"), &repo, &env);
    assert!(
        resolved.source.contains("tokyonight"),
        "source was {}",
        resolved.source
    );
    assert!(
        resolved
            .watch_files
            .iter()
            .any(|path| path.ends_with("kv.json")),
        "kv.json must be watched: {:?}",
        resolved.watch_files
    );
}

#[test]
fn agent_names_normalize_case_and_separators() {
    let home = temp("alias");
    let repo = temp("alias-repo");
    write(
        &home.join(".config/opencode/cli.json"),
        r##"{ "theme": "dracula" }"##,
    );
    let env = home_env(&home, &[]);
    let canonical = theme::resolve(Some("opencode"), &repo, &env);
    assert!(canonical.source.contains("dracula"));
    for typed in [
        "OpenCode",
        "OPENCODE",
        "open-code",
        "open code",
        " opencode ",
    ] {
        let resolved = theme::resolve(Some(typed), &repo, &env);
        assert_eq!(resolved.theme, canonical.theme, "typed {typed}");
        assert_eq!(resolved.source, canonical.source, "typed {typed}");
    }
    // Gemini CLI is the same adapter as `gemini`.
    let long = theme::resolve(Some("Gemini CLI"), &repo, &env);
    let short = theme::resolve(Some("gemini"), &repo, &env);
    assert_eq!(long.theme, short.theme);
    assert_eq!(long.source, short.source);
}

#[test]
fn unknown_agents_never_watch_anything() {
    // A stray program name (previously `echo`) must not masquerade as an agent:
    // it resolves to the neutral palette and watches nothing.
    let home = temp("unknown");
    let repo = temp("unknown-repo");
    let env = home_env(&home, &[]);
    let resolved = theme::resolve(Some("echo"), &repo, &env);
    assert!(resolved.watch.is_empty(), "{:?}", resolved.watch);
    assert!(
        resolved.watch_files.is_empty(),
        "{:?}",
        resolved.watch_files
    );
}

fn wait_theme_changed(rx: &Receiver<Event>, within: Duration) -> bool {
    let deadline = std::time::Instant::now() + within;
    while std::time::Instant::now() < deadline {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::ThemeChanged) => return true,
            Ok(_) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {}
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => return false,
        }
    }
    false
}

// --- agent matrix ----------------------------------------------------------

#[test]
fn resolves_every_supported_agent_without_user_setup() {
    let home = temp("matrix-home");
    let repo = temp("matrix-repo");
    let env = home_env(&home, &[]);
    let agents = [
        "opencode", "claude", "codex", "gemini", "copilot", "cursor", "droid", "factory", "cline",
        "aider", "shell", "amp", "goose", "kimi", "qwen", "windsurf",
    ];
    for agent in agents {
        let resolved = theme::resolve(Some(agent), &repo, &env);
        // Full 19-field palette, no `Color::Reset` unless explicit system/ansi.
        let fields = [
            resolved.theme.bg,
            resolved.theme.bg_panel,
            resolved.theme.bg_selected,
            resolved.theme.bg_active_file,
            resolved.theme.border,
            resolved.theme.text,
            resolved.theme.text_muted,
            resolved.theme.accent,
            resolved.theme.added,
            resolved.theme.added_bg,
            resolved.theme.added_word_bg,
            resolved.theme.removed,
            resolved.theme.removed_bg,
            resolved.theme.removed_word_bg,
            resolved.theme.syntax_keyword,
            resolved.theme.syntax_string,
            resolved.theme.syntax_comment,
            resolved.theme.syntax_number,
            resolved.theme.syntax_type,
        ];
        for color in fields {
            assert_ne!(
                color,
                Color::Reset,
                "{agent} emitted Reset without system/ansi"
            );
            if let Color::Rgb(r, g, b) = color {
                assert!((r, g, b) != (0, 0, 0), "{agent} pure-black seam");
            }
        }
    }
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn all_agent_specific_configs_are_read() {
    let home = temp("configs-home");
    let repo = temp("configs-repo");
    let env = home_env(&home, &[]);
    let nord = theme::preset("nord", Mode::Dark).unwrap();

    // opencode kv.json
    write(
        &home.join(".local/state/opencode/kv.json"),
        r##"{ "theme": "nord" }"##,
    );
    assert_eq!(theme::resolve(Some("opencode"), &repo, &env).theme, nord);
    fs::remove_file(home.join(".local/state/opencode/kv.json")).unwrap();

    // opencode tui.jsonc with comments
    write(
        &repo.join("tui.jsonc"),
        "{\n // c\n \"theme\": \"nord\",\n}\n",
    );
    assert_eq!(theme::resolve(Some("opencode"), &repo, &env).theme, nord);
    fs::remove_file(repo.join("tui.jsonc")).unwrap();

    // claude settings.json
    write(
        &repo.join(".claude/settings.json"),
        r##"{ "theme": "nord" }"##,
    );
    assert_eq!(theme::resolve(Some("claude"), &repo, &env).theme, nord);
    fs::remove_dir_all(repo.join(".claude")).unwrap();

    // codex config.toml
    write(
        &repo.join(".codex/config.toml"),
        "[tui]\ntheme = \"nord\"\n",
    );
    assert_eq!(theme::resolve(Some("codex"), &repo, &env).theme, nord);
    fs::remove_dir_all(repo.join(".codex")).unwrap();

    // gemini settings.json
    write(
        &repo.join(".gemini/settings.json"),
        r##"{ "ui": { "theme": "nord" } }"##,
    );
    assert_eq!(theme::resolve(Some("gemini"), &repo, &env).theme, nord);
    fs::remove_dir_all(repo.join(".gemini")).unwrap();

    // droid .factory
    write(
        &repo.join(".factory/settings.json"),
        r##"{ "theme": "nord" }"##,
    );
    assert_eq!(theme::resolve(Some("droid"), &repo, &env).theme, nord);
    fs::remove_dir_all(repo.join(".factory")).unwrap();

    // aider .aider.conf.yml
    write(&repo.join(".aider.conf.yml"), "code-theme: nord\n");
    assert_eq!(theme::resolve(Some("aider"), &repo, &env).theme, nord);
    fs::remove_file(repo.join(".aider.conf.yml")).unwrap();

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn t7_generated_palettes_unmapped_warnings_and_gemini_cli_home() {
    let home = temp("t7-home");
    let repo = temp("t7-repo");
    let env = home_env(&home, &[]);

    // OpenCode upstream themes.
    for name in [
        "github",
        "orng",
        "lucent-orng",
        "osaka-jade",
        "carbonfox",
        "flexoki",
        "mercury",
        "synthwave84",
    ] {
        write(
            &home.join(".local/state/opencode/kv.json"),
            &format!(r##"{{ "theme": "{name}", "theme_mode": "dark" }}"##),
        );
        let resolved = theme::resolve(Some("opencode"), &repo, &env);
        assert!(
            resolved.unmapped.is_none(),
            "{name} should be mapped, got {}",
            resolved.source
        );
        assert!(
            resolved.source.contains(name),
            "{name} source: {}",
            resolved.source
        );
    }

    // Gemini upstream light themes must stay light even on dark terminal.
    for name in ["Google Code", "Xcode"] {
        write(
            &repo.join(".gemini/settings.json"),
            &format!(r##"{{ "ui": {{ "theme": "{name}" }} }}"##),
        );
        let resolved = theme::resolve(Some("gemini"), &repo, &env);
        assert!(resolved.unmapped.is_none(), "{name} should be mapped");
        assert_eq!(resolved.theme.bg, Color::Rgb(0xff, 0xff, 0xff));
    }
    fs::remove_dir_all(repo.join(".gemini")).unwrap();

    // GEMINI_CLI_HOME relocation.
    let g_home = temp("t7-gemini-home");
    write(
        &g_home.join(".gemini/settings.json"),
        r##"{ "ui": { "theme": "Shades Of Purple" } }"##,
    );
    let g_env = home_env(&home, &[("GEMINI_CLI_HOME", g_home.to_str().unwrap())]);
    let g_res = theme::resolve(Some("gemini"), &repo, &g_env);
    assert!(g_res.unmapped.is_none());
    assert_eq!(g_res.theme.bg, Color::Rgb(0x1e, 0x1e, 0x3f));

    // Unmapped theme name reports source and unmapped field, and App emits one toast.
    write(
        &repo.join(".codex/config.toml"),
        "[tui]\ntheme = \"two-face\"\n",
    );
    let c_res = theme::resolve(Some("codex"), &repo, &env);
    assert_eq!(c_res.unmapped.as_deref(), Some("two-face"));
    assert_eq!(c_res.source, "codex:unmapped(two-face)");

    let mut app = tinydiff::app::App::new(repo.clone(), tinydiff::app::Options::default());
    app.agent = Some("codex".to_string());
    app.refresh_theme_with(&env);
    assert!(app.toast.is_some());

    // Qwen Code (`~/.qwen/settings.json`).
    write(
        &home.join(".qwen/settings.json"),
        r##"{ "ui": { "theme": "nord" } }"##,
    );
    assert_eq!(
        theme::resolve(Some("qwen"), &repo, &env).theme,
        theme::preset("nord", Mode::Dark).unwrap()
    );

    // Custom agent registry (`~/.config/tinydiff/agents.toml`).
    write(
        &home.join(".config/tinydiff/agents.toml"),
        "[[agent]]\nname = \"mybot\"\nconfig = \"~/.config/mybot/config.json\"\nkey = \"ui.theme\"\nformat = \"json\"\n",
    );
    write(
        &home.join(".config/mybot/config.json"),
        r##"{ "ui": { "theme": "dracula" } }"##,
    );
    assert_eq!(
        theme::resolve(Some("mybot"), &repo, &env).theme,
        theme::preset("dracula", Mode::Dark).unwrap()
    );

    // OpenCode v2 `cli.json` (`{ "theme": { "name": "zenburn" } }`) beats stale `kv.json`.
    write(
        &home.join(".local/state/opencode/kv.json"),
        r##"{ "theme": "nord" }"##,
    );
    let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::OpenOptions::new()
        .write(true)
        .open(home.join(".local/state/opencode/kv.json"))
        .unwrap()
        .set_modified(old_time)
        .unwrap();
    write(
        &home.join(".config/opencode/cli.json"),
        r##"{ "$schema": "https://opencode.ai/v2/cli.json", "theme": { "name": "zenburn" } }"##,
    );
    let oc_v2 = theme::resolve(Some("opencode"), &repo, &env);
    assert_eq!(oc_v2.theme, theme::preset("zenburn", Mode::Dark).unwrap());
    assert!(
        oc_v2.watch_files.iter().any(|p| p.ends_with("cli.json")),
        "{:?}",
        oc_v2.watch_files
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&g_home);
}

#[test]
fn claude_custom_slug_and_opencode_custom_defs() {
    let home = temp("custom-home");
    let repo = temp("custom-repo");
    let env = home_env(&home, &[]);

    // Claude `custom:<slug>` in the documented overrides schema.
    write(
        &home.join(".claude/settings.json"),
        r##"{ "theme": "custom:dracula" }"##,
    );
    write(
        &home.join(".claude/themes/dracula.json"),
        r##"{ "name": "Dracula", "base": "dark", "overrides": { "claude": "#bd93f9", "error": "#ff5555", "success": "#50fa7b", "diffAdded": "#14532d", "diffRemoved": "#7f1d1d", "diffAddedWord": "#166534", "diffRemovedWord": "#991b1b" } }"##,
    );
    let theme = theme::resolve(Some("claude"), &repo, &env).theme;
    assert_eq!(theme.accent, Color::Rgb(0xbd, 0x93, 0xf9));
    assert_eq!(theme.added, Color::Rgb(0x50, 0xfa, 0x7b));
    assert_eq!(theme.removed, Color::Rgb(0xff, 0x55, 0x55));
    assert_eq!(theme.added_bg, Color::Rgb(0x14, 0x53, 0x2d));
    assert_eq!(theme.removed_bg, Color::Rgb(0x7f, 0x1d, 0x1d));
    assert_eq!(theme.added_word_bg, Color::Rgb(0x16, 0x65, 0x34));
    assert_eq!(theme.removed_word_bg, Color::Rgb(0x99, 0x1b, 0x1b));

    // OpenCode custom `defs` + `theme`.
    write(&repo.join("tui.json"), r##"{ "theme": "oc" }"##);
    write(
        &repo.join(".opencode/themes/oc.json"),
        r##"{ "defs": { "b": "#0a0a0a" }, "theme": { "background": "b", "text": "#ffffff", "primary": "#fab283" } }"##,
    );
    let theme = theme::resolve(Some("opencode"), &repo, &env).theme;
    assert_eq!(theme.bg, Color::Rgb(0x0a, 0x0a, 0x0a));
    assert_eq!(theme.text, Color::Rgb(255, 255, 255));
    assert_eq!(theme.accent, Color::Rgb(0xfa, 0xb2, 0x83));

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn system_and_ansi_explicit_maps_to_reset() {
    let home = temp("sys-home");
    let repo = temp("sys-repo");
    let env = home_env(&home, &[]);

    write(
        &repo.join(".claude/settings.json"),
        r##"{ "theme": "dark-ansi" }"##,
    );
    let claude_ansi = theme::resolve(Some("claude"), &repo, &env).theme;
    assert_eq!(claude_ansi, Theme::system());
    assert_eq!(claude_ansi.bg, Color::Reset);
    assert_ne!(claude_ansi.added, claude_ansi.removed);
    assert_ne!(claude_ansi.added, Color::Reset);
    assert_ne!(claude_ansi.removed, Color::Reset);

    write(
        &repo.join(".codex/config.toml"),
        "[tui]\ntheme = \"system\"\n",
    );
    assert_eq!(
        theme::resolve(Some("codex"), &repo, &env).theme,
        Theme::system()
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn no_color_is_respected() {
    let home = temp("nc-home");
    let repo = temp("nc-repo");
    let env = home_env(&home, &[("NO_COLOR", "1")]);
    let resolved = theme::resolve(Some("opencode"), &repo, &env);
    assert_eq!(resolved.theme, Theme::plain());
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

// --- live hot reload -------------------------------------------------------

#[test]
fn live_reload_fires_on_atomic_temp_file_rename() {
    let dir = temp("atomic");
    let (events, rx) = channel::<Event>();
    let _handle = watcher::spawn_theme_watch(vec![dir.clone()], events);

    // Let the watcher attach.
    std::thread::sleep(Duration::from_millis(150));

    // Atomic write: temp file in the same directory + rename.
    let target = dir.join("settings.json");
    let tmp = dir.join(".settings.json.tmp");
    write(&tmp, r##"{ "theme": "nord" }"##);
    fs::rename(&tmp, &target).expect("atomic rename");

    assert!(
        wait_theme_changed(&rx, Duration::from_secs(5)),
        "no Event::ThemeChanged after atomic rename"
    );

    // Second atomic rename must also be detected (no stale inode watch).
    write(&tmp, r##"{ "theme": "dracula" }"##);
    fs::rename(&tmp, &target).expect("second atomic rename");
    assert!(
        wait_theme_changed(&rx, Duration::from_secs(5)),
        "no Event::ThemeChanged after second atomic rename"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn theme_watch_ignores_unrelated_file_noise() {
    let dir = temp("noise");
    let target = dir.join("settings.json");
    let (events, rx) = channel::<Event>();
    let _handle =
        watcher::spawn_theme_watch_targets(vec![dir.clone()], vec![target.clone()], events);
    std::thread::sleep(Duration::from_millis(150));

    // macOS FSEvents can replay writes made just before the watch attached.
    // Prime the watcher once and drain that event before writing unrelated files.
    write(&target, r##"{ "theme": "nord" }"##);
    assert!(
        wait_theme_changed(&rx, Duration::from_secs(2)),
        "watcher must report the targeted write"
    );
    // Wait for a real quiet period: the debounced primer may arrive after the
    // first drain, especially on Windows, and would otherwise be mistaken for
    // an event caused by the unrelated writes below.
    let quiet_deadline = std::time::Instant::now() + Duration::from_secs(3);
    let mut last_event = std::time::Instant::now();
    while last_event.elapsed() < Duration::from_millis(700)
        && std::time::Instant::now() < quiet_deadline
    {
        if rx.try_recv().is_ok() {
            last_event = std::time::Instant::now();
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    while rx.try_recv().is_ok() {}

    let noise = dir.join("unrelated.log");
    for i in 0..200 {
        write(&noise, &format!("line {i}\n"));
    }
    assert!(
        !wait_theme_changed(&rx, Duration::from_millis(450)),
        "unrelated file writes must not emit Event::ThemeChanged"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn live_reload_fires_on_direct_edit() {
    let dir = temp("direct");
    let file = dir.join("config.toml");
    write(&file, "[tui]\ntheme = \"nord\"\n");
    let (events, rx) = channel::<Event>();
    let _handle = watcher::spawn_theme_watch(vec![dir.clone()], events);
    std::thread::sleep(Duration::from_millis(150));

    write(&file, "[tui]\ntheme = \"dracula\"\n");
    assert!(
        wait_theme_changed(&rx, Duration::from_secs(5)),
        "no Event::ThemeChanged after edit"
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn theme_watch_retargets_directories() {
    let a = temp("retarget-a");
    let b = temp("retarget-b");
    let (events, rx) = channel::<Event>();
    let handle = watcher::spawn_theme_watch(vec![a.clone()], events);
    std::thread::sleep(Duration::from_millis(150));

    handle.retarget(vec![b.clone()]);
    std::thread::sleep(Duration::from_millis(150));

    // A change in the new directory fires.
    write(&b.join("settings.json"), "{}");
    assert!(
        wait_theme_changed(&rx, Duration::from_secs(3)),
        "no event from retargeted dir"
    );
    let _ = fs::remove_dir_all(&a);
    let _ = fs::remove_dir_all(&b);
}

// --- Event::ThemeChanged wiring -------------------------------------------

#[test]
fn event_theme_changed_re_resolves_app_theme() {
    use tinydiff::app::{App, Options};
    let mut app = App::new(PathBuf::from("/tmp/whatever"), Options::default());
    app.refresh_theme();
    let _ = app.take_redraw();
    let jobs = app.handle(Event::ThemeChanged);
    assert!(jobs.is_empty());
    assert!(
        !app.take_redraw(),
        "unchanged theme on Event::ThemeChanged should not schedule a redraw"
    );
}

#[test]
fn resize_event_carries_dimensions() {
    use tinydiff::app::{App, Options};
    let mut app = App::new(PathBuf::from("/tmp/whatever"), Options::default());
    let jobs = app.handle(Event::Resize(120, 40));
    assert!(jobs.is_empty());
}

// --- split-pane resize (launcher) ------------------------------------------

#[test]
fn pane_resize_commands_per_terminal() {
    use tinydiff::launcher::{resize_pane, PaneResize, TerminalKind};

    let tmux_n = resize_pane(TerminalKind::Tmux, false, 4);
    assert_eq!(
        tmux_n,
        PaneResize::Spawn(tinydiff::launcher::ResizePlan {
            program: "tmux".into(),
            args: vec!["resize-pane".into(), "-L".into(), "4".into()],
        })
    );
    let tmux_w = resize_pane(TerminalKind::Tmux, true, 4);
    assert!(matches!(tmux_w, PaneResize::Spawn(p) if p.args == vec!["resize-pane", "-R", "4"]));

    assert!(
        matches!(resize_pane(TerminalKind::WezTerm, true, 4), PaneResize::Spawn(p) if p.program == "wezterm" && p.args[0] == "cli" && p.args[1] == "adjust-pane-size")
    );
    assert!(
        matches!(resize_pane(TerminalKind::Zellij, true, 4), PaneResize::Spawn(p) if p.args[..2] == ["action".to_string(), "resize".to_string()])
    );
    assert!(
        matches!(resize_pane(TerminalKind::Kitty, false, 4), PaneResize::Spawn(p) if p.args[..3] == ["@".to_string(), "action".to_string(), "resize_window".to_string()])
    );
    assert_eq!(
        resize_pane(TerminalKind::WindowsTerminal { wsl: false }, true, 4),
        PaneResize::WindowsTerminal
    );
    assert_eq!(
        resize_pane(TerminalKind::Unsupported, true, 4),
        PaneResize::Unsupported
    );
}

#[test]
fn high_contrast_and_monochrome_themes_resolve_and_live_rail_honors_no_color() {
    use ratatui::backend::TestBackend;
    use ratatui::style::{Color, Modifier};
    use ratatui::Terminal;
    use tinydiff::app::{App, Options};
    use tinydiff::git::{DiffLine, FileChange, FileStatus, Hunk, LineKind, Scope};
    use tinydiff::ui;

    let home = temp("hc-home");
    let repo = temp("hc-repo");
    let env = home_env(&home, &[]);
    let hc = theme::resolve_with_terminal(
        Some("claude"),
        &repo,
        &env,
        &tinydiff::terminal_colors::TerminalColors {
            mode: theme::Mode::Dark,
            bg: None,
        },
        Some("high-contrast"),
    );
    assert_eq!(hc.source, "override:high-contrast");
    assert_eq!(hc.theme.bg, Color::Rgb(0x00, 0x00, 0x00));
    assert_eq!(hc.theme.text, Color::Rgb(0xff, 0xff, 0xff));
    assert_eq!(hc.unmapped, None);

    let mono = theme::resolve_with_terminal(
        Some("claude"),
        &repo,
        &env,
        &tinydiff::terminal_colors::TerminalColors {
            mode: theme::Mode::Dark,
            bg: None,
        },
        Some("monochrome"),
    );
    assert_eq!(mono.theme, Theme::plain());
    assert_eq!(mono.unmapped, None);

    // Live rail under `NO_COLOR=1` emits only `Color::Reset` across every cell
    // while preserving `Modifier::REVERSED` on selection/active scope.
    let mut app = App::new(repo.clone(), Options::default());
    let nc_env = home_env(&home, &[("NO_COLOR", "1")]);
    app.refresh_theme_with(&nc_env);
    assert_eq!(app.theme, Theme::plain());

    app.apply_output(tinydiff::event::JobOutput {
        root: repo.clone(),
        scope: Scope::Unreviewed,
        head: None,
        changes: Ok(vec![FileChange {
            path: "a.rs".to_string(),
            old_path: None,
            status: FileStatus::Modified,
            header: vec![],
            hunks: vec![Hunk {
                old_start: 1,
                old_len: 1,
                new_start: 1,
                new_len: 1,
                section: String::new(),
                lines: vec![DiffLine {
                    kind: LineKind::Add,
                    old_lineno: None,
                    new_lineno: Some(1),
                    content: "let x = 1;".to_string(),
                    no_newline: false,
                }],
            }],
            note: None,
            non_utf8: false,
        }]),
        message: None,
        error: None,
        undo_len: 0,
        unreviewed_dirty: false,
        staged_count: 0,
        unstaged_count: 1,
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
    });

    let backend = TestBackend::new(60, 12);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|frame| ui::draw(frame, &mut app)).unwrap();
    let buf = terminal.backend().buffer();
    let mut saw_reversed = false;
    for y in 0..buf.area.height {
        for x in 0..buf.area.width {
            let cell = &buf[(x, y)];
            assert_eq!(cell.fg, Color::Reset, "fg at ({x},{y})");
            assert_eq!(cell.bg, Color::Reset, "bg at ({x},{y})");
            if cell.modifier.contains(Modifier::REVERSED) {
                saw_reversed = true;
            }
        }
    }
    assert!(
        saw_reversed,
        "expected REVERSED modifier for NO_COLOR selection/scope"
    );

    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}
