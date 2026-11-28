//! Codex CLI: wrapped hooks in `~/.codex/hooks.json`.
//!
//! Codex has no cwd-change hook, so only `SessionStart` and `SessionEnd` are
//! registered; the rail follows filesystem events for everything in between.

use std::path::PathBuf;

use super::{
    install_wrapped_hooks, uninstall_wrapped_hooks, verify_wrapped, AdapterContext, AgentAdapter,
    AgentError, HookSpec, InstallReport, StdoutProtocol, VerifyStatus,
};

const EVENTS: [&str; 3] = ["SessionStart", "UserPromptSubmit", "SessionEnd"];

pub struct Codex;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.codex_dir().join("hooks.json")
}

fn specs() -> Vec<HookSpec> {
    vec![
        HookSpec::new("SessionStart", "start")
            .name("tinydiff")
            .with_command_windows(),
        HookSpec::new("UserPromptSubmit", "turn-start")
            .name("tinydiff")
            .with_command_windows(),
        HookSpec::new("SessionEnd", "end")
            .name("tinydiff")
            .with_command_windows(),
    ]
}

impl AgentAdapter for Codex {
    fn id(&self) -> &'static str {
        "codex"
    }

    fn display_name(&self) -> &'static str {
        "Codex CLI"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.codex_dir().is_dir()
    }

    fn stdout_protocol(&self) -> StdoutProtocol {
        StdoutProtocol::Empty
    }

    fn install(&self, ctx: &AdapterContext) -> Result<InstallReport, AgentError> {
        let path = config(ctx);
        let changed = install_wrapped_hooks(&path, self.id(), &ctx.binary, &specs())?;
        Ok(InstallReport {
            id: self.id(),
            files: vec![path],
            changed,
            note: Some("approve the hook once in Codex `/hooks`".to_string()),
        })
    }

    fn uninstall(&self, ctx: &AdapterContext) -> Result<bool, AgentError> {
        uninstall_wrapped_hooks(&config(ctx), self.id(), &EVENTS)
    }

    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus {
        verify_wrapped(&config(ctx), self.id(), &EVENTS)
    }
}
