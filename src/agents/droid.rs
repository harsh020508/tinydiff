//! Factory Droid: wrapped hooks under the `hooks` key of
//! `~/.factory/settings.json` (Droid's documented fallback when no
//! `hooks.json` exists). Only events Droid supports are registered.

use std::path::PathBuf;

use super::{
    install_wrapped_hooks, uninstall_wrapped_hooks, verify_wrapped, AdapterContext, AgentAdapter,
    AgentError, HookSpec, InstallReport, StdoutProtocol, VerifyStatus,
};

const EVENTS: [&str; 3] = ["SessionStart", "UserPromptSubmit", "SessionEnd"];

pub struct Droid;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.path(".factory/settings.json")
}

fn specs() -> Vec<HookSpec> {
    vec![
        HookSpec::new("SessionStart", "start")
            .name("tinydiff")
            .timeout(5),
        HookSpec::new("UserPromptSubmit", "turn-start")
            .name("tinydiff")
            .timeout(5),
        HookSpec::new("SessionEnd", "end")
            .name("tinydiff")
            .timeout(5),
    ]
}

impl AgentAdapter for Droid {
    fn id(&self) -> &'static str {
        "droid"
    }

    fn display_name(&self) -> &'static str {
        "Factory Droid"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.path(".factory").is_dir()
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
            note: None,
        })
    }

    fn uninstall(&self, ctx: &AdapterContext) -> Result<bool, AgentError> {
        uninstall_wrapped_hooks(&config(ctx), self.id(), &EVENTS)
    }

    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus {
        verify_wrapped(&config(ctx), self.id(), &EVENTS)
    }
}
