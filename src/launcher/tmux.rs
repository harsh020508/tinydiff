use super::shim::{sh_join, shell_quote};
use super::{run_capture, SendCommand, SendPlan};
use crate::session::EnvSnapshot;

pub(super) fn split_args(
    bin: &str,
    cwd: &str,
    window_key: &str,
    agent: Option<&str>,
) -> (String, Vec<String>) {
    let key = shell_quote(window_key);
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
            cwd.to_string(),
            format!(
                "{} --follow --window-key {}{}",
                shell_quote(bin),
                key,
                agent_flag
            ),
        ],
    )
}

pub(super) fn resize_args(wider: bool, amount: String) -> Vec<String> {
    vec![
        "resize-pane".to_string(),
        // Right-side rail: `-L` shrinks it, `-R` grows it.
        if wider { "-R" } else { "-L" }.to_string(),
        amount,
    ]
}

pub(super) fn send_plan(target_pane: Option<&str>, payload: &str) -> SendPlan {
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

pub(super) fn window_args(cwd_text: String, inner: Vec<String>) -> Vec<String> {
    vec![
        "new-window".to_string(),
        "-c".to_string(),
        cwd_text,
        "-n".to_string(),
        "tinydiff".to_string(),
        sh_join(&inner),
    ]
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

pub(super) fn discover_tmux_pane(env: &EnvSnapshot) -> Option<String> {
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
