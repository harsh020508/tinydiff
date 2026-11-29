# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in `tinydiff`, please do **not** open a public issue.
Instead, report it privately via GitHub Security Advisories on `harsh020508/tinydiff`.

## Design Guarantees

- `tinydiff` makes zero network calls at runtime and collects zero telemetry. A
  push only happens after the user confirms `P` in the rail.
- Hook scripts invoke `tinydiff signal` with `Stdio::null()` and write only the
  adapter's expected stdout protocol.
- JSON config edits create a `.tinydiff.bak` backup before modifying existing
  files and refuse to strip JSONC comments silently.
- Reverts are journaled under `.git/tinydiff/undo/` with mode `0600` on Unix.
- Push Lock's one-time allow file is mode `0600`, expires after 30 seconds and
  is removed by a drop guard on success, failure and panic.

## Push Lock: a guardrail, not a sandbox

Push Lock is defense in depth against an agent that ignores instructions. It is
not an operating-system security boundary and it cannot stop a determined
process with the same privileges as the user.

Layers, from strongest to weakest:

1. A managed `pre-push` hook in `.git/hooks/pre-push`. A confirmed `P` push
   mints a one-time nonce in `.git/tinydiff-push-allow`, passes
   `TINYDIFF_PUSH_TOKEN` only to that child, and deletes the file afterwards.
2. Agent pre-tool guards for Claude Code (`PreToolUse`), OpenCode
   (`tool.execute.before`), and Gemini/Qwen (`BeforeTool`). The guard sees
   through env assignments, wrappers such as `env`/`sudo`/`xargs`, nested
   `sh -c`/`eval` payloads, git aliases and `git submodule foreach`.
3. A temporary `git` shim prepended to `PATH` by `tinydiff run -- <agent>` for
   adapters without a documented pre-tool hook.

Known limits, stated honestly:

- A repository with a custom `core.hooksPath` never has its hook files edited.
  The marker, agent guard and shim still apply, and `tinydiff doctor` plus the
  rail footer say so. A pre-push hook the user installs elsewhere is not
  managed.
- `git push --no-verify` skips hooks. It is still blocked by the agent guard and
  the `tinydiff run` shim, but a shell outside those layers is not covered.
- Third-party API tools that push on the user's behalf (`gh pr create`,
  `gh repo sync`, hosting dashboards) do not invoke `git push` and are outside
  Push Lock's scope.
- Agents without a documented pre-tool hook are only covered by the managed
  hook and the `tinydiff run` shim. Running the agent directly, outside
  `tinydiff run`, leaves only the hook.
- The guard is deliberately conservative: a command that merely mentions a push
  (for example `echo "git push"`) is blocked. Unlock with `L` when that is too
  strict.
