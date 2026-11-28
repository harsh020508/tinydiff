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
pub mod shell;

/// Lifecycle event delivered by an agent hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalEvent {
    Start,
    Launch,
    CwdChanged,
    FileEdited,
    End,
}

impl SignalEvent {
    pub fn as_str(self) -> &'static str {
        match self {
            SignalEvent::Start => "start",
            SignalEvent::Launch => "launch",
            SignalEvent::CwdChanged => "cwd",
            SignalEvent::FileEdited => "file",
            SignalEvent::End => "end",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "start" => Some(SignalEvent::Start),
            "launch" => Some(SignalEvent::Launch),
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
}

impl AdapterContext {
    pub fn from_env(env: &EnvSnapshot) -> Self {
        let home = env.home().unwrap_or_else(std::env::temp_dir);
        let binary = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("tinydiff"));
        AdapterContext { home, binary }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.home.join(relative)
    }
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
    let bin = binary.to_string_lossy();
    let bin = if bin.contains(' ') {
        format!("\"{bin}\"")
    } else {
        bin.into_owned()
    };
    format!("{bin} signal --agent {agent} --event {event}")
}

/// Whether a hook command was written by this adapter.
pub fn is_managed_command(command: &str, agent: &str) -> bool {
    command.contains(" signal ") && command.contains(&format!("--agent {agent}"))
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
        }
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
            let value: Value = serde_json::from_str(&text)?;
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

pub fn write_json(path: &Path, value: &Value) -> Result<(), AgentError> {
    let mut text = serde_json::to_string_pretty(value)?;
    text.push('\n');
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
    let command = signal_command(binary, agent, spec.signal_event);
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

pub fn protocol_for(id: &str) -> StdoutProtocol {
    by_id(id).map_or(StdoutProtocol::Empty, |adapter| adapter.stdout_protocol())
}

/// Install adapters: detected ones by default, an explicit list, or all.
pub fn run_setup(
    ctx: &AdapterContext,
    selected: &[String],
    all_agents: bool,
) -> Result<Vec<InstallReport>, AgentError> {
    for id in selected {
        if by_id(id).is_none() {
            return Err(AgentError::Invalid(format!("unknown agent `{id}`")));
        }
    }
    let mut reports = Vec::new();
    for adapter in all() {
        let wanted = if all_agents {
            true
        } else if selected.is_empty() {
            adapter.detect(ctx)
        } else {
            selected.iter().any(|id| id == adapter.id())
        };
        if wanted {
            reports.push(adapter.install(ctx)?);
        }
    }
    Ok(reports)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UninstallReport {
    pub id: &'static str,
    pub changed: bool,
}

pub fn run_uninstall(
    ctx: &AdapterContext,
    selected: &[String],
) -> Result<Vec<UninstallReport>, AgentError> {
    let mut reports = Vec::new();
    for adapter in all() {
        if !selected.is_empty() && !selected.iter().any(|id| id == adapter.id()) {
            continue;
        }
        let changed = adapter.uninstall(ctx)?;
        reports.push(UninstallReport {
            id: adapter.id(),
            changed,
        });
    }
    Ok(reports)
}

// ---------------------------------------------------------------------------
// Doctor

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckStatus {
    Ok,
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
    if terminal.supports_split() {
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
                "{}: no split API, focus IPC only (run `tinydiff --follow` manually)",
                terminal.label()
            ),
        ));
    }

    match std::process::Command::new("git").arg("--version").output() {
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

    for adapter in all() {
        let (status, detail) = match adapter.verify(ctx) {
            VerifyStatus::Installed { path } => {
                (CheckStatus::Ok, format!("installed · {}", path.display()))
            }
            VerifyStatus::Missing => (
                CheckStatus::Warn,
                "not installed (run `tinydiff setup --all`)".to_string(),
            ),
            VerifyStatus::Invalid { path, reason } => {
                (CheckStatus::Fail, format!("{} · {reason}", path.display()))
            }
        };
        checks.push(check(format!("agent {}", adapter.id()), status, detail));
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
        let fast = elapsed < std::time::Duration::from_millis(10);
        let process = process_contract(adapter.id(), expected.bytes());
        let process_ok = !matches!(process, Some(Err(_)));
        let status = if contract && fast && process_ok {
            CheckStatus::Ok
        } else {
            CheckStatus::Fail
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
