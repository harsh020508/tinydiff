//! `tinydiff` — the live diff rail.

use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use ratatui::crossterm::event::{
    DisableFocusChange, DisableMouseCapture, EnableFocusChange, EnableMouseCapture,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::SetTitle;
use serde_json::Value;

use tinydiff::agents::{self, AdapterContext, CheckStatus, SignalEvent};
use tinydiff::app::{App, Options};
use tinydiff::cli::{Cli, Command};
use tinydiff::event;
use tinydiff::git::{Repo, Scope};
use tinydiff::session::{self, EnvSnapshot, Session};
use tinydiff::signal::{self, SignalRequest};

fn guard_cwd(value: &Value) -> Option<PathBuf> {
    for key in [
        "cwd",
        "directory",
        "workdir",
        "working_directory",
        "directoryPath",
    ] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            if !text.is_empty() {
                return Some(PathBuf::from(text));
            }
        }
    }
    for parent in [
        "location",
        "properties",
        "tool_input",
        "toolInput",
        "args",
        "input",
    ] {
        if let Some(found) = value.get(parent).and_then(guard_cwd) {
            return Some(found);
        }
    }
    None
}

fn guard_command(value: &Value) -> String {
    for key in ["command", "cmd", "shellCommand", "script"] {
        if let Some(text) = value.get(key).and_then(Value::as_str) {
            if !text.is_empty() {
                return text.to_string();
            }
        }
    }
    for parent in [
        "tool_input",
        "toolInput",
        "args",
        "parameters",
        "input",
        "properties",
    ] {
        let Some(child) = value.get(parent) else {
            continue;
        };
        if let Some(text) = child.as_str() {
            if !text.is_empty() {
                return text.to_string();
            }
        }
        let nested = guard_command(child);
        if !nested.is_empty() {
            return nested;
        }
    }
    String::new()
}

fn run_guard(
    kind: &str,
    _agent: &str,
    direct_command: Option<String>,
    remote: Option<String>,
    argv: Vec<String>,
    env: &EnvSnapshot,
) -> ExitCode {
    if kind != "push" && kind != "pre-push" && kind != "destructive" {
        eprintln!(
            "tinydiff: unknown guard `{kind}` (expected `push`, `pre-push`, or `destructive`)"
        );
        return ExitCode::FAILURE;
    }
    let (cfg, _) = tinydiff::config::Config::load_or_default(env);
    let policy = tinydiff::push_lock::PushPolicy::from_config(&cfg);
    let mut input = String::new();
    if direct_command.is_none() && argv.is_empty() {
        let _ = io::stdin().read_to_string(&mut input);
    }
    if kind == "pre-push" {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        return match tinydiff::push_lock::guard_pre_push_hook(
            &cwd,
            remote.as_deref(),
            &input,
            &policy,
        ) {
            Some(reason) => {
                eprintln!("{reason}");
                ExitCode::from(2)
            }
            None => ExitCode::SUCCESS,
        };
    }
    let hook_input = serde_json::from_str::<Value>(&input).ok();
    let cwd = hook_input
        .as_ref()
        .and_then(guard_cwd)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    // The shim passes the real argv, so a path containing spaces (`git -C "my
    // dir" push`) keeps its boundaries. A flattened `--command` string is only
    // the fallback for hook payloads that carry one.
    let reason = if kind == "destructive" {
        if !argv.is_empty() {
            tinydiff::push_lock::destructive_argv_reason(&cwd, &argv)
        } else {
            let command = direct_command
                .or_else(|| hook_input.as_ref().map(guard_command))
                .unwrap_or_default();
            tinydiff::push_lock::destructive_command_reason(&cwd, &command)
        }
    } else if !argv.is_empty() {
        tinydiff::push_lock::guard_argv_reason_with_policy(&cwd, &argv, &policy).or_else(|| {
            cfg.destructive_guard
                .then(|| tinydiff::push_lock::destructive_argv_reason(&cwd, &argv))
                .flatten()
        })
    } else {
        let command = direct_command
            .or_else(|| hook_input.as_ref().map(guard_command))
            .unwrap_or_default();
        tinydiff::push_lock::guard_reason_with_policy(&cwd, &command, &policy).or_else(|| {
            cfg.destructive_guard
                .then(|| tinydiff::push_lock::destructive_command_reason(&cwd, &command))
                .flatten()
        })
    };
    match reason {
        Some(reason) => {
            eprintln!("{reason}");
            ExitCode::from(2)
        }
        None => ExitCode::SUCCESS,
    }
}

fn run_undo(list: bool, restore: Option<String>) -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let repo = match Repo::open(&cwd) {
        Ok(repo) => repo,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(id) = restore {
        return match tinydiff::patch::restore_journal(&repo, &id) {
            Ok(action) => {
                println!("tinydiff: restored {}", action.path);
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("tinydiff: {error}");
                ExitCode::FAILURE
            }
        };
    }
    let entries = tinydiff::patch::journal_entries(&repo);
    if entries.is_empty() {
        println!("tinydiff: no undo journal entries");
        return ExitCode::SUCCESS;
    }
    if !list {
        println!("tinydiff: undo journal (newest first)");
    }
    for entry in entries {
        println!(
            "{}  {:<32} {}",
            entry.id,
            entry.path,
            if entry.restored {
                "restored"
            } else {
                "available"
            }
        );
    }
    ExitCode::SUCCESS
}

fn run_turns(list: bool, rollback: Option<String>, path: Option<PathBuf>) -> ExitCode {
    let start = path.unwrap_or_else(|| PathBuf::from("."));
    let repo = match Repo::open(&start) {
        Ok(repo) => repo,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            return ExitCode::FAILURE;
        }
    };
    let checkpoints = match tinydiff::checkpoint::list_checkpoints(repo.root()) {
        Ok(list) => list,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            return ExitCode::FAILURE;
        }
    };
    if let Some(target) = rollback {
        let Some(found) = checkpoints
            .iter()
            .find(|cp| cp.ref_name == target || cp.oid.starts_with(&target))
        else {
            eprintln!("tinydiff: no turn checkpoint matching `{target}`");
            return ExitCode::FAILURE;
        };
        return match tinydiff::checkpoint::rollback_to_checkpoint(repo.root(), &found.oid) {
            Ok(_) => {
                println!(
                    "tinydiff: rolled back to {} ({})",
                    &found.oid[..found.oid.len().min(7)],
                    found.label
                );
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("tinydiff: rollback failed: {error}");
                ExitCode::FAILURE
            }
        };
    }
    if checkpoints.is_empty() {
        println!("tinydiff: no turn checkpoints");
        return ExitCode::SUCCESS;
    }
    if !list {
        println!("tinydiff: turn checkpoints (newest first)");
    }
    for cp in checkpoints {
        let short: String = cp.oid.chars().take(7).collect();
        println!("{short}  {:<20} {}", cp.label, cp.ref_name);
    }
    ExitCode::SUCCESS
}

fn run_export(
    scope: Scope,
    format: tinydiff::export::ExportFormat,
    path: Option<PathBuf>,
) -> ExitCode {
    let start = path.unwrap_or_else(|| PathBuf::from("."));
    let repo = match Repo::open(&start) {
        Ok(repo) => repo,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            return ExitCode::FAILURE;
        }
    };
    let changes = match repo.changes(scope) {
        Ok(changes) => changes,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            return ExitCode::FAILURE;
        }
    };
    print!(
        "{}",
        tinydiff::export::render(&repo, scope, &changes, format)
    );
    ExitCode::SUCCESS
}

fn main() -> ExitCode {
    // `tinydiff claude --resume` must forward every trailing argument verbatim,
    // so the agent shorthand is recognised before clap sees it. Anything that
    // is not an agent name (a subcommand, a flag, a real directory) falls
    // through to the normal parser untouched.
    let mut argv: Vec<String> = std::env::args().collect();
    if argv.len() > 1 {
        let rest = argv.split_off(1);
        if let Some(invocation) = tinydiff::launcher::parse_agent_invocation(&rest) {
            return launch_agent(&invocation);
        }
    }

    let cli = Cli::parse();
    match cli.command {
        Some(command) => run_command(command),
        None => run_rail(cli),
    }
}

/// `tinydiff <agent>`: one window with the agent on the left and the rail on
/// the right. `--here` (and any terminal without a window API) splits inside
/// the current terminal instead.
fn launch_agent(invocation: &tinydiff::launcher::AgentInvocation) -> ExitCode {
    let env = EnvSnapshot::from_process();
    let current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cwd = tinydiff::launcher::launch_dir(&env, &current);
    let Some(program) = agents::program_for(invocation.agent, &env) else {
        eprintln!(
            "tinydiff: `{}` is a shell-level pairing with no binary to start",
            invocation.agent
        );
        return ExitCode::FAILURE;
    };

    if !invocation.here {
        match tinydiff::launcher::spawn_agent_window(&env, &cwd, &program, &invocation.args) {
            Ok(plan) => {
                eprintln!(
                    "tinydiff: opened a new {} window for {}",
                    plan.program,
                    agents::alias_for(invocation.agent)
                );
                return ExitCode::SUCCESS;
            }
            Err(reason) => {
                eprintln!("tinydiff: {reason}; splitting this terminal instead");
            }
        }
    }

    let mut command = vec![program];
    command.extend(invocation.args.iter().cloned());
    run_wrapped_agent(&command, &env)
}

fn run_command(command: Command) -> ExitCode {
    let env = EnvSnapshot::from_process();
    let ctx = AdapterContext::from_env(&env);
    match command {
        Command::Guard {
            kind,
            agent,
            command,
            remote,
            args,
        } => run_guard(&kind, &agent, command, remote, args, &env),
        Command::Undo { list, restore } => run_undo(list, restore),
        Command::Signal {
            agent,
            event,
            dry_run,
        } => run_signal(&agent, event, dry_run),
        Command::Setup {
            agents,
            agent_flags,
            all,
            dry_run,
        } => {
            // `run_setup` walks the registry once and only checks membership,
            // so duplicates between the positional and flagged ids are free.
            let mut selected = agents;
            selected.extend(agent_flags);
            if dry_run {
                return match agents::plan_setup(&ctx, &selected, all, false) {
                    Ok(plan) => {
                        print!("{}", plan.render());
                        if plan.agents.is_empty() {
                            println!("tinydiff: no agents detected — run `tinydiff setup --all`");
                        } else if plan.is_empty() {
                            println!(
                                "tinydiff: {} agent(s) already up to date; nothing to write",
                                plan.agents.len()
                            );
                        } else {
                            println!(
                                "tinydiff: {} file(s) would change for {} agent(s); nothing written",
                                plan.files.len(),
                                plan.agents.len()
                            );
                        }
                        ExitCode::SUCCESS
                    }
                    Err(error) => {
                        eprintln!("tinydiff: {error}");
                        ExitCode::FAILURE
                    }
                };
            }
            match agents::run_setup(&ctx, &selected, all) {
                Ok(batch) if batch.results.is_empty() && batch.errors.is_empty() => {
                    println!("tinydiff: no agents detected — run `tinydiff setup --all`");
                    print_setup_ready(&ctx, &env, 0, true);
                    ExitCode::SUCCESS
                }
                Ok(batch) => {
                    for report in &batch.results {
                        let state = if report.changed {
                            "installed"
                        } else {
                            "up to date"
                        };
                        let files: Vec<String> = report
                            .files
                            .iter()
                            .map(|path| path.display().to_string())
                            .collect();
                        println!("tinydiff: {} {state} ({})", report.id, files.join(", "));
                        if let Some(note) = &report.note {
                            println!("          {note}");
                        }
                    }
                    let healthy = batch.errors.is_empty();
                    if !healthy {
                        for (id, error) in &batch.errors {
                            eprintln!("tinydiff: {id} failed: {error}");
                        }
                    }
                    print_setup_ready(&ctx, &env, batch.results.len(), healthy);
                    if healthy {
                        ExitCode::SUCCESS
                    } else {
                        ExitCode::FAILURE
                    }
                }
                Err(error) => {
                    eprintln!("tinydiff: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Uninstall { agents } => match agents::run_uninstall(&ctx, &agents) {
            Ok(batch) => {
                for report in batch.results {
                    let state = if report.changed {
                        "removed"
                    } else {
                        "nothing to remove"
                    };
                    println!("tinydiff: {} {state}", report.id);
                }
                if batch.errors.is_empty() {
                    ExitCode::SUCCESS
                } else {
                    for (id, error) in &batch.errors {
                        eprintln!("tinydiff: {id} failed: {error}");
                    }
                    ExitCode::FAILURE
                }
            }
            Err(error) => {
                eprintln!("tinydiff: {error}");
                ExitCode::FAILURE
            }
        },
        Command::Doctor { bundle } => {
            let cwd = std::env::current_dir().unwrap_or_default();
            let report = agents::run_doctor(&ctx, &env, &cwd);
            if let Some(bundle_path) = bundle {
                let git_version = tinydiff::gitcmd::command(&cwd)
                    .arg("--version")
                    .output()
                    .ok()
                    .filter(|out| out.status.success())
                    .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_string())
                    .unwrap_or_else(|| "unavailable".to_string());
                let body = agents::format_doctor_bundle(&report, &ctx, &env, &cwd, &git_version);
                if let Some(parent) = bundle_path.parent() {
                    if !parent.as_os_str().is_empty() {
                        if let Err(error) = std::fs::create_dir_all(parent) {
                            eprintln!("tinydiff: could not create {}: {error}", parent.display());
                            return ExitCode::FAILURE;
                        }
                    }
                }
                if let Err(error) = std::fs::write(&bundle_path, body) {
                    eprintln!(
                        "tinydiff: could not write {}: {error}",
                        bundle_path.display()
                    );
                    return ExitCode::FAILURE;
                }
                println!(
                    "tinydiff: wrote redacted doctor bundle to {}",
                    bundle_path.display()
                );
                ExitCode::SUCCESS
            } else {
                for check in &report.checks {
                    let tag = match check.status {
                        CheckStatus::Ok => "ok  ",
                        CheckStatus::Partial => "part",
                        CheckStatus::Warn => "warn",
                        CheckStatus::Fail => "fail",
                    };
                    println!("{tag} {:<18} {}", check.name, check.detail);
                }
                if report.ok() {
                    ExitCode::SUCCESS
                } else {
                    eprintln!("tinydiff: {} check(s) failed", report.failures());
                    ExitCode::FAILURE
                }
            }
        }
        Command::Theme {
            explain: _,
            agent,
            path,
        } => {
            let start = path.unwrap_or_else(|| PathBuf::from("."));
            let repo = tinydiff::git::Repo::open(&start)
                .map(|r| r.root().to_path_buf())
                .unwrap_or(start);
            let session = Session::from_env(&env, None);
            // Same precedence as the rail: `--agent`, then the launcher env
            // var, then this window's `focus.json`. A stale id that no adapter
            // recognises (a program name) is ignored instead of masquerading
            // as an agent with no theme and no watches.
            let focus_agent = agent
                .or_else(|| std::env::var("TINYDIFF_AGENT").ok())
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .or_else(|| {
                    session::read_focus(&session)
                        .or_else(|| session::read_default_focus(&session))
                        .map(|f| f.agent)
                        .filter(|value| agents::resolve_alias(value).is_some())
                });
            let terminal = tinydiff::terminal_colors::detect(&env);
            let resolved = tinydiff::theme::resolve_with_terminal(
                focus_agent.as_deref(),
                &repo,
                &env,
                &terminal,
                None,
            );
            println!("agent:    {}", focus_agent.as_deref().unwrap_or("shell"));
            println!("repo:     {}", repo.display());
            println!("source:   {}", resolved.source);
            println!(
                "terminal: {:?} (bg={})",
                terminal.mode,
                terminal
                    .bg
                    .map(|(r, g, b)| format!("#{r:02x}{g:02x}{b:02x}"))
                    .unwrap_or_else(|| "none".to_string())
            );
            let fmt_color = |c: ratatui::style::Color| match c {
                ratatui::style::Color::Rgb(r, g, b) => format!("#{r:02x}{g:02x}{b:02x}"),
                other => format!("{other:?}"),
            };
            println!(
                "palette:  bg={} panel={} selected={} active={} border={} text={} muted={} accent={} added={} removed={}",
                fmt_color(resolved.theme.bg),
                fmt_color(resolved.theme.bg_panel),
                fmt_color(resolved.theme.bg_selected),
                fmt_color(resolved.theme.bg_active_file),
                fmt_color(resolved.theme.border),
                fmt_color(resolved.theme.text),
                fmt_color(resolved.theme.text_muted),
                fmt_color(resolved.theme.accent),
                fmt_color(resolved.theme.added),
                fmt_color(resolved.theme.removed),
            );
            if let Some(unmapped) = resolved.unmapped {
                println!("warning:  theme \"{unmapped}\" is not mapped; using default");
            }
            println!("watch dirs:");
            for dir in &resolved.watch {
                println!("  {}", dir.display());
            }
            println!("watch files:");
            for file in &resolved.watch_files {
                println!("  {}", file.display());
            }
            ExitCode::SUCCESS
        }
        Command::Open { path } => run_open(path),
        Command::Run { command, .. } => run_wrapped_agent(&command, &env),
        Command::Turns {
            list,
            rollback,
            path,
        } => run_turns(list, rollback, path),
        Command::Export {
            scope,
            format,
            path,
        } => run_export(scope, format, path),
        Command::Completions { shell } => {
            let mut cmd = Cli::command();
            clap_complete::generate(shell, &mut cmd, "tinydiff", &mut io::stdout());
            ExitCode::SUCCESS
        }
        Command::Config { print, agent } => match tinydiff::config::Config::load(&env) {
            Ok((cfg, source)) => {
                if print {
                    print!("{}", cfg.render_toml(agent.as_deref(), source.as_deref()));
                } else {
                    match source {
                        Some(path) => println!("tinydiff: config file at {}", path.display()),
                        None => println!(
                            "tinydiff: no config file (using defaults; pass --print to inspect)"
                        ),
                    }
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("tinydiff: {error}");
                ExitCode::FAILURE
            }
        },
    }
}

fn run_open(path: Option<PathBuf>) -> ExitCode {
    run_rail(Cli {
        path,
        all: false,
        here: false,
        width: None,
        follow: false,
        window_key: None,
        theme: None,
        agent: None,
        command: None,
    })
}

/// One-line reload command for the shell that launched setup.
fn shell_reload_command(env: &EnvSnapshot) -> &'static str {
    let shell = env
        .get("SHELL")
        .or_else(|| env.get("ComSpec"))
        .unwrap_or_default()
        .to_ascii_lowercase();
    if shell.contains("zsh") {
        "source ~/.zshrc"
    } else if shell.contains("bash") {
        "source ~/.bashrc"
    } else if shell.contains("fish") {
        "source ~/.config/fish/config.fish"
    } else if cfg!(windows) || shell.contains("pwsh") || shell.contains("powershell") {
        ". $PROFILE"
    } else {
        "source ~/.profile"
    }
}

/// Fast, process-free check used at the end of `tinydiff setup`.
fn print_setup_ready(ctx: &AdapterContext, env: &EnvSnapshot, hooked: usize, healthy: bool) {
    let path_ok = agents::binary_is_on_path(ctx);
    let split_ok = tinydiff::launcher::detect(env).supports_split();
    let label = if healthy { "Ready" } else { "Partially ready" };
    if healthy && io::stdout().is_terminal() && !tinydiff::theme::no_color(env) {
        println!(
            "tinydiff: \x1b[32m{label}\x1b[0m — {hooked} hook(s), PATH {}, split {}",
            if path_ok { "ok" } else { "check" },
            if split_ok { "ok" } else { "manual" }
        );
    } else {
        println!(
            "tinydiff: {label} — {hooked} hook(s), PATH {}, split {}",
            if path_ok { "ok" } else { "check" },
            if split_ok { "ok" } else { "manual" }
        );
    }
    println!("tinydiff: reload: {}", shell_reload_command(env));
    println!("tinydiff: zero-config: `tinydiff opencode` — one window, agent + rail");
}

fn run_wrapped_agent(command: &[String], env: &EnvSnapshot) -> ExitCode {
    let Some(program) = command.first() else {
        return ExitCode::FAILURE;
    };
    // A recognised agent keeps its canonical id (so the rail resolves its
    // theme); any other command is "shell". Never persist a program name such
    // as `echo` as the paired agent: that poisoned `focus.json` and made every
    // later rail fall back to the default palette with no theme watches.
    let stem = std::path::Path::new(program)
        .file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    let agent = agents::resolve_alias(&stem).unwrap_or("shell");

    // The rail inherits this: it resolves the agent's theme on frame 1 even
    // when no `focus.json` has been written for this window yet.
    std::env::set_var("TINYDIFF_AGENT", agent);
    let base_cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let cwd = command[1..]
        .iter()
        .map(PathBuf::from)
        .find(|p| p.is_dir())
        .map(|p| if p.is_absolute() { p } else { base_cwd.join(p) })
        .unwrap_or(base_cwd);

    let launch = signal::execute(&SignalRequest {
        agent: agent.to_string(),
        event: SignalEvent::Launch,
        cwd: cwd.clone(),
        stdin: String::new(),
        dry_run: false,
        auto: true,
        env: env.clone(),
    });
    match launch.action {
        signal::SignalAction::Launched | signal::SignalAction::RailAlive => {}
        signal::SignalAction::NoTerminal => {
            let terminal = tinydiff::launcher::detect(env);
            eprintln!(
                "tinydiff: no auto-split for {}. {}",
                terminal.label(),
                terminal.manual_hint()
            );
            #[cfg(windows)]
            if !matches!(
                terminal,
                tinydiff::launcher::TerminalKind::WindowsTerminal { .. }
            ) {
                eprintln!(
                    "tinydiff: in Windows Terminal, open a split and run `tinydiff run -- {}` again, or run `tinydiff --follow` in a second pane.",
                    command.join(" ")
                );
            }
        }
        signal::SignalAction::Failed => {
            if let Some(error) = &launch.error {
                eprintln!("tinydiff: could not open rail: {error}");
            }
        }
        _ => {}
    }

    // A temporary PATH shim blocks agent `git push` even for adapters without a
    // documented pre-tool hook. It is removed when this function returns.
    let shim = std::env::current_exe()
        .ok()
        .and_then(|exe| tinydiff::launcher::install_git_shim(&exe));
    let mut child = std::process::Command::new(program);
    child
        .args(&command[1..])
        .stdin(std::process::Stdio::inherit())
        .stdout(std::process::Stdio::inherit())
        .stderr(std::process::Stdio::inherit());
    if let Some(shim) = &shim {
        shim.apply(&mut child);
    }
    let status = child.status();
    drop(shim);

    let _ = signal::execute(&SignalRequest {
        agent: agent.to_string(),
        event: SignalEvent::End,
        cwd,
        stdin: String::new(),
        dry_run: false,
        auto: true,
        env: env.clone(),
    });

    match status {
        Ok(exit) => ExitCode::from(exit.code().unwrap_or(1) as u8),
        Err(error) => {
            eprintln!("tinydiff: failed to run `{program}`: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run_signal(agent: &str, event: SignalEvent, dry_run: bool) -> ExitCode {
    let mut stdin = String::new();
    if !io::stdin().is_terminal() {
        let _ = io::stdin().read_to_string(&mut stdin);
    }
    let request = SignalRequest {
        agent: agent.to_string(),
        event,
        cwd: std::env::current_dir().unwrap_or_default(),
        stdin,
        dry_run,
        auto: true,
        env: EnvSnapshot::from_process(),
    };
    let outcome = signal::execute(&request);
    let mut stdout = io::stdout();
    let _ = stdout.write_all(outcome.stdout().as_bytes());
    let _ = stdout.flush();
    if let Some(error) = outcome.error {
        eprintln!("tinydiff: {error}");
    }
    ExitCode::SUCCESS
}

fn run_rail(cli: Cli) -> ExitCode {
    let start = cli.path.unwrap_or_else(|| PathBuf::from("."));
    let repo = match Repo::open(&start) {
        Ok(repo) => repo,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            return ExitCode::FAILURE;
        }
    };
    let root = repo.root().to_path_buf();
    drop(repo);

    let session = Session::discover_with_key(cli.window_key.as_deref());
    // `tinydiff --here` splits this terminal so the rail lands in the new
    // pane. A terminal with no split API (or a failed split) still opens the
    // rail in place, so the documented flag never ends in a clap error.
    if cli.here {
        let terminal = tinydiff::launcher::detect(&EnvSnapshot::from_process());
        let split = std::env::current_exe().ok().and_then(|exe| {
            tinydiff::launcher::split_plan(
                terminal,
                &root,
                &exe,
                &session.window_key,
                cli.agent.as_deref(),
            )
        });
        if let Some(plan) = split {
            return match tinydiff::launcher::spawn(&plan) {
                Ok(()) => ExitCode::SUCCESS,
                Err(error) => {
                    eprintln!("tinydiff: could not split this terminal: {error}");
                    ExitCode::FAILURE
                }
            };
        }
        eprintln!(
            "tinydiff: {} has no split API; opening the rail here instead ({})",
            terminal.label(),
            terminal.manual_hint()
        );
    }
    // A manual launch always overrides a previous `q` dismissal.
    let _ = session::clear_dismissal(&session);

    // A SIGTERM/SIGHUP only stores a flag the event loop checks, so a kill
    // (or a closed terminal) still leaves focus reporting and mouse capture
    // disabled through the normal restore path.
    install_terminate_handlers();
    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(error) => {
            eprintln!("tinydiff: cannot start the rail: {error}");
            return ExitCode::FAILURE;
        }
    };
    install_panic_hook();
    // Without this the tab bar shows the full executable path.
    let _ = execute!(
        std::io::stdout(),
        EnableMouseCapture,
        EnableFocusChange,
        SetTitle("tinydiff")
    );

    let env = EnvSnapshot::from_process();
    let (cfg, source) = tinydiff::config::Config::load_or_default(&env);
    let paired_agent = cli
        .agent
        .clone()
        .or_else(|| std::env::var("TINYDIFF_AGENT").ok())
        .filter(|value| !value.trim().is_empty())
        .or_else(|| {
            session::read_focus(&session)
                .filter(|focus| root.as_path() == std::path::Path::new(&focus.repo_root))
                .map(|focus| focus.agent)
                .filter(|value| agents::resolve_alias(value).is_some())
        });
    let resolved_cfg = cfg.resolve(paired_agent.as_deref(), source);

    let mut app = App::new(
        root.clone(),
        Options {
            scope: if cli.all {
                Scope::All
            } else {
                resolved_cfg.scope
            },
            width: cli.width.or(resolved_cfg.width),
            session: Some(session.clone()),
            follow: cli.follow,
            theme: cli.theme.or(resolved_cfg.theme),
            agent: cli.agent,
            extra_env_patterns: resolved_cfg.extra_env_patterns,
        },
    );
    let _ = session::register_rail(&session, &root.to_string_lossy());
    let result = event::run(&mut app, &mut terminal);

    restore_terminal();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Restore the terminal before any panic message is printed, so a crash never
/// leaves raw mode, focus reporting or mouse tracking enabled.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        previous(info);
    }));
}

/// Leave raw mode, focus reporting and mouse capture behind.
///
/// The normal exit path, the panic hook and the signal path all call this one
/// function, so no exit can leave the pane emitting mouse or focus events.
fn restore_terminal() {
    let _ = execute!(std::io::stdout(), DisableFocusChange, DisableMouseCapture);
    ratatui::restore();
}

/// A SIGTERM/SIGHUP (a `kill`, a closed terminal) only stores a flag that the
/// event loop checks at its next tick, so teardown still runs on the normal
/// path instead of inside the handler.
#[cfg(unix)]
fn install_terminate_handlers() {
    // Safety: the handler only stores an atomic flag, which is
    // async-signal-safe.
    unsafe {
        libc::signal(
            libc::SIGTERM,
            on_terminate as *const () as libc::sighandler_t,
        );
        libc::signal(
            libc::SIGHUP,
            on_terminate as *const () as libc::sighandler_t,
        );
    }
}

#[cfg(unix)]
extern "C" fn on_terminate(_signal: libc::c_int) {
    tinydiff::event::request_terminate();
}

/// Windows has no SIGTERM/SIGHUP: there `q`/`Ctrl+C` and the panic hook are
/// the only paths that stop the rail.
#[cfg(not(unix))]
fn install_terminate_handlers() {}

#[cfg(all(test, unix))]
mod terminate_tests {
    use super::install_terminate_handlers;

    #[test]
    fn sigterm_sets_the_flag_the_loop_checks() {
        assert!(!terminate_requested());
        install_terminate_handlers();
        // Safety: the installed handler only stores an atomic flag.
        unsafe {
            libc::raise(libc::SIGTERM);
        }
        let mut waited = 0u32;
        while !terminate_requested() && waited < 200 {
            std::thread::sleep(std::time::Duration::from_millis(10));
            waited += 1;
        }
        assert!(
            terminate_requested(),
            "SIGTERM must stop the rail, not leave the terminal dirty"
        );
    }

    fn terminate_requested() -> bool {
        tinydiff::event::terminate_requested()
    }
}

#[cfg(test)]
mod cli_tests {
    use super::*;

    #[test]
    fn bare_here_is_a_rail_flag_not_a_clap_error() {
        let cli = Cli::try_parse_from(["tinydiff", "--here"]).expect("--here alone");
        assert!(cli.here);
        assert!(cli.command.is_none());
    }

    #[test]
    fn here_before_an_agent_stays_a_launch_invocation() {
        // The launcher shorthand is parsed before clap runs, so this form never
        // reaches the `here` flag the test above covers.
        let argv = ["--here".to_string(), "claude".to_string()];
        let invocation = tinydiff::launcher::parse_agent_invocation(&argv).expect("--here claude");
        assert!(invocation.here);
        assert_eq!(invocation.agent, "claude");
    }
}
