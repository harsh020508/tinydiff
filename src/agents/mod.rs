//! Universal CLI agent adapters.
//!
//! Every vendor schema lives behind [`AgentAdapter`]. Hook installation is a
//! JSON merge that preserves unrelated keys and is idempotent: a managed entry
//! is removed before the canonical one is inserted, so running `setup` twice
//! adds no duplicates and `uninstall` restores the user's hooks.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::session::EnvSnapshot;

pub mod claude;
pub mod cline;
pub mod codex;
pub mod copilot;
pub mod cursor;
pub mod droid;
pub mod gemini;
pub mod opencode;
pub mod qwen;
pub mod shell;

/// Lifecycle event delivered by an agent hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalEvent {
    Start,
    Launch,
    TurnStart,
    CwdChanged,
    FileEdited,
    End,
}

impl SignalEvent {
    pub fn as_str(self) -> &'static str {
        match self {
            SignalEvent::Start => "start",
            SignalEvent::Launch => "launch",
            SignalEvent::TurnStart => "turn-start",
            SignalEvent::CwdChanged => "cwd",
            SignalEvent::FileEdited => "file",
            SignalEvent::End => "end",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "start" => Some(SignalEvent::Start),
            "launch" => Some(SignalEvent::Launch),
            "turn-start" => Some(SignalEvent::TurnStart),
            "cwd" => Some(SignalEvent::CwdChanged),
            "file" | "edit" => Some(SignalEvent::FileEdited),
            "end" => Some(SignalEvent::End),
            _ => None,
        }
    }

    pub fn is_end(self) -> bool {
        self == SignalEvent::End
    }

    pub fn is_launch(self) -> bool {
        self == SignalEvent::Launch
    }

    pub fn is_turn_start(self) -> bool {
        self == SignalEvent::TurnStart
    }
}

/// The exact stdout each agent parser tolerates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StdoutProtocol {
    Empty,
    EmptyJson,
}

impl StdoutProtocol {
    /// Bytes `signal` must write, and nothing else.
    pub fn bytes(self) -> &'static str {
        match self {
            StdoutProtocol::Empty => "",
            StdoutProtocol::EmptyJson => "{}\n",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            StdoutProtocol::Empty => "empty",
            StdoutProtocol::EmptyJson => "{}\\n",
        }
    }
}

/// Context an adapter parses out of a hook's stdin payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignalContext {
    pub cwd: PathBuf,
    pub agent: String,
    pub session_id: Option<String>,
    pub event: SignalEvent,
}

/// Where an adapter's config lives and which binary the hook should call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AdapterContext {
    pub home: PathBuf,
    pub binary: PathBuf,
    pub env: EnvSnapshot,
}

impl AdapterContext {
    pub fn new(home: PathBuf, binary: PathBuf) -> Self {
        AdapterContext {
            home,
            binary,
            env: EnvSnapshot::default(),
        }
    }

    pub fn from_env(env: &EnvSnapshot) -> Self {
        let home = env.home().unwrap_or_else(std::env::temp_dir);
        let mut binary = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("tinydiff"));
        if is_ephemeral_binary(&binary) && binary_on_path("tinydiff", env) {
            binary = PathBuf::from("tinydiff");
        }
        AdapterContext {
            home,
            binary,
            env: env.clone(),
        }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.home.join(relative)
    }

    pub fn claude_dir(&self) -> PathBuf {
        self.env
            .get("CLAUDE_CONFIG_DIR")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.path(".claude"))
    }

    pub fn codex_dir(&self) -> PathBuf {
        self.env
            .get("CODEX_HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.path(".codex"))
    }

    pub fn gemini_dir(&self) -> PathBuf {
        self.env
            .get("GEMINI_CLI_HOME")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join(".gemini"))
            .unwrap_or_else(|| self.path(".gemini"))
    }

    pub fn opencode_dir(&self) -> PathBuf {
        self.env
            .get("XDG_CONFIG_HOME")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join("opencode"))
            .unwrap_or_else(|| self.path(".config/opencode"))
    }

    pub fn qwen_dir(&self) -> PathBuf {
        self.env
            .get("QWEN_CODE_HOME")
            .filter(|v| !v.is_empty())
            .map(|dir| PathBuf::from(dir).join(".qwen"))
            .unwrap_or_else(|| self.path(".qwen"))
    }
}

/// Whether the running binary's directory is on PATH, so hooks can call it by name.
pub fn binary_is_on_path(ctx: &AdapterContext) -> bool {
    if !ctx.binary.is_absolute() {
        let name = ctx
            .binary
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("tinydiff");
        return binary_on_path(name, &ctx.env);
    }
    let Some(parent) = ctx.binary.parent() else {
        return false;
    };
    let Some(path_var) = ctx.env.get("PATH").or_else(|| ctx.env.get("Path")) else {
        return false;
    };
    std::env::split_paths(path_var).any(|dir| dir == parent)
}

/// Whether `binary` points inside a transient cache or temp directory (`npx`).
pub fn is_ephemeral_binary(path: &Path) -> bool {
    let text = path.to_string_lossy().to_ascii_lowercase();
    if text.contains("_npx")
        || text.contains("npm-cache")
        || text.contains("npm_cache")
        || text.contains("node_modules/.cache")
        || text.contains("node_modules\\.cache")
    {
        return true;
    }
    let tmp = std::env::temp_dir();
    !tmp.as_os_str().is_empty() && path.starts_with(&tmp)
}

fn binary_on_path(name: &str, env: &EnvSnapshot) -> bool {
    let Some(path_var) = env.get("PATH").or_else(|| env.get("Path")) else {
        return false;
    };
    let exts: &[&str] = if cfg!(windows) {
        &["", ".exe", ".cmd", ".bat"]
    } else {
        &[""]
    };
    std::env::split_paths(path_var).any(|dir| {
        exts.iter().any(|ext| {
            let candidate = dir.join(format!("{name}{ext}"));
            candidate.is_file()
        })
    })
}

/// Result of one adapter installation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallReport {
    pub id: &'static str,
    pub files: Vec<PathBuf>,
    pub changed: bool,
    pub note: Option<String>,
}

/// `tinydiff doctor` view of one adapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifyStatus {
    Installed { path: PathBuf },
    Missing,
    Invalid { path: PathBuf, reason: String },
}

/// Failures raised by adapter installation.
#[derive(Debug)]
pub enum AgentError {
    Io(io::Error),
    Json(serde_json::Error),
    Invalid(String),
}

impl fmt::Display for AgentError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AgentError::Io(error) => write!(f, "{error}"),
            AgentError::Json(error) => write!(f, "invalid JSON: {error}"),
            AgentError::Invalid(message) => write!(f, "{message}"),
        }
    }
}

impl std::error::Error for AgentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            AgentError::Io(error) => Some(error),
            AgentError::Json(error) => Some(error),
            AgentError::Invalid(_) => None,
        }
    }
}

impl From<io::Error> for AgentError {
    fn from(error: io::Error) -> Self {
        AgentError::Io(error)
    }
}

impl From<serde_json::Error> for AgentError {
    fn from(error: serde_json::Error) -> Self {
        AgentError::Json(error)
    }
}

/// One vendor integration.
pub trait AgentAdapter: Send + Sync {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn detect(&self, ctx: &AdapterContext) -> bool;
    fn stdout_protocol(&self) -> StdoutProtocol;
    fn install(&self, ctx: &AdapterContext) -> Result<InstallReport, AgentError>;
    fn uninstall(&self, ctx: &AdapterContext) -> Result<bool, AgentError>;
    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus;
    fn parse_signal(&self, stdin: &str, default_cwd: &Path) -> SignalContext {
        parse_common_signal(self.id(), stdin, default_cwd)
    }
}

/// Shared stdin parsing for every agent payload.
pub fn parse_common_signal(agent: &str, stdin: &str, default_cwd: &Path) -> SignalContext {
    let mut cwd = default_cwd.to_path_buf();
    let mut session_id = None;
    if let Ok(value) = serde_json::from_str::<Value>(stdin) {
        for key in [
            "cwd",
            "new_cwd",
            "workspace",
            "workspace_path",
            "project_dir",
        ] {
            if let Some(text) = value.get(key).and_then(Value::as_str) {
                if !text.is_empty() {
                    cwd = PathBuf::from(text);
                    break;
                }
            }
        }
        for key in ["session_id", "sessionId"] {
            if let Some(text) = value.get(key).and_then(Value::as_str) {
                session_id = Some(text.to_string());
                break;
            }
        }
    }
    SignalContext {
        cwd,
        agent: agent.to_string(),
        session_id,
        event: SignalEvent::Start,
    }
}

/// Hook command line for one adapter event.
pub fn signal_command(binary: &Path, agent: &str, event: &str) -> String {
    let bin = quote_command_token(&binary.to_string_lossy());
    format!("{bin} signal --agent {agent} --event {event}")
}

/// Guard command installed in Claude's `PreToolUse` hook.
pub fn guard_push_command(binary: &Path, agent: &str) -> String {
    let bin = quote_command_token(&binary.to_string_lossy());
    format!("{bin} guard push --agent {agent}")
}

fn quote_command_token(raw: &str) -> String {
    let needs_quotes = raw.is_empty()
        || raw
            .chars()
            .any(|c| c.is_whitespace() || matches!(c, '"' | '\'' | '$' | '`' | '&' | '|' | ';'));
    if !needs_quotes {
        return raw.to_string();
    }
    let mut out = String::with_capacity(raw.len() + 2);
    out.push('"');
    for ch in raw.chars() {
        if matches!(ch, '"' | '$') {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

fn split_command_tokens(command: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes: Option<char> = None;
    let mut escape = false;
    for ch in command.chars() {
        if escape {
            current.push(ch);
            escape = false;
            continue;
        }
        match (in_quotes, ch) {
            (Some('"'), '\\') => escape = true,
            (Some(q), c) if c == q => in_quotes = None,
            (Some(_), c) => current.push(c),
            (None, '"' | '\'') => in_quotes = Some(ch),
            (None, c) if c.is_whitespace() => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            (None, c) => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Whether a hook command was written by this adapter (exact token match).
pub fn is_managed_command(command: &str, agent: &str) -> bool {
    let tokens = split_command_tokens(command);
    let has_signal = tokens.iter().skip(1).any(|tok| tok == "signal");
    let has_guard = tokens
        .windows(2)
        .any(|pair| pair[0] == "guard" && pair[1] == "push");
    let has_agent = tokens
        .windows(2)
        .any(|pair| pair[0] == "--agent" && pair[1] == agent);
    (has_signal || has_guard) && has_agent
}

/// Description of one wrapped hook (`hooks.<Event>[].hooks[]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HookSpec {
    pub event: &'static str,
    pub signal_event: &'static str,
    pub matcher: &'static str,
    pub name: Option<&'static str>,
    pub timeout: Option<u64>,
    pub command_windows: bool,
    pub guard_push: bool,
}

impl HookSpec {
    pub fn new(event: &'static str, signal_event: &'static str) -> Self {
        HookSpec {
            event,
            signal_event,
            matcher: "",
            name: None,
            timeout: None,
            command_windows: false,
            guard_push: false,
        }
    }

    /// Use `tinydiff guard push` instead of the signal hot path.
    pub fn guard_push(mut self) -> Self {
        self.guard_push = true;
        self
    }

    pub fn matcher(mut self, matcher: &'static str) -> Self {
        self.matcher = matcher;
        self
    }

    pub fn name(mut self, name: &'static str) -> Self {
        self.name = Some(name);
        self
    }

    pub fn timeout(mut self, timeout: u64) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn with_command_windows(mut self) -> Self {
        self.command_windows = true;
        self
    }
}

/// Description of one flat hook (`hooks.<event>[]`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FlatSpec {
    pub event: &'static str,
    pub signal_event: &'static str,
    pub typed: bool,
}

impl FlatSpec {
    pub fn new(event: &'static str, signal_event: &'static str, typed: bool) -> Self {
        FlatSpec {
            event,
            signal_event,
            typed,
        }
    }
}

pub fn read_json_object(path: &Path) -> Result<Value, AgentError> {
    match fs::read_to_string(path) {
        Ok(text) => {
            if text.trim().is_empty() {
                return Ok(json!({}));
            }
            let value: Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(first_err) => {
                    let stripped = crate::theme::strip_jsonc(&text);
                    serde_json::from_str(&stripped).map_err(|_| first_err)?
                }
            };
            if value.is_object() {
                Ok(value)
            } else {
                Err(AgentError::Invalid(format!(
                    "{} is not a JSON object",
                    path.display()
                )))
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(json!({})),
        Err(error) => Err(error.into()),
    }
}

fn has_jsonc_comments(text: &str) -> bool {
    let mut in_string = false;
    let mut escape = false;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        if in_string {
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
        } else if ch == '/' && matches!(chars.peek(), Some('/' | '*')) {
            return true;
        }
    }
    false
}

fn detect_indent(text: &str) -> String {
    for line in text.lines() {
        let trimmed = line.trim_start_matches([' ', '\t']);
        if trimmed.starts_with('"') {
            let prefix_len = line.len() - trimmed.len();
            if prefix_len > 0 {
                return line[..prefix_len].to_string();
            }
        }
    }
    "  ".to_string()
}

pub fn write_json(path: &Path, value: &Value) -> Result<(), AgentError> {
    let existing = fs::read_to_string(path).ok();
    if let Some(ref raw) = existing {
        if has_jsonc_comments(raw) {
            return Err(AgentError::Invalid(format!(
                "{} contains JSONC comments; refusing to overwrite comments silently",
                path.display()
            )));
        }
        let backup = path.with_file_name(format!(
            "{}.tinydiff.bak",
            path.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| "settings.json".to_string())
        ));
        if !backup.exists() {
            let _ = crate::session::write_atomic(&backup, raw.as_bytes());
        }
    }
    let indent = existing
        .as_deref()
        .map(detect_indent)
        .unwrap_or_else(|| "  ".to_string());
    let trailing_newline = existing.as_deref().is_none_or(|raw| raw.ends_with('\n'));
    let mut buf = Vec::new();
    let formatter = serde_json::ser::PrettyFormatter::with_indent(indent.as_bytes());
    let mut serializer = serde_json::Serializer::with_formatter(&mut buf, formatter);
    serde::Serialize::serialize(value, &mut serializer)?;
    let mut text = String::from_utf8(buf).map_err(|e| AgentError::Invalid(e.to_string()))?;
    if trailing_newline {
        text.push('\n');
    }
    crate::session::write_atomic(path, text.as_bytes())?;
    Ok(())
}

fn hooks_object(root: &mut Value) -> Result<&mut Map<String, Value>, AgentError> {
    let object = root
        .as_object_mut()
        .ok_or_else(|| AgentError::Invalid("settings root must be an object".to_string()))?;
    let hooks = object
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    hooks
        .as_object_mut()
        .ok_or_else(|| AgentError::Invalid("`hooks` must be a JSON object".to_string()))
}

fn event_array<'a>(
    hooks: &'a mut Map<String, Value>,
    event: &str,
) -> Result<&'a mut Vec<Value>, AgentError> {
    let slot = hooks
        .entry(event.to_string())
        .or_insert_with(|| Value::Array(Vec::new()));
    slot.as_array_mut()
        .ok_or_else(|| AgentError::Invalid(format!("`hooks.{event}` must be an array")))
}

fn wrapped_entry(spec: &HookSpec, binary: &Path, agent: &str) -> Value {
    let command = if spec.guard_push {
        guard_push_command(binary, agent)
    } else {
        signal_command(binary, agent, spec.signal_event)
    };
    let mut hook = Map::new();
    hook.insert("type".to_string(), json!("command"));
    hook.insert("command".to_string(), json!(command));
    if let Some(name) = spec.name {
        hook.insert("name".to_string(), json!(name));
    }
    if let Some(timeout) = spec.timeout {
        hook.insert("timeout".to_string(), json!(timeout));
    }
    if spec.command_windows && cfg!(windows) {
        hook.insert("commandWindows".to_string(), json!(command));
    }
    json!({ "matcher": spec.matcher, "hooks": [Value::Object(hook)] })
}

fn wrapped_entry_is_managed(entry: &Value, agent: &str) -> bool {
    entry
        .get("hooks")
        .and_then(Value::as_array)
        .is_some_and(|hooks| {
            hooks.iter().any(|hook| {
                ["command", "commandWindows"].iter().any(|key| {
                    hook.get(*key)
                        .and_then(Value::as_str)
                        .is_some_and(|command| is_managed_command(command, agent))
                })
            })
        })
}

/// Merge wrapped command hooks into `path`, preserving everything else.
pub fn install_wrapped_hooks(
    path: &Path,
    agent: &str,
    binary: &Path,
    specs: &[HookSpec],
) -> Result<bool, AgentError> {
    let mut root = read_json_object(path)?;
    let before = root.clone();
    {
        let hooks = hooks_object(&mut root)?;
        for spec in specs {
            let array = event_array(hooks, spec.event)?;
            array.retain(|entry| !wrapped_entry_is_managed(entry, agent));
            array.push(wrapped_entry(spec, binary, agent));
        }
    }
    let changed = root != before;
    if changed {
        write_json(path, &root)?;
    }
    Ok(changed)
}

/// Remove only this adapter's wrapped entries and empty event arrays.
pub fn uninstall_wrapped_hooks(
    path: &Path,
    agent: &str,
    events: &[&str],
) -> Result<bool, AgentError> {
    if !path.exists() {
        return Ok(false);
    }
    let mut root = read_json_object(path)?;
    let before = root.clone();
    if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        for event in events {
            if let Some(array) = hooks.get_mut(*event).and_then(Value::as_array_mut) {
                array.retain(|entry| !wrapped_entry_is_managed(entry, agent));
            }
            if hooks
                .get(*event)
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                hooks.remove(*event);
            }
        }
    }
    let hooks_empty = root
        .get("hooks")
        .and_then(Value::as_object)
        .is_some_and(Map::is_empty);
    if hooks_empty {
        if let Some(object) = root.as_object_mut() {
            object.remove("hooks");
        }
    }
    let changed = root != before;
    if changed {
        write_json(path, &root)?;
    }
    Ok(changed)
}

/// Merge flat hooks (`hooks.<event>[]`) into `path`.
pub fn install_flat_hooks(
    path: &Path,
    agent: &str,
    binary: &Path,
    version: Option<u64>,
    specs: &[FlatSpec],
) -> Result<bool, AgentError> {
    let mut root = read_json_object(path)?;
    let before = root.clone();
    {
        if let Some(version) = version {
            let object = root.as_object_mut().ok_or_else(|| {
                AgentError::Invalid("settings root must be a JSON object".to_string())
            })?;
            object.entry("version").or_insert(json!(version));
        }
        let hooks = hooks_object(&mut root)?;
        for spec in specs {
            let command = signal_command(binary, agent, spec.signal_event);
            let mut hook = Map::new();
            if spec.typed {
                hook.insert("type".to_string(), json!("command"));
            }
            hook.insert("command".to_string(), json!(command));
            let array = event_array(hooks, spec.event)?;
            array.retain(|entry| {
                !entry
                    .get("command")
                    .and_then(Value::as_str)
                    .is_some_and(|command| is_managed_command(command, agent))
            });
            array.push(Value::Object(hook));
        }
    }
    let changed = root != before;
    if changed {
        write_json(path, &root)?;
    }
    Ok(changed)
}

/// Remove only this adapter's flat entries.
pub fn uninstall_flat_hooks(path: &Path, agent: &str, events: &[&str]) -> Result<bool, AgentError> {
    if !path.exists() {
        return Ok(false);
    }
    let mut root = read_json_object(path)?;
    let before = root.clone();
    if let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) {
        for event in events {
            if let Some(array) = hooks.get_mut(*event).and_then(Value::as_array_mut) {
                array.retain(|entry| {
                    !entry
                        .get("command")
                        .and_then(Value::as_str)
                        .is_some_and(|command| is_managed_command(command, agent))
                });
            }
            if hooks
                .get(*event)
                .and_then(Value::as_array)
                .is_some_and(Vec::is_empty)
            {
                hooks.remove(*event);
            }
        }
    }
    let hooks_empty = root
        .get("hooks")
        .and_then(Value::as_object)
        .is_some_and(Map::is_empty);
    if hooks_empty {
        if let Some(object) = root.as_object_mut() {
            object.remove("hooks");
        }
    }
    let changed = root != before;
    if changed {
        write_json(path, &root)?;
    }
    Ok(changed)
}

fn flat_entry_is_managed(entry: &Value, agent: &str) -> bool {
    entry
        .get("command")
        .and_then(Value::as_str)
        .is_some_and(|command| is_managed_command(command, agent))
        || ["bash", "powershell"].iter().any(|key| {
            entry
                .get(*key)
                .and_then(Value::as_str)
                .is_some_and(|command| is_managed_command(command, agent))
        })
}

pub fn verify_wrapped(path: &Path, agent: &str, events: &[&str]) -> VerifyStatus {
    if !path.exists() {
        return VerifyStatus::Missing;
    }
    let root = match read_json_object(path) {
        Ok(root) => root,
        Err(error) => {
            return VerifyStatus::Invalid {
                path: path.to_path_buf(),
                reason: error.to_string(),
            }
        }
    };
    let installed = events.iter().all(|event| {
        root.get("hooks")
            .and_then(Value::as_object)
            .and_then(|hooks| hooks.get(*event))
            .and_then(Value::as_array)
            .is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| wrapped_entry_is_managed(entry, agent))
            })
    });
    if installed {
        VerifyStatus::Installed {
            path: path.to_path_buf(),
        }
    } else {
        VerifyStatus::Missing
    }
}

pub fn verify_flat(path: &Path, agent: &str, events: &[&str]) -> VerifyStatus {
    if !path.exists() {
        return VerifyStatus::Missing;
    }
    let root = match read_json_object(path) {
        Ok(root) => root,
        Err(error) => {
            return VerifyStatus::Invalid {
                path: path.to_path_buf(),
                reason: error.to_string(),
            }
        }
    };
    let installed = events.iter().all(|event| {
        root.get("hooks")
            .and_then(Value::as_object)
            .and_then(|hooks| hooks.get(*event))
            .and_then(Value::as_array)
            .is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| flat_entry_is_managed(entry, agent))
            })
    });
    if installed {
        VerifyStatus::Installed {
            path: path.to_path_buf(),
        }
    } else {
        VerifyStatus::Missing
    }
}

// ---------------------------------------------------------------------------
// Registry

pub fn all() -> Vec<Box<dyn AgentAdapter>> {
    vec![
        Box::new(claude::Claude),
        Box::new(codex::Codex),
        Box::new(gemini::Gemini),
        Box::new(qwen::Qwen),
        Box::new(copilot::Copilot),
        Box::new(cursor::Cursor),
        Box::new(opencode::OpenCode),
        Box::new(droid::Droid),
        Box::new(cline::Cline),
        Box::new(shell::Shell),
    ]
}

pub fn by_id(id: &str) -> Option<Box<dyn AgentAdapter>> {
    all().into_iter().find(|adapter| adapter.id() == id)
}

/// Every name a user may type for an adapter: canonical ids, vendor
/// spellings (`gemini-cli`) and the binary names shipped on `PATH`
/// (`cursor-agent`, `factory-droid`).
const AGENT_ALIASES: &[(&str, &str)] = &[
    ("claude", "claude"),
    ("claude-code", "claude"),
    ("claudecode", "claude"),
    ("opencode", "opencode"),
    ("codex", "codex"),
    ("gemini", "gemini"),
    ("gemini-cli", "gemini"),
    ("qwen", "qwen"),
    ("qwen-code", "qwen"),
    ("copilot", "copilot"),
    ("github-copilot", "copilot"),
    ("cursor", "cursor"),
    ("cursor-agent", "cursor"),
    ("droid", "droid"),
    ("factory", "droid"),
    ("factory-droid", "droid"),
    ("cline", "cline"),
    ("shell", "shell"),
];

/// Case- and separator-insensitive key: `gemini-cli` == `Gemini CLI`.
fn alias_key(name: &str) -> String {
    name.chars()
        .filter(|ch| ch.is_ascii_alphanumeric())
        .collect::<String>()
        .to_ascii_lowercase()
}

/// Canonical adapter id for a name the user typed, if it names an agent.
pub fn resolve_alias(name: &str) -> Option<&'static str> {
    let key = alias_key(name);
    if key.is_empty() {
        return None;
    }
    AGENT_ALIASES
        .iter()
        .find(|(alias, _)| alias_key(alias) == key)
        .map(|(_, id)| *id)
}

/// Shortest name to advertise for an adapter id (`tinydiff <name>`).
pub fn alias_for(id: &str) -> &'static str {
    match id {
        "claude" => "claude",
        "opencode" => "opencode",
        "codex" => "codex",
        "gemini" => "gemini",
        "qwen" => "qwen",
        "copilot" => "copilot",
        "cursor" => "cursor",
        "droid" => "droid",
        "cline" => "cline",
        _ => "shell",
    }
}

/// Extensions `CreateProcess` will *not* add for us, best match first.
const WINDOWS_PROGRAM_EXTS: &[&str] = &[".exe", ".cmd", ".bat", ".com"];

/// Resolve `name` against an explicit `PATH` value.
///
/// Windows CLIs installed through npm are `.cmd` shims and `Command::new("opencode")`
/// never finds them, so the launcher resolves the real file itself.
pub fn find_program(name: &str, path: Option<&str>) -> Option<std::path::PathBuf> {
    let candidate = std::path::Path::new(name);
    if candidate.components().count() > 1 {
        return candidate.is_file().then(|| candidate.to_path_buf());
    }
    let mut names: Vec<String> = Vec::new();
    if cfg!(windows) {
        let lower = name.to_ascii_lowercase();
        let has_ext = WINDOWS_PROGRAM_EXTS.iter().any(|ext| lower.ends_with(ext));
        if !has_ext {
            for ext in WINDOWS_PROGRAM_EXTS {
                names.push(format!("{name}{ext}"));
            }
        }
    }
    names.push(name.to_string());

    let path = path?;
    for dir in std::env::split_paths(std::ffi::OsStr::new(path)) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        for candidate_name in &names {
            let full = dir.join(candidate_name);
            if full.is_file() {
                return Some(full);
            }
        }
    }
    None
}

/// Program to exec for `tinydiff <agent>`.
///
/// Prefers the real `PATH` file (so Windows `.cmd` shims work), and falls back
/// to the bare binary name so a shell-level alias still gets a chance.
pub fn program_for(id: &str, env: &crate::session::EnvSnapshot) -> Option<String> {
    let binary = agent_binary(id)?;
    let path = env.get("PATH");
    Some(
        find_program(binary, path)
            .map(|found| found.to_string_lossy().into_owned())
            .unwrap_or_else(|| binary.to_string()),
    )
}

pub fn protocol_for(id: &str) -> StdoutProtocol {
    by_id(id).map_or(StdoutProtocol::Empty, |adapter| adapter.stdout_protocol())
}

/// Outcome of a batch `setup` or `uninstall` run (collects per-agent errors
/// rather than aborting midway after earlier agents were already modified).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BatchReport<T> {
    pub results: Vec<T>,
    pub errors: Vec<(&'static str, String)>,
}

/// CLI binary that proves an agent is installed even without a config dir.
fn agent_binary(id: &str) -> Option<&'static str> {
    match id {
        "claude" => Some("claude"),
        "cline" => Some("cline"),
        "codex" => Some("codex"),
        "copilot" => Some("copilot"),
        "cursor" => Some("cursor-agent"),
        "droid" => Some("droid"),
        "gemini" => Some("gemini"),
        "opencode" => Some("opencode"),
        "qwen" => Some("qwen"),
        _ => None,
    }
}

/// Install adapters: detected ones by default, an explicit list, or all.
pub fn run_setup(
    ctx: &AdapterContext,
    selected: &[String],
    all_agents: bool,
) -> Result<BatchReport<InstallReport>, AgentError> {
    for id in selected {
        if by_id(id).is_none() {
            return Err(AgentError::Invalid(format!("unknown agent `{id}`")));
        }
    }
    const NPM_FIX: &str = "Install globally first: npm i -g @tinydiff/cli && tinydiff setup";
    if std::env::current_exe().is_ok_and(|exe| is_ephemeral_binary(&exe))
        || is_ephemeral_binary(&ctx.binary)
    {
        return Err(AgentError::Invalid(NPM_FIX.to_string()));
    }
    let mut results = Vec::new();
    let mut errors = Vec::new();
    for adapter in all() {
        let wanted = if all_agents {
            true
        } else if selected.is_empty() {
            adapter.detect(ctx)
                || agent_binary(adapter.id()).is_some_and(|binary| binary_on_path(binary, &ctx.env))
        } else {
            selected.iter().any(|id| id == adapter.id())
        };
        if wanted {
            match adapter.install(ctx) {
                Ok(report) => results.push(report),
                Err(error) => errors.push((adapter.id(), error.to_string())),
            }
        }
    }
    Ok(BatchReport { results, errors })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallReport {
    pub id: &'static str,
    pub changed: bool,
}

pub fn run_uninstall(
    ctx: &AdapterContext,
    selected: &[String],
) -> Result<BatchReport<UninstallReport>, AgentError> {
    for id in selected {
        if by_id(id).is_none() {
            return Err(AgentError::Invalid(format!("unknown agent `{id}`")));
        }
    }
    let mut results = Vec::new();
    let mut errors = Vec::new();
    for adapter in all() {
        if !selected.is_empty() && !selected.iter().any(|id| id == adapter.id()) {
            continue;
        }
        match adapter.uninstall(ctx) {
            Ok(changed) => results.push(UninstallReport {
                id: adapter.id(),
                changed,
            }),
            Err(error) => errors.push((adapter.id(), error.to_string())),
        }
    }
    Ok(BatchReport { results, errors })
}

// ---------------------------------------------------------------------------
// Doctor

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
    /// Configured, but Push Lock only sees part of the adapter's commands.
    Partial,
    Warn,
    Fail,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: String,
    pub status: CheckStatus,
    pub detail: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DoctorReport {
    pub checks: Vec<Check>,
}

impl DoctorReport {
    pub fn ok(&self) -> bool {
        self.checks
            .iter()
            .all(|check| check.status != CheckStatus::Fail)
    }

    pub fn failures(&self) -> usize {
        self.checks
            .iter()
            .filter(|check| check.status == CheckStatus::Fail)
            .count()
    }
}

/// How Push Lock reaches one adapter's shell commands.
///
/// Adapters without a documented pre-tool hook still get the managed
/// `pre-push` hook and the `tinydiff run` PATH shim.
pub fn guard_coverage(id: &str) -> &'static str {
    match id {
        "claude" | "opencode" => "pre-tool guard + pre-push hook + run shim",
        "gemini" | "qwen" => "BeforeTool guard + pre-push hook + run shim",
        "shell" => "pre-push hook + run shim",
        _ => "pre-push hook + run shim (no documented pre-tool hook)",
    }
}

/// `true` when Push Lock sees every command the adapter runs, not only a
/// `git push` typed into a shell the `tinydiff run` shim intercepts.
pub fn guard_is_full(id: &str) -> bool {
    matches!(id, "claude" | "opencode" | "gemini" | "qwen")
}

fn check(name: impl Into<String>, status: CheckStatus, detail: impl Into<String>) -> Check {
    Check {
        name: name.into(),
        status,
        detail: detail.into(),
    }
}

/// Spawn the real binary for one dry-run signal, when the host is the rail
/// itself. Inside a test harness `current_exe` is the harness, so this is
/// skipped rather than recursing.
fn process_contract(agent: &str, expected: &str) -> Option<Result<(), String>> {
    let exe = std::env::current_exe().ok()?;
    if exe.file_stem().and_then(|stem| stem.to_str()) != Some("tinydiff") {
        return None;
    }
    let output = std::process::Command::new(&exe)
        .args(["signal", "--agent", agent, "--event", "start", "--dry-run"])
        .env("TINYDIFF_AUTO", "0")
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    if output.status.success() && output.stdout == expected.as_bytes() {
        Some(Ok(()))
    } else {
        Some(Err(format!(
            "exit {:?}, stdout {:?}",
            output.status.code(),
            String::from_utf8_lossy(&output.stdout)
        )))
    }
}

fn process_label(process: &Option<Result<(), String>>) -> String {
    match process {
        None => "in-process".to_string(),
        Some(Ok(())) => "process exit 0".to_string(),
        Some(Err(error)) => format!("process {error}"),
    }
}

/// Validate installed configs, the `signal` contract and terminal capability.
pub fn run_doctor(ctx: &AdapterContext, env: &EnvSnapshot, cwd: &Path) -> DoctorReport {
    let mut checks = Vec::new();

    let terminal = crate::launcher::detect(env);
    if terminal == crate::launcher::TerminalKind::Kitty {
        match crate::launcher::check_kitty_remote() {
            Ok(()) => checks.push(check(
                "terminal split",
                CheckStatus::Ok,
                "Kitty: remote control enabled",
            )),
            Err(reason) => checks.push(check(
                "terminal split",
                CheckStatus::Warn,
                format!("Kitty: {reason} (focus IPC still works with `tinydiff --follow`)"),
            )),
        }
    } else if terminal.supports_split() {
        checks.push(check(
            "terminal split",
            CheckStatus::Ok,
            format!("{}: auto-open supported", terminal.label()),
        ));
    } else {
        checks.push(check(
            "terminal split",
            CheckStatus::Warn,
            format!(
                "{}: no split API, focus IPC only ({})",
                terminal.label(),
                terminal.manual_hint()
            ),
        ));
    }

    match crate::gitcmd::command(std::path::Path::new("."))
        .arg("--version")
        .output()
    {
        Ok(output) if output.status.success() => {
            let version = String::from_utf8_lossy(&output.stdout)
                .lines()
                .next()
                .unwrap_or("git")
                .to_string();
            checks.push(check("git", CheckStatus::Ok, version));
        }
        _ => checks.push(check(
            "git",
            CheckStatus::Warn,
            "git not found on PATH; the rail needs it to read diffs",
        )),
    }

    match arboard::Clipboard::new() {
        Ok(_) => checks.push(check(
            "clipboard",
            CheckStatus::Ok,
            "system clipboard available",
        )),
        Err(_) => checks.push(check(
            "clipboard",
            CheckStatus::Warn,
            "no system clipboard; copy falls back to OSC 52",
        )),
    }

    if crate::push_lock::uses_custom_hooks_path(cwd) {
        checks.push(check(
            "push lock hooks",
            CheckStatus::Warn,
            "core.hooksPath is custom: no pre-push hook is installed (agent guard + run shim only)",
        ));
    } else if crate::push_lock::has_unsupported_hook(cwd) {
        checks.push(check(
            "push lock hooks",
            CheckStatus::Warn,
            "the existing pre-push hook is not a shell script: left untouched (agent guard + run shim only)",
        ));
    }
    if let Some(hook) = crate::push_lock::pre_push_hook_path(cwd) {
        checks.push(check(
            "push lock scope",
            CheckStatus::Ok,
            format!(
                "repository-wide, shared by every worktree · {}",
                hook.display()
            ),
        ));
    }
    for adapter in all() {
        let status = if guard_is_full(adapter.id()) {
            CheckStatus::Ok
        } else {
            CheckStatus::Partial
        };
        checks.push(check(
            format!("push guard {}", adapter.id()),
            status,
            guard_coverage(adapter.id()),
        ));
    }

    for adapter in all() {
        let status = match adapter.verify(ctx) {
            VerifyStatus::Installed { path } => {
                if let Some(reason) = verify_hook_binary(&path, adapter.id(), env) {
                    (CheckStatus::Warn, format!("{} · {reason}", path.display()))
                } else {
                    (CheckStatus::Ok, format!("installed · {}", path.display()))
                }
            }
            VerifyStatus::Missing => (
                CheckStatus::Warn,
                "not installed (run `tinydiff setup --all`)".to_string(),
            ),
            VerifyStatus::Invalid { path, reason } => {
                (CheckStatus::Fail, format!("{} · {reason}", path.display()))
            }
        };
        let (status, detail) = status;
        checks.push(check(format!("agent {}", adapter.id()), status, detail));
    }

    for adapter in all() {
        if adapter.id() == "shell" {
            continue;
        }
        let resolved = crate::theme::resolve(Some(adapter.id()), cwd, env);
        if let Some(name) = resolved.unmapped {
            checks.push(check(
                format!("theme {}", adapter.id()),
                CheckStatus::Warn,
                format!("\"{name}\" is not mapped (using default)"),
            ));
        }
    }

    for adapter in all() {
        let expected = adapter.stdout_protocol();
        let request = crate::signal::SignalRequest {
            agent: adapter.id().to_string(),
            event: SignalEvent::Start,
            cwd: cwd.to_path_buf(),
            stdin: String::new(),
            dry_run: true,
            auto: true,
            env: env.clone(),
        };
        let outcome = crate::signal::execute(&request);
        let elapsed = outcome.elapsed;
        let contract = outcome.protocol == expected && outcome.stdout() == expected.bytes();
        let fast = elapsed < std::time::Duration::from_millis(50);
        let process = process_contract(adapter.id(), expected.bytes());
        let process_ok = !matches!(process, Some(Err(_)));
        let status = if !contract || !process_ok {
            CheckStatus::Fail
        } else if !fast {
            CheckStatus::Warn
        } else {
            CheckStatus::Ok
        };
        let detail = format!(
            "stdout {} · {:.2} ms · {} · {}",
            if contract {
                expected.label().to_string()
            } else {
                format!(
                    "expected {}, got {}",
                    expected.label(),
                    outcome.protocol.label()
                )
            },
            elapsed.as_secs_f64() * 1000.0,
            if fast { "fast path" } else { "slow path" },
            process_label(&process)
        );
        checks.push(check(format!("signal {}", adapter.id()), status, detail));
    }

    DoctorReport { checks }
}

fn verify_hook_binary(path: &Path, agent: &str, env: &EnvSnapshot) -> Option<String> {
    let root = read_json_object(path).ok()?;
    let hooks = root.get("hooks")?.as_object()?;
    for entries in hooks.values().filter_map(Value::as_array) {
        for entry in entries {
            let candidates: Vec<&str> =
                if let Some(inner) = entry.get("hooks").and_then(Value::as_array) {
                    inner
                        .iter()
                        .filter_map(|h| h.get("command").and_then(Value::as_str))
                        .collect()
                } else {
                    entry
                        .get("command")
                        .and_then(Value::as_str)
                        .into_iter()
                        .collect()
                };
            for cmd in candidates {
                if !is_managed_command(cmd, agent) {
                    continue;
                }
                let Some(bin) = split_command_tokens(cmd).into_iter().next() else {
                    continue;
                };
                let bin_path = Path::new(&bin);
                if is_ephemeral_binary(bin_path) {
                    return Some(format!("hook binary `{bin}` points into a temp/npx cache"));
                }
                let exists = if bin_path.is_absolute() || bin.contains('/') || bin.contains('\\') {
                    bin_path.is_file()
                } else {
                    binary_on_path(&bin, env)
                };
                if !exists {
                    return Some(format!("hook binary `{bin}` not found"));
                }
            }
        }
    }
    None
}
