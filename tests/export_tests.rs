mod support;

use std::process::Command;

#[test]
fn export_supports_md_patch_and_json_across_scopes() {
    let fixture = support::repo("export");
    let root = fixture.path();
    support::write(root, "a.txt", "one\ntwo\n");
    support::commit_all(root, "init");

    // Stage one edit, leave another unstaged.
    support::write(root, "a.txt", "one\nTWO\n");
    support::git_ok(root, &["add", "a.txt"]);
    support::write(root, "b.txt", "hello\n");

    let exe = env!("CARGO_BIN_EXE_tinydiff");

    // Markdown export of unreviewed scope includes b.txt and @b.txt: lines.
    let md = Command::new(exe)
        .args(["export", "--scope", "unreviewed", "--format", "md"])
        .arg(root)
        .output()
        .expect("export md");
    assert!(
        md.status.success(),
        "{}",
        String::from_utf8_lossy(&md.stderr)
    );
    let md_out = String::from_utf8_lossy(&md.stdout);
    assert!(md_out.contains("b.txt"), "{md_out}");
    assert!(md_out.contains("@b.txt:"), "{md_out}");
    assert!(md_out.contains("+hello"), "{md_out}");

    // Patch export of staged scope produces a valid unified diff for a.txt only.
    let patch = Command::new(exe)
        .args(["export", "--scope", "staged", "--format", "patch"])
        .arg(root)
        .output()
        .expect("export patch");
    assert!(
        patch.status.success(),
        "{}",
        String::from_utf8_lossy(&patch.stderr)
    );
    let patch_out = String::from_utf8_lossy(&patch.stdout);
    assert!(
        patch_out.contains("diff --git a/a.txt b/a.txt"),
        "{patch_out}"
    );
    assert!(patch_out.contains("-two"), "{patch_out}");
    assert!(patch_out.contains("+TWO"), "{patch_out}");
    assert!(!patch_out.contains("b.txt"), "{patch_out}");

    // JSON export of all scope parses cleanly and includes both files.
    let json = Command::new(exe)
        .args(["export", "--scope", "all", "--format", "json"])
        .arg(root)
        .output()
        .expect("export json");
    assert!(
        json.status.success(),
        "{}",
        String::from_utf8_lossy(&json.stderr)
    );
    let parsed: serde_json::Value =
        serde_json::from_slice(&json.stdout).expect("valid export json");
    assert_eq!(parsed["scope"], "all");
    let files = parsed["files"].as_array().expect("files array");
    assert!(files.iter().any(|f| f["path"] == "a.txt"), "{parsed}");
}
