//! Qwen Code: wrapped hooks in `~/.qwen/settings.json` (Gemini CLI fork).

use std::path::PathBuf;

use super::{
    install_wrapped_hooks, uninstall_wrapped_hooks, verify_wrapped, AdapterContext, AgentAdapter,
    AgentError, HookSpec, InstallReport, StdoutProtocol, VerifyStatus,
};

const EVENTS: [&str; 3] = ["SessionStart", "BeforeTool", "SessionEnd"];

pub struct Qwen;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.qwen_dir().join("settings.json")
}

fn specs() -> Vec<HookSpec> {
    vec![
        HookSpec::new("SessionStart", "start")
            .matcher("*")
            .name("tinydiff")
            .timeout(2000),
        // Qwen Code inherits Gemini CLI's pre-tool hook contract.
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

impl AgentAdapter for Qwen {
    fn id(&self) -> &'static str {
        "qwen"
    }

    fn display_name(&self) -> &'static str {
        "Qwen Code"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.qwen_dir().is_dir()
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
