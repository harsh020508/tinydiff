mod support;

use std::process::{Command, Stdio};

#[test]
fn destructive_guard_is_opt_in_and_blocks_destructive_commands() {
    let fixture = support::repo("destructive-guard");
    let root = fixture.path();
    let cfg_dir = support::unique_dir("destructive-cfg");
    let cfg_path = cfg_dir.path.join("config.toml");

    let exe = env!("CARGO_BIN_EXE_tinydiff");
    let run_with_cfg = |cmd: &str, cfg_enabled: bool| {
        if cfg_enabled {
            std::fs::write(&cfg_path, "destructive_guard = true\n").unwrap();
        } else {
            let _ = std::fs::remove_file(&cfg_path);
        }
        Command::new(exe)
            .args(["guard", "push", "--agent", "claude", "--command", cmd])
            .env("TINYDIFF_CONFIG", &cfg_path)
            .current_dir(root)
            .stdin(Stdio::null())
            .output()
            .expect("guard")
    };

    // Opt-in: off by default when config is absent.
    assert_eq!(
        run_with_cfg("git reset --hard", false).status.code(),
        Some(0)
    );

    // When `destructive_guard = true`, all destructive patterns are blocked even with Push Lock off.
    let blocked_commands = [
        "git reset --hard",
        "git reset --hard HEAD~1",
        "git -C . reset --hard",
        "git clean -fd",
        "git clean -fdx",
        "git clean -f -d",
        "git checkout -- .",
        "git checkout .",
        "git restore .",
        "git restore --worktree .",
        "git branch -D feat/old",
        "git push --force origin feat/x",
        "git push -f origin feat/x",
        "git push --force-with-lease origin feat/x",
        "git push origin +feat/x",
        "git stash drop",
        "git stash drop stash@{0}",
        "git stash clear",
        "rm -rf .",
        "rm -fr ./",
        &format!("rm -rf {}", root.display()),
        "sh -c 'git reset --hard'",
    ];
    for cmd in blocked_commands {
        let out = run_with_cfg(cmd, true);
        assert_eq!(
            out.status.code(),
            Some(2),
            "expected destructive guard to block: {cmd}\nstderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Safe everyday commands stay allowed even when `destructive_guard = true`.
    for cmd in [
        "git status",
        "git reset --soft HEAD~1",
        "git clean -n",
        "git checkout main",
        "git checkout -b new-branch",
        "git restore src/lib.rs",
        "git branch -d merged-branch",
        "git stash push",
        "git stash pop",
        "git push origin feat/x",
        "rm -rf target/tmp-subdir",
    ] {
        let out = run_with_cfg(cmd, true);
        assert_eq!(
            out.status.code(),
            Some(0),
            "expected destructive guard to allow: {cmd}\nstderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // Explicit `guard destructive` works even without config.
    let explicit = Command::new(exe)
        .args([
            "guard",
            "destructive",
            "--agent",
            "claude",
            "--command",
            "git reset --hard",
        ])
        .env("TINYDIFF_CONFIG", cfg_dir.path.join("missing.toml"))
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .expect("guard destructive");
    assert_eq!(explicit.status.code(), Some(2));

    // Shim argv path also honors `destructive_guard = true`.
    std::fs::write(&cfg_path, "destructive_guard = true\n").unwrap();
    let shim = Command::new(exe)
        .args(["guard", "push", "--agent", "shim", "--", "reset", "--hard"])
        .env("TINYDIFF_CONFIG", &cfg_path)
        .current_dir(root)
        .stdin(Stdio::null())
        .output()
        .expect("guard shim");
    assert_eq!(shim.status.code(), Some(2));
}
