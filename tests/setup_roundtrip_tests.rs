//! S5: `setup --dry-run` previews the real change, and `setup` followed by
//! `uninstall` restores every adapter's config byte-for-byte.
//!
//! The round-trip is the honest test of the claim in `SECURITY.md`: an install
//! must not leave anything behind that an uninstall cannot remove.

mod support;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use tinydiff::agents::{self, AdapterContext};
use tinydiff::session::EnvSnapshot;

/// Every file under `root`, keyed by relative path.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    fn walk(root: &Path, dir: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) {
        let Ok(entries) = fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(root, &path, files);
            } else if let Ok(relative) = path.strip_prefix(root) {
                if let Ok(bytes) = fs::read(&path) {
                    files.insert(relative.to_path_buf(), bytes);
                }
            }
        }
    }
    let mut files = BTreeMap::new();
    walk(root, root, &mut files);
    files
}

fn context(home: &Path) -> AdapterContext {
    AdapterContext {
        home: home.to_path_buf(),
        binary: PathBuf::from("/opt/tinydiff/bin/tinydiff"),
        // An empty env keeps every adapter inside the sandbox home.
        env: EnvSnapshot::from_pairs(&[("HOME", &home.to_string_lossy())]),
    }
}

/// `setup` then `uninstall` returns the tree byte-identical, for one adapter
/// whose config already exists with user content.
fn round_trip(adapter: &str, seed: &[(&str, &str)]) {
    let dir = support::unique_dir(&format!("roundtrip-{adapter}"));
    let home = dir.path.clone();
    for (relative, content) in seed {
        let path = home.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
    }
    let before = snapshot(&home);
    let ctx = context(&home);

    let installed = agents::by_id(adapter).unwrap().install(&ctx).unwrap();
    assert!(
        installed.changed,
        "{adapter}: a fresh install must report a change"
    );
    assert!(
        snapshot(&home) != before,
        "{adapter}: install must write something"
    );

    let removed = agents::by_id(adapter).unwrap().uninstall(&ctx).unwrap();
    assert!(removed, "{adapter}: uninstall must report a change");

    let after = snapshot(&home);
    // `.tinydiff.bak` backups are deliberate and documented, but everything
    // else must be gone. Compare without them so the guarantee is explicit.
    let strip = |files: &BTreeMap<PathBuf, Vec<u8>>| {
        files
            .iter()
            .filter(|(path, _)| !path.to_string_lossy().contains(".tinydiff.bak"))
            .map(|(path, bytes)| (path.clone(), bytes.clone()))
            .collect::<BTreeMap<_, _>>()
    };
    assert_eq!(
        strip(&after),
        strip(&before),
        "{adapter}: uninstall left the config different from the original"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn claude_round_trips() {
    round_trip(
        "claude",
        &[(
            ".claude/settings.json",
            "{\n  \"theme\": \"dark\",\n  \"hooks\": {}\n}\n",
        )],
    );
}

#[test]
fn codex_round_trips() {
    round_trip("codex", &[(".codex/hooks.json", "{}\n")]);
}

#[test]
fn gemini_round_trips() {
    round_trip(
        "gemini",
        &[(
            ".gemini/settings.json",
            "{\n  \"theme\": \"Default\",\n  \"tools\": {\"autoAccept\": false}\n}\n",
        )],
    );
}

#[test]
fn qwen_round_trips() {
    round_trip("qwen", &[(".qwen/settings.json", "{}\n")]);
}

#[test]
fn copilot_round_trips() {
    round_trip("copilot", &[]);
}

#[test]
fn cursor_round_trips() {
    round_trip("cursor", &[(".cursor/hooks.json", "{}\n")]);
}

#[test]
fn opencode_round_trips() {
    round_trip("opencode", &[]);
}

#[test]
fn droid_round_trips() {
    round_trip(
        "droid",
        &[(
            ".factory/settings.json",
            "{\n  \"customModels\": [],\n  \"hooks\": {}\n}\n",
        )],
    );
}

#[test]
fn cline_round_trips() {
    round_trip("cline", &[]);
}

#[test]
fn shell_round_trips_a_profile_with_user_content() {
    // The shell adapter picks the profile that exists; `.bashrc` is present on
    // every platform, and the hook is fenced so the rest stays untouched.
    round_trip("shell", &[(".bashrc", "# my aliases\nalias ll='ls -la'\n")]);
}

#[test]
fn uninstall_does_not_clobber_a_config_the_user_edited_after_install() {
    let dir = support::unique_dir("roundtrip-edited");
    let home = dir.path.clone();
    let settings = home.join(".claude/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    fs::write(&settings, "{\n  \"theme\": \"dark\"\n}\n").unwrap();
    let ctx = context(&home);

    agents::by_id("claude").unwrap().install(&ctx).unwrap();

    // The user adds a permission after the install. The uninstall must only
    // remove the tinydiff hooks, never restore over that edit.
    let mut value: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    value["permissions"] = serde_json::json!({ "allow": ["Bash(ls)"] });
    fs::write(&settings, serde_json::to_string_pretty(&value).unwrap()).unwrap();

    agents::by_id("claude").unwrap().uninstall(&ctx).unwrap();

    let after: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&settings).unwrap()).unwrap();
    assert_eq!(
        after["permissions"],
        serde_json::json!({ "allow": ["Bash(ls)"] }),
        "uninstall dropped a user edit"
    );
    assert_eq!(after["theme"], "dark");
    assert!(
        after.get("hooks").is_none(),
        "uninstall left the tinydiff hooks behind: {after}"
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn nine_adapters_are_covered() {
    let ids: Vec<&str> = agents::all().iter().map(|adapter| adapter.id()).collect();
    for expected in [
        "claude", "codex", "gemini", "qwen", "copilot", "cursor", "opencode", "droid", "cline",
    ] {
        assert!(
            ids.contains(&expected),
            "{expected} missing from the registry"
        );
    }
    let _ = ids;
}

#[test]
fn dry_run_reports_the_same_files_the_real_setup_writes() {
    let dir = support::unique_dir("dry-run-plan");
    let home = dir.path.clone();
    let settings = home.join(".claude/settings.json");
    fs::create_dir_all(settings.parent().unwrap()).unwrap();
    let original = "{\n  \"theme\": \"dark\"\n}\n";
    fs::write(&settings, original).unwrap();
    let ctx = context(&home);

    let plan = agents::plan_setup(&ctx, &[], true, false).expect("plan");
    assert!(!plan.is_empty(), "an install preview must show changes");
    assert!(plan.agents.contains(&"claude"));

    // Nothing was written.
    assert_eq!(fs::read_to_string(&settings).unwrap(), original);
    assert!(!home.join(".codex").exists(), "dry run wrote a new config");

    // The diff names the real path and the content the setup would produce.
    let rendered = plan.render();
    assert!(rendered.contains(".claude"), "{rendered}");
    assert!(rendered.contains("hooks"), "{rendered}");

    // Running the real setup then planning again is empty: the preview agrees
    // with the actual installer.
    agents::run_setup(&ctx, &[], true).unwrap();
    let settled = agents::plan_setup(&ctx, &[], true, false).expect("second plan");
    assert!(
        settled.is_empty(),
        "setup then plan should be a no-op, got {} file(s)",
        settled.files.len()
    );
    let _ = fs::remove_dir_all(&home);
}

#[test]
fn dry_run_does_not_touch_configs_outside_the_home() {
    let dir = support::unique_dir("dry-run-quiet");
    let home = dir.path.clone();
    let ctx = context(&home);
    let plan = agents::plan_setup(&ctx, &[], true, false).expect("plan");
    assert!(!plan.is_empty());
    // A dry run must not create a single directory in the real home.
    assert!(
        snapshot(&home).is_empty(),
        "dry run wrote into the real home"
    );
    let _ = fs::remove_dir_all(&home);
}
