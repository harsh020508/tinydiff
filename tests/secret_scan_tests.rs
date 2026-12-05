mod support;

use tinydiff::git::Repo;
use tinydiff::secrets::scan_text_for_secret;

#[test]
fn detects_private_keys_and_provider_tokens_offline() {
    let pem = concat!("-----BEGIN ", "RSA PRIVATE KEY-----");
    assert_eq!(scan_text_for_secret(pem), Some("private key"));

    let aws = concat!("AKIA", "IOSFODNN7EXAMPLE");
    assert_eq!(scan_text_for_secret(aws), Some("AWS access key"));

    let gh = concat!("ghp_", "0123456789abcdef0123456789abcdef0123");
    assert_eq!(scan_text_for_secret(gh), Some("GitHub token"));

    let slack = concat!("xoxb-", "1234567890-1234567890-abcdef");
    assert_eq!(scan_text_for_secret(slack), Some("Slack token"));

    let stripe = concat!("sk_live_", "0123456789abcdef01234567");
    assert_eq!(scan_text_for_secret(stripe), Some("Stripe secret key"));

    assert_eq!(scan_text_for_secret("let count = 42;"), None);
    assert_eq!(scan_text_for_secret("AKIA123"), None);
}

#[test]
fn repo_flags_sensitive_key_files_and_staged_diff_secrets() {
    let fixture = support::repo("secret-scan");
    support::write(fixture.path(), "app.rs", "fn main() {}\n");
    support::commit_all(fixture.path(), "init");

    // Sensitive key filenames are flagged (public `.pub` keys are not).
    support::write(fixture.path(), "server.pem", "cert\n");
    support::write(fixture.path(), "deploy.key", "key\n");
    support::write(fixture.path(), "id_rsa", "priv\n");
    support::write(fixture.path(), "id_rsa.pub", "ssh-rsa AAA\n");

    let repo = Repo::open(fixture.path()).expect("open");
    let unstaged = repo.find_unstaged_secret_findings(&[]).expect("unstaged");
    assert!(unstaged.contains(&"server.pem".to_string()), "{unstaged:?}");
    assert!(unstaged.contains(&"deploy.key".to_string()), "{unstaged:?}");
    assert!(unstaged.contains(&"id_rsa".to_string()), "{unstaged:?}");
    assert!(!unstaged.iter().any(|p| p.contains("id_rsa.pub")));

    // Secret added inside a normal source file is caught in the staged diff.
    let fake_gh = concat!(
        "let token = \"",
        "ghp_",
        "0123456789abcdef0123456789abcdef0123\";\n"
    );
    support::write(fixture.path(), "app.rs", fake_gh);
    support::git_ok(fixture.path(), &["add", "app.rs"]);

    let staged = repo.find_staged_secret_findings(&[]).expect("staged");
    assert!(
        staged
            .iter()
            .any(|item| item.contains("GitHub token") && item.contains("app.rs")),
        "{staged:?}"
    );
}
