//! Debounced filesystem watcher that respects `.gitignore`, plus a raw
//! low-latency watcher for the window's `focus.json`.
//!
//! One recursive watch on the repo root plus explicit watches on `.git/HEAD`,
//! `.git/index`, `.git/packed-refs` and `.git/refs`. Events are filtered
//! through the repository's ignore rules so `target/`, `node_modules/` and
//! `.git/objects` never flood the UI.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Duration;

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use notify::{RecursiveMode, Watcher};
use notify_debouncer_mini::new_debouncer;

use crate::event::Event;

/// Burst window for editor writes and Git metadata churn.
const DEBOUNCE: Duration = Duration::from_millis(120);

/// Focus file to watch for hot-swaps.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FocusWatch {
    pub dir: PathBuf,
    pub file_name: String,
}

/// Messages the rail sends to its repo watcher.
pub enum WatchCommand {
    Retarget(PathBuf),
}

/// Handle for retargeting the theme watcher without restarting threads.
#[derive(Clone, Debug)]
pub struct ThemeWatchHandle {
    commands: Sender<Vec<PathBuf>>,
}

impl ThemeWatchHandle {
    /// Replace the watched parent directories of agent config/state files.
    pub fn retarget(&self, dirs: Vec<PathBuf>) {
        let _ = self.commands.send(dirs);
    }
}

/// Handle for switching the watched repository without restarting threads.
#[derive(Clone, Debug)]
pub struct WatchHandle {
    commands: Sender<WatchCommand>,
}

impl WatchHandle {
    pub fn retarget(&self, root: PathBuf) {
        let _ = self.commands.send(WatchCommand::Retarget(root));
    }
}

/// Start watching `root` and, optionally, the window focus file.
pub fn spawn(root: PathBuf, focus: Option<FocusWatch>, events: Sender<Event>) -> WatchHandle {
    let (commands, receiver) = mpsc::channel();
    if let Some(focus) = focus {
        spawn_focus(focus, events.clone());
    }
    thread::spawn(move || watch_loop(root, receiver, events));
    WatchHandle { commands }
}

/// Watch the parent directories of the active agent's config/state files.
///
/// Any change (including atomic temp-file + rename writes by OpenCode, Claude,
/// Codex, Gemini, Copilot, Cursor, Droid, Cline and Aider) sends a debounced
/// [`Event::ThemeChanged`]. The directory set can be retargeted when
/// `focus.json` switches agent or repo.
pub fn spawn_theme_watch(dirs: Vec<PathBuf>, events: Sender<Event>) -> ThemeWatchHandle {
    let (commands, receiver) = mpsc::channel::<Vec<PathBuf>>();
    thread::spawn(move || theme_watch_loop(dirs, receiver, events));
    ThemeWatchHandle { commands }
}

fn theme_watch_loop(
    initial: Vec<PathBuf>,
    commands: mpsc::Receiver<Vec<PathBuf>>,
    events: Sender<Event>,
) {
    let sender = events.clone();
    let mut debouncer = match new_debouncer(
        DEBOUNCE,
        move |result: notify_debouncer_mini::DebounceEventResult| {
            // Any activity in a watched theme directory means re-resolve.
            let relevant = match result {
                Ok(debounced) => !debounced.is_empty(),
                Err(_) => true,
            };
            if relevant {
                let _ = sender.send(Event::ThemeChanged);
            }
        },
    ) {
        Ok(debouncer) => debouncer,
        Err(error) => {
            let _ = events.send(Event::Notice(format!("theme watcher unavailable: {error}")));
            return;
        }
    };

    let mut watched: Vec<PathBuf> = Vec::new();
    apply_theme_dirs(&mut debouncer, &mut watched, initial);

    // Block on commands; a `recv_timeout` also lets us... nothing else to do.
    while let Ok(next) = commands.recv() {
        apply_theme_dirs(&mut debouncer, &mut watched, next);
    }
}

fn apply_theme_dirs(
    debouncer: &mut notify_debouncer_mini::Debouncer<notify::RecommendedWatcher>,
    watched: &mut Vec<PathBuf>,
    next: Vec<PathBuf>,
) {
    // Only watch directories that exist; parents that appear later are picked
    // up on the next retarget.
    let mut effective: Vec<PathBuf> = next
        .into_iter()
        .filter(|dir| !dir.as_os_str().is_empty() && dir.is_dir())
        .collect();
    effective.sort();
    effective.dedup();
    if *watched == effective {
        return; // identical retarget: cheap no-op, no re-watch churn
    }
    for path in watched.drain(..) {
        let _ = debouncer.watcher().unwatch(&path);
    }
    for dir in &effective {
        let _ = debouncer.watcher().watch(dir, RecursiveMode::NonRecursive);
    }
    *watched = effective;
}

fn spawn_focus(focus: FocusWatch, events: Sender<Event>) {
    let _ = std::fs::create_dir_all(&focus.dir);
    thread::spawn(move || {
        let path = focus.dir.clone();
        let file_name = focus.file_name.clone();
        let callback_events = events.clone();
        let mut watcher = match notify::recommended_watcher(
            move |result: Result<notify::Event, notify::Error>| {
                let Ok(event) = result else {
                    return;
                };
                if event.paths.iter().any(|candidate| {
                    candidate.file_name().is_some_and(|name| {
                        // Watch this window's `focus/<key>.json` AND the shared
                        // `focus/default.json` (background-service agents).
                        name == file_name.as_str() || name == "default.json"
                    })
                }) {
                    let _ = callback_events.send(Event::FocusChanged);
                }
            },
        ) {
            Ok(watcher) => watcher,
            Err(error) => {
                let _ = events.send(Event::Notice(format!("focus watcher unavailable: {error}")));
                return;
            }
        };
        let _ = watcher.watch(&path, RecursiveMode::NonRecursive);
        loop {
            thread::park();
        }
    });
}

fn watch_loop(root: PathBuf, commands: mpsc::Receiver<WatchCommand>, events: Sender<Event>) {
    let filter = Arc::new(RwLock::new(IgnoreFilter::new(&root)));
    let callback_filter = filter.clone();
    let sender = events.clone();
    let mut debouncer = match new_debouncer(
        DEBOUNCE,
        move |result: notify_debouncer_mini::DebounceEventResult| {
            let relevant = match result {
                Ok(debounced) => {
                    let filter = callback_filter
                        .read()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    debounced
                        .iter()
                        .any(|event| filter.is_relevant(&event.path))
                }
                Err(_) => true,
            };
            if relevant {
                let _ = sender.send(Event::Fs);
            }
        },
    ) {
        Ok(debouncer) => debouncer,
        Err(error) => {
            let _ = events.send(Event::Notice(format!("watcher unavailable: {error}")));
            return;
        }
    };

    let mut current = root;
    let mut watched = watch_repo(&mut debouncer, &current);
    while let Ok(command) = commands.recv() {
        match command {
            WatchCommand::Retarget(next) => {
                if next == current {
                    continue;
                }
                for path in watched.drain(..) {
                    let _ = debouncer.watcher().unwatch(&path);
                }
                {
                    let mut filter = filter
                        .write()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    *filter = IgnoreFilter::new(&next);
                }
                watched = watch_repo(&mut debouncer, &next);
                current = next;
                let _ = events.send(Event::Fs);
            }
        }
    }
}

fn watch_repo(
    debouncer: &mut notify_debouncer_mini::Debouncer<notify::RecommendedWatcher>,
    root: &Path,
) -> Vec<PathBuf> {
    let mut watched = Vec::new();
    if debouncer
        .watcher()
        .watch(root, RecursiveMode::Recursive)
        .is_ok()
    {
        watched.push(root.to_path_buf());
    }
    for git_file in [".git/HEAD", ".git/index", ".git/packed-refs"] {
        let path = root.join(git_file);
        if path.exists()
            && debouncer
                .watcher()
                .watch(&path, RecursiveMode::NonRecursive)
                .is_ok()
        {
            watched.push(path);
        }
    }
    let refs = root.join(".git/refs");
    if refs.is_dir()
        && debouncer
            .watcher()
            .watch(&refs, RecursiveMode::Recursive)
            .is_ok()
    {
        watched.push(refs);
    }
    watched
}

struct IgnoreFilter {
    root: PathBuf,
    matcher: Gitignore,
}

impl IgnoreFilter {
    fn new(root: &Path) -> Self {
        let mut builder = GitignoreBuilder::new(root);
        for candidate in [root.join(".gitignore"), root.join(".git/info/exclude")] {
            if candidate.is_file() {
                let _ = builder.add(candidate);
            }
        }
        IgnoreFilter {
            root: root.to_path_buf(),
            matcher: builder.build().unwrap_or_else(|_| Gitignore::empty()),
        }
    }

    fn is_relevant(&self, path: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(&self.root) else {
            return false;
        };
        let parts: Vec<String> = relative
            .components()
            .map(|component| component.as_os_str().to_string_lossy().into_owned())
            .collect();
        let Some(first) = parts.first() else {
            return false;
        };
        if first == ".git" {
            // Commit/staging metadata only; `.git/objects` stays silent.
            return match parts.get(1).map(String::as_str) {
                None => true,
                Some("HEAD" | "index" | "packed-refs" | "refs") => true,
                Some(_) => false,
            };
        }
        !self
            .matcher
            .matched_path_or_any_parents(path, path.is_dir())
            .is_ignore()
    }
}
