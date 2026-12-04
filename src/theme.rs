//! Universal automatic agent theme engine.
//!
//! The rail never asks the user to pick a theme. [`resolve`] takes the agent
//! name and repository root from `focus.json`, walks that agent's real config
//! and state locations, and returns a full matte-truecolor [`Theme`]. Every
//! directory that can influence the result is reported in [`Resolved::watch`]
//! so the filesystem watcher can retarget to it and deliver a hot reload on
//! atomic temp-file renames.
//!
//! [`Color::Reset`] appears only when the paired agent is explicitly set to
//! `system`/`ansi`, or when `NO_COLOR` is honored; every built-in palette is
//! matte truecolor RGB. Lightweight hand-rolled readers parse JSONC, TOML
//! (`tui.theme`) and YAML (`aider.conf.yml`) without extra dependencies.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

use ratatui::style::Color;
use serde_json::Value;

use crate::session::EnvSnapshot;

/// Dark or light variant of a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

/// The semantic palette the UI draws with.
///
/// `Color::Reset` only appears when the paired agent is explicitly configured
/// for `system`/`ansi`; every built-in palette is truecolor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Whole-rail background; fills every cell so there is no pure-black seam.
    pub bg: Color,
    /// Secondary panel / inactive scope background.
    pub bg_panel: Color,
    /// Selected-row wash, derived from `bg` + `accent` unless set explicitly.
    pub bg_selected: Color,
    /// Full-width bar on the active/expanded file header.
    pub bg_active_file: Color,
    /// Subtle hairline border and `─` separators.
    pub border: Color,
    pub text: Color,
    pub text_muted: Color,
    pub accent: Color,
    /// Added-sign color.
    pub added: Color,
    /// Low-saturation added-line wash.
    pub added_bg: Color,
    /// Brighter added-word wash, only on changed tokens.
    pub added_word_bg: Color,
    pub removed: Color,
    pub removed_bg: Color,
    pub removed_word_bg: Color,
    pub syntax_keyword: Color,
    pub syntax_string: Color,
    pub syntax_comment: Color,
    pub syntax_number: Color,
    pub syntax_type: Color,
}

impl Theme {
    /// `NO_COLOR` / explicit `system`/`ansi`: keep layout, drop pigment.
    pub fn plain() -> Self {
        Theme {
            bg: Color::Reset,
            bg_panel: Color::Reset,
            bg_selected: Color::Reset,
            bg_active_file: Color::Reset,
            border: Color::Reset,
            text: Color::Reset,
            text_muted: Color::Reset,
            accent: Color::Reset,
            added: Color::Reset,
            added_bg: Color::Reset,
            added_word_bg: Color::Reset,
            removed: Color::Reset,
            removed_bg: Color::Reset,
            removed_word_bg: Color::Reset,
            syntax_keyword: Color::Reset,
            syntax_string: Color::Reset,
            syntax_comment: Color::Reset,
            syntax_number: Color::Reset,
            syntax_type: Color::Reset,
        }
    }

    /// Explicit `system`/`ansi` or `terminal`: keep `Color::Reset` for the
    /// terminal's own background, keep ANSI colors for signs/syntax, and blend
    /// diff washes when the terminal's real RGB background is known.
    pub fn ansi(terminal_bg: Option<(u8, u8, u8)>) -> Self {
        let (added_bg, added_word_bg, removed_bg, removed_word_bg) = match terminal_bg {
            Some((r, g, b)) => {
                let bg = ((r as u32) << 16) | ((g as u32) << 8) | (b as u32);
                let is_light = crate::terminal_colors::luminance_mode(r, g, b) == Mode::Light;
                let (add_rgb, rem_rgb) = if is_light {
                    (0x1f7a42, 0xb83a3a)
                } else {
                    (0x50fa7b, 0xff5555)
                };
                (
                    rgb(mix(bg, add_rgb, 0.13)),
                    rgb(mix(bg, add_rgb, 0.30)),
                    rgb(mix(bg, rem_rgb, 0.12)),
                    rgb(mix(bg, rem_rgb, 0.28)),
                )
            }
            None => (Color::Reset, Color::Reset, Color::Reset, Color::Reset),
        };
        Theme {
            bg: Color::Reset,
            bg_panel: Color::Reset,
            bg_selected: Color::Reset,
            bg_active_file: Color::Reset,
            border: Color::DarkGray,
            text: Color::Reset,
            text_muted: Color::DarkGray,
            accent: Color::Blue,
            added: Color::Green,
            added_bg,
            added_word_bg,
            removed: Color::Red,
            removed_bg,
            removed_word_bg,
            syntax_keyword: Color::Magenta,
            syntax_string: Color::Green,
            syntax_comment: Color::DarkGray,
            syntax_number: Color::Yellow,
            syntax_type: Color::Cyan,
        }
    }

    /// Explicit `system`/`ansi`: defer background to the terminal while keeping
    /// distinct ANSI added/removed colors.
    pub fn system() -> Self {
        Theme::ansi(None)
    }
}

/// Compact palette seed: 14 colors; `bg_selected` and diff wash backgrounds
/// are derived by color mixing so palettes stay cohesive and small.
#[derive(Clone, Copy)]
struct Seed {
    bg: u32,
    panel: u32,
    active: u32,
    border: u32,
    text: u32,
    muted: u32,
    accent: u32,
    added: u32,
    removed: u32,
    keyword: u32,
    string: u32,
    comment: u32,
    number: u32,
    ty: u32,
}

macro_rules! seed {
    ($bg:expr, $panel:expr, $active:expr, $border:expr, $text:expr, $muted:expr, $accent:expr, $added:expr, $removed:expr, $keyword:expr, $string:expr, $comment:expr, $number:expr, $ty:expr) => {
        Seed {
            bg: $bg,
            panel: $panel,
            active: $active,
            border: $border,
            text: $text,
            muted: $muted,
            accent: $accent,
            added: $added,
            removed: $removed,
            keyword: $keyword,
            string: $string,
            comment: $comment,
            number: $number,
            ty: $ty,
        }
    };
}

mod generated;

impl Seed {
    fn theme(&self) -> Theme {
        Theme {
            bg: rgb(self.bg),
            bg_panel: rgb(self.panel),
            bg_selected: rgb(mix(self.bg, self.accent, 0.14)),
            bg_active_file: rgb(self.active),
            border: rgb(self.border),
            text: rgb(self.text),
            text_muted: rgb(self.muted),
            accent: rgb(self.accent),
            added: rgb(self.added),
            added_bg: rgb(mix(self.bg, self.added, 0.13)),
            added_word_bg: rgb(mix(self.bg, self.added, 0.30)),
            removed: rgb(self.removed),
            removed_bg: rgb(mix(self.bg, self.removed, 0.12)),
            removed_word_bg: rgb(mix(self.bg, self.removed, 0.28)),
            syntax_keyword: rgb(self.keyword),
            syntax_string: rgb(self.string),
            syntax_comment: rgb(self.comment),
            syntax_number: rgb(self.number),
            syntax_type: rgb(self.ty),
        }
    }
}

fn rgb(value: u32) -> Color {
    Color::Rgb(
        ((value >> 16) & 0xff) as u8,
        ((value >> 8) & 0xff) as u8,
        (value & 0xff) as u8,
    )
}

/// Linear blend in sRGB space; close enough for matte washes and cheap.
fn mix(from: u32, to: u32, amount: f32) -> u32 {
    let channel = |shift: u32| {
        let a = ((from >> shift) & 0xff) as f32;
        let b = ((to >> shift) & 0xff) as f32;
        (a + (b - a) * amount).round().clamp(0.0, 255.0) as u32
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// Parse `#rrggbb`, `#rgb`, `rgb(r,g,b)`, `ansi256(n)`, or `ansi:<name>`.
fn parse_color(text: &str) -> Option<Color> {
    let trimmed = text.trim();
    if let Some(color) = parse_hex(trimmed) {
        return Some(color);
    }
    if let Some(hex3) = trimmed.strip_prefix('#') {
        if hex3.len() == 3 && hex3.chars().all(|ch| ch.is_ascii_hexdigit()) {
            let bytes = hex3.as_bytes();
            let expand = |b: u8| -> Option<u8> {
                let v = u8::from_str_radix(std::str::from_utf8(&[b]).ok()?, 16).ok()?;
                Some((v << 4) | v)
            };
            return Some(Color::Rgb(
                expand(bytes[0])?,
                expand(bytes[1])?,
                expand(bytes[2])?,
            ));
        }
    }
    let lower = trimmed.to_ascii_lowercase();
    if let Some(inner) = lower.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        let parts: Vec<&str> = inner.split(',').map(str::trim).collect();
        if parts.len() == 3 {
            if let (Ok(r), Ok(g), Ok(b)) = (
                parts[0].parse::<u8>(),
                parts[1].parse::<u8>(),
                parts[2].parse::<u8>(),
            ) {
                return Some(Color::Rgb(r, g, b));
            }
        }
        return None;
    }
    if let Some(inner) = lower
        .strip_prefix("ansi256(")
        .and_then(|s| s.strip_suffix(')'))
    {
        return inner.trim().parse::<u8>().ok().map(Color::Indexed);
    }
    if let Some(name) = lower.strip_prefix("ansi:") {
        return parse_ansi_name(name.trim());
    }
    None
}

fn parse_ansi_name(name: &str) -> Option<Color> {
    let key = normalize(name);
    Some(match key.as_str() {
        "black" => Color::Black,
        "red" => Color::Red,
        "green" => Color::Green,
        "yellow" => Color::Yellow,
        "blue" => Color::Blue,
        "magenta" => Color::Magenta,
        "cyan" => Color::Cyan,
        "white" => Color::White,
        "blackbright" | "brightblack" | "gray" | "grey" => Color::DarkGray,
        "redbright" | "brightred" => Color::LightRed,
        "greenbright" | "brightgreen" => Color::LightGreen,
        "yellowbright" | "brightyellow" => Color::LightYellow,
        "bluebright" | "brightblue" => Color::LightBlue,
        "magentabright" | "brightmagenta" => Color::LightMagenta,
        "cyanbright" | "brightcyan" => Color::LightCyan,
        "whitebright" | "brightwhite" => Color::Gray,
        _ => return None,
    })
}

/// Parse `#rrggbb` (or `rrggbb`) into a color.
fn parse_hex(text: &str) -> Option<Color> {
    let hex = text.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

// --- palettes --------------------------------------------------------------
//      bg      panel   active  border  text    muted   accent  added   removed keyword string  comment number  type

// Agent defaults (dark + light variants).
const OPENCODE: Seed = seed!(
    0x141414, 0x1c1c1c, 0x262626, 0x2e2e2e, 0xe6e6e6, 0x9a9a9a, 0xfab283, 0x7fd88f, 0xe06c75,
    0xfab283, 0xa8d8a8, 0x6b6b6b, 0xf0c987, 0x5c9cf5
);
const OPENCODE_LIGHT: Seed = seed!(
    0xfdfcfb, 0xf3f1ee, 0xeae6e1, 0xd8d3cc, 0x1f1d1b, 0x6c6863, 0xb85c1f, 0x2f7a44, 0xb83a3a,
    0xb85c1f, 0x2f7a44, 0x8a857e, 0x8a5a12, 0x2b5fa8
);
const CLAUDE: Seed = seed!(
    0x191817, 0x201f1d, 0x2a2825, 0x34312d, 0xf0eee6, 0xa09c93, 0xd97757, 0x8ab27a, 0xe0715f,
    0xd97757, 0xa8c090, 0x7a766e, 0xe0b080, 0x9db8d2
);
const CLAUDE_LIGHT: Seed = seed!(
    0xfaf8f4, 0xf0ede6, 0xe7e2d8, 0xd6d0c4, 0x22201d, 0x6d675d, 0xb4522f, 0x4a7a4a, 0xb0402f,
    0xb4522f, 0x4a7a4a, 0x8b857a, 0x8c5a17, 0x3c6d8f
);
const CODEX: Seed = seed!(
    0x121417, 0x191c20, 0x21252a, 0x2b3037, 0xe4e7eb, 0x8b949e, 0xb8c4cf, 0x4fbf8f, 0xd9636b,
    0xc2ccd6, 0x6fcf97, 0x6a737d, 0xc9a86a, 0x8ab4c8
);
const CODEX_LIGHT: Seed = seed!(
    0xfbfbfc, 0xf1f3f5, 0xe7eaee, 0xd3d8de, 0x1b1f24, 0x5d6670, 0x38434e, 0x1a7f4b, 0xb83840,
    0x36414c, 0x1a7f4b, 0x7a838c, 0x8a6415, 0x275d7a
);
const GEMINI: Seed = seed!(
    0x131720, 0x1a1f2b, 0x222836, 0x2b3242, 0xe2e6ee, 0x93a0b5, 0x8ab4f8, 0x7ddba0, 0xef7a85,
    0x8ab4f8, 0xa8d8a8, 0x6b7688, 0xe3c08a, 0x9fc7f0
);
const GEMINI_LIGHT: Seed = seed!(
    0xf9fafc, 0xeff2f8, 0xe5eaf4, 0xd2d9e6, 0x1a1e26, 0x5c6675, 0x1a5fbf, 0x1f7a42, 0xb0323c,
    0x1a5fbf, 0x1f7a42, 0x76808f, 0x8a5c00, 0x125c8c
);
const COPILOT: Seed = seed!(
    0x0d1117, 0x161b22, 0x21262d, 0x30363d, 0xe6edf3, 0x8b949e, 0x58a6ff, 0x3fb950, 0xf85149,
    0xff7b72, 0xa5d6ff, 0x8b949e, 0x79c0ff, 0xffa657
);
const COPILOT_LIGHT: Seed = seed!(
    0xffffff, 0xf6f8fa, 0xeaeef2, 0xd0d7de, 0x1f2328, 0x59636e, 0x0969da, 0x1a7f37, 0xcf222e,
    0xcf222e, 0x0a3069, 0x6e7781, 0x0550ae, 0x953800
);
const CURSOR: Seed = seed!(
    0x181818, 0x1f1f1f, 0x2a2a2a, 0x333333, 0xe4e4e4, 0x9b9b9b, 0x7aa2f7, 0x6fcf8e, 0xe06c75,
    0xc792ea, 0x9ece6a, 0x6b6b6b, 0xe0af68, 0x7dcfff
);
const CURSOR_LIGHT: Seed = seed!(
    0xfafafa, 0xf1f1f1, 0xe8e8e8, 0xd6d6d6, 0x1c1c1c, 0x6b6b6b, 0x3f6fd8, 0x2f8a4f, 0xc23b3b,
    0x8f3fb5, 0x2f7a3f, 0x8a8a8a, 0x8a5a12, 0x1f6f9e
);
const DROID: Seed = seed!(
    0x161618, 0x1d1d20, 0x27272b, 0x313136, 0xe6e6e6, 0x9a9a9f, 0xf0a35e, 0x79c98a, 0xe2726e,
    0xf0a35e, 0x9fd08f, 0x6e6e73, 0xe8c07a, 0x8fb8e0
);
const DROID_LIGHT: Seed = seed!(
    0xfbfaf8, 0xf2f0ec, 0xe9e6e0, 0xd8d3ca, 0x1f1d1a, 0x6f6a62, 0xc4701c, 0x2f7a3f, 0xb8402f,
    0xc4701c, 0x2f7a3f, 0x8b857c, 0x8a5a12, 0x2b5f96
);
const CLINE: Seed = seed!(
    0x15171c, 0x1c1f26, 0x252932, 0x2e333d, 0xe4e7ee, 0x8f97a6, 0x8899ff, 0x6fcf8e, 0xe0727f,
    0x8899ff, 0x9fd8b0, 0x6b7280, 0xe8c07a, 0x8fc7e8
);
const CLINE_LIGHT: Seed = seed!(
    0xfbfbfd, 0xf2f3f8, 0xe9eaf2, 0xd6d8e2, 0x1b1e26, 0x626878, 0x5560d8, 0x2f7a4a, 0xb83a4a,
    0x5560d8, 0x2f7a4a, 0x7c8290, 0x8a5a12, 0x1f6f9e
);
const AIDER: Seed = seed!(
    0x17191a, 0x1e2122, 0x262a2b, 0x2f3435, 0xe5e8e9, 0x92999b, 0x7dd3a0, 0x7dd3a0, 0xe0727f,
    0x7dd3a0, 0xa8d8b0, 0x6b7274, 0xe8c07a, 0x8fb8d8
);
const AIDER_LIGHT: Seed = seed!(
    0xfbfbfa, 0xf2f3f2, 0xe8eae8, 0xd5d8d5, 0x1c1f1e, 0x666d6a, 0x1f7a4d, 0x1f7a4d, 0xb03a3a,
    0x1f7a4d, 0x2f7a4a, 0x7f8683, 0x8a5a12, 0x1f6f9e
);
// Universal shell / other agents.
const SLATE: Seed = seed!(
    0x1b212b, 0x222933, 0x2a323d, 0x333c49, 0xdfe5ec, 0x8d98a7, 0x7aa2f7, 0x7ec699, 0xe0878b,
    0xa9b8ff, 0x9fd8b0, 0x6b7688, 0xe8c07a, 0x8fc7e8
);
const SLATE_LIGHT: Seed = seed!(
    0xf7f8fa, 0xeef0f4, 0xe4e7ed, 0xd2d7df, 0x1b2027, 0x5f6874, 0x3a6fce, 0x2e8a57, 0xc0392b,
    0x5b45c9, 0x2e8a57, 0x7c8592, 0x8a5a12, 0x1f6f9e
);

// Shared presets any agent `/theme` or `code-theme` pick can match.
const TOKYONIGHT: Seed = seed!(
    0x1a1b26, 0x1f2335, 0x292e42, 0x2f3549, 0xc0caf5, 0x7b85a8, 0x7aa2f7, 0x9ece6a, 0xf7768e,
    0xbb9af7, 0x9ece6a, 0x565f89, 0xff9e64, 0x2ac3de
);
const CATPPUCCIN_MOCHA: Seed = seed!(
    0x1e1e2e, 0x181825, 0x313244, 0x313244, 0xcdd6f4, 0x7f849c, 0xcba6f7, 0xa6e3a1, 0xf38ba8,
    0xcba6f7, 0xa6e3a1, 0x6c7086, 0xfab387, 0x89b4fa
);
const CATPPUCCIN_MACCHIATO: Seed = seed!(
    0x24273a, 0x1e2030, 0x363a4f, 0x363a4f, 0xcad3f5, 0x8087a2, 0xc6a0f6, 0xa6da95, 0xed8796,
    0xc6a0f6, 0xa6da95, 0x6e738d, 0xf5a97f, 0x8aadf4
);
const CATPPUCCIN_FRAPPE: Seed = seed!(
    0x303446, 0x292c3c, 0x414559, 0x414559, 0xc6d0f5, 0x838ba7, 0xca9ee6, 0xa6d189, 0xe78284,
    0xca9ee6, 0xa6d189, 0x737994, 0xef9f76, 0x8caaee
);
const CATPPUCCIN_LATTE: Seed = seed!(
    0xeff1f5, 0xe6e9ef, 0xdce0e8, 0xccd0da, 0x4c4f69, 0x8c8fa1, 0x8839ef, 0x40a02b, 0xd20f39,
    0x8839ef, 0x40a02b, 0x9ca0b0, 0xfe640b, 0x1e66f5
);
const GRUVBOX_DARK: Seed = seed!(
    0x1d2021, 0x282828, 0x32302f, 0x3c3836, 0xebdbb2, 0xa89984, 0xfabd2f, 0xb8bb26, 0xfb4934,
    0xfb4934, 0xb8bb26, 0x928374, 0xd3869b, 0x83a598
);
const GRUVBOX_LIGHT: Seed = seed!(
    0xfbf1c7, 0xf2e5bc, 0xebdbb2, 0xd5c4a1, 0x3c3836, 0x7c6f64, 0xb57614, 0x79740e, 0x9d0006,
    0x9d0006, 0x79740e, 0x928374, 0x8f3f71, 0x076678
);
const NORD: Seed = seed!(
    0x2e3440, 0x292e39, 0x3b4252, 0x434c5e, 0xd8dee9, 0x7f8a9f, 0x88c0d0, 0xa3be8c, 0xbf616a,
    0x81a1c1, 0xa3be8c, 0x616e88, 0xb48ead, 0x8fbcbb
);
const KANAGAWA: Seed = seed!(
    0x1f1f28, 0x16161d, 0x2a2a37, 0x2d2d3a, 0xdcd7ba, 0x727169, 0x7e9cd8, 0x98bb6c, 0xe46876,
    0x957fb8, 0x98bb6c, 0x5f6470, 0xd27e99, 0x7fb4ca
);
const ONE_DARK: Seed = seed!(
    0x282c34, 0x21252b, 0x2f343e, 0x3a404b, 0xabb2bf, 0x6b7380, 0x61afef, 0x98c379, 0xe06c75,
    0xc678dd, 0x98c379, 0x5c6370, 0xd19a66, 0xe5c07b
);
const EVERFOREST: Seed = seed!(
    0x2b3339, 0x232a2e, 0x323c42, 0x3a464c, 0xd3c6aa, 0x859289, 0xa7c080, 0xa7c080, 0xe67e80,
    0xe67e80, 0xa7c080, 0x7a8478, 0xdbbc7f, 0x7fbbb3
);
const AYU: Seed = seed!(
    0x0f1419, 0x131a21, 0x1b222c, 0x232b36, 0xd8d8d8, 0x6c7680, 0xffb454, 0xaad94c, 0xf26d78,
    0xff7733, 0xaad94c, 0x5c6773, 0xe6b673, 0x59c2ff
);
const DRACULA: Seed = seed!(
    0x282a36, 0x21222c, 0x343746, 0x3c3f52, 0xf8f8f2, 0x737a95, 0xbd93f9, 0x50fa7b, 0xff5555,
    0xff79c6, 0xf1fa8c, 0x6272a4, 0xbd93f9, 0x8be9fd
);
const ROSEPINE: Seed = seed!(
    0x191724, 0x1f1d2e, 0x26233a, 0x2c2a3d, 0xe0def4, 0x6e6a86, 0xc4a7e7, 0x9ccfd8, 0xeb6f92,
    0xc4a7e7, 0xf6c177, 0x6e6a86, 0xebbcba, 0x9ccfd8
);
const ROSEPINE_DAWN: Seed = seed!(
    0xfaf4ed, 0xfffaf3, 0xf2e9e1, 0xe0d8d0, 0x575279, 0x9893a5, 0x907aa9, 0x56949f, 0xb4637a,
    0x907aa9, 0xea9d34, 0x9893a5, 0xd7827e, 0x286983
);
const SOLARIZED_DARK: Seed = seed!(
    0x002b36, 0x073642, 0x0b3f4b, 0x14505c, 0x93a1a1, 0x657b83, 0x268bd2, 0x859900, 0xdc322f,
    0x859900, 0x2aa198, 0x586e75, 0xd33682, 0xb58900
);
const SOLARIZED_LIGHT: Seed = seed!(
    0xfdf6e3, 0xeee8d5, 0xe4ddc8, 0xd3cbb7, 0x586e75, 0x93a1a1, 0x268bd2, 0x859900, 0xdc322f,
    0x859900, 0x2aa198, 0x93a1a1, 0xd33682, 0xb58900
);
const MONOKAI: Seed = seed!(
    0x1e1f1c, 0x272822, 0x34352f, 0x3e3f36, 0xf8f8f2, 0x8f908a, 0xa6e22e, 0xa6e22e, 0xf92672,
    0xf92672, 0xe6db74, 0x75715e, 0xae81ff, 0x66d9ef
);
const VESPER: Seed = seed!(
    0x101010, 0x161616, 0x1e1e1e, 0x262626, 0xe8e8e8, 0x7a7a7a, 0xffc799, 0x99ffe4, 0xff8080,
    0xbdbdbd, 0x99ffe4, 0x5c5c5c, 0xffc799, 0xa0a0a0
);
const ZENBURN: Seed = seed!(
    0x3f3f3f, 0x383838, 0x4a4a4a, 0x555555, 0xdcdccc, 0x9f9f9f, 0xf0dfaf, 0x7f9f7f, 0xcc9393,
    0xf0dfaf, 0xcc9393, 0x7f9f7f, 0x8cd0d3, 0xdfdfbf
);
const AURA: Seed = seed!(
    0x15141b, 0x1b1a23, 0x23212e, 0x2d2a3a, 0xedecee, 0x6d6d6d, 0xa277ff, 0x61ffca, 0xff6767,
    0xa277ff, 0x61ffca, 0x4d4d4d, 0xffca85, 0x82e2ff
);
const MATRIX: Seed = seed!(
    0x0b0f0b, 0x101510, 0x162016, 0x1d2b1d, 0xc9f5c9, 0x6f9f6f, 0x3fbf3f, 0x35d06a, 0xd05656,
    0x4fe04f, 0x9be89b, 0x4a6b4a, 0xa8f0a8, 0x6fe0a0
);
const NIGHTOWL: Seed = seed!(
    0x011627, 0x0b2942, 0x143250, 0x1d3b53, 0xd6deeb, 0x637777, 0x82aaff, 0xaddb67, 0xef5350,
    0xc792ea, 0xecc48d, 0x637777, 0xf78c6c, 0x7fdbca
);
const PALENIGHT: Seed = seed!(
    0x292d3e, 0x222436, 0x303449, 0x3a3f58, 0xa6accd, 0x676e95, 0x82aaff, 0xc3e88d, 0xf07178,
    0xc792ea, 0xc3e88d, 0x676e95, 0xf78c6c, 0x89ddff
);
const VERCEL: Seed = seed!(
    0x0a0a0a, 0x111111, 0x191919, 0x242424, 0xededed, 0x888888, 0x3291ff, 0x50e3c2, 0xff5a5f,
    0xededed, 0x50e3c2, 0x666666, 0x3291ff, 0xbdbdbd
);
// GitHub Dark/Light (`copilot`, `github-dark`, `github-light`).
const GITHUB_DARK: Seed = COPILOT;
const GITHUB_LIGHT: Seed = COPILOT_LIGHT;
// Syntect / Codex themes.
const BASE16_OCEAN_DARK: Seed = seed!(
    0x2b303b, 0x232830, 0x343d46, 0x4f5b66, 0xc0c5ce, 0x65737e, 0x8fa1b3, 0xa3be8c, 0xbf616a,
    0xb48ead, 0xa3be8c, 0x65737e, 0xd08770, 0xebcb8b
);
const THEME_1337: Seed = seed!(
    0x191919, 0x212121, 0x2b2b2b, 0x3d3d3d, 0xf8f8f2, 0x6d6d6d, 0x8cdaff, 0x85e89d, 0xff5e5e,
    0xff5e5e, 0xfbe3bf, 0x6d6d6d, 0xfdc253, 0x8cdaff
);
const HIGH_CONTRAST: Seed = seed!(
    0x000000, 0x111111, 0x262626, 0x3a3a3a, 0xffffff, 0xd0d0d0, 0x00ffff, 0x00ff66, 0xff5555,
    0x66ccff, 0xffff66, 0xb8b8b8, 0xffcc66, 0x66ffcc
);
const HIGH_CONTRAST_LIGHT: Seed = seed!(
    0xffffff, 0xf0f0f0, 0xd6e4ff, 0xb3d1ff, 0x000000, 0x333333, 0x0000cc, 0x006600, 0xaa0000,
    0x0044aa, 0x7a3e00, 0x444444, 0x884400, 0x005566
);

fn normalize(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// `system`/`ansi`: defer to the terminal's own colors.
fn is_system(name: &str) -> bool {
    matches!(normalize(name).as_str(), "system" | "ansi")
}

/// Shared preset table: every `/theme` or `code-theme` string an agent can
/// write resolves through this one normalizer.
fn named_seed(name: &str, mode: Mode) -> Option<Seed> {
    let key = normalize(name);
    if let Some(seed) = match key.as_str() {
        "opencode" => Some(OPENCODE),
        "opencodelight" => Some(OPENCODE_LIGHT),
        "claude" | "claudecode" => Some(CLAUDE),
        "claudelight" => Some(CLAUDE_LIGHT),
        "codex" => Some(CODEX),
        "codexlight" => Some(CODEX_LIGHT),
        "gemini" | "geminicli" => Some(GEMINI),
        "geminilight" => Some(GEMINI_LIGHT),
        "copilot" | "githubcopilot" => Some(COPILOT),
        "copilotlight" => Some(COPILOT_LIGHT),
        "cursor" => Some(CURSOR),
        "cursorlight" => Some(CURSOR_LIGHT),
        "droid" | "factory" => Some(DROID),
        "droidlight" => Some(DROID_LIGHT),
        "cline" => Some(CLINE),
        "clinelight" => Some(CLINE_LIGHT),
        "aider" => Some(AIDER),
        "aiderlight" => Some(AIDER_LIGHT),
        "slate" => Some(SLATE),
        "slatelight" => Some(SLATE_LIGHT),
        "tokyonight" | "tokyonightstorm" | "tokyo" => Some(TOKYONIGHT),
        "catppuccin" | "catppuccinmocha" | "mocha" => Some(CATPPUCCIN_MOCHA),
        "catppuccinmacchiato" | "macchiato" => Some(CATPPUCCIN_MACCHIATO),
        "catppuccinfrappe" | "frappe" => Some(CATPPUCCIN_FRAPPE),
        "catppuccinlatte" | "latte" => Some(CATPPUCCIN_LATTE),
        "gruvbox" | "gruvboxdark" => Some(GRUVBOX_DARK),
        "gruvboxlight" => Some(GRUVBOX_LIGHT),
        "nord" => Some(NORD),
        "kanagawa" | "kanagawawave" => Some(KANAGAWA),
        "onedark" | "onehalfdark" => Some(ONE_DARK),
        "everforest" | "evergreen" => Some(EVERFOREST),
        "ayu" | "ayudark" => Some(AYU),
        "dracula" => Some(DRACULA),
        "rosepine" | "rosepinedark" => Some(ROSEPINE),
        "rosepinedawn" => Some(ROSEPINE_DAWN),
        "solarized" | "solarizeddark" => Some(SOLARIZED_DARK),
        "solarizedlight" => Some(SOLARIZED_LIGHT),
        "monokai" => Some(MONOKAI),
        "githubdark" => Some(GITHUB_DARK),
        "githublight" | "githublightdefault" => Some(GITHUB_LIGHT),
        "vesper" => Some(VESPER),
        "zenburn" => Some(ZENBURN),
        "aura" => Some(AURA),
        "matrix" => Some(MATRIX),
        "nightowl" => Some(NIGHTOWL),
        "palenight" => Some(PALENIGHT),
        "vercel" => Some(VERCEL),
        "base16oceandark" => Some(BASE16_OCEAN_DARK),
        "1337" => Some(THEME_1337),
        "highcontrast" | "hc" => Some(match mode {
            Mode::Dark => HIGH_CONTRAST,
            Mode::Light => HIGH_CONTRAST_LIGHT,
        }),
        "highcontrastdark" => Some(HIGH_CONTRAST),
        "highcontrastlight" => Some(HIGH_CONTRAST_LIGHT),
        "onehalflight" => generated::lookup("onedark", Mode::Light),
        _ => None,
    } {
        return Some(seed);
    }
    generated::lookup(&key, mode)
}

/// Look up a preset by the name an agent wrote in its config.
/// `system`/`ansi` map to [`Theme::system`] (terminal-native colors).
pub fn preset(name: &str, mode: Mode) -> Option<Theme> {
    let key = normalize(name);
    if key.is_empty() {
        return None;
    }
    if is_system(name) {
        return Some(Theme::system());
    }
    named_seed(name, mode).map(|seed| seed.theme())
}

/// Built-in default palette for an agent id.
pub fn agent_default(agent: &str, mode: Mode) -> Theme {
    let key = normalize(agent);
    let seed = match (key.as_str(), mode) {
        ("opencode", Mode::Dark) => OPENCODE,
        ("opencode", Mode::Light) => OPENCODE_LIGHT,
        ("claude" | "claudecode", Mode::Dark) => CLAUDE,
        ("claude" | "claudecode", Mode::Light) => CLAUDE_LIGHT,
        ("codex", Mode::Dark) => CODEX,
        ("codex", Mode::Light) => CODEX_LIGHT,
        ("gemini" | "geminicli", Mode::Dark) => GEMINI,
        ("gemini" | "geminicli", Mode::Light) => GEMINI_LIGHT,
        ("copilot" | "githubcopilot", Mode::Dark) => COPILOT,
        ("copilot" | "githubcopilot", Mode::Light) => COPILOT_LIGHT,
        ("cursor", Mode::Dark) => CURSOR,
        ("cursor", Mode::Light) => CURSOR_LIGHT,
        ("droid" | "factory", Mode::Dark) => DROID,
        ("droid" | "factory", Mode::Light) => DROID_LIGHT,
        ("cline", Mode::Dark) => CLINE,
        ("cline", Mode::Light) => CLINE_LIGHT,
        ("aider", Mode::Dark) => AIDER,
        ("aider", Mode::Light) => AIDER_LIGHT,
        (_, Mode::Dark) => SLATE,
        (_, Mode::Light) => SLATE_LIGHT,
    };
    seed.theme()
}

/// Terminal dark/light from [`crate::terminal_colors::detect`].
pub fn terminal_mode(env: &EnvSnapshot) -> Mode {
    crate::terminal_colors::detect(env).mode
}

/// `NO_COLOR` (any non-empty value) disables pigment.
pub fn no_color(env: &EnvSnapshot) -> bool {
    env.get("NO_COLOR").is_some_and(|value| !value.is_empty())
}

fn truthy(env: &EnvSnapshot, key: &str) -> Option<bool> {
    match env.get(key)?.trim().to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

// --- resolution result -----------------------------------------------------

/// A resolved palette plus provenance and the directories to watch.
#[derive(Clone, Debug)]
pub struct Resolved {
    pub theme: Theme,
    /// Where the theme came from, e.g. `opencode:…/kv.json#tokyonight`.
    pub source: String,
    /// Parent directories of active config/state files: changes here mean
    /// "the agent changed its theme"; retarget a debounced watcher to these.
    pub watch: Vec<PathBuf>,
    /// Exact config/state files that influence the resolved theme (used for
    /// watcher event filtering and the 2-second safety poll).
    pub watch_files: Vec<PathBuf>,
    /// Set when the agent named a theme that is not mapped to any preset/custom file.
    pub unmapped: Option<String>,
}

/// Resolve the palette for the paired agent without any user interaction.
///
/// `agent` + `repo` come from `focus.json`; `env` is injectable for tests.
pub fn resolve(agent: Option<&str>, repo: &Path, env: &EnvSnapshot) -> Resolved {
    let terminal = crate::terminal_colors::detect(env);
    resolve_with_terminal(agent, repo, env, &terminal, None)
}

/// Resolve with an explicit [`crate::terminal_colors::TerminalColors`] and optional `--theme` override.
pub fn resolve_with_terminal(
    agent: Option<&str>,
    repo: &Path,
    env: &EnvSnapshot,
    terminal: &crate::terminal_colors::TerminalColors,
    theme_override: Option<&str>,
) -> Resolved {
    if no_color(env) {
        return Resolved {
            theme: Theme::plain(),
            source: "NO_COLOR".to_string(),
            watch: Vec::new(),
            watch_files: Vec::new(),
            unmapped: None,
        };
    }

    let chosen = theme_override
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .or_else(|| {
            env.get("TINYDIFF_THEME")
                .map(str::trim)
                .filter(|v| !v.is_empty())
        });
    if let Some(override_name) = chosen {
        let norm = normalize(override_name);
        if norm != "auto" {
            if matches!(norm.as_str(), "terminal" | "ansi" | "system") {
                return Resolved {
                    theme: Theme::ansi(terminal.bg),
                    source: format!("override:{override_name}"),
                    watch: Vec::new(),
                    watch_files: Vec::new(),
                    unmapped: None,
                };
            }
            if matches!(norm.as_str(), "monochrome" | "mono" | "nocolor") {
                return Resolved {
                    theme: Theme::plain(),
                    source: format!("override:{override_name}"),
                    watch: Vec::new(),
                    watch_files: Vec::new(),
                    unmapped: None,
                };
            }
            let (theme, mapped) =
                named_theme_with_bg("tinydiff", override_name, terminal.mode, terminal.bg);
            return Resolved {
                theme,
                source: if mapped {
                    format!("override:{override_name}")
                } else {
                    format!("override:unmapped({override_name})")
                },
                watch: Vec::new(),
                watch_files: Vec::new(),
                unmapped: (!mapped).then(|| override_name.to_string()),
            };
        }
    }

    let agent = agent
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .unwrap_or("shell");
    let mode = terminal.mode;
    let ctx = Ctx {
        env,
        repo,
        mode,
        terminal_bg: terminal.bg,
        home: env.home(),
    };
    let key = normalize(agent);
    match key.as_str() {
        "opencode" => ctx.opencode(),
        "claude" | "claudecode" => ctx.claude(),
        "codex" => ctx.codex(),
        "gemini" | "geminicli" => ctx.gemini(),
        "qwen" | "qwencode" => ctx.qwen(),
        "copilot" | "githubcopilot" => ctx.copilot(),
        "cursor" => ctx.cursor(),
        "droid" | "factory" => ctx.droid(),
        "cline" => ctx.cline(),
        "aider" => ctx.aider(),
        // Custom entries in `~/.config/tinydiff/agents.toml`, else terminal + `slate`.
        _ => ctx.custom_agent(agent).unwrap_or_else(|| Resolved {
            theme: agent_default("slate", mode),
            source: format!("{agent}:terminal:{}", mode_name(mode)),
            watch: Vec::new(),
            watch_files: Vec::new(),
            unmapped: None,
        }),
    }
}

fn mode_name(mode: Mode) -> &'static str {
    match mode {
        Mode::Dark => "dark",
        Mode::Light => "light",
    }
}

fn dedup(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    for path in paths {
        if !path.as_os_str().is_empty() && !out.contains(&path) {
            out.push(path);
        }
    }
    out
}

struct Ctx<'a> {
    env: &'a EnvSnapshot,
    repo: &'a Path,
    mode: Mode,
    terminal_bg: Option<(u8, u8, u8)>,
    home: Option<PathBuf>,
}

impl Ctx<'_> {
    /// `home` + a slash-separated relative path, tolerant of a missing HOME.
    fn home_path(&self, rel: &str) -> Option<PathBuf> {
        let mut path = self.home.clone()?;
        for part in rel.split('/').filter(|part| !part.is_empty()) {
            path = path.join(part);
        }
        Some(path)
    }

    /// `${KEY:-<home fallback>}`.
    fn env_or_home(&self, key: &str, fallback: &str) -> Option<PathBuf> {
        match self.env.get(key).filter(|value| !value.is_empty()) {
            Some(dir) => Some(PathBuf::from(dir)),
            None => self.home_path(fallback),
        }
    }

    fn opencode_dir(&self) -> Option<PathBuf> {
        self.env_or_home("XDG_CONFIG_HOME", ".config")
            .map(|dir| dir.join("opencode"))
    }

    // --- opencode ---

    fn opencode(&self) -> Resolved {
        let mut watch = Vec::new();
        let mut watch_files = Vec::new();
        let mut state_paths: Vec<PathBuf> = Vec::new();
        if let Some(dir) = self.opencode_dir() {
            watch.push(dir.clone());
            watch.push(dir.join("themes"));
            state_paths.push(dir.join("cli.json"));
            state_paths.push(dir.join("cli.jsonc"));
        }
        let kv_paths: Vec<PathBuf> = [
            ".local/state/opencode/kv.json",
            ".local/share/opencode/kv.json",
        ]
        .iter()
        .filter_map(|rel| self.home_path(rel))
        .collect();
        watch.extend(
            kv_paths
                .iter()
                .filter_map(|path| path.parent().map(Path::to_path_buf)),
        );
        state_paths.extend(kv_paths);
        // Always watch the parents of every config/state file, even when state
        // wins or nothing exists yet (creation must trigger a reload).
        watch.push(self.repo.to_path_buf());
        watch.push(self.repo.join(".opencode"));
        watch.push(self.repo.join(".opencode").join("themes"));
        watch_files.extend(state_paths.iter().cloned());

        let mut env_and_repo_configs: Vec<PathBuf> = Vec::new();
        if let Some(path) = self
            .env
            .get("OPENCODE_TUI_CONFIG")
            .filter(|v| !v.is_empty())
        {
            let path = PathBuf::from(path);
            watch.extend(path.parent().map(Path::to_path_buf));
            env_and_repo_configs.push(path);
        }
        for name in CONFIG_NAMES {
            env_and_repo_configs.push(self.repo.join(name));
        }
        let mut global_configs: Vec<PathBuf> = Vec::new();
        if let Some(dir) = self.opencode_dir() {
            for name in CONFIG_NAMES {
                global_configs.push(dir.join(name));
            }
        }
        watch_files.extend(env_and_repo_configs.iter().cloned());
        watch_files.extend(global_configs.iter().cloned());

        let resolve_from_doc = |path: &Path,
                                watch: &mut Vec<PathBuf>,
                                watch_files: &mut Vec<PathBuf>|
         -> Option<Resolved> {
            let value = read_json_any(path)?;
            let theme = value
                .get("theme")
                .or_else(|| value.get("tui").and_then(|tui| tui.get("theme")))?;
            let mode = match value
                .get("theme_mode")
                .or_else(|| theme.get("mode"))
                .and_then(Value::as_str)
            {
                Some("light") => Mode::Light,
                Some("dark") => Mode::Dark,
                _ => self.mode,
            };
            let name = theme_name(theme, mode);
            if let Some(resolved) =
                self.opencode_named(&name, mode, path.display().to_string(), watch, watch_files)
            {
                return Some(resolved);
            }
            if !name.trim().is_empty() {
                return Some(self.unmapped_resolved(
                    "opencode",
                    &name,
                    mode,
                    watch.clone(),
                    watch_files.clone(),
                ));
            }
            None
        };

        for path in &env_and_repo_configs {
            if let Some(resolved) = resolve_from_doc(path, &mut watch, &mut watch_files) {
                return resolved;
            }
        }

        // Newest interactive state file wins: OpenCode v2 writes `cli.json`,
        // while OpenCode v1 wrote `kv.json` under state or share.
        let mut existing_states: Vec<PathBuf> =
            state_paths.into_iter().filter(|p| p.is_file()).collect();
        existing_states.sort_by_key(|p| std::cmp::Reverse(modified(p)));
        for path in &existing_states {
            if let Some(resolved) = resolve_from_doc(path, &mut watch, &mut watch_files) {
                return resolved;
            }
        }

        for path in &global_configs {
            if let Some(resolved) = resolve_from_doc(path, &mut watch, &mut watch_files) {
                return resolved;
            }
        }

        Resolved {
            theme: agent_default("opencode", self.mode),
            source: "opencode:builtin".to_string(),
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: None,
        }
    }

    fn resolved_named(
        &self,
        agent: &str,
        name: &str,
        mode: Mode,
        watch: Vec<PathBuf>,
        watch_files: Vec<PathBuf>,
    ) -> Resolved {
        let (theme, mapped) = named_theme_with_bg(agent, name, mode, self.terminal_bg);
        Resolved {
            theme,
            source: if mapped {
                format!("{agent}:{name}")
            } else {
                format!("{agent}:unmapped({name})")
            },
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: (!mapped).then(|| name.to_string()),
        }
    }

    fn unmapped_resolved(
        &self,
        agent: &str,
        name: &str,
        mode: Mode,
        watch: Vec<PathBuf>,
        watch_files: Vec<PathBuf>,
    ) -> Resolved {
        let resolved_mode = implied_mode(name, mode);
        Resolved {
            theme: agent_default(agent, resolved_mode),
            source: format!("{agent}:unmapped({name})"),
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: Some(name.to_string()),
        }
    }

    /// A named OpenCode theme: a shared preset or a custom theme file under
    /// `.opencode/themes` / `<config>/opencode/themes`.
    fn opencode_named(
        &self,
        name: &str,
        mode: Mode,
        origin: String,
        watch: &mut Vec<PathBuf>,
        watch_files: &mut Vec<PathBuf>,
    ) -> Option<Resolved> {
        // Explicit `system`/`ansi`: terminal-native colors, no custom file.
        if is_system(name) {
            return Some(Resolved {
                theme: Theme::ansi(self.terminal_bg),
                source: format!("opencode:{origin}#{name}"),
                watch: dedup(watch.clone()),
                watch_files: dedup(watch_files.clone()),
                unmapped: None,
            });
        }
        let mut candidates = Vec::new();
        if let Some(dir) = self.opencode_dir() {
            candidates.push(dir.join("themes").join(format!("{name}.json")));
            watch.push(dir.join("themes"));
            watch.push(dir);
        }
        let repo_themes = self.repo.join(".opencode").join("themes");
        candidates.push(repo_themes.join(format!("{name}.json")));
        watch.push(repo_themes);
        watch_files.extend(candidates.iter().cloned());

        for path in candidates {
            if let Some(theme) = read_json(&path).and_then(|value| parse_custom(&value, mode)) {
                return Some(Resolved {
                    theme,
                    source: format!("opencode:{}#{name}", path.display()),
                    watch: dedup(watch.clone()),
                    watch_files: dedup(watch_files.clone()),
                    unmapped: None,
                });
            }
        }
        preset(name, mode).map(|theme| Resolved {
            theme,
            source: format!("opencode:{origin}#{name}"),
            watch: dedup(watch.clone()),
            watch_files: dedup(watch_files.clone()),
            unmapped: None,
        })
    }

    // --- claude ---

    fn claude(&self) -> Resolved {
        let mut watch = vec![self.repo.join(".claude")];
        let config_dir = self
            .env_or_home("CLAUDE_CONFIG_DIR", ".claude")
            .unwrap_or_else(|| PathBuf::from(".claude"));
        watch.push(config_dir.clone());
        watch.extend(self.home.clone());

        let mut configs = vec![
            self.repo.join(".claude").join("settings.local.json"),
            self.repo.join(".claude").join("settings.json"),
            config_dir.join("settings.json"),
            config_dir.join(".claude.json"),
        ];
        configs.extend(self.home_path(".claude.json"));
        let mut watch_files = configs.clone();

        for path in &configs {
            let Some(value) = read_json(path) else {
                continue;
            };
            let Some(name) = value.get("theme").and_then(Value::as_str) else {
                continue;
            };
            let trimmed = name.trim();
            if trimmed
                .get(..7)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("custom:"))
            {
                let slug = trimmed[7..].trim();
                let themes_dir = config_dir.join("themes");
                watch.push(themes_dir.clone());
                let mut candidates = vec![themes_dir.join(format!("{slug}.json"))];
                let slug_lower = slug.to_ascii_lowercase();
                if slug_lower != slug {
                    candidates.push(themes_dir.join(format!("{slug_lower}.json")));
                }
                watch_files.extend(candidates.iter().cloned());
                for candidate in candidates {
                    if let Some(theme) = read_json(&candidate)
                        .and_then(|value| parse_claude_custom(&value, self.mode, self.terminal_bg))
                    {
                        return Resolved {
                            theme,
                            source: format!("claude:custom:{slug}"),
                            watch: dedup(watch),
                            watch_files: dedup(watch_files),
                            unmapped: None,
                        };
                    }
                }
                return self.unmapped_resolved("claude", trimmed, self.mode, watch, watch_files);
            }
            return self.resolved_named("claude", trimmed, self.mode, watch, watch_files);
        }

        Resolved {
            theme: agent_default("claude", self.mode),
            source: "claude:builtin".to_string(),
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: None,
        }
    }

    // --- codex ---

    fn codex(&self) -> Resolved {
        let mut watch = vec![self.repo.join(".codex")];
        let mut configs = vec![self.repo.join(".codex").join("config.toml")];
        if let Some(home) = self.env_or_home("CODEX_HOME", ".codex") {
            configs.push(home.join("config.toml"));
            watch.push(home);
        }
        let watch_files = configs.clone();
        for path in &configs {
            let Some(text) = read(path) else { continue };
            let Some(name) = toml_value(&text, "tui", "theme") else {
                continue;
            };
            return self.resolved_named("codex", &name, self.mode, watch, watch_files);
        }

        Resolved {
            theme: agent_default("codex", self.mode),
            source: "codex:builtin".to_string(),
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: None,
        }
    }

    // --- gemini / qwen ---

    fn gemini(&self) -> Resolved {
        self.gemini_like("gemini", ".gemini", "GEMINI_CLI_HOME")
    }

    fn qwen(&self) -> Resolved {
        self.gemini_like("qwen", ".qwen", "QWEN_CODE_HOME")
    }

    fn gemini_like(&self, agent: &str, dir_name: &str, home_env: &str) -> Resolved {
        let mut watch = vec![self.repo.join(dir_name)];
        let mut configs = vec![self.repo.join(dir_name).join("settings.json")];
        if let Some(home) = self
            .env
            .get(home_env)
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join(dir_name))
            .or_else(|| self.home_path(dir_name))
        {
            configs.push(home.join("settings.json"));
            watch.push(home);
        }
        let watch_files = configs.clone();
        for path in &configs {
            let Some(value) = read_json_any(path) else {
                continue;
            };
            let Some(ui) = value.get("ui") else { continue };
            let Some(name) = ui.get("theme").and_then(theme_name_field) else {
                continue;
            };
            if let Some(theme) = ui
                .get("customThemes")
                .and_then(|themes| themes.get(&name))
                .and_then(|entry| parse_custom(entry, self.mode))
            {
                return Resolved {
                    theme,
                    source: format!("{agent}:custom:{name}"),
                    watch: dedup(watch),
                    watch_files: dedup(watch_files),
                    unmapped: None,
                };
            }
            return self.resolved_named(agent, &name, self.mode, watch, watch_files);
        }

        Resolved {
            theme: agent_default(agent, self.mode),
            source: format!("{agent}:builtin"),
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: None,
        }
    }

    /// Resolve a user-registered agent from `$XDG_CONFIG_HOME/tinydiff/agents.toml`
    /// (or `~/.config/tinydiff/agents.toml`).
    fn custom_agent(&self, agent: &str) -> Option<Resolved> {
        let agents_toml = self
            .env_or_home("XDG_CONFIG_HOME", ".config")?
            .join("tinydiff")
            .join("agents.toml");
        let text = read(&agents_toml)?;
        let entry = parse_custom_agents(&text)
            .into_iter()
            .find(|e| normalize(&e.name) == normalize(agent))?;
        let config_path = expand_tilde(&entry.config, self.home.as_deref(), self.repo);
        let mut watch = vec![];
        if let Some(parent) = config_path.parent() {
            watch.push(parent.to_path_buf());
        }
        let watch_files = vec![config_path.clone()];
        let theme_name = match entry.format.to_ascii_lowercase().as_str() {
            "toml" => read(&config_path).and_then(|raw| {
                let (sec, key) = entry.key.split_once('.').unwrap_or(("", &entry.key));
                toml_value(&raw, sec, key)
            }),
            "yaml" | "yml" => read(&config_path).and_then(|raw| yaml_value(&raw, &entry.key)),
            _ => read_json_any(&config_path)
                .and_then(|val| json_dotted_get(&val, &entry.key).and_then(theme_name_field)),
        };
        if let Some(name) = theme_name {
            Some(self.resolved_named(&entry.name, &name, self.mode, watch, watch_files))
        } else {
            Some(Resolved {
                theme: agent_default("slate", self.mode),
                source: format!("{}:builtin", entry.name),
                watch: dedup(watch),
                watch_files,
                unmapped: None,
            })
        }
    }

    // --- copilot / cursor / droid / cline / aider ---

    fn copilot(&self) -> Resolved {
        let mut watch = Vec::new();
        let mut watch_files = Vec::new();
        if let Some(dir) = self.home_path(".copilot") {
            watch.push(dir.clone());
            let path = dir.join("settings.json");
            watch_files.push(path.clone());
            if let Some(name) =
                read_json(&path).and_then(|value| value.get("theme").and_then(theme_name_field))
            {
                return self.resolved_named("copilot", &name, self.mode, watch, watch_files);
            }
        }
        Resolved {
            theme: agent_default("copilot", self.mode),
            source: format!("copilot:builtin:{}", mode_name(self.mode)),
            watch,
            watch_files,
            unmapped: None,
        }
    }

    fn cursor(&self) -> Resolved {
        let mut watch = Vec::new();
        let mut watch_files = Vec::new();
        if let Some(dir) = self.home_path(".cursor") {
            watch.push(dir.clone());
            let path = dir.join("cli-config.json");
            watch_files.push(path.clone());
            if let Some(name) =
                read_json(&path).and_then(|value| value.get("theme").and_then(theme_name_field))
            {
                return self.resolved_named("cursor", &name, self.mode, watch, watch_files);
            }
        }
        Resolved {
            theme: agent_default("cursor", self.mode),
            source: format!("cursor:builtin:{}", mode_name(self.mode)),
            watch,
            watch_files,
            unmapped: None,
        }
    }

    fn droid(&self) -> Resolved {
        let mut watch = vec![self.repo.join(".factory")];
        let mut configs = vec![
            self.repo.join(".factory").join("settings.local.json"),
            self.repo.join(".factory").join("settings.json"),
        ];
        if let Some(home) = self.home_path(".factory") {
            configs.push(home.join("settings.local.json"));
            configs.push(home.join("settings.json"));
            watch.push(home);
        }
        let watch_files = configs.clone();
        for path in &configs {
            let Some(value) = read_json(path) else {
                continue;
            };
            // Honor `overrideTerminalColors: false`: droid defers to the
            // terminal, so there is nothing to match.
            let overrides = value.get("overrideTerminalColors").and_then(Value::as_bool);
            if overrides == Some(false) && value.get("theme").is_none() {
                continue;
            }
            let Some(name) = value.get("theme").and_then(theme_name_field) else {
                continue;
            };
            return self.resolved_named("droid", &name, self.mode, watch, watch_files);
        }

        Resolved {
            theme: agent_default("droid", self.mode),
            source: "droid:builtin".to_string(),
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: None,
        }
    }

    fn cline(&self) -> Resolved {
        let dir = self
            .env_or_home("CLINE_DATA_DIR", ".cline/data")
            .unwrap_or_else(|| PathBuf::from(".cline"));
        let watch = vec![dir.clone(), dir.join("settings")];
        let path = dir.join("settings").join("global-settings.json");
        let watch_files = vec![path.clone()];
        if let Some(name) =
            read_json(&path).and_then(|value| value.get("theme").and_then(theme_name_field))
        {
            return self.resolved_named("cline", &name, self.mode, watch, watch_files);
        }

        Resolved {
            theme: agent_default("cline", self.mode),
            source: "cline:builtin".to_string(),
            watch,
            watch_files,
            unmapped: None,
        }
    }

    fn aider(&self) -> Resolved {
        let mut watch = vec![self.repo.to_path_buf()];
        let mut configs = vec![self.repo.join(".aider.conf.yml")];
        if let Some(home) = self.home_path(".aider.conf.yml") {
            configs.push(home);
            watch.extend(self.home.clone());
        }
        let watch_files = configs.clone();

        let mut name = self.env.get("AIDER_CODE_THEME").map(str::to_string);
        let mut light = truthy(self.env, "AIDER_LIGHT_MODE");
        let mut dark = truthy(self.env, "AIDER_DARK_MODE");
        for path in &configs {
            let Some(text) = read(path) else { continue };
            if name.is_none() {
                name = yaml_value(&text, "code-theme").or_else(|| yaml_value(&text, "theme"));
            }
            light = light.or_else(|| yaml_flag(&text, "light-mode"));
            dark = dark.or_else(|| yaml_flag(&text, "dark-mode"));
        }

        let mode = match (light, dark) {
            (Some(true), _) => Mode::Light,
            (_, Some(true)) => Mode::Dark,
            _ => self.mode,
        };
        if let Some(name) = name.as_deref() {
            return self.resolved_named("aider", name, mode, watch, watch_files);
        }
        Resolved {
            theme: agent_default("aider", mode),
            source: name_or_builtin(None, "aider"),
            watch: dedup(watch),
            watch_files: dedup(watch_files),
            unmapped: None,
        }
    }
}

fn name_or_builtin(name: Option<&str>, agent: &str) -> String {
    match name {
        Some(name) => format!("{agent}:{name}"),
        None => format!("{agent}:builtin"),
    }
}

/// Infer an explicit dark/light mode from a theme name, falling back to
/// `fallback` for `auto`, unset, or neutral names.
fn implied_mode(name: &str, fallback: Mode) -> Mode {
    let lower = name.to_ascii_lowercase();
    if lower.contains("dark") {
        Mode::Dark
    } else if lower.contains("light")
        && !lower.contains("night")
        && !lower.contains("twilight")
        && !lower.contains("highlight")
        && !lower.contains("moonlight")
        && !lower.contains("daylight")
        && !lower.contains("sunlight")
    {
        Mode::Light
    } else {
        fallback
    }
}

/// Apply a color-blind-safe (blue/orange) added/removed pair to a theme.
fn with_daltonized(mut theme: Theme, mode: Mode) -> Theme {
    let (added, removed) = match mode {
        Mode::Dark => (rgb(0x5ea1ff), rgb(0xff9e57)),
        Mode::Light => (rgb(0x0969da), rgb(0xc2410c)),
    };
    theme.added = added;
    theme.added_bg = mix_color(theme.bg, added, 0.13);
    theme.added_word_bg = mix_color(theme.bg, added, 0.30);
    theme.removed = removed;
    theme.removed_bg = mix_color(theme.bg, removed, 0.12);
    theme.removed_word_bg = mix_color(theme.bg, removed, 0.28);
    theme
}

fn named_theme_with_bg(
    agent: &str,
    name: &str,
    mode: Mode,
    terminal_bg: Option<(u8, u8, u8)>,
) -> (Theme, bool) {
    let lower = name.to_ascii_lowercase();
    if is_system(name) || lower.contains("ansi") {
        return (Theme::ansi(terminal_bg), true);
    }
    let resolved_mode = implied_mode(name, mode);
    let norm = normalize(name);
    let daltonized = lower.contains("daltonized");
    if matches!(
        norm.as_str(),
        "default" | "auto" | "dark" | "light" | "darkdaltonized" | "lightdaltonized"
    ) {
        let theme = agent_default(agent, resolved_mode);
        let theme = if daltonized {
            with_daltonized(theme, resolved_mode)
        } else {
            theme
        };
        return (theme, true);
    }
    let (theme, mapped) = match preset(name, resolved_mode) {
        Some(theme) => (theme, true),
        None => (agent_default(agent, resolved_mode), false),
    };
    let theme = if daltonized {
        with_daltonized(theme, resolved_mode)
    } else {
        theme
    };
    (theme, mapped)
}

const CONFIG_NAMES: [&str; 6] = [
    "cli.json",
    "cli.jsonc",
    "tui.json",
    "tui.jsonc",
    "opencode.json",
    "opencode.jsonc",
];

// --- theme name extraction -------------------------------------------------

/// A theme field can be a plain name, `{"name": ...}` (`cli.json`), or `{"dark": ..., "light": ...}`.
fn theme_name(value: &Value, mode: Mode) -> String {
    match value {
        Value::String(name) => name.clone(),
        Value::Object(map) => {
            let key = mode_name(mode);
            map.get(key)
                .or_else(|| map.get("name"))
                .or_else(|| map.get("default"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        }
        _ => String::new(),
    }
}

/// `theme` as a name; `None` when absent or `"none"`.
fn theme_name_field(value: &Value) -> Option<String> {
    let name = match value {
        Value::String(name) => name.clone(),
        Value::Object(map) => {
            // `{ "dark": ..., "light": ... }`
            map.get("dark")
                .or_else(|| map.get("light"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string()
        }
        _ => return None,
    };
    let name = name.trim();
    if name.is_empty() || normalize(name) == "none" {
        None
    } else {
        Some(name.to_string())
    }
}

// --- custom themes ---------------------------------------------------------

/// Parse a Claude Code custom theme (`~/.claude/themes/<slug>.json`):
/// `{ "name": "...", "base": "dark|light|...", "overrides": { "claude": "#...", ... } }`.
fn parse_claude_custom(
    value: &Value,
    fallback_mode: Mode,
    terminal_bg: Option<(u8, u8, u8)>,
) -> Option<Theme> {
    let overrides = value.get("overrides").and_then(Value::as_object)?;
    let base_name = value
        .get("base")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("dark");
    let base_mode = implied_mode(base_name, fallback_mode);
    let (mut theme, _) = named_theme_with_bg("claude", base_name, base_mode, terminal_bg);

    let color_for = |key: &str| -> Option<Color> {
        overrides
            .get(key)
            .and_then(Value::as_str)
            .and_then(parse_color)
    };

    if let Some(c) = color_for("claude") {
        theme.accent = c;
        theme.bg_selected = mix_color(theme.bg, c, 0.14);
    }
    if let Some(c) = color_for("text") {
        theme.text = c;
    }
    if let Some(c) = color_for("inactive") {
        theme.text_muted = c;
    }
    if let Some(c) = color_for("subtle") {
        theme.border = c;
    }
    if let Some(c) = color_for("success") {
        theme.added = c;
        theme.added_bg = mix_color(theme.bg, c, 0.13);
        theme.added_word_bg = mix_color(theme.bg, c, 0.30);
    }
    if let Some(c) = color_for("error") {
        theme.removed = c;
        theme.removed_bg = mix_color(theme.bg, c, 0.12);
        theme.removed_word_bg = mix_color(theme.bg, c, 0.28);
    }
    if let Some(c) = color_for("diffAdded") {
        theme.added_bg = c;
        theme.added_word_bg = mix_color(c, theme.added, 0.30);
    }
    if let Some(c) = color_for("diffRemoved") {
        theme.removed_bg = c;
        theme.removed_word_bg = mix_color(c, theme.removed, 0.30);
    }
    if let Some(c) = color_for("diffAddedWord") {
        theme.added_word_bg = c;
    }
    if let Some(c) = color_for("diffRemovedWord") {
        theme.removed_word_bg = c;
    }
    if let Some(c) = color_for("userMessageBackground") {
        theme.bg_panel = c;
    }
    if let Some(c) = color_for("selectionBg") {
        theme.bg_selected = c;
    }
    if let Some(c) = color_for("suggestion") {
        theme.syntax_keyword = c;
    }

    Some(theme)
}

/// Parse an OpenCode-style custom theme: `defs` plus `theme` tokens
/// (`background`, `backgroundPanel`, `text`, `textMuted`, `primary`,
/// `diffAdded`, `diffRemoved`, `diffAddedBg`, `diffRemovedBg`, ...), each a
/// `#RRGGBB`, `"none"`, `{ "dark": ..., "light": ... }`, or a `defs` name.
fn parse_custom(value: &Value, mode: Mode) -> Option<Theme> {
    let defs = value.get("defs").and_then(Value::as_object);
    let tokens = value.get("theme").and_then(Value::as_object).or_else(|| {
        // Claude-style `overrides` nested inside the custom theme file.
        value.get("overrides").and_then(Value::as_object)
    })?;

    let get = |keys: &[&str]| -> Option<Color> {
        for key in keys {
            if let Some(found) = tokens.get(*key) {
                if let Some(color) = token_color(found, defs, mode) {
                    return Some(color);
                }
            }
        }
        None
    };

    let bg = get(&["background", "bg", "Background"]);
    let panel = get(&["backgroundPanel", "panel", "Panel", "backgroundElement"]);
    let active = get(&[
        "bg_active_file",
        "activeFile",
        "active",
        "backgroundElement",
    ]);
    let text = get(&["text", "foreground", "Foreground"]);
    let muted = get(&["textMuted", "muted", "secondary", "Gray"]);
    let accent = get(&["primary", "accent", "Accent"]);
    let border = get(&["border", "borderColor"]);
    let added = get(&["diffAdded", "added", "DiffAdded"]);
    let removed = get(&["diffRemoved", "removed", "DiffRemoved"]);
    let added_bg = get(&["diffAddedBg", "addedBg", "DiffAddedBackground"]);
    let removed_bg = get(&["diffRemovedBg", "removedBg", "DiffRemovedBackground"]);

    let base = SLATE.theme();
    let bg = bg.unwrap_or(base.bg);
    let accent = accent.unwrap_or(base.accent);
    let added = added.unwrap_or(base.added);
    let removed = removed.unwrap_or(base.removed);

    Some(Theme {
        bg,
        bg_panel: panel.unwrap_or(base.bg_panel),
        bg_selected: mix_color(bg, accent, 0.14),
        bg_active_file: active.unwrap_or_else(|| mix_color(bg, accent, 0.10)),
        border: border.unwrap_or(base.border),
        text: text.unwrap_or(base.text),
        text_muted: muted.unwrap_or(base.text_muted),
        accent,
        added,
        added_bg: added_bg.unwrap_or_else(|| mix_color(bg, added, 0.13)),
        added_word_bg: mix_color(bg, added, 0.30),
        removed,
        removed_bg: removed_bg.unwrap_or_else(|| mix_color(bg, removed, 0.12)),
        removed_word_bg: mix_color(bg, removed, 0.28),
        syntax_keyword: base.syntax_keyword,
        syntax_string: base.syntax_string,
        syntax_comment: muted.unwrap_or(base.text_muted),
        syntax_number: base.syntax_number,
        syntax_type: base.syntax_type,
    })
}

fn mix_color(from: Color, to: Color, amount: f32) -> Color {
    let (Some(from), Some(to)) = (color_rgb(from), color_rgb(to)) else {
        return to;
    };
    rgb(mix(from, to, amount))
}

fn color_rgb(color: Color) -> Option<u32> {
    match color {
        Color::Rgb(r, g, b) => Some(((r as u32) << 16) | ((g as u32) << 8) | b as u32),
        _ => None,
    }
}

/// One token value: `#RRGGBB`, `"none"`, `{"dark":..., "light":...}`, or a
/// reference into `defs`.
fn token_color(
    value: &Value,
    defs: Option<&serde_json::Map<String, Value>>,
    mode: Mode,
) -> Option<Color> {
    match value {
        Value::String(text) => {
            let trimmed = text.trim();
            if normalize(trimmed) == "none" {
                return Some(Color::Reset);
            }
            if let Some(color) = parse_color(trimmed) {
                return Some(color);
            }
            // A `defs` reference.
            defs.and_then(|defs| defs.get(trimmed))
                .and_then(|def| token_color(def, defs, mode))
        }
        Value::Object(map) => {
            let key = mode_name(mode);
            map.get(key)
                .or_else(|| map.get("default"))
                .and_then(|inner| token_color(inner, defs, mode))
        }
        _ => None,
    }
}

// --- filesystem readers ----------------------------------------------------

fn read(path: &Path) -> Option<String> {
    std::fs::read_to_string(path).ok()
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .unwrap_or(SystemTime::UNIX_EPOCH)
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&read(path)?).ok()
}

/// JSON or JSONC depending on the extension; `.jsonc` gets comment stripping.
fn read_json_any(path: &Path) -> Option<Value> {
    let text = read(path)?;
    if path.extension().is_some_and(|ext| ext == "jsonc") {
        serde_json::from_str(&strip_jsonc(&text)).ok()
    } else {
        serde_json::from_str(&text).ok()
    }
}

/// Strip `//` line comments and `/* */` block comments, string-aware.
pub(crate) fn strip_jsonc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        match ch {
            '"' => {
                in_string = true;
                out.push(ch);
            }
            '/' if chars.peek() == Some(&'/') => {
                for ch in chars.by_ref() {
                    if ch == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let mut prev = '\0';
                for ch in chars.by_ref() {
                    if prev == '*' && ch == '/' {
                        break;
                    }
                    prev = ch;
                }
            }
            _ => out.push(ch),
        }
    }
    remove_trailing_commas(&out)
}

/// Drop `,` before `}`/`]` (string-aware); JSONC permits trailing commas.
fn remove_trailing_commas(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    let mut in_string = false;
    let mut escape = false;
    while let Some(ch) = chars.next() {
        if in_string {
            out.push(ch);
            if escape {
                escape = false;
            } else if ch == '\\' {
                escape = true;
            } else if ch == '"' {
                in_string = false;
            }
            continue;
        }
        if ch == '"' {
            in_string = true;
            out.push(ch);
            continue;
        }
        if ch == ',' {
            // Look ahead past whitespace for a closer.
            let mut ahead = chars.clone();
            let mut closer = None;
            for next in ahead.by_ref() {
                if next.is_whitespace() {
                    continue;
                }
                closer = Some(next);
                break;
            }
            if matches!(closer, Some('}' | ']')) {
                continue;
            }
        }
        out.push(ch);
    }
    out
}

/// Lightweight TOML reader: `key = "value"` inside `[section]`.
fn toml_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current = String::new();
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            current = line[1..line.len() - 1].trim().to_string();
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        let name = name.trim();
        // `tui.theme = ...` at top level also targets `[tui]`.
        let (named_section, bare_key) = match name.split_once('.') {
            Some((section_name, rest)) => (section_name.trim(), rest.trim()),
            None => (current.as_str(), name),
        };
        if bare_key != key || named_section != section {
            continue;
        }
        let value = strip_inline_comment(value.trim());
        return Some(unquote(value).to_string());
    }
    None
}

fn strip_inline_comment(value: &str) -> &str {
    let mut in_string = false;
    let mut quote = '\0';
    for (index, ch) in value.char_indices() {
        if in_string {
            if ch == quote {
                in_string = false;
            }
        } else if ch == '"' || ch == '\'' {
            in_string = true;
            quote = ch;
        } else if ch == '#' {
            return value[..index].trim_end();
        }
    }
    value
}

fn unquote(value: &str) -> &str {
    let value = value.trim();
    if value.len() >= 2 {
        let bytes = value.as_bytes();
        let (first, last) = (bytes[0], bytes[value.len() - 1]);
        if (first == b'"' && last == b'"') || (first == b'\'' && last == b'\'') {
            return &value[1..value.len() - 1];
        }
    }
    value
}

/// Lightweight YAML line reader for flat `key: value` configs (`aider`).
fn yaml_value(text: &str, key: &str) -> Option<String> {
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line == "---" {
            continue;
        }
        let Some((name, value)) = line.split_once(':') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        let value = strip_inline_comment(value.trim());
        let value = unquote(value).trim();
        if value.is_empty() {
            return None;
        }
        return Some(value.to_string());
    }
    None
}

fn yaml_flag(text: &str, key: &str) -> Option<bool> {
    match yaml_value(text, key)?.to_ascii_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

struct CustomAgentEntry {
    name: String,
    config: String,
    key: String,
    format: String,
}

fn parse_custom_agents(text: &str) -> Vec<CustomAgentEntry> {
    let mut out = Vec::new();
    let mut name: Option<String> = None;
    let mut config: Option<String> = None;
    let mut key: Option<String> = None;
    let mut format = "json".to_string();
    let flush = |out: &mut Vec<CustomAgentEntry>,
                 name: &mut Option<String>,
                 config: &mut Option<String>,
                 key: &mut Option<String>,
                 format: &mut String| {
        if let (Some(n), Some(c), Some(k)) = (name.take(), config.take(), key.take()) {
            out.push(CustomAgentEntry {
                name: n,
                config: c,
                key: k,
                format: std::mem::replace(format, "json".to_string()),
            });
        } else {
            *name = None;
            *config = None;
            *key = None;
            *format = "json".to_string();
        }
    };
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line == "[[agent]]" {
            flush(&mut out, &mut name, &mut config, &mut key, &mut format);
            continue;
        }
        if let Some((k, v)) = line.split_once('=') {
            let val = unquote(strip_inline_comment(v.trim())).to_string();
            match k.trim() {
                "name" => name = Some(val),
                "config" => config = Some(val),
                "key" => key = Some(val),
                "format" => format = val,
                _ => {}
            }
        }
    }
    flush(&mut out, &mut name, &mut config, &mut key, &mut format);
    out
}

fn expand_tilde(raw: &str, home: Option<&Path>, repo: &Path) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| raw.strip_prefix("~\\")) {
        if let Some(h) = home {
            return h.join(rest);
        }
    }
    let p = PathBuf::from(raw);
    if p.is_absolute() {
        p
    } else {
        repo.join(p)
    }
}

fn json_dotted_get<'a>(mut value: &'a Value, path: &str) -> Option<&'a Value> {
    for seg in path.split('.').filter(|s| !s.is_empty()) {
        value = value.get(seg)?;
    }
    Some(value)
}

// --- tests -----------------------------------------------------------------

#[cfg(test)]
mod tests;
