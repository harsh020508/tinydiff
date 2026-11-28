use ratatui::style::Color;
use std::fs;
use std::path::{Path, PathBuf};
use tinydiff::session::EnvSnapshot;
use tinydiff::theme;

fn hex(c: Color) -> String {
    match c {
        Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
        o => format!("{o:?}"),
    }
}
fn tmp(l: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("probe-{l}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&d);
    fs::create_dir_all(&d).unwrap();
    d
}
fn show(label: &str, agent: &str, home: &Path, extra: &[(&str, &str)]) {
    let repo = tmp("repo");
    let h = home.to_string_lossy().to_string();
    let mut pairs = vec![("HOME", h.as_str())];
    pairs.extend_from_slice(extra);
    let env = EnvSnapshot::from_pairs(&pairs);
    let r = theme::resolve(Some(agent), &repo, &env);
    println!(
        "{label:<46} bg={} accent={} added={} addedbg={} src={}",
        hex(r.theme.bg),
        hex(r.theme.accent),
        hex(r.theme.added),
        hex(r.theme.added_bg),
        r.source.replace(&h, "~")
    );
}
fn main() {
    // Claude: built-in names, terminal light/dark interplay
    for (name, fgbg) in [
        ("dark", None),
        ("dark", Some("0;15")),
        ("light", None),
        ("auto", None),
        ("auto", Some("0;15")),
        ("dark-daltonized", Some("0;15")),
        ("light-ansi", None),
        ("dark-ansi", None),
    ] {
        let home = tmp("c");
        fs::write(
            home.join(".claude.json"),
            format!(r#"{{"theme":"{name}"}}"#),
        )
        .unwrap();
        let mut extra = vec![];
        if let Some(f) = fgbg {
            extra.push(("COLORFGBG", f));
        }
        show(
            &format!("claude theme={name} COLORFGBG={:?}", fgbg),
            "claude",
            &home,
            &extra,
        );
    }
    // Claude custom theme in the REAL documented format
    let home = tmp("cc");
    fs::create_dir_all(home.join(".claude/themes")).unwrap();
    fs::write(home.join(".claude.json"), r#"{"theme":"custom:dracula"}"#).unwrap();
    fs::write(home.join(".claude/themes/dracula.json"), r##"{"name":"Dracula","base":"dark","overrides":{"claude":"#bd93f9","error":"#ff5555","success":"#50fa7b","diffAdded":"#14532d","diffRemoved":"#7f1d1d"}}"##).unwrap();
    show(
        "claude custom:dracula (docs format, accent #bd93f9)",
        "claude",
        &home,
        &[],
    );
    let home = tmp("cl");
    fs::create_dir_all(home.join(".claude/themes")).unwrap();
    fs::write(home.join(".claude.json"), r#"{"theme":"custom:paper"}"#).unwrap();
    fs::write(
        home.join(".claude/themes/paper.json"),
        r##"{"name":"Paper","base":"light","overrides":{"claude":"#aa3300"}}"##,
    )
    .unwrap();
    show("claude custom:paper base=light", "claude", &home, &[]);
    // CLAUDE_CONFIG_DIR
    let home = tmp("cd");
    let cfg = home.join("alt");
    fs::create_dir_all(&cfg).unwrap();
    fs::write(cfg.join(".claude.json"), r#"{"theme":"light"}"#).unwrap();
    show(
        "claude CLAUDE_CONFIG_DIR/.claude.json light",
        "claude",
        &home,
        &[("CLAUDE_CONFIG_DIR", cfg.to_str().unwrap())],
    );
    // Codex names
    for name in [
        "base16-ocean.dark",
        "Solarized (dark)",
        "catppuccin-mocha",
        "Dracula",
        "OneHalfDark",
        "1337",
        "ansi",
        "gruvbox-dark",
        "Nord",
        "two-face",
    ] {
        let home = tmp("x");
        fs::create_dir_all(home.join(".codex")).unwrap();
        fs::write(
            home.join(".codex/config.toml"),
            format!("[tui]\ntheme = \"{name}\"\n"),
        )
        .unwrap();
        show(&format!("codex tui.theme={name}"), "codex", &home, &[]);
    }
    // Gemini names
    for name in [
        "Default",
        "Default Light",
        "Atom One",
        "Ayu",
        "Ayu Light",
        "Dracula",
        "GitHub",
        "GitHub Light",
        "Google Code",
        "Shades Of Purple",
        "Xcode",
        "ANSI",
    ] {
        let home = tmp("g");
        fs::create_dir_all(home.join(".gemini")).unwrap();
        fs::write(
            home.join(".gemini/settings.json"),
            format!(r#"{{"ui":{{"theme":"{name}"}}}}"#),
        )
        .unwrap();
        show(&format!("gemini ui.theme={name}"), "gemini", &home, &[]);
    }
    // OpenCode names
    for name in [
        "opencode",
        "tokyonight",
        "one-dark",
        "github",
        "orng",
        "lucent-orng",
        "osaka-jade",
        "carbonfox",
        "flexoki",
        "mercury",
        "synthwave84",
        "vesper",
    ] {
        let home = tmp("o");
        fs::create_dir_all(home.join(".local/state/opencode")).unwrap();
        fs::write(
            home.join(".local/state/opencode/kv.json"),
            format!(r#"{{"theme":"{name}","theme_mode":"dark"}}"#),
        )
        .unwrap();
        show(&format!("opencode kv theme={name}"), "opencode", &home, &[]);
    }
}
