//! Claude Code: wrapped hooks in `~/.claude/settings.json`.
//!
//! `WorktreeCreate` is deliberately never registered: it changes Claude's
//! worktree behaviour and would break the user's setup.

use std::path::PathBuf;

use super::{
    install_wrapped_hooks, uninstall_wrapped_hooks, verify_wrapped, AdapterContext, AgentAdapter,
    AgentError, HookSpec, InstallReport, StdoutProtocol, VerifyStatus,
};

const EVENTS: [&str; 5] = [
    "SessionStart",
    "CwdChanged",
    "UserPromptSubmit",
    "SessionEnd",
    "PreToolUse",
];

pub struct Claude;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.claude_dir().join("settings.json")
}

fn specs() -> Vec<HookSpec> {
    vec![
        HookSpec::new("SessionStart", "start")
            .name("tinydiff")
            .timeout(5)
            .with_command_windows(),
        HookSpec::new("CwdChanged", "cwd")
            .name("tinydiff")
            .timeout(5)
            .with_command_windows(),
        HookSpec::new("UserPromptSubmit", "turn-start")
            .name("tinydiff")
            .timeout(5)
            .with_command_windows(),
        HookSpec::new("SessionEnd", "end")
            .name("tinydiff")
            .timeout(5)
            .with_command_windows(),
        HookSpec::new("PreToolUse", "cwd")
            .matcher("Bash")
            .name("tinydiff-guard")
            .timeout(5)
            .guard_push(),
    ]
}

impl AgentAdapter for Claude {
    fn id(&self) -> &'static str {
        "claude"
    }

    fn display_name(&self) -> &'static str {
        "Claude Code"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.claude_dir().is_dir()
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
