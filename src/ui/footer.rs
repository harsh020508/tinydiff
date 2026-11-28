//! Footer: thin `─` top border (rendered by `ui::draw`), one-line key hints.
//!
//! Hint segments are assembled by priority and only rendered when they fit
//! completely — never clipped mid-word. Keys are `theme.text`, labels are
//! `theme.text_muted`. Also hosts the `Shift+C` note prompt, revert confirm,
//! toasts, and the `[`/`]` resize hint.

use ratatui::layout::Rect;
use ratatui::style::Style;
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

pub fn draw(frame: &mut Frame, app: &App, area: Rect) {
    if area.height == 0 || area.width == 0 {
        return;
    }
    let theme = app.theme;
    let inner = inner_width(area.width);
    let key_style = Style::default().fg(theme.text);
    let label_style = Style::default().fg(theme.text_muted);

    let mut spans: Vec<Span<'static>> = Vec::new();
    if let Some(prompt) = &app.prompt {
        match prompt.kind {
            PromptKind::Note => {
                spans.push(Span::styled("Note", key_style));
                spans.push(Span::styled(" ", label_style));
                spans.push(Span::styled(
                    clip(&prompt.input, inner.saturating_sub(5)),
                    key_style,
                ));
                spans.push(Span::styled("▏", key_style));
            }
            PromptKind::ConfirmRevert { .. } => {
                spans.push(Span::styled(
                    clip("revert this hunk? y / n", inner),
                    key_style,
                ));
            }
            PromptKind::ConfirmRollback { ref short_oid } => {
                spans.push(Span::styled(
                    clip(
                        &format!("Rollback entire turn to {short_oid}? [y/N]"),
                        inner,
                    ),
                    key_style,
                ));
            }
        }
    } else if let Some(toast) = app.toast.as_ref().filter(|toast| toast.active()) {
        let color = if toast.error {
            theme.removed
        } else {
            theme.added
        };
        spans.push(Span::styled(
            clip(&toast.text, inner),
            Style::default().fg(color),
        ));
    } else {
        spans.extend(hint_spans(inner, app.ticker, &theme));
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
}
