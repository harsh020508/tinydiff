//! tinydiff core engine.
//!
//! Milestone 1 provides the read-only Git engine ([`git`]) and the single-hunk
//! patch layer ([`patch`]). Milestone 2 adds the interactive rail: accordion
//! state ([`app`]), the threaded event loop ([`event`]), the debounced watcher
//! ([`watcher`]), word-diff/syntax tinting ([`highlight`]), clipboard support
//! ([`clipboard`]) and the narrow renderer ([`ui`]). Milestone 3 adds the
//! per-window session layer ([`session`]), the detached terminal launcher
//! ([`launcher`]), the fast hook path ([`signal`]) and the agent adapters
//! ([`agents`]).

pub mod agents;
pub mod app;
pub mod checkpoint;
pub mod clipboard;
pub mod event;
pub mod git;
pub mod highlight;
pub mod launcher;
pub mod patch;
pub mod push_lock;
pub mod review;
pub mod session;
pub mod signal;
pub mod terminal_colors;
pub mod theme;
pub mod ui;
pub mod watcher;
