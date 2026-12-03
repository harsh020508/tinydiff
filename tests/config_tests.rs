mod support;

use std::fs;
use std::process::Command;

use tinydiff::config::Config;
use tinydiff::git::Scope;
use tinydiff::session::EnvSnapshot;

#[test]
fn missing_config_file_returns_defaults() {
    let dir = support::unique_dir("config-missing");
    let env = EnvSnapshot::from_pairs(&[
        ("HOME", dir.path.to_str().unwrap()),
        ("USERPROFILE", dir.path.to_str().unwrap()),
    ])
    .without("XDG_CONFIG_HOME")
    .without("TINYDIFF_CONFIG");

    let (cfg, source) = Config::load(&env).expect("missing file is valid");
    assert_eq!(source, None);
    assert_eq!(cfg, Config::default());
    let resolved = cfg.resolve(None, source);
    assert_eq!(resolved.scope, Scope::Unreviewed);
    assert_eq!(resolved.width, None);
    assert!(!resolved.destructive_guard);
}

#[test]
fn parses_top_level_sections_and_agent_overrides() {
    let toml = r#"
# User defaults
width = 42
scope = "staged"
theme = "nord"
destructive_guard = true
extra_env_patterns = ["*.pem", "secrets.json"]
protected_branches = ["main", "release/*"]
protected_remotes = ["origin"]

[agents.claude]
width = 48
scope = "turn"
theme = "tokyo-night"
"#;
    let cfg = Config::parse(toml).expect("parse valid config");
    assert_eq!(cfg.width, Some(42));
    assert_eq!(cfg.scope, Some(Scope::Staged));
    assert_eq!(cfg.theme.as_deref(), Some("nord"));
    assert!(cfg.destructive_guard);
    assert_eq!(cfg.extra_env_patterns, vec!["*.pem", "secrets.json"]);
    assert_eq!(cfg.protected_branches, vec!["main", "release/*"]);
    assert_eq!(cfg.protected_remotes, vec!["origin"]);

    let claude = cfg.resolve(Some("claude"), None);
    assert_eq!(claude.width, Some(48));
    assert_eq!(claude.scope, Scope::Turn);
    assert_eq!(claude.theme.as_deref(), Some("tokyo-night"));
    assert!(claude.destructive_guard);

    let codex = cfg.resolve(Some("codex"), None);
    assert_eq!(codex.width, Some(42));
    assert_eq!(codex.scope, Scope::Staged);
    assert_eq!(codex.theme.as_deref(), Some("nord"));
}

#[test]
fn parses_sectioned_keys_and_multiline_arrays() {
    let toml = r#"
[push_lock]
protected_branches = [
  "main",
  "master",
]
protected_remotes = ["upstream"]

[guard]
destructive = true

[secrets]
extra_env_patterns = ["*.key"]
"#;
    let cfg = Config::parse(toml).expect("parse sectioned config");
    assert_eq!(cfg.protected_branches, vec!["main", "master"]);
    assert_eq!(cfg.protected_remotes, vec!["upstream"]);
    assert!(cfg.destructive_guard);
    assert_eq!(cfg.extra_env_patterns, vec!["*.key"]);
}

#[test]
fn invalid_scope_or_width_returns_clear_error() {
    let bad_scope = Config::parse("scope = \"bogus\"\n").unwrap_err();
    assert!(bad_scope.to_string().contains("scope"));

    let bad_width = Config::parse("width = \"wide\"\n").unwrap_err();
    assert!(bad_width.to_string().contains("width"));
}

#[test]
fn render_toml_round_trips_through_parse() {
    let cfg = Config::parse(
        r#"
width = 46
scope = "all"
theme = "terminal"
destructive_guard = true
extra_env_patterns = ["*.pem"]
protected_branches = ["main"]
protected_remotes = ["origin"]

[agents.opencode]
width = 50
"#,
    )
    .expect("parse");
    let rendered = cfg.render_toml(None, None);
    let reparsed = Config::parse(&rendered).expect("reparse rendered toml");
    assert_eq!(cfg, reparsed);
}

#[test]
fn cli_config_print_outputs_resolved_toml() {
    let dir = support::unique_dir("config-cli-print");
    let cfg_dir = dir.path.join("tinydiff");
    fs::create_dir_all(&cfg_dir).expect("mkdir");
    let cfg_path = cfg_dir.join("config.toml");
    fs::write(
        &cfg_path,
        "width = 40\nscope = \"turn\"\ntheme = \"nord\"\n",
    )
    .expect("write config");

    let exe = env!("CARGO_BIN_EXE_tinydiff");
    let out = Command::new(exe)
        .args(["config", "--print"])
        .env("XDG_CONFIG_HOME", &dir.path)
        .env_remove("TINYDIFF_CONFIG")
        .output()
        .expect("run tinydiff config --print");
    assert!(
        out.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("width = 40"), "stdout: {stdout}");
    assert!(stdout.contains("scope = \"turn\""), "stdout: {stdout}");
    assert!(stdout.contains("theme = \"nord\""), "stdout: {stdout}");
}

#[test]
fn extra_env_patterns_flag_unignored_matching_files() {
    let fixture = support::repo("config-extra-env");
    support::write(fixture.path(), "README.md", "hello\n");
    support::commit_all(fixture.path(), "init");
    support::write(fixture.path(), "app.secret", "secret\n");

    let repo = tinydiff::git::Repo::open(fixture.path()).expect("open");
    assert!(repo.find_unignored_env_paths().expect("default").is_empty());
    let flagged = repo
        .find_unignored_env_paths_with(&["*.secret".to_string()])
        .expect("with extra pattern");
    assert_eq!(flagged, vec!["app.secret"]);
}
