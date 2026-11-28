//! Word-level diff spans and a compact built-in syntax tokenizer.
//!
//! Deliberately tiny: no grammar blobs, just enough per-language knowledge to
//! tint comments, strings, numbers, keywords and call sites.

use std::ops::Range;

use similar::{capture_diff_slices, Algorithm, DiffOp};

/// Kinds the rail tints.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Keyword,
    Str,
    Comment,
    Number,
    Function,
}

/// A byte range of one line carrying a syntax kind.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TokenSpan {
    pub range: Range<usize>,
    pub kind: TokenKind,
}

/// A byte range of one line whose words changed inside a hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlineSpan {
    pub range: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lang {
    Rust,
    Script,
    Python,
    Go,
    CLike,
    Json,
    Toml,
    Yaml,
    Shell,
    Markdown,
    Plain,
}

impl Lang {
    fn from_path(path: &str) -> Self {
        let extension = path
            .rsplit_once('.')
            .map(|(_, ext)| ext.to_ascii_lowercase())
            .unwrap_or_default();
        match extension.as_str() {
            "rs" => Lang::Rust,
            "js" | "jsx" | "ts" | "tsx" | "mjs" | "cjs" | "vue" | "svelte" => Lang::Script,
            "py" => Lang::Python,
            "go" => Lang::Go,
            "c" | "h" | "cc" | "cpp" | "hpp" | "cs" | "java" | "kt" => Lang::CLike,
            "json" => Lang::Json,
            "toml" => Lang::Toml,
            "yml" | "yaml" => Lang::Yaml,
            "sh" | "bash" | "zsh" | "fish" | "ps1" => Lang::Shell,
            "md" | "markdown" => Lang::Markdown,
            _ => Lang::Plain,
        }
    }

    fn keywords(self) -> &'static [&'static str] {
        match self {
            Lang::Rust => &[
                "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
                "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
                "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static", "struct",
                "super", "trait", "true", "type", "unsafe", "use", "where", "while",
            ],
            Lang::Script => &[
                "async",
                "await",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "debugger",
                "default",
                "delete",
                "do",
                "else",
                "export",
                "extends",
                "false",
                "finally",
                "for",
                "from",
                "function",
                "if",
                "import",
                "in",
                "instanceof",
                "let",
                "new",
                "null",
                "of",
                "return",
                "static",
                "super",
                "switch",
                "this",
                "throw",
                "true",
                "try",
                "typeof",
                "undefined",
                "var",
                "void",
                "while",
                "yield",
            ],
            Lang::Python => &[
                "and", "as", "assert", "async", "await", "break", "class", "continue", "def",
                "del", "elif", "else", "except", "False", "finally", "for", "from", "global", "if",
                "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass", "raise",
                "return", "True", "try", "while", "with", "yield",
            ],
            Lang::Go => &[
                "break",
                "case",
                "chan",
                "const",
                "continue",
                "default",
                "defer",
                "else",
                "fallthrough",
                "for",
                "func",
                "go",
                "goto",
                "if",
                "import",
                "interface",
                "map",
                "package",
                "range",
                "return",
                "select",
                "struct",
                "switch",
                "type",
                "var",
            ],
            Lang::CLike => &[
                "auto",
                "break",
                "case",
                "catch",
                "class",
                "const",
                "continue",
                "default",
                "delete",
                "do",
                "else",
                "enum",
                "extern",
                "false",
                "final",
                "for",
                "goto",
                "if",
                "import",
                "inline",
                "namespace",
                "new",
                "null",
                "package",
                "private",
                "protected",
                "public",
                "return",
                "sizeof",
                "static",
                "struct",
                "switch",
                "this",
                "throw",
                "true",
                "try",
                "typedef",
                "union",
                "unsigned",
                "using",
                "virtual",
                "void",
                "volatile",
                "while",
            ],
            Lang::Json => &["true", "false", "null"],
            Lang::Toml => &["true", "false"],
            Lang::Yaml => &["true", "false", "null", "yes", "no", "on", "off"],
            Lang::Shell => &[
                "if", "then", "else", "elif", "fi", "for", "while", "until", "do", "done", "case",
                "esac", "function", "return", "local", "export", "readonly", "in",
            ],
            Lang::Markdown | Lang::Plain => &[],
        }
    }
}

/// Tokenize one source line into keyword/string/comment/number/call spans.
pub fn tokenize(path: &str, line: &str) -> Vec<TokenSpan> {
    let lang = Lang::from_path(path);
    let keywords = lang.keywords();
    let bytes = line.as_bytes();
    let len = bytes.len();
    let mut spans = Vec::new();
    let mut index = 0usize;

    while index < len {
        let ch = bytes[index];
        // Comments to end of line.
        if is_comment_start(lang, bytes, index) {
            spans.push(TokenSpan {
                range: index..len,
                kind: TokenKind::Comment,
            });
            break;
        }
        // Strings.
        if ch == b'"' || ch == b'\'' || ch == b'`' {
            let quote = ch;
            let start = index;
            index += 1;
            while index < len {
                if bytes[index] == b'\\' {
                    index += 2;
                    continue;
                }
                if bytes[index] == quote {
                    index += 1;
                    break;
                }
                index += 1;
            }
            spans.push(TokenSpan {
                range: start..index.min(len),
                kind: TokenKind::Str,
            });
            continue;
        }
        // Numbers.
        if ch.is_ascii_digit()
            || (ch == b'.' && bytes.get(index + 1).is_some_and(u8::is_ascii_digit))
        {
            let start = index;
            index += 1;
            while index < len
                && (bytes[index].is_ascii_alphanumeric()
                    || matches!(bytes[index], b'.' | b'_' | b'x' | b'X' | b'+' | b'-'))
            {
                index += 1;
            }
            spans.push(TokenSpan {
                range: start..index,
                kind: TokenKind::Number,
            });
            continue;
        }
        // Identifiers / keywords / call sites.
        if ch.is_ascii_alphabetic() || ch == b'_' {
            let start = index;
            index += 1;
            while index < len && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_') {
                index += 1;
            }
            let word = &line[start..index];
            if keywords.contains(&word) {
                spans.push(TokenSpan {
                    range: start..index,
                    kind: TokenKind::Keyword,
                });
            } else if bytes.get(index).is_some_and(|next| *next == b'(') {
                spans.push(TokenSpan {
                    range: start..index,
                    kind: TokenKind::Function,
                });
            }
            continue;
        }
        index += 1;
    }
    spans
}

fn is_comment_start(lang: Lang, bytes: &[u8], index: usize) -> bool {
    match lang {
        Lang::Rust | Lang::Script | Lang::Go | Lang::CLike | Lang::Json | Lang::Toml => {
            bytes.get(index) == Some(&b'/') && bytes.get(index + 1) == Some(&b'/')
        }
        Lang::Python | Lang::Shell | Lang::Yaml => bytes.get(index) == Some(&b'#'),
        _ => false,
    }
}

/// Word-level inline changed ranges for a `-`/`+` line pair.
///
/// Returns `(removed_spans, added_spans)` byte ranges into `old` / `new`.
pub fn inline_changes(old: &str, new: &str) -> (Vec<InlineSpan>, Vec<InlineSpan>) {
    let old_chars: Vec<char> = old.chars().collect();
    let new_chars: Vec<char> = new.chars().collect();
    let old_bytes = byte_offsets(old);
    let new_bytes = byte_offsets(new);
    let mut removed = Vec::new();
    let mut added = Vec::new();

    for op in capture_diff_slices(Algorithm::Myers, &old_chars, &new_chars) {
        match op {
            DiffOp::Equal { .. } => {}
            DiffOp::Delete {
                old_index, old_len, ..
            } => {
                push_range(&mut removed, &old_bytes, old_index, old_len, old.len());
            }
            DiffOp::Insert {
                new_index, new_len, ..
            } => {
                push_range(&mut added, &new_bytes, new_index, new_len, new.len());
            }
            DiffOp::Replace {
                old_index,
                old_len,
                new_index,
                new_len,
            } => {
                push_range(&mut removed, &old_bytes, old_index, old_len, old.len());
                push_range(&mut added, &new_bytes, new_index, new_len, new.len());
            }
        }
    }
    (removed, added)
}

fn byte_offsets(text: &str) -> Vec<usize> {
    let mut offsets: Vec<usize> = text.char_indices().map(|(offset, _)| offset).collect();
    offsets.push(text.len());
    offsets
}

fn push_range(
    out: &mut Vec<InlineSpan>,
    offsets: &[usize],
    index: usize,
    len: usize,
    total: usize,
) {
    if len == 0 {
        return;
    }
    let start = offsets.get(index).copied().unwrap_or(total);
    let end = offsets.get(index + len).copied().unwrap_or(total);
    if start < end {
        out.push(InlineSpan { range: start..end });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keyword_string_comment_number_function() {
        let line = r#"fn render(x: u32) { // hi"#; // trailing comment test separate
        let spans = tokenize(
            "src/main.rs",
            r#"fn render(x: u32) { println!("ok"); } // c"#,
        );
        let kinds: Vec<TokenKind> = spans.iter().map(|s| s.kind).collect();
        assert!(kinds.contains(&TokenKind::Keyword), "{spans:?}");
        assert!(
            kinds.contains(&TokenKind::Number) || kinds.contains(&TokenKind::Str),
            "{spans:?}"
        );
        assert!(kinds.contains(&TokenKind::Function), "{spans:?}");
        assert!(kinds.contains(&TokenKind::Comment), "{spans:?}");
        assert!(kinds.contains(&TokenKind::Str), "{spans:?}");
        let _ = line;
    }

    #[test]
    fn numbers_and_strings() {
        let spans = tokenize("x.js", r#"const a = 0x1F + 3.14 + "s";"#);
        assert!(spans.iter().any(|s| s.kind == TokenKind::Keyword));
        assert!(spans.iter().any(|s| s.kind == TokenKind::Number));
        assert!(spans.iter().any(|s| s.kind == TokenKind::Str));
    }

    #[test]
    fn comment_markers_per_language() {
        assert!(tokenize("x.rs", "a // c")
            .iter()
            .any(|s| s.kind == TokenKind::Comment));
        assert!(tokenize("x.py", "a # c")
            .iter()
            .any(|s| s.kind == TokenKind::Comment));
        assert!(tokenize("x.yml", "a: 1 # c")
            .iter()
            .any(|s| s.kind == TokenKind::Comment));
    }

    #[test]
    fn word_level_inline_changes() {
        let (removed, added) = inline_changes("const ttl = 3600;", "const ttl = 7200;");
        assert!(!removed.is_empty());
        assert!(!added.is_empty());
        // unchanged prefix `const ttl = ` is not flagged
        let old = "const ttl = 3600;";
        assert!(removed.iter().all(|s| old[s.range.clone()].contains('3')
            || old[s.range.clone()].contains('6')
            || old[s.range.clone()].contains('0')));
    }

    #[test]
    fn identical_lines_have_no_inline_changes() {
        let (removed, added) = inline_changes("same", "same");
        assert!(removed.is_empty());
        assert!(added.is_empty());
    }

    #[test]
    fn added_and_removed_word_spans() {
        let (removed, added) = inline_changes("hello world", "hello there");
        assert!(!removed.is_empty());
        assert!(!added.is_empty());
    }
}
