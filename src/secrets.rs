//! Offline, zero-dependency secret pattern scanning for diffs and filenames.
//!
//! Used before staging (`A`) or committing (`g`) to flag private keys and
//! common API token shapes without any network calls.

use std::collections::HashSet;
use std::path::Path;

/// One secret pattern hit in a diff.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecretFinding {
    pub path: String,
    pub kind: &'static str,
}

/// Whether `path` names a sensitive secret or private-key file (excluding `.pub`
/// and `.env` template files).
pub fn is_sensitive_filename(path: &str, extra_patterns: &[String]) -> bool {
    let Some(name) = Path::new(path).file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    if extra_patterns.iter().any(|pattern| {
        crate::config::glob_match(pattern, path) || crate::config::glob_match(pattern, name)
    }) {
        return true;
    }
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".pub") {
        return false;
    }
    if lower.ends_with(".pem")
        || lower.ends_with(".key")
        || matches!(
            lower.as_str(),
            "id_rsa" | "id_ed25519" | "id_ecdsa" | "id_dsa"
        )
    {
        return true;
    }
    if name != ".env" && !name.starts_with(".env.") {
        return false;
    }
    !matches!(
        name,
        ".env.example" | ".env.sample" | ".env.template" | ".env.dist"
    )
}

/// Scan a single line of text for private-key headers or AWS/GitHub/Slack/Stripe tokens.
pub fn scan_text_for_secret(line: &str) -> Option<&'static str> {
    if contains_private_key_header(line) {
        return Some("private key");
    }
    if contains_aws_key(line) {
        return Some("AWS access key");
    }
    if contains_github_token(line) {
        return Some("GitHub token");
    }
    if contains_slack_token(line) {
        return Some("Slack token");
    }
    if contains_stripe_key(line) {
        return Some("Stripe secret key");
    }
    None
}

/// Scan added lines (`+...`) in a unified diff for secrets.
pub fn scan_diff_for_secrets(diff_text: &str) -> Vec<SecretFinding> {
    let mut findings = Vec::new();
    let mut seen: HashSet<(String, &'static str)> = HashSet::new();
    let mut current_path: Option<String> = None;

    for line in diff_text.lines() {
        if let Some(rest) = line.strip_prefix("+++ b/") {
            let trimmed = rest.trim();
            current_path =
                (!trimmed.is_empty() && trimmed != "/dev/null").then(|| trimmed.to_string());
            continue;
        }
        if line.starts_with("+++ ") || line.starts_with("--- ") || line.starts_with("diff --git ") {
            continue;
        }
        if let Some(added) = line.strip_prefix('+') {
            let Some(path) = current_path.as_ref() else {
                continue;
            };
            if let Some(kind) = scan_text_for_secret(added) {
                if seen.insert((path.clone(), kind)) {
                    findings.push(SecretFinding {
                        path: path.clone(),
                        kind,
                    });
                }
            }
        }
    }
    findings
}

fn contains_private_key_header(line: &str) -> bool {
    let Some(start) = line.find("-----BEGIN ") else {
        return false;
    };
    let tail = &line[start + "-----BEGIN ".len()..];
    tail.contains("PRIVATE KEY-----")
}

fn is_boundary(byte: Option<u8>) -> bool {
    byte.is_none_or(|b| !b.is_ascii_alphanumeric() && b != b'_')
}

fn has_prefixed_token(
    line: &str,
    prefix: &str,
    min_tail: usize,
    valid_char: fn(u8) -> bool,
) -> bool {
    let bytes = line.as_bytes();
    let mut offset = 0usize;
    while let Some(pos) = line[offset..].find(prefix) {
        let start = offset + pos;
        let before = start.checked_sub(1).and_then(|i| bytes.get(i).copied());
        if is_boundary(before) {
            let tail = &bytes[start + prefix.len()..];
            let count = tail.iter().take_while(|&&b| valid_char(b)).count();
            let after = tail.get(count).copied();
            if count >= min_tail && is_boundary(after) {
                return true;
            }
        }
        offset = start + prefix.len();
    }
    false
}

fn contains_aws_key(line: &str) -> bool {
    let bytes = line.as_bytes();
    for prefix in ["AKIA", "ASIA"] {
        let mut offset = 0usize;
        while let Some(pos) = line[offset..].find(prefix) {
            let start = offset + pos;
            let before = start.checked_sub(1).and_then(|i| bytes.get(i).copied());
            let tail = &bytes[start + 4..];
            if is_boundary(before)
                && tail.len() >= 16
                && tail[..16]
                    .iter()
                    .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
                && is_boundary(tail.get(16).copied())
            {
                return true;
            }
            offset = start + 4;
        }
    }
    false
}

fn contains_github_token(line: &str) -> bool {
    for prefix in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_", "github_pat_"] {
        if has_prefixed_token(line, prefix, 20, |b| b.is_ascii_alphanumeric() || b == b'_') {
            return true;
        }
    }
    false
}

fn contains_slack_token(line: &str) -> bool {
    for prefix in ["xoxb-", "xoxp-", "xoxa-", "xoxr-", "xoxs-"] {
        if has_prefixed_token(line, prefix, 10, |b| b.is_ascii_alphanumeric() || b == b'-') {
            return true;
        }
    }
    false
}

fn contains_stripe_key(line: &str) -> bool {
    for prefix in ["sk_live_", "rk_live_"] {
        if has_prefixed_token(line, prefix, 16, |b| b.is_ascii_alphanumeric()) {
            return true;
        }
    }
    false
}
