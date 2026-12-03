//! Accordion file list: full-width file bars, hunk lines, per-character styling.
//!
//! Muted directory prefix + crisp bold filename, right-aligned `+N -M`,
//! soft low-saturation `added_bg`/`removed_bg`, brighter `added_word_bg`/
//! `removed_word_bg` only on changed tokens, right-aligned muted line numbers
//! and a thin `▎` gutter accent.

use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::Paragraph;
use ratatui::Frame;

use super::help::wrap_text;
use super::{clip, divider, inner_width, PAD_X};
use crate::app::{App, DisplayRow, Row};
use crate::git::{DiffLine, Hunk, LineKind, Scope};
use crate::highlight::{self, TokenKind};
use crate::theme::Theme;

pub fn draw(frame: &mut Frame, app: &mut App, area: Rect) {
    if area.height == 0 || area.width == 0 {
        app.hit_map.clear();
        return;
    }
    let inner = inner_width(area.width);
    let width = area.width;
    let start = app.scroll.min(app.display.len());
    let end = (start + area.height as usize).min(app.display.len());
    let selected = app.selected_row();
    let theme = app.theme;

    if app.files.is_empty() || app.rows.is_empty() {
        app.hit_map.clear();
        frame.render_widget(Paragraph::new(empty_state(app, &theme, inner)), area);
        return;
    }

    let mut lines = Vec::with_capacity(end - start);
    let mut hit_map = Vec::with_capacity(end - start);
    for (offset, display) in app.display[start..end].iter().enumerate() {
        let y = area.y + offset as u16;
        if display.row.is_selectable() {
            hit_map.push((y, y, display.index));
        }
        lines.push(render_row(
            app,
            &theme,
            display,
            inner,
            width,
            selected == Some(display.row),
        ));
    }
    app.hit_map = hit_map;

    frame.render_widget(Paragraph::new(lines), area);
}

/// Quiet guidance when there is nothing to show in the current scope.
fn empty_state(app: &App, theme: &Theme, width: usize) -> Vec<Line<'static>> {
    let texts: Vec<String> =
        if let Some(query) = app.search_query.as_deref().filter(|q| !q.is_empty()) {
            vec![
                format!("No files matching \"{query}\""),
                "Press Esc to clear filter".to_string(),
            ]
        } else if app.scope == Scope::Turn {
            vec![
                "No turn checkpoint yet".to_string(),
                "Send a prompt in your agent or press s to snapshot".to_string(),
            ]
        } else if app.scope == Scope::Staged {
            vec![
                "Nothing staged".to_string(),
                "Press a on a hunk in Unreviewed to stage it".to_string(),
                "Press ? for keys · Tab to switch scope".to_string(),
            ]
        } else {
            vec![
                "Clean working tree".to_string(),
                format!("Watching {} for edits...", app.repo_label()),
                "Press ? for keys · Tab to switch scope".to_string(),
            ]
        };
    let mut lines = Vec::new();
    for (index, text) in texts.iter().enumerate() {
        for (offset, wrapped) in wrap_text(text, width).into_iter().enumerate() {
            let style = if offset == 0 && index == 0 {
                Style::default().fg(theme.text).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(theme.text_muted)
            };
            lines.push(Line::from(Span::styled(wrapped, style)));
        }
    }
    lines
}

fn render_row(
    app: &App,
    theme: &Theme,
    display: &DisplayRow,
    inner: usize,
    width: u16,
    selected: bool,
) -> Line<'static> {
    let mut spans = vec![divider(theme, selected)];
    spans.push(Span::styled(" ".repeat(PAD_X as usize), Style::default()));
    match display.row {
        Row::File { file } => return file_line(app, theme, file, selected, width),
        Row::Note { file } => spans.extend(note_spans(app, theme, file, inner)),
        Row::Separator => spans.push(Span::styled(
            clip("⋯", inner),
            Style::default().fg(theme.text_muted),
        )),
        Row::Comment { file, hunk } => spans.extend(comment_spans(app, theme, file, hunk, inner)),
        Row::Line { file, hunk, line } => spans.extend(diff_spans(
            app,
            theme,
            file,
            hunk,
            line,
            display.segment,
            inner,
            selected,
        )),
    }
    spans.push(Span::raw(" ".repeat(PAD_X as usize)));
    Line::from(spans)
}

/// Full-width `theme.bg_active_file` bar on the active/expanded file header.
fn file_line(app: &App, theme: &Theme, file: usize, selected: bool, width: u16) -> Line<'static> {
    let Some(change) = app.file(file) else {
        return Line::from(Span::raw(""));
    };
    let expanded = app.expanded.contains(&change.path);
    let placeholder = change.status.is_placeholder() || change.hunks.is_empty();
    let right = if placeholder {
        change.note.clone().unwrap_or_default()
    } else {
        format!("+{} -{}", change.added(), change.removed())
    };
    let right_width = right.chars().count();

    let active = selected || expanded;
    let bg = if active {
        theme.bg_active_file
    } else {
        theme.bg
    };
    let reverse_selected = selected && bg == Color::Reset && theme.accent != Color::Reset;
    let styled = |text: String, style: Style| {
        let style = style.bg(bg);
        let style = if reverse_selected {
            style.add_modifier(Modifier::REVERSED)
        } else {
            style
        };
        Span::styled(text, style)
    };

    let inner = inner_width(width);
    let (directory, name) = split_path(&change.path);
    let reviewed = app.is_file_reviewed(file);
    let mut name_style = if app.is_flashing(&change.path) {
        Style::default()
            .fg(theme.accent)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(theme.text).add_modifier(Modifier::BOLD)
    };
    let mut dir_style = Style::default().fg(theme.text_muted);
    let mut marker = Style::default().fg(if selected {
        theme.accent
    } else {
        theme.text_muted
    });
    if reviewed {
        name_style = name_style.add_modifier(Modifier::DIM);
        dir_style = dir_style.add_modifier(Modifier::DIM);
        marker = marker.add_modifier(Modifier::DIM);
    }

    let marker_text = if expanded { "▾ " } else { "▸ " };
    let note_count = app.review_queue.count_for_file(&app.root, &change.path);
    let badge = if note_count == 1 {
        "· 1 note ".to_string()
    } else if note_count > 1 {
        format!("· {note_count} notes ")
    } else {
        String::new()
    };
    let badge_width = badge.chars().count();
    let show_badge = note_count > 0 && inner >= right_width + badge_width + 6;
    let shown_badge_width = if show_badge { badge_width } else { 0 };

    let directory_width = directory.chars().count();
    let available = inner.saturating_sub(right_width + shown_badge_width + 1 + 2 + directory_width);
    let name_clipped = clip(&name, available.max(1));
    let name_width = name_clipped.chars().count();

    let mut spans = vec![
        styled(marker_text.to_string(), marker),
        styled(directory, dir_style),
        styled(name_clipped, name_style),
    ];

    let used = 2 + directory_width + name_width; // marker + directory + name
    let pad = inner.saturating_sub(used + shown_badge_width + right_width);
    if pad > 0 {
        spans.push(Span::styled(" ".repeat(pad), Style::default().bg(bg)));
    }
    if show_badge {
        spans.push(styled(badge, Style::default().fg(theme.accent)));
    }

    if placeholder {
        spans.push(styled(
            clip(&right, right_width.max(1)),
            Style::default()
                .fg(theme.text_muted)
                .add_modifier(Modifier::ITALIC),
        ));
    } else {
        spans.push(styled(
            format!("+{}", change.added()),
            Style::default().fg(theme.added),
        ));
        spans.push(Span::styled(" ", Style::default().bg(bg)));
        spans.push(styled(
            format!("-{}", change.removed()),
            Style::default().fg(theme.removed),
        ));
    }

    // Border + 1-col pads share the bar; pad content to full width.
    let mut line = vec![
        Span::styled("│".to_string(), Style::default().fg(theme.border).bg(bg)),
        Span::styled(" ".repeat(PAD_X as usize), Style::default().bg(bg)),
    ];
    line.append(&mut spans);
    line.push(Span::styled(
        " ".repeat(PAD_X as usize),
        Style::default().bg(bg),
    ));
    Line::from(line)
}

/// `src/` prefix + `name`, split at the last `/`.
fn split_path(path: &str) -> (String, String) {
    match path.rfind('/') {
        Some(index) => (path[..=index].to_string(), path[index + 1..].to_string()),
        None => (String::new(), path.to_string()),
    }
}

fn note_spans(app: &App, theme: &Theme, file: usize, inner: usize) -> Vec<Span<'static>> {
    let note = app
        .file(file)
        .and_then(|change| change.note.clone())
        .unwrap_or_default();
    vec![Span::styled(
        clip(&note, inner.saturating_sub(2)),
        Style::default()
            .fg(theme.text_muted)
            .add_modifier(Modifier::ITALIC),
    )]
}

fn comment_spans(
    app: &App,
    theme: &Theme,
    file: usize,
    hunk_index: usize,
    inner: usize,
) -> Vec<Span<'static>> {
    let Some(change) = app.file(file) else {
        return Vec::new();
    };
    let Some(hunk) = change.hunks.get(hunk_index) else {
        return Vec::new();
    };
    let comments = app
        .review_queue
        .get_for_hunk(&app.root, &change.path, &hunk.header());
    if comments.is_empty() {
        return Vec::new();
    }
    let joined = comments
        .iter()
        .map(|comment| comment.comment_text.as_str())
        .collect::<Vec<_>>()
        .join(" | ");
    vec![Span::styled(
        clip(&format!("  ↳ {joined}"), inner),
        Style::default()
            .fg(theme.text_muted)
            .add_modifier(Modifier::ITALIC),
    )]
}

#[allow(clippy::too_many_arguments)]
fn diff_spans(
    app: &App,
    theme: &Theme,
    file: usize,
    hunk_index: usize,
    line_index: usize,
    segment: usize,
    inner: usize,
    selected: bool,
) -> Vec<Span<'static>> {
    let Some(change) = app.file(file) else {
        return Vec::new();
    };
    let Some(hunk) = change.hunks.get(hunk_index) else {
        return Vec::new();
    };
    let Some(line) = hunk.lines.get(line_index) else {
        return Vec::new();
    };

    let gutter = app.gutter_width(file, hunk_index);
    let prefix_width = app.prefix_width(file, hunk_index) + 1; // + `▎`
    let capacity = app.line_capacity(file, hunk_index, inner);
    let content = line.content.replace('\t', "    ");
    let chars: Vec<char> = content.chars().collect();

    let start = if app.wrap {
        if segment == 0 {
            0
        } else {
            capacity + (segment - 1) * capacity
        }
    } else {
        app.pan.min(chars.len())
    };
    let end = (start + capacity).min(chars.len());
    let start = start.min(end);
    let ellipsis = !app.wrap && end < chars.len();

    let number = match line.kind {
        LineKind::Add | LineKind::Context => line.new_lineno,
        LineKind::Remove => line.old_lineno,
    }
    .unwrap_or(0);
    let sign = match line.kind {
        LineKind::Add => '+',
        LineKind::Remove => '-',
        LineKind::Context => ' ',
    };
    let base_bg = match line.kind {
        LineKind::Add => theme.added_bg,
        LineKind::Remove => theme.removed_bg,
        LineKind::Context => Color::Reset,
    };
    let base_bg = if base_bg == Color::Reset {
        theme.bg
    } else {
        base_bg
    };
    let sign_color = match line.kind {
        LineKind::Add => theme.added,
        LineKind::Remove => theme.removed,
        LineKind::Context => theme.text_muted,
    };

    let hunk_reviewed = app.is_hunk_reviewed(file, hunk_index);
    let mut spans = Vec::with_capacity(4 + capacity / 4);
    if segment == 0 {
        // Thin `▎` gutter accent + right-aligned muted line number.
        let mut gutter_style = Style::default().fg(theme.accent).bg(base_bg);
        let mut num_style = Style::default()
            .fg(if selected {
                theme.text
            } else {
                theme.text_muted
            })
            .bg(base_bg);
        let mut sign_style = Style::default().fg(sign_color).bg(base_bg);
        if base_bg == Color::Reset && line.kind != LineKind::Context && theme.added != Color::Reset
        {
            sign_style = sign_style.add_modifier(Modifier::REVERSED | Modifier::BOLD);
        }
        if hunk_reviewed {
            gutter_style = gutter_style.add_modifier(Modifier::DIM);
            num_style = num_style.add_modifier(Modifier::DIM);
            sign_style = sign_style.add_modifier(Modifier::DIM);
        }
        spans.push(Span::styled("▎", gutter_style));
        spans.push(Span::styled(format!("{number:>gutter$} "), num_style));
        spans.push(Span::styled(sign.to_string(), sign_style));
        spans.push(Span::styled(" ", Style::default().bg(base_bg)));
    } else {
        spans.push(Span::styled(
            " ".repeat(prefix_width),
            Style::default().bg(base_bg),
        ));
    }

    let tokens = highlight::tokenize(&change.path, &content);
    let char_offsets: Vec<usize> = content.char_indices().map(|(offset, _)| offset).collect();
    let mut syntax: Vec<Option<TokenKind>> = vec![None; chars.len()];
    for token in &tokens {
        let from = char_offsets.partition_point(|offset| *offset < token.range.start);
        let to = char_offsets.partition_point(|offset| *offset < token.range.end);
        if let Some(slice) = syntax.get_mut(from..to.min(chars.len())) {
            for slot in slice {
                *slot = Some(token.kind);
            }
        }
    }

    let mut changed = vec![false; chars.len()];
    if let Some(other) = paired_line(hunk, line_index) {
        let other_content = other.content.replace('\t', "    ");
        let pair = match line.kind {
            LineKind::Remove => highlight::inline_changes(&content, &other_content),
            LineKind::Add => highlight::inline_changes(&other_content, &content),
            LineKind::Context => (Vec::new(), Vec::new()),
        };
        let inline = if line.kind == LineKind::Remove {
            pair.0
        } else {
            pair.1
        };
        for span in inline {
            let from = char_offsets.partition_point(|offset| *offset < span.range.start);
            let to = char_offsets.partition_point(|offset| *offset < span.range.end);
            if let Some(slice) = changed.get_mut(from..to.min(chars.len())) {
                for slot in slice {
                    *slot = true;
                }
            }
        }
    }

    let word_bg = match line.kind {
        LineKind::Add => theme.added_word_bg,
        LineKind::Remove => theme.removed_word_bg,
        LineKind::Context => base_bg,
    };

    let mut runs: Vec<(Style, String)> = Vec::new();
    for index in start..end {
        let mut foreground = match syntax[index] {
            Some(TokenKind::Keyword) => theme.syntax_keyword,
            Some(TokenKind::Str) => theme.syntax_string,
            Some(TokenKind::Comment) => theme.syntax_comment,
            Some(TokenKind::Number) => theme.syntax_number,
            Some(TokenKind::Function) => theme.syntax_type,
            None => theme.text,
        };
        if line.kind == LineKind::Context && !selected && syntax[index].is_none() {
            foreground = theme.text_muted;
        }
        let mut style = Style::default().fg(foreground).bg(base_bg);
        if changed[index] {
            style = style.bg(word_bg).add_modifier(Modifier::BOLD);
        }
        if hunk_reviewed {
            style = style.add_modifier(Modifier::DIM);
        }
        let character = if ellipsis && index + 1 == end {
            '…'
        } else {
            chars[index]
        };
        match runs.last_mut() {
            Some((last_style, text)) if *last_style == style => text.push(character),
            _ => runs.push((style, character.to_string())),
        }
    }
    for (style, text) in runs {
        spans.push(Span::styled(text, style));
    }
    spans
}

/// Pair a `-` line with its `+` counterpart inside the same hunk.
fn paired_line(hunk: &Hunk, index: usize) -> Option<&DiffLine> {
    let line = hunk.lines.get(index)?;
    match line.kind {
        LineKind::Context => None,
        LineKind::Remove => {
            let mut run_start = index;
            while run_start > 0 && hunk.lines[run_start - 1].kind == LineKind::Remove {
                run_start -= 1;
            }
            let offset = index - run_start;
            let add_start = index + 1;
            if hunk.lines.get(add_start)?.kind != LineKind::Add {
                return None;
            }
            hunk.lines.get(add_start + offset)
        }
        LineKind::Add => {
            let mut add_start = index;
            while add_start > 0 && hunk.lines[add_start - 1].kind == LineKind::Add {
                add_start -= 1;
            }
            let offset = index - add_start;
            let mut remove_start = add_start;
            while remove_start > 0 && hunk.lines[remove_start - 1].kind == LineKind::Remove {
                remove_start -= 1;
            }
            if offset >= add_start - remove_start {
                return None;
            }
            hunk.lines.get(remove_start + offset)
        }
    }
}
