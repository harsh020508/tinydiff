use super::{run_capture, SendCommand, SendPlan};
use crate::session::EnvSnapshot;

pub(super) fn split_args(bin: &str, cwd: &str, rail: Vec<String>) -> (String, Vec<String>) {
    let mut args = vec![
        "cli".to_string(),
        "split-pane".to_string(),
        "--right".to_string(),
        "--percent".to_string(),
        "25".to_string(),
        "--cwd".to_string(),
        cwd.to_string(),
        "--".to_string(),
        bin.to_string(),
        "--follow".to_string(),
    ];
    args.extend(rail);
    ("wezterm".to_string(), args)
}

pub(super) fn resize_args(wider: bool, amount: String) -> Vec<String> {
    vec![
        "cli".to_string(),
        "adjust-pane-size".to_string(),
        if wider { "Right" } else { "Left" }.to_string(),
        amount,
    ]
}

pub(super) fn send_plan(target_pane: Option<&str>, payload: &str) -> SendPlan {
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

pub(super) fn window_args(cwd_text: String, inner: Vec<String>) -> Vec<String> {
    let mut args = vec![
        "start".to_string(),
        "--cwd".to_string(),
        cwd_text,
        "--".to_string(),
    ];
    args.extend(inner);
    args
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

pub(super) fn discover_wezterm_pane(env: &EnvSnapshot) -> Option<String> {
    if let Some(out) = run_capture("wezterm", &["cli", "get-pane-direction", "left"]) {
        if let Some(id) = parse_wezterm_direction_pane(&out) {
            return Some(id);
        }
    }
    let json = run_capture("wezterm", &["cli", "list", "--format", "json"])?;
    let own = env.get("WEZTERM_PANE");
    parse_wezterm_list_pane(&json, own)
}
