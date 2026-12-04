mod support;

use std::fs;
use std::process::Command;

use tinydiff::agents::{self, AdapterContext, DoctorReport};
use tinydiff::session::EnvSnapshot;

#[test]
fn redact_diagnostic_text_scrubs_paths_and_tokens() {
    let home = support::unique_dir("redact-home");
    let repo = support::repo("redact-repo");
    let fake_gh = concat!("ghp_", "0123456789abcdefghijklmnopqrstuvwxyz");
    let fake_aws = concat!("AKIA", "IOSFODNN7EXAMPLE");
    let fake_stripe = concat!("sk_live_", "0123456789abcdefABCDEF12");
    let fake_slack = concat!("xoxb-", "12345-67890-abcdef");
    let sample = format!(
        "config at {}/.claude/settings.json\nrepo={} slash={}\ntokens: {fake_gh} {fake_aws} {fake_stripe} {fake_slack}\nTINYDIFF_PUSH_UNLOCK=supersecret\n",
        home.path.display(),
        repo.path().display(),
        repo.path().to_string_lossy().replace('\\', "/"),
    );

    let redacted = agents::redact_diagnostic_text(&sample, Some(&home.path), Some(repo.path()));
    assert!(!redacted.contains(&home.path.to_string_lossy().to_string()));
    assert!(!redacted.contains(&repo.path().to_string_lossy().to_string()));
    assert!(
        !redacted.contains(&repo.path().to_string_lossy().replace('\\', "/")),
        "forward-slash repo path should be redacted: {redacted}"
    );
    assert!(redacted.contains("<HOME>"));
    assert!(redacted.contains("<CWD>"));
    assert!(!redacted.contains(fake_gh));
    assert!(!redacted.contains(fake_aws));
    assert!(!redacted.contains(fake_stripe));
    assert!(!redacted.contains(fake_slack));
    assert!(!redacted.contains("supersecret"));
}

#[test]
fn doctor_bundle_cli_writes_redacted_file() {
    let fixture = support::repo("doctor-bundle-repo");
    let root = fixture.path();
    let home = support::unique_dir("doctor-bundle-home");
    let runtime = home.path.join(".tinydiff");

    let exe = env!("CARGO_BIN_EXE_tinydiff");
    let out_file = root.join("nested").join("diag.txt");
    let secret_unlock = "unlock-token-998877";

    let out = Command::new(exe)
        .args(["doctor", "--bundle", out_file.to_str().unwrap()])
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home.path)
        .env("USERPROFILE", &home.path)
        .env("TINYDIFF_DIR", &runtime)
        .env("TINYDIFF_BIN", exe)
        .env("TINYDIFF_PUSH_UNLOCK", secret_unlock)
        .env("TERM", "xterm-256color")
        .env("NO_COLOR", "1")
        .output()
        .expect("run tinydiff doctor --bundle");

    assert!(
        out.status.success(),
        "doctor --bundle failed: stdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out_file.is_file(), "bundle file should be created");

    let body = fs::read_to_string(&out_file).expect("read bundle");
    assert!(body.contains("tinydiff "), "missing version: {body}");
    assert!(body.contains("os/arch:"), "missing os/arch: {body}");
    assert!(body.contains("terminal:"), "missing terminal: {body}");
    assert!(body.contains("git:"), "missing git version: {body}");
    assert!(body.contains("checks:"), "missing checks section: {body}");
    assert!(
        body.contains("no_color: true"),
        "missing no_color state: {body}"
    );
    assert!(
        !body.contains(&home.path.to_string_lossy().to_string()),
        "raw home path leaked into bundle: {body}"
    );
    assert!(
        !body.contains(&root.to_string_lossy().to_string()),
        "raw cwd path leaked into bundle: {body}"
    );
    assert!(
        !body.contains(secret_unlock),
        "env secret leaked into bundle: {body}"
    );

    // Also verify default filename when `--bundle` has no explicit path.
    let out_default = Command::new(exe)
        .args(["doctor", "--bundle"])
        .current_dir(root)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", &home.path)
        .env("USERPROFILE", &home.path)
        .env("TINYDIFF_DIR", &runtime)
        .env("TINYDIFF_BIN", exe)
        .output()
        .expect("run tinydiff doctor --bundle default");
    assert!(out_default.status.success());
    assert!(root.join("tinydiff-doctor-bundle.txt").is_file());

    // Ensure formatted report handles empty checks cleanly as well.
    let env = EnvSnapshot::from_pairs(&[("HOME", home.path.to_str().unwrap())]);
    let ctx = AdapterContext::from_env(&env);
    let formatted = agents::format_doctor_bundle(
        &DoctorReport { checks: Vec::new() },
        &ctx,
        &env,
        root,
        "git version 2.0.0",
    );
    assert!(formatted.contains("checks:"));
}
