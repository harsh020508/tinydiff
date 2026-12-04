//! Accordion review state, input handling and review actions.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};

use crate::checkpoint;
use crate::clipboard;
use crate::event::{Event, Job, JobAction, JobOutput};
use crate::git::{suggest_commit_message, DiffLine, FileChange, Hunk, PushTarget, Repo, Scope};
use crate::patch::hunk_patch;
use crate::session::{self, Focus, Session};

/// How long a newly touched file keeps its flash highlight.
pub const FLASH: Duration = Duration::from_millis(900);
/// How long an action toast stays visible.
pub const TOAST: Duration = Duration::from_secs(3);
/// Window in which an emptied worktree plus a HEAD advance means "auto-commit".
pub const COMMIT_FLIP_WINDOW: Duration = Duration::from_secs(2);
/// Safety refresh interval when no filesystem event arrives.
pub const IDLE_REFRESH: Duration = Duration::from_millis(1500);
/// Columns moved by `←`/`→`.
pub const PAN_STEP: usize = 4;
/// Columns resized per `[` / `]` native pane-resize step.
pub const RESIZE_STEP: u16 = 4;

/// One logical row of the accordion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    File {
        file: usize,
    },
    Note {
        file: usize,
    },
    Separator,
    Line {
        file: usize,
        hunk: usize,
        line: usize,
    },
    Comment {
        file: usize,
        hunk: usize,
    },
}

impl Row {
    pub fn is_selectable(self) -> bool {
        matches!(self, Row::File { .. } | Row::Line { .. })
    }
}

/// A single terminal line after wrapping; `segment` splits long diff lines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayRow {
    pub row: Row,
    pub index: usize,
    pub segment: usize,
}

/// Aggregate counters for the summary bar.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// Transient footer message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Toast {
    pub text: String,
    pub at: Instant,
    pub error: bool,
}

impl Toast {
    pub fn active(&self) -> bool {
        self.at.elapsed() < TOAST
    }
}

/// What the one-line bottom prompt is collecting.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PromptKind {
    Note,
    ReviewComment {
        file: usize,
        hunk: usize,
    },
    ConfirmRevert {
        file: usize,
        hunk: usize,
    },
    ConfirmRollback {
        selected: usize,
    },
    /// `g`: commit message with an offline ghost suggestion.
    CommitMessage {
        staged: usize,
        suggestion: String,
    },
    /// `A`: confirm stage-all before opening the commit prompt.
    ConfirmStageAllAndCommit {
        count: usize,
        suggestion: String,
    },
    /// `P`: confirm the resolved remote/branch before pushing.
    ConfirmPush {
        target: PushTarget,
    },
    /// `b`: pick a local branch to switch to.
    BranchPicker {
        selected: usize,
    },
    /// Branch switch hit dirty worktree; offer carry via merge.
    ConfirmCarryBranch {
        target: String,
    },
    /// Guard: unignored .env-style file before staging.
    ConfirmStageEnv {
        name: String,
        commit_after: bool,
    },
    /// Guard: staged unignored .env-style file before commit.
    ConfirmCommitEnv {
        name: String,
    },
    /// `/`: live case-insensitive filter by file path.
    Search,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prompt {
    pub kind: PromptKind,
    pub input: String,
}

/// Launch options that shape the initial rail state.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Options {
    pub scope: Scope,
    pub width: Option<u16>,
    pub session: Option<Session>,
    pub follow: bool,
    pub theme: Option<String>,
    /// Explicit `--agent <id>`: the rail paints that agent's theme on frame 1.
    pub agent: Option<String>,
    /// Extra glob patterns for unignored secret paths (from `config.toml`).
    pub extra_env_patterns: Vec<String>,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            scope: Scope::Unreviewed,
            width: None,
            session: None,
            follow: false,
            theme: None,
            agent: None,
            extra_env_patterns: Vec::new(),
        }
    }
}

/// One MRU repository tab, including the view state kept while it is hidden.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tab {
    pub root: PathBuf,
    pub agent: Option<String>,
    pub scope: Scope,
    pub expanded: HashSet<String>,
    pub order: Vec<String>,
    pub selected: usize,
    pub scroll: usize,
    pub pan: usize,
}

impl Tab {
    fn new(root: PathBuf, scope: Scope) -> Self {
        Tab {
            root,
            agent: None,
            scope,
            expanded: HashSet::new(),
            order: Vec::new(),
            selected: 0,
            scroll: 0,
            pan: 0,
        }
    }
}

/// All mutable rail state. Owned by the UI thread only.
pub struct App {
    pub root: PathBuf,
    pub agent: Option<String>,
    pub session: Option<Session>,
    pub follow: bool,
    pub tabs: Vec<Tab>,
    pub tab_boxes: Vec<(u16, u16, u16, usize)>,
    /// Row 2 scope-pill hit boxes: `(left, right, y, scope)`.
    pub scope_boxes: Vec<(u16, u16, u16, Scope)>,
    /// Footer `?` hit box: `(left, right, y)`.
    pub help_box: Option<(u16, u16, u16)>,
    /// Row 2 push-lock pill hit box: `(left, right, y)`.
    pub lock_box: Option<(u16, u16, u16)>,
    /// Footer `N staged · g commit` hit box.
    pub staged_box: Option<(u16, u16, u16)>,
    /// Footer `↑N · P push` hit box.
    pub push_box: Option<(u16, u16, u16)>,
    /// Whether the compact in-app key guide is visible.
    pub help_open: bool,
    pub width_limit: Option<u16>,
    pub scope: Scope,
    pub files: Vec<FileChange>,
    pub rows: Vec<Row>,
    pub display: Vec<DisplayRow>,
    pub selected: usize,
    pub scroll: usize,
    pub pan: usize,
    pub wrap: bool,
    pub ticker: bool,
    pub expanded: HashSet<String>,
    pub order: Vec<String>,
    previous: HashMap<String, FileChange>,
    pub toast: Option<Toast>,
    pub flash: Option<(String, Instant)>,
    pub committed: Option<String>,
    pub prompt: Option<Prompt>,
    pub undo_len: usize,
    /// Per-repository Push Lock state, mirrored from the marker file.
    pub push_locked: bool,
    /// `core.hooksPath` is custom, so no managed `pre-push` hook is installed.
    pub hooks_path_custom: bool,
    /// The existing `pre-push` hook is not a shell script: injecting the
    /// managed block would break it, so the file was left untouched.
    pub hook_unsupported: bool,
    /// Scope of the last applied scan, used to keep notes across a scope hop.
    last_scan_scope: Option<Scope>,
    pub staged_count: usize,
    pub unstaged_count: usize,
    pub ahead_count: usize,
    pub push_target: Option<Result<PushTarget, String>>,
    pub branches: Vec<String>,
    pub current_branch: Option<String>,
    pub unignored_env_paths: Vec<String>,
    pub staged_unignored_env_paths: Vec<String>,
    pub extra_env_patterns: Vec<String>,
    pub turn_rollback_stack: Vec<crate::checkpoint::Checkpoint>,
    pub turn_checkpoints: Vec<crate::checkpoint::Checkpoint>,
    pub latest_turn_label: Option<String>,
    pub latest_turn_oid: Option<String>,
    pub review_queue: crate::review::ReviewQueue,
    pub reviewed: crate::reviewed::ReviewedStore,
    pub quit: bool,
    pub dirty: bool,
    pub pulse: bool,
    pub hit_map: Vec<(u16, u16, usize)>,
    pub last_refresh: Instant,
    /// Automatically resolved agent theme; re-resolved on `Event::ThemeChanged`.
    pub theme: crate::theme::Theme,
    /// Provenance string of the current theme resolution.
    pub theme_source: String,
    /// Parent directories watched for live theme hot-reload.
    theme_watch: Vec<PathBuf>,
    /// Exact config/state files watched for live theme hot-reload.
    theme_watch_files: Vec<PathBuf>,
    /// Optional `--theme` CLI override.
    pub theme_override: Option<String>,
    /// Last unmapped theme toast shown (`(agent, theme_name)`), so it only shows once.
    warned_unmapped_theme: Option<(Option<String>, String)>,
    /// Last slow poll timestamp for terminal dark/light auto-detection.
    last_theme_poll: Instant,
    /// Terminal kind for native pane-resize (`[`/`]`).
    pub terminal: crate::launcher::TerminalKind,
    /// Current agent session ID for multi-session switching.
    pub current_session_id: Option<String>,
    /// Active `/` path filter (case-insensitive substring).
    pub search_query: Option<String>,
    head: Option<String>,
    head_changed_at: Option<Instant>,
    had_dirty: bool,
    pending: bool,
    needs_refresh: bool,
    viewport: usize,
    width: u16,
    pulse_at: Instant,
}

impl App {
    pub fn new(root: PathBuf, options: Options) -> Self {
        let push_locked = crate::push_lock::is_push_locked(&root);
        let hooks_path_custom = crate::push_lock::uses_custom_hooks_path(&root);
        let hook_unsupported = crate::push_lock::has_unsupported_hook(&root);
        let reviewed = crate::reviewed::ReviewedStore::load(&root);
        // Pairing precedence: explicit `--agent`, the launcher's env var, then
        // this window's `focus.json`. Without one of these the rail resolved
        // the `shell` palette and watched no agent config at all, which is why
        // themes appeared broken.
        let agent = options
            .agent
            .clone()
            .or_else(|| std::env::var("TINYDIFF_AGENT").ok())
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty())
            .or_else(|| {
                options
                    .session
                    .as_ref()
                    .and_then(crate::session::read_focus)
                    .filter(|focus| root.as_path() == std::path::Path::new(&focus.repo_root))
                    .map(|focus| focus.agent)
                    // A stale or bogus id (a program name written by an older
                    // build) must never stand in for a real agent.
                    .filter(|value| crate::agents::resolve_alias(value).is_some())
            })
            .map(|value| {
                crate::agents::resolve_alias(&value)
                    .unwrap_or(value.as_str())
                    .to_string()
            });
        let tabs = if options.follow {
            // The first tab carries the agent too: a single-repo rail must show
            // `repo (opencode)` before any focus update arrives.
            let mut tab = Tab::new(root.clone(), options.scope);
            tab.agent = agent.clone();
            vec![tab]
        } else {
            Vec::new()
        };
        let theme_agent = agent.clone();
        let mut app = App {
            root,
            agent,
            session: options.session,
            follow: options.follow,
            tabs,
            tab_boxes: Vec::new(),
            scope_boxes: Vec::new(),
            help_box: None,
            lock_box: None,
            staged_box: None,
            push_box: None,
            help_open: false,
            width_limit: options.width,
            scope: options.scope,
            files: Vec::new(),
            rows: Vec::new(),
            display: Vec::new(),
            selected: 0,
            scroll: 0,
            pan: 0,
            wrap: false,
            ticker: false,
            expanded: HashSet::new(),
            order: Vec::new(),
            previous: HashMap::new(),
            toast: None,
            flash: None,
            committed: None,
            prompt: None,
            undo_len: 0,
            push_locked,
            hooks_path_custom,
            hook_unsupported,
            last_scan_scope: None,
            staged_count: 0,
            unstaged_count: 0,
            ahead_count: 0,
            push_target: None,
            branches: Vec::new(),
            current_branch: None,
            unignored_env_paths: Vec::new(),
            staged_unignored_env_paths: Vec::new(),
            extra_env_patterns: options.extra_env_patterns,
            turn_rollback_stack: Vec::new(),
            turn_checkpoints: Vec::new(),
            latest_turn_label: None,
            latest_turn_oid: None,
            review_queue: crate::review::ReviewQueue::new(),
            reviewed,
            quit: false,
            dirty: true,
            pulse: false,
            hit_map: Vec::new(),
            last_refresh: Instant::now(),
            theme: crate::theme::agent_default(
                theme_agent.as_deref().unwrap_or("shell"),
                crate::theme::Mode::Dark,
            ),
            theme_source: "builtin".to_string(),
            theme_watch: Vec::new(),
            theme_watch_files: Vec::new(),
            theme_override: options.theme,
            warned_unmapped_theme: None,
            last_theme_poll: Instant::now(),
            terminal: crate::launcher::detect(&crate::session::EnvSnapshot::from_process()),
            current_session_id: None,
            search_query: None,
            head: None,
            head_changed_at: None,
            had_dirty: false,
            pending: false,
            needs_refresh: false,
            viewport: 0,
            width: 80,
            pulse_at: Instant::now(),
        };
        // Resolve the real palette before the first frame: the correct theme
        // and its watch list are live from frame 1 instead of after the first
        // focus or theme event.
        app.refresh_theme();
        app
    }

    /// Re-resolve the theme from the paired agent + repo + process env.
    pub fn refresh_theme(&mut self) {
        self.refresh_theme_with(&crate::session::EnvSnapshot::from_process());
    }

    /// Re-resolve against an injected environment (tests + paired re-resolve).
    pub fn refresh_theme_with(&mut self, env: &crate::session::EnvSnapshot) {
        let terminal = crate::terminal_colors::detect(env);
        self.apply_theme(crate::theme::resolve_with_terminal(
            self.agent.as_deref(),
            &self.root,
            env,
            &terminal,
            self.theme_override.as_deref(),
        ));
    }

    /// Install a resolved theme (used by [`Self::refresh_theme`] and tests).
    pub fn apply_theme(&mut self, resolved: crate::theme::Resolved) {
        if self.theme != resolved.theme
            || self.theme_source != resolved.source
            || self.theme_watch != resolved.watch
            || self.theme_watch_files != resolved.watch_files
        {
            self.dirty = true;
        }
        self.theme = resolved.theme;
        self.theme_source = resolved.source;
        self.theme_watch = resolved.watch;
        self.theme_watch_files = resolved.watch_files;
        if let Some(name) = resolved.unmapped {
            let key = (self.agent.clone(), name.clone());
            if self.warned_unmapped_theme.as_ref() != Some(&key) {
                self.warned_unmapped_theme = Some(key);
                self.toast(
                    format!("theme `{name}` is not mapped; using default"),
                    false,
                );
            }
        }
    }

    /// Parent directories watched for live theme hot-reload.
    pub fn theme_watch_dirs(&self) -> Vec<PathBuf> {
        self.theme_watch.clone()
    }

    /// Exact config/state files watched for live theme hot-reload.
    pub fn theme_watch_files(&self) -> Vec<PathBuf> {
        self.theme_watch_files.clone()
    }

    fn uses_terminal_colors(&self) -> bool {
        let lower = self.theme_source.to_ascii_lowercase();
        lower.contains("terminal")
            || lower.contains("ansi")
            || lower.contains("system")
            || lower.contains("auto")
            || lower.contains("builtin")
    }

    pub fn repo_label(&self) -> String {
        self.root
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "repo".to_string())
    }

    pub fn toggle_help(&mut self) {
        self.help_open = !self.help_open;
        self.dirty = true;
    }

    pub fn should_quit(&self) -> bool {
        self.quit
    }

    pub fn take_redraw(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    pub fn counts(&self) -> Counts {
        Counts {
            files: self.files.len(),
            added: self.files.iter().map(FileChange::added).sum(),
            removed: self.files.iter().map(FileChange::removed).sum(),
        }
    }

    pub fn selected_row(&self) -> Option<Row> {
        self.rows.get(self.selected).copied()
    }

    pub fn file(&self, index: usize) -> Option<&FileChange> {
        self.files.get(index)
    }

    pub fn hunk(&self, file: usize, hunk: usize) -> Option<&Hunk> {
        self.files.get(file)?.hunks.get(hunk)
    }

    pub fn diff_line(&self, file: usize, hunk: usize, line: usize) -> Option<&DiffLine> {
        self.hunk(file, hunk)?.lines.get(line)
    }

    /// Hunk addressed by the current selection; a file row addresses its first hunk.
    pub fn hunk_at_selection(&self) -> Option<(usize, usize)> {
        match self.selected_row()? {
            Row::Line { file, hunk, .. } => Some((file, hunk)),
            Row::File { file } => {
                let change = self.files.get(file)?;
                if change.hunks.is_empty() {
                    None
                } else {
                    Some((file, 0))
                }
            }
            Row::Note { .. } | Row::Separator | Row::Comment { .. } => None,
        }
    }

    pub fn is_flashing(&self, path: &str) -> bool {
        self.flash
            .as_ref()
            .is_some_and(|(flashed, at)| flashed == path && at.elapsed() < FLASH)
    }

    pub fn set_viewport(&mut self, rows: usize) {
        self.viewport = rows;
    }

    pub fn gutter_width(&self, file: usize, hunk: usize) -> usize {
        let (start, len) = match self.hunk(file, hunk) {
            Some(hunk) => (
                hunk.new_start.max(hunk.old_start),
                hunk.new_len.max(hunk.old_len),
            ),
            None => (1, 1),
        };
        let digits = start.saturating_add(len).to_string().len();
        digits.clamp(2, 5)
    }

    /// Columns before the code on every row of a diff line: the line number,
    /// a space, the `+`/`-`/` ` sign and its trailing space. Continuation rows
    /// pad to the same width, so one capacity works for every wrapped segment.
    pub fn prefix_width(&self, file: usize, hunk: usize) -> usize {
        self.gutter_width(file, hunk) + 3
    }

    /// Move the selection across selectable rows, skipping separators.
    pub fn move_selection(&mut self, delta: isize) {
        if self.rows.is_empty() || delta == 0 {
            return;
        }
        let mut index = self.selected as isize + delta;
        while index >= 0 && (index as usize) < self.rows.len() {
            if self.rows[index as usize].is_selectable() {
                self.selected = index as usize;
                self.dirty = true;
                return;
            }
            index += delta;
        }
    }

    /// Click a tab or a screen row from the last frame's hit boxes.
    pub fn click(&mut self, x: u16, y: u16) -> Vec<Job> {
        if self.help_open {
            self.help_open = false;
            self.dirty = true;
            return Vec::new();
        }
        if let Some((left, right, row)) = self.help_box {
            if y == row && x >= left && x < right {
                self.help_open = true;
                self.dirty = true;
                return Vec::new();
            }
        }
        if let Some((left, right, row)) = self.lock_box {
            if y == row && x >= left && x < right {
                self.toggle_push_lock();
                return Vec::new();
            }
        }
        if let Some((left, right, row)) = self.staged_box {
            if y == row && x >= left && x < right {
                self.open_commit_prompt();
                return Vec::new();
            }
        }
        if let Some((left, right, row)) = self.push_box {
            if y == row && x >= left && x < right {
                return self.open_push_prompt();
            }
        }
        if let Some(index) = self
            .tab_boxes
            .iter()
            .find(|(left, right, row, _)| y == *row && x >= *left && x < *right)
            .map(|(_, _, _, index)| *index)
        {
            return self.select_tab(index);
        }
        if let Some(scope) = self
            .scope_boxes
            .iter()
            .find(|(left, right, row, _)| y == *row && x >= *left && x < *right)
            .map(|(_, _, _, scope)| *scope)
        {
            let mut jobs = Vec::new();
            self.select_scope(scope, &mut jobs);
            return jobs;
        }
        let Some(index) = self
            .hit_map
            .iter()
            .find(|(top, bottom, _)| y >= *top && y <= *bottom)
            .map(|(_, _, index)| *index)
        else {
            return Vec::new();
        };
        self.selected = index;
        if let Some(Row::File { file }) = self.rows.get(index).copied() {
            self.toggle_fold(file);
        }
        self.dirty = true;
        Vec::new()
    }

    /// Mouse wheel scrolls the viewport without moving the selection.
    pub fn wheel(&mut self, delta: isize) {
        let viewport = self.viewport.max(1);
        let max = self.display.len().saturating_sub(viewport) as isize;
        self.scroll = (self.scroll as isize + delta).clamp(0, max) as usize;
        self.dirty = true;
    }

    pub fn toggle_fold(&mut self, file: usize) {
        let Some(change) = self.files.get(file) else {
            return;
        };
        let path = change.path.clone();
        if !self.expanded.remove(&path) {
            self.expanded.insert(path);
        }
        self.rebuild_rows();
        if let Some(row) = self
            .rows
            .iter()
            .position(|row| matches!(*row, Row::File { file: index } if index == file))
        {
            self.selected = row;
        }
        self.dirty = true;
    }

    /// Recompute the display rows for the current width, wrap and pan.
    pub fn layout(&mut self, width: u16) {
        self.width = width.max(1);
        let inner = crate::ui::inner_width(self.width);
        let mut display = Vec::with_capacity(self.rows.len());
        for (index, row) in self.rows.iter().enumerate() {
            let segments = self.segment_count(*row, inner);
            for segment in 0..segments {
                display.push(DisplayRow {
                    row: *row,
                    index,
                    segment,
                });
            }
        }
        self.display = display;
        self.clamp_scroll();
        self.ensure_visible();
    }

    pub fn ensure_visible(&mut self) {
        if self.viewport == 0 || self.display.is_empty() {
            return;
        }
        let Some(selected) = self.selected_row() else {
            return;
        };
        let Some(position) = self
            .display
            .iter()
            .position(|display| display.row == selected && display.segment == 0)
        else {
            return;
        };
        if position < self.scroll {
            self.scroll = position;
        } else if position >= self.scroll + self.viewport {
            self.scroll = position + 1 - self.viewport;
        }
        self.clamp_scroll();
    }

    fn clamp_scroll(&mut self) {
        let max = self.display.len().saturating_sub(self.viewport.max(1));
        if self.scroll > max {
            self.scroll = max;
        }
    }

    fn segment_count(&self, row: Row, inner: usize) -> usize {
        let Row::Line { file, hunk, line } = row else {
            return 1;
        };
        if !self.wrap {
            return 1;
        }
        let cap = self.line_capacity(file, hunk, inner);
        let Some(content) = self.diff_line(file, hunk, line) else {
            return 1;
        };
        let length = content.content.chars().count();
        if length <= cap {
            1
        } else {
            1 + (length - cap).div_ceil(cap)
        }
    }

    /// Characters of content that fit on one display row.
    pub fn line_capacity(&self, file: usize, hunk: usize, inner: usize) -> usize {
        inner
            .saturating_sub(self.prefix_width(file, hunk) + 1)
            .max(1)
    }

    fn matches_search(&self, path: &str) -> bool {
        match &self.search_query {
            Some(query) if !query.is_empty() => path
                .to_ascii_lowercase()
                .contains(&query.to_ascii_lowercase()),
            _ => true,
        }
    }

    fn rebuild_rows(&mut self) {
        let keep_row = self.selected_row();
        let mut rows = Vec::new();
        for (index, file) in self.files.iter().enumerate() {
            if !self.matches_search(&file.path) {
                continue;
            }
            rows.push(Row::File { file: index });
            if !self.expanded.contains(&file.path) {
                continue;
            }
            if file.hunks.is_empty() {
                rows.push(Row::Note { file: index });
                continue;
            }
            for (hunk_index, hunk) in file.hunks.iter().enumerate() {
                if hunk_index > 0 {
                    rows.push(Row::Separator);
                }
                for line_index in 0..hunk.lines.len() {
                    rows.push(Row::Line {
                        file: index,
                        hunk: hunk_index,
                        line: line_index,
                    });
                }
                if !self
                    .review_queue
                    .get_for_hunk(&self.root, &file.path, &hunk.header())
                    .is_empty()
                {
                    rows.push(Row::Comment {
                        file: index,
                        hunk: hunk_index,
                    });
                }
            }
        }
        self.rows = rows;
        if let Some(prev) = keep_row {
            if let Some(pos) = self.rows.iter().position(|row| *row == prev) {
                self.selected = pos;
            }
        }
        self.clamp_selection();
        self.dirty = true;
    }

    fn clamp_selection(&mut self) {
        if self.rows.is_empty() {
            self.selected = 0;
            self.scroll = 0;
            return;
        }
        if self.selected >= self.rows.len() {
            self.selected = self.rows.len() - 1;
        }
        if self.rows[self.selected].is_selectable() {
            return;
        }
        let next = self
            .rows
            .iter()
            .enumerate()
            .skip(self.selected)
            .find(|(_, row)| row.is_selectable())
            .map(|(index, _)| index);
        let previous = self
            .rows
            .iter()
            .enumerate()
            .take(self.selected)
            .rev()
            .find(|(_, row)| row.is_selectable())
            .map(|(index, _)| index);
        if let Some(index) = next.or(previous) {
            self.selected = index;
        }
    }

    fn selected_file_path(&self) -> Option<String> {
        match self.selected_row()? {
            Row::File { file }
            | Row::Line { file, .. }
            | Row::Note { file }
            | Row::Comment { file, .. } => self.files.get(file).map(|change| change.path.clone()),
            Row::Separator => None,
        }
    }

    fn merge_scan(&mut self, mut files: Vec<FileChange>) {
        let first_scan = self.previous.is_empty() && self.order.is_empty();
        let keep = self.selected_file_path();
        let changed: Vec<String> = files
            .iter()
            .filter(|file| self.previous.get(&file.path) != Some(*file))
            .map(|file| file.path.clone())
            .collect();

        if first_scan {
            if let Some(first) = files.first() {
                self.expanded.insert(first.path.clone());
            }
        } else if !changed.is_empty() {
            for path in changed.iter().rev() {
                self.order.retain(|existing| existing != path);
                self.order.insert(0, path.clone());
            }
            self.expanded = changed.iter().cloned().collect();
            self.flash = Some((changed[0].clone(), Instant::now()));
        }

        for file in &files {
            if !self.order.contains(&file.path) {
                self.order.push(file.path.clone());
            }
        }
        self.order
            .retain(|path| files.iter().any(|file| &file.path == path));
        files.sort_by_key(|file| {
            self.order
                .iter()
                .position(|path| path == &file.path)
                .unwrap_or(usize::MAX)
        });

        self.files = files;
        // Review notes survive a scope switch: a note attached in `Turn` must
        // not disappear just because the rail hopped through `All` or `Commit`.
        // A refresh inside the same scope still prunes vanished files/hunks.
        let scope_switched = self
            .last_scan_scope
            .is_some_and(|previous| previous != self.scope);
        self.last_scan_scope = Some(self.scope);
        if !scope_switched {
            self.review_queue.prune_repo_files(&self.root, &self.files);
        }
        self.previous = self
            .files
            .iter()
            .map(|file| (file.path.clone(), file.clone()))
            .collect();
        self.rebuild_rows();

        if let Some(path) = keep {
            if let Some(file) = self.files.iter().position(|change| change.path == path) {
                if let Some(row) = self
                    .rows
                    .iter()
                    .position(|row| matches!(*row, Row::File { file: index } if index == file))
                {
                    self.selected = row;
                }
            }
        }
        self.clamp_selection();
    }

    fn schedule_refresh(&mut self, jobs: &mut Vec<Job>) {
        if self.pending {
            self.needs_refresh = true;
            return;
        }
        self.pending = true;
        jobs.push(Job {
            root: self.root.clone(),
            scope: self.scope,
            action: JobAction::Refresh,
        });
    }

    fn toast(&mut self, text: impl Into<String>, error: bool) {
        self.toast = Some(Toast {
            text: text.into(),
            at: Instant::now(),
            error,
        });
        self.dirty = true;
    }

    // --- input and job handling ---

    pub fn request_initial_refresh(&mut self) -> Vec<Job> {
        let mut jobs = Vec::new();
        self.schedule_refresh(&mut jobs);
        jobs
    }

    pub fn handle(&mut self, event: Event) -> Vec<Job> {
        if !matches!(event, Event::ThemeChanged) {
            self.dirty = true;
        }
        let mut jobs = Vec::new();
        match event {
            Event::Key(key) => self.on_key(key, &mut jobs),
            Event::Mouse(mouse) => jobs = self.on_mouse(mouse),
            Event::Resize(_, _) => {}
            Event::Fs => self.schedule_refresh(&mut jobs),
            Event::FocusChanged => jobs.extend(self.poll_focus()),
            Event::ThemeChanged => self.refresh_theme(),
            Event::Notice(message) => self.toast(message, true),
            Event::Job(output) => return self.apply_output(*output),
        }
        jobs
    }

    fn on_mouse(&mut self, mouse: MouseEvent) -> Vec<Job> {
        if self.help_open {
            if matches!(mouse.kind, MouseEventKind::Down(MouseButton::Left)) {
                self.help_open = false;
                self.dirty = true;
            }
            return Vec::new();
        }
        match mouse.kind {
            MouseEventKind::ScrollUp => {
                self.wheel(-3);
                Vec::new()
            }
            MouseEventKind::ScrollDown => {
                self.wheel(3);
                Vec::new()
            }
            MouseEventKind::Down(MouseButton::Left) => self.click(mouse.column, mouse.row),
            _ => Vec::new(),
        }
    }

    fn on_key(&mut self, key: KeyEvent, jobs: &mut Vec<Job>) {
        if key.kind == KeyEventKind::Release {
            return;
        }
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            self.quit = true;
            return;
        }
        if self.help_open {
            match key.code {
                KeyCode::Char('?') | KeyCode::Esc | KeyCode::Enter => {
                    self.help_open = false;
                    self.dirty = true;
                }
                _ => {}
            }
            return;
        }
        if self.prompt.is_some() {
            self.on_prompt_key(key, jobs);
            return;
        }
        match key.code {
            KeyCode::Char(ch) if self.follow && ('1'..='4').contains(&ch) => {
                jobs.extend(self.select_tab(ch as usize - '1' as usize));
            }
            KeyCode::Char('?') => self.toggle_help(),
            KeyCode::Char('q') => {
                if let Some(session) = &self.session {
                    let _ = session::record_dismissal(session, &self.root.to_string_lossy());
                }
                self.quit = true;
            }
            KeyCode::Up | KeyCode::Char('k') => self.move_selection(-1),
            KeyCode::Down | KeyCode::Char('j') => self.move_selection(1),
            KeyCode::Char('n') => self.jump_hunk(1),
            KeyCode::Char('p') => self.jump_hunk(-1),
            KeyCode::Char('f') => self.jump_file(1),
            KeyCode::Char('F') => self.jump_file(-1),
            KeyCode::Char('U') => self.jump_next_unreviewed_file(),
            KeyCode::Char('r') => self.toggle_reviewed(),
            KeyCode::Char('@') => self.jump_to_noted_hunk(),
            KeyCode::Char('/') => {
                self.prompt = Some(Prompt {
                    kind: PromptKind::Search,
                    input: self.search_query.clone().unwrap_or_default(),
                });
            }
            KeyCode::Enter => self.activate(),
            KeyCode::Tab => self.cycle_scope(jobs),
            KeyCode::Char('a') => self.start_stage(jobs),
            KeyCode::Char('A') => self.start_stage_all(),
            KeyCode::Char('g') => self.open_commit_prompt(),
            KeyCode::Char('P') => jobs.extend(self.open_push_prompt()),
            KeyCode::Char('b') => self.start_branch_picker(jobs),
            KeyCode::Char('L') => self.toggle_push_lock(),
            KeyCode::Char('x') => self.start_revert(jobs),
            KeyCode::Char('s') => self.save_turn_checkpoint(jobs),
            KeyCode::Char('u') => self.on_undo_key(jobs),
            KeyCode::Char('c') => self.copy_selection(None),
            KeyCode::Char('m') => self.start_review_comment(),
            KeyCode::Char('M') => self.clear_review_comments(),
            KeyCode::Char('S') => self.send_review_comments(),
            KeyCode::Char('R') => self.start_roll_back(),
            KeyCode::Char('C') => {
                self.prompt = Some(Prompt {
                    kind: PromptKind::Note,
                    input: String::new(),
                });
            }
            KeyCode::Char('w') => {
                self.wrap = !self.wrap;
                self.pan = 0;
            }
            KeyCode::Char('z') => {
                self.ticker = !self.ticker;
                self.scroll = 0;
            }
            KeyCode::Left => {
                if !self.wrap {
                    self.pan = self.pan.saturating_sub(PAN_STEP);
                }
            }
            KeyCode::Right => {
                if !self.wrap {
                    self.pan += PAN_STEP;
                }
            }
            KeyCode::Char('[') => self.resize_pane(false),
            KeyCode::Char(']') => self.resize_pane(true),
            KeyCode::Esc => {
                self.toast = None;
                self.pan = 0;
                if self.search_query.take().is_some() {
                    self.rebuild_rows();
                }
            }
            _ => {}
        }
    }

    /// `[` narrower / `]` wider: invoke a native pane-resize command.
    fn resize_pane(&mut self, wider: bool) {
        match crate::launcher::resize_pane(self.terminal, wider, RESIZE_STEP) {
            crate::launcher::PaneResize::Spawn(plan) => {
                let _ = crate::launcher::spawn_resize(&plan);
            }
            crate::launcher::PaneResize::WindowsTerminal => {
                // Windows Terminal has no pane-resize CLI; nudge the user.
                self.toast("Resize pane: Alt+Shift+← / →", false);
            }
            crate::launcher::PaneResize::Unsupported => {}
        }
    }

    fn activate(&mut self) {
        if let Some(Row::File { file }) = self.selected_row() {
            self.toggle_fold(file);
        }
    }

    fn visible_file_indices(&self) -> Vec<usize> {
        self.files
            .iter()
            .enumerate()
            .filter(|(_, file)| self.matches_search(&file.path))
            .map(|(idx, _)| idx)
            .collect()
    }

    fn focus_hunk(&mut self, file: usize, hunk: usize) {
        if let Some(change) = self.files.get(file) {
            self.expanded.insert(change.path.clone());
        }
        self.rebuild_rows();
        if let Some(pos) = self
            .rows
            .iter()
            .position(
                |row| matches!(*row, Row::Line { file: f, hunk: h, .. } if f == file && h == hunk),
            )
            .or_else(|| {
                self.rows
                    .iter()
                    .position(|row| matches!(*row, Row::File { file: f } if f == file))
            })
        {
            self.selected = pos;
        }
        self.dirty = true;
    }

    /// Jump to the next (`delta > 0`) or previous (`delta < 0`) hunk in view.
    fn jump_hunk(&mut self, delta: isize) {
        let mut hunks = Vec::new();
        for file_idx in self.visible_file_indices() {
            for hunk_idx in 0..self.files[file_idx].hunks.len() {
                hunks.push((file_idx, hunk_idx));
            }
        }
        if hunks.is_empty() {
            self.toast("no hunks in view", false);
            return;
        }
        let target_pos = match self.selected_row() {
            Some(Row::Line { file, hunk, .. }) | Some(Row::Comment { file, hunk }) => {
                let cur = hunks
                    .iter()
                    .position(|&(f, h)| f == file && h == hunk)
                    .unwrap_or(0);
                if delta >= 0 {
                    (cur + 1) % hunks.len()
                } else {
                    (cur + hunks.len() - 1) % hunks.len()
                }
            }
            Some(Row::File { file }) => {
                let expanded = self
                    .files
                    .get(file)
                    .is_some_and(|change| self.expanded.contains(&change.path));
                if delta >= 0 {
                    if expanded {
                        if let Some(cur) = hunks.iter().position(|&(f, h)| f == file && h == 0) {
                            (cur + 1) % hunks.len()
                        } else {
                            hunks.iter().position(|&(f, _)| f > file).unwrap_or(0)
                        }
                    } else {
                        hunks.iter().position(|&(f, _)| f >= file).unwrap_or(0)
                    }
                } else {
                    hunks
                        .iter()
                        .rposition(|&(f, _)| f < file)
                        .unwrap_or(hunks.len() - 1)
                }
            }
            _ => {
                if delta >= 0 {
                    0
                } else {
                    hunks.len() - 1
                }
            }
        };
        let (file, hunk) = hunks[target_pos];
        self.focus_hunk(file, hunk);
    }

    /// Jump to the next (`delta > 0`) or previous (`delta < 0`) file header in view.
    fn jump_file(&mut self, delta: isize) {
        let visible = self.visible_file_indices();
        if visible.is_empty() {
            return;
        }
        let cur_file = match self.selected_row() {
            Some(Row::File { file })
            | Some(Row::Line { file, .. })
            | Some(Row::Note { file })
            | Some(Row::Comment { file, .. }) => Some(file),
            _ => None,
        };
        let target_file = match cur_file.and_then(|f| visible.iter().position(|&idx| idx == f)) {
            Some(pos) => {
                let next = if delta >= 0 {
                    (pos + 1) % visible.len()
                } else {
                    (pos + visible.len() - 1) % visible.len()
                };
                visible[next]
            }
            None => visible[0],
        };
        if let Some(pos) = self
            .rows
            .iter()
            .position(|row| matches!(*row, Row::File { file } if file == target_file))
        {
            self.selected = pos;
            self.dirty = true;
        }
    }

    /// Jump to the first hunk in view that has a queued review note.
    fn jump_to_noted_hunk(&mut self) {
        for file_idx in self.visible_file_indices() {
            let change = &self.files[file_idx];
            for (hunk_idx, hunk) in change.hunks.iter().enumerate() {
                if !self
                    .review_queue
                    .get_for_hunk(&self.root, &change.path, &hunk.header())
                    .is_empty()
                {
                    self.focus_hunk(file_idx, hunk_idx);
                    return;
                }
            }
        }
        self.toast("No review notes in this scope", false);
    }

    pub fn is_hunk_reviewed(&self, file: usize, hunk: usize) -> bool {
        let Some(change) = self.files.get(file) else {
            return false;
        };
        let Some(hunk_data) = change.hunks.get(hunk) else {
            return false;
        };
        self.reviewed
            .contains(&crate::reviewed::hunk_hash(&change.path, hunk_data))
    }

    pub fn is_file_reviewed(&self, file: usize) -> bool {
        let Some(change) = self.files.get(file) else {
            return false;
        };
        !change.hunks.is_empty()
            && (0..change.hunks.len()).all(|hunk| self.is_hunk_reviewed(file, hunk))
    }

    fn toggle_reviewed(&mut self) {
        let Some((file, hunk)) = self.hunk_at_selection() else {
            self.toast("no hunk selected", true);
            return;
        };
        let Some(change) = self.files.get(file) else {
            return;
        };
        let Some(hunk_data) = change.hunks.get(hunk) else {
            return;
        };
        let hash = crate::reviewed::hunk_hash(&change.path, hunk_data);
        let marked = self.reviewed.toggle(hash);
        if let Err(err) = self.reviewed.save(&self.root) {
            self.toast(format!("Could not save reviewed mark: {err}"), true);
            return;
        }
        self.dirty = true;
        self.toast(
            if marked {
                "Marked reviewed"
            } else {
                "Marked unreviewed"
            },
            false,
        );
    }

    fn jump_next_unreviewed_file(&mut self) {
        let visible = self.visible_file_indices();
        if visible.is_empty() {
            return;
        }
        let cur_file = match self.selected_row() {
            Some(Row::File { file })
            | Some(Row::Line { file, .. })
            | Some(Row::Note { file })
            | Some(Row::Comment { file, .. }) => Some(file),
            _ => None,
        };
        let start = cur_file
            .and_then(|f| visible.iter().position(|&idx| idx == f))
            .map(|pos| pos + 1)
            .unwrap_or(0);
        for offset in 0..visible.len() {
            let idx = visible[(start + offset) % visible.len()];
            if !self.is_file_reviewed(idx) {
                if let Some(pos) = self
                    .rows
                    .iter()
                    .position(|row| matches!(*row, Row::File { file } if file == idx))
                {
                    self.selected = pos;
                    self.dirty = true;
                }
                return;
            }
        }
        self.toast("All files reviewed", false);
    }

    fn cycle_scope(&mut self, jobs: &mut Vec<Job>) {
        self.select_scope(self.scope.next_scope(), jobs);
    }

    fn select_scope(&mut self, scope: Scope, jobs: &mut Vec<Job>) {
        if self.scope == scope {
            return;
        }
        self.scope = scope;
        self.committed = None;
        self.pan = 0;
        self.schedule_refresh(jobs);
    }

    fn start_stage(&mut self, jobs: &mut Vec<Job>) {
        let Some((file, hunk)) = self.hunk_at_selection() else {
            self.toast("no hunk selected", true);
            return;
        };
        if self.scope == Scope::Staged {
            self.toast("already staged — press x to unstage", false);
            return;
        }
        if self.scope == Scope::LastCommit {
            self.toast("accept applies to unreviewed changes only", true);
            return;
        }
        let Some(change) = self.files.get(file) else {
            return;
        };
        jobs.push(Job {
            root: self.root.clone(),
            scope: self.scope,
            action: JobAction::Stage {
                change: Box::new(change.clone()),
                hunk,
            },
        });
    }

    fn available_unstaged_count(&self) -> usize {
        Repo::open(&self.root)
            .and_then(|repo| repo.changes(Scope::Unreviewed))
            .map(|changes| changes.len())
            .unwrap_or(self.unstaged_count)
    }

    /// Path list used for offline commit-message suggestions.
    fn visible_paths(&self) -> Vec<String> {
        if !self.files.is_empty() {
            return self.files.iter().map(|file| file.path.clone()).collect();
        }
        Repo::open(&self.root)
            .and_then(|repo| repo.staged_paths())
            .unwrap_or_default()
    }

    fn start_stage_all(&mut self) {
        let count = self.available_unstaged_count();
        if count == 0 {
            self.toast("Nothing left to stage", false);
            return;
        }
        if let Some(name) = self.unignored_env_paths.first().cloned() {
            self.prompt = Some(Prompt {
                kind: PromptKind::ConfirmStageEnv {
                    name,
                    commit_after: true,
                },
                input: String::new(),
            });
            self.dirty = true;
            return;
        }
        let paths = self.visible_paths();
        self.prompt = Some(Prompt {
            kind: PromptKind::ConfirmStageAllAndCommit {
                count,
                suggestion: suggest_commit_message(&self.root, Some(&paths)),
            },
            input: String::new(),
        });
        self.dirty = true;
    }

    /// `g`: ask for a commit message once the index is known to be non-empty.
    pub fn open_commit_prompt(&mut self) {
        let staged = match Repo::open(&self.root).and_then(|repo| repo.staged_file_count()) {
            Ok(count) => count,
            Err(_) => self.staged_count,
        };
        if staged == 0 {
            self.toast("Nothing to commit", false);
            return;
        }
        if let Some(name) = self.staged_unignored_env_paths.first().cloned() {
            self.prompt = Some(Prompt {
                kind: PromptKind::ConfirmCommitEnv { name },
                input: String::new(),
            });
            self.dirty = true;
            return;
        }
        self.staged_count = staged;
        let paths = Repo::open(&self.root)
            .and_then(|repo| repo.staged_paths())
            .unwrap_or_default();
        self.prompt = Some(Prompt {
            kind: PromptKind::CommitMessage {
                staged,
                suggestion: suggest_commit_message(&self.root, Some(&paths)),
            },
            input: String::new(),
        });
        self.dirty = true;
    }

    fn start_branch_picker(&mut self, jobs: &mut Vec<Job>) {
        if self.branches.is_empty() {
            jobs.push(Job {
                root: self.root.clone(),
                scope: self.scope,
                action: JobAction::ListBranches,
            });
        } else {
            self.open_branch_picker_from_state();
        }
    }

    fn open_branch_picker_from_state(&mut self) {
        if self.branches.is_empty() {
            self.toast("No local branches yet — create a commit first", false);
            return;
        }
        if self.branches.len() == 1 {
            self.toast(
                format!("Only branch {} exists locally", self.branches[0]),
                false,
            );
            return;
        }
        let selected = self
            .current_branch
            .as_deref()
            .and_then(|cur| self.branches.iter().position(|b| b == cur))
            .unwrap_or(0);
        self.prompt = Some(Prompt {
            kind: PromptKind::BranchPicker { selected },
            input: String::new(),
        });
        self.dirty = true;
    }

    /// `P`: resolve the destination, then ask for an explicit yes.
    pub fn open_push_prompt(&mut self) -> Vec<Job> {
        let target = match self.push_target.clone() {
            Some(Ok(target)) => target,
            Some(Err(error)) => {
                self.toast(error, true);
                return Vec::new();
            }
            None => match Repo::open(&self.root).and_then(|repo| repo.push_preview()) {
                Ok(target) => target,
                Err(error) => {
                    self.toast(error.friendly(), true);
                    return Vec::new();
                }
            },
        };
        self.push_target = Some(Ok(target.clone()));
        self.prompt = Some(Prompt {
            kind: PromptKind::ConfirmPush { target },
            input: String::new(),
        });
        self.dirty = true;
        Vec::new()
    }

    /// `L`: flip the marker and the managed pre-push hook for this repository.
    pub fn toggle_push_lock(&mut self) {
        match crate::push_lock::toggle_push_lock(&self.root) {
            Ok((locked, status)) => {
                self.push_locked = locked;
                self.hook_unsupported = crate::push_lock::has_unsupported_hook(&self.root);
                self.toast(
                    match (locked, status) {
                        (true, crate::push_lock::HookStatus::UnsupportedHook) => {
                            "Push locked — pre-push left untouched (not a shell hook)"
                        }
                        (true, _) => "Push locked — AI blocked (P still pushes)",
                        (false, _) => "Push unlocked",
                    },
                    false,
                );
            }
            Err(error) => self.toast(error.to_string(), true),
        }
    }

    fn start_revert(&mut self, jobs: &mut Vec<Job>) {
        let Some((file, hunk)) = self.hunk_at_selection() else {
            self.toast("no hunk selected", true);
            return;
        };
        if self.scope == Scope::Staged {
            let Some(change) = self.files.get(file) else {
                return;
            };
            jobs.push(Job {
                root: self.root.clone(),
                scope: self.scope,
                action: JobAction::Unstage {
                    change: Box::new(change.clone()),
                    hunk,
                },
            });
            return;
        }
        self.prompt = Some(Prompt {
            kind: PromptKind::ConfirmRevert { file, hunk },
            input: String::new(),
        });
        self.dirty = true;
    }

    fn start_undo(&mut self, jobs: &mut Vec<Job>) {
        if self.undo_len == 0 && self.turn_rollback_stack.is_empty() {
            self.toast("nothing to undo", true);
            return;
        }
        jobs.push(Job {
            root: self.root.clone(),
            scope: self.scope,
            action: JobAction::Undo,
        });
    }

    fn on_undo_key(&mut self, jobs: &mut Vec<Job>) {
        // Turn rollback undo has priority: if the top of the turn rollback
        // stack holds a safety checkpoint, pressing `u` restores the
        // pre-rollback working tree directly (no job needed — the worker
        // thread does not own checkpoint plumbing).
        if let Some(safety) = self.turn_rollback_stack.last().cloned() {
            match self.undo_turn_roll_back(&safety) {
                Ok(()) => jobs.push(Job {
                    root: self.root.clone(),
                    scope: self.scope,
                    action: JobAction::Refresh,
                }),
                Err(error) => self.toast(format!("Undo rollback failed: {error}"), true),
            }
            return;
        }
        self.start_undo(jobs);
    }

    fn undo_turn_roll_back(&mut self, safety: &checkpoint::Checkpoint) -> Result<(), String> {
        match crate::checkpoint::restore_tree_from_oid(&self.root, &safety.oid) {
            Ok(()) => {
                self.turn_rollback_stack.pop();
                self.toast(
                    format!(
                        "Undone rollback — restored {}",
                        safety.oid.chars().take(7).collect::<String>()
                    ),
                    false,
                );
                Ok(())
            }
            Err(e) => Err(e.to_string()),
        }
    }

    fn save_turn_checkpoint(&mut self, jobs: &mut Vec<Job>) {
        match crate::checkpoint::create_checkpoint(&self.root, "manual") {
            Ok(Some(_checkpoint)) => {
                self.toast("Checkpoint saved".to_string(), false);
                // Refresh the diff so the Turn scope shows the new baseline.
                jobs.push(Job {
                    root: self.root.clone(),
                    scope: Scope::Turn,
                    action: JobAction::Refresh,
                });
            }
            Ok(None) => {
                self.toast("No checkpoint — repo busy".to_string(), true);
            }
            Err(e) => {
                self.toast(format!("Checkpoint failed: {e}"), true);
            }
        }
    }

    fn start_roll_back(&mut self) {
        let checkpoints = match crate::checkpoint::list_checkpoints(&self.root) {
            Ok(list) if !list.is_empty() => list,
            Ok(_) => {
                self.toast("No turn checkpoint to roll back to".to_string(), true);
                return;
            }
            Err(e) => {
                self.toast(format!("Checkpoint error: {e}"), true);
                return;
            }
        };
        self.turn_checkpoints = checkpoints;
        self.prompt = Some(Prompt {
            kind: PromptKind::ConfirmRollback { selected: 0 },
            input: String::new(),
        });
        self.dirty = true;
    }

    fn perform_revert(&mut self, file: usize, hunk: usize, jobs: &mut Vec<Job>) {
        let Some(change) = self.files.get(file) else {
            return;
        };
        jobs.push(Job {
            root: self.root.clone(),
            scope: self.scope,
            action: JobAction::Revert {
                change: Box::new(change.clone()),
                hunk,
            },
        });
    }

    fn perform_roll_back(&mut self, selected: usize, jobs: &mut Vec<Job>) {
        let checkpoint = match self.turn_checkpoints.get(selected).cloned() {
            Some(cp) => cp,
            None => match crate::checkpoint::latest_checkpoint(&self.root) {
                Ok(Some(cp)) => cp,
                Ok(None) => {
                    self.toast("No turn checkpoint to roll back to".to_string(), true);
                    return;
                }
                Err(e) => {
                    self.toast(format!("Checkpoint error: {e}"), true);
                    return;
                }
            },
        };
        match crate::checkpoint::rollback_to_checkpoint(&self.root, &checkpoint.oid) {
            Ok(safety_oid) => {
                // Re-read the checkpoint to get the full Checkpoint struct with
                // the safety oid. We store the safety checkpoint on the undo stack.
                let safety_cp = checkpoint::Checkpoint {
                    oid: safety_oid,
                    tree_oid: String::new(),
                    ref_name: String::new(),
                    timestamp_ms: 0,
                    label: "undo".to_string(),
                };
                self.turn_rollback_stack.push(safety_cp);
                self.toast("Rolled back turn — press u to undo".to_string(), false);
                // Refresh diff to show the rolled-back state.
                jobs.push(Job {
                    root: self.root.clone(),
                    scope: self.scope,
                    action: JobAction::Refresh,
                });
            }
            Err(e) => {
                self.toast(format!("Rollback failed: {e}"), true);
            }
        }
    }

    fn on_prompt_key(&mut self, key: KeyEvent, jobs: &mut Vec<Job>) {
        let Some(mut prompt) = self.prompt.take() else {
            return;
        };
        let mut keep = true;
        match prompt.kind.clone() {
            PromptKind::Note => match key.code {
                KeyCode::Esc => keep = false,
                KeyCode::Enter => {
                    keep = false;
                    let note = prompt.input.trim().to_string();
                    let note = if note.is_empty() { None } else { Some(note) };
                    self.copy_selection(note);
                }
                KeyCode::Backspace => {
                    prompt.input.pop();
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    prompt.input.push(ch);
                }
                _ => {}
            },
            PromptKind::ReviewComment { file, hunk } => match key.code {
                KeyCode::Esc => keep = false,
                KeyCode::Enter => {
                    keep = false;
                    self.commit_review_comment(file, hunk, &prompt.input);
                }
                KeyCode::Backspace => {
                    prompt.input.pop();
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    prompt.input.push(ch);
                }
                _ => {}
            },
            PromptKind::ConfirmRevert { file, hunk } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    keep = false;
                    self.perform_revert(file, hunk, jobs);
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => keep = false,
                _ => {}
            },
            PromptKind::ConfirmRollback { mut selected } => match key.code {
                KeyCode::Up | KeyCode::Char('k') => {
                    if !self.turn_checkpoints.is_empty() {
                        selected = (selected + self.turn_checkpoints.len() - 1)
                            % self.turn_checkpoints.len();
                    }
                    prompt.kind = PromptKind::ConfirmRollback { selected };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !self.turn_checkpoints.is_empty() {
                        selected = (selected + 1) % self.turn_checkpoints.len();
                    }
                    prompt.kind = PromptKind::ConfirmRollback { selected };
                }
                KeyCode::Char(ch) if ('1'..='9').contains(&ch) => {
                    let idx = (ch as usize) - ('1' as usize);
                    if idx < self.turn_checkpoints.len() {
                        selected = idx;
                    }
                    prompt.kind = PromptKind::ConfirmRollback { selected };
                }
                KeyCode::Char('y') | KeyCode::Char('Y') | KeyCode::Enter => {
                    keep = false;
                    self.perform_roll_back(selected, jobs);
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => keep = false,
                _ => {}
            },
            PromptKind::CommitMessage {
                staged: _,
                ref suggestion,
            } => match key.code {
                KeyCode::Esc => keep = false,
                KeyCode::Tab | KeyCode::Right if prompt.input.is_empty() => {
                    prompt.input = suggestion.clone();
                }
                KeyCode::Enter => {
                    let message = prompt.input.trim().to_string();
                    if message.is_empty() {
                        self.toast("Commit message required", true);
                    } else {
                        keep = false;
                        jobs.push(Job {
                            root: self.root.clone(),
                            scope: self.scope,
                            action: JobAction::Commit { message },
                        });
                    }
                }
                KeyCode::Backspace => {
                    prompt.input.pop();
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    prompt.input.push(ch);
                }
                _ => {}
            },
            PromptKind::ConfirmStageAllAndCommit {
                count,
                ref suggestion,
            } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    keep = false;
                    jobs.push(Job {
                        root: self.root.clone(),
                        scope: self.scope,
                        action: JobAction::StageAll,
                    });
                    self.prompt = Some(Prompt {
                        kind: PromptKind::CommitMessage {
                            staged: count,
                            suggestion: suggestion.clone(),
                        },
                        input: String::new(),
                    });
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => keep = false,
                _ => {}
            },
            PromptKind::ConfirmPush { .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    keep = false;
                    jobs.push(Job {
                        root: self.root.clone(),
                        scope: self.scope,
                        action: JobAction::Push,
                    });
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => keep = false,
                _ => {}
            },
            PromptKind::BranchPicker { mut selected } => match key.code {
                KeyCode::Esc => keep = false,
                KeyCode::Up | KeyCode::Char('k') => {
                    if !self.branches.is_empty() {
                        selected = (selected + self.branches.len() - 1) % self.branches.len();
                    }
                    prompt.kind = PromptKind::BranchPicker { selected };
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !self.branches.is_empty() {
                        selected = (selected + 1) % self.branches.len();
                    }
                    prompt.kind = PromptKind::BranchPicker { selected };
                }
                KeyCode::Char(ch) if ('1'..='9').contains(&ch) => {
                    let idx = (ch as usize) - ('1' as usize);
                    if idx < self.branches.len() {
                        selected = idx;
                    }
                    prompt.kind = PromptKind::BranchPicker { selected };
                }
                KeyCode::Enter => {
                    keep = false;
                    if let Some(target) = self.branches.get(selected).cloned() {
                        if self.current_branch.as_deref() == Some(target.as_str()) {
                            self.toast(format!("Already on {target}"), false);
                        } else {
                            jobs.push(Job {
                                root: self.root.clone(),
                                scope: self.scope,
                                action: JobAction::SwitchBranch {
                                    target,
                                    carry_changes: false,
                                },
                            });
                        }
                    }
                }
                _ => {}
            },
            PromptKind::ConfirmCarryBranch { ref target } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    keep = false;
                    jobs.push(Job {
                        root: self.root.clone(),
                        scope: self.scope,
                        action: JobAction::SwitchBranch {
                            target: target.clone(),
                            carry_changes: true,
                        },
                    });
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => keep = false,
                _ => {}
            },
            PromptKind::ConfirmStageEnv { commit_after, .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    jobs.push(Job {
                        root: self.root.clone(),
                        scope: self.scope,
                        action: JobAction::StageAll,
                    });
                    if commit_after {
                        let count = self.available_unstaged_count().max(1);
                        let paths = self.visible_paths();
                        self.prompt = Some(Prompt {
                            kind: PromptKind::CommitMessage {
                                staged: count,
                                suggestion: suggest_commit_message(&self.root, Some(&paths)),
                            },
                            input: String::new(),
                        });
                    }
                    keep = false;
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => keep = false,
                _ => {}
            },
            PromptKind::ConfirmCommitEnv { .. } => match key.code {
                KeyCode::Char('y') | KeyCode::Char('Y') => {
                    let staged = self.staged_count.max(1);
                    let paths = Repo::open(&self.root)
                        .and_then(|repo| repo.staged_paths())
                        .unwrap_or_default();
                    self.prompt = Some(Prompt {
                        kind: PromptKind::CommitMessage {
                            staged,
                            suggestion: suggest_commit_message(&self.root, Some(&paths)),
                        },
                        input: String::new(),
                    });
                    keep = false;
                }
                KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => keep = false,
                _ => {}
            },
            PromptKind::Search => match key.code {
                KeyCode::Esc => {
                    keep = false;
                    self.search_query = None;
                    self.rebuild_rows();
                }
                KeyCode::Enter => {
                    keep = false;
                    let trimmed = prompt.input.trim().to_string();
                    self.search_query = if trimmed.is_empty() {
                        None
                    } else {
                        Some(trimmed)
                    };
                    self.rebuild_rows();
                }
                KeyCode::Backspace => {
                    prompt.input.pop();
                    self.search_query = if prompt.input.is_empty() {
                        None
                    } else {
                        Some(prompt.input.clone())
                    };
                    self.rebuild_rows();
                }
                KeyCode::Char(ch) if !key.modifiers.contains(KeyModifiers::CONTROL) => {
                    prompt.input.push(ch);
                    self.search_query = Some(prompt.input.clone());
                    self.rebuild_rows();
                }
                _ => {}
            },
        }
        if keep {
            self.prompt = Some(prompt);
        }
        self.dirty = true;
    }

    /// Target `path:range` label for the review-comment prompt in the footer.
    pub fn prompt_target_label(&self, file: usize, hunk: usize) -> Option<String> {
        let change = self.files.get(file)?;
        let hunk_data = change.hunks.get(hunk)?;
        let (start, end) = hunk_line_range(hunk_data);
        Some(format!("{}:{}", change.path, format_line_range(start, end)))
    }

    fn start_review_comment(&mut self) {
        let Some((file, hunk)) = self.hunk_at_selection() else {
            self.toast("no hunk selected", true);
            return;
        };
        let Some(change) = self.files.get(file) else {
            return;
        };
        let Some(hunk_data) = change.hunks.get(hunk) else {
            return;
        };
        let existing = self
            .review_queue
            .get_for_hunk(&self.root, &change.path, &hunk_data.header())
            .into_iter()
            .next()
            .map(|c| c.comment_text)
            .unwrap_or_default();
        self.prompt = Some(Prompt {
            kind: PromptKind::ReviewComment { file, hunk },
            input: existing,
        });
    }

    fn commit_review_comment(&mut self, file: usize, hunk: usize, raw: &str) {
        let Some(change) = self.files.get(file) else {
            return;
        };
        let Some(hunk_data) = change.hunks.get(hunk) else {
            return;
        };
        let header = hunk_data.header();
        let (start_line, end_line) = hunk_line_range(hunk_data);
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            let had_existing = !self
                .review_queue
                .get_for_hunk(&self.root, &change.path, &header)
                .is_empty();
            self.review_queue
                .remove(&change.path, &header, start_line, end_line);
            self.rebuild_rows();
            if had_existing {
                self.toast("Removed review comment", false);
            }
            return;
        }
        let snippet = hunk_patch(change, hunk).unwrap_or_default();
        self.review_queue.upsert(crate::review::ReviewComment {
            repo: self.root.clone(),
            file_path: change.path.clone(),
            hunk_header: header,
            start_line,
            end_line,
            snippet,
            comment_text: trimmed.to_string(),
        });
        self.rebuild_rows();
        self.toast(
            format!("Queued review comment ({})", self.review_queue.count()),
            false,
        );
    }

    fn clear_review_comments(&mut self) {
        let count = self.review_queue.count_for_repo(&self.root);
        self.review_queue.clear(&self.root);
        self.rebuild_rows();
        self.toast(format!("Cleared {count} review comments"), false);
    }

    fn send_review_comments(&mut self) {
        let count = self.review_queue.count();
        let Some(prompt) = self.review_queue.format_review_prompt() else {
            self.toast("No queued comments — press m on a hunk to add one", false);
            return;
        };
        let env = crate::session::EnvSnapshot::from_process();
        match crate::launcher::send_to_agent_pane(&self.terminal, &prompt, &env) {
            Ok(crate::launcher::SendOutcome::SentToPane) => {
                self.review_queue.clear_all();
                self.rebuild_rows();
                self.toast(format!("Sent {count} comments to agent"), false);
            }
            Ok(crate::launcher::SendOutcome::CopiedToClipboard) => {
                self.review_queue.clear_all();
                self.rebuild_rows();
                self.toast(
                    format!("Copied {count} comments — press Ctrl+V in agent"),
                    false,
                );
            }
            Err(err) => match clipboard::copy(&prompt) {
                Ok(_) => {
                    self.review_queue.clear_all();
                    self.rebuild_rows();
                    self.toast(
                        format!("Copied {count} comments — press Ctrl+V in agent"),
                        false,
                    );
                }
                Err(copy_err) => {
                    self.toast(format!("send failed: {err} ({copy_err})"), true);
                }
            },
        }
    }

    fn copy_selection(&mut self, note: Option<String>) {
        let Some((file, hunk)) = self.hunk_at_selection() else {
            self.toast("no hunk selected", true);
            return;
        };
        let Some(change) = self.files.get(file) else {
            return;
        };
        let Some(hunk_data) = change.hunks.get(hunk) else {
            return;
        };
        let Ok(patch) = hunk_patch(change, hunk) else {
            self.toast("cannot build the hunk patch", true);
            return;
        };
        let (start, end) = hunk_line_range(hunk_data);
        let range = format_line_range(start, end);
        let path = change.path.clone();
        let mut snippet = String::new();
        if let Some(note) = note {
            snippet.push_str(note.trim());
            snippet.push('\n');
        }
        snippet.push('@');
        snippet.push_str(&path);
        snippet.push(':');
        snippet.push_str(&range);
        snippet.push('\n');
        snippet.push_str(&patch);

        match clipboard::copy(&snippet) {
            Ok(backend) => self.toast(format!("copied {path} ({})", backend.label()), false),
            Err(err) => self.toast(format!("clipboard failed: {err}"), true),
        }
    }

    /// Fold a worker response into the rail, including the Aider auto-flip.
    pub fn apply_output(&mut self, output: JobOutput) -> Vec<Job> {
        if output.root != self.root {
            return Vec::new();
        }
        self.dirty = true;
        self.pending = false;
        self.last_refresh = Instant::now();
        self.undo_len = output.undo_len;
        self.staged_count = output.staged_count;
        self.unstaged_count = output.unstaged_count;
        self.ahead_count = output.ahead_count;
        self.push_target = output.push_target;
        self.branches = output.branches;
        self.current_branch = output.current_branch;
        self.unignored_env_paths = output.unignored_env_paths;
        self.staged_unignored_env_paths = output.staged_unignored_env_paths;
        self.latest_turn_label = output.latest_turn_label;
        self.latest_turn_oid = output.latest_turn_oid;
        if let Some(error) = output.error {
            self.toast(error, true);
        } else if let Some(message) = output.message {
            self.toast(message, false);
        }

        let advanced = self.head.is_some() && output.head != self.head;
        if advanced {
            self.head_changed_at = Some(Instant::now());
        }
        self.head = output.head;

        match output.changes {
            Ok(files) => {
                let fresh = output.scope == self.scope;
                if fresh
                    && self.scope == Scope::Unreviewed
                    && files.is_empty()
                    && self.had_dirty
                    && self.head_changed_recently()
                    && self.head.is_some()
                {
                    // Aider-style auto-commit: the worktree emptied right after HEAD moved.
                    self.scope = Scope::LastCommit;
                    self.committed = self.head.as_deref().map(short_sha);
                    self.had_dirty = false;
                    self.merge_scan(Vec::new());
                    self.needs_refresh = true;
                } else if fresh && self.scope == Scope::LastCommit && output.unreviewed_dirty {
                    // New unstaged edits: flip straight back to review mode.
                    self.scope = Scope::Unreviewed;
                    self.committed = None;
                    self.had_dirty = true;
                    self.needs_refresh = true;
                } else if fresh {
                    if self.scope == Scope::Unreviewed {
                        self.had_dirty |= !files.is_empty();
                    }
                    self.merge_scan(files);
                }
            }
            Err(message) => self.toast(message, true),
        }

        let mut jobs = Vec::new();
        if let Some(target) = output.prompt_carry_branch {
            self.prompt = Some(Prompt {
                kind: PromptKind::ConfirmCarryBranch { target },
                input: String::new(),
            });
        } else if output.open_branch_picker {
            self.open_branch_picker_from_state();
        } else if output.open_push_prompt {
            jobs.extend(self.open_push_prompt());
        }
        if self.needs_refresh && !self.pending {
            self.needs_refresh = false;
            self.schedule_refresh(&mut jobs);
        }
        jobs
    }

    /// Clock-driven updates: pulse, flash/toast expiry and the idle safety scan.
    pub fn tick(&mut self) -> Vec<Job> {
        if self.pulse_at.elapsed() >= Duration::from_millis(600) {
            self.pulse = !self.pulse;
            self.pulse_at = Instant::now();
            self.dirty = true;
        }
        if self
            .flash
            .as_ref()
            .is_some_and(|(_, at)| at.elapsed() >= FLASH)
        {
            self.flash = None;
            self.dirty = true;
        }
        if self.toast.as_ref().is_some_and(|toast| !toast.active()) {
            self.toast = None;
            self.dirty = true;
        }

        if self.last_theme_poll.elapsed() >= Duration::from_secs(5) {
            self.last_theme_poll = Instant::now();
            if self.uses_terminal_colors() {
                self.refresh_theme();
            }
        }
        let mut jobs = Vec::new();
        if self.last_refresh.elapsed() >= IDLE_REFRESH && !self.pending {
            self.schedule_refresh(&mut jobs);
        }
        jobs
    }

    // --- multi-session focus ---

    /// Read `focus.json` and hot-swap to the repository the agent moved to.
    pub fn poll_focus(&mut self) -> Vec<Job> {
        let Some(session) = self.session.clone() else {
            return Vec::new();
        };
        // This window's `focus/<key>.json` plus the shared `focus/default.json`;
        // adopt whichever has the newer `updated_at`. (Background-service
        // agents like OpenCode write `default.json`.)
        let primary = session::read_focus(&session);
        let shared = session::read_default_focus(&session);
        let focus = match (primary, shared) {
            (Some(a), Some(b)) => {
                let shell_clobber =
                    b.agent == "shell" && a.agent != "shell" && b.repo_root == a.repo_root;
                if !shell_clobber && b.updated_at > a.updated_at {
                    Some(b)
                } else {
                    Some(a)
                }
            }
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
        let Some(focus) = focus else {
            return Vec::new();
        };
        self.apply_focus(focus)
    }

    /// Apply one focus update, preserving the hidden tab's view state.
    pub fn apply_focus(&mut self, focus: Focus) -> Vec<Job> {
        if !self.follow {
            return Vec::new();
        }
        if let Some(session) = &self.session {
            // Accept this window's key AND updates from the shared `default`
            // window key; `q` dismissal still holds; lockfile window key intact.
            let key_matches =
                session.window_key == focus.window_key || focus.window_key == "default";
            if !key_matches {
                return Vec::new();
            }
            if session::dismissal_active(session, &focus.repo_root) {
                return Vec::new();
            }
        }
        let root = PathBuf::from(&focus.repo_root);

        // Check if we're on the same repo AND session
        let same_repo = root == self.root;
        // Passive `shell` signals on the active repo must not downgrade a paired coding agent.
        let next_agent = if focus.agent == "shell"
            && same_repo
            && self.agent.as_deref().is_some_and(|a| a != "shell")
        {
            self.agent.clone().unwrap_or(focus.agent)
        } else {
            focus.agent
        };
        let same_agent = self.agent.as_deref() == Some(next_agent.as_str());
        let same_session = self.current_session_id.as_ref() == focus.session_id.as_ref();

        if same_repo && same_agent && same_session {
            // No meaningful change, stay put
            return Vec::new();
        }

        if same_repo && !same_session {
            // Same repo but different session: update session_id and agent, reset state
            self.current_session_id = focus.session_id.clone();
            if !same_agent {
                self.agent = Some(next_agent.clone());
                self.dirty = true;
            }
            // Keep the visible tab in sync
            if let Some(tab) = self.tabs.first_mut() {
                if tab.agent.as_deref() != Some(next_agent.as_str()) {
                    tab.agent = Some(next_agent);
                    self.dirty = true;
                }
            }
            // Session or agent switched: re-resolve + retarget theme, refresh diffs
            self.refresh_theme();
            let mut jobs = Vec::new();
            self.schedule_refresh(&mut jobs);
            return jobs;
        }

        if same_repo {
            // Same repo, same session, different agent
            self.agent = Some(next_agent.clone());
            self.dirty = true;
            if let Some(tab) = self.tabs.first_mut() {
                if tab.agent.as_deref() != Some(next_agent.as_str()) {
                    tab.agent = Some(next_agent);
                    self.dirty = true;
                }
            }
            // Agent switched: re-resolve + retarget theme
            self.refresh_theme();
            return Vec::new();
        }

        // Different repo: switch tabs
        self.current_session_id = focus.session_id.clone();
        self.save_tab();
        match self.tabs.iter().position(|tab| tab.root == root) {
            Some(index) => {
                let mut tab = self.tabs.remove(index);
                tab.agent = Some(next_agent);
                self.tabs.insert(0, tab);
            }
            None => {
                let mut tab = Tab::new(root, Scope::Unreviewed);
                tab.agent = Some(next_agent);
                self.tabs.insert(0, tab);
            }
        }
        self.tabs.truncate(4);
        let tab = self.tabs[0].clone();
        self.restore_tab(tab);
        // Agent or repo switched: re-resolve + retarget theme immediately.
        self.refresh_theme();
        let mut jobs = Vec::new();
        self.schedule_refresh(&mut jobs);
        jobs
    }

    /// Switch to the MRU tab at `index` (`1`-`4` or a header click).
    pub fn select_tab(&mut self, index: usize) -> Vec<Job> {
        if !self.follow || index == 0 || index >= self.tabs.len() {
            return Vec::new();
        }
        self.save_tab();
        let tab = self.tabs.remove(index);
        self.tabs.insert(0, tab);
        let tab = self.tabs[0].clone();
        self.restore_tab(tab);
        self.refresh_theme();
        let mut jobs = Vec::new();
        self.schedule_refresh(&mut jobs);
        jobs
    }

    fn save_tab(&mut self) {
        if !self.follow {
            return;
        }
        let Some(tab) = self.tabs.first_mut() else {
            return;
        };
        tab.root = self.root.clone();
        tab.agent = self.agent.clone();
        tab.scope = self.scope;
        tab.expanded = self.expanded.clone();
        tab.order = self.order.clone();
        tab.selected = self.selected;
        tab.scroll = self.scroll;
        tab.pan = self.pan;
    }

    fn restore_tab(&mut self, tab: Tab) {
        self.root = tab.root;
        self.agent = tab.agent;
        self.scope = tab.scope;
        self.expanded = tab.expanded;
        self.order = tab.order;
        self.selected = tab.selected;
        self.scroll = tab.scroll;
        self.pan = tab.pan;
        self.files.clear();
        self.rows.clear();
        self.display.clear();
        self.previous.clear();
        self.search_query = None;
        self.head = None;
        self.head_changed_at = None;
        self.committed = None;
        self.flash = None;
        self.push_locked = crate::push_lock::is_push_locked(&self.root);
        self.hooks_path_custom = crate::push_lock::uses_custom_hooks_path(&self.root);
        self.hook_unsupported = crate::push_lock::has_unsupported_hook(&self.root);
        self.reviewed = crate::reviewed::ReviewedStore::load(&self.root);
        self.staged_count = 0;
        self.unstaged_count = 0;
        self.ahead_count = 0;
        self.push_target = None;
        self.branches.clear();
        self.current_branch = None;
        self.unignored_env_paths.clear();
        self.staged_unignored_env_paths.clear();
        self.turn_checkpoints.clear();
        self.latest_turn_label = None;
        self.latest_turn_oid = None;
        self.lock_box = None;
        self.staged_box = None;
        self.push_box = None;
        self.pending = false;
        self.needs_refresh = false;
        self.dirty = true;
    }

    fn head_changed_recently(&self) -> bool {
        self.head_changed_at
            .is_some_and(|at| at.elapsed() <= COMMIT_FLIP_WINDOW)
    }
}

fn hunk_line_range(hunk: &Hunk) -> (usize, usize) {
    let start = hunk
        .lines
        .iter()
        .filter_map(|line| line.new_lineno)
        .min()
        .unwrap_or(hunk.new_start) as usize;
    let end = hunk
        .lines
        .iter()
        .filter_map(|line| line.new_lineno)
        .max()
        .unwrap_or(start as u32) as usize;
    (start, end)
}

fn format_line_range(start: usize, end: usize) -> String {
    if start == end {
        start.to_string()
    } else {
        format!("{start}-{end}")
    }
}

fn short_sha(sha: &str) -> String {
    sha.chars().take(7).collect()
}
