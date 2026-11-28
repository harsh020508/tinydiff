//! Clipboard backends: system clipboard via `arboard`, OSC 52 fallback.
//!
//! `c` / `Shift+C` copy `@path:start-end` + the hunk. On headless/SSH/tmux
//! terminals the system clipboard may be unavailable; an OSC 52 escape sequence
//! asks the host terminal to set its own clipboard instead. No heavy crates:
//! base64 is hand-rolled.

use std::io::Write;

/// Which backend successfully received the text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipboardBackend {
    /// OS clipboard through `arboard`.
    System,
    /// OSC 52 escape written to the terminal.
    Osc52,
}

impl ClipboardBackend {
    pub fn label(self) -> &'static str {
        match self {
            ClipboardBackend::System => "system",
            ClipboardBackend::Osc52 => "osc52",
        }
    }
}

/// Copy `text`, preferring the system clipboard, falling back to OSC 52.
pub fn copy(text: &str) -> Result<ClipboardBackend, String> {
    if let Ok(mut clipboard) = arboard::Clipboard::new() {
        if clipboard.set_text(text.to_string()).is_ok() {
            return Ok(ClipboardBackend::System);
        }
    }
    osc52(text)?;
    Ok(ClipboardBackend::Osc52)
}

/// OSC 52: `ESC ] 52 ; c ; <base64> BEL`.
fn osc52(text: &str) -> Result<(), String> {
    let sequence = format!("\x1b]52;c;{}\x07", base64(text.as_bytes()));
    let mut out = std::io::stdout();
    out.write_all(sequence.as_bytes())
        .map_err(|err| err.to_string())?;
    out.flush().map_err(|err| err.to_string())
}

/// Minimal RFC 4648 base64 (no padding tricks needed for OSC 52).
fn base64(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(ALPHABET[((n >> 18) & 63) as usize] as char);
        out.push(ALPHABET[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 {
            ALPHABET[((n >> 6) & 63) as usize] as char
        } else {
            '='
        });
        out.push(if chunk.len() > 2 {
            ALPHABET[(n & 63) as usize] as char
        } else {
            '='
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_encodes_rfc4648() {
        assert_eq!(base64(b""), "");
        assert_eq!(base64(b"f"), "Zg==");
        assert_eq!(base64(b"fo"), "Zm8=");
        assert_eq!(base64(b"foo"), "Zm9v");
        assert_eq!(base64(b"foob"), "Zm9vYg==");
        assert_eq!(base64(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64(b"hello, tinydiff"), "aGVsbG8sIHRpbnlkaWZm");
    }

    #[test]
    fn base64_handles_arbitrary_bytes() {
        let data: Vec<u8> = (0u8..=255).collect();
        let encoded = base64(&data);
        assert_eq!(encoded.len(), 344); // 256 bytes -> 344 base64 chars incl padding
        assert!(encoded
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '='));
    }

    #[test]
    fn osc52_sequence_format() {
        // `\x1b]52;c;<base64>\x07`. We assert construction, not stdout.
        let payload = base64(b"@file:1-2\npatch");
        let sequence = format!("\x1b]52;c;{payload}\x07");
        assert!(sequence.starts_with("\x1b]52;c;"));
        assert!(sequence.ends_with('\x07'));
    }

    #[test]
    fn backend_labels() {
        assert_eq!(ClipboardBackend::System.label(), "system");
        assert_eq!(ClipboardBackend::Osc52.label(), "osc52");
    }
}
