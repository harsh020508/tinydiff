//! Debounced filesystem watcher that respects `.gitignore`, plus a raw
//! low-latency watcher for the window's `focus.json`.
//!
//! One recursive watch on the repo root plus explicit watches on `.git/HEAD`,
//! `.git/index`, `.git/packed-refs` and `.git/refs`. Events are filtered
//! through the repository's ignore rules so `target/`, `node_modules/` and
//! `.git/objects` never flood the UI.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, RwLock};
use std::thread;
use std::time::{Duration, SystemTime};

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

/// Target set for the theme watcher: parent directories + optional file allow-list.
#[derive(Clone, Debug, Default)]
pub struct ThemeWatchTarget {
    pub dirs: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
}

/// Handle for retargeting the theme watcher without restarting threads.
#[derive(Clone, Debug)]
pub struct ThemeWatchHandle {
    commands: Sender<ThemeWatchTarget>,
}

impl ThemeWatchHandle {
    /// Replace the watched parent directories of agent config/state files.
    pub fn retarget(&self, dirs: Vec<PathBuf>) {
        let _ = self.commands.send(ThemeWatchTarget {
            dirs,
            files: Vec::new(),
        });
    }

    /// Replace both the watched directories and the file allow-list.
    pub fn retarget_targets(&self, dirs: Vec<PathBuf>, files: Vec<PathBuf>) {
        let _ = self.commands.send(ThemeWatchTarget { dirs, files });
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
    spawn_theme_watch_targets(dirs, Vec::new(), events)
}

/// Watch agent config/state directories with an optional file allow-list and
/// a 2-second metadata safety poll.
pub fn spawn_theme_watch_targets(
    dirs: Vec<PathBuf>,
    files: Vec<PathBuf>,
    events: Sender<Event>,
) -> ThemeWatchHandle {
    let (commands, receiver) = mpsc::channel::<ThemeWatchTarget>();
    let initial = ThemeWatchTarget { dirs, files };
    thread::spawn(move || theme_watch_loop(initial, receiver, events));
    ThemeWatchHandle { commands }
}

const THEME_POLL_INTERVAL: Duration = Duration::from_secs(2);

fn file_names_for(files: &[PathBuf]) -> Vec<OsString> {
    let mut names: Vec<OsString> = files
        .iter()
        .filter_map(|p| p.file_name().map(|n| n.to_os_string()))
        .collect();
    names.sort();
    names.dedup();
    names
}

fn is_relevant_theme_path(path: &Path, allowed_names: &[OsString]) -> bool {
    if allowed_names.is_empty() {
        return true;
    }
    if let Some(name) = path.file_name() {
        if name == "themes" || allowed_names.iter().any(|n| n == name) {
            return true;
        }
    }
    path.extension().and_then(|e| e.to_str()) == Some("json")
        && path
            .parent()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            == Some("themes")
}

/// Modification time + length per tracked file, used by the safety poll.
type FileSignatures = HashMap<PathBuf, Option<(SystemTime, u64)>>;

fn file_signature(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some((modified, meta.len()))
}

fn snapshot_signatures(files: &[PathBuf]) -> FileSignatures {
    files
        .iter()
        .map(|p| (p.clone(), file_signature(p)))
        .collect()
}

fn theme_watch_loop(
    initial: ThemeWatchTarget,
    commands: mpsc::Receiver<ThemeWatchTarget>,
    events: Sender<Event>,
) {
    let allowed: Arc<RwLock<Vec<OsString>>> = Arc::new(RwLock::new(file_names_for(&initial.files)));
    let allowed_cb = Arc::clone(&allowed);
    // Shared with the debounce callback so a delivered event also advances the
    // poll baseline: the safety poll exists for changes the watcher missed, not
    // for repeating changes it already reported.
    let initial_files = initial.files;
    let tracked: Arc<Mutex<Vec<PathBuf>>> = Arc::new(Mutex::new(initial_files.clone()));
    let tracked_cb = Arc::clone(&tracked);
    let signatures: Arc<Mutex<FileSignatures>> =
        Arc::new(Mutex::new(snapshot_signatures(&initial_files)));
    let signatures_cb = Arc::clone(&signatures);
    let sender = events.clone();
    let mut debouncer = match new_debouncer(
        DEBOUNCE,
        move |result: notify_debouncer_mini::DebounceEventResult| {
            let relevant = match result {
                Ok(debounced) => {
                    let guard = allowed_cb.read().ok();
                    let names = guard.as_deref().map(Vec::as_slice).unwrap_or(&[]);
                    debounced
                        .iter()
                        .any(|ev| is_relevant_theme_path(&ev.path, names))
                }
                Err(_) => true,
            };
            if relevant {
                if let (Ok(files), Ok(mut sigs)) = (tracked_cb.lock(), signatures_cb.lock()) {
                    *sigs = snapshot_signatures(&files);
                }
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
    apply_theme_dirs(&mut debouncer, &mut watched, initial.dirs);

    loop {
        match commands.recv_timeout(THEME_POLL_INTERVAL) {
            Ok(next) => {
                if let Ok(mut guard) = allowed.write() {
                    *guard = file_names_for(&next.files);
                }
                if let (Ok(mut files), Ok(mut sigs)) = (tracked.lock(), signatures.lock()) {
                    *files = next.files;
                    *sigs = snapshot_signatures(&files);
                }
                apply_theme_dirs(&mut debouncer, &mut watched, next.dirs);
            }
            Err(RecvTimeoutError::Timeout) => {
                if let (Ok(files), Ok(mut sigs)) = (tracked.lock(), signatures.lock()) {
                    if !files.is_empty() {
                        let next_sigs = snapshot_signatures(&files);
                        if next_sigs != *sigs {
                            *sigs = next_sigs;
                            let _ = events.send(Event::ThemeChanged);
                        }
                    }
                }
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
    }
}

fn nearest_existing_ancestor(path: &Path) -> Option<PathBuf> {
    let mut cur = path;
    while !cur.as_os_str().is_empty() {
        if cur.is_dir() {
            return Some(cur.to_path_buf());
        }
        cur = cur.parent()?;
    }
    None
}

fn apply_theme_dirs(
    debouncer: &mut notify_debouncer_mini::Debouncer<notify::RecommendedWatcher>,
    watched: &mut Vec<PathBuf>,
    next: Vec<PathBuf>,
) {
    // Watch existing directories, or the nearest existing ancestor so first-time
    // creation of `~/.config/opencode` or `~/.claude/themes` is still observed.
    let mut effective: Vec<PathBuf> = next
        .into_iter()
        .filter(|dir| !dir.as_os_str().is_empty())
        .filter_map(|dir| nearest_existing_ancestor(&dir))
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
    let mut watched = watch_repo(&mut debouncer, &current, &events);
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
                watched = watch_repo(&mut debouncer, &next, &events);
                current = next;
                let _ = events.send(Event::Fs);
            }
        }
    }
}

fn watch_repo(
    debouncer: &mut notify_debouncer_mini::Debouncer<notify::RecommendedWatcher>,
    root: &Path,
    events: &Sender<Event>,
) -> Vec<PathBuf> {
    let mut watched = Vec::new();
    let mut watch_error: Option<String> = None;

    // Walk only non-ignored directories so `node_modules/` and `target/` never
    // consume OS watch handles (e.g. Linux inotify user_watches).
    let walker = ignore::WalkBuilder::new(root)
        .hidden(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    for entry in walker.flatten() {
        if entry.file_type().is_some_and(|ft| ft.is_dir()) {
            let dir = entry.path().to_path_buf();
            match debouncer.watcher().watch(&dir, RecursiveMode::NonRecursive) {
                Ok(()) => watched.push(dir),
                Err(err) if watch_error.is_none() => {
                    watch_error = Some(err.to_string());
                }
                Err(_) => {}
            }
        }
    }
    if let Some(err) = watch_error {
        let _ = events.send(Event::Notice(format!("repo watcher limit hit: {err}")));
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
