//! Command-line interface definition shared by the binary, completions, and
//! release-time man page generation.

use std::path::PathBuf;

use clap::{CommandFactory, Parser, Subcommand};

use crate::agents::SignalEvent;

#[derive(Debug, Parser)]
#[command(
    name = "tinydiff",
    version,
    bin_name = "tinydiff",
    about = "Narrow live diff rail for terminal coding agents",
    before_help = "Quick start (no setup needed):\n  \
        tinydiff claude      open one window with your agent + the rail\n  \
        tinydiff opencode\n  \
        tinydiff codex\n  \
        tinydiff gemini\n\n  \
        tinydiff --here claude   split inside this terminal instead\n\n\
        Commands: setup, open, run, doctor, theme, config, turns, export, completions, guard, undo, signal, uninstall"
)]
pub struct Cli {
    /// Repository path (defaults to the current directory)
    #[arg(value_name = "PATH")]
    pub path: Option<PathBuf>,

    /// Open in the All (HEAD) scope
    #[arg(long)]
    pub all: bool,

    /// Split the rail into this terminal (`tinydiff --here`); the agent
    /// shorthand reads the same flag as `tinydiff <agent> --here`
    #[arg(long)]
    pub here: bool,

    /// Clamp the rail to this many columns (34-48 recommended)
    #[arg(long, value_name = "COLS")]
    pub width: Option<u16>,

    /// Follow the focused repository and open MRU repo tabs
    #[arg(long)]
    pub follow: bool,

    /// Window key shared by every pane of one terminal (set by the launcher)
    #[arg(long, value_name = "KEY")]
    pub window_key: Option<String>,

    /// Override the resolved theme (`auto`, `terminal`, or a preset name)
    #[arg(long, value_name = "THEME")]
    pub theme: Option<String>,

    /// Agent id to pair with, so the rail loads that agent's theme on frame 1
    #[arg(long, value_name = "AGENT")]
    pub agent: Option<String>,

    #[command(subcommand)]
    pub command: Option<Command>,
}

impl Cli {
    /// Build the underlying `clap::Command` for completions and man pages.
    pub fn command() -> clap::Command {
        <Self as CommandFactory>::command()
    }
}

#[derive(Debug, Subcommand)]
pub enum Command {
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
        /// Print the config diff that would be applied, without writing
        #[arg(long)]
        dry_run: bool,
    },
    /// Remove hook integrations
    Uninstall {
        /// Agent ids (all adapters when empty)
        agents: Vec<String>,
    },
    /// Validate configs, the signal contract and terminal support
    Doctor {
        /// Write a telemetry-free redacted diagnostic bundle file
        #[arg(
            long,
            num_args = 0..=1,
            default_missing_value = "tinydiff-doctor-bundle.txt",
            value_name = "PATH"
        )]
        bundle: Option<PathBuf>,
    },
    /// Inspect resolved theme, provenance, and watched paths
    Theme {
        /// Print agent, config source, palette, and watch list
        #[arg(long)]
        explain: bool,
        /// Agent id to inspect (defaults to active focus.json or shell)
        #[arg(long, value_name = "AGENT")]
        agent: Option<String>,
        /// Repository path (defaults to current directory)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
    /// Universal wrapper: launch any CLI agent with zero hooks (`tinydiff run -- <cmd>`)
    Run {
        /// Split inside this terminal instead of opening a separate window
        #[arg(long)]
        here: bool,
        /// Agent command and arguments (`--` is optional)
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            required = true,
            value_name = "CMD"
        )]
        command: Vec<String>,
    },
    /// Open the rail now in this repository (clears any `q` dismissal)
    Open {
        /// Repository path (defaults to the current directory)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
    /// Agent hook entry point: block AI pushes while Push Lock is on
    Guard {
        /// Operation to guard (`push`, `pre-push`, or `destructive`)
        #[arg(value_name = "KIND")]
        kind: String,
        /// Adapter id, e.g. claude or opencode
        #[arg(long, value_name = "AGENT")]
        agent: String,
        /// Command to inspect instead of reading a hook payload from stdin
        #[arg(long, value_name = "CMD")]
        command: Option<String>,
        /// Remote name for `pre-push` hook evaluation
        #[arg(long, value_name = "REMOTE")]
        remote: Option<String>,
        /// Structured argv from the `git` shim (`guard push --agent shim -- <git args>`);
        /// keeps argument boundaries that a flattened command string loses
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            value_name = "ARG"
        )]
        args: Vec<String>,
    },
    /// List or restore persisted revert journal entries
    Undo {
        /// Print the journal entries (newest first)
        #[arg(long)]
        list: bool,
        /// Restore one journal entry by id
        #[arg(long, value_name = "ID")]
        restore: Option<String>,
    },
    /// Inspect optional configuration (`~/.config/tinydiff/config.toml`)
    Config {
        /// Print the resolved configuration as TOML
        #[arg(long)]
        print: bool,
        /// Resolve per-agent overrides for this agent id
        #[arg(long, value_name = "AGENT")]
        agent: Option<String>,
    },
    /// Inspect or roll back shadow turn checkpoints
    Turns {
        /// List turn checkpoints (newest first)
        #[arg(long)]
        list: bool,
        /// Roll back the working tree to a checkpoint oid prefix or ref
        #[arg(long, value_name = "ID")]
        rollback: Option<String>,
        /// Repository path (defaults to the current directory)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
    /// Export diffs and review metadata (`md`, `patch`, or `json`)
    Export {
        /// Diff scope (`turn`, `unreviewed`, `staged`, `all`, `last-commit`)
        #[arg(long, default_value = "unreviewed", value_parser = parse_scope_arg)]
        scope: crate::git::Scope,
        /// Output format (`md`, `patch`, or `json`)
        #[arg(long, value_enum, default_value_t = crate::export::ExportFormat::Md)]
        format: crate::export::ExportFormat,
        /// Repository path (defaults to the current directory)
        #[arg(value_name = "PATH")]
        path: Option<PathBuf>,
    },
    /// Generate shell completion scripts (`bash`, `zsh`, `fish`, `powershell`, `elvish`)
    Completions {
        /// Target shell
        #[arg(value_enum, value_name = "SHELL")]
        shell: clap_complete::Shell,
    },
    /// Hook entry point (stdout is protocol-sensitive)
    Signal {
        /// Adapter id, e.g. claude or gemini
        #[arg(long)]
        agent: String,
        /// Lifecycle event: start, launch, turn-start, cwd, file, end
        #[arg(long, default_value = "cwd", value_parser = parse_event)]
        event: SignalEvent,
        /// Validate without launching or writing state
        #[arg(long)]
        dry_run: bool,
    },
}

fn parse_event(value: &str) -> Result<SignalEvent, String> {
    SignalEvent::parse(value).ok_or_else(|| {
        format!("unknown event `{value}` (start, launch, turn-start, cwd, file, end)")
    })
}

fn parse_scope_arg(value: &str) -> Result<crate::git::Scope, String> {
    crate::config::parse_scope(value).ok_or_else(|| {
        format!("unknown scope `{value}` (turn, unreviewed, staged, all, last-commit)")
    })
}
