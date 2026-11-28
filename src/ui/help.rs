//! Compact in-app key guide.
//!
//! Toggled with `?` or the footer `?` hit target. The copy is deliberately
//! fixed: five short groups, nothing else. Narrow rails wrap whole words
//! instead of clipping them.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::App;

/// Plain-English keybinding groups shown when the overlay has room.
pub const GROUPS: [&str; 5] = [
    "Review & Keep: a keep change · A keep all changes (mouse click/scroll)",
    "Undo & Checkpoints: x undo change · u undo revert/rollback · s snapshot Turn · R roll back to checkpoint",
    "Send Feedback to AI: m add note · M clear notes · S send notes to agent",
    "Commit, Push, Branch & Lock: g save commit (Tab accepts suggestion) · P push branch · b switch branch · L toggle AI push lock",
    "View & Help: Tab diff scope · [ ] resize rail · w wrap · z ticker · ? close help · q quit",
];

/// Ultra-compact summary lines used only on very tight heights/widths (`< 40` cols).
pub const COMPACT_GROUPS: [&str; 6] = [
    "Review: a/A keep",
    "Undo: x hunk · u undo",
    "Turn: s save snapshot · R roll back turn",
    "Notes: m/M · S send",
    "Git: g P b · L lock",
    "View: Tab [] w z ? q",
];

/// Always-visible bottom flow guide and common CLI commands.
pub const BOTTOM: [&str; 2] = [
    "Push flow: stage (a/A) -> g (Tab suggestion -> Enter) -> P (confirm y). Unignored .env warns on A/g; s/R snapshot & roll back turn (u undoes).",
    "CLI: tinydiff open · tinydiff doctor · tinydiff uninstall",
];

/// Wrap one group at word boundaries. Words longer than `width` are split by
/// character only at sizes far below the supported rail width.
pub fn wrap_text(text: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let word_width = word.chars().count();
        if word_width > width {
            if !current.is_empty() {
                out.push(std::mem::take(&mut current));
            }
            let chars: Vec<char> = word.chars().collect();
            for chunk in chars.chunks(width) {
                out.push(chunk.iter().collect());
            }
            continue;
        }
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if candidate.chars().count() <= width {
            current = candidate;
        } else {
            out.push(std::mem::take(&mut current));
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        out.push(current);
    }
    out
}

/// All help lines wrapped to `width` content columns (full groups + bottom section).
pub fn wrapped_lines(width: usize) -> Vec<String> {
    GROUPS
        .iter()
        .chain(BOTTOM.iter())
        .flat_map(|group| wrap_text(group, width))
        .collect()
}

fn render_entries(
    entries: &[&str],
    content_width: usize,
    theme: crate::theme::Theme,
) -> Vec<Line<'static>> {
    let mut rendered = Vec::new();
    for entry in entries {
        for (offset, text) in wrap_text(entry, content_width).into_iter().enumerate() {
            let style = if offset == 0 {
                Style::default().fg(theme.text).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text_muted)
            };
            rendered.push(Line::from(Span::styled(text, style)));
        }
    }
    rendered
}

/// Draw the centered overlay over the rail. The caller has already confirmed
/// the overlay is open.
pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let theme = app.theme;
    let max_box_width = 76usize.min(usize::from(area.width));
    let natural_width = GROUPS
        .iter()
        .chain(BOTTOM.iter())
        .map(|group| group.chars().count())
        .max()
        .unwrap_or(0)
        .saturating_add(4) // two borders + one pad on each side
        .min(max_box_width);
    let box_width = natural_width as u16;
    let content_width = natural_width.saturating_sub(4);
    let max_inner_height = usize::from(area.height).saturating_sub(2);
    if box_width == 0 || usize::from(area.height) < 3 || max_inner_height == 0 {
        return;
    }

    let bottom_lines = render_entries(&BOTTOM, content_width, theme);
    let full_top = render_entries(&GROUPS, content_width, theme);
    let top_lines = if full_top.len() + bottom_lines.len() <= max_inner_height {
        full_top
    } else {
        render_entries(&COMPACT_GROUPS, content_width, theme)
    };

    let mut rendered = Vec::new();
    let keep_bottom = bottom_lines.len().min(max_inner_height);
    let top_budget = max_inner_height.saturating_sub(keep_bottom);
    let add_spacer = top_lines.len() < top_budget;
    let shown_top = top_lines.len().min(top_budget);
    rendered.extend(top_lines.into_iter().take(shown_top));
    if add_spacer {
        rendered.push(Line::from(Span::raw("")));
    }
    rendered.extend(
        bottom_lines
            .into_iter()
            .rev()
            .take(keep_bottom)
            .collect::<Vec<_>>()
            .into_iter()
            .rev(),
    );

    let box_height = rendered
        .len()
        .saturating_add(2)
        .min(usize::from(area.height)) as u16;
    if box_height == 0 {
        return;
    }
    let rect = Rect {
        x: area.x + (area.width - box_width) / 2,
        y: area.y + (area.height - box_height) / 2,
        width: box_width,
        height: box_height,
    };

    let bg = if theme.bg_panel == ratatui::style::Color::Reset {
        theme.bg
    } else {
        theme.bg_panel
    };
    let fill = (0..rect.height)
        .map(|_| {
            Line::from(Span::styled(
                " ".repeat(rect.width as usize),
                Style::default().bg(bg),
            ))
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(fill), rect);

    let border = if theme.border == ratatui::style::Color::Reset {
        theme.accent
    } else {
        theme.border
    };
    frame.render_widget(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(border).bg(bg))
            .style(Style::default().bg(bg)),
        rect,
    );

    let inner = Rect {
        x: rect.x + 1,
        y: rect.y + 1,
        width: rect.width.saturating_sub(2),
        height: rect.height.saturating_sub(2),
    };
    frame.render_widget(Paragraph::new(rendered), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_and_bottom_cover_all_current_workflows() {
        let combined = format!("{} {}", GROUPS.join(" "), BOTTOM.join(" "));
        for token in [
            "a keep change",
            "A keep all changes",
            "x undo change",
            "u undo revert/rollback",
            "s snapshot Turn",
            "R roll back to checkpoint",
            "m add note",
            "M clear notes",
            "S send notes to agent",
            "g save commit",
            "Tab accepts suggestion",
            "P push branch",
            "b switch branch",
            "L toggle AI push lock",
            "Push flow:",
            "tinydiff open",
            "tinydiff doctor",
            "tinydiff uninstall",
        ] {
            assert!(combined.contains(token), "missing {token:?} in {combined}");
        }
    }

    #[test]
    fn wrapping_never_splits_a_word_at_supported_widths() {
        let expected = format!("{} {}", GROUPS.join(" "), BOTTOM.join(" "));
        for width in [22usize, 28, 32, 36, 80] {
            let lines = wrapped_lines(width);
            assert!(!lines.is_empty(), "width={width}");
            for line in &lines {
                assert!(line.chars().count() <= width, "width={width}: {line:?}");
                assert!(!line.is_empty(), "width={width}");
            }
            assert_eq!(lines.join(" "), expected, "width={width}");
        }
    }
}
