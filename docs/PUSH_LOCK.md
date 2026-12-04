# Push Lock Architecture & Threat Model

Push Lock (`L` in the rail, or the `Push: Locked` pill) prevents coding agents from running unintended `git push` commands while allowing the human reviewer's explicit `P` -> `y` push inside `tinydiff`.

> **Design premise:** Push Lock is **defense in depth** against accidental or instruction-ignoring agent pushes. It is **not** an OS security sandbox against malicious code running with your user privileges.

## Enforcement Layers

```mermaid
flowchart TD
    Cmd["Agent runs push command"] --> L1{"Layer 1: Pre-tool Guard<br/>(Claude PreToolUse / OpenCode / Gemini / Qwen)"}
    Cmd -->|"via `tinydiff run -- <agent>`"| L2{"Layer 2: PATH `git` Shim<br/>(forwards raw argv)"}
    L1 -->|"allowed / no pre-tool hook"| L3{"Layer 3: Managed `pre-push` Hook<br/>(<git_common_dir>/hooks/pre-push)"}
    L2 -->|"allowed"| L3

    L1 -->|"locked + policy matches"| Block["Blocked (exit 2 / deny)"]
    L2 -->|"locked + policy matches"| Block
    L3 -->|"no valid 30s nonce"| Block

    Human["Human confirms `P` -> `y` in rail"] --> Token["Mint 30s nonce in<br/><git_common_dir>/tinydiff-push-allow<br/>+ TINYDIFF_PUSH_TOKEN"]
    Token --> L3
    L3 -->|"nonce matches & age < 30s"| Allow["Push proceeds; Drop removes allow file"]
```

### Layer 1: Pre-Tool Guard (`tinydiff guard push`)

Configured automatically by `tinydiff setup` for adapters with documented pre-tool hooks (Claude Code `PreToolUse`, OpenCode `tool.execute.before`, Gemini CLI / Qwen Code `BeforeTool`):

- Inspects shell strings across `VAR=val` prefixes, wrappers (`env`, `sudo`, `time`, `nice`, `command`, `nohup`, `xargs`), chained operators (`&&`, `||`, `;`, `|`), nested `sh -c` / `bash -lc` / `eval` / `python -c` / `node -e` payloads, inline `-c alias.*=push`, `$IFS` separators, simple shell variable expansions, and `git submodule foreach`.
- Rejects any command referencing `TINYDIFF_PUSH_TOKEN` or the removed `TINYDIFF_ALLOW_PUSH` env variable.
- Covered by an adversarial bypass corpus in `tests/push_lock_tests.rs`.

### Layer 2: Session `PATH` Shim (`tinydiff run -- <cmd>`)

For agents that only expose lifecycle hooks without pre-tool blocking (Codex, Copilot CLI, Cursor CLI, Droid, Cline, raw shells), `tinydiff run -- <cmd>` (and shorthand `tinydiff <agent>`) prepends a temporary directory with a `git` wrapper (`.cmd` on Windows, POSIX `sh` script on Unix):

- Forwards raw `argv` (`tinydiff guard push --agent shim -- "$@"`) so spaces and quotes inside flags like `git -C "my dir" push` preserve their boundaries.
- Cleaned up automatically when `PathShim` drops on exit.

### Layer 3: Fenced `pre-push` Hook

Stored in `<git_common_dir>/hooks/pre-push` so one lock state protects the main repository and every linked worktree:

- Wrapped in `# tinydiff:push-lock:v2:start` ... `# tinydiff:push-lock:v2:end` fences so existing user shell hooks remain intact.
- Safe under `set -u` (`#!/bin/sh -eu`) via `${VAR:-}` expansions.
- Non-POSIX-shell hooks (`#!/usr/bin/env python3`, `node`, `ruby`) and repositories with a custom `core.hooksPath` are **never modified** (`HookStatus::UnsupportedHook`, `HookStatus::CustomHooksPathPreserved`); layers 1 and 2 continue enforcing, and `tinydiff doctor` + the rail footer warn clearly.

## Branch & Remote Policies (`config.toml`)

By default (`protected_branches = []`, `protected_remotes = []`), Push Lock blocks all pushes while locked.

When either list in `~/.config/tinydiff/config.toml` is non-empty:

- Standard pushes to unprotected branches/remotes (for example a feature branch when `protected_branches = ["main", "release/*"]`) are permitted by the pre-tool guard, `PATH` shim, and `pre-push` hook delegation (`tinydiff guard pre-push`).
- Force pushes (`--force`, `--force-with-lease`, `--force-if-includes`, `-f`, `+refspec`) and ambiguous pushes stay blocked whenever Push Lock is on.

## Opt-In Destructive Command Guard (`S2`)

When `destructive_guard = true` is set in `config.toml` (or evaluated via `tinydiff guard destructive`), `tinydiff` also blocks high-blast-radius commands inside guarded agent tools and the `PATH` shim:

- `git reset --hard`
- `git clean -fd` / `-fdx` / `-df`
- `git checkout -- .` / `git checkout .`
- `git restore .` / `git restore --worktree .`
- `git push --force` (and `-f` / `--force-with-lease` / `+refspec`)
- `git branch -D`
- `rm -rf` targeting `/` or the repository root

## Known Limits

See [SECURITY.md](../SECURITY.md#push-lock-a-guardrail-not-a-sandbox) for the complete list of documented boundaries (non-shell hooks, custom `core.hooksPath`, runtime-constructed pushes inside interpreters, third-party hosting API CLIs like `gh`, and unguarded shell invocations passing `--no-verify`).
