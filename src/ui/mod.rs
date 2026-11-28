//! Narrow, hairline-first rail renderer.
//!
//! One subtle `theme.border` left hairline `│`, one column of padding on each
//! side, thin `─` separators between header / diff list / footer, and every
//! cell filled with `theme.bg` so there is no pure-black seam.

pub mod footer;
pub mod header;
pub mod help;
pub mod list;

use ratatui::layout::Rect;
use ratatui::style::{Color, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Block;
use ratatui::Frame;

use crate::app::App;
use crate::theme::Theme;

/// Header rows: repo/agent row + scope switcher row.
pub const HEADER_HEIGHT: u16 = 2;
/// `─` separator rows around header and footer.
pub const SEPARATOR_HEIGHT: u16 = 1;
/// Footer key-hint row.
pub const FOOTER_HEIGHT: u16 = 1;
/// Padding columns inside the border on each side.
pub const PAD_X: u16 = 1;

pub fn draw(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    if area.width == 0 || area.height == 0 {
        return;
    }
    let theme = app.theme;

    // Fill the entire rail area; zero pure-black seam next to any agent.
    frame.render_widget(Block::default().style(Style::default().bg(theme.bg)), area);

    let width = app
        .width_limit
        .map_or(area.width, |limit| limit.min(area.width));
    if width == 0 {
        return;
    }
    let rail = Rect {
        x: area.x,
        y: area.y,
        width,
        height: area.height,
    };

    if app.ticker {
        header::draw_ticker(frame, app, rail);
        if rail.height > 1 {
            footer::draw(
                frame,
                app,
                Rect {
                    y: rail.y + rail.height - 1,
                    height: 1,
                    ..rail
                },
            );
        }
        app.hit_map.clear();
        app.scope_boxes.clear();
        app.lock_box = None;
        app.staged_box = None;
        app.push_box = None;
        if app.help_open {
            help::draw(frame, app, rail);
        }
        return;
    }

    let header_height = HEADER_HEIGHT.min(rail.height);
    let footer_height = u16::from(rail.height > header_height);
    // Reserve separator rows when there is room for them.
    let header_sep = u16::from(rail.height > header_height + footer_height);
    let footer_sep =
        u16::from(rail.height > header_height + header_sep + footer_height + SEPARATOR_HEIGHT);
    let list_top = rail.y + header_height + header_sep;
    let list_bottom = rail
        .y
        .saturating_add(rail.height)
        .saturating_sub(footer_height + footer_sep);
    let list_height = list_bottom.saturating_sub(list_top);

    header::draw(
        frame,
        app,
        Rect {
            height: header_height,
            ..rail
        },
    );

    if header_sep > 0 {
        separator(frame, &theme, rail.y + header_height, rail);
    }

    let list_area = Rect {
        y: list_top,
        height: list_height,
        ..rail
    };
    app.set_viewport(list_area.height as usize);
    app.layout(width);
    list::draw(frame, app, list_area);

    if footer_sep > 0 {
        separator(frame, &theme, list_area.y + list_area.height, rail);
    }

    if footer_height > 0 {
        footer::draw(
            frame,
            app,
            Rect {
                y: list_area.y + list_area.height + footer_sep,
                height: 1,
                ..rail
            },
        );
    } else {
        app.hit_map.clear();
        app.lock_box = None;
        app.staged_box = None;
        app.push_box = None;
    }

    if app.help_open {
        help::draw(frame, app, rail);
    }
}

/// `─` separator row across `rail`, in `theme.border`.
pub fn separator(frame: &mut Frame, theme: &Theme, y: u16, rail: Rect) {
    let line = Line::from(Span::styled(
        "─".repeat(rail.width as usize),
        Style::default().fg(theme.border).bg(theme.bg),
    ));
    frame.render_widget(
        ratatui::widgets::Paragraph::new(line),
        Rect {
            y,
            height: 1,
            ..rail
        },
    );
}

/// Left border hairline; `selected` uses `theme.accent`.
pub fn divider(theme: &Theme, selected: bool) -> Span<'static> {
    Span::styled(
        "│",
        Style::default().fg(if selected { theme.accent } else { theme.border }),
    )
}

pub fn span_width(span: &Span<'_>) -> usize {
    span.content.chars().count()
}

/// Columns available for content inside `width`: border + pad on both sides.
pub fn inner_width(width: u16) -> usize {
    (width as usize).saturating_sub((1 + PAD_X + PAD_X) as usize)
}

/// Border + pad + left + fill + right + pad, full-width `bg`.
pub fn padded(
    theme: &Theme,
    left: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    width: u16,
    bg: Color,
    selected: bool,
) -> Line<'static> {
    let inner = inner_width(width);
    let left_width: usize = left.iter().map(span_width).sum();
    let right_width: usize = right.iter().map(span_width).sum();
    let pad = inner.saturating_sub(left_width + right_width);
    let pad_span = || Span::styled(" ".repeat(pad), Style::default().bg(bg));
    let mut spans = Vec::with_capacity(left.len() + right.len() + 4);
    spans.push(divider(theme, selected));
    spans.push(Span::styled(
        " ".repeat(PAD_X as usize),
        Style::default().bg(bg),
    ));
    spans.extend(left);
    if pad > 0 {
        spans.push(pad_span());
    }
    spans.extend(right);
    spans.push(Span::styled(
        " ".repeat(PAD_X as usize),
        Style::default().bg(bg),
    ));
    Line::from(spans)
}

/// Clip `text` to `width` columns, ending in `…` when shortened.
pub fn clip(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    if text.chars().count() <= width {
        return text.to_string();
    }
    if width == 1 {
        return "…".to_string();
    }
    let mut clipped: String = text.chars().take(width - 1).collect();
    clipped.push('…');
    clipped
}
