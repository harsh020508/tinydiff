//! Terminal background/foreground detection via OSC 11 and `COLORFGBG`.
//!
//! When an agent is set to `auto` or `ansi`/`terminal`, the rail needs to know
//! whether the user's terminal is dark or light (and ideally its real RGB
//! background) so it never paints a dark rail in a light terminal or a mismatched
//! diff wash.

use std::io::IsTerminal;
use std::time::Duration;

use crate::session::EnvSnapshot;
use crate::theme::Mode;

/// Detected terminal colors and dark/light classification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalColors {
    pub bg: Option<(u8, u8, u8)>,
    pub mode: Mode,
}

impl TerminalColors {
    pub fn from_bg(bg: (u8, u8, u8)) -> Self {
        Self {
            bg: Some(bg),
            mode: luminance_mode(bg.0, bg.1, bg.2),
        }
    }
}

/// Relative luminance >= 0.5 indicates a light background.
pub fn luminance_mode(r: u8, g: u8, b: u8) -> Mode {
    let lum = (0.2126 * (r as f32) + 0.7152 * (g as f32) + 0.0722 * (b as f32)) / 255.0;
    if lum >= 0.5 {
        Mode::Light
    } else {
        Mode::Dark
    }
}

/// Detect terminal colors: `TINYDIFF_TERMINAL_BG` override -> OSC 11 query
/// (TTY only, 150 ms timeout) -> `COLORFGBG` -> `Mode::Dark`.
pub fn detect(env: &EnvSnapshot) -> TerminalColors {
    if let Some(value) = env.get("TINYDIFF_TERMINAL_BG").filter(|v| !v.is_empty()) {
        if let Some(bg) = parse_bg_override(value) {
            return TerminalColors::from_bg(bg);
        }
    }
    if std::io::stdin().is_terminal() && std::io::stdout().is_terminal() {
        if let Some(bg) = query_osc11(Duration::from_millis(150)) {
            return TerminalColors::from_bg(bg);
        }
    }
    TerminalColors {
        bg: None,
        mode: colorfgbg_mode(env),
    }
}

/// Fallback dark/light detection from `COLORFGBG` (`fg;bg`; bg >= 7 is light).
pub fn colorfgbg_mode(env: &EnvSnapshot) -> Mode {
    let Some(value) = env.get("COLORFGBG") else {
        return Mode::Dark;
    };
    let bg = value.rsplit(';').next().unwrap_or_default().trim();
    match bg.parse::<u32>() {
        Ok(index) if index >= 7 => Mode::Light,
        _ => Mode::Dark,
    }
}

fn parse_bg_override(text: &str) -> Option<(u8, u8, u8)> {
    let trimmed = text.trim();
    if let Some(rgb) = parse_osc_rgb(trimmed) {
        return Some(rgb);
    }
    let hex = trimmed.strip_prefix('#').unwrap_or(trimmed);
    if hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
        let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
        let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
        let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
        return Some((r, g, b));
    }
    None
}

/// Parse an OSC 11 `rgb:RRRR/GGGG/BBBB` payload (1..=4 hex digits per channel).
pub fn parse_osc_rgb(payload: &str) -> Option<(u8, u8, u8)> {
    let idx = payload.find("rgb:")?;
    let rest = &payload[idx + 4..];
    let end = rest
        .find(|c: char| c == '\x07' || c == '\x1b' || c.is_whitespace())
        .unwrap_or(rest.len());
    let mut parts = rest[..end].split('/');
    let r = scale_hex_channel(parts.next()?)?;
    let g = scale_hex_channel(parts.next()?)?;
    let b = scale_hex_channel(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((r, g, b))
}

fn scale_hex_channel(hex: &str) -> Option<u8> {
    if hex.is_empty() || hex.len() > 4 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(hex, 16).ok()?;
    let max = (1u32 << (hex.len() * 4)) - 1;
    Some(((value * 255 + max / 2) / max) as u8)
}

#[cfg(unix)]
fn query_osc11(timeout: Duration) -> Option<(u8, u8, u8)> {
    use ratatui::crossterm::terminal::{disable_raw_mode, enable_raw_mode, is_raw_mode_enabled};
    use std::io::{Read, Write};
    use std::os::fd::AsRawFd;
    use std::time::Instant;

    let was_raw = is_raw_mode_enabled().unwrap_or(false);
    if !was_raw && enable_raw_mode().is_err() {
        return None;
    }

    let result = (|| {
        let mut stdout = std::io::stdout();
        stdout.write_all(b"\x1b]11;?\x07").ok()?;
        stdout.flush().ok()?;

        let fd = std::io::stdin().as_raw_fd();
        let deadline = Instant::now() + timeout;
        let mut buf = Vec::with_capacity(64);
        let mut byte = [0u8; 1];

        while Instant::now() < deadline {
            let remaining = deadline.saturating_duration_since(Instant::now());
            let mut pfd = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            let ms = remaining.as_millis().min(i32::MAX as u128) as i32;
            let ready = unsafe { libc::poll(&mut pfd, 1, ms) };
            if ready <= 0 || (pfd.revents & libc::POLLIN) == 0 {
                break;
            }
            if std::io::stdin().read(&mut byte).ok()? == 0 {
                break;
            }
            buf.push(byte[0]);
            if byte[0] == b'\x07' || buf.ends_with(b"\x1b\\") {
                break;
            }
            if buf.len() >= 128 {
                break;
            }
        }
        let text = std::str::from_utf8(&buf).ok()?;
        parse_osc_rgb(text)
    })();

    if !was_raw {
        let _ = disable_raw_mode();
    }
    result
}

#[cfg(not(unix))]
fn query_osc11(_timeout: Duration) -> Option<(u8, u8, u8)> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_osc_rgb_16bit_and_8bit() {
        assert_eq!(
            parse_osc_rgb("\x1b]11;rgb:1e1e/1e1e/2e2e\x07"),
            Some((0x1e, 0x1e, 0x2e))
        );
        assert_eq!(
            parse_osc_rgb("\x1b]11;rgb:ff/fa/f0\x1b\\"),
            Some((0xff, 0xfa, 0xf0))
        );
        assert_eq!(parse_osc_rgb("rgb:f/f/f"), Some((255, 255, 255)));
        assert_eq!(parse_osc_rgb("not-an-osc"), None);
    }

    #[test]
    fn classifies_luminance_dark_and_light() {
        assert_eq!(luminance_mode(0x19, 0x18, 0x17), Mode::Dark);
        assert_eq!(luminance_mode(0xfa, 0xf8, 0xf4), Mode::Light);
    }

    #[test]
    fn detect_prefers_override_then_colorfgbg() {
        let light = EnvSnapshot::from_pairs(&[("TINYDIFF_TERMINAL_BG", "#faf8f4")]);
        assert_eq!(
            detect(&light),
            TerminalColors {
                bg: Some((0xfa, 0xf8, 0xf4)),
                mode: Mode::Light
            }
        );
        let fgbg = EnvSnapshot::from_pairs(&[("COLORFGBG", "0;15")]);
        assert_eq!(
            detect(&fgbg),
            TerminalColors {
                bg: None,
                mode: Mode::Light
            }
        );
    }
}
