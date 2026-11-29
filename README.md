# tinydiff

A slim, always-on terminal git diff rail that opens alongside CLI coding agents — inspect per-turn diffs, lock AI pushes, guard .env secrets, commit with Tab suggestions, recover reverts, and switch branches without leaving the terminal.

[![CI](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml/badge.svg)](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml)
[![Release](https://github.com/harsh020508/tinydiff/actions/workflows/release.yml/badge.svg)](https://github.com/harsh020508/tinydiff/actions/workflows/release.yml)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-93450a)
![License: MIT](https://img.shields.io/badge/license-MIT-3f6f4f)

[Install](#install) · [Why tinydiff](#why-tinydiff) · [Features](#features) · [Themes](#themes) · [Keybindings](#keybindings) · [Under the hood](#under-the-hood)

<!-- Replace this comment with assets/demo.gif or assets/demo.mp4 once recorded with `vhs assets/demo.tape`. -->
![tinydiff split-terminal preview](assets/hero-preview.png)

## Why tinydiff

CLI agents are fast; review is not. These are the problems developers keep reporting, and what tinydiff does about each one.

**Diffs scroll out of reach before you can read them.**
Agents write faster than terminal scrollback, so changes get rubber-stamped or pulled into an IDE to be read properly.
→ **Live diff rail** — keeps the current turn's hunks beside the agent, one row per change, while it works.
Sources: [r/ClaudeAI](https://www.reddit.com/r/ClaudeAI/comments/1w1atmj/anyone_using_claude_code_in_the_terminal_how_do/) · [r/ExperiencedDevs](https://www.reddit.com/r/ExperiencedDevs/comments/1y5bh5q/how_do_you_review_code_changes_that_claude_code/) · [r/ClaudeCode](https://www.reddit.com/r/ClaudeCode/comments/1vqun37/im_new_to_claude_code_and_am_baffled_by_the_way/) · [X @jeremytwei](https://x.com/jeremytwei/status/2015886793955229705) · [X @steipete](https://x.com/steipete/status/1956465968835915897) · [X @bcherny](https://x.com/bcherny/status/2007179861115511237)

**Agent rewind misses changes made through the shell.**
Built-in `/rewind` often ignores files edited by bash commands or subagents, leaving a half-reverted working tree.
→ **Turn rollback (`R`)** — snapshots every turn and restores the whole worktree, including shell edits, before you commit anything.
Sources: [r/ClaudeAI — rewind and bash](https://www.reddit.com/r/ClaudeAI/comments/1u8cgpc/claude_codes_rewind_isnt_an_undo_button_it_doesnt/) · [r/ClaudeAI — what rewind tracks](https://www.reddit.com/r/ClaudeAI/comments/1xjl1ue/before_you_trust_rewind_in_claude_code_check/)

**"Never push" in `CLAUDE.md` is not a lock.**
Agents push anyway, and route around naive deny patterns with `git -C`, wrappers or `--no-verify`.
→ **Push Lock (`L`)** — blocks agent pushes until you press `P` or unlock, and the guard sees through the same wrappers.
Sources: [r/ClaudeCode — agent pushed anyway](https://www.reddit.com/r/ClaudeCode/comments/1x5pm53/my_agent_pushed_to_git_after_i_told_it_not_to/) · [r/ClaudeCode — `git -C` bypass](https://www.reddit.com/r/ClaudeCode/comments/1x5tbps/your_deny_rule_for_git_push_doesnt_stop_git_c/) · [r/ClaudeCode — stopping unauthorized commits](https://www.reddit.com/r/ClaudeCode/comments/1sqtmjf/stop_commit_without_permission/)

**Unignored `.env` files reach staging.**
Secrets slip into commits when agents stage quickly and nobody reads the file list.
→ **`.env` guard** — asks before staging or committing an unignored `.env`, while letting `.env.example` and similar templates through.
Sources: [r/ClaudeAI — committing `.env`](https://www.reddit.com/r/ClaudeAI/comments/1ps32uj/just_claude_casually_wanting_to_commit_the_env/) · [r/ClaudeAI — `.env` default reads](https://www.reddit.com/r/ClaudeAI/comments/1lgudw2/security_claude_code_reads_env_files_by_default/) · [X @matthieunapoli](https://x.com/matthieunapoli/status/1990092916690501957)

**Branch and worktree cleanup interrupts the session.**
Switching branches or tidying agent worktrees by hand is error-prone mid-review.
→ **Branch picker (`b`)** — switches local branches and carries dirty changes with a `[y/N]` prompt instead of discarding them.
Sources: [r/ClaudeCode — worktree and branch cleanup](https://www.reddit.com/r/ClaudeCode/comments/1xmvmyk/the_scary_part_of_parallel_agents_in_worktrees_is/)

## Install

macOS and Linux:

```sh
curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | sh
```

Windows PowerShell:

```powershell
irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
```

Package managers:

```sh
brew install harsh020508/tap/tinydiff && tinydiff setup
npm i -g @tinydiff/cli && tinydiff setup
cargo install tinydiff && tinydiff setup
```

Building from crates.io needs Rust **1.88+**. `tinydiff setup` installs hook integrations for every agent it detects; `tinydiff setup --all` installs all adapters.

To try it without touching agent configs, wrap the agent:

```sh
tinydiff run -- claude
```

The wrapper opens the rail, adds a temporary `git` shim to the child `PATH` that blocks locked pushes, and removes both when the agent exits.

Other entry points: `tinydiff open` opens the rail now, `tinydiff undo --list` shows persisted reverts, `tinydiff doctor` validates installs and hooks, and `tinydiff uninstall` removes every managed hook.

### Everyday flow

1. Run your CLI coding agent normally. `tinydiff` opens beside it in a slim rail and tracks changes live.
2. Review hunks by clicking or pressing `↑↓`; press `a` to keep a change, `x` to undo it (`u` restores even across restarts), `m` then `S` to send notes back to the agent, or `R` to roll back the whole turn.
3. Press `g` to commit (hit `Tab` to accept the instant local commit message suggestion) and `P` then `y` to push. No raw git commands, no AI tokens.
4. Click `Push: Locked` or press `L` to block agents from pushing on their own.

## Features

The five problems above map to the sections below, in the order you meet them while working.

### Live diff rail and four review scopes

The rail follows the focused repository and agent, redraws on debounced filesystem events, and keeps one tab per recent repository. `Tab` cycles four scopes, which are also clickable pills in row two:

- `Turn` — changes since the latest shadow turn checkpoint.
- `Unreviewed` — unstaged worktree changes plus untracked files.
- `All (HEAD)` — every change relative to `HEAD`.
- `Last Commit` — `HEAD~1..HEAD` (or the root commit).

The rail clamps to a narrow width with `--width`, and `[`/`]` ask the multiplexer to resize the pane. Word-level diff highlighting, syntax tinting, wrap (`w`) and a one-line ticker (`z`) keep narrow columns readable.

### Shadow turn checkpoints, durable rollback and the revert journal

`s` writes a manual snapshot. `R` rolls the worktree back to the latest turn checkpoint through a temporary index and `refs/tinydiff/turns/*`, without rewriting `HEAD`, the real index or `git stash`; `u` restores the pre-rollback tree.

Each `x` revert is verified before it touches disk: the rail re-applies the captured pre-image with `git apply -R --check`, so a hunk that changed underneath the rail aborts with `file changed, refreshed` instead of corrupting the file. Before the write, the inverse patch is journaled to `.git/tinydiff/undo/` (mode `0600` on Unix). A fresh session can restore it with `u`, `tinydiff undo --list`, or `tinydiff undo --restore <id>`. The journal keeps the newest 50 entries and drops anything older than seven days.

### Multi-hunk review feedback to the agent

`m` attaches a note to the selected hunk, `M` clears the queue, and `S` sends a structured `@file:lines` prompt to the adjacent pane. Paste is bracketed and the rail never sends Enter, so the message waits in the agent's input box for confirmation. Without a multiplexer paste channel, the prompt goes to the clipboard.

### AI Push Lock

Click the `Push: Locked` / `Push: Open` pill in row two or press `L`. While locked, `tinydiff`:

- installs a fenced `pre-push` block in `.git/hooks/pre-push` and a marker in the git directory, so the worktree stays clean;
- rejects agent pushes from Claude Code (`PreToolUse`), OpenCode (`tool.execute.before`), and Gemini/Qwen (`BeforeTool`), and sees through env assignments, `env`/`sudo`/`xargs` wrappers, `sh -c`, `eval`, quoted payloads, git aliases and `git submodule foreach`;
- adds a temporary `git` shim to `PATH` for any agent launched through `tinydiff run`.

A confirmed `P` push still works: the rail mints a one-time nonce in `.git/tinydiff-push-allow`, passes `TINYDIFF_PUSH_TOKEN` only to its own `git push` child, and deletes the file on success, failure or panic. The legacy `TINYDIFF_ALLOW_PUSH=1` value is rejected. This is a guardrail against agent mistakes, not an OS sandbox: a custom `core.hooksPath`, `--no-verify` outside guarded shells, and third-party API tools such as `gh pr create` are documented limits in [SECURITY.md](SECURITY.md).

![Push Lock toggle states](assets/feature-push-lock.png)

### Stage, smart commit, push and the `.env` guard

`a` stages one hunk, `A` stages everything, `g` opens the commit prompt with a deterministic offline suggestion (Tab accepts it), and `P` asks for confirmation before a non-force push to the resolved upstream.

Before staging or committing, an unignored `.env`-style file triggers a `[y/N]` confirmation. `.env.example`, `.env.sample`, `.env.template` and `.env.dist` are treated as templates and never prompt.

### Safe local branch switching

`b` opens an inline numbered picker of local branches. A clean tree switches with `git switch`; a dirty tree offers a `[y/N]` carry prompt that switches with `--merge` instead of discarding edits.

![Commit suggestions, branch switcher and .env guard](assets/feature-workflow.png)

## Themes

The rail reads the paired agent's live theme and re-resolves it when the agent writes an atomic `/theme` change; `--theme terminal` uses OSC 11 detection for terminal-native colors. `tinydiff theme --explain` prints the resolved source, palette and watched paths, and the built-in presets cover the common OpenCode, Claude, Codex, Gemini and terminal palettes.

![Dark, Light, Claude and Everforest themes](assets/themes-showcase.png)

## Keybindings

| Key | Action |
| --- | --- |
| `↑↓` / `j k` / click | Move selection |
| `a` / `A` | Keep one hunk / keep all |
| `x` / `u` | Revert a hunk / undo the last revert (journal-backed) |
| `Tab` / `s` / `R` | Cycle scope / save checkpoint / roll back the turn |
| `m` / `S` / `M` | Note a hunk / send notes / clear notes |
| `g` then `Tab` | Commit with the ghost suggestion |
| `P` / `L` | Confirm push / toggle Push Lock |
| `b` | Switch local branch |
| `?` | Help overlay |

<details>
<summary>All keybindings and CLI commands</summary>

| Key | Action |
| --- | --- |
| `?` | Toggle help |
| `q` / `Ctrl+C` | Quit |
| `↑↓` / `j k` | Move selection |
| `←` / `→` | Pan unwrapped lines |
| `Enter` | Fold or unfold the selected file |
| `1`–`9` | Switch repository tab |
| mouse click | Select rows, scope pills, workflow pills, help |
| `Esc` | Clear toast and pan |
| `a` / `A` | Stage hunk / stage all |
| `x` | Revert selected hunk |
| `u` | Undo revert, turn rollback, or journal entry |
| `s` | Save a turn checkpoint |
| `R` | Roll back the latest turn checkpoint |
| `m` / `M` | Add/update a note / clear all notes |
| `S` | Send review notes to the agent pane |
| `c` / `C` | Copy the hunk / open the note prompt |
| `g` | Commit prompt (`Tab` accepts the suggestion) |
| `P` | Confirm push |
| `b` | Branch picker |
| `L` | Toggle Push Lock |
| `w` / `z` | Toggle wrap / ticker mode |
| `[` / `]` | Resize the rail pane |

```text
tinydiff [PATH] [--all] [--width COLS] [--follow] [--theme THEME] [--window-key KEY]
tinydiff setup [AGENT...] [--agents IDS] [--all]
tinydiff uninstall [AGENT...]
tinydiff doctor
tinydiff theme [--explain] [--agent AGENT] [PATH]
tinydiff run -- CMD...
tinydiff open [PATH]
tinydiff guard push --agent AGENT [--command CMD]
tinydiff undo [--list] [--restore ID]
tinydiff signal --agent AGENT --event EVENT [--dry-run]
```

</details>

## Supported agents and terminals

<details>
<summary>Agent coverage</summary>

| Agent | Hook integration | Push Lock coverage |
| --- | --- | --- |
| Claude Code | wrapped hooks in `~/.claude/settings.json` | `PreToolUse` guard + `pre-push` hook + run shim |
| OpenCode | ESM plugin at `~/.config/opencode/plugins/tinydiff.js` | `tool.execute.before` guard + `pre-push` hook + run shim |
| Gemini CLI | wrapped hooks in `~/.gemini/settings.json` | `BeforeTool` guard + `pre-push` hook + run shim |
| Qwen Code | wrapped hooks in `~/.qwen/settings.json` | `BeforeTool` guard + `pre-push` hook + run shim |
| Codex CLI | wrapped hooks in `~/.codex/hooks.json` | `pre-push` hook + run shim |
| GitHub Copilot CLI | flat hooks in `~/.copilot/hooks/tinydiff.json` | `pre-push` hook + run shim |
| Cursor CLI | flat hooks in `~/.cursor/hooks.json` | `pre-push` hook + run shim |
| Factory Droid | wrapped hooks in `~/.factory/settings.json` | `pre-push` hook + run shim |
| Cline CLI | executable `~/.cline/hooks/TaskStart` | `pre-push` hook + run shim |
| shell / tmux | shell hooks | `pre-push` hook + run shim |

</details>

<details>
<summary>Terminal support</summary>

| Terminal | Behaviour |
| --- | --- |
| tmux | auto-split, right rail, 38 columns |
| Windows Terminal | auto vertical split (also WSL), focus stays left |
| WezTerm | auto right split, 25% |
| Zellij | auto right pane |
| Kitty | auto vertical split, 25%, keeps focus |
| iTerm2 | auto vertical split |
| VS Code / Cursor, Ghostty, Apple Terminal, Alacritty | manual split with `tinydiff --follow` |

</details>

## Under the hood

- 100% local. No telemetry, no network calls; a push only happens after you confirm `P`.
- Pure Git CLI plumbing: zero `libgit2`, zero `syntect`, no bundled syntax database.
- The rail runs a non-blocking background worker; Git children get `GIT_TERMINAL_PROMPT=0`, so a missing credential never hangs the UI.
- Rust **1.88+**, no runtime dependencies beyond the small set in `Cargo.toml`.
- Measured stripped release binary: **1.76 MB**.
- **225 Rust tests** and **5 npm launcher tests** pass across Ubuntu, macOS, Windows and MSRV 1.88.

## Diagnostics

`tinydiff doctor` validates terminal split support, git and clipboard availability, every adapter's installed config and hook binary, each adapter's stdout protocol, theme mapping, Push Lock guard coverage per agent, and warns when a custom `core.hooksPath` bypasses the managed hook.

## Security

Push Lock is defense in depth, not a security boundary. Read the guarantees and the explicit limits in [SECURITY.md](SECURITY.md). Report vulnerabilities through GitHub Security Advisories, not public issues.

## Contributing

Development setup, the verification gate and theme generation are documented in [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT.
