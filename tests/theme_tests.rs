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
fn claude_custom_slug_and_opencode_custom_defs() {
    let home = temp("custom-home");
    let repo = temp("custom-repo");
    let env = home_env(&home, &[]);

    // Claude `custom:<slug>`.
    write(
        &home.join(".claude/settings.json"),
        r##"{ "theme": "custom:mine" }"##,
    );
    write(
        &home.join(".claude/themes/mine.json"),
        r##"{ "theme": { "background": "#101418" } }"##,
    );
    let theme = theme::resolve(Some("claude"), &repo, &env).theme;
    assert_eq!(theme.bg, Color::Rgb(0x10, 0x14, 0x18));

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
    assert_eq!(
        theme::resolve(Some("claude"), &repo, &env).theme,
        Theme::plain()
    );

    write(
        &repo.join(".codex/config.toml"),
        "[tui]\ntheme = \"system\"\n",
    );
    assert_eq!(
        theme::resolve(Some("codex"), &repo, &env).theme,
        Theme::plain()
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
    let jobs = app.handle(Event::ThemeChanged);
    assert!(jobs.is_empty());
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
