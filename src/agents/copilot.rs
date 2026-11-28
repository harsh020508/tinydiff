//! GitHub Copilot CLI: a standalone hook file at
//! `~/.copilot/hooks/tinydiff.json`.
//!
//! Copilot loads every JSON file in the hooks directory, so the rail owns its
//! own file instead of merging into the user's settings. `command` is the
//! documented cross-platform fallback for `bash`/`powershell`.

use std::fs;
use std::path::PathBuf;

use super::{
    install_flat_hooks, read_json_object, uninstall_flat_hooks, verify_flat, AdapterContext,
    AgentAdapter, AgentError, FlatSpec, InstallReport, StdoutProtocol, VerifyStatus,
};

const EVENTS: [&str; 3] = ["sessionStart", "userPromptSubmitted", "sessionEnd"];

pub struct Copilot;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.path(".copilot/hooks/tinydiff.json")
}

fn specs() -> Vec<FlatSpec> {
    vec![
        FlatSpec::new("sessionStart", "start", true),
        FlatSpec::new("userPromptSubmitted", "turn-start", true),
        FlatSpec::new("sessionEnd", "end", true),
    ]
}

impl AgentAdapter for Copilot {
    fn id(&self) -> &'static str {
        "copilot"
    }

    fn display_name(&self) -> &'static str {
        "GitHub Copilot CLI"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.path(".copilot").is_dir()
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
        let path = config(ctx);
        let changed = uninstall_flat_hooks(&path, self.id(), &EVENTS)?;
        // This file exists only for tinydiff; remove it once it is just the
        // schema version, so uninstall leaves no stray hook file behind.
        if changed && path.exists() {
            let only_version = read_json_object(&path).is_ok_and(|root| {
                root.as_object()
                    .is_some_and(|object| object.keys().all(|key| key == "version"))
            });
            if only_version {
                let _ = fs::remove_file(&path);
            }
        }
        Ok(changed)
    }

    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus {
        verify_flat(&config(ctx), self.id(), &EVENTS)
    }
}
