use std::process::Command;

#[test]
fn completions_subcommand_generates_scripts_for_supported_shells() {
    let exe = env!("CARGO_BIN_EXE_tinydiff");
    for (shell, marker) in [
        ("bash", "_tinydiff"),
        ("zsh", "#compdef tinydiff"),
        ("fish", "complete -c tinydiff"),
        ("powershell", "Register-ArgumentCompleter"),
    ] {
        let out = Command::new(exe)
            .args(["completions", shell])
            .output()
            .expect("run tinydiff completions");
        assert!(
            out.status.success(),
            "shell={shell} stderr={}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(
            stdout.contains(marker),
            "shell={shell} missing marker {marker}"
        );
    }
}

#[test]
fn manpage_renders_from_cli_command() {
    let cmd = tinydiff::cli::Cli::command();
    let man = clap_mangen::Man::new(cmd);
    let mut buf = Vec::new();
    man.render(&mut buf).expect("render man page");
    let roff = String::from_utf8(buf).expect("utf8 roff");
    assert!(roff.contains(".TH tinydiff 1"), "{roff}");
    assert!(roff.contains("completions"), "{roff}");
}
