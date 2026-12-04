//! Two-row header: `● repo · agent` + `+N -M`, then scope switcher.
//!
//! Quiet by design — no version tag, no loud `[LIVE]`, no inverted boxes.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::{clip, divider, inner_width, padded, span_width, PAD_X};
use crate::app::{App, Counts};
use crate::git::Scope;
use crate::theme::Theme;

const SCOPE_LABELS: [(Scope, &str, &str, &str, &str); 5] = [
    (Scope::Turn, "Turn", "Turn", "T", "T"),
    (Scope::Unreviewed, "Unreviewed", "Unrev", "Unrev", "U"),
    (Scope::Staged, "Staged", "Staged", "Stg", "S"),
    (Scope::All, "All", "All", "All", "A"),
    (Scope::LastCommit, "Commit", "Commit", "Cmt", "C"),
];

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let theme = app.theme;
    let width = area.width;
    let mut lines = Vec::with_capacity(2);

    // --- row 1: `● repo · agent` + right-aligned `+N -M`. ---
    let mut title = vec![Span::styled("●", Style::default().fg(theme.accent))];
    title.push(Span::raw(" ".repeat(PAD_X as usize)));
    if app.follow && app.tabs.len() > 1 {
        // Clickable MRU repo tabs when more than one repo is active.
        title.extend(tab_spans(app, &theme, width));
        app.tab_boxes = tab_boxes(app, width, area);
    } else {
        let repo = app.repo_label();
        title.push(Span::styled(
            clip(&repo, inner_width(width).saturating_sub(8)),
            Style::default().fg(theme.text),
        ));
        if let Some(agent) = agent_badge(app.agent.as_deref()) {
            title.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
            title.push(Span::styled(
                agent.to_string(),
                Style::default().fg(theme.text_muted),
            ));
        }
        app.tab_boxes.clear();
    }

    let counts = app.counts();
    // Right-aligned `+N -M`.
    let right = vec![
        Span::styled(
            format!("+{}", counts.added),
            Style::default().fg(theme.added),
        ),
        Span::raw(" "),
        Span::styled(
            format!("-{}", counts.removed),
            Style::default().fg(theme.removed),
        ),
    ];

    if !(app.follow && app.tabs.len() > 1) {
        if let Some(branch) = app.current_branch.as_deref() {
            let right_width: usize = right.iter().map(span_width).sum();
            let used: usize = title.iter().map(span_width).sum();
            let room = inner_width(width).saturating_sub(used + right_width + 1);
            if room > 4 {
                title.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
                title.push(Span::styled(
                    clip(branch, room - 3),
                    Style::default().fg(theme.text_muted),
                ));
            }
        }
        if app.scope == Scope::Turn {
            if let Some(label) = app.latest_turn_label.as_deref() {
                let short_oid = app
                    .latest_turn_oid
                    .as_deref()
                    .map(|oid| oid.chars().take(7).collect::<String>())
                    .unwrap_or_default();
                let turn_text = if short_oid.is_empty() {
                    format!("turn:{label}")
                } else {
                    format!("turn:{label}#{short_oid}")
                };
                let right_width: usize = right.iter().map(span_width).sum();
                let used: usize = title.iter().map(span_width).sum();
                let room = inner_width(width).saturating_sub(used + right_width + 1);
                if room > 6 {
                    title.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
                    title.push(Span::styled(
                        clip(&turn_text, room - 3),
                        Style::default().fg(theme.text_muted),
                    ));
                }
            }
        }
    }

    lines.push(padded(&theme, title, right, width, theme.bg, false));

    // --- row 2: understated scope switcher `Turn · Unreviewed · All · Commit`. ---
    if area.height >= 2 {
        lines.push(scope_line(app, &theme, width, area));
    } else {
        app.scope_boxes.clear();
        app.lock_box = None;
    }

    frame.render_widget(Paragraph::new(lines), area);
}

fn build_scope_spans(
    app: &App,
    theme: &Theme,
    padded: bool,
    tier: usize,
    limit: usize,
) -> (Vec<Span<'static>>, usize, Vec<(usize, usize, Scope)>) {
    let mut spans = Vec::new();
    let mut boxes = Vec::new();
    let mut total = 0usize;
    for (index, (scope, full, compact, tiny, micro)) in SCOPE_LABELS.iter().enumerate() {
        if index >= limit {
            break;
        }
        let active = app.scope == *scope;
        if index > 0 {
            let sep = if tier >= 4 { "·" } else { " · " };
            spans.push(Span::styled(sep, Style::default().fg(theme.text_muted)));
            total += sep.chars().count();
        }
        let label = match tier {
            0 => *full,
            1 => *compact,
            2 => *tiny,
            _ => *micro,
        };
        let text = if padded {
            format!(" {label} ")
        } else {
            label.to_string()
        };
        let start = total;
        total += text.chars().count();
        boxes.push((start, total, *scope));
        spans.push(Span::styled(
            text,
            if active {
                let style = Style::default().fg(theme.text).bg(theme.bg_panel);
                if theme.bg_panel == Color::Reset && theme.accent != Color::Reset {
                    style.add_modifier(Modifier::REVERSED)
                } else {
                    style
                }
            } else {
                Style::default().fg(theme.text_muted)
            },
        ));
    }
    (spans, total, boxes)
}

fn lock_text(locked: bool, tier: usize) -> &'static str {
    match (locked, tier) {
        (true, 0) => " ● Push: Locked ",
        (true, 1) => " ● Locked ",
        (true, _) => " ● L ",
        (false, 0) => " ○ Push: Open ",
        (false, 1) => " ○ Open ",
        (false, _) => " ○ L ",
    }
}

/// Row 2: the scope switcher plus an always-visible, clickable lock pill.
///
/// Scope labels are dropped from the right first; the lock pill survives every
/// width so the Push Lock state is never hidden.
fn scope_line(app: &mut App, theme: &Theme, width: u16, area: Rect) -> Line<'static> {
    let inner = inner_width(width);
    let spaced_candidates = [(true, 0), (false, 0), (false, 1), (false, 2), (false, 3)];
    let compact_candidates = [(false, 4)];
    let mut chosen = None;
    'search: for limit in (0..=SCOPE_LABELS.len()).rev() {
        // First keep readable spaced scope labels while degrading the lock pill
        // down to `Open`/`Locked`; only then tighten to `T·U·S·A·C` or `● L`.
        for (lock_tiers, candidates) in [
            (&[0usize, 1][..], &spaced_candidates[..]),
            (&[0usize, 1, 2][..], &compact_candidates[..]),
            (&[2usize][..], &spaced_candidates[..]),
        ] {
            for &lock_tier in lock_tiers {
                let lock = lock_text(app.push_locked, lock_tier);
                let lock_width = lock.chars().count();
                for &(padded, tier) in candidates {
                    let built = build_scope_spans(app, theme, padded, tier, limit);
                    let separator = usize::from(!built.2.is_empty()) * 3;
                    if built.1 + separator + lock_width <= inner {
                        chosen = Some((built, lock, lock_width, separator));
                        break 'search;
                    }
                }
            }
        }
    }
    let (built, lock, lock_width, separator) = chosen.unwrap_or_else(|| {
        (
            build_scope_spans(app, theme, false, 3, 0),
            lock_text(app.push_locked, 2),
            5,
            0,
        )
    });
    let (mut spans, scope_width, boxes) = built;

    app.scope_boxes = boxes
        .into_iter()
        .map(|(left, right, scope)| {
            (
                area.x.saturating_add(2).saturating_add(left as u16),
                area.x.saturating_add(2).saturating_add(right as u16),
                area.y.saturating_add(1),
                scope,
            )
        })
        .collect();
    let lock_left = area
        .x
        .saturating_add(2)
        .saturating_add(scope_width as u16)
        .saturating_add(separator as u16);
    app.lock_box = Some((
        lock_left,
        lock_left.saturating_add(lock_width as u16),
        area.y.saturating_add(1),
    ));

    if separator > 0 {
        spans.push(Span::styled(" · ", Style::default().fg(theme.text_muted)));
    }
    spans.push(Span::styled(
        lock,
        if app.push_locked {
            Style::default().fg(theme.accent)
        } else {
            Style::default().fg(theme.text_muted)
        },
    ));
    spans.insert(0, divider(theme, false));
    spans.insert(1, Span::raw(" ".repeat(PAD_X as usize)));
    Line::from(spans)
}

/// `● ` prefix occupies two columns before the first tab.
const DOT_PREFIX: u16 = 2;

fn tab_entries(app: &App, width: u16) -> Vec<(String, usize)> {
    let inner = inner_width(width).saturating_sub(DOT_PREFIX as usize);
    let mut entries = Vec::new();
    let mut used = 0usize;
    for (index, tab) in app.tabs.iter().take(4).enumerate() {
        let mut label = short_label(&tab.root);
        if let Some(agent) = agent_badge(tab.agent.as_deref()) {
            label.push_str(" · ");
            label.push_str(agent);
        }
        let raw = if index == 0 {
            format!("{label} ")
        } else {
            format!("· {label} ")
        };
        let clipped = clip(&raw, inner.saturating_sub(used));
        if clipped.is_empty() {
            break;
        }
        used += clipped.chars().count();
        entries.push((clipped, index));
    }
    entries
}

fn tab_spans(app: &App, theme: &Theme, width: u16) -> Vec<Span<'static>> {
    tab_entries(app, width)
        .into_iter()
        .map(|(text, index)| {
            Span::styled(
                text,
                if index == 0 {
                    Style::default().fg(theme.text).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text_muted)
                },
            )
        })
        .collect()
}

fn tab_boxes(app: &App, width: u16, area: Rect) -> Vec<(u16, u16, u16, usize)> {
    let mut boxes = Vec::new();
    let mut x = area.x + 1 + PAD_X + DOT_PREFIX; // border + pad + `● `
    for (text, index) in tab_entries(app, width) {
        let length = text.chars().count() as u16;
        boxes.push((x, x.saturating_add(length), area.y, index));
        x = x.saturating_add(length);
    }
    boxes
}

/// The badge shown next to a repo name. A shell hook writes `agent: shell` on
/// every `cd`, which says nothing about who is editing, so it is not shown.
fn agent_badge(agent: Option<&str>) -> Option<&str> {
    agent.filter(|value| !value.is_empty() && *value != "shell")
}

fn short_label(root: &std::path::Path) -> String {
    root.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "repo".to_string())
}

/// Two-line folded ticker used while an agent runs a long task (`z`).
pub fn draw_ticker(frame: &mut Frame, app: &App, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let theme = app.theme;
    let counts = app.counts();
    let mut spans = vec![
        divider(&theme, false),
        Span::raw(" ".repeat(PAD_X as usize)),
        Span::styled("●", Style::default().fg(theme.accent)),
        Span::styled(
            format!(" {} ", app.repo_label()),
            Style::default().fg(theme.text),
        ),
        Span::styled(
            format!("· {} files ", counts.files),
            Style::default().fg(theme.text_muted),
        ),
    ];
    if counts.added > 0 {
        spans.push(Span::styled(
            format!("+{}", counts.added),
            Style::default().fg(theme.added),
        ));
        spans.push(Span::raw(" "));
    }
    if counts.removed > 0 {
        spans.push(Span::styled(
            format!("-{}", counts.removed),
            Style::default().fg(theme.removed),
        ));
        spans.push(Span::raw(" "));
    }

    frame.render_widget(
        Paragraph::new(Line::from(spans)),
        Rect { height: 1, ..area },
    );
}

/// Unused helper kept for symmetry; summary no longer rendered on header.
pub fn summary_label(counts: &Counts) -> String {
    if counts.files == 1 {
        "1 file".to_string()
    } else {
        format!("{} files", counts.files)
    }
}
