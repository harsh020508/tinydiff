//! tinydiff core engine.
//!
//! The crate is a small, dependency-light pipeline behind the rail:
//!
//! - [`git`] discovers the repository and parses unified diffs into scopes,
//!   files, hunks and lines; [`patch`] stages, reverts and undoes single hunks
//!   and owns the persistent revert journal.
//! - [`checkpoint`] writes shadow turn snapshots under `refs/tinydiff/*` and
//!   restores them without touching `HEAD`, the index or `git stash`.
//! - [`app`] holds accordion/selection/prompt state, [`event`] runs the threaded
//!   worker and terminal loop, [`watcher`] debounces filesystem events, and
//!   [`ui`] renders the narrow rail plus its header, list, footer and help
//!   overlay.
//! - [`review`] keeps queued review notes per repository, [`highlight`] builds
//!   word-diff spans, and [`clipboard`] copies text with an OSC 52 fallback.
//! - [`session`] keys per-window state and focus IPC, [`launcher`] detects
//!   terminals, spawns detached splits and installs the `tinydiff run` git
//!   shim, and [`signal`] is the fast, protocol-sensitive hook path.
//! - [`agents`] installs and verifies vendor hook integrations, [`push_lock`]
//!   owns the Push Lock marker, managed `pre-push` hook, one-time push token
//!   and command guard, and [`terminal_colors`] detects terminal appearance.
//! - [`theme`] resolves live palettes (including generated upstream themes)
//!   from agent config and OSC 11 replies.
//! - [`gitcmd`] is the one `git` command builder every call site starts from,
//!   so diff prefixes, index locking and locale noise cannot regress locally.

pub mod agents;
pub mod app;
pub mod checkpoint;
pub mod cli;
pub mod clipboard;
pub mod config;
pub mod event;
pub mod export;
pub mod git;
pub mod gitcmd;
pub mod highlight;
pub mod launcher;
pub mod patch;
pub mod push_lock;
pub mod review;
pub mod reviewed;
pub mod secrets;
pub mod session;
pub mod signal;
pub mod terminal_colors;
pub mod theme;
pub mod ui;
pub mod watcher;
