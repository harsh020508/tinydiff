//! Compact in-app key guide.
//!
//! Toggled with `?` or the footer `?` hit target. The copy is deliberately
//! fixed and covers every active keybind plus the CLI surface. Narrow rails
//! wrap whole words instead of clipping them.

use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Paragraph};
use ratatui::Frame;

use crate::app::App;

/// Plain-English help groups, in display order.
pub const GROUPS: [&str; 8] = [
    "Navigate: ↑↓ j k · Enter fold · Tab scope · 1-4 tabs",
    "Mouse: click select · Esc clear",
    "Review: a keep · x revert · u undo · A keep all",
    "Turn: s save checkpoint · R rollback · m note · S send",
    "Notes: M clear · g commit (Tab suggests) · P push",
    "Git: b branch · L lock · c copy · C copy note",
    "View: w wrap · z expand · ← → pan · [ ] resize · ? help · q quit",
    "CLI: <agent> (one window) · --here · setup · open · run -- CMD · guard push · undo · theme --explain · doctor · uninstall",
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

/// All help lines wrapped to `width` content columns (flat, for tests/API).
pub fn wrapped_lines(width: usize) -> Vec<String> {
    GROUPS
        .iter()
        .flat_map(|group| wrap_text(group, width))
        .collect()
}

fn compact_group(group: &str) -> &str {
    match group {
        "Navigate: ↑↓ j k · Enter fold · Tab scope · 1-4 tabs" => {
            "Navigate: ↑↓ Enter Tab 1-4"
        }
        "Mouse: click select · Esc clear" => "Mouse: click · Esc",
        "Review: a keep · x revert · u undo · A keep all" => {
            "Review: a keep · x revert · u undo"
        }
        "Turn: s save checkpoint · R rollback · m note · S send" => {
            "Turn: s save · R rollback · m note"
        }
        "Notes: M clear · g commit (Tab suggests) · P push" => {
            "Notes: M clear · g commit · P push"
        }
        "Git: b branch · L lock · c copy · C copy note" => {
            "Git: b branch · L lock · c copy"
        }
        "View: w wrap · z expand · ← → pan · [ ] resize · ? help · q quit" => {
            "View: w z [ ] ? q"
        }
        "CLI: <agent> (one window) · --here · setup · open · run -- CMD · guard push · undo · theme --explain · doctor · uninstall" => {
            "CLI: <agent> · --here · run · setup · doctor"
        }
        _ => group,
    }
}

fn display_groups(content_width: usize) -> Vec<&'static str> {
    let full_fits = GROUPS
        .iter()
        .all(|group| group.chars().count() <= content_width);
    if full_fits || content_width >= 44 {
        GROUPS.to_vec()
    } else {
        GROUPS.iter().map(|group| compact_group(group)).collect()
    }
}

/// Render lines for the overlay: groups separated by blank lines when space allows.
fn display_lines(content_width: usize, max_lines: usize) -> Vec<(String, bool)> {
    let groups = display_groups(content_width);
    let mut lines: Vec<(String, bool)> = Vec::new();
    for (index, group) in groups.iter().enumerate() {
        let wrapped = wrap_text(group, content_width);
        for (offset, text) in wrapped.into_iter().enumerate() {
            lines.push((text, offset == 0));
        }
        if index + 1 < groups.len() {
            lines.push((String::new(), false));
        }
    }
    // If it doesn't fit, drop separators first, then keep as many lines as fit.
    if lines.len() > max_lines {
        lines.retain(|(text, _)| !text.is_empty());
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
    }
    lines
}

/// Draw the centered overlay over the rail. The caller has already confirmed
/// the overlay is open.
pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    let theme = app.theme;
    let max_box_width = usize::from(area.width).min(76);
    let natural_width = GROUPS
        .iter()
        .map(|group| group.chars().count())
        .max()
        .unwrap_or(0)
        .saturating_add(6) // borders + padding
        .min(max_box_width);
    let box_width = natural_width.max(20).min(usize::from(area.width)) as u16;
    let content_width = (box_width as usize).saturating_sub(6);
    let max_inner = usize::from(area.height).saturating_sub(2);
    let lines = display_lines(content_width, max_inner);
    let natural_height = lines.len().saturating_add(2).min(usize::from(area.height));
    let box_height = natural_height.max(4).min(usize::from(area.height)) as u16;
    if box_width == 0 || box_height == 0 {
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
            .title(Span::styled(
                " ? Help ",
                Style::default()
                    .fg(theme.accent)
                    .bg(bg)
                    .add_modifier(Modifier::BOLD),
            ))
            .style(Style::default().bg(bg)),
        rect,
    );

    let inner = Rect {
        x: rect.x + 2,
        y: rect.y + 1,
        width: rect.width.saturating_sub(4),
        height: rect.height.saturating_sub(2),
    };
    let rendered = lines
        .into_iter()
        .map(|(text, is_first)| {
            if text.is_empty() {
                Line::from(Span::raw(""))
            } else {
                let style = if is_first {
                    Style::default().fg(theme.text).add_modifier(Modifier::BOLD)
                } else {
                    Style::default().fg(theme.text_muted)
                };
                Line::from(Span::styled(text, style))
            }
        })
        .collect::<Vec<_>>();
    frame.render_widget(Paragraph::new(rendered), inner);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_match_the_requested_copy_exactly() {
        assert_eq!(
            GROUPS,
            [
                "Navigate: ↑↓ j k · Enter fold · Tab scope · 1-4 tabs",
                "Mouse: click select · Esc clear",
                "Review: a keep · x revert · u undo · A keep all",
                "Turn: s save checkpoint · R rollback · m note · S send",
                "Notes: M clear · g commit (Tab suggests) · P push",
                "Git: b branch · L lock · c copy · C copy note",
                "View: w wrap · z expand · ← → pan · [ ] resize · ? help · q quit",
                "CLI: <agent> (one window) · --here · setup · open · run -- CMD · guard push · undo · theme --explain · doctor · uninstall",
            ]
        );
        let joined = GROUPS.join(" ");
        for action in [
            "a keep",
            "A keep all",
            "x revert",
            "u undo",
            "R rollback",
            "s save checkpoint",
            "m note",
            "S send",
            "M clear",
            "g commit",
            "P push",
            "b branch",
            "L lock",
            "c copy",
            "w wrap",
            "z expand",
            "[ ] resize",
            "? help",
            "q quit",
            "<agent>",
            "--here",
            "setup",
            "open",
            "run -- CMD",
            "guard push",
            "undo",
            "theme --explain",
            "doctor",
            "uninstall",
        ] {
            assert!(joined.contains(action), "missing help action: {action}");
        }
    }

    #[test]
    fn wrapping_never_splits_a_word_at_supported_widths() {
        for width in [26usize, 32, 42, 60, 140] {
            let lines = wrapped_lines(width);
            assert!(!lines.is_empty(), "width={width}");
            for line in &lines {
                assert!(line.chars().count() <= width, "width={width}: {line:?}");
                assert!(!line.is_empty(), "width={width}");
            }
            assert_eq!(lines.join(" "), GROUPS.join(" "), "width={width}");
        }
    }
}
