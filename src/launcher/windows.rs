use std::path::Path;

use super::{run_command, SendCommand, SendPlan, WindowPlan};
use crate::session::WT_WINDOW_ENV;

pub(super) fn split_args(
    wsl: bool,
    wt_window: &str,
    bin: &str,
    cwd: &str,
    rail: Vec<String>,
) -> (String, Vec<String>) {
    let mut args = if wsl {
        vec!["/c".to_string(), "wt.exe".to_string()]
    } else {
        Vec::new()
    };
    args.extend([
        "-w".to_string(),
        wt_window.to_string(),
        "split-pane".to_string(),
        "-V".to_string(),
        "-s".to_string(),
        "0.26".to_string(),
        "-d".to_string(),
        cwd.to_string(),
        // `--` is wt's positional mark: it ends wt's own option parsing,
        // so `--follow` and `--window-key` reach tinydiff instead of
        // being rejected as unknown wt options.
        "--".to_string(),
        bin.to_string(),
        "--follow".to_string(),
    ]);
    args.extend(rail);
    // Keep the user in the coding pane instead of the new rail.
    args.extend([
        ";".to_string(),
        "move-focus".to_string(),
        "left".to_string(),
    ]);
    let program = if wsl { "cmd.exe" } else { "wt" };
    (program.to_string(), args)
}

pub(super) fn send_plan(wsl: bool) -> SendPlan {
    let (program, prefix) = if wsl {
        (
            "cmd.exe".to_string(),
            vec!["/c".to_string(), "wt.exe".to_string()],
        )
    } else {
        ("wt".to_string(), Vec::new())
    };
    let mut args = prefix;
    args.extend([
        "-w".to_string(),
        "0".to_string(),
        "move-focus".to_string(),
        "left".to_string(),
    ]);
    SendPlan::Clipboard {
        focus: Some(SendCommand {
            program,
            args,
            stdin: None,
        }),
    }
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

pub(super) fn agent_window_plan(
    cwd: &Path,
    exe: &Path,
    agent_program: &str,
    agent_args: &[String],
    available: &dyn Fn(&str) -> bool,
) -> Option<WindowPlan> {
    let cwd_text = cwd.to_string_lossy().into_owned();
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
    None
}
