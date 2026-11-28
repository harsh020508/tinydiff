//! OpenCode: an ESM plugin at `~/.config/opencode/plugins/tinydiff.js`.
//!
//! OpenCode 2 loads a plugin module and requires its default export to be a
//! definition with an `id` and a `setup(ctx)` (or an Effect). Setup subscribes
//! to the server's public event stream and spawns the signal fully detached with
//! ignored stdio, so the agent never waits on a pipe. Each event carries its own
//! `location.directory`, which becomes the child's working directory: OpenCode
//! does not run in the project folder, so the rail would otherwise look for a
//! repository in the wrong place.

use std::fs;
use std::path::PathBuf;

use super::{
    AdapterContext, AgentAdapter, AgentError, InstallReport, StdoutProtocol, VerifyStatus,
};

const MARKER: &str = "tinydiff-managed";

const PLUGIN: &str = r#"// tinydiff-managed
import { spawn } from "node:child_process";

// `directory` is the event's location, not OpenCode's own working directory.
const signal = (event, directory) => {
  try {
    const child = spawn("tinydiff", ["signal", "--agent", "opencode", "--event", event], {
      cwd: typeof directory === "string" && directory.length > 0 ? directory : undefined,
      detached: true,
      stdio: "ignore",
      windowsHide: true,
    });
    child.on("error", () => {});
    child.unref();
  } catch (_) {
    // A broken hook must never break the agent.
  }
};

const EVENTS = { "session.created": "start", "file.edited": "file", "session.deleted": "end" };
const activeTurns = new Set();
const lastTurnAt = new Map();
const TURN_DEBOUNCE_MS = 1000;

const emitTurnStart = (sessionId, directory) => {
  const key = typeof sessionId === "string" && sessionId.length > 0 ? sessionId : "__default__";
  const now = Date.now();
  const prev = lastTurnAt.get(key) ?? 0;
  if (activeTurns.has(key) || now - prev < TURN_DEBOUNCE_MS) return;
  activeTurns.add(key);
  lastTurnAt.set(key, now);
  signal("turn-start", directory);
};

export default {
  id: "tinydiff",
  setup(ctx) {
    const fallback = ctx?.location?.directory;
    // Covers sessions that already existed when the plugin loaded.
    signal("start", fallback);
    if (!ctx?.event?.subscribe) return;
    void (async () => {
      try {
        // No arguments: the signature differs across 2.x and everything else
        // about the stream is identical. Unknown event types are ignored below.
        for await (const event of ctx.event.subscribe()) {
          const dir = event.location?.directory ?? fallback;
          const kind = EVENTS[event?.type];
          if (typeof kind === "string") {
            signal(kind, dir);
            continue;
          }
          if (event?.type === "session.status") {
            const statusType = event.properties?.status?.type;
            const sid = event.properties?.sessionID ?? event.properties?.sessionId;
            if (statusType === "busy") {
              emitTurnStart(sid, dir);
            } else if (statusType === "idle") {
              activeTurns.delete(typeof sid === "string" && sid.length > 0 ? sid : "__default__");
            }
          } else if (event?.type === "session.idle") {
            const sid = event.properties?.sessionID ?? event.properties?.sessionId;
            activeTurns.delete(typeof sid === "string" && sid.length > 0 ? sid : "__default__");
          } else if (event?.type === "message.updated" && event.properties?.info?.role === "user") {
            const sid = event.properties?.info?.sessionID ?? event.properties?.info?.sessionId;
            emitTurnStart(sid, dir);
          }
        }
      } catch (_) {
        // A closed stream must never break the agent.
      }
    })();
  },
};
"#;

pub struct OpenCode;

fn config(ctx: &AdapterContext) -> PathBuf {
    ctx.opencode_dir().join("plugins/tinydiff.js")
}

fn is_ours(text: &str) -> bool {
    text.starts_with(&format!("// {MARKER}"))
}

impl AgentAdapter for OpenCode {
    fn id(&self) -> &'static str {
        "opencode"
    }

    fn display_name(&self) -> &'static str {
        "OpenCode"
    }

    fn detect(&self, ctx: &AdapterContext) -> bool {
        ctx.opencode_dir().is_dir()
    }

    fn stdout_protocol(&self) -> StdoutProtocol {
        StdoutProtocol::Empty
    }

    fn install(&self, ctx: &AdapterContext) -> Result<InstallReport, AgentError> {
        let path = config(ctx);
        let changed = fs::read_to_string(&path)
            .map(|existing| existing != PLUGIN)
            .unwrap_or(true);
        if changed {
            crate::session::write_atomic(&path, PLUGIN.as_bytes())?;
        }
        Ok(InstallReport {
            id: self.id(),
            files: vec![path],
            changed,
            note: Some("restart OpenCode to load the plugin".to_string()),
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
        fs::remove_file(path)?;
        Ok(true)
    }

    fn verify(&self, ctx: &AdapterContext) -> VerifyStatus {
        let path = config(ctx);
        match fs::read_to_string(&path) {
            Ok(text) if is_ours(&text) => VerifyStatus::Installed { path },
            Ok(_) => VerifyStatus::Invalid {
                path,
                reason: "plugin file exists but was not written by tinydiff".to_string(),
            },
            Err(_) => VerifyStatus::Missing,
        }
    }
}
