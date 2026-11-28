//! Cline CLI: an executable `~/.cline/hooks/TaskStart`.
//!
//! If the user already had a `TaskStart` script it is preserved beside ours as
//! `TaskStart.tinydiff-chain` and invoked first, so Cline's existing automation
//! keeps running. Uninstall restores the original script byte for byte.

use std::fs;
use std::path::PathBuf;

use super::{
    signal_command, AdapterContext, AgentAdapter, AgentError, InstallReport, StdoutProtocol,
    VerifyStatus,
};

const MARKER: &str = "# tinydiff-managed";

pub struct Cline;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.path(".cline/hooks/TaskStart")
}

fn chain_path(ctx: &AdapterContext) -> PathBuf {
    ctx.path(".cline/hooks/TaskStart.tinydiff-chain")
}

fn script(binary: &std::path::Path) -> String {
    let command = signal_command(binary, "cline", "turn-start");
    format!(
        "#!/usr/bin/env sh\n{MARKER}\n\
         [ -x \"$(dirname \"$0\")/TaskStart.tinydiff-chain\" ] && \\\n\
         \"$(dirname \"$0\")/TaskStart.tinydiff-chain\" \"$@\" </dev/null >/dev/null 2>&1 &\n\
         {command} </dev/null >/dev/null 2>&1 &\n\
         exit 0\n"
    )
}

fn is_ours(text: &str) -> bool {
    text.contains(MARKER)
}

#[cfg(unix)]
fn make_executable(path: &std::path::Path) -> Result<(), AgentError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
    Ok(())
}

#[cfg(not(unix))]
fn make_executable(_path: &std::path::Path) -> Result<(), AgentError> {
    Ok(())
}

impl AgentAdapter for Cline {
    fn id(&self) -> &'static str {
        "cline"
    }

    fn display_name(&self) -> &'static str {
        "Cline CLI"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.path(".cline").is_dir()
    }

    fn stdout_protocol(&self) -> StdoutProtocol {
        StdoutProtocol::EmptyJson
    }

    fn install(&self, ctx: &AdapterContext) -> Result<InstallReport, AgentError> {
        let path = config(ctx);
        let chain = chain_path(ctx);
        if let Ok(existing) = fs::read_to_string(&path) {
            if !is_ours(&existing) && !chain.exists() {
                fs::copy(&path, &chain)?;
                make_executable(&chain)?;
            }
        }
        let wanted = script(&ctx.binary);
        let changed = fs::read_to_string(&path)
            .map(|existing| existing != wanted)
            .unwrap_or(true);
        if changed {
            crate::session::write_atomic(&path, wanted.as_bytes())?;
            make_executable(&path)?;
        }
        Ok(InstallReport {
            id: self.id(),
            files: vec![path],
            changed,
            note: None,
        })
    }

    fn uninstall(&self, ctx: &AdapterContext) -> Result<bool, AgentError> {
        let path = config(ctx);
        let Ok(existing) = fs::read_to_string(&path) else {
            return Ok(false);
        };
        if !is_ours(&existing) {
            return Ok(false);
        }
        let chain = chain_path(ctx);
        if chain.exists() {
            fs::remove_file(&path)?;
            fs::rename(&chain, &path)?;
            make_executable(&path)?;
        } else {
            fs::remove_file(&path)?;
        }
        Ok(true)
    }

    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus {
        let path = config(ctx);
        match fs::read_to_string(&path) {
            Ok(text) if is_ours(&text) => VerifyStatus::Installed { path },
            Ok(_) => VerifyStatus::Missing,
            Err(_) => VerifyStatus::Missing,
        }
    }
}
