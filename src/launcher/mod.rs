//! Terminal/multiplexer detection and detached split spawning.
//!
//! Every child process is started with `Stdio::null()` on all three
//! descriptors and without waiting, so an agent hook never blocks on an
//! inherited pipe. Terminals without a programmatic split API are a no-op.
//!
//! The spawn always passes `--window-key <KEY>` explicitly: a new pane gets a
//! different `WT_SESSION`, `TMUX_PANE` or `KITTY_WINDOW_ID`, so it must not
//! derive its own key or it would read a different lockfile and `focus.json`.

use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::session::{EnvSnapshot, WT_WINDOW_ENV};

mod detect;
mod kitty;
mod shim;
mod tmux;
mod wezterm;
mod windows;
mod zellij;

pub use detect::{detect, launch_dir, TerminalKind, REPO_ENV};
pub use kitty::check_kitty_remote;
pub use shim::{install_git_shim, PathShim};
pub use tmux::parse_tmux_target_pane;
pub use wezterm::{parse_wezterm_direction_pane, parse_wezterm_list_pane};
pub use windows::powershell_command;

use shim::{sh_join, shell_quote};

/// Fully resolved invocation for one split command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitPlan {
    pub terminal: TerminalKind,
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

/// Outcome of an auto-open attempt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LaunchOutcome {
    pub terminal: TerminalKind,
    pub spawned: bool,
    pub error: Option<String>,
}

fn window_args(window_key: &str) -> [String; 2] {
    ["--window-key".to_string(), window_key.to_string()]
}

/// `--window-key <KEY>` plus the pairing `--agent <id>`.
///
/// The paired agent travels with the split so the rail resolves that agent's
/// theme on the first frame instead of waiting for a `focus.json` update.
fn rail_args(window_key: &str, agent: Option<&str>) -> Vec<String> {
    let mut args = window_args(window_key).to_vec();
    if let Some(agent) = agent {
        args.push("--agent".to_string());
        args.push(agent.to_string());
    }
    args
}

/// Build the split command for `terminal`; `None` when there is no API.
pub fn split_plan(
    terminal: TerminalKind,
    repo: &Path,
    exe: &Path,
    window_key: &str,
    agent: Option<&str>,
) -> Option<SplitPlan> {
    split_plan_with_window_id(terminal, repo, exe, window_key, agent, None)
}

/// Same as [`split_plan`], but targets an explicit Windows Terminal window id.
pub fn split_plan_with_window_id(
    terminal: TerminalKind,
    repo: &Path,
    exe: &Path,
    window_key: &str,
    agent: Option<&str>,
    window_id: Option<&str>,
) -> Option<SplitPlan> {
    let bin = exe.to_string_lossy().into_owned();
    let cwd = repo.to_string_lossy().into_owned();
    let key = shell_quote(window_key);
    let wt_window = window_id.unwrap_or("0");

    let (program, args): (String, Vec<String>) = match terminal {
        TerminalKind::Tmux => tmux::split_args(&bin, &cwd, window_key, agent),
        TerminalKind::WindowsTerminal { wsl } => {
            windows::split_args(wsl, wt_window, &bin, &cwd, rail_args(window_key, agent))
        }
        TerminalKind::WezTerm => wezterm::split_args(&bin, &cwd, rail_args(window_key, agent)),
        TerminalKind::Zellij => zellij::split_args(&bin, rail_args(window_key, agent)),
        TerminalKind::Kitty => kitty::split_args(&bin, rail_args(window_key, agent)),
        TerminalKind::ITerm2 => {
            let agent_flag = agent
                .map(|id| format!(" --agent {}", shell_quote(id)))
                .unwrap_or_default();
            let launch_cmd = format!(
                "cd {} && {} --follow --window-key {}{}",
                shell_quote(&cwd),
                shell_quote(&bin),
                key,
                agent_flag
            );
            let escaped = launch_cmd.replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                "tell application \"iTerm2\"\n\
                   tell current session of current window\n\
                     set orig to it\n\
                     split vertically with default profile command \"{escaped}\"\n\
                     select orig\n\
                   end tell\n\
                 end tell"
            );
            ("osascript".to_string(), vec!["-e".to_string(), script])
        }
        TerminalKind::VsCode
        | TerminalKind::Ghostty
        | TerminalKind::AppleTerminal
        | TerminalKind::Alacritty
        | TerminalKind::Unsupported => return None,
    };

    Some(SplitPlan {
        terminal,
        program,
        args,
        cwd: repo.to_path_buf(),
    })
}

/// Spawn a split without inheriting any descriptor and without waiting.
pub fn spawn(plan: &SplitPlan) -> io::Result<()> {
    let mut command = Command::new(&plan.program);
    command
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }

    command.spawn()?;
    Ok(())
}

/// Detect the terminal and open a rail split for `repo`.
pub fn launch(env: &EnvSnapshot, repo: &Path, window_key: &str) -> LaunchOutcome {
    launch_paired(env, repo, window_key, None)
}

/// Open a rail split already paired with `agent`.
pub fn launch_paired(
    env: &EnvSnapshot,
    repo: &Path,
    window_key: &str,
    agent: Option<&str>,
) -> LaunchOutcome {
    let terminal = detect(env);
    let Ok(exe) = std::env::current_exe() else {
        return LaunchOutcome {
            terminal,
            spawned: false,
            error: Some("cannot resolve the tinydiff executable".to_string()),
        };
    };
    let wt_window = if matches!(terminal, TerminalKind::WindowsTerminal { .. }) {
        env.get(WT_WINDOW_ENV).filter(|id| !id.is_empty())
    } else {
        None
    };
    let Some(plan) = split_plan_with_window_id(terminal, repo, &exe, window_key, agent, wt_window)
    else {
        return LaunchOutcome {
            terminal,
            spawned: false,
            error: None,
        };
    };
    if terminal == TerminalKind::Kitty {
        if let Err(reason) = check_kitty_remote() {
            return LaunchOutcome {
                terminal,
                spawned: false,
                error: Some(reason),
            };
        }
    }
    match spawn(&plan) {
        Ok(()) => LaunchOutcome {
            terminal,
            spawned: true,
            error: None,
        },
        Err(error) => LaunchOutcome {
            terminal,
            spawned: false,
            error: Some(error.to_string()),
        },
    }
}

// ---------------------------------------------------------------------------
// Split-pane resizing (`[` narrower / `]` wider)

/// A native pane-resize command, spawned with `Stdio::null()`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResizePlan {
    pub program: String,
    pub args: Vec<String>,
}

/// Outcome of a `[`/`]` resize request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PaneResize {
    /// Spawn this native command; the pane then emits `Event::Resize`.
    Spawn(ResizePlan),
    /// Windows Terminal has no pane-resize CLI: show a hint toast.
    WindowsTerminal,
    /// No native resize API on this terminal.
    Unsupported,
}

/// Native pane-resize for `[` (narrower) / `]` (wider), `step` columns.
/// Native pane-resize for `[` (narrower) / `]` (wider), `step` columns.
pub fn resize_pane(terminal: TerminalKind, wider: bool, step: u16) -> PaneResize {
    let amount = step.to_string();
    let plan = |program: &str, args: Vec<String>| {
        PaneResize::Spawn(ResizePlan {
            program: program.to_string(),
            args,
        })
    };
    match terminal {
        TerminalKind::Tmux => plan("tmux", tmux::resize_args(wider, amount)),
        TerminalKind::WezTerm => plan("wezterm", wezterm::resize_args(wider, amount)),
        TerminalKind::Zellij => plan("zellij", zellij::resize_args(wider)),
        TerminalKind::Kitty => plan("kitty", kitty::resize_args(wider)),
        TerminalKind::WindowsTerminal { .. }
        | TerminalKind::ITerm2
        | TerminalKind::VsCode
        | TerminalKind::Ghostty
        | TerminalKind::AppleTerminal
        | TerminalKind::Alacritty => {
            if matches!(terminal, TerminalKind::WindowsTerminal { .. }) {
                PaneResize::WindowsTerminal
            } else {
                PaneResize::Unsupported
            }
        }
        TerminalKind::Unsupported => PaneResize::Unsupported,
    }
}

/// Spawn a pane-resize command without inheriting descriptors, without waiting.
pub fn spawn_resize(plan: &ResizePlan) -> io::Result<()> {
    let mut command = Command::new(&plan.program);
    command
        .args(&plan.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }

    command.spawn()?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Send-to-agent dispatch (`S`)

/// One command step when dispatching review comments to an adjacent pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendCommand {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
}

/// Resolved strategy for sending review feedback toward an adjacent pane.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SendPlan {
    /// Run a sequence of pane commands (never sending Enter/CR).
    Commands(Vec<SendCommand>),
    /// Copy to the clipboard and optionally move focus toward the left pane.
    Clipboard { focus: Option<SendCommand> },
}

/// Outcome returned to the UI so it can show the right status toast.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SendOutcome {
    SentToPane,
    CopiedToClipboard,
}

/// Build the pure dispatch plan for `kind`.
///
/// Never appends `\r` or an Enter keypress: pasted prompts wait in the agent's
/// input box for human confirmation.
pub fn send_plan_for_pane(kind: &TerminalKind, target_pane: Option<&str>, text: &str) -> SendPlan {
    let payload = text.trim_end_matches(['\r', '\n']);
    match *kind {
        TerminalKind::Tmux => tmux::send_plan(target_pane, payload),
        TerminalKind::WezTerm => wezterm::send_plan(target_pane, payload),
        TerminalKind::Kitty => kitty::send_plan(payload),
        TerminalKind::Zellij => zellij::send_plan(payload),
        TerminalKind::WindowsTerminal { wsl } => windows::send_plan(wsl),
        TerminalKind::ITerm2
        | TerminalKind::VsCode
        | TerminalKind::Ghostty
        | TerminalKind::AppleTerminal
        | TerminalKind::Alacritty
        | TerminalKind::Unsupported => SendPlan::Clipboard { focus: None },
    }
}

fn run_capture(program: &str, args: &[&str]) -> Option<String> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(800);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                if !status.success() {
                    return None;
                }
                let mut out = String::new();
                if let Some(mut stdout) = child.stdout.take() {
                    let _ = std::io::Read::read_to_string(&mut stdout, &mut out);
                }
                return Some(out);
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(_) => return None,
        }
    }
}

fn spawn_command_detached(step: &SendCommand) -> io::Result<()> {
    let mut command = Command::new(&step.program);
    command
        .args(&step.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }

    command.spawn()?;
    Ok(())
}

fn run_command_step(step: &SendCommand) -> Result<(), String> {
    let has_stdin = step.stdin.is_some();
    let mut command = Command::new(&step.program);
    command
        .args(&step.args)
        .stdin(if has_stdin {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    let mut child = command
        .spawn()
        .map_err(|e| format!("failed to run `{}`: {e}", step.program))?;

    if let Some(input) = &step.stdin {
        use std::io::Write;
        if let Some(mut pipe) = child.stdin.take() {
            pipe.write_all(input.as_bytes())
                .map_err(|e| format!("failed writing stdin to `{}`: {e}", step.program))?;
            // Dropped at scope exit so the receiver sees EOF immediately.
        }
    }

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(1500);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err(format!("`{}` exited with {status}", step.program))
                };
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!("`{}` timed out", step.program));
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(format!("`{}` wait failed: {e}", step.program)),
        }
    }
}

/// Dispatch `text` toward an adjacent coding-agent pane, falling back cleanly
/// to the clipboard whenever no multiplexer paste channel is available.
pub fn send_to_agent_pane(
    kind: &TerminalKind,
    text: &str,
    env: &EnvSnapshot,
) -> Result<SendOutcome, String> {
    let target_pane = match *kind {
        TerminalKind::Tmux => match tmux::discover_tmux_pane(env) {
            Some(id) => Some(id),
            None => {
                crate::clipboard::copy(text)?;
                return Ok(SendOutcome::CopiedToClipboard);
            }
        },
        TerminalKind::WezTerm => match wezterm::discover_wezterm_pane(env) {
            Some(id) => Some(id),
            None => {
                crate::clipboard::copy(text)?;
                return Ok(SendOutcome::CopiedToClipboard);
            }
        },
        TerminalKind::Kitty => {
            if check_kitty_remote().is_err() {
                crate::clipboard::copy(text)?;
                return Ok(SendOutcome::CopiedToClipboard);
            }
            None
        }
        _ => None,
    };

    match send_plan_for_pane(kind, target_pane.as_deref(), text) {
        SendPlan::Commands(steps) => {
            for step in &steps {
                if run_command_step(step).is_err() {
                    crate::clipboard::copy(text)?;
                    return Ok(SendOutcome::CopiedToClipboard);
                }
            }
            Ok(SendOutcome::SentToPane)
        }
        SendPlan::Clipboard { focus } => {
            crate::clipboard::copy(text)?;
            if let Some(step) = focus {
                let _ = spawn_command_detached(&step);
            }
            Ok(SendOutcome::CopiedToClipboard)
        }
    }
}

// ---------------------------------------------------------------------------
// `tinydiff <agent>`: one command, one separate split window

/// `tinydiff claude --resume` parsed from raw argv (program name excluded).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentInvocation {
    pub agent: &'static str,
    pub args: Vec<String>,
    pub here: bool,
}

/// Detect the `tinydiff <agent> [args...]` shorthand in raw argv.
///
/// A token that names an existing directory is a path, not an agent, so
/// `tinydiff ./claude` and `tinydiff claude` never collide, and any token that
/// matches a subcommand (`run`, `setup`, ...) is left to clap.
pub fn parse_agent_invocation(argv: &[String]) -> Option<AgentInvocation> {
    parse_agent_invocation_in(
        argv,
        &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
    )
}

/// [`parse_agent_invocation`] with an explicit working directory, so the
/// directory-vs-agent rule is testable without touching the process cwd.
pub fn parse_agent_invocation_in(argv: &[String], cwd: &Path) -> Option<AgentInvocation> {
    let mut here = false;
    let mut index = 0;
    while index < argv.len() {
        match argv[index].as_str() {
            "--here" => {
                here = true;
                index += 1;
            }
            // `--help`, `--version`, `--theme <x>`: keep clap in charge.
            token if token.starts_with('-') => return None,
            _ => break,
        }
    }
    let token = argv.get(index)?;
    // A real directory is a path, not an agent (`tinydiff ./claude`).
    let candidate = Path::new(token);
    let resolved = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        cwd.join(candidate)
    };
    if resolved.is_dir() {
        return None;
    }
    let agent = crate::agents::resolve_alias(token)?;
    let mut args: Vec<String> = argv[index + 1..].to_vec();
    if args.first().is_some_and(|arg| arg == "--") {
        args.remove(0);
    }
    Some(AgentInvocation { agent, args, here })
}

/// A detached terminal window that runs one command line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowPlan {
    pub program: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
}

/// The command a new window runs: `tinydiff run -- <agent> [args...]`.
pub fn run_command(exe: &Path, agent_program: &str, agent_args: &[String]) -> Vec<String> {
    let mut command = vec![
        exe.to_string_lossy().into_owned(),
        "run".to_string(),
        "--".to_string(),
        agent_program.to_string(),
    ];
    command.extend(agent_args.iter().cloned());
    command
}

/// Command for terminals whose split must be requested explicitly.
pub fn here_command(exe: &Path, agent_program: &str, agent_args: &[String]) -> Vec<String> {
    let mut command = run_command(exe, agent_program, agent_args);
    command.insert(2, "--here".to_string());
    command
}

pub fn agent_window_plan_with(
    terminal: TerminalKind,
    cwd: &Path,
    exe: &Path,
    agent_program: &str,
    agent_args: &[String],
    available: &dyn Fn(&str) -> bool,
) -> Option<WindowPlan> {
    if cfg!(windows) {
        return windows::agent_window_plan(cwd, exe, agent_program, agent_args, available);
    }

    let cwd_text = cwd.to_string_lossy().into_owned();
    let inner = here_command(exe, agent_program, agent_args);
    let plan = |program: &str, args: Vec<String>| WindowPlan {
        program: program.to_string(),
        args,
        cwd: cwd.to_path_buf(),
    };

    match terminal {
        TerminalKind::Tmux => Some(plan("tmux", tmux::window_args(cwd_text, inner))),
        TerminalKind::Zellij => Some(plan("zellij", zellij::window_args(cwd_text, inner))),
        TerminalKind::WezTerm => Some(plan("wezterm", wezterm::window_args(cwd_text, inner))),
        TerminalKind::Kitty => Some(plan("kitty", kitty::window_args(cwd_text, inner))),
        TerminalKind::Ghostty => {
            let mut args = vec![format!("--working-directory={cwd_text}"), "-e".to_string()];
            args.extend(inner);
            Some(plan("ghostty", args))
        }
        TerminalKind::Alacritty => {
            let mut args = vec![
                "--working-directory".to_string(),
                cwd_text,
                "-e".to_string(),
            ];
            args.extend(inner);
            Some(plan("alacritty", args))
        }
        TerminalKind::ITerm2 => {
            let command = sh_join(&inner).replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                "tell application \"iTerm2\"\n\
                   create window with default profile command \"{command}\"\n\
                 end tell"
            );
            available("osascript").then(|| plan("osascript", vec!["-e".to_string(), script]))
        }
        TerminalKind::AppleTerminal => {
            let command = sh_join(&inner).replace('\\', "\\\\").replace('"', "\\\"");
            let script = format!(
                "tell application \"Terminal\"\n\
                   activate\n\
                   do script \"{command}\"\n\
                 end tell"
            );
            available("osascript").then(|| plan("osascript", vec!["-e".to_string(), script]))
        }
        TerminalKind::WindowsTerminal { .. } => None,
        TerminalKind::VsCode | TerminalKind::Unsupported => None,
    }
}

/// Spawn a detached window without inheriting any descriptor.
///
/// `CREATE_NEW_PROCESS_GROUP` alone prevents the child dying when the parent
/// shell exits. `wt -d <repo>` opens its own new window, so no console
/// association is needed and `DETACHED_PROCESS` is unnecessary.
pub fn spawn_window(plan: &WindowPlan) -> io::Result<()> {
    let mut command = Command::new(&plan.program);
    command
        .args(&plan.args)
        .current_dir(&plan.cwd)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NEW_PROCESS_GROUP only; the `wt` launcher handles its own window.
        command.creation_flags(0x0000_0200);
    }

    command.spawn()?;
    Ok(())
}

/// Open one separate window holding `agent` plus its rail.
pub fn spawn_agent_window(
    env: &EnvSnapshot,
    cwd: &Path,
    agent_program: &str,
    agent_args: &[String],
) -> Result<WindowPlan, String> {
    let exe = std::env::current_exe()
        .map_err(|error| format!("cannot resolve the tinydiff executable: {error}"))?;
    let terminal = detect(env);
    let path = env.get("PATH");
    let plan = agent_window_plan_with(terminal, cwd, &exe, agent_program, agent_args, &|name| {
        crate::agents::find_program(name, path).is_some()
    })
    .ok_or_else(|| format!("{} cannot open a separate window", terminal.label()))?;
    spawn_window(&plan).map_err(|error| format!("cannot open {}: {error}", plan.program))?;
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "pane-shared";

    fn plan(env_pairs: &[(&str, &str)]) -> Option<SplitPlan> {
        let env = EnvSnapshot::from_pairs(env_pairs);
        let kind = detect(&env);
        split_plan(
            kind,
            Path::new("/tmp/app"),
            Path::new("/usr/local/bin/tinydiff"),
            KEY,
            None,
        )
    }

    fn has_window_key(args: &[String]) -> bool {
        args.windows(2)
            .any(|pair| pair[0] == "--window-key" && pair[1] == KEY)
    }

    #[test]
    fn detects_supported_terminals_in_priority_order() {
        assert_eq!(
            detect(&EnvSnapshot::from_pairs(&[
                ("TMUX", "/tmp/tmux,1,0"),
                ("WT_SESSION", "x")
            ])),
            TerminalKind::Tmux
        );
        assert_eq!(
            detect(&EnvSnapshot::from_pairs(&[("WT_SESSION", "x")])),
            TerminalKind::WindowsTerminal { wsl: false }
        );
        assert_eq!(
            detect(&EnvSnapshot::from_pairs(&[
                ("WT_SESSION", "x"),
                ("WSL_DISTRO_NAME", "Ubuntu")
            ])),
            TerminalKind::WindowsTerminal { wsl: true }
        );
        assert_eq!(
            detect(&EnvSnapshot::from_pairs(&[("WEZTERM_PANE", "3")])),
            TerminalKind::WezTerm
        );
        assert_eq!(
            detect(&EnvSnapshot::from_pairs(&[("ZELLIJ_SESSION_NAME", "work")])),
            TerminalKind::Zellij
        );
        assert_eq!(
            detect(&EnvSnapshot::from_pairs(&[("KITTY_WINDOW_ID", "7")])),
            TerminalKind::Kitty
        );
        assert_eq!(detect(&EnvSnapshot::default()), TerminalKind::Unsupported);
    }

    #[test]
    fn tmux_plan_is_detached_passes_the_key_and_keeps_focus() {
        let plan = plan(&[("TMUX", "/tmp/tmux,1,0")]).expect("tmux plan");
        assert_eq!(plan.program, "tmux");
        let joined = plan.args.join(" ");
        assert!(joined.contains("split-window -h -l 38 -d"));
        assert!(joined.contains("--follow --window-key 'pane-shared'"));
    }

    #[test]
    fn shell_quoting_never_expands_metacharacters() {
        assert_eq!(shell_quote("/tmp/app"), "'/tmp/app'");
        assert_eq!(shell_quote("use $HOME"), "'use $HOME'");
        assert_eq!(shell_quote("a;b"), "'a;b'");
        assert_eq!(shell_quote("x&y"), "'x&y'");
        assert_eq!(shell_quote("$(rm -rf /)"), "'$(rm -rf /)'");
        assert_eq!(shell_quote("`id`"), "'`id`'");
        assert_eq!(shell_quote("back\\slash"), "'back\\slash'");
        assert_eq!(shell_quote("two words"), "'two words'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("new\nline"), "'new\nline'");
    }

    #[test]
    fn wt_plan_moves_focus_back_left_after_the_split() {
        for (env, program) in [
            (vec![("WT_SESSION", "x")], "wt".to_string()),
            (
                vec![("WT_SESSION", "x"), ("WSL_DISTRO_NAME", "Ubuntu")],
                "cmd.exe".to_string(),
            ),
        ] {
            let plan = plan(&env).expect("wt plan");
            assert_eq!(plan.program, program);
            assert!(
                plan.args.join(" ").contains("split-pane -V -s 0.26"),
                "{:?}",
                plan.args
            );
            assert!(has_window_key(&plan.args), "{:?}", plan.args);
            // The pane's own flags live after the positional mark, so wt never
            // sees `--follow` as one of its options.
            let mark = plan
                .args
                .iter()
                .position(|arg| arg == "--")
                .unwrap_or_else(|| panic!("no positional mark in {:?}", plan.args));
            assert_eq!(plan.args[mark + 1], "/usr/local/bin/tinydiff");
            let separator = plan
                .args
                .iter()
                .position(|arg| arg == ";")
                .unwrap_or_else(|| panic!("no command separator in {:?}", plan.args));
            assert!(mark < separator, "the mark must precede the separator");
            assert_eq!(
                plan.args[mark + 1..separator].join(" "),
                "/usr/local/bin/tinydiff --follow --window-key pane-shared",
                "everything after the mark belongs to the pane's own commandline"
            );
            assert_eq!(
                plan.args[plan.args.len() - 3..].join(" "),
                "; move-focus left",
                "{:?}",
                plan.args
            );
        }
    }

    #[test]
    fn every_split_passes_the_exact_window_key() {
        for env in [
            vec![("WEZTERM_PANE", "1")],
            vec![("ZELLIJ", "1")],
            vec![("KITTY_WINDOW_ID", "1")],
        ] {
            let plan = plan(&env).expect("split plan");
            assert!(has_window_key(&plan.args), "{:?}", plan.args);
            assert!(plan.args.iter().any(|arg| arg == "--follow"));
        }
    }

    #[test]
    fn wezterm_zellij_and_kitty_keep_focus() {
        let wezterm = plan(&[("WEZTERM_PANE", "1")]).expect("wezterm plan");
        assert!(wezterm
            .args
            .join(" ")
            .contains("split-pane --right --percent 25"));

        let zellij = plan(&[("ZELLIJ", "1")]).expect("zellij plan");
        assert!(zellij.args.join(" ").contains("new-pane -d right"));

        let kitty = plan(&[("KITTY_WINDOW_ID", "1")]).expect("kitty plan");
        assert!(kitty.args.join(" ").contains("--keep-focus"));
    }

    #[test]
    fn plain_tty_has_no_split_plan() {
        assert!(plan(&[]).is_none());
    }

    #[test]
    fn child_processes_are_spawned_with_null_stdio() {
        // A nonexistent program must fail at spawn, not hang on pipes.
        let plan = SplitPlan {
            terminal: TerminalKind::Tmux,
            program: "tinydiff-definitely-missing".to_string(),
            args: vec!["--follow".to_string()],
            cwd: std::env::temp_dir(),
        };
        assert!(spawn(&plan).is_err());
    }

    #[test]
    fn tmux_send_plan_uses_bracketed_paste_without_enter() {
        let plan = send_plan_for_pane(&TerminalKind::Tmux, Some("%2"), "fix auth\n");
        let SendPlan::Commands(steps) = plan else {
            panic!("expected tmux commands");
        };
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].program, "tmux");
        assert_eq!(steps[0].args, vec!["load-buffer", "-"]);
        assert_eq!(steps[0].stdin.as_deref(), Some("fix auth"));
        assert_eq!(steps[1].program, "tmux");
        assert_eq!(steps[1].args, vec!["paste-buffer", "-p", "-t", "%2"]);
        assert_eq!(steps[1].stdin, None);
        assert!(!steps[0].stdin.as_deref().unwrap_or("").contains('\r'));
    }

    #[test]
    fn tmux_pane_parser_picks_inactive_sibling_pane() {
        assert_eq!(
            parse_tmux_target_pane("%0 0\n%1 1\n", Some("%1")),
            Some("%0".to_string())
        );
        assert_eq!(parse_tmux_target_pane("%1 1\n", Some("%1")), None);
        assert_eq!(
            parse_tmux_target_pane("%3 1\n%4 0\n", None),
            Some("%4".to_string())
        );
    }

    #[test]
    fn wezterm_send_plan_targets_pane_id_without_no_paste_or_enter() {
        let plan = send_plan_for_pane(&TerminalKind::WezTerm, Some("7"), "check nil\r\n");
        let SendPlan::Commands(steps) = plan else {
            panic!("expected wezterm commands");
        };
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].program, "wezterm");
        assert_eq!(steps[0].args, vec!["cli", "send-text", "--pane-id", "7"]);
        assert!(!steps[0].args.iter().any(|a| a == "--no-paste"));
        assert_eq!(steps[0].stdin.as_deref(), Some("check nil"));
    }

    #[test]
    fn wezterm_pane_parsers_handle_direction_and_json_fallback() {
        assert_eq!(parse_wezterm_direction_pane(" 12 \n"), Some("12".into()));
        assert_eq!(parse_wezterm_direction_pane("error"), None);
        let json = r#"[{"pane_id":1,"tab_id":0},{"pane_id":2,"tab_id":0}]"#;
        assert_eq!(parse_wezterm_list_pane(json, Some("2")), Some("1".into()));
    }

    #[test]
    fn kitty_send_plan_wraps_in_bracketed_paste_without_enter() {
        let plan = send_plan_for_pane(&TerminalKind::Kitty, None, "fix bug\n");
        let SendPlan::Commands(steps) = plan else {
            panic!("expected kitty commands");
        };
        assert_eq!(steps.len(), 1);
        assert_eq!(steps[0].program, "kitten");
        assert_eq!(
            steps[0].args,
            vec!["@", "send-text", "--match", "neighbor:left", "--stdin"]
        );
        assert_eq!(steps[0].stdin.as_deref(), Some("\x1b[200~fix bug\x1b[201~"));
    }

    #[test]
    fn zellij_send_plan_focuses_left_and_writes_chars_without_enter() {
        let plan = send_plan_for_pane(&TerminalKind::Zellij, None, "fix bug\n");
        let SendPlan::Commands(steps) = plan else {
            panic!("expected zellij commands");
        };
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[0].program, "zellij");
        assert_eq!(steps[0].args, vec!["action", "move-focus", "left"]);
        assert_eq!(steps[1].program, "zellij");
        assert_eq!(steps[1].args, vec!["action", "write-chars", "fix bug"]);
    }

    #[test]
    fn wt_send_plan_uses_clipboard_and_focuses_left() {
        let native = send_plan_for_pane(&TerminalKind::WindowsTerminal { wsl: false }, None, "hi");
        assert_eq!(
            native,
            SendPlan::Clipboard {
                focus: Some(SendCommand {
                    program: "wt".to_string(),
                    args: vec!["-w".into(), "0".into(), "move-focus".into(), "left".into()],
                    stdin: None,
                }),
            }
        );

        let wsl = send_plan_for_pane(&TerminalKind::WindowsTerminal { wsl: true }, None, "hi");
        assert_eq!(
            wsl,
            SendPlan::Clipboard {
                focus: Some(SendCommand {
                    program: "cmd.exe".to_string(),
                    args: vec![
                        "/c".into(),
                        "wt.exe".into(),
                        "-w".into(),
                        "0".into(),
                        "move-focus".into(),
                        "left".into()
                    ],
                    stdin: None,
                }),
            }
        );
    }
}
