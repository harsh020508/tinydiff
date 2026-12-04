use std::process::{Command, Stdio};

use super::{SendCommand, SendPlan};

pub(super) fn split_args(bin: &str, rail: Vec<String>) -> (String, Vec<String>) {
    let mut args = vec![
        "@".to_string(),
        "launch".to_string(),
        "--location=vsplit".to_string(),
        "--bias=25".to_string(),
        "--keep-focus".to_string(),
        bin.to_string(),
        "--follow".to_string(),
    ];
    args.extend(rail);
    ("kitten".to_string(), args)
}

pub(super) fn resize_args(wider: bool) -> Vec<String> {
    vec![
        "@".to_string(),
        "action".to_string(),
        "resize_window".to_string(),
        if wider { "wider" } else { "narrower" }.to_string(),
    ]
}

pub(super) fn send_plan(payload: &str) -> SendPlan {
    SendPlan::Commands(vec![SendCommand {
        program: "kitten".to_string(),
        args: vec![
            "@".to_string(),
            "send-text".to_string(),
            "--match".to_string(),
            "neighbor:left".to_string(),
            "--stdin".to_string(),
        ],
        stdin: Some(format!("\x1b[200~{payload}\x1b[201~")),
    }])
}

pub(super) fn window_args(cwd_text: String, inner: Vec<String>) -> Vec<String> {
    let mut args = vec!["--directory".to_string(), cwd_text];
    args.extend(inner);
    args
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
