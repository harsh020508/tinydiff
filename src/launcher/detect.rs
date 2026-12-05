use std::path::{Path, PathBuf};

use crate::session::EnvSnapshot;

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

/// Detect the active terminal or multiplexer from `env`.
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
