# Changelog

All notable changes to `tinydiff` will be documented in this file.

## [0.1.0] - 2026-11-29

### Review rail

- Live diff rail with Git plumbing discovery, word-level inline diffs, syntax
  tinting, debounced file watching and clickable rows.
- Four review scopes: `Turn`, `Unreviewed`, `All (HEAD)` and `Last Commit`,
  cycled with `Tab` or clicked in the header.
- Single-hunk accept (`a`), revert (`x`), undo (`u`), keep-all (`A`), and
  `@path:range` copy (`c`, `C`), plus `w` wrap and `z` ticker modes.
- Auto-opening terminal splits for tmux, Windows Terminal, WezTerm, Zellij,
  Kitty and iTerm2, plus `--follow` IPC for every other terminal.

### Checkpoints, review notes and reverts

- Shadow turn checkpoints under `refs/tinydiff/turns/*` with manual `s` saves,
  `R` turn rollback through `GIT_INDEX_FILE`, and `u` to undo the rollback.
- Multi-hunk review notes (`m`, `M`, `S`) sent as a bracketed-paste
  `@file:lines` prompt; the rail never presses Enter.
- Persistent revert journal under `.git/tinydiff/undo/` (mode `0600`),
  recoverable across restarts with `u`, `tinydiff undo --list` and
  `tinydiff undo --restore <id>`. Stale hunks abort with `file changed,
  refreshed` before anything is written.

### Git workflow

- Smart commit `g` with deterministic offline `Tab` message suggestions,
  explicit non-force push `P`, and inline local branch switching `b` with a
  carry-changes prompt for dirty trees.
- Unignored `.env` confirmation prompts, excluding `.env.example`, `.sample`,
  `.template` and `.dist`.

### Push Lock and guards

- Push Lock (`L` or the header pill) installs a fenced `pre-push` hook and a
  marker in the git directory. A confirmed `P` uses a short-lived one-time
  token instead of a permanent escape hatch.
- Hardened `tinydiff guard push` parsing for env assignments, wrappers, nested
  shells, quoted payloads, git aliases and `git submodule foreach`.
- Agent pre-tool guards for Claude Code, OpenCode, Gemini CLI and Qwen Code,
  plus a temporary `PATH` git shim under `tinydiff run -- <agent>`.
- `tinydiff doctor` reports per-agent guard coverage and warns about a custom
  `core.hooksPath`.

### Platform and packaging

- Adapters for OpenCode, Claude Code, Codex CLI, Gemini CLI, Qwen Code, GitHub
  Copilot CLI, Cursor CLI, Factory Droid, Cline CLI and shell/tmux hooks.
- Universal `tinydiff run -- <agent>` wrapper and custom agent configuration.
- Live theme engine with OSC 11 detection, `--theme terminal`, Claude
  `custom:<slug>` overrides, upstream OpenCode/Gemini palettes,
  `tinydiff theme --explain`, and filtered hot reload.
- `tinydiff open`, `tinydiff uninstall`, and npm platform packages for
  `darwin-arm64`, `darwin-x64`, `linux-arm64`, `linux-x64`, `win32-arm64` and
  `win32-x64`.
- One-command `tinydiff <agent>` launches the agent and rail together in one
  native terminal window, with `--here` in-place splits, trailing-argument
  forwarding, per-window focus keys, and `TINYDIFF_REPO` to pin a project when
  launched outside a Git checkout.
- Fixed live theme refresh so atomic agent `/theme` writes and OSC 11 terminal
  changes update the rail without stale palettes.
- Homebrew formula generation from release checksums.
