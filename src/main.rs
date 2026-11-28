//! `tinydiff` — the live diff rail.

use std::io::{self, IsTerminal, Read, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use ratatui::crossterm::event::{DisableMouseCapture, EnableMouseCapture};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::SetTitle;

use tinydiff::agents::{self, AdapterContext, CheckStatus, SignalEvent};
use tinydiff::app::{App, Options};
use tinydiff::event;
use tinydiff::git::{Repo, Scope};
use tinydiff::session::{self, EnvSnapshot, Session};
use tinydiff::signal::{self, SignalRequest};

#[derive(Debug, Parser)]
#[command(
    name = "tinydiff",
    version,
    about = "Narrow live diff rail for terminal coding agents"
)]
struct Cli {
    /// Repository path (defaults to the current directory)
    #[arg(value_name = "PATH")]
    path: Option<PathBuf>,

    /// Open in the All (HEAD) scope
    #[arg(long)]
    all: bool,

    /// Clamp the rail to this many columns (34-48 recommended)
    #[arg(long, value_name = "COLS")]
    width: Option<u16>,

    /// Follow the focused repository and open MRU repo tabs
    #[arg(long)]
    follow: bool,

    /// Window key shared by every pane of one terminal (set by the launcher)
    #[arg(long, value_name = "KEY")]
    window_key: Option<String>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Install hook integrations (detected agents by default)
    Setup {
        /// Agent ids, e.g. claude codex gemini
        #[arg(value_name = "AGENT")]
        agents: Vec<String>,
        /// Comma-separated agent ids, e.g. --agents opencode,shell
        #[arg(long = "agents", value_delimiter = ',', value_name = "IDS")]
        agent_flags: Vec<String>,
        /// Install every adapter, detected or not
        #[arg(long)]
        all: bool,
    },
    /// Remove hook integrations
    Uninstall {
        /// Agent ids (all adapters when empty)
        agents: Vec<String>,
    },
    /// Validate configs, the signal contract and terminal support
    Doctor,
    /// Hook entry point (stdout is protocol-sensitive)
    Signal {
        /// Adapter id, e.g. claude or gemini
        #[arg(long)]
        agent: String,
        /// Lifecycle event: start, cwd, file, end
        #[arg(long, default_value = "cwd", value_parser = parse_event)]
        event: SignalEvent,
        /// Validate without launching or writing state
        #[arg(long)]
        dry_run: bool,
    },
}

fn parse_event(value: &str) -> Result<SignalEvent, String> {
    SignalEvent::parse(value)
        .ok_or_else(|| format!("unknown event `{value}` (start, cwd, file, end)"))
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cli.command {
        Some(command) => run_command(command),
        None => run_rail(cli),
    }
}

fn run_command(command: Command) -> ExitCode {
    let env = EnvSnapshot::from_process();
    let ctx = AdapterContext::from_env(&env);
    match command {
        Command::Signal {
            agent,
            event,
            dry_run,
        } => run_signal(&agent, event, dry_run),
        Command::Setup {
            agents,
            agent_flags,
            all,
        } => {
            // `run_setup` walks the registry once and only checks membership,
            // so duplicates between the positional and flagged ids are free.
            let mut selected = agents;
            selected.extend(agent_flags);
            match agents::run_setup(&ctx, &selected, all) {
                Ok(reports) if reports.is_empty() => {
                    println!("tinydiff: no agents detected — run `tinydiff setup --all`");
                    ExitCode::SUCCESS
                }
                Ok(reports) => {
                    for report in reports {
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
                        if let Some(note) = report.note {
                            println!("          {note}");
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("tinydiff: {error}");
                    ExitCode::FAILURE
                }
            }
        }
        Command::Uninstall { agents } => match agents::run_uninstall(&ctx, &agents) {
            Ok(reports) => {
                for report in reports {
                    let state = if report.changed {
                        "removed"
                    } else {
                        "nothing to remove"
                    };
                    println!("tinydiff: {} {state}", report.id);
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("tinydiff: {error}");
                ExitCode::FAILURE
            }
        },
        Command::Doctor => {
            let cwd = std::env::current_dir().unwrap_or_default();
            let report = agents::run_doctor(&ctx, &env, &cwd);
            for check in &report.checks {
                let tag = match check.status {
                    CheckStatus::Ok => "ok  ",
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
    // A manual launch always overrides a previous `q` dismissal.
    let _ = session::clear_dismissal(&session);

    let mut terminal = match ratatui::try_init() {
        Ok(terminal) => terminal,
        Err(error) => {
            eprintln!("tinydiff: cannot start the rail: {error}");
            return ExitCode::FAILURE;
        }
    };
    install_panic_hook();
    // Without this the tab bar shows the full executable path.
    let _ = execute!(std::io::stdout(), EnableMouseCapture, SetTitle("tinydiff"));

    let mut app = App::new(
        root.clone(),
        Options {
            scope: if cli.all {
                Scope::All
            } else {
                Scope::Unreviewed
            },
            width: cli.width,
            session: Some(session.clone()),
            follow: cli.follow,
        },
    );
    let _ = session::register_rail(&session, &root.to_string_lossy());
    let result = event::run(&mut app, &mut terminal);

    let _ = execute!(std::io::stdout(), DisableMouseCapture);
    ratatui::restore();

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("tinydiff: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Restore the terminal before any panic message is printed, so a crash never
/// leaves raw mode or mouse tracking enabled.
fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = execute!(std::io::stdout(), DisableMouseCapture);
        ratatui::restore();
        previous(info);
    }));
}
