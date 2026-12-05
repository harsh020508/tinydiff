#[cfg(windows)]
mod support;

#[cfg(windows)]
#[test]
fn windows_cmd_shim_blocks_locked_push_and_allows_token() {
    use std::process::Command;
    use tinydiff::push_lock::{begin_owned_push, set_push_lock, BLOCK_REASON, TOKEN_ENV};

    let fixture = support::repo("win-shim");
    let remote = support::bare_repo("win-shim-remote");
    let root = fixture.path();
    support::add_origin(root, &remote.path);
    support::write(root, "file.txt", "v1\n");
    support::commit_all(root, "initial");

    // Lock the repo and try pushing via `tinydiff run -- cmd /c "git push origin main"`.
    set_push_lock(root, true).expect("lock");
    let exe = env!("CARGO_BIN_EXE_tinydiff");
    let blocked = Command::new(exe)
        .args(["run", "--", "cmd", "/c", "git push origin main"])
        .current_dir(root)
        .env("TINYDIFF_AUTO", "0")
        .env_remove(TOKEN_ENV)
        .output()
        .expect("run tinydiff cmd shim");
    assert!(
        !blocked.status.success(),
        "locked push via windows shim must fail; stdout={} stderr={}",
        String::from_utf8_lossy(&blocked.stdout),
        String::from_utf8_lossy(&blocked.stderr)
    );
    let stderr = String::from_utf8_lossy(&blocked.stderr);
    assert!(
        stderr.contains(BLOCK_REASON) || stderr.contains("Push Lock"),
        "stderr: {stderr}"
    );
    let remote_refs = support::git_ok(&remote.path, &["for-each-ref"]);
    assert!(
        remote_refs.trim().is_empty(),
        "remote must stay empty when push is blocked: {remote_refs}"
    );

    // Mint a one-time PushToken and re-run through the Windows cmd shim -> push succeeds.
    let token = begin_owned_push(root)
        .expect("mint token")
        .expect("locked token");
    let allowed = Command::new(exe)
        .args(["run", "--", "cmd", "/c", "git push origin main"])
        .current_dir(root)
        .env("TINYDIFF_AUTO", "0")
        .env(TOKEN_ENV, token.nonce())
        .output()
        .expect("run tinydiff cmd shim with token");
    assert!(
        allowed.status.success(),
        "tokenized push via windows shim must succeed; stdout={} stderr={}",
        String::from_utf8_lossy(&allowed.stdout),
        String::from_utf8_lossy(&allowed.stderr)
    );
    drop(token);

    let remote_refs = support::git_ok(&remote.path, &["for-each-ref"]);
    assert!(
        remote_refs.contains("refs/heads/main"),
        "remote must receive main after tokenized push: {remote_refs}"
    );
}
