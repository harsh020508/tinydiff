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

/// Colored hint segments: `theme.text` key + `theme.text_muted` label.
fn hint_spans(width: usize, ticker: bool, theme: &Theme) -> Vec<Span<'static>> {
    let key_style = Style::default().fg(theme.text);
    let label_style = Style::default().fg(theme.text_muted);
    let fit = fitted(width, ticker);
    let mut spans = vec![Span::raw(" ")];
    let mut first = true;

    let push = |spans: &mut Vec<Span<'static>>, hint: &Hint, first: &mut bool| {
        if !*first {
            spans.push(Span::styled(SEPARATOR, label_style));
        }
        spans.push(Span::styled(hint.key, key_style));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(hint.label, label_style));
        *first = false;
    };

    if fit.only_quit {
        let text = if fit.bare_quit {
            QUIT.key.to_string()
        } else {
            QUIT.text()
        };
        spans.push(Span::styled(text, key_style));
        return spans;
    }
    for hint in &fit.chosen {
        push(&mut spans, hint, &mut first);
    }
    push(&mut spans, &QUIT, &mut first);
    spans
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

#[derive(Clone, Copy, PartialEq, Eq)]
enum PillAction {
    None,
    Staged,
    Push,
}

enum Seg {
    Badge(String, PillAction),
    KeyLabel(&'static str, &'static str, PillAction),
}

impl Seg {
    fn width(&self) -> usize {
        match self {
            Seg::Badge(s, _) => s.chars().count(),
            Seg::KeyLabel(k, l, _) => k.chars().count() + 1 + l.chars().count(),
        }
    }

    fn text(&self) -> String {
        match self {
            Seg::Badge(s, _) => s.clone(),
            Seg::KeyLabel(k, l, _) => format!("{k} {l}"),
        }
    }

    fn action(&self) -> PillAction {
        match self {
            Seg::Badge(_, a) | Seg::KeyLabel(_, _, a) => *a,
        }
    }
}

fn build_extra_pool(ticker: bool, staged: usize, ahead: usize, notes: usize) -> Vec<Seg> {
    let mut pool = Vec::new();
    if staged > 0 {
        pool.push(Seg::Badge(format!("{staged} staged"), PillAction::Staged));
        pool.push(Seg::KeyLabel("g", "commit", PillAction::Staged));
    }
    if ahead > 0 {
        pool.push(Seg::Badge(format!("↑{ahead}"), PillAction::Push));
        pool.push(Seg::KeyLabel("P", "push", PillAction::Push));
    }
    if notes > 0 {
        pool.push(Seg::Badge(note_badge_text(notes), PillAction::None));
        pool.push(Seg::KeyLabel("S", "send", PillAction::None));
    }
    let base: &'static [Hint] = if ticker { &TICKER_HINTS } else { &HINTS };
    for h in base {
        pool.push(Seg::KeyLabel(h.key, h.label, PillAction::None));
    }
    pool
}

fn fit_extra_pool(
    width: usize,
    ticker: bool,
    staged: usize,
    ahead: usize,
    notes: usize,
) -> (Vec<Seg>, bool) {
    if width == 0 {
        return (Vec::new(), true);
    }
    let budget = width - 1;
    let reserve = QUIT.text().chars().count() + SEPARATOR.chars().count();
    let pool = build_extra_pool(ticker, staged, ahead, notes);
    let mut chosen = Vec::new();
    let mut used = 0usize;
    for seg in pool {
        let cost = seg.width()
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
    let bare_quit = chosen.is_empty() && budget < QUIT.text().chars().count();
    (chosen, bare_quit)
}

/// Fitted hint text with dynamic status pills; never cuts a word mid-way.
pub fn extra_hint_line(
    width: usize,
    ticker: bool,
    staged: usize,
    ahead: usize,
    notes: usize,
) -> String {
    if staged == 0 && ahead == 0 && notes == 0 {
        return hint_line(width, ticker);
    }
    if width == 0 {
        return String::new();
    }
    let (chosen, bare_quit) = fit_extra_pool(width, ticker, staged, ahead, notes);
    if chosen.is_empty() {
        let text = if bare_quit {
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
        let joined = chosen
            .iter()
            .map(Seg::text)
            .collect::<Vec<_>>()
            .join(SEPARATOR);
        format!(" {joined}{SEPARATOR}{}", QUIT.text())
    }
}

/// Fitted hint text when queued review comments exist; never cuts a word mid-way.
pub fn review_hint_line(width: usize, ticker: bool, notes: usize) -> String {
    extra_hint_line(width, ticker, 0, 0, notes)
}

struct PillBoxes {
    spans: Vec<Span<'static>>,
    staged_range: Option<(usize, usize)>,
    push_range: Option<(usize, usize)>,
}

/// Colored hint segments when staged, ahead, or queued review comments exist.
fn extra_hint_spans(
    width: usize,
    ticker: bool,
    staged: usize,
    ahead: usize,
    notes: usize,
    theme: &Theme,
) -> PillBoxes {
    let key_style = Style::default().fg(theme.text);
    let label_style = Style::default().fg(theme.text_muted);
    let accent_style = Style::default().fg(theme.accent);
    if width == 0 {
        return PillBoxes {
            spans: vec![Span::raw("")],
            staged_range: None,
            push_range: None,
        };
    }
    let (chosen, bare_quit) = fit_extra_pool(width, ticker, staged, ahead, notes);
    let mut spans = vec![Span::raw(" ")];
    let mut x_offset = 1usize;

    if chosen.is_empty() {
        let text = if bare_quit {
            QUIT.key.to_string()
        } else {
            QUIT.text()
        };
        spans.push(Span::styled(text, key_style));
        return PillBoxes {
            spans,
            staged_range: None,
            push_range: None,
        };
    }

    let mut staged_range: Option<(usize, usize)> = None;
    let mut push_range: Option<(usize, usize)> = None;
    let record_box = |slot: &mut Option<(usize, usize)>, start: usize, end: usize| {
        *slot = Some(match *slot {
            Some((prev_start, _)) => (prev_start, end),
            None => (start, end),
        });
    };

    for (idx, seg) in chosen.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled(SEPARATOR, label_style));
            x_offset += SEPARATOR.chars().count();
        }
        let seg_start = x_offset;
        let seg_end = seg_start + seg.width();
        match seg.action() {
            PillAction::Staged => record_box(&mut staged_range, seg_start, seg_end),
            PillAction::Push => record_box(&mut push_range, seg_start, seg_end),
            PillAction::None => {}
        }
        match seg {
            Seg::Badge(s, _) => spans.push(Span::styled(s.clone(), accent_style)),
            Seg::KeyLabel(k, l, _) => {
                spans.push(Span::styled(*k, key_style));
                spans.push(Span::raw(" "));
                spans.push(Span::styled(*l, label_style));
            }
        }
        x_offset = seg_end;
    }
    spans.push(Span::styled(SEPARATOR, label_style));
    spans.push(Span::styled(QUIT.key, key_style));
    spans.push(Span::raw(" "));
    spans.push(Span::styled(QUIT.label, label_style));
    PillBoxes {
        spans,
        staged_range,
        push_range,
    }
}

/// The subtle, always-clickable help hint at the far right of the footer.
const HELP_HINT: &str = " ?";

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

    // Expand symmetrically around `sel` without clipping unselected items mid-word.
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
    if area.height == 0 || area.width == 0 {
        app.help_box = None;
        app.staged_box = None;
        app.push_box = None;
        return;
    }
    app.staged_box = None;
    app.push_box = None;
    let theme = app.theme;
    let inner = inner_width(area.width);
    let help_hint = if inner >= 72 { " ? help" } else { HELP_HINT };
    let help_width = help_hint.chars().count();
    let hints_width = inner.saturating_sub(help_width);
    let key_style = Style::default().fg(theme.text);
    let label_style = Style::default().fg(theme.text_muted);

    let mut spans: Vec<Span<'static>> = Vec::new();
    if let Some(prompt) = &app.prompt {
        match prompt.kind {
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
                    .prompt_target_label(file, hunk)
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
            PromptKind::ConfirmRollback { ref short_oid } => {
                spans.push(Span::styled(
                    clip(
                        &format!("Rollback entire turn to {short_oid}? [y/N]"),
                        hints_width,
                    ),
                    key_style,
                ));
            }
            PromptKind::CommitMessage { staged } => {
                let count = if app.staged_count > 0 {
                    app.staged_count
                } else {
                    staged
                };
                let raw_prefix = format!("Commit ({count} staged) > ");
                let prefix = if raw_prefix.chars().count() + 4 <= hints_width {
                    raw_prefix
                } else {
                    "Commit > ".to_string()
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
            PromptKind::ConfirmStageAllAndCommit { count } => {
                let noun = if count == 1 { "file" } else { "files" };
                spans.push(Span::styled(
                    clip(
                        &format!("No hunks staged — stage all {count} {noun} & commit? [y/N]"),
                        hints_width,
                    ),
                    key_style,
                ));
            }
            PromptKind::ConfirmPush { ref target } => {
                let text = match target.ahead_count {
                    Some(n) => {
                        let noun = if n == 1 { "commit" } else { "commits" };
                        format!(
                            "Push {n} {noun} to {}/{}? [y/N]",
                            target.remote, target.branch
                        )
                    }
                    None => {
                        format!(
                            "Push new branch {} to {}? [y/N]",
                            target.branch, target.remote
                        )
                    }
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::BranchPicker { selected } => {
                spans.extend(branch_picker_spans(app, selected, hints_width, &theme));
            }
            PromptKind::ConfirmCarryBranch { ref target } => {
                let full = format!("Local changes present — carry them onto {target}? [y/N]");
                let text = if full.chars().count() <= hints_width {
                    full
                } else {
                    format!("Carry changes onto {target}? [y/N]")
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::ConfirmStageEnv { ref name, .. } => {
                let full = format!("Unignored .env file detected ({name}). Stage anyway? [y/N]");
                let text = if full.chars().count() <= hints_width {
                    full
                } else {
                    format!("Unignored {name} — stage? [y/N]")
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
            }
            PromptKind::ConfirmCommitEnv { ref name } => {
                let full = format!(
                    "Warning: {name} is staged and not in .gitignore. Commit anyway? [y/N]"
                );
                let text = if full.chars().count() <= hints_width {
                    full
                } else {
                    format!("Unignored {name} staged — commit? [y/N]")
                };
                spans.push(Span::styled(clip(&text, hints_width), key_style));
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
        let notes = app.review_queue.count();
        if app.staged_count > 0 || app.ahead_count > 0 || notes > 0 {
            let built = extra_hint_spans(
                hints_width,
                app.ticker,
                app.staged_count,
                app.ahead_count,
                notes,
                &theme,
            );
            spans.extend(built.spans);
            let content_x = area.x.saturating_add(1 + PAD_X);
            app.staged_box = built.staged_range.map(|(start, end)| {
                (
                    content_x.saturating_add(start as u16),
                    content_x.saturating_add(end as u16),
                    area.y,
                )
            });
            app.push_box = built.push_range.map(|(start, end)| {
                (
                    content_x.saturating_add(start as u16),
                    content_x.saturating_add(end as u16),
                    area.y,
                )
            });
        } else {
            spans.extend(hint_spans(hints_width, app.ticker, &theme));
        }
    }

    let gap = inner.saturating_sub(spans_width(&spans) + help_width);
    if gap > 0 {
        spans.push(Span::raw(" ".repeat(gap)));
    }
    spans.push(Span::styled(
        help_hint,
        if app.help_open {
            Style::default().fg(theme.accent)
        } else {
            label_style
        },
    ));
    app.help_box = if inner >= help_width {
        let left = area
            .x
            .saturating_add(1 + PAD_X)
            .saturating_add((inner - help_width) as u16);
        Some((left, left.saturating_add(help_width as u16), area.y))
    } else {
        None
    };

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
    fn staged_and_ahead_footer_pills_avoid_mid_word_truncation_across_widths() {
        let mut allowed = known();
        allowed.push("2 staged".to_string());
        allowed.push("g commit".to_string());
        allowed.push("↑3".to_string());
        allowed.push("P push".to_string());
        allowed.push("1 note".to_string());
        allowed.push("S send".to_string());
        for width in [26usize, 32, 42, 60, 140] {
            let line = extra_hint_line(width, false, 2, 3, 1);
            assert!(line.chars().count() <= width, "width={width}: {line:?}");
            for segment in line.trim().split(SEPARATOR).filter(|part| !part.is_empty()) {
                assert!(
                    allowed.iter().any(|k| k == segment),
                    "cut segment {segment:?} in width={width}: {line:?}"
                );
            }
        }
    }
}
