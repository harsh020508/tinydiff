//! Optional user configuration loaded from `$XDG_CONFIG_HOME/tinydiff/config.toml`
//! (or `~/.config/tinydiff/config.toml`).
//!
//! Zero configuration remains the default: a missing file yields [`Config::default`]
//! with no warnings or prompts. Explicit CLI flags always win over config values.

use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use crate::git::Scope;
use crate::session::EnvSnapshot;

/// Per-agent defaults under `[agents.<id>]`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AgentConfig {
    pub width: Option<u16>,
    pub scope: Option<Scope>,
    pub theme: Option<String>,
}

/// Optional user preferences parsed from `config.toml`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Config {
    pub width: Option<u16>,
    pub scope: Option<Scope>,
    pub theme: Option<String>,
    pub extra_env_patterns: Vec<String>,
    pub protected_branches: Vec<String>,
    pub protected_remotes: Vec<String>,
    pub destructive_guard: bool,
    pub agents: BTreeMap<String, AgentConfig>,
}

/// Effective configuration after applying an optional `[agents.<id>]` override.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedConfig {
    pub source: Option<PathBuf>,
    pub width: Option<u16>,
    pub scope: Scope,
    pub theme: Option<String>,
    pub extra_env_patterns: Vec<String>,
    pub protected_branches: Vec<String>,
    pub protected_remotes: Vec<String>,
    pub destructive_guard: bool,
}

impl Default for ResolvedConfig {
    fn default() -> Self {
        ResolvedConfig {
            source: None,
            width: None,
            scope: Scope::Unreviewed,
            theme: None,
            extra_env_patterns: Vec::new(),
            protected_branches: Vec::new(),
            protected_remotes: Vec::new(),
            destructive_guard: false,
        }
    }
}

/// Errors produced when loading or parsing `config.toml`.
#[derive(Debug)]
pub enum ConfigError {
    Io(PathBuf, io::Error),
    Parse { line: usize, message: String },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ConfigError::Io(path, err) => {
                write!(f, "cannot read config `{}`: {err}", path.display())
            }
            ConfigError::Parse { line, message } => {
                write!(f, "config.toml line {line}: {message}")
            }
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Resolve the config file path: `$TINYDIFF_CONFIG`, else
    /// `$XDG_CONFIG_HOME/tinydiff/config.toml`, else `~/.config/tinydiff/config.toml`.
    pub fn path(env: &EnvSnapshot) -> Option<PathBuf> {
        if let Some(explicit) = env.get("TINYDIFF_CONFIG").filter(|v| !v.is_empty()) {
            return Some(PathBuf::from(explicit));
        }
        let base = env
            .get("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .or_else(|| env.home().map(|home| home.join(".config")))?;
        Some(base.join("tinydiff").join("config.toml"))
    }

    /// Load `config.toml` when present; missing file returns defaults with `None`.
    pub fn load(env: &EnvSnapshot) -> Result<(Self, Option<PathBuf>), ConfigError> {
        let Some(path) = Self::path(env) else {
            return Ok((Self::default(), None));
        };
        if !path.is_file() {
            return Ok((Self::default(), None));
        }
        let body = fs::read_to_string(&path).map_err(|err| ConfigError::Io(path.clone(), err))?;
        let parsed = Self::parse(&body)?;
        Ok((parsed, Some(path)))
    }

    /// Load `config.toml`, falling back to defaults if missing or unreadable.
    pub fn load_or_default(env: &EnvSnapshot) -> (Self, Option<PathBuf>) {
        Self::load(env).unwrap_or_else(|_| (Self::default(), None))
    }

    /// Parse TOML config text into [`Config`].
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let mut config = Config::default();
        let mut section = String::new();
        let statements = collect_statements(text)?;

        for (line_no, stmt) in statements {
            let trimmed = stmt.trim();
            if trimmed.starts_with('[') && trimmed.ends_with(']') {
                section = parse_section_header(trimmed, line_no)?;
                continue;
            }
            let Some((raw_key, raw_val)) = split_assignment(trimmed) else {
                return Err(ConfigError::Parse {
                    line: line_no,
                    message: format!("expected `key = value`, got `{trimmed}`"),
                });
            };
            let full_key = if section.is_empty() || raw_key.contains('.') {
                raw_key.trim().to_string()
            } else {
                format!("{section}.{raw_key}")
            };
            apply_key(&mut config, &full_key, raw_val.trim(), line_no)?;
        }

        Ok(config)
    }

    /// Resolve effective settings, applying `[agents.<id>]` overrides when present.
    pub fn resolve(&self, agent: Option<&str>, source: Option<PathBuf>) -> ResolvedConfig {
        let override_cfg = agent.and_then(|name| {
            let normalized = crate::agents::resolve_alias(name)
                .unwrap_or(name)
                .to_ascii_lowercase();
            self.agents.get(&normalized)
        });
        ResolvedConfig {
            source,
            width: override_cfg.and_then(|a| a.width).or(self.width),
            scope: override_cfg
                .and_then(|a| a.scope)
                .or(self.scope)
                .unwrap_or(Scope::Unreviewed),
            theme: override_cfg
                .and_then(|a| a.theme.clone())
                .or_else(|| self.theme.clone()),
            extra_env_patterns: self.extra_env_patterns.clone(),
            protected_branches: self.protected_branches.clone(),
            protected_remotes: self.protected_remotes.clone(),
            destructive_guard: self.destructive_guard,
        }
    }

    /// Render the config (or agent-resolved view) as canonical TOML for `tinydiff config --print`.
    pub fn render_toml(&self, agent: Option<&str>, source: Option<&Path>) -> String {
        let resolved = self.resolve(agent, source.map(Path::to_path_buf));
        let mut out = String::new();
        match source {
            Some(path) => out.push_str(&format!("# source: {}\n", path.display())),
            None => out.push_str("# source: defaults (no config file)\n"),
        }
        if let Some(agent_name) = agent {
            out.push_str(&format!("# agent: {agent_name}\n"));
        }
        if let Some(width) = resolved.width {
            out.push_str(&format!("width = {width}\n"));
        } else {
            out.push_str("# width = 44\n");
        }
        out.push_str(&format!("scope = \"{}\"\n", scope_key(resolved.scope)));
        if let Some(theme) = &resolved.theme {
            out.push_str(&format!("theme = \"{}\"\n", escape_toml(theme)));
        } else {
            out.push_str("# theme = \"auto\"\n");
        }
        out.push_str(&format!(
            "destructive_guard = {}\n",
            resolved.destructive_guard
        ));
        out.push_str(&format!(
            "extra_env_patterns = {}\n",
            format_string_array(&resolved.extra_env_patterns)
        ));
        out.push_str(&format!(
            "protected_branches = {}\n",
            format_string_array(&resolved.protected_branches)
        ));
        out.push_str(&format!(
            "protected_remotes = {}\n",
            format_string_array(&resolved.protected_remotes)
        ));

        if agent.is_none() {
            for (name, ov) in &self.agents {
                if ov.width.is_none() && ov.scope.is_none() && ov.theme.is_none() {
                    continue;
                }
                out.push_str(&format!("\n[agents.{name}]\n"));
                if let Some(w) = ov.width {
                    out.push_str(&format!("width = {w}\n"));
                }
                if let Some(s) = ov.scope {
                    out.push_str(&format!("scope = \"{}\"\n", scope_key(s)));
                }
                if let Some(t) = &ov.theme {
                    out.push_str(&format!("theme = \"{}\"\n", escape_toml(t)));
                }
            }
        }
        out
    }
}

/// Match a simple glob pattern (`*` and `?`) against `text`.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let p: Vec<char> = pattern.chars().collect();
    let t: Vec<char> = text.chars().collect();
    let (mut pi, mut ti) = (0usize, 0usize);
    let mut star: Option<usize> = None;
    let mut match_ti = 0usize;

    while ti < t.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == t[ti]) {
            pi += 1;
            ti += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            pi += 1;
            match_ti = ti;
        } else if let Some(s) = star {
            pi = s + 1;
            match_ti += 1;
            ti = match_ti;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

pub fn parse_scope(value: &str) -> Option<Scope> {
    match value.trim().to_ascii_lowercase().as_str() {
        "turn" => Some(Scope::Turn),
        "unreviewed" => Some(Scope::Unreviewed),
        "staged" => Some(Scope::Staged),
        "all" => Some(Scope::All),
        "last-commit" | "last_commit" | "lastcommit" | "commit" => Some(Scope::LastCommit),
        _ => None,
    }
}

pub fn scope_key(scope: Scope) -> &'static str {
    match scope {
        Scope::Turn => "turn",
        Scope::Unreviewed => "unreviewed",
        Scope::Staged => "staged",
        Scope::All => "all",
        Scope::LastCommit => "last-commit",
    }
}

fn apply_key(
    config: &mut Config,
    key: &str,
    raw_val: &str,
    line: usize,
) -> Result<(), ConfigError> {
    let key = key.trim();
    if let Some(rest) = key.strip_prefix("agents.") {
        let Some((agent, field)) = rest.rsplit_once('.') else {
            return Err(ConfigError::Parse {
                line,
                message: format!("invalid agent key `{key}`"),
            });
        };
        let agent = unquote(agent.trim(), line)?;
        let normalized = crate::agents::resolve_alias(&agent)
            .unwrap_or(&agent)
            .to_ascii_lowercase();
        let entry = config.agents.entry(normalized).or_default();
        match field.trim() {
            "width" => entry.width = Some(parse_width(raw_val, line)?),
            "scope" => entry.scope = Some(parse_scope_value(raw_val, line)?),
            "theme" => entry.theme = Some(parse_string(raw_val, line)?),
            _ => {}
        }
        return Ok(());
    }

    match key {
        "width" | "ui.width" | "rail.width" => {
            config.width = Some(parse_width(raw_val, line)?);
        }
        "scope" | "ui.scope" | "rail.scope" => {
            config.scope = Some(parse_scope_value(raw_val, line)?);
        }
        "theme" | "ui.theme" | "rail.theme" => {
            config.theme = Some(parse_string(raw_val, line)?);
        }
        "destructive_guard" | "guard.destructive" | "guard.destructive_guard" => {
            config.destructive_guard = parse_bool(raw_val, line)?;
        }
        "extra_env_patterns" | "secrets.extra_env_patterns" => {
            config.extra_env_patterns = parse_string_array(raw_val, line)?;
        }
        "protected_branches" | "push_lock.protected_branches" => {
            config.protected_branches = parse_string_array(raw_val, line)?;
        }
        "protected_remotes" | "push_lock.protected_remotes" => {
            config.protected_remotes = parse_string_array(raw_val, line)?;
        }
        _ => {}
    }
    Ok(())
}

fn collect_statements(text: &str) -> Result<Vec<(usize, String)>, ConfigError> {
    let mut out = Vec::new();
    let mut buffer = String::new();
    let mut start_line = 0usize;
    let mut bracket_depth = 0usize;

    for (idx, raw) in text.lines().enumerate() {
        let line_no = idx + 1;
        let cleaned = strip_comment(raw).trim();
        if cleaned.is_empty() {
            continue;
        }
        if buffer.is_empty() {
            start_line = line_no;
        } else {
            buffer.push(' ');
        }
        buffer.push_str(cleaned);
        bracket_depth = update_bracket_depth(cleaned, bracket_depth);
        if bracket_depth == 0 {
            out.push((start_line, std::mem::take(&mut buffer)));
        }
    }

    if !buffer.is_empty() {
        return Err(ConfigError::Parse {
            line: start_line,
            message: "unclosed `[` array or section".to_string(),
        });
    }
    Ok(out)
}

fn update_bracket_depth(line: &str, mut depth: usize) -> usize {
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for ch in line.chars() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => in_quote = Some(ch),
            '[' => depth += 1,
            ']' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    depth
}

fn strip_comment(line: &str) -> &str {
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in line.char_indices() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => in_quote = Some(ch),
            '#' => return &line[..idx],
            _ => {}
        }
    }
    line
}

fn parse_section_header(line: &str, line_no: usize) -> Result<String, ConfigError> {
    let inner = line[1..line.len() - 1].trim();
    if inner.is_empty() {
        return Err(ConfigError::Parse {
            line: line_no,
            message: "empty section header `[]`".to_string(),
        });
    }
    Ok(inner.to_string())
}

fn split_assignment(stmt: &str) -> Option<(&str, &str)> {
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in stmt.char_indices() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => in_quote = Some(ch),
            '=' => return Some((&stmt[..idx], &stmt[idx + 1..])),
            _ => {}
        }
    }
    None
}

fn parse_width(raw: &str, line: usize) -> Result<u16, ConfigError> {
    let parsed: u16 = raw
        .trim()
        .replace('_', "")
        .parse()
        .map_err(|_| ConfigError::Parse {
            line,
            message: format!("invalid `width` integer: `{raw}`"),
        })?;
    if parsed == 0 {
        return Err(ConfigError::Parse {
            line,
            message: "`width` must be at least 1".to_string(),
        });
    }
    Ok(parsed)
}

fn parse_scope_value(raw: &str, line: usize) -> Result<Scope, ConfigError> {
    let s = parse_string(raw, line)?;
    parse_scope(&s).ok_or_else(|| ConfigError::Parse {
        line,
        message: format!(
            "invalid `scope` `{s}` (expected turn, unreviewed, staged, all, or last-commit)"
        ),
    })
}

fn parse_bool(raw: &str, line: usize) -> Result<bool, ConfigError> {
    match raw.trim() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ConfigError::Parse {
            line,
            message: format!("invalid boolean `{raw}`"),
        }),
    }
}

fn parse_string(raw: &str, line: usize) -> Result<String, ConfigError> {
    unquote(raw.trim(), line)
}

fn unquote(raw: &str, line: usize) -> Result<String, ConfigError> {
    if raw.len() >= 2 && raw.starts_with('"') && raw.ends_with('"') {
        let inner = &raw[1..raw.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('r') => out.push('\r'),
                    Some('t') => out.push('\t'),
                    Some('\\') => out.push('\\'),
                    Some('"') => out.push('"'),
                    Some(other) => {
                        out.push('\\');
                        out.push(other);
                    }
                    None => {
                        return Err(ConfigError::Parse {
                            line,
                            message: "trailing escape in string".to_string(),
                        });
                    }
                }
            } else {
                out.push(ch);
            }
        }
        return Ok(out);
    }
    if raw.len() >= 2 && raw.starts_with('\'') && raw.ends_with('\'') {
        return Ok(raw[1..raw.len() - 1].to_string());
    }
    if raw.starts_with('"') || raw.starts_with('\'') {
        return Err(ConfigError::Parse {
            line,
            message: format!("unterminated string `{raw}`"),
        });
    }
    Ok(raw.to_string())
}

fn parse_string_array(raw: &str, line: usize) -> Result<Vec<String>, ConfigError> {
    let trimmed = raw.trim();
    if !trimmed.starts_with('[') || !trimmed.ends_with(']') {
        return Err(ConfigError::Parse {
            line,
            message: format!("expected string array `[...]`, got `{raw}`"),
        });
    }
    let inner = trimmed[1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Ok(Vec::new());
    }
    let mut items = Vec::new();
    let mut start = 0usize;
    let mut in_quote: Option<char> = None;
    let mut escaped = false;
    for (idx, ch) in inner.char_indices() {
        if let Some(q) = in_quote {
            if escaped {
                escaped = false;
            } else if q == '"' && ch == '\\' {
                escaped = true;
            } else if ch == q {
                in_quote = None;
            }
            continue;
        }
        match ch {
            '"' | '\'' => in_quote = Some(ch),
            ',' => {
                let item = inner[start..idx].trim();
                if !item.is_empty() {
                    items.push(parse_string(item, line)?);
                }
                start = idx + 1;
            }
            _ => {}
        }
    }
    let tail = inner[start..].trim();
    if !tail.is_empty() {
        items.push(parse_string(tail, line)?);
    }
    Ok(items)
}

fn escape_toml(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn format_string_array(items: &[String]) -> String {
    let inner: Vec<String> = items
        .iter()
        .map(|s| format!("\"{}\"", escape_toml(s)))
        .collect();
    format!("[{}]", inner.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glob_matches_prefixes_suffixes_and_wildcards() {
        assert!(glob_match("*.pem", "server.pem"));
        assert!(!glob_match("*.pem", "server.pem.bak"));
        assert!(glob_match("release/*", "release/v1.0"));
        assert!(!glob_match("release/*", "main"));
        assert!(glob_match("main", "main"));
        assert!(glob_match("secrets.?", "secrets.1"));
    }
}
