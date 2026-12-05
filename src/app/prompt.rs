use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use super::{format_line_range, hunk_line_range, App};
use crate::checkpoint;
use crate::clipboard;
use crate::event::{Job, JobAction};
use crate::git::{suggest_commit_message, PushTarget, Repo, Scope};
use crate::patch::hunk_patch;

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

impl App {
    pub(super) fn start_stage(&mut self, jobs: &mut Vec<Job>) {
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

    pub(super) fn start_stage_all(&mut self) {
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

    pub(super) fn start_branch_picker(&mut self, jobs: &mut Vec<Job>) {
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

    pub(super) fn open_branch_picker_from_state(&mut self) {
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

    pub(super) fn start_revert(&mut self, jobs: &mut Vec<Job>) {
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

    pub(super) fn start_undo(&mut self, jobs: &mut Vec<Job>) {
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

    pub(super) fn on_undo_key(&mut self, jobs: &mut Vec<Job>) {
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

    pub(super) fn save_turn_checkpoint(&mut self, jobs: &mut Vec<Job>) {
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

    pub(super) fn start_roll_back(&mut self) {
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

    pub(super) fn on_prompt_key(&mut self, key: KeyEvent, jobs: &mut Vec<Job>) {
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

    pub(super) fn start_review_comment(&mut self) {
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

    pub(super) fn clear_review_comments(&mut self) {
        let count = self.review_queue.count_for_repo(&self.root);
        self.review_queue.clear(&self.root);
        self.rebuild_rows();
        self.toast(format!("Cleared {count} review comments"), false);
    }

    pub(super) fn send_review_comments(&mut self) {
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
}
