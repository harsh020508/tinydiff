//! Gemini CLI: wrapped hooks in `~/.gemini/settings.json`.
//!
//! Gemini matchers are `"*"` and its timeout is milliseconds, not seconds.

use std::path::PathBuf;

use super::{
    install_wrapped_hooks, uninstall_wrapped_hooks, verify_wrapped, AdapterContext, AgentAdapter,
    AgentError, HookSpec, InstallReport, StdoutProtocol, VerifyStatus,
};

const EVENTS: [&str; 4] = ["SessionStart", "BeforeAgent", "BeforeTool", "SessionEnd"];

pub struct Gemini;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.gemini_dir().join("settings.json")
}

fn specs() -> Vec<HookSpec> {
    vec![
        HookSpec::new("SessionStart", "start")
            .matcher("*")
            .name("tinydiff")
            .timeout(2000),
        HookSpec::new("BeforeAgent", "turn-start")
            .matcher("*")
            .name("tinydiff")
            .timeout(2000),
        // Gemini's documented pre-tool hook; matcher is the shell tool name.
        HookSpec::new("BeforeTool", "cwd")
            .matcher("run_shell_command")
            .name("tinydiff-guard")
            .timeout(2000)
            .guard_push(),
        HookSpec::new("SessionEnd", "end")
            .matcher("*")
            .name("tinydiff")
            .timeout(2000),
    ]
}

impl AgentAdapter for Gemini {
    fn id(&self) -> &'static str {
        "gemini"
    }

    fn display_name(&self) -> &'static str {
        "Gemini CLI"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.gemini_dir().is_dir()
    }

    fn stdout_protocol(&self) -> StdoutProtocol {
        StdoutProtocol::EmptyJson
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
