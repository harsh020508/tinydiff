//! Footer: thin `─` top border (rendered by `ui::draw`), one-line key hints.
//!
//! Hint segments are assembled by priority and only rendered when they fit
//! completely — never clipped mid-word. Keys are `theme.text`, labels are
//! `theme.text_muted`. Also hosts the `Shift+C` note prompt, revert confirm,
//! toasts, and the `[`/`]` resize hint.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{clip, divider, inner_width, PAD_X};
use crate::app::{App, PromptKind};
use crate::git::Scope;
use crate::theme::Theme;

/// A hint segment: quiet `key` + muted `label`.
struct Hint {
    key: &'static str,
    label: &'static str,
}

/// Hints in drop order: the first entry survives every width that can hold it.
const HINTS: [Hint; 8] = [
    Hint {
        key: "↑↓",
        label: "nav",
    },
    Hint {
        key: "↵",
        label: "fold",
    },
    Hint {
        key: "a",
        label: "accept",
    },
    Hint {
        key: "x",
        label: "revert",
    },
    Hint {
        key: "u",
        label: "undo",
    },
    Hint {
        key: "Tab",
        label: "scope",
    },
    Hint {
        key: "c",
        label: "copy",
    },
    Hint {
        key: "[ ]",
        label: "size",
    },
];
const TICKER_HINTS: [Hint; 1] = [Hint {
    key: "z",
    label: "expand",
}];
const QUIT: Hint = Hint {
    key: "q",
    label: "quit",
};
const SEPARATOR: &str = " · ";

impl Hint {
    fn text(&self) -> String {
        format!("{} {}", self.key, self.label)
    }
}

/// Result of fitting hints to a width.
struct Fitted<'a> {
    chosen: Vec<&'a Hint>,
    /// Nothing but the quit hint fits.
    only_quit: bool,
    /// Even `q quit` doesn't fit; fall back to bare `q`.
    bare_quit: bool,
}

fn fitted(width: usize, ticker: bool) -> Fitted<'static> {
    if width == 0 {
        return Fitted {
            chosen: Vec::new(),
            only_quit: true,
            bare_quit: true,
        };
    }
    let budget = width - 1;
    let hints: &'static [Hint] = if ticker { &TICKER_HINTS } else { &HINTS };
    let reserve = QUIT.text().chars().count() + SEPARATOR.chars().count();
    let mut chosen: Vec<&Hint> = Vec::new();
    let mut used = 0usize;
    for hint in hints {
        let cost = hint.text().chars().count()
            + if chosen.is_empty() {
                0
            } else {
                SEPARATOR.chars().count()
            };
        if used + cost + reserve > budget {
            break;
        }
        used += cost;
        chosen.push(hint);
    }
    if chosen.is_empty() {
        let bare_quit = budget < QUIT.text().chars().count();
        Fitted {
            chosen,
            only_quit: true,
            bare_quit,
        }
    } else {
        Fitted {
            chosen,
            only_quit: false,
            bare_quit: false,
        }
    }
}

/// Flattened hint text for `width`, including leading space; never cuts a word.
pub fn hint_line(width: usize, ticker: bool) -> String {
    if width == 0 {
        return String::new();
    }
    let fit = fitted(width, ticker);
    if fit.only_quit {
        let text = if fit.bare_quit {
            QUIT.key
        } else {
            &QUIT.text()
        };
        return if width > text.chars().count() {
            format!(" {text}")
        } else {
            text.to_string()
        };
    }
    let mut line = String::from(" ");
    let segments: Vec<String> = fit.chosen.iter().map(|h| h.text()).collect();
    line.push_str(&segments.join(SEPARATOR));
    line.push_str(SEPARATOR);
    line.push_str(&QUIT.text());
    line
}

fn clip_tail(text: &str, width: usize) -> String {
    let count = text.chars().count();
    if width == 0 {
        return String::new();
    }
    if count <= width {
        return text.to_string();
    }
    if width == 1 {
        return "…".to_string();
    }
    let tail: String = text.chars().skip(count - (width - 1)).collect();
    format!("…{tail}")
}

fn note_badge_text(notes: usize) -> String {
    if notes == 1 {
        "1 note".to_string()
    } else {
        format!("{notes} notes")
    }
}

/// Fitted hint text when queued review comments exist; never cuts a word mid-way.
pub fn review_hint_line(width: usize, ticker: bool, notes: usize) -> String {
    if notes == 0 {
        return hint_line(width, ticker);
    }
    if width == 0 {
        return String::new();
    }
    let budget = width - 1;
    let badge = note_badge_text(notes);
    let send = Hint {
        key: "S",
        label: "send",
    };
    let reserve = QUIT.text().chars().count() + SEPARATOR.chars().count();

    let mut chosen: Vec<String> = Vec::new();
    let mut used = 0usize;
    let candidates = std::iter::once(badge)
        .chain(std::iter::once(send.text()))
        .chain(if ticker {
            TICKER_HINTS.iter().map(Hint::text).collect::<Vec<_>>()
        } else {
            HINTS.iter().map(Hint::text).collect::<Vec<_>>()
        });
    for seg in candidates {
        let cost = seg.chars().count()
            + if chosen.is_empty() {
                0
            } else {
                SEPARATOR.chars().count()
            };
        if used + cost + reserve > budget {
            break;
        }
        used += cost;
        chosen.push(seg);
    }

    if chosen.is_empty() {
        let text = if budget < QUIT.text().chars().count() {
            QUIT.key.to_string()
        } else {
            QUIT.text()
        };
        if width > text.chars().count() {
            format!(" {text}")
        } else {
            text
        }
    } else {
        format!(" {}{SEPARATOR}{}", chosen.join(SEPARATOR), QUIT.text())
    }
}

/// The subtle, always-clickable help hint at the far right of the footer.
const HELP_HINT: &str = " ? help";
const BARE_HELP: &str = "?";

#[derive(Clone, Copy, PartialEq, Eq)]
enum Pill {
    Staged,
    Push,
}

fn candidate_texts(
    scope: Scope,
    staged: usize,
    ahead: usize,
    notes: usize,
    ticker: bool,
    custom_lock: bool,
    unsupported_hook: bool,
) -> Vec<(String, Option<Pill>)> {
    let mut out = Vec::new();
    if custom_lock {
        // Concise footer notice: the hook is bypassed, only the agent guard
        // and the `tinydiff run` shim protect this repository.
        out.push(("! hooksPath custom".to_string(), None));
    }
    if !custom_lock && unsupported_hook {
        // The user's `pre-push` is a Python/Node/Ruby script: it was left
        // untouched instead of being corrupted with shell code.
        out.push(("! pre-push not shell".to_string(), None));
    }
    if staged > 0 {
        out.push((format!("{staged} staged · g commit"), Some(Pill::Staged)));
    }
    if ahead > 0 {
        out.push((format!("↑{ahead} · P push"), Some(Pill::Push)));
    }
    if notes > 0 {
        out.push((note_badge_text(notes), None));
        out.push(("S send".to_string(), None));
    }
    let hints: &'static [Hint] = if ticker { &TICKER_HINTS } else { &HINTS };
    for hint in hints {
        if scope == Scope::Staged && hint.key == "a" {
            continue;
        }
        if scope == Scope::Staged && hint.key == "x" {
            out.push(("x unstage".to_string(), None));
            continue;
        }
        out.push((hint.text(), None));
    }
    out
}

/// Greedy fit: whole segments only, reserving `q quit` and its separator.
fn fit_candidates(
    width: usize,
    candidates: &[(String, Option<Pill>)],
) -> Vec<(String, Option<Pill>)> {
    let quit_width = QUIT.text().chars().count();
    let separator_width = SEPARATOR.chars().count();
    let has_quit = width >= quit_width;
    let reserve = usize::from(has_quit) * quit_width;
    let mut chosen = Vec::new();
    let mut used = 0usize;
    for candidate in candidates {
        let before = usize::from(!chosen.is_empty()) * separator_width;
        let after = usize::from(has_quit && !chosen.is_empty()) * separator_width;
        let text_width = candidate.0.chars().count();
        if used + before + text_width + after + reserve > width {
            continue;
        }
        used += before + text_width;
        chosen.push(candidate.clone());
    }
    chosen
}

/// Footer text for the workflow pills at `width`, used by width-gate tests.
pub fn workflow_line(width: usize, staged: usize, ahead: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let help = if width >= HELP_HINT.chars().count() {
        HELP_HINT
    } else {
        BARE_HELP
    };
    let budget = width
        .saturating_sub((1 + PAD_X + PAD_X) as usize)
        .saturating_sub(help.chars().count());
    let candidates = candidate_texts(Scope::Unreviewed, staged, ahead, 0, false, false, false);
    let chosen = fit_candidates(budget, &candidates);
    let mut text = String::from(" ");
    for (index, (segment, _)) in chosen.iter().enumerate() {
        if index > 0 {
            text.push_str(SEPARATOR);
        }
        text.push_str(segment);
    }
    if budget >= QUIT.text().chars().count() {
        if !chosen.is_empty() {
            text.push_str(SEPARATOR);
        }
        text.push_str(&QUIT.text());
    }
    let gap = width.saturating_sub(text.chars().count() + help.chars().count());
    text.push_str(&" ".repeat(gap));
    text.push_str(help);
    text
}

/// Colored workflow/hint segments with click boxes written back to `app`.
fn workflow_spans(app: &mut App, width: usize, theme: &Theme, area: Rect) -> Vec<Span<'static>> {
    app.staged_box = None;
    app.push_box = None;
    let candidates = candidate_texts(
        app.scope,
        app.staged_count,
        app.ahead_count,
        app.review_queue.count(),
        app.ticker,
        app.push_locked && app.hooks_path_custom,
        app.push_locked && app.hook_unsupported,
    );
    let chosen = fit_candidates(width, &candidates);
    let key_style = Style::default().fg(theme.text);
    let label_style = Style::default().fg(theme.text_muted);
    let mut spans = vec![Span::raw(" ")];
    let mut offset = 1usize;

    for (index, (text, pill)) in chosen.iter().enumerate() {
        if index > 0 {
            spans.push(Span::styled(SEPARATOR, label_style));
            offset += SEPARATOR.chars().count();
        }
        let style = match pill {
            Some(Pill::Staged) => Style::default().fg(theme.added),
            Some(Pill::Push) => Style::default().fg(theme.accent),
            None => key_style,
        };
        let text_width = text.chars().count();
        if let Some(pill) = pill {
            let left = area.x.saturating_add(2).saturating_add(offset as u16);
            let right = left.saturating_add(text_width as u16);
            let box_value = (left, right, area.y);
            match pill {
                Pill::Staged => app.staged_box = Some(box_value),
                Pill::Push => app.push_box = Some(box_value),
            }
        }
        spans.push(Span::styled(text.clone(), style));
        offset += text_width;
    }

    if width >= QUIT.text().chars().count() {
        if !chosen.is_empty() {
            spans.push(Span::styled(SEPARATOR, label_style));
        }
        spans.push(Span::styled(QUIT.key, key_style));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(QUIT.label, label_style));
    }
    spans
}

fn spans_width(spans: &[Span<'static>]) -> usize {
    spans.iter().map(|span| span.content.chars().count()).sum()
}

fn branch_picker_spans(
    app: &App,
    selected: usize,
    hints_width: usize,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let key_style = Style::default().fg(theme.text);
    let label_style = Style::default().fg(theme.text_muted);
    let selected_style = Style::default()
        .fg(theme.accent)
        .add_modifier(Modifier::BOLD);

    let prefix = if hints_width >= 28 {
        "Branch: "
    } else {
        "Br: "
    };
    let prefix_len = prefix.chars().count();
    let item_budget = hints_width.saturating_sub(prefix_len);
    let mut spans = vec![Span::styled(prefix, label_style)];
    if app.branches.is_empty() || item_budget == 0 {
        return spans;
    }

    let sel = selected.min(app.branches.len() - 1);
    let format_entry = |idx: usize, branch: &str| {
        let star = if app.current_branch.as_deref() == Some(branch) {
            "*"
        } else {
            ""
        };
        if idx < 9 {
            format!("{}:{star}{branch}", idx + 1)
        } else {
            format!("{star}{branch}")
        }
    };

    let selected_raw = format_entry(sel, &app.branches[sel]);
    let selected_text = clip(&selected_raw, item_budget);
    let mut used = selected_text.chars().count();
    let mut window = vec![(sel, selected_text)];

    let mut left = sel;
    let mut right = sel;
    loop {
        let mut grew = false;
        if right + 1 < app.branches.len() {
            let next_idx = right + 1;
            let text = format_entry(next_idx, &app.branches[next_idx]);
            let cost = 2 + text.chars().count();
            if used + cost <= item_budget {
                used += cost;
                window.push((next_idx, text));
                right = next_idx;
                grew = true;
            }
        }
        if left > 0 {
            let prev_idx = left - 1;
            let text = format_entry(prev_idx, &app.branches[prev_idx]);
            let cost = 2 + text.chars().count();
            if used + cost <= item_budget {
                used += cost;
                window.insert(0, (prev_idx, text));
                left = prev_idx;
                grew = true;
            }
        }
        if !grew {
            break;
        }
    }

    for (pos, (idx, text)) in window.into_iter().enumerate() {
        if pos > 0 {
            spans.push(Span::styled("  ", label_style));
        }
        let style = if idx == sel {
            selected_style
        } else if app.current_branch.as_deref() == Some(app.branches[idx].as_str()) {
            key_style
        } else {
            label_style
        };
        spans.push(Span::styled(text, style));
    }
    spans
}

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    app.help_box = None;
    app.staged_box = None;
    app.push_box = None;
    if area.height == 0 || area.width == 0 {
        return;
    }
    let theme = app.theme;
    let inner = inner_width(area.width);
    let help_text = if inner >= HELP_HINT.chars().count() {
        HELP_HINT
    } else {
        BARE_HELP
    };
    let help_width = help_text.chars().count();
    let hints_width = inner.saturating_sub(help_width);
    let key_style = Style::default().fg(theme.text);
    let label_style = Style::default().fg(theme.text_muted);

    let mut spans: Vec<Span<'static>> = Vec::new();
    if let Some(prompt) = &app.prompt {
        match &prompt.kind {
            PromptKind::Note => {
                spans.push(Span::styled("Note", key_style));
                spans.push(Span::styled(" ", label_style));
                spans.push(Span::styled(
                    clip(&prompt.input, hints_width.saturating_sub(5)),
                    key_style,
                ));
                spans.push(Span::styled("▏", key_style));
            }
            PromptKind::ReviewComment { file, hunk } => {
                let target = app
                    .prompt_target_label(*file, *hunk)
                    .map(|label| format!("Comment @{label} > "))
                    .unwrap_or_else(|| "Comment > ".to_string());
                let prefix = if target.chars().count() + 4 <= hints_width {
                    target
                } else {
                    "Comment > ".to_string()
                };
                let prefix_clipped = clip(&prefix, hints_width.saturating_sub(2));
                let input_budget = hints_width.saturating_sub(prefix_clipped.chars().count() + 1);
                spans.push(Span::styled(prefix_clipped, label_style));
                spans.push(Span::styled(
                    clip_tail(&prompt.input, input_budget),
                    key_style,
                ));
                spans.push(Span::styled("▏", key_style));
            }
            PromptKind::ConfirmRevert { .. } => {
                spans.push(Span::styled(
                    clip("revert this hunk? y / n", hints_width),
                    key_style,
                ));
            }
            PromptKind::ConfirmRollback { selected } => {
                let total = app.turn_checkpoints.len();
                let text = if let Some(cp) = app.turn_checkpoints.get(*selected) {
                    let short: String = cp.oid.chars().take(7).collect();
                    let nav = if total > 1 {
                        format!(" [{}/{} ↑↓]", selected + 1, total)
                    } else {
                        String::new()
                    };
                    format!("Rollback to {short} ({}){nav}? [y/N]", cp.label)
                } else {
                    "Rollback entire turn? [y/N]".to_string()
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::CommitMessage { staged, suggestion } => {
                let prefix = format!("Commit message ({staged} files) > ");
                let prefix_clipped = clip(&prefix, hints_width.saturating_sub(2));
                let input_budget = hints_width.saturating_sub(prefix_clipped.chars().count() + 1);
                let value = if prompt.input.is_empty() {
                    format!("{suggestion} [Tab]")
                } else {
                    prompt.input.clone()
                };
                let value_style = if prompt.input.is_empty() {
                    label_style
                } else {
                    key_style
                };
                spans.push(Span::styled(prefix_clipped, label_style));
                spans.push(Span::styled(clip_tail(&value, input_budget), value_style));
                spans.push(Span::styled("▏", key_style));
            }
            PromptKind::ConfirmStageAllAndCommit { count, .. } => {
                spans.push(Span::styled(
                    clip(
                        &format!("Stage all {count} files and save a commit? [y/N]"),
                        hints_width,
                    ),
                    key_style,
                ));
            }
            PromptKind::ConfirmPush { target } => {
                let text = if target.is_new {
                    format!(
                        "Push new branch {} to {}? [y/N]",
                        target.branch, target.remote
                    )
                } else {
                    format!(
                        "Push {} commit(s) to {}? [y/N]",
                        target.ahead,
                        target.label()
                    )
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::BranchPicker { selected } => {
                spans.extend(branch_picker_spans(app, *selected, hints_width, &theme));
            }
            PromptKind::ConfirmCarryBranch { target } => {
                let full = format!("Local changes present — carry them onto {target}? [y/N]");
                let text = if full.chars().count() <= hints_width {
                    full
                } else {
                    format!("Carry changes onto {target}? [y/N]")
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::ConfirmStageEnv { name, .. } => {
                let is_env = name.starts_with(".env") || name.contains("/.env");
                let full = if is_env {
                    format!("Unignored .env file detected ({name}). Stage anyway? [y/N]")
                } else {
                    format!("Secret risk detected ({name}). Stage anyway? [y/N]")
                };
                let text = if full.chars().count() <= hints_width {
                    full
                } else {
                    format!("Secret {name} — stage? [y/N]")
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::ConfirmCommitEnv { name } => {
                let is_env = name.starts_with(".env") || name.contains("/.env");
                let full = if is_env {
                    format!("Warning: {name} is staged and not in .gitignore. Commit anyway? [y/N]")
                } else {
                    format!("Warning: {name} detected in staged diff. Commit anyway? [y/N]")
                };
                let text = if full.chars().count() <= hints_width {
                    full
                } else {
                    format!("Secret {name} staged — commit? [y/N]")
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::Search => {
                let prefix = "/";
                let input_budget = hints_width.saturating_sub(2);
                spans.push(Span::styled(prefix, label_style));
                spans.push(Span::styled(
                    clip_tail(&prompt.input, input_budget),
                    key_style,
                ));
                spans.push(Span::styled("▏", key_style));
            }
        }
    } else if let Some(toast) = app.toast.as_ref().filter(|toast| toast.active()) {
        let color = if toast.error {
            theme.removed
        } else {
            theme.added
        };
        spans.push(Span::styled(
            clip(&toast.text, hints_width),
            Style::default().fg(color),
        ));
    } else {
        spans = workflow_spans(app, hints_width, &theme, area);
    }

    let gap = inner.saturating_sub(spans_width(&spans) + help_width);
    if gap > 0 {
        spans.push(Span::raw(" ".repeat(gap)));
    }
    spans.push(Span::styled(
        help_text,
        if app.help_open {
            Style::default().fg(theme.accent)
        } else {
            label_style
        },
    ));
    if help_text == HELP_HINT {
        let left = area
            .x
            .saturating_add(1 + PAD_X)
            .saturating_add((inner - help_width) as u16);
        app.help_box = Some((left, left.saturating_add(help_width as u16), area.y));
    }

    let mut line_spans = vec![
        divider(&theme, false),
        Span::raw(" ".repeat(PAD_X as usize)),
    ];
    line_spans.extend(spans);
    frame.render_widget(Paragraph::new(Line::from(line_spans)), area);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known() -> Vec<String> {
        let mut out = vec![QUIT.text(), QUIT.key.to_string()];
        for hint in HINTS.iter().chain(TICKER_HINTS.iter()) {
            out.push(hint.text());
            out.push(hint.key.to_string());
            out.push(hint.label.to_string());
        }
        out
    }

    #[test]
    fn hints_fit_every_width_without_splitting_a_word() {
        let known = known();
        for ticker in [false, true] {
            for width in 0..=100usize {
                let line = hint_line(width, ticker);
                assert!(
                    line.chars().count() <= width,
                    "ticker={ticker} width={width}: {line:?}"
                );
                for segment in line.trim().split(SEPARATOR).filter(|part| !part.is_empty()) {
                    assert!(
                        known.iter().any(|k| k == segment),
                        "cut segment {segment:?} in {line:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn hints_drop_by_priority_and_keep_the_exit_key() {
        assert_eq!(hint_line(8, false), " q quit");
        assert_eq!(hint_line(3, false), " q");
        assert_eq!(hint_line(0, false), "");
        assert!(
            hint_line(90, false).ends_with("c copy · [ ] size · q quit"),
            "{}",
            hint_line(90, false)
        );
        assert!(hint_line(90, false).starts_with(" ↑↓ nav · ↵ fold"));
        assert_eq!(hint_line(20, true), " z expand · q quit");
    }

    #[test]
    fn priority_list_matches_spec() {
        let texts: Vec<String> = HINTS.iter().map(|h| h.text()).collect();
        assert_eq!(
            texts,
            vec![
                "↑↓ nav",
                "↵ fold",
                "a accept",
                "x revert",
                "u undo",
                "Tab scope",
                "c copy",
                "[ ] size"
            ]
        );
    }

    #[test]
    fn narrow_footer_renders_without_mid_word_truncation_at_32_42_60() {
        for width in [32usize, 42, 60] {
            let line = hint_line(width, false);
            assert!(line.chars().count() <= width, "width={width}: {line:?}");
            for segment in line.trim().split(SEPARATOR).filter(|part| !part.is_empty()) {
                assert!(
                    known().iter().any(|k| k == segment),
                    "cut segment {segment:?} in {line:?}"
                );
            }
        }
    }

    #[test]
    fn queued_note_footer_avoids_mid_word_truncation_across_widths() {
        let mut allowed = known();
        allowed.push("2 notes".to_string());
        allowed.push("S send".to_string());
        for width in [26usize, 32, 42, 60, 140] {
            let line = review_hint_line(width, false, 2);
            assert!(line.chars().count() <= width, "width={width}: {line:?}");
            for segment in line.trim().split(SEPARATOR).filter(|part| !part.is_empty()) {
                assert!(
                    allowed.iter().any(|k| k == segment),
                    "cut segment {segment:?} in width={width}: {line:?}"
                );
            }
        }
    }

    #[test]
    fn workflow_pills_fit_gate_widths_without_clipping_words() {
        for width in [26usize, 32, 42, 60, 140] {
            let line = workflow_line(width, 12, 3);
            assert!(line.chars().count() <= width, "width={width}: {line:?}");
            assert!(line.ends_with(HELP_HINT), "width={width}: {line:?}");
            let content = line.strip_suffix(HELP_HINT).unwrap_or(&line).trim_end();
            assert!(
                content.contains(QUIT.text().as_str()),
                "width={width}: {line:?}"
            );
            assert!(!content.contains('…'), "width={width}: {line:?}");
            // Whole segments only: no mid-word clipping.
            for token in ["staged", "commit", "push", "quit"] {
                if content.contains(token) {
                    // token is present as part of a full segment, not clipped
                    assert!(
                        !content.contains(&format!("{token}…")),
                        "width={width}: {line:?}"
                    );
                }
            }
            if width >= 42 {
                assert!(
                    content.contains("12 staged · g commit"),
                    "width={width}: {line:?}"
                );
            }
            if width >= 60 {
                assert!(content.contains("↑3 · P push"), "width={width}: {line:?}");
            }
        }
    }
}
