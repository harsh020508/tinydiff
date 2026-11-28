//! Theme resolution for every supported agent plus parsing unit tests.

use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};

use ratatui::style::Color;

use super::*;

static COUNTER: AtomicU32 = AtomicU32::new(0);

fn temp(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "tinydiff-theme-{label}-{}-{unique}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("temp dir");
    dir
}

fn write(path: &Path, contents: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("parent dir");
    }
    fs::write(path, contents).expect("write file");
}

fn env(pairs: &[(&str, &str)]) -> EnvSnapshot {
    EnvSnapshot::from_pairs(pairs)
}

fn home_env(home: &Path, extra: &[(&str, &str)]) -> EnvSnapshot {
    let mut pairs = vec![("HOME".to_string(), home.to_string_lossy().into_owned())];
    pairs.extend(extra.iter().map(|(k, v)| (k.to_string(), v.to_string())));
    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    EnvSnapshot::from_pairs(&refs)
}

fn rgb_of(color: Color) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        other => panic!("expected truecolor, got {other:?}"),
    }
}

// --- built-ins -------------------------------------------------------------

#[test]
fn builtin_palettes_are_matte_truecolor_not_pure_black() {
    for agent in [
        "opencode", "claude", "codex", "gemini", "copilot", "cursor", "droid", "cline", "aider",
        "shell", "slate",
    ] {
        for mode in [Mode::Dark, Mode::Light] {
            let theme = agent_default(agent, mode);
            for (name, color) in fields(&theme) {
                if let Color::Rgb(r, g, b) = color {
                    assert!(
                        (r, g, b) != (0, 0, 0),
                        "{agent} {mode:?} {name} is pure black"
                    );
                }
            }
        }
    }
}

fn fields(theme: &Theme) -> Vec<(&'static str, Color)> {
    vec![
        ("bg", theme.bg),
        ("bg_panel", theme.bg_panel),
        ("bg_selected", theme.bg_selected),
        ("bg_active_file", theme.bg_active_file),
        ("border", theme.border),
        ("text", theme.text),
        ("text_muted", theme.text_muted),
        ("accent", theme.accent),
        ("added", theme.added),
        ("added_bg", theme.added_bg),
        ("added_word_bg", theme.added_word_bg),
        ("removed", theme.removed),
        ("removed_bg", theme.removed_bg),
        ("removed_word_bg", theme.removed_word_bg),
        ("syntax_keyword", theme.syntax_keyword),
        ("syntax_string", theme.syntax_string),
        ("syntax_comment", theme.syntax_comment),
        ("syntax_number", theme.syntax_number),
        ("syntax_type", theme.syntax_type),
    ]
}

#[test]
fn opencode_matte_bg_and_accents() {
    let dark = agent_default("opencode", Mode::Dark);
    assert_eq!(rgb_of(dark.bg), (0x14, 0x14, 0x14));
    assert_eq!(rgb_of(dark.bg_panel), (0x1c, 0x1c, 0x1c));
    assert_eq!(rgb_of(dark.bg_active_file), (0x26, 0x26, 0x26));
    assert_eq!(rgb_of(dark.accent), (0xfa, 0xb2, 0x83));
}

#[test]
fn claude_warm_charcoal_terracotta() {
    let theme = agent_default("claude", Mode::Dark);
    assert_eq!(rgb_of(theme.bg), (0x19, 0x18, 0x17));
    assert_eq!(rgb_of(theme.accent), (0xd9, 0x77, 0x57));
}

#[test]
fn codex_obsidian_silver_emerald() {
    let theme = agent_default("codex", Mode::Dark);
    assert_eq!(rgb_of(theme.bg), (0x12, 0x14, 0x17));
}

#[test]
fn gemini_deep_slate_soft_blue() {
    let theme = agent_default("gemini", Mode::Dark);
    assert_eq!(rgb_of(theme.bg), (0x13, 0x17, 0x20));
    assert_eq!(rgb_of(theme.accent), (0x8a, 0xb4, 0xf8));
}

#[test]
fn copilot_github_dark_light() {
    assert_eq!(
        rgb_of(agent_default("copilot", Mode::Dark).bg),
        (0x0d, 0x11, 0x17)
    );
    assert_eq!(
        rgb_of(agent_default("copilot", Mode::Light).bg),
        (0xff, 0xff, 0xff)
    );
}

#[test]
fn slate_dark_and_light_for_unknown_agents() {
    let dark = agent_default("shell", Mode::Dark);
    let light = agent_default("shell", Mode::Light);
    assert_eq!(rgb_of(dark.bg), (0x1b, 0x21, 0x2b));
    assert!(matches!(light.bg, Color::Rgb(..)));
    let resolved = resolve(Some("amp"), &PathBuf::from("/tmp/x"), &env(&[]));
    assert_eq!(resolved.theme, dark);
}

#[test]
fn shared_presets_available_to_every_agent() {
    for name in [
        "tokyonight",
        "catppuccin",
        "catppuccin-mocha",
        "catppuccin-macchiato",
        "catppuccin-frappe",
        "catppuccin-latte",
        "gruvbox-dark",
        "gruvbox-light",
        "nord",
        "kanagawa",
        "one-dark",
        "everforest",
        "ayu",
        "dracula",
        "rosepine",
        "rosepine-dark",
        "rosepine-dawn",
        "solarized-dark",
        "solarized-light",
        "monokai",
        "github-dark",
        "github-light",
        "vesper",
        "zenburn",
        "aura",
        "matrix",
        "nightowl",
        "palenight",
        "vercel",
        "slate",
    ] {
        assert!(preset(name, Mode::Dark).is_some(), "preset {name}");
    }
}

// --- system / NO_COLOR -----------------------------------------------------

#[test]
fn explicit_system_or_ansi_means_reset() {
    for name in ["system", "ansi"] {
        let theme = preset(name, Mode::Dark).expect("system preset");
        assert_eq!(theme, Theme::system(), "{name}");
        assert_eq!(theme.bg, Color::Reset);
        assert_ne!(theme.added, theme.removed);
        assert_ne!(theme.added, Color::Reset);
        assert_ne!(theme.removed, Color::Reset);
    }
}

#[test]
fn tinydiff_theme_terminal_uses_detected_bg_wash() {
    let home = temp("terminal-bg-home");
    let env = home_env(
        &home,
        &[
            ("TINYDIFF_THEME", "terminal"),
            ("TINYDIFF_TERMINAL_BG", "#faf8f4"),
        ],
    );
    let resolved = resolve(Some("claude"), &home, &env);
    assert_eq!(resolved.theme.bg, Color::Reset);
    assert_eq!(resolved.theme.added, Color::Green);
    assert_eq!(resolved.theme.removed, Color::Red);
    assert_ne!(resolved.theme.added_bg, Color::Reset);
    assert_ne!(resolved.theme.removed_bg, Color::Reset);
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn no_color_env_disables_pigment() {
    let home = temp("nocolor");
    let resolved = resolve(
        Some("claude"),
        &home,
        &home_env(&home, &[("NO_COLOR", "1")]),
    );
    assert_eq!(resolved.theme, Theme::plain());
    assert!(fields(&resolved.theme)
        .iter()
        .all(|(_, c)| *c == Color::Reset));
    let _ = fs::remove_dir_all(&home);
}

// --- COLORFGBG -------------------------------------------------------------

#[test]
fn colorfgbg_detects_terminal_dark_light() {
    assert_eq!(terminal_mode(&env(&[])), Mode::Dark);
    assert_eq!(terminal_mode(&env(&[("COLORFGBG", "15;0")])), Mode::Dark);
    assert_eq!(terminal_mode(&env(&[("COLORFGBG", "0;15")])), Mode::Light);
    assert_eq!(terminal_mode(&env(&[("COLORFGBG", "15;7")])), Mode::Light);
    assert_eq!(terminal_mode(&env(&[("COLORFGBG", "0;8")])), Mode::Light);
    assert_eq!(terminal_mode(&env(&[("COLORFGBG", "15;6")])), Mode::Dark);
    assert_eq!(terminal_mode(&env(&[("COLORFGBG", "garbage")])), Mode::Dark);
}

#[test]
fn shell_uses_colorfgbg_slate() {
    let home = temp("shell");
    let dark = resolve(
        Some("shell"),
        &home,
        &home_env(&home, &[("COLORFGBG", "15;0")]),
    );
    assert_eq!(dark.theme, agent_default("slate", Mode::Dark));
    let light = resolve(
        Some("shell"),
        &home,
        &home_env(&home, &[("COLORFGBG", "0;15")]),
    );
    assert_eq!(light.theme, agent_default("slate", Mode::Light));
    let _ = fs::remove_dir_all(&home);
}

// --- opencode --------------------------------------------------------------

#[test]
fn opencode_kv_json_theme_wins_and_reads_theme_mode() {
    let home = temp("opencode-kv");
    let repo = temp("opencode-repo");
    write(
        &home.join(".local/state/opencode/kv.json"),
        r##"{ "theme": "nord", "theme_mode": "dark" }"##,
    );
    let resolved = resolve(Some("opencode"), &repo, &home_env(&home, &[]));
    assert_eq!(resolved.theme, preset("nord", Mode::Dark).unwrap());
    assert!(resolved.source.contains("kv.json"), "{}", resolved.source);
    assert!(!resolved.watch.is_empty(), "watch dirs must be reported");
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn opencode_kv_newest_of_state_or_share_wins() {
    let home = temp("opencode-newest");
    let repo = temp("opencode-repo2");
    let older = home.join(".local/state/opencode/kv.json");
    let newer = home.join(".local/share/opencode/kv.json");
    write(&older, r##"{ "theme": "nord" }"##);
    write(&newer, r##"{ "theme": "dracula" }"##);
    // Make `older` explicitly older. A write handle is required on Windows;
    // silently ignoring a failed mtime change makes this test flaky there.
    let old_time = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
    fs::OpenOptions::new()
        .write(true)
        .open(&older)
        .expect("open older kv.json")
        .set_modified(old_time)
        .expect("backdate older kv.json");
    let resolved = resolve(Some("opencode"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        preset("dracula", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn opencode_tui_jsonc_strips_comments() {
    let home = temp("opencode-jsonc-home");
    let repo = temp("opencode-jsonc-repo");
    write(
        &repo.join("tui.jsonc"),
        r#"
// pick a theme
{
  /* block comment */
  "theme": "gruvbox", // trailing
}
"#,
    );
    let resolved = resolve(Some("opencode"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        preset("gruvbox-dark", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn opencode_repo_tui_json_then_global_config() {
    let home = temp("opencode-global-home");
    let repo = temp("opencode-global-repo");
    write(
        &home.join(".config/opencode/tui.json"),
        r##"{ "theme": "nord" }"##,
    );
    let resolved = resolve(Some("opencode"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        preset("nord", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    // Repo-local tui.json wins over global.
    write(&repo.join("tui.json"), r##"{ "theme": "dracula" }"##);
    let resolved = resolve(Some("opencode"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        preset("dracula", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn opencode_custom_theme_defs_and_tokens() {
    let home = temp("opencode-custom-home");
    let repo = temp("opencode-custom-repo");
    write(&repo.join("tui.json"), r##"{ "theme": "my-theme" }"##);
    write(
        &repo.join(".opencode/themes/my-theme.json"),
        r##"{
            "defs": { "bg0": "#141414", "fg0": "#e6e6e6", "acc": "#fab283" },
            "theme": {
                "background": "bg0",
                "backgroundPanel": { "dark": "#1c1c1c", "light": "#f3f1ee" },
                "text": "fg0",
                "textMuted": "#9a9a9a",
                "primary": "acc",
                "diffAdded": "#7fd88f",
                "diffRemoved": "#e06c75",
                "diffAddedBg": "#203024",
                "diffRemovedBg": "#301f22"
            }
        }"##,
    );
    let resolved = resolve(Some("opencode"), &repo, &home_env(&home, &[]));
    let theme = resolved.theme;
    assert_eq!(rgb_of(theme.bg), (0x14, 0x14, 0x14), "defs reference");
    assert_eq!(rgb_of(theme.bg_panel), (0x1c, 0x1c, 0x1c), "dark variant");
    assert_eq!(rgb_of(theme.text), (0xe6, 0xe6, 0xe6));
    assert_eq!(rgb_of(theme.accent), (0xfa, 0xb2, 0x83));
    assert_eq!(rgb_of(theme.added), (0x7f, 0xd8, 0x8f));
    assert_eq!(rgb_of(theme.removed), (0xe0, 0x6c, 0x75));
    assert_eq!(rgb_of(theme.added_bg), (0x20, 0x30, 0x24));
    assert_eq!(rgb_of(theme.removed_bg), (0x30, 0x1f, 0x22));
    assert!(resolved.source.contains("my-theme"), "{}", resolved.source);
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn opencode_custom_theme_none_and_system() {
    // `"none"` token maps to `Color::Reset`.
    let value = serde_json::json!({
        "defs": {},
        "theme": { "background": "none", "text": "#ffffff" }
    });
    let theme = parse_custom(&value, Mode::Dark).expect("custom");
    assert_eq!(theme.bg, Color::Reset);
    assert_eq!(rgb_of(theme.text), (255, 255, 255));

    // Explicit `system` theme name.
    let home = temp("opencode-system-home");
    let repo = temp("opencode-system-repo");
    write(&repo.join("tui.json"), r##"{ "theme": "system" }"##);
    let resolved = resolve(Some("opencode"), &repo, &home_env(&home, &[]));
    assert_eq!(resolved.theme, Theme::system(), "{}", resolved.source);
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn opencode_tui_config_env_override() {
    let home = temp("opencode-env-home");
    let repo = temp("opencode-env-repo");
    let custom = temp("opencode-env-custom");
    let config = custom.join("my-tui.json");
    write(&config, r##"{ "theme": "nord" }"##);
    let resolved = resolve(
        Some("opencode"),
        &repo,
        &home_env(&home, &[("OPENCODE_TUI_CONFIG", &config.to_string_lossy())]),
    );
    assert_eq!(
        resolved.theme,
        preset("nord", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&custom);
}

// --- claude ----------------------------------------------------------------

#[test]
fn claude_settings_json_theme() {
    let home = temp("claude-home");
    let repo = temp("claude-repo");
    write(
        &home.join(".claude/settings.json"),
        r##"{ "theme": "light" }"##,
    );
    let resolved = resolve(Some("claude"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        agent_default("claude", Mode::Light),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn claude_repo_settings_local_wins_and_ansi_maps_to_system() {
    let home = temp("claude-local-home");
    let repo = temp("claude-local-repo");
    write(
        &home.join(".claude/settings.json"),
        r##"{ "theme": "dark" }"##,
    );
    write(
        &repo.join(".claude/settings.json"),
        r##"{ "theme": "dark-ansi" }"##,
    );
    write(
        &repo.join(".claude/settings.local.json"),
        r##"{ "theme": "light-ansi" }"##,
    );
    // `*ansi*` -> system (Reset); `*light*`/`*ansi*` matching order: ansi checked first.
    let resolved = resolve(Some("claude"), &repo, &home_env(&home, &[]));
    assert_eq!(resolved.theme, Theme::system(), "{}", resolved.source);
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn claude_ansi_dark_maps_to_system() {
    let home = temp("claude-ansi-home");
    let repo = temp("claude-ansi-repo");
    write(
        &home.join(".claude/settings.json"),
        r##"{ "theme": "dark-ansi" }"##,
    );
    let resolved = resolve(Some("claude"), &repo, &home_env(&home, &[]));
    assert_eq!(resolved.theme, Theme::system());
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn claude_light_maps_to_light_variant() {
    let home = temp("claude-light-home");
    let repo = temp("claude-light-repo");
    write(
        &home.join(".claude/settings.json"),
        r##"{ "theme": "light" }"##,
    );
    let resolved = resolve(Some("claude"), &repo, &home_env(&home, &[]));
    assert_eq!(resolved.theme, agent_default("claude", Mode::Light));
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn claude_custom_slug_reads_themes_dir() {
    let home = temp("claude-custom-home");
    let repo = temp("claude-custom-repo");
    write(
        &home.join(".claude/settings.json"),
        r##"{ "theme": "custom:dracula" }"##,
    );
    write(
        &home.join(".claude/themes/dracula.json"),
        r##"{
            "name": "Dracula",
            "base": "dark",
            "overrides": {
                "claude": "#bd93f9",
                "text": "#f8f8f2",
                "success": "#50fa7b",
                "error": "#ff5555",
                "diffAdded": "#14532d",
                "diffRemoved": "#7f1d1d",
                "diffAddedWord": "#166534",
                "diffRemovedWord": "#991b1b"
            }
        }"##,
    );
    let resolved = resolve(Some("claude"), &repo, &home_env(&home, &[]));
    assert_eq!(rgb_of(resolved.theme.bg), rgb_of(CLAUDE.theme().bg));
    assert_eq!(rgb_of(resolved.theme.accent), (0xbd, 0x93, 0xf9));
    assert_eq!(rgb_of(resolved.theme.text), (0xf8, 0xf8, 0xf2));
    assert_eq!(rgb_of(resolved.theme.added), (0x50, 0xfa, 0x7b));
    assert_eq!(rgb_of(resolved.theme.removed), (0xff, 0x55, 0x55));
    assert_eq!(rgb_of(resolved.theme.added_bg), (0x14, 0x53, 0x2d));
    assert_eq!(rgb_of(resolved.theme.removed_bg), (0x7f, 0x1d, 0x1d));
    assert_eq!(rgb_of(resolved.theme.added_word_bg), (0x16, 0x65, 0x34));
    assert_eq!(rgb_of(resolved.theme.removed_word_bg), (0x99, 0x1b, 0x1b));
    assert!(
        resolved.watch.iter().any(|dir| dir.ends_with("themes")),
        "{:?}",
        resolved.watch
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn claude_explicit_dark_and_daltonized_ignore_colorfgbg() {
    let home = temp("claude-explicit-dark-home");
    let repo = temp("claude-explicit-dark-repo");
    write(&home.join(".claude.json"), r#"{ "theme": "dark" }"#);
    let light_env = home_env(&home, &[("COLORFGBG", "0;15")]);
    let resolved = resolve(Some("claude"), &repo, &light_env);
    assert_eq!(resolved.theme, agent_default("claude", Mode::Dark));

    write(
        &home.join(".claude.json"),
        r#"{ "theme": "dark-daltonized" }"#,
    );
    let daltonized = resolve(Some("claude"), &repo, &light_env);
    assert_eq!(daltonized.theme.bg, agent_default("claude", Mode::Dark).bg);
    assert_ne!(
        daltonized.theme.added,
        agent_default("claude", Mode::Dark).added
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn gemini_default_uses_gemini_palette_and_claude_config_dir_claude_json() {
    let home = temp("gemini-def-home");
    let repo = temp("gemini-def-repo");
    write(
        &home.join(".gemini/settings.json"),
        r#"{ "ui": { "theme": "Default" } }"#,
    );
    let resolved = resolve(Some("gemini"), &repo, &home_env(&home, &[]));
    assert_eq!(resolved.theme, agent_default("gemini", Mode::Dark));

    let cfg = home.join("alt-claude");
    write(&cfg.join(".claude.json"), r#"{ "theme": "light" }"#);
    let c_env = home_env(&home, &[("CLAUDE_CONFIG_DIR", cfg.to_str().unwrap())]);
    let c_res = resolve(Some("claude"), &repo, &c_env);
    assert_eq!(c_res.theme, agent_default("claude", Mode::Light));
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn parse_color_formats() {
    assert_eq!(parse_color("#abc"), Some(Color::Rgb(0xaa, 0xbb, 0xcc)));
    assert_eq!(parse_color("rgb(10, 20, 30)"), Some(Color::Rgb(10, 20, 30)));
    assert_eq!(parse_color("ansi256(196)"), Some(Color::Indexed(196)));
    assert_eq!(parse_color("ansi:red"), Some(Color::Red));
    assert_eq!(parse_color("ansi:cyanBright"), Some(Color::LightCyan));
}

#[test]
fn claude_config_dir_env() {
    let home = temp("claude-cd-home");
    let repo = temp("claude-cd-repo");
    let cfg = temp("claude-cd-cfg");
    write(&cfg.join("settings.json"), r##"{ "theme": "light" }"##);
    let resolved = resolve(
        Some("claude"),
        &repo,
        &home_env(&home, &[("CLAUDE_CONFIG_DIR", &cfg.to_string_lossy())]),
    );
    assert_eq!(
        resolved.theme,
        agent_default("claude", Mode::Light),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&cfg);
}

// --- codex -----------------------------------------------------------------

#[test]
fn codex_toml_tui_theme() {
    let home = temp("codex-home");
    let repo = temp("codex-repo");
    write(
        &home.join(".codex/config.toml"),
        "model = \"gpt-5\"\n\n[tui]\ntheme = \"nord\"\n",
    );
    let resolved = resolve(Some("codex"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        preset("nord", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn codex_repo_config_wins_and_codex_home_env() {
    let home = temp("codex-home2");
    let repo = temp("codex-repo2");
    let codex_home = temp("codex-home-env");
    write(&codex_home.join("config.toml"), "[tui]\ntheme = 'nord'\n");
    write(
        &repo.join(".codex/config.toml"),
        "[tui]\ntheme = 'dracula'\n",
    );
    let env = home_env(&home, &[("CODEX_HOME", &codex_home.to_string_lossy())]);
    let resolved = resolve(Some("codex"), &repo, &env);
    assert_eq!(
        resolved.theme,
        preset("dracula", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    // Repo `.codex/config.toml` removed -> `$CODEX_HOME` applies.
    let _ = fs::remove_file(repo.join(".codex/config.toml"));
    let resolved = resolve(Some("codex"), &repo, &env);
    assert_eq!(
        resolved.theme,
        preset("nord", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&codex_home);
}

#[test]
fn codex_default_when_unset() {
    let home = temp("codex-default-home");
    let repo = temp("codex-default-repo");
    let resolved = resolve(Some("codex"), &repo, &home_env(&home, &[]));
    assert_eq!(resolved.theme, agent_default("codex", Mode::Dark));
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

// --- gemini ----------------------------------------------------------------

#[test]
fn gemini_settings_json_ui_theme() {
    let home = temp("gemini-home");
    let repo = temp("gemini-repo");
    write(
        &home.join(".gemini/settings.json"),
        r##"{ "ui": { "theme": "nord" } }"##,
    );
    let resolved = resolve(Some("gemini"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        preset("nord", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn gemini_custom_themes() {
    let home = temp("gemini-custom-home");
    let repo = temp("gemini-custom-repo");
    write(
        &repo.join(".gemini/settings.json"),
        r##"{
            "ui": {
                "theme": "mine",
                "customThemes": {
                    "mine": { "theme": { "background": "#101418", "text": "#e0e0e0", "primary": "#e5c07b" } }
                }
            }
        }"##,
    );
    let resolved = resolve(Some("gemini"), &repo, &home_env(&home, &[]));
    assert_eq!(
        rgb_of(resolved.theme.bg),
        (0x10, 0x14, 0x18),
        "{}",
        resolved.source
    );
    assert_eq!(rgb_of(resolved.theme.accent), (0xe5, 0xc0, 0x7b));
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

// --- copilot ---------------------------------------------------------------

#[test]
fn copilot_settings_theme_and_terminal_mode_fallback() {
    let home = temp("copilot-home");
    let repo = temp("copilot-repo");
    let env = home_env(&home, &[]);
    // No settings: match terminal mode.
    assert_eq!(
        resolve(Some("copilot"), &repo, &env).theme,
        agent_default("copilot", Mode::Dark)
    );
    assert_eq!(
        resolve(
            Some("copilot"),
            &repo,
            &home_env(&home, &[("COLORFGBG", "0;15")])
        )
        .theme,
        agent_default("copilot", Mode::Light)
    );
    // `~/.copilot/settings.json` `theme` if present.
    write(
        &home.join(".copilot/settings.json"),
        r##"{ "theme": "nord" }"##,
    );
    assert_eq!(
        resolve(Some("copilot"), &repo, &env).theme,
        preset("nord", Mode::Dark).unwrap()
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

// --- cursor ----------------------------------------------------------------

#[test]
fn cursor_cli_config_theme_and_colorfgbg() {
    let home = temp("cursor-home");
    let repo = temp("cursor-repo");
    let env = home_env(&home, &[]);
    assert_eq!(
        resolve(Some("cursor"), &repo, &env).theme,
        agent_default("cursor", Mode::Dark)
    );
    assert_eq!(
        resolve(
            Some("cursor"),
            &repo,
            &home_env(&home, &[("COLORFGBG", "15;7")])
        )
        .theme,
        agent_default("cursor", Mode::Light)
    );
    write(
        &home.join(".cursor/cli-config.json"),
        r##"{ "theme": "nord" }"##,
    );
    assert_eq!(
        resolve(Some("cursor"), &repo, &env).theme,
        preset("nord", Mode::Dark).unwrap()
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

// --- droid -----------------------------------------------------------------

#[test]
fn droid_factory_settings_local_repo_global_order() {
    let home = temp("droid-home");
    let repo = temp("droid-repo");
    let env = home_env(&home, &[]);
    assert_eq!(
        resolve(Some("droid"), &repo, &env).theme,
        agent_default("droid", Mode::Dark)
    );

    write(
        &home.join(".factory/settings.json"),
        r##"{ "theme": "nord" }"##,
    );
    assert_eq!(
        resolve(Some("droid"), &repo, &env).theme,
        preset("nord", Mode::Dark).unwrap()
    );

    write(
        &home.join(".factory/settings.local.json"),
        r##"{ "theme": "dracula" }"##,
    );
    assert_eq!(
        resolve(Some("droid"), &repo, &env).theme,
        preset("dracula", Mode::Dark).unwrap()
    );

    // Repo `.factory/settings.local.json` wins.
    write(
        &repo.join(".factory/settings.local.json"),
        r##"{ "theme": "monokai" }"##,
    );
    assert_eq!(
        resolve(Some("droid"), &repo, &env).theme,
        preset("monokai", Mode::Dark).unwrap()
    );

    // `factory` id also resolves.
    assert_eq!(
        resolve(Some("factory"), &repo, &env).theme,
        preset("monokai", Mode::Dark).unwrap()
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

// --- cline -----------------------------------------------------------------

#[test]
fn cline_global_settings_theme_and_data_dir() {
    let home = temp("cline-home");
    let repo = temp("cline-repo");
    let env = home_env(&home, &[]);
    assert_eq!(
        resolve(Some("cline"), &repo, &env).theme,
        agent_default("cline", Mode::Dark)
    );
    write(
        &home.join(".cline/data/settings/global-settings.json"),
        r##"{ "theme": "nord" }"##,
    );
    assert_eq!(
        resolve(Some("cline"), &repo, &env).theme,
        preset("nord", Mode::Dark).unwrap()
    );

    let data = temp("cline-data");
    write(
        &data.join("settings/global-settings.json"),
        r##"{ "theme": "dracula" }"##,
    );
    let env = home_env(&home, &[("CLINE_DATA_DIR", &data.to_string_lossy())]);
    assert_eq!(
        resolve(Some("cline"), &repo, &env).theme,
        preset("dracula", Mode::Dark).unwrap()
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
    let _ = fs::remove_dir_all(&data);
}

// --- aider -----------------------------------------------------------------

#[test]
fn aider_conf_yml_code_theme_and_modes() {
    let home = temp("aider-home");
    let repo = temp("aider-repo");
    write(
        &repo.join(".aider.conf.yml"),
        "# aider config\ncode-theme: monokai\ndark-mode: true\nlight-mode: false\n",
    );
    let resolved = resolve(Some("aider"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        preset("monokai", Mode::Dark).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn aider_light_mode_and_home_config() {
    let home = temp("aider-light-home");
    let repo = temp("aider-light-repo");
    write(&home.join(".aider.conf.yml"), "light-mode: true\n");
    let resolved = resolve(Some("aider"), &repo, &home_env(&home, &[]));
    assert_eq!(
        resolved.theme,
        agent_default("aider", Mode::Light),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

#[test]
fn aider_env_vars_win() {
    let home = temp("aider-env-home");
    let repo = temp("aider-env-repo");
    write(&repo.join(".aider.conf.yml"), "code-theme: monokai\n");
    let env = home_env(
        &home,
        &[("AIDER_CODE_THEME", "nord"), ("AIDER_LIGHT_MODE", "1")],
    );
    let resolved = resolve(Some("aider"), &repo, &env);
    // env `AIDER_CODE_THEME` overrides file; `AIDER_LIGHT_MODE` forces light.
    assert_eq!(
        resolved.theme,
        preset("nord", Mode::Light).unwrap(),
        "{}",
        resolved.source
    );
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}

// --- JSONC / TOML / YAML readers -------------------------------------------

#[test]
fn jsonc_comment_stripping_is_string_aware() {
    let text = r#"
// comment
{ "url": "https://example.com//x", /* inline */ "a": 1, }
"#;
    let value: Value = serde_json::from_str(&strip_jsonc(text)).expect("parsed");
    assert_eq!(
        value.get("url").and_then(Value::as_str),
        Some("https://example.com//x")
    );
    assert_eq!(value.get("a").and_then(Value::as_i64), Some(1));
}

#[test]
fn toml_reader_finds_sectioned_and_dotted_keys() {
    let text = "[tui]\ntheme = \"nord\" # comment\n\n[other]\ntheme = 'x'\n";
    assert_eq!(toml_value(text, "tui", "theme").as_deref(), Some("nord"));
    assert_eq!(
        toml_value("tui.theme = \"nord\"", "tui", "theme").as_deref(),
        Some("nord")
    );
    assert_eq!(toml_value("theme = \"nord\"", "tui", "theme"), None);
    assert_eq!(toml_value(text, "other", "theme").as_deref(), Some("x"));
}

#[test]
fn yaml_reader_flat_lines() {
    let text = "code-theme: monokai  # pick\nlight-mode: true\ndark-mode: 'false'\n";
    assert_eq!(yaml_value(text, "code-theme").as_deref(), Some("monokai"));
    assert_eq!(yaml_flag(text, "light-mode"), Some(true));
    assert_eq!(yaml_flag(text, "dark-mode"), Some(false));
    assert_eq!(yaml_value(text, "missing"), None);
}

// --- hex -------------------------------------------------------------------

#[test]
fn hex_parsing() {
    assert_eq!(parse_hex("#141414"), Some(Color::Rgb(0x14, 0x14, 0x14)));
    assert_eq!(parse_hex("141414"), Some(Color::Rgb(0x14, 0x14, 0x14)));
    assert_eq!(parse_hex("#fff"), None);
    assert_eq!(parse_hex("nope"), None);
}

// --- watch lists -----------------------------------------------------------

#[test]
fn every_agent_reports_parent_dirs_to_watch() {
    let home = temp("watch-home");
    let repo = temp("watch-repo");
    for agent in [
        "opencode", "claude", "codex", "gemini", "copilot", "cursor", "droid", "cline", "aider",
    ] {
        let resolved = resolve(Some(agent), &repo, &home_env(&home, &[]));
        assert!(!resolved.watch.is_empty(), "{agent} must watch parent dirs");
        for dir in &resolved.watch {
            assert!(!dir.as_os_str().is_empty());
        }
    }
    let _ = fs::remove_dir_all(&home);
    let _ = fs::remove_dir_all(&repo);
}
