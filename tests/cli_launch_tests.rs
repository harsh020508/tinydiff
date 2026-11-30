//! `tinydiff <agent>` shorthand, single separate-window plans and theme pairing.

use std::path::{Path, PathBuf};

use tinydiff::launcher::{self, TerminalKind};
use tinydiff::session::{self, EnvSnapshot, WT_WINDOW_ENV};

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|value| value.to_string()).collect()
}

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "tinydiff-cli-{label}-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    dir
}

#[test]
fn repo_env_overrides_the_launch_directory() {
    let dir = temp_dir("repo-env");
    let configured = dir.to_string_lossy().into_owned();
    let env = EnvSnapshot::from_pairs(&[(launcher::REPO_ENV, configured.as_str())]);
    assert_eq!(launcher::launch_dir(&env, Path::new(r"C:\current")), dir);

    // The installers use TINYDIFF_REPO for `owner/repo`; that must not become
    // a relative project directory for the agent launcher.
    let fork = EnvSnapshot::from_pairs(&[(launcher::REPO_ENV, "owner/repo")]);
    assert_eq!(
        launcher::launch_dir(&fork, Path::new(r"C:\current")),
        Path::new(r"C:\current")
    );

    let plain = EnvSnapshot::from_pairs(&[]);
    assert_eq!(
        launcher::launch_dir(&plain, Path::new(r"C:\current")),
        Path::new(r"C:\current")
    );

    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn shorthand_maps_every_agent_alias() {
    for (typed, id) in [
        ("claude", "claude"),
        ("claude-code", "claude"),
        ("Claude Code", "claude"),
        ("opencode", "opencode"),
        ("codex", "codex"),
        ("gemini", "gemini"),
        ("gemini-cli", "gemini"),
        ("qwen", "qwen"),
        ("qwen-code", "qwen"),
        ("copilot", "copilot"),
        ("github-copilot", "copilot"),
        ("cursor", "cursor"),
        ("cursor-agent", "cursor"),
        ("droid", "droid"),
        ("factory-droid", "droid"),
        ("cline", "cline"),
    ] {
        let invocation = launcher::parse_agent_invocation(&args(&[typed]))
            .unwrap_or_else(|| panic!("{typed} should launch an agent"));
        assert_eq!(invocation.agent, id, "typed {typed}");
        assert!(invocation.args.is_empty(), "typed {typed}");
        assert!(!invocation.here, "typed {typed}");
    }
}

#[test]
fn shorthand_forwards_trailing_args_and_here_flag() {
    let invocation = launcher::parse_agent_invocation(&args(&["claude", "--resume", "sess-1"]))
        .expect("claude shorthand");
    assert_eq!(invocation.agent, "claude");
    assert_eq!(invocation.args, args(&["--resume", "sess-1"]));
    assert!(!invocation.here);

    let here = launcher::parse_agent_invocation(&args(&["--here", "opencode"])).expect("--here");
    assert!(here.here);
    assert_eq!(here.agent, "opencode");
    assert!(here.args.is_empty());

    // `--` is accepted for symmetry with `tinydiff run -- opencode`.
    let dashed = launcher::parse_agent_invocation(&args(&["codex", "--", "--verbose"]))
        .expect("dashed shorthand");
    assert_eq!(dashed.args, args(&["--verbose"]));
}

#[test]
fn subcommands_flags_and_directories_are_not_agent_invocations() {
    for argv in [
        args(&["run"]),
        args(&["setup"]),
        args(&["open"]),
        args(&["doctor"]),
        args(&["install"]),
        args(&["echo"]),
        args(&["--help"]),
        args(&["--version"]),
        args(&["--theme", "dracula"]),
        args(&[]),
    ] {
        assert!(
            launcher::parse_agent_invocation(&argv).is_none(),
            "{argv:?} must stay a normal CLI invocation"
        );
    }

    // A directory named like an agent is a path, never a launch.
    let cwd = temp_dir("dir");
    std::fs::create_dir_all(cwd.join("claude")).expect("claude dir");
    assert!(launcher::parse_agent_invocation_in(&args(&["claude"]), &cwd).is_none());
    assert!(launcher::parse_agent_invocation_in(&args(&["opencode"]), &cwd).is_some());
    let _ = std::fs::remove_dir_all(&cwd);
}

#[test]
fn split_plan_carries_the_paired_agent() {
    let repo = Path::new("/tmp/app");
    let exe = Path::new("/usr/local/bin/tinydiff");

    let tmux = launcher::split_plan(
        TerminalKind::Tmux,
        repo,
        exe,
        "pane-shared",
        Some("opencode"),
    )
    .expect("tmux split");
    let joined = tmux.args.join(" ");
    assert!(joined.contains("--agent 'opencode'"), "{}", joined);
    assert!(joined.contains("--follow"), "{}", joined);

    let wt = launcher::split_plan(
        TerminalKind::WindowsTerminal { wsl: false },
        repo,
        exe,
        "pane-shared",
        Some("claude"),
    )
    .expect("wt split");
    assert!(
        wt.args.windows(2).any(|pair| pair == ["--agent", "claude"]),
        "{:?}",
        wt.args
    );

    // Without a pair the rail still launches exactly as before.
    let plain = launcher::split_plan(TerminalKind::Tmux, repo, exe, "pane-shared", None)
        .expect("tmux split");
    assert!(!plain.args.join(" ").contains("--agent"));
}

#[test]
fn here_command_runs_the_agent_with_the_rail_in_one_window() {
    let exe = Path::new("/usr/local/bin/tinydiff");
    let command = launcher::here_command(exe, "opencode", &args(&["--resume"]));
    assert_eq!(
        command,
        args(&[
            "/usr/local/bin/tinydiff",
            "run",
            "--here",
            "--",
            "opencode",
            "--resume"
        ])
    );
}

#[cfg(windows)]
#[test]
fn windows_opens_one_new_terminal_window() {
    let cwd = Path::new(r"C:\Users\Lucky\My Project");
    let exe = Path::new(r"C:\Users\Lucky\cargo bin\tinydiff.exe");
    let agent = r"C:\Users\Lucky\AppData\Roaming\npm\opencode.cmd";

    let plan = launcher::agent_window_plan_with(
        TerminalKind::Unsupported,
        cwd,
        exe,
        agent,
        &args(&["--resume"]),
        &|name| name == "wt",
    )
    .expect("wt window plan");

    assert_eq!(plan.program, "wt");
    assert_eq!(plan.args[0], "-d");
    assert_eq!(plan.args[1], r"C:\Users\Lucky\My Project");
    assert_eq!(&plan.args[2..5], ["powershell", "-NoExit", "-Command"]);
    let script = &plan.args[5];
    assert_eq!(
        script,
        r"& 'C:\Users\Lucky\cargo bin\tinydiff.exe' 'run' '--' 'C:\Users\Lucky\AppData\Roaming\npm\opencode.cmd' '--resume'"
    );
    // No action separator: Windows Terminal would split the `-Command` payload
    // and try to execute the trailing fragment.
    assert!(!script.contains(';'), "{script}");
    assert!(!script.contains("--here"), "{script}");
    // No recursion: the new window re-enters through `run --`, never the
    // `tinydiff <agent>` shorthand.
    assert!(!script.contains("'opencode'"));
}

#[cfg(windows)]
#[test]
fn windows_falls_back_to_a_new_console_without_wt() {
    let plan = launcher::agent_window_plan_with(
        TerminalKind::Unsupported,
        Path::new(r"C:\repo"),
        Path::new(r"C:\bin\tinydiff.exe"),
        "codex.cmd",
        &[],
        &|name| name == "powershell",
    )
    .expect("console fallback");
    assert_eq!(plan.program, "cmd.exe");
    assert_eq!(plan.args[..3], ["/c", "start", "tinydiff"]);
    assert_eq!(plan.args[3], "powershell");
}

#[test]
fn env_lookup_matches_platform_case_rules() {
    let env = EnvSnapshot::from_pairs(&[("Path", "/bin")]);
    if cfg!(windows) {
        assert_eq!(env.get("PATH"), Some("/bin"));
        assert_eq!(env.get("pAtH"), Some("/bin"));
    } else {
        assert_eq!(env.get("PATH"), None);
        assert_eq!(env.get("Path"), Some("/bin"));
    }
}

#[cfg(windows)]
#[test]
fn windows_path_case_still_resolves_cmd_shim_and_window() {
    let dir = temp_dir("path-case");
    let wt = dir.join("wt.exe");
    let powershell = dir.join("powershell.exe");
    let opencode = dir.join("opencode.cmd");
    for file in [&wt, &powershell, &opencode] {
        std::fs::write(file, b"").expect("stub program");
    }

    let path = dir.to_string_lossy().into_owned();
    // PowerShell 5.1 normally exposes the key as `Path`, not `PATH`.
    let env = EnvSnapshot::from_pairs(&[("Path", &path)]);

    let program = tinydiff::agents::program_for("opencode", &env).expect("opencode program");
    assert_eq!(program, opencode.to_string_lossy(), "resolved npm shim");

    let plan = launcher::agent_window_plan_with(
        TerminalKind::WindowsTerminal { wsl: false },
        Path::new(r"C:\repo"),
        Path::new(r"C:\bin\tinydiff.exe"),
        &program,
        &[],
        &|name| tinydiff::agents::find_program(name, env.get("PATH")).is_some(),
    )
    .expect("wt window plan");
    assert_eq!(plan.program, "wt");
    let _ = std::fs::remove_dir_all(&dir);
}

#[cfg(windows)]
#[test]
fn windows_split_targets_the_current_window() {
    let plan = launcher::split_plan(
        TerminalKind::WindowsTerminal { wsl: false },
        Path::new(r"C:\repo"),
        Path::new(r"C:\bin\tinydiff.exe"),
        "pane-shared",
        Some("opencode"),
    )
    .expect("wt split");
    assert_eq!(plan.args[..2], ["-w", "0"]);

    let wsl = launcher::split_plan(
        TerminalKind::WindowsTerminal { wsl: true },
        Path::new(r"C:\repo"),
        Path::new(r"C:\bin\tinydiff.exe"),
        "pane-shared",
        Some("opencode"),
    )
    .expect("wsl wt split");
    assert_eq!(wsl.args[..2], ["/c", "wt.exe"]);
    assert_eq!(wsl.args[2..4], ["-w", "0"]);
}

#[test]
fn window_env_gives_each_windows_terminal_its_own_session_key() {
    let env = EnvSnapshot::from_pairs(&[(WT_WINDOW_ENV, "tinydiff-abc")]);
    assert_eq!(session::detect_window_key(&env), "wt-tinydiff-abc");

    let plain = EnvSnapshot::from_pairs(&[("WT_SESSION", "guid")]);
    assert_eq!(session::detect_window_key(&plain), "wt");
}

#[cfg(unix)]
#[test]
fn unix_opens_a_new_window_per_terminal() {
    let cwd = Path::new("/Users/lucky/My Project");
    let exe = Path::new("/usr/local/bin/tinydiff");

    let tmux =
        launcher::agent_window_plan_with(TerminalKind::Tmux, cwd, exe, "opencode", &[], &|name| {
            name == "tmux"
        })
        .expect("tmux window");
    assert_eq!(tmux.program, "tmux");
    assert_eq!(tmux.args[0], "new-window");
    assert_eq!(tmux.args[1], "-c");
    assert_eq!(tmux.args[2], "/Users/lucky/My Project");
    let joint = tmux.args.last().expect("command");
    assert!(joint.contains("'--here'"), "{joint}");
    assert!(joint.contains("'opencode'"), "{joint}");

    let wez =
        launcher::agent_window_plan_with(TerminalKind::WezTerm, cwd, exe, "claude", &[], &|_| true)
            .expect("wezterm window");
    assert_eq!(wez.program, "wezterm");
    assert_eq!(wez.args[..2], ["start", "--cwd"]);
    assert!(wez.args.contains(&"claude".to_string()), "{:?}", wez.args);

    let kitty =
        launcher::agent_window_plan_with(TerminalKind::Kitty, cwd, exe, "codex", &[], &|_| true)
            .expect("kitty window");
    assert_eq!(kitty.program, "kitty");
    assert_eq!(kitty.args[0], "--directory");
    assert_eq!(kitty.args[1], "/Users/lucky/My Project");

    let iterm =
        launcher::agent_window_plan_with(TerminalKind::ITerm2, cwd, exe, "gemini", &[], &|name| {
            name == "osascript"
        })
        .expect("iterm window");
    assert_eq!(iterm.program, "osascript");
    let script = iterm.args.join(" ");
    assert!(script.contains("create window with default profile command"));

    // A terminal with no window API reports `None` so the caller splits here.
    assert!(launcher::agent_window_plan_with(
        TerminalKind::Unsupported,
        cwd,
        exe,
        "claude",
        &[],
        &|_| true
    )
    .is_none());
    assert!(launcher::agent_window_plan_with(
        TerminalKind::ITerm2,
        cwd,
        exe,
        "claude",
        &[],
        &|_| false
    )
    .is_none());
}
