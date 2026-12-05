//! Threads and message types for the non-blocking rail.
//!
//! Three OS threads keep the UI thread free of Git work and filesystem polling:
//! an input reader, a debounced watcher, and a Git worker that owns the undo
//! stack. Everything reaches the UI as an [`Event`] over one `mpsc` channel.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread;
use std::time::Duration;

use ratatui::crossterm::event::{self, Event as TerminalEvent, KeyEvent, MouseEvent};
use ratatui::DefaultTerminal;

use crate::app::App;
use crate::git::{FileChange, PushTarget, Repo, Scope};
use crate::patch::{revert_hunk, stage_hunk, undo_last, unstage_hunk, UndoStack};
use crate::ui;
use crate::watcher::{self, FocusWatch};

/// UI wake-up interval for pulse, flash and toast expiry.
pub const TICK: Duration = Duration::from_millis(60);

/// Set once SIGTERM/SIGHUP asks the rail to stop.
static TERMINATE: AtomicBool = AtomicBool::new(false);

/// Ask [`run`] to return at the next tick. Called from the signal handler,
/// which may only touch atomics.
pub fn request_terminate() {
    TERMINATE.store(true, Ordering::Relaxed);
}

/// `true` once a termination signal arrived.
pub fn terminate_requested() -> bool {
    TERMINATE.load(Ordering::Relaxed)
}

/// Messages delivered to the UI thread.
pub enum Event {
    Key(KeyEvent),
    Mouse(MouseEvent),
    /// Terminal size changed: re-layout smoothly at every width.
    Resize(u16, u16),
    Fs,
    FocusChanged,
    /// The paired agent changed its theme (or switched agents): re-resolve.
    ThemeChanged,
    Notice(String),
    Job(Box<JobOutput>),
}

/// Work sent to the Git worker thread.
pub struct Job {
    pub root: PathBuf,
    pub scope: Scope,
    pub action: JobAction,
}

/// A read, or a mutation followed by a read.
pub enum JobAction {
    Refresh,
    Stage {
        change: Box<FileChange>,
        hunk: usize,
    },
    Unstage {
        change: Box<FileChange>,
        hunk: usize,
    },
    Revert {
        change: Box<FileChange>,
        hunk: usize,
    },
    Undo,
    /// `A`: stage every tracked and untracked change.
    StageAll,
    /// `g`: commit the current index.
    Commit {
        message: String,
    },
    /// `P`: push after an explicit confirmation.
    Push,
    /// `b`: refresh local branches and open picker.
    ListBranches,
    /// `b`/carry: switch local branch.
    SwitchBranch {
        target: String,
        carry_changes: bool,
    },
}

/// Result of a refresh or review action, already rescanned for the UI.
#[derive(Debug)]
pub struct JobOutput {
    pub root: PathBuf,
    pub scope: Scope,
    pub head: Option<String>,
    pub changes: Result<Vec<FileChange>, String>,
    pub message: Option<String>,
    pub error: Option<String>,
    pub undo_len: usize,
    pub unreviewed_dirty: bool,
    /// Index size for the `N staged · g commit` footer pill.
    pub staged_count: usize,
    /// Unstaged file count used by `A`.
    pub unstaged_count: usize,
    /// Commits waiting to be pushed.
    pub ahead_count: usize,
    /// Resolved push destination, or a friendly reason it is unavailable.
    pub push_target: Option<Result<PushTarget, String>>,
    pub open_push_prompt: bool,
    pub branches: Vec<String>,
    pub current_branch: Option<String>,
    pub unignored_env_paths: Vec<String>,
    pub staged_unignored_env_paths: Vec<String>,
    pub open_branch_picker: bool,
    pub prompt_carry_branch: Option<String>,
    pub latest_turn_label: Option<String>,
    pub latest_turn_oid: Option<String>,
}

/// Run the rail until `q`/`Ctrl+C`.
pub fn run(app: &mut App, terminal: &mut DefaultTerminal) -> io::Result<()> {
    let (events, receiver) = mpsc::channel::<Event>();
    spawn_input(events.clone());
    let jobs = spawn_worker(events.clone(), app.extra_env_patterns.clone());
    // A rail launched by the second of two quick hooks should open the repo
    // that is focused now, not the one whose split happened first.
    if app.follow {
        for job in app.poll_focus() {
            let _ = jobs.send(job);
        }
    }
    let focus = app.session.as_ref().map(|session| FocusWatch {
        dir: session.paths.focus_dir(),
        file_name: format!("{}.json", session.window_key),
    });
    let watch = watcher::spawn(app.root.clone(), focus, events.clone());

    // Universal automatic theme engine: resolve from the paired agent and
    // watch every parent directory that can influence it.
    app.refresh_theme();
    let theme_watch =
        watcher::spawn_theme_watch_targets(app.theme_watch_dirs(), app.theme_watch_files(), events);

    for job in app.request_initial_refresh() {
        let _ = jobs.send(job);
    }

    let mut redraw = true;
    loop {
        if redraw {
            terminal.draw(|frame| ui::draw(frame, app))?;
        }
        // The signal handler only sets a flag, so a `kill` of the rail still
        // returns through the normal path that restores the terminal.
        if app.should_quit() || terminate_requested() {
            break;
        }
        redraw = match receiver.recv_timeout(TICK) {
            Ok(event) => {
                let previous_root = app.root.clone();
                let previous_agent = app.agent.clone();
                let theme_event = matches!(event, Event::ThemeChanged);
                for job in app.handle(event) {
                    let _ = jobs.send(job);
                }
                let root_changed = app.root != previous_root;
                if root_changed {
                    watch.retarget(app.root.clone());
                }
                // Re-resolve + retarget the theme watcher whenever the paired
                // agent or repo switches, or the agent rewrote its theme.
                if root_changed || app.agent != previous_agent || theme_event {
                    if !theme_event {
                        app.refresh_theme();
                    }
                    theme_watch.retarget_targets(app.theme_watch_dirs(), app.theme_watch_files());
                }
                if theme_event {
                    app.take_redraw()
                } else {
                    true
                }
            }
            Err(RecvTimeoutError::Timeout) => {
                for job in app.tick() {
                    let _ = jobs.send(job);
                }
                app.take_redraw()
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
    }
    Ok(())
}

fn spawn_input(events: Sender<Event>) {
    thread::spawn(move || loop {
        match event::read() {
            Ok(TerminalEvent::Key(key)) => {
                if events.send(Event::Key(key)).is_err() {
                    break;
                }
            }
            Ok(TerminalEvent::Mouse(mouse)) => {
                if events.send(Event::Mouse(mouse)).is_err() {
                    break;
                }
            }
            Ok(TerminalEvent::Resize(cols, rows)) => {
                if events.send(Event::Resize(cols, rows)).is_err() {
                    break;
                }
            }
            Ok(TerminalEvent::FocusGained) => {
                if events.send(Event::ThemeChanged).is_err() {
                    break;
                }
            }
            Ok(_) => {}
            Err(_) => break,
        }
    });
}

fn spawn_worker(events: Sender<Event>, extra_env_patterns: Vec<String>) -> Sender<Job> {
    let (jobs, queue) = mpsc::channel::<Job>();
    thread::spawn(move || worker_loop(&queue, &events, &extra_env_patterns));
    jobs
}

fn worker_loop(queue: &Receiver<Job>, events: &Sender<Event>, extra_env_patterns: &[String]) {
    let mut cached: Option<(PathBuf, Repo)> = None;
    let mut undo = UndoStack::new();

    while let Ok(job) = queue.recv() {
        let repository = match open_repo(&mut cached, &job.root) {
            Ok(repo) => repo,
            Err(error) => {
                let output = JobOutput {
                    root: job.root,
                    scope: job.scope,
                    head: None,
                    changes: Err(error.clone()),
                    message: None,
                    error: Some(error),
                    undo_len: undo.len(),
                    unreviewed_dirty: false,
                    staged_count: 0,
                    unstaged_count: 0,
                    ahead_count: 0,
                    push_target: None,
                    open_push_prompt: false,
                    branches: Vec::new(),
                    current_branch: None,
                    unignored_env_paths: Vec::new(),
                    staged_unignored_env_paths: Vec::new(),
                    open_branch_picker: false,
                    prompt_carry_branch: None,
                    latest_turn_label: None,
                    latest_turn_oid: None,
                };
                if events.send(Event::Job(Box::new(output))).is_err() {
                    break;
                }
                continue;
            }
        };

        let mut message = None;
        let mut error = None;
        let mut pushed_label = None;
        let open_push_prompt = false;
        let mut open_branch_picker = false;
        let mut prompt_carry_branch = None;
        match &job.action {
            JobAction::Refresh => {}
            JobAction::Stage { change, hunk } => match stage_hunk(&repository, change, *hunk) {
                Ok(applied) => {
                    message = Some(format!(
                        "staged hunk {} · {}",
                        applied.hunk_index + 1,
                        applied.path
                    ));
                }
                Err(err) => error = Some(err.to_string()),
            },
            JobAction::Unstage { change, hunk } => match unstage_hunk(&repository, change, *hunk) {
                Ok(applied) => {
                    message = Some(format!(
                        "unstaged hunk {} · {}",
                        applied.hunk_index + 1,
                        applied.path
                    ));
                }
                Err(err) => error = Some(err.to_string()),
            },
            JobAction::Revert { change, hunk } => {
                match revert_hunk(&repository, change, *hunk, &mut undo) {
                    Ok(_) => message = Some("Reverted change — press u to undo".to_string()),
                    Err(err) => error = Some(err.to_string()),
                }
            }
            JobAction::Undo => match undo_last(&repository, &mut undo) {
                Ok(Some(action)) => message = Some(format!("restored {}", action.path)),
                // A fresh session has an empty in-memory stack; fall back to the
                // newest persisted journal entry so reverts survive a restart.
                Ok(None) => match crate::patch::restore_latest_journal(&repository) {
                    Ok(Some(action)) => {
                        message = Some(format!("restored {} (journal)", action.path));
                    }
                    Ok(None) => message = Some("nothing to undo".to_string()),
                    Err(err) => error = Some(err.to_string()),
                },
                Err(err) => error = Some(err.to_string()),
            },
            JobAction::StageAll => match repository.stage_all() {
                Ok(0) => message = Some("Nothing left to stage".to_string()),
                Ok(count) => message = Some(format!("Staged {count} files — press g to commit")),
                Err(err) => error = Some(err.friendly()),
            },
            JobAction::Commit {
                message: commit_message,
            } => match repository.commit_staged(commit_message) {
                Ok(short_oid) => message = Some(format!("Committed {short_oid} — press P to push")),
                Err(err) => error = Some(err.friendly()),
            },
            JobAction::Push => match repository.push_preview() {
                Ok(target) => {
                    pushed_label = Some(target.label());
                    match repository.push_current() {
                        Ok(text) => message = Some(text),
                        Err(err) => error = Some(err.friendly()),
                    }
                }
                Err(err) => error = Some(err.friendly()),
            },
            JobAction::ListBranches => {
                open_branch_picker = true;
            }
            JobAction::SwitchBranch {
                target,
                carry_changes,
            } => match repository.switch_branch(target, *carry_changes) {
                Ok(msg) => message = Some(msg),
                Err(err) => {
                    let dirty_count = repository.staged_file_count().unwrap_or(0)
                        + repository
                            .changes(Scope::Unreviewed)
                            .map(|files| files.len())
                            .unwrap_or(0);
                    let target_exists = repository
                        .list_local_branches()
                        .unwrap_or_default()
                        .iter()
                        .any(|b| b == target);
                    if !*carry_changes && dirty_count > 0 && target_exists {
                        prompt_carry_branch = Some(target.clone());
                    } else {
                        error = Some(err.friendly());
                    }
                }
            },
        }

        let changes = repository.changes(job.scope).map_err(|err| err.to_string());
        let unreviewed_dirty = job.scope == Scope::LastCommit
            && repository
                .changes(Scope::Unreviewed)
                .map(|files| !files.is_empty())
                .unwrap_or(false);
        let head = repository.head_oid().ok().flatten();
        let unstaged_count = repository
            .changes(Scope::Unreviewed)
            .map(|files| files.len())
            .unwrap_or(0);
        let staged_count = repository.staged_file_count().unwrap_or(0);
        let push_target = repository.push_preview().map_err(|err| err.friendly());
        let ahead_count = push_target.as_ref().map(|target| target.ahead).unwrap_or(0);
        if let (Some(label), Ok(_)) = (pushed_label, &push_target) {
            message = Some(format!("Pushed to {label}"));
        }
        let branches = repository.list_local_branches().unwrap_or_default();
        let current_branch = repository.current_branch().ok().flatten();
        let unignored_env_paths = repository
            .find_unstaged_secret_findings(extra_env_patterns)
            .unwrap_or_default();
        let staged_unignored_env_paths = repository
            .find_staged_secret_findings(extra_env_patterns)
            .unwrap_or_default();
        let latest_turn = crate::checkpoint::latest_checkpoint(repository.root())
            .ok()
            .flatten();
        let (latest_turn_label, latest_turn_oid) = match latest_turn {
            Some(cp) => (Some(cp.label), Some(cp.oid)),
            None => (None, None),
        };
        let output = JobOutput {
            root: job.root,
            scope: job.scope,
            head,
            changes,
            message,
            error,
            undo_len: undo.len()
                + if undo.is_empty() {
                    crate::patch::journal_len(&repository)
                } else {
                    0
                },
            unreviewed_dirty,
            staged_count,
            unstaged_count,
            ahead_count,
            push_target: Some(push_target),
            open_push_prompt,
            branches,
            current_branch,
            unignored_env_paths,
            staged_unignored_env_paths,
            open_branch_picker,
            prompt_carry_branch,
            latest_turn_label,
            latest_turn_oid,
        };
        if events.send(Event::Job(Box::new(output))).is_err() {
            break;
        }
    }
}

fn open_repo(cached: &mut Option<(PathBuf, Repo)>, root: &Path) -> Result<Repo, String> {
    if let Some((cached_root, repo)) = cached {
        if cached_root == root {
            return Ok(repo.clone());
        }
    }
    let repo = Repo::open(root).map_err(|err| err.to_string())?;
    *cached = Some((root.to_path_buf(), repo.clone()));
    Ok(repo)
}
