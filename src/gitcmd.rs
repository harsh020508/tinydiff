//! One shared `git` command builder.
//!
//! Every `git` invocation in the crate starts here, so the flags and
//! environment that keep its output machine-readable are set in exactly one
//! place: user config such as `diff.noprefix` / `diff.mnemonicPrefix` cannot
//! change the headers the diff parser reads, read-only commands never take
//! `.git/index.lock` away from the agent's own `git add`/`git commit`, paths
//! are never C-quoted, and parsed status text is never localized.

use std::path::Path;
use std::process::{Command, Stdio};

/// Diff options that pin the `a/` and `b/` path prefixes (whatever
/// `diff.noprefix` / `diff.mnemonicPrefix` say) and disable external
/// text conversion, so [`crate::git`] always parses and replays the same
/// header shape.
pub const DIFF_OPTIONS: [&str; 3] = ["--src-prefix=a/", "--dst-prefix=b/", "--no-textconv"];

/// A `git` command rooted at `root` with the shared environment.
///
/// Callers append their own arguments (and stdin/stdout wiring) on top.
pub fn command(root: &Path) -> Command {
    let mut command = Command::new("git");
    command
        .current_dir(root)
        .env("GIT_TERMINAL_PROMPT", "0")
        // Read-only porcelain can opportunistically refresh `.git/index`, which
        // collides with the agent's own `git add`/`git commit` index lock.
        .env("GIT_OPTIONAL_LOCKS", "0")
        // Everything below parses git's text, so never localize it.
        .env("LC_ALL", "C")
        .arg("-c")
        .arg("core.quotepath=false")
        .stdin(Stdio::null());
    command
}
