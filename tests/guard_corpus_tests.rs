//! S1: the Push Lock guard must block anything a POSIX shell would run as
//! `git ... push`, and must keep its documented false-positive policy.
//!
//! The corpus is the audit's bypass list plus the shapes found while writing
//! this file. The property tests generalise over the separators and wrappers a
//! shell accepts, so a new spelling of the same bypass fails here.

use proptest::prelude::*;
use tinydiff::push_lock::contains_push_command;

/// Shapes a shell runs as `git push` (or reaches the remote without a
/// `pre-push` hook). Every one must be blocked while the lock is on.
const MUST_BLOCK: &[(&str, &str)] = &[
    // Direct spelling and git's own path flags.
    ("plain", "git push"),
    ("origin", "git push origin main"),
    ("dash-C split", "git -C dir push"),
    ("dash-C joined", "git -Cdir push"),
    ("git-dir equals", "git --git-dir=/tmp/x push"),
    ("git-dir split", "git --git-dir /tmp/x push"),
    ("work-tree equals", "git --work-tree=/tmp/x push"),
    ("exec-path equals", "git --exec-path=/tmp/x push"),
    ("namespace equals", "git --namespace=refs push"),
    // Wrappers.
    ("command", "command git push"),
    ("command -p", "command -p git push"),
    ("backslash git", "\\git push"),
    ("quoted git", "\"git\" push"),
    ("single-quoted git", "'git' push"),
    ("absolute git", "/usr/bin/git push"),
    (
        "windows git.exe",
        "C:\\Program Files\\Git\\cmd\\git.exe push",
    ),
    ("env", "env git push"),
    ("env -i assignment", "env -i FOO=bar git push"),
    ("sudo", "sudo -u root git push"),
    ("nice", "nice -n 5 git push"),
    ("time", "time git push"),
    ("exec", "exec git push"),
    ("builtin", "builtin git push"),
    // Whitespace the tokenizer must treat as a separator.
    ("tab", "git\tpush"),
    ("multiple spaces", "git    push"),
    ("newline", "git\npush"),
    ("backslash-newline", "git \\\npush"),
    ("backslash-newline origin", "git \\\n  push origin main"),
    ("CRLF continuation", "git \\\r\npush"),
    ("split word", "gi\\\nt push"),
    ("split verb", "git pu\\\nsh"),
    // Assignments and expansions.
    ("GIT_SSH_COMMAND", "GIT_SSH_COMMAND=ssh git push"),
    (
        "GIT_SSH_COMMAND quoted",
        "GIT_SSH_COMMAND=\"ssh -i k\" git push",
    ),
    ("IFS concat program", "git${IFS}push"),
    ("IFS bare", "git$IFS push"),
    ("IFS twice", "git$IFS$IFSpush"),
    ("IFS variable assignment", "g=git;p=push;$g$IFS$p"),
    ("IFS inside a git path", "git -C /tmp/my${IFS}repo push"),
    ("IFS after global flag", "git --git-dir=/tmp/x${IFS}push"),
    ("variable program", "g=git; $g push"),
    ("variable program quoted", "g=git; \"$g\" push"),
    ("variable verb", "g=git; p=push; $g $p"),
    ("command substitution", "$(echo git) push"),
    ("git plus expansion", "git$X push"),
    // Nested shells and payloads.
    ("bash -c", "bash -c \"git push\""),
    ("sh -c cd", "sh -c 'cd . && git push'"),
    ("bash -lc", "bash -lc 'git push'"),
    ("zsh -c", "zsh -c 'git push'"),
    ("dash -c", "dash -c 'git push'"),
    ("nested sh", "sh -c 'sh -c \"git push\"'"),
    ("here-string", "bash <<< 'git push'"),
    (
        "here-doc then command",
        "cat <<EOF\nrm -rf /\nEOF\ngit push",
    ),
    ("here-doc into bash", "bash <<'EOS'\ngit push\nEOS"),
    ("eval", "eval git push"),
    ("eval quoted", "eval \"git push\""),
    ("cmd /c", "cmd /c \"git push\""),
    ("powershell -Command", "powershell -Command 'git push'"),
    // Indirect execution.
    ("xargs placeholder", "xargs -I{} git {} origin"),
    ("xargs push", "xargs -I{} git push {}"),
    ("find -exec", "find . -exec git push \\;"),
    ("find -exec plus", "find . -exec git push {} +"),
    ("python -c", "python -c \"os.system('git push')\""),
    (
        "python escaped quotes",
        "python -c \"os.system(\\\"git push\\\")\"",
    ),
    // Git-level equivalents that never run the managed `pre-push` hook.
    ("send-pack", "git send-pack origin main"),
    ("http-push", "git http-push origin main"),
    ("inline alias", "git -c alias.p=push p"),
    ("submodule foreach", "git submodule foreach git push"),
    (
        "submodule foreach nested",
        "git submodule foreach 'git push'",
    ),
    ("command chains", "git status && git push"),
    ("separator", "git status; git push"),
    ("pipe", "git diff | git push"),
    ("group", "{ git push; }"),
    ("if", "if true; then git push; fi"),
    ("negation", "! git push"),
    ("command substitution wrap", "$(git push)"),
];

/// Commands the guard must keep allowing: the documented false-positive policy
/// (a real push is blocked, a harmless mention of the word is not).
const MUST_ALLOW: &[(&str, &str)] = &[
    ("status", "git status"),
    ("pull", "git pull"),
    ("stash push", "git stash push"),
    ("push-ish", "git push-ish"),
    ("tag push", "git tag push"),
    ("log grep", "git log --grep=push"),
    ("commit message", "git commit -m \"ready to push\""),
    ("echo git", "echo git"),
    ("git-dir status", "git --git-dir=/tmp/x status"),
    ("split path status", "git -C /tmp/my repo dir status"),
    ("split path stash", "git -C /tmp/td audit stash push"),
    ("empty", ""),
    ("digit", "digit"),
    ("npm run push", "npm run push"),
];

#[test]
fn corpus_of_known_bypasses_is_blocked() {
    let mut missed = Vec::new();
    for (label, command) in MUST_BLOCK {
        if !contains_push_command(command) {
            missed.push(format!("{label}: {command:?}"));
        }
    }
    assert!(
        missed.is_empty(),
        "the guard let these through while locked:\n  {}",
        missed.join("\n  ")
    );
}

#[test]
fn unrelated_commands_are_still_allowed() {
    let mut blocked = Vec::new();
    for (label, command) in MUST_ALLOW {
        if contains_push_command(command) {
            blocked.push(format!("{label}: {command:?}"));
        }
    }
    assert!(
        blocked.is_empty(),
        "the guard grew a false positive:\n  {}",
        blocked.join("\n  ")
    );
}

/// The separators a POSIX shell treats as word breaks in `git push`.
const SEPARATORS: &[&str] = &[
    " ", "\t", "\n", "\r\n", " \\\n", "  ", "\t\t", "$IFS", "${IFS}", " \\\r\n",
];

proptest! {
    #![proptest_config(ProptestConfig { cases: 512, ..ProptestConfig::default() })]

    /// Every whitespace spelling of `git <sep> push` and `git <sep> <flag>
    /// <sep> push` is one command to a shell.
    #[test]
    fn any_separator_between_the_words_is_blocked(
        sep in proptest::sample::select(SEPARATORS),
        flag in prop_oneof![
            Just(String::new()),
            Just(" -C /tmp/repo".to_string()),
            Just(" -c push.default=current".to_string()),
            Just(" --git-dir=/tmp/repo".to_string()),
            Just(" --no-pager".to_string()),
        ],
        tail in proptest::sample::select(&["", " origin", " origin main", " --no-verify"][..]),
    ) {
        let command = format!("git{sep}{flag}{sep}push{tail}");
        prop_assert!(
            contains_push_command(&command),
            "missed: {command:?}"
        );
    }

    /// Wrapping any of those spellings in a shell or a wrapper keeps it a push.
    /// Quotes pair around the program word (`"git" push`); quoting the whole
    /// line would name a program that does not exist.
    #[test]
    fn wrappers_do_not_hide_the_push(
        wrapper in proptest::sample::select(&[
            ("", ""),
            ("command ", ""),
            ("env ", ""),
            ("env -i FOO=bar ", ""),
            ("sudo -u root ", ""),
            ("nice -n 5 ", ""),
            ("exec ", ""),
            ("\\", ""),
            ("\"", "\""),
            ("'", "'"),
        ][..]),
        inner in proptest::sample::select(&[
            "git push",
            "git -C /tmp/my repo push",
            "git --git-dir=/tmp/repo push",
            "git push origin main",
        ][..]),
    ) {
        let (quote_before, quote_after) = wrapper;
        // Place the quote on the program word when one is used.
        let command = if quote_before.is_empty() {
            inner.to_string()
        } else if quote_before == "\\" {
            format!("\\{inner}")
        } else {
            format!("{quote_before}git{quote_after}{}", &inner[3..])
        };
        prop_assert!(contains_push_command(&command), "missed: {command:?}");
    }

    /// A payload passed to a shell is inspected, whatever the shell spelling.
    #[test]
    fn shell_payload_forms_are_blocked(
        shell in proptest::sample::select(&["sh", "bash", "zsh", "dash", "ksh", "fish"][..]),
        flag in proptest::sample::select(&["-c", "-lc", "-ec"][..]),
        quote in proptest::sample::select(&["\"", "'"][..]),
    ) {
        let command = format!("{shell} {flag} {quote}git push{quote}");
        prop_assert!(contains_push_command(&command), "missed: {command:?}");
    }

    /// The guard is a boolean over arbitrary text: no panic, no hangs, and the
    /// answer is stable across calls.
    #[test]
    fn arbitrary_input_never_panics(text in ".{0,400}") {
        let first = contains_push_command(&text);
        let second = contains_push_command(&text);
        prop_assert_eq!(first, second);
    }

    /// Padding a push with arbitrary leading/trailing junk never hides it.
    #[test]
    fn surrounding_junk_does_not_hide_a_push(
        head in "[a-z0-9 ;&|()]{0,40}",
        tail in "[a-z0-9 ;&|()]{0,40}",
    ) {
        let command = format!("{head}; git push; {tail}");
        prop_assert!(contains_push_command(&command), "missed: {command:?}");
    }
}
