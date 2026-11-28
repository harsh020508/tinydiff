//! Cursor CLI: flat camelCase hooks in `~/.cursor/hooks.json`, `"version": 1`.

use std::path::PathBuf;

use super::{
    install_flat_hooks, uninstall_flat_hooks, verify_flat, AdapterContext, AgentAdapter,
    AgentError, FlatSpec, InstallReport, StdoutProtocol, VerifyStatus,
};

const EVENTS: [&str; 3] = ["sessionStart", "beforeSubmitPrompt", "sessionEnd"];

pub struct Cursor;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.path(".cursor/hooks.json")
}

fn specs() -> Vec<FlatSpec> {
    vec![
        FlatSpec::new("sessionStart", "start", false),
        FlatSpec::new("beforeSubmitPrompt", "turn-start", false),
        FlatSpec::new("sessionEnd", "end", false),
    ]
}

impl AgentAdapter for Cursor {
    fn id(&self) -> &'static str {
        "cursor"
    }

    fn display_name(&self) -> &'static str {
        "Cursor CLI"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.path(".cursor").is_dir()
    }

    fn stdout_protocol(&self) -> StdoutProtocol {
        StdoutProtocol::EmptyJson
    }

    fn install(&self, ctx: &AdapterContext) -> Result<InstallReport, AgentError> {
        let path = config(ctx);
        let changed = install_flat_hooks(&path, self.id(), &ctx.binary, Some(1), &specs())?;
        Ok(InstallReport {
            id: self.id(),
            files: vec![path],
            changed,
            note: None,
        })
    }

    fn uninstall(&self, ctx: &AdapterContext) -> Result<bool, AgentError> {
        uninstall_flat_hooks(&config(ctx), self.id(), &EVENTS)
    }

    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus {
        verify_flat(&config(ctx), self.id(), &EVENTS)
    }
}
