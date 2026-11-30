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

/// Fixed repo directory for `tinydiff <agent>`, used when the command is run
/// from a normal terminal outside the project. Only an existing absolute
/// directory is honoured: the installers use the same variable for an
/// `owner/repo` fork override.
pub const REPO_ENV: &str = "TINYDIFF_REPO";

/// Choose the directory a shorthand launch should open.
pub fn launch_dir(env: &EnvSnapshot, current: &Path) -> PathBuf {
    env.get(REPO_ENV)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .filter(|path| path.is_absolute() && path.is_dir())
        .unwrap_or_else(|| current.to_path_buf())
}

/// Terminal or multiplexer the rail was launched from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalKind {
    Tmux,
    WindowsTerminal {
        wsl: bool,
    },
    WezTerm,
    Zellij,
    Kitty,
    ITerm2,
    VsCode,
    Ghostty,
    AppleTerminal,
    Alacritty,
    /// Plain TTYs: focus IPC still works for a manual split.
    Unsupported,
}

impl TerminalKind {
    pub fn label(self) -> &'static str {
        match self {
            TerminalKind::Tmux => "tmux",
            TerminalKind::WindowsTerminal { wsl: false } => "Windows Terminal",
            TerminalKind::WindowsTerminal { wsl: true } => "Windows Terminal (WSL)",
            TerminalKind::WezTerm => "WezTerm",
            TerminalKind::Zellij => "Zellij",
            TerminalKind::Kitty => "Kitty",
            TerminalKind::ITerm2 => "iTerm2",
            TerminalKind::VsCode => "VS Code / Cursor",
            TerminalKind::Ghostty => "Ghostty",
            TerminalKind::AppleTerminal => "Apple Terminal",
            TerminalKind::Alacritty => "Alacritty",
            TerminalKind::Unsupported => "plain TTY",
        }
    }

    pub fn supports_split(self) -> bool {
        matches!(
            self,
            TerminalKind::Tmux
                | TerminalKind::WindowsTerminal { .. }
                | TerminalKind::WezTerm
                | TerminalKind::Zellij
                | TerminalKind::Kitty
                | TerminalKind::ITerm2
        )
    }

    pub fn manual_hint(self) -> &'static str {
        match self {
            TerminalKind::VsCode => {
                "split the integrated terminal (`Ctrl+Shift+5` / `Cmd+\\`) and run `tinydiff --follow`"
            }
            TerminalKind::Ghostty => {
                "open a right split (`Cmd+D` / `Ctrl+Shift+O`) and run `tinydiff --follow`"
            }
            TerminalKind::AppleTerminal => {
                "open a side window/tab and run `tinydiff --follow`"
            }
            TerminalKind::Alacritty => {
                "open a second Alacritty window (or run inside tmux/zellij) with `tinydiff --follow`"
            }
            _ => "open a side pane and run `tinydiff --follow`",
        }
    }
}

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

pub fn detect(env: &EnvSnapshot) -> TerminalKind {
    if env.get("TMUX").is_some_and(|value| !value.is_empty()) {
        return TerminalKind::Tmux;
    }
    if env.get("WT_SESSION").is_some_and(|value| !value.is_empty()) {
        return TerminalKind::WindowsTerminal {
            wsl: env.get("WSL_DISTRO_NAME").is_some(),
        };
    }
    if env.get("WEZTERM_PANE").is_some() || env.get("WEZTERM_UNIX_SOCKET").is_some() {
        return TerminalKind::WezTerm;
    }
    if env.get("ZELLIJ").is_some() || env.get("ZELLIJ_SESSION_NAME").is_some() {
        return TerminalKind::Zellij;
    }
    if env.get("KITTY_WINDOW_ID").is_some() {
        return TerminalKind::Kitty;
    }
    let term_program = env.get("TERM_PROGRAM").unwrap_or_default();
    if term_program == "iTerm.app" || env.get("ITERM_SESSION_ID").is_some_and(|v| !v.is_empty()) {
        return TerminalKind::ITerm2;
    }
    if term_program == "vscode" {
        return TerminalKind::VsCode;
    }
    if term_program == "ghostty"
        || env
            .get("GHOSTTY_RESOURCES_DIR")
            .is_some_and(|v| !v.is_empty())
    {
        return TerminalKind::Ghostty;
    }
    if term_program == "Apple_Terminal" {
        return TerminalKind::AppleTerminal;
    }
    if env.get("ALACRITTY_SOCKET").is_some_and(|v| !v.is_empty())
        || env.get("TERM").is_some_and(|v| v == "alacritty")
    {
        return TerminalKind::Alacritty;
    }
    TerminalKind::Unsupported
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
    let wt_window = window_id.unwrap_or("0").to_string();

    let (program, args): (String, Vec<String>) = match terminal {
        TerminalKind::Tmux => {
            let agent_flag = agent
                .map(|id| format!(" --agent {}", shell_quote(id)))
                .unwrap_or_default();
            (
                "tmux".to_string(),
                vec![
                    "split-window".to_string(),
                    "-h".to_string(),
                    "-l".to_string(),
                    "38".to_string(),
                    "-d".to_string(),
                    "-c".to_string(),
                    cwd.clone(),
                    format!(
                        "{} --follow --window-key {}{}",
                        shell_quote(&bin),
                        key,
                        agent_flag
                    ),
                ],
            )
        }
        TerminalKind::WindowsTerminal { wsl: false } => {
            let mut args = vec![
                "-w".to_string(),
                wt_window.clone(),
                "split-pane".to_string(),
                "-V".to_string(),
                "-s".to_string(),
                "0.26".to_string(),
                "-d".to_string(),
                cwd.clone(),
                // `--` is wt's positional mark: it ends wt's own option parsing,
                // so `--follow` and `--window-key` reach tinydiff instead of
                // being rejected as unknown wt options.
                "--".to_string(),
                bin.clone(),
                "--follow".to_string(),
            ];
            args.extend(rail_args(window_key, agent));
            // Keep the user in the coding pane instead of the new rail.
            args.extend([
                ";".to_string(),
                "move-focus".to_string(),
                "left".to_string(),
            ]);
            ("wt".to_string(), args)
        }
        TerminalKind::WindowsTerminal { wsl: true } => {
            let mut args = vec![
                "/c".to_string(),
                "wt.exe".to_string(),
                "-w".to_string(),
                wt_window.clone(),
                "split-pane".to_string(),
                "-V".to_string(),
                "-s".to_string(),
                "0.26".to_string(),
                "-d".to_string(),
                cwd.clone(),
                "--".to_string(),
                bin.clone(),
                "--follow".to_string(),
            ];
            args.extend(rail_args(window_key, agent));
            args.extend([
                ";".to_string(),
                "move-focus".to_string(),
                "left".to_string(),
            ]);
            ("cmd.exe".to_string(), args)
        }
        TerminalKind::WezTerm => {
            let mut args = vec![
                "cli".to_string(),
                "split-pane".to_string(),
                "--right".to_string(),
                "--percent".to_string(),
                "25".to_string(),
                "--cwd".to_string(),
                cwd.clone(),
                "--".to_string(),
                bin.clone(),
                "--follow".to_string(),
            ];
            args.extend(rail_args(window_key, agent));
            ("wezterm".to_string(), args)
        }
        TerminalKind::Zellij => {
            let mut args = vec![
                "action".to_string(),
                "new-pane".to_string(),
                "-d".to_string(),
                "right".to_string(),
                "--name".to_string(),
                "tinydiff".to_string(),
                "--".to_string(),
                bin.clone(),
                "--follow".to_string(),
            ];
            args.extend(rail_args(window_key, agent));
            ("zellij".to_string(), args)
        }
        TerminalKind::Kitty => {
            let mut args = vec![
                "@".to_string(),
                "launch".to_string(),
                "--location=vsplit".to_string(),
                "--bias=25".to_string(),
                "--keep-focus".to_string(),
                bin.clone(),
                "--follow".to_string(),
            ];
            args.extend(rail_args(window_key, agent));
            ("kitten".to_string(), args)
        }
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

/// Check whether Kitty remote control (`kitten @ ls`) is reachable.
pub fn check_kitty_remote() -> Result<(), String> {
    let mut child = Command::new("kitten")
        .args(["@", "ls"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("cannot run `kitten`: {e}"))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(250);
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                return if status.success() {
                    Ok(())
                } else {
                    Err("kitty remote control is off (`allow_remote_control`)".to_string())
                };
            }
            Ok(None) => {
                if std::time::Instant::now() >= deadline {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("timed out querying kitty remote control".to_string());
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            Err(e) => return Err(format!("kitty remote control check failed: {e}")),
        }
    }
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
pub fn resize_pane(terminal: TerminalKind, wider: bool, step: u16) -> PaneResize {
    let amount = step.to_string();
    let plan = |program: &str, args: Vec<String>| {
        PaneResize::Spawn(ResizePlan {
            program: program.to_string(),
            args,
        })
    };
    match terminal {
        TerminalKind::Tmux => plan(
            "tmux",
            vec![
                "resize-pane".to_string(),
                // Right-side rail: `-L` shrinks it, `-R` grows it.
                if wider { "-R" } else { "-L" }.to_string(),
                amount,
            ],
        ),
        TerminalKind::WezTerm => plan(
            "wezterm",
            vec![
                "cli".to_string(),
                "adjust-pane-size".to_string(),
                if wider { "Right" } else { "Left" }.to_string(),
                amount,
            ],
        ),
        TerminalKind::Zellij => plan(
            "zellij",
            vec![
                "action".to_string(),
                "resize".to_string(),
                if wider { "increase" } else { "decrease" }.to_string(),
            ],
        ),
        TerminalKind::Kitty => plan(
            "kitty",
            vec![
                "@".to_string(),
                "action".to_string(),
                "resize_window".to_string(),
                if wider { "wider" } else { "narrower" }.to_string(),
            ],
        ),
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
        TerminalKind::Tmux => {
            let target = target_pane.unwrap_or("{left-of}").to_string();
            SendPlan::Commands(vec![
                SendCommand {
                    program: "tmux".to_string(),
                    args: vec!["load-buffer".to_string(), "-".to_string()],
                    stdin: Some(payload.to_string()),
                },
                SendCommand {
                    program: "tmux".to_string(),
                    args: vec![
                        "paste-buffer".to_string(),
                        "-p".to_string(),
                        "-t".to_string(),
                        target,
                    ],
                    stdin: None,
                },
            ])
        }
        TerminalKind::WezTerm => {
            let Some(target) = target_pane.filter(|p| !p.is_empty()) else {
                return SendPlan::Clipboard { focus: None };
            };
            SendPlan::Commands(vec![SendCommand {
                program: "wezterm".to_string(),
                args: vec![
                    "cli".to_string(),
                    "send-text".to_string(),
                    "--pane-id".to_string(),
                    target.to_string(),
                ],
                stdin: Some(payload.to_string()),
            }])
        }
        TerminalKind::Kitty => SendPlan::Commands(vec![SendCommand {
            program: "kitten".to_string(),
            args: vec![
                "@".to_string(),
                "send-text".to_string(),
                "--match".to_string(),
                "neighbor:left".to_string(),
                "--stdin".to_string(),
            ],
            stdin: Some(format!("\x1b[200~{payload}\x1b[201~")),
        }]),
        TerminalKind::Zellij => SendPlan::Commands(vec![
            SendCommand {
                program: "zellij".to_string(),
                args: vec![
                    "action".to_string(),
                    "move-focus".to_string(),
                    "left".to_string(),
                ],
                stdin: None,
            },
            SendCommand {
                program: "zellij".to_string(),
                args: vec![
                    "action".to_string(),
                    "write-chars".to_string(),
                    payload.to_string(),
                ],
                stdin: None,
            },
        ]),
        TerminalKind::WindowsTerminal { wsl: false } => SendPlan::Clipboard {
            focus: Some(SendCommand {
                program: "wt".to_string(),
                args: vec![
                    "-w".to_string(),
                    "0".to_string(),
                    "move-focus".to_string(),
                    "left".to_string(),
                ],
                stdin: None,
            }),
        },
        TerminalKind::WindowsTerminal { wsl: true } => SendPlan::Clipboard {
            focus: Some(SendCommand {
                program: "cmd.exe".to_string(),
                args: vec![
                    "/c".to_string(),
                    "wt.exe".to_string(),
                    "-w".to_string(),
                    "0".to_string(),
                    "move-focus".to_string(),
                    "left".to_string(),
                ],
                stdin: None,
            }),
        },
        TerminalKind::ITerm2
        | TerminalKind::VsCode
        | TerminalKind::Ghostty
        | TerminalKind::AppleTerminal
        | TerminalKind::Alacritty
        | TerminalKind::Unsupported => SendPlan::Clipboard { focus: None },
    }
}

/// Pick the sibling tmux pane from `tmux list-panes -F "#{pane_id} #{pane_active}"`.
pub fn parse_tmux_target_pane(stdout: &str, own_pane: Option<&str>) -> Option<String> {
    let panes: Vec<(&str, bool)> = stdout
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let id = parts.next()?;
            let active = parts.next() == Some("1");
            Some((id, active))
        })
        .collect();

    if let Some(own) = own_pane.filter(|p| !p.is_empty()) {
        panes
            .iter()
            .find(|(id, active)| *id != own && !*active)
            .or_else(|| panes.iter().find(|(id, _)| *id != own))
            .map(|(id, _)| (*id).to_string())
    } else if panes.len() > 1 {
        panes
            .iter()
            .find(|(_, active)| !*active)
            .or_else(|| panes.first())
            .map(|(id, _)| (*id).to_string())
    } else {
        None
    }
}

/// Parse `wezterm cli get-pane-direction left` output into a pane id.
pub fn parse_wezterm_direction_pane(stdout: &str) -> Option<String> {
    let trimmed = stdout.trim();
    if !trimmed.is_empty() && trimmed.chars().all(|ch| ch.is_ascii_digit()) {
        Some(trimmed.to_string())
    } else {
        None
    }
}

/// Pick a sibling WezTerm pane from `wezterm cli list --format json`.
pub fn parse_wezterm_list_pane(json: &str, own_pane: Option<&str>) -> Option<String> {
    let items: serde_json::Value = serde_json::from_str(json).ok()?;
    let array = items.as_array()?;
    let own_num = own_pane.and_then(|s| s.trim().parse::<u64>().ok());

    let own_tab = own_num.and_then(|own| {
        array.iter().find_map(|entry| {
            if entry.get("pane_id")?.as_u64()? == own {
                entry.get("tab_id").and_then(|v| v.as_u64())
            } else {
                None
            }
        })
    });

    if let Some(tab) = own_tab {
        if let Some(same_tab) = array.iter().find_map(|entry| {
            let id = entry.get("pane_id")?.as_u64()?;
            let entry_tab = entry.get("tab_id")?.as_u64()?;
            (entry_tab == tab && Some(id) != own_num).then(|| id.to_string())
        }) {
            return Some(same_tab);
        }
    }

    array.iter().find_map(|entry| {
        let id = entry.get("pane_id")?.as_u64()?;
        (Some(id) != own_num).then(|| id.to_string())
    })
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

fn discover_tmux_pane(env: &EnvSnapshot) -> Option<String> {
    let own = env.get("TMUX_PANE");
    if let Some(left) = run_capture(
        "tmux",
        &["display-message", "-p", "-t", "{left-of}", "#{pane_id}"],
    ) {
        let trimmed = left.trim();
        if !trimmed.is_empty() && Some(trimmed) != own {
            return Some(trimmed.to_string());
        }
    }
    let list = run_capture("tmux", &["list-panes", "-F", "#{pane_id} #{pane_active}"])?;
    parse_tmux_target_pane(&list, own)
}

fn discover_wezterm_pane(env: &EnvSnapshot) -> Option<String> {
    if let Some(out) = run_capture("wezterm", &["cli", "get-pane-direction", "left"]) {
        if let Some(id) = parse_wezterm_direction_pane(&out) {
            return Some(id);
        }
    }
    let json = run_capture("wezterm", &["cli", "list", "--format", "json"])?;
    let own = env.get("WEZTERM_PANE");
    parse_wezterm_list_pane(&json, own)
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
        TerminalKind::Tmux => match discover_tmux_pane(env) {
            Some(id) => Some(id),
            None => {
                crate::clipboard::copy(text)?;
                return Ok(SendOutcome::CopiedToClipboard);
            }
        },
        TerminalKind::WezTerm => match discover_wezterm_pane(env) {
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
// `tinydiff run -- <agent>` PATH git shim

/// A temporary directory holding a `git` wrapper prepended to the child PATH.
/// Dropping it removes the directory, so an agent never inherits stale shims.
#[derive(Debug)]
pub struct PathShim {
    dir: PathBuf,
}

impl PathShim {
    /// PATH value with the shim directory first.
    pub fn prefixed_path(&self, current: Option<&std::ffi::OsStr>) -> std::ffi::OsString {
        let mut paths = vec![self.dir.clone()];
        if let Some(current) = current {
            paths.extend(std::env::split_paths(current));
        }
        std::env::join_paths(paths).unwrap_or_else(|_| current.unwrap_or_default().to_os_string())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Apply the shim to a child command.
    pub fn apply(&self, command: &mut Command) {
        let current = std::env::var_os("PATH").or_else(|| std::env::var_os("Path"));
        command.env("PATH", self.prefixed_path(current.as_deref()));
    }
}

impl Drop for PathShim {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn real_git_path() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH").or_else(|| std::env::var_os("Path"))?;
    let names: &[&str] = if cfg!(windows) {
        &["git.exe", "git.cmd", "git.bat"]
    } else {
        &["git"]
    };
    std::env::split_paths(&path_var).find_map(|dir| {
        names
            .iter()
            .map(|name| dir.join(name))
            .find(|candidate| candidate.is_file())
    })
}

/// Single-quote a value for a POSIX shell: nothing inside expands.
fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

/// Install a temp `git` shim for `tinydiff run -- <agent>`.
///
/// The shim asks `tinydiff guard push` about the invocation while Push Lock is
/// ON, then delegates to the real git with its own directory removed from PATH
/// to prevent recursion. Returns `None` when no real git is on PATH.
#[cfg(unix)]
pub fn install_git_shim(binary: &Path) -> Option<PathShim> {
    let real = real_git_path()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("tinydiff-shim-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    // `-- "$@"` keeps one argument per array entry, so `git -C "my dir" push`
    // reaches the guard as a `-C` with the value `my dir` instead of a
    // flattened string the guard would misread as `-C my dir`.
    let script = format!(
        "#!/bin/sh\n# tinydiff-managed git shim\n\
         if {binary} guard push --agent shim -- \"$@\" >/dev/null 2>&1; then :; else\n\
           {binary} guard push --agent shim -- \"$@\" >&2\n\
           exit 1\n\
         fi\n\
         shim_dir=$(CDPATH= cd -- \"$(dirname -- \"$0\")\" && pwd)\n\
         PATH=$(printf '%s' \"$PATH\" | tr ':' '\\n' | grep -v -F -x \"$shim_dir\" | paste -sd ':' -)\n\
         export PATH\n\
         exec {real} \"$@\"\n",
        binary = shell_quote(&binary.to_string_lossy()),
        real = shell_quote(&real.to_string_lossy()),
    );
    let path = dir.join("git");
    std::fs::write(&path, script).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).ok()?;
    }
    Some(PathShim { dir })
}

/// Install a temp `git.cmd` shim for `tinydiff run -- <agent>` on Windows.
#[cfg(windows)]
pub fn install_git_shim(binary: &Path) -> Option<PathShim> {
    let real = real_git_path()?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("tinydiff-shim-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&dir).ok()?;
    let dir_text = dir.to_string_lossy().into_owned();
    // `%*` is the raw tail of the command line, so quotes the caller wrote
    // survive (`-C "my dir"`); wrapping it in `--command "git %*"` would
    // flatten them and let a path with spaces slip through.
    let script = format!(
        "@echo off\r\n\
         rem tinydiff-managed git shim\r\n\
         \"{bin}\" guard push --agent shim -- %* >nul 2>&1\r\n\
         if errorlevel 2 (\r\n\
           \"{bin}\" guard push --agent shim -- %* 1>&2\r\n\
           exit /b 1\r\n\
         )\r\n\
         set \"PATH=%PATH:{dir};=%\"\r\n\
         \"{real}\" %*\r\n",
        bin = binary.display(),
        dir = dir_text,
        real = real.display(),
    );
    std::fs::write(dir.join("git.cmd"), script).ok()?;
    std::fs::write(dir.join("git.bat"), "@echo off\r\n\"%~dp0git.cmd\" %*\r\n").ok()?;
    Some(PathShim { dir })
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

fn ps_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// PowerShell `-Command` payload for the inner command line.
///
/// `&` is required so a quoted executable path is invoked instead of being
/// echoed as a string (this survives paths containing spaces). A newline
/// separates statements: Windows Terminal parses `;` as an action separator
/// even inside the quoted `-Command` payload, which turns the rest of the
/// script into a bogus executable launch.
pub fn powershell_command(
    exe: &Path,
    agent_program: &str,
    agent_args: &[String],
    window_id: Option<&str>,
) -> String {
    let mut parts = run_command(exe, agent_program, agent_args).into_iter();
    let exe_part = parts.next().unwrap_or_default();
    let rest: Vec<String> = parts.map(|part| ps_quote(&part)).collect();
    let mut command = format!("& {}", ps_quote(&exe_part));
    if !rest.is_empty() {
        command.push(' ');
        command.push_str(&rest.join(" "));
    }
    match window_id {
        Some(id) => format!("$env:{WT_WINDOW_ENV}={}\n{command}", ps_quote(id)),
        None => command,
    }
}

fn sh_join(parts: &[String]) -> String {
    parts
        .iter()
        .map(|part| shell_quote(part))
        .collect::<Vec<_>>()
        .join(" ")
}

/// New window running the paired agent plus its rail, or `None` when this
/// terminal has no way to open one.
///
/// Windows opens a plain new Windows Terminal window and runs `tinydiff run --
/// <agent>` inside it. The wrapped agent then splits that same window from
/// within, exactly like the manual command:
///
/// `wt -d <repo> powershell -NoExit -Command "tinydiff run -- <agent>"`
pub fn agent_window_plan_with(
    terminal: TerminalKind,
    cwd: &Path,
    exe: &Path,
    agent_program: &str,
    agent_args: &[String],
    available: &dyn Fn(&str) -> bool,
) -> Option<WindowPlan> {
    let cwd_text = cwd.to_string_lossy().into_owned();
    let inner = here_command(exe, agent_program, agent_args);

    if cfg!(windows) {
        if available("wt") {
            let script = powershell_command(exe, agent_program, agent_args, None);
            return Some(WindowPlan {
                program: "wt".to_string(),
                args: vec![
                    "-d".to_string(),
                    cwd_text,
                    "powershell".to_string(),
                    "-NoExit".to_string(),
                    "-Command".to_string(),
                    script,
                ],
                cwd: cwd.to_path_buf(),
            });
        }
        if available("powershell") {
            let script = powershell_command(exe, agent_program, agent_args, None);
            return Some(WindowPlan {
                program: "cmd.exe".to_string(),
                args: vec![
                    "/c".to_string(),
                    "start".to_string(),
                    "tinydiff".to_string(),
                    "powershell".to_string(),
                    "-NoExit".to_string(),
                    "-Command".to_string(),
                    script,
                ],
                cwd: cwd.to_path_buf(),
            });
        }
        return None;
    }

    let plan = |program: &str, args: Vec<String>| WindowPlan {
        program: program.to_string(),
        args,
        cwd: cwd.to_path_buf(),
    };

    match terminal {
        TerminalKind::Tmux => Some(plan(
            "tmux",
            vec![
                "new-window".to_string(),
                "-c".to_string(),
                cwd_text,
                "-n".to_string(),
                "tinydiff".to_string(),
                sh_join(&inner),
            ],
        )),
        TerminalKind::Zellij => {
            let mut args = vec![
                "action".to_string(),
                "new-tab".to_string(),
                "--cwd".to_string(),
                cwd_text,
                "--".to_string(),
            ];
            args.extend(inner);
            Some(plan("zellij", args))
        }
        TerminalKind::WezTerm => {
            let mut args = vec![
                "start".to_string(),
                "--cwd".to_string(),
                cwd_text,
                "--".to_string(),
            ];
            args.extend(inner);
            Some(plan("wezterm", args))
        }
        TerminalKind::Kitty => {
            let mut args = vec!["--directory".to_string(), cwd_text];
            args.extend(inner);
            Some(plan("kitty", args))
        }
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
