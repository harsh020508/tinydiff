//! Push Lock: marker, managed hook, custom hooksPath and agent guards.

mod support;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

#[cfg(unix)]
use tinydiff::git::Repo;
#[cfg(unix)]
use tinydiff::push_lock::ALLOW_FILE;
use tinydiff::push_lock::{
    git_dir, is_push_locked, marker_path, set_push_lock, uninstall, HookStatus, BLOCK_REASON,
    FENCE_END, FENCE_START, LOCK_FILE,
};

fn resolved_git_dir(root: &Path) -> PathBuf {
    let raw = support::git_ok(root, &["rev-parse", "--git-dir"]);
    let path = PathBuf::from(raw);
    if path.is_absolute() {
        path
    } else {
        root.join(path)
    }
}

fn seed_hook(root: &Path, text: &str) -> PathBuf {
    let hook = resolved_git_dir(root).join("hooks/pre-push");
    std::fs::create_dir_all(hook.parent().expect("hooks dir")).expect("create hooks dir");
    std::fs::write(&hook, text).expect("write hook");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    hook
}

fn guard(exe: &str, root: &Path, payload: &str) -> std::process::Output {
    let mut child = Command::new(exe)
        .args(["guard", "push", "--agent", "claude"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn guard");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(payload.as_bytes())
        .expect("write hook payload");
    child.wait_with_output().expect("guard output")
}

#[test]
fn marker_lives_in_git_dir_and_fenced_hook_preserves_shell_hooks() {
    let fixture = support::repo("lock-hook");
    let root = fixture.path();
    let original = "#!/bin/sh\necho user-hook\n";
    let hook = seed_hook(root, original);

    assert!(!is_push_locked(root));
    assert_eq!(set_push_lock(root, true).unwrap(), HookStatus::Installed);
    assert!(is_push_locked(root));
    assert_eq!(
        marker_path(root).unwrap(),
        git_dir(root).unwrap().join(LOCK_FILE)
    );
    assert!(!root.join(LOCK_FILE).exists(), "worktree must stay clean");

    let locked = std::fs::read_to_string(&hook).unwrap();
    assert!(locked.contains(FENCE_START));
    assert!(locked.contains(FENCE_END));
    assert!(locked.starts_with("#!/bin/sh\n"));
    assert!(locked.contains("echo user-hook"));
    assert_eq!(set_push_lock(root, true).unwrap(), HookStatus::Installed);
    assert_eq!(
        std::fs::read_to_string(&hook).unwrap(),
        locked,
        "fence is idempotent"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&hook).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o755);
    }

    assert_eq!(set_push_lock(root, false).unwrap(), HookStatus::Removed);
    assert!(!is_push_locked(root));
    assert!(!marker_path(root).unwrap().exists());
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), original);

    set_push_lock(root, true).unwrap();
    assert_eq!(uninstall(root).unwrap(), HookStatus::Removed);
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), original);
}

#[test]
fn custom_hooks_path_is_preserved_while_marker_still_guards() {
    let fixture = support::repo("custom-hooks");
    let root = fixture.path();
    let custom = support::unique_dir("custom-hooks-path");
    let custom_value = custom.path.to_string_lossy();
    support::git_ok(root, &["config", "core.hooksPath", custom_value.as_ref()]);

    let original = "#!/bin/sh\necho user-hook\n";
    let hook = seed_hook(root, original);

    assert_eq!(
        set_push_lock(root, true).unwrap(),
        HookStatus::CustomHooksPathPreserved
    );
    assert!(is_push_locked(root));
    assert_eq!(std::fs::read_to_string(&hook).unwrap(), original);
    assert_eq!(
        set_push_lock(root, false).unwrap(),
        HookStatus::CustomHooksPathPreserved
    );
    assert!(!is_push_locked(root));
}

#[test]
fn guard_command_blocks_agent_pushes_and_exits_two() {
    let fixture = support::repo("guard-cli");
    let root = fixture.path();
    let exe = env!("CARGO_BIN_EXE_tinydiff");
    let claude = format!(
        r#"{{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{{"command":"git push origin main"}},"cwd":{}}}"#,
        serde_json::to_string(&root.to_string_lossy()).unwrap()
    );
    let opencode = serde_json::json!({
        "tool": "Bash",
        "args": { "command": format!("git -C {} push --no-verify", root.display()) },
        "directory": root.to_string_lossy()
    })
    .to_string();

    assert_eq!(guard(exe, root, &claude).status.code(), Some(0), "unlocked");

    set_push_lock(root, true).unwrap();
    let blocked = guard(exe, root, &claude);
    assert_eq!(blocked.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&blocked.stderr);
    assert!(stderr.contains(BLOCK_REASON), "{stderr}");

    let blocked = guard(exe, root, &opencode);
    assert_eq!(blocked.status.code(), Some(2));

    let status = guard(
        exe,
        root,
        r#"{"tool_name":"Bash","tool_input":{"command":"git status"}}"#,
    );
    assert_eq!(status.status.code(), Some(0));

    // Token/env tampering is always blocked while locked.
    let tampered = guard(
        exe,
        root,
        r#"{"tool_name":"Bash","tool_input":{"command":"TINYDIFF_PUSH_TOKEN=x git status"}}"#,
    );
    assert_eq!(tampered.status.code(), Some(2));
}

#[test]
fn guard_parser_blocks_wrappers_shells_and_aliases() {
    let fixture = support::repo("guard-parser");
    let root = fixture.path();
    let exe = env!("CARGO_BIN_EXE_tinydiff");
    support::git_ok(root, &["config", "alias.p", "push"]);
    set_push_lock(root, true).unwrap();

    for command in [
        "git push",
        "bash -c \"git push\"",
        "sh -c 'cd . && git push'",
        "eval \"git push\"",
        "env git push",
        "env -i FOO=bar git push",
        "command git push",
        "sudo -u root git push",
        "time git push",
        "xargs -n 1 git push",
        "/usr/bin/git push",
        "FOO=1 git push",
        "python -c \"os.system('git push')\"",
        "git p",
        "git submodule foreach git push",
    ] {
        let payload = serde_json::json!({
            "tool_name": "Bash",
            "tool_input": { "command": command },
            "cwd": root,
        })
        .to_string();
        let blocked = guard(exe, root, &payload);
        assert_eq!(blocked.status.code(), Some(2), "should block: {command}");
    }

    for command in ["git stash push", "git push-ish", "git status", "git pull"] {
        let payload = serde_json::json!({
            "tool_name": "Bash",
            "tool_input": { "command": command },
            "cwd": root,
        })
        .to_string();
        let allowed = guard(exe, root, &payload);
        assert_eq!(allowed.status.code(), Some(0), "should allow: {command}");
    }
}

#[cfg(unix)]
#[test]
fn unlocking_removes_an_empty_managed_hook_file() {
    let fixture = support::repo("empty-hook");
    let root = fixture.path();
    set_push_lock(root, true).unwrap();
    let hook = resolved_git_dir(root).join("hooks/pre-push");
    assert!(hook.exists());
    set_push_lock(root, false).unwrap();
    assert!(!hook.exists(), "no empty pre-push hook is left behind");
}

#[cfg(unix)]
#[test]
fn prepush_hook_blocks_bypasses_and_only_the_rail_mints_a_token() {
    let fixture = support::repo("hook-push");
    let remote = support::bare_repo("hook-push-remote");
    let root = fixture.path();
    support::add_origin(root, &remote.path);
    support::write(root, "feature.txt", "feature\n");
    support::commit_all(root, "Add feature");
    set_push_lock(root, true).unwrap();
    let allow = resolved_git_dir(root).join(ALLOW_FILE);
    let push = |env: &[(&str, &str)]| {
        let mut command = Command::new("git");
        command
            .current_dir(root)
            .env_remove("TINYDIFF_PUSH_TOKEN")
            .env_remove("TINYDIFF_ALLOW_PUSH")
            .args(["push", "--porcelain", "origin", "HEAD:refs/heads/main"]);
        for (key, value) in env {
            command.env(key, value);
        }
        command.output().expect("git push")
    };

    let blocked = push(&[]);
    assert!(!blocked.status.success());
    let stderr = String::from_utf8_lossy(&blocked.stderr);
    assert!(stderr.contains("push blocked by Push Lock"), "{stderr}");

    let legacy = push(&[("TINYDIFF_ALLOW_PUSH", "1")]);
    assert!(!legacy.status.success(), "legacy env must be rejected");
    assert!(String::from_utf8_lossy(&legacy.stderr).contains("escape hatch was removed"));

    let forged = push(&[("TINYDIFF_PUSH_TOKEN", "deadbeef")]);
    assert!(!forged.status.success(), "a forged token must be rejected");

    support::git_ok(root, &["config", "user.email", "test@example.com"]);
    std::fs::write(&allow, "stale-token\t0\n").unwrap();
    let stale = push(&[("TINYDIFF_PUSH_TOKEN", "stale-token")]);
    assert!(
        !stale.status.success(),
        "an expired allow file must be rejected"
    );
    assert!(allow.exists(), "a rejected push must not consume the file");
    let _ = std::fs::remove_file(&allow);

    let repo = Repo::open(root).expect("repo");
    assert_eq!(
        repo.push_current().expect("rail push"),
        "Pushed to origin/main"
    );
    assert!(!allow.exists(), "the drop guard must remove the allow file");
    assert_eq!(
        support::remote_head(&remote.path, "main"),
        support::head_full(root)
    );
}
