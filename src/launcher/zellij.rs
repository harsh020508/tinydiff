use super::{SendCommand, SendPlan};

pub(super) fn split_args(bin: &str, rail: Vec<String>) -> (String, Vec<String>) {
    let mut args = vec![
        "action".to_string(),
        "new-pane".to_string(),
        "-d".to_string(),
        "right".to_string(),
        "--name".to_string(),
        "tinydiff".to_string(),
        "--".to_string(),
        bin.to_string(),
        "--follow".to_string(),
    ];
    args.extend(rail);
    ("zellij".to_string(), args)
}

pub(super) fn resize_args(wider: bool) -> Vec<String> {
    vec![
        "action".to_string(),
        "resize".to_string(),
        if wider { "increase" } else { "decrease" }.to_string(),
    ]
}

pub(super) fn send_plan(payload: &str) -> SendPlan {
    SendPlan::Commands(vec![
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
    ])
}

pub(super) fn window_args(cwd_text: String, inner: Vec<String>) -> Vec<String> {
    let mut args = vec![
        "action".to_string(),
        "new-tab".to_string(),
        "--cwd".to_string(),
        cwd_text,
        "--".to_string(),
    ];
    args.extend(inner);
    args
}
