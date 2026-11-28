<div align="center">

# tinydiff

**A slim, always-on terminal git diff rail that opens automatically beside your CLI coding agent.**

[![CI](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-dea584?logo=rust&style=flat-square)
![Platforms](https://img.shields.io/badge/platforms-macOS%20%7C%20Linux%20%7C%20Windows-4b5563?style=flat-square)
![Binary size](https://img.shields.io/badge/binary-~1.7_MB-3b7a57?style=flat-square)
[![License](https://img.shields.io/badge/license-MIT-3b7a57?style=flat-square)](LICENSE)

<!-- Record the demo with `vhs assets/demo.tape`, save it as assets/demo.gif, then swap the hero <img> below for the GIF. -->
<img src="assets/hero-preview.svg" alt="Claude Code editing src/auth.ts on the left, with the tinydiff live diff rail on the right showing word-level changes and accept/revert hints" width="100%">

</div>

## Why I built this

> People keep asking how to review an agent's diff without leaving the terminal:
> ["how do you review what the AI changed without opening an IDE on the side?"](https://www.reddit.com/r/ClaudeAI/comments/1w1atmj/anyone_using_claude_code_in_the_terminal_how_do/) — 174 comments
> ["reviewing code changes written during a live session"](https://www.reddit.com/r/ExperiencedDevs/comments/1y5bh5q/how_do_you_review_code_changes_that_claude_code/) — 122 comments
> ["reviewing diffs without rubber-stamping them"](https://www.reddit.com/r/ClaudeCode/comments/1x80fas/how_do_you_actually_review_claude_codes_diffs/) — 69 comments

CLI agents edit faster than you can track, and running `git diff` after every tool call breaks flow. `tinydiff` opens beside your agent, follows you across projects and sessions, matches the agent's live theme, and lets you accept (`a`) or revert (`x`) a single hunk in one keypress—with full mouse selection and scrolling when you want it.

## Quickstart

No Rust required. Pick one:

1. **macOS / Linux — one command (installs + sets up hooks):**

   ```sh
   curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | sh
   ```

2. **Windows PowerShell — one command (installs + sets up hooks):**

   ```powershell
   irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
   ```

3. **npm / Cargo alternatives:**

   ```sh
   npm i -g @tinydiff/cli && tinydiff setup
   cargo install tinydiff && tinydiff setup
   ```

**Zero-hook trial** — no config files are touched; the rail opens beside any CLI agent:

```sh
tinydiff run -- claude
```

### Learn in 10 Seconds

| Key | Action |
| --- | --- |
| `↑↓` / mouse | Navigate; click a file to fold or unfold it |
| `a` | Accept the focused hunk |
| `x` / `u` | Revert the focused hunk / undo |
| `m` → `S` | Note a hunk, then send your notes to the agent |
| `?` | Open the in-app key guide |

`cd` into any repository and launch `claude`, `opencode`, `codex`, `gemini`, `qwen`, `cursor-agent`, `droid`, or `cline`—or wrap any other CLI agent with `tinydiff run -- <agent>`. In Windows Terminal, tmux, WezTerm, Zellij, Kitty, or iTerm2, the rail opens in a right-hand split and stays live.

Run `tinydiff` (or `tinydiff --follow` to track the repository your agent is editing) whenever you want to open it manually.

## Automatic live theme sync

<img src="assets/themes-showcase.svg" alt="Claude Code with tinydiff alongside in twelve themes, including GitHub Dark, a white GitHub Light theme, Catppuccin Mocha and Latte, Nord, Dracula, Tokyo Night, Gruvbox, Solarized and Everforest" width="100%">

No theme key, no setup. `tinydiff` reads the paired agent's live config and hot-reloads the rail when you switch `/theme` inside OpenCode, Claude Code, Codex, Gemini CLI, Qwen Code, Copilot, Cursor, Droid, Cline, or Aider. Shared presets resolve too—Everforest, Nord, Catppuccin, Gruvbox, Tokyo Night, Dracula, Rosé Pine, Solarized, Monokai, GitHub Dark—and `NO_COLOR` or explicit `system`/`ansi` is honored. Custom agents can also be registered in `~/.config/tinydiff/agents.toml`. (Note: if `~/.claude/themes/` did not exist when Claude Code started, Claude itself requires a restart to discover new theme files.)

Use `tinydiff --theme terminal` to inherit your terminal's real background via OSC 11, or `tinydiff theme --explain` to inspect the active palette and watched files.

## Why `tinydiff`?

| | **tinydiff** | `git diff` | lazygit | IDE diff panel |
| --- | --- | --- | --- | --- |
| Always-on live updates | Filesystem watcher + idle refresh | Re-run after every edit | Periodic refresh in a TUI | While the IDE has focus |
| Auto-opens beside CLI agents | 9 agent hooks + universal shell + `run` wrapper | No | No | No |
| Follows sessions & projects | `--follow`, MRU repo tabs | No | No | Per IDE window |
| Hunk review & turn rollback | Click/scroll, `a`/`x`/`u`, `m`/`S` feedback, `s`/`R` turn checkpoints | No | Hunk staging, keyboard-first | Mostly whole-file |
| Auto-matches agent theme | Live reload from agent config | No | Configurable | IDE theme only |
| Footprint | ~1.7 MB, no `libgit2` / `syntect` | Git itself | Separate Go binary | Full IDE install |

## Works out of the box with

<details>
<summary>Agent and terminal support</summary>

**Agents**

| Agent | Integration | Lifecycle |
| --- | --- | --- |
| OpenCode | `~/.config/opencode/plugins/tinydiff.js` | `session.created`, `file.edited`, `session.deleted` |
| Claude Code | `~/.claude/settings.json` | `SessionStart`, `CwdChanged`, `SessionEnd` |
| OpenAI Codex CLI | `~/.codex/hooks.json` | `SessionStart`, `SessionEnd` (approve once in `/hooks`) |
| Gemini CLI | `~/.gemini/settings.json` | `SessionStart`, `SessionEnd` |
| Qwen Code | `~/.qwen/settings.json` | `SessionStart`, `SessionEnd` |
| GitHub Copilot CLI | `~/.copilot/hooks/tinydiff.json` | `sessionStart`, `sessionEnd` |
| Cursor Agent CLI | `~/.cursor/hooks.json` | `sessionStart`, `sessionEnd` |
| Factory Droid | `~/.factory/settings.json` | `SessionStart`, `SessionEnd` |
| Cline CLI | `~/.cline/hooks/TaskStart` | `TaskStart` (chains an existing script) |
| Universal shell | zsh, bash, fish, PowerShell, tmux | prompt / `pane-focus-in` / agent command wrappers |
| Any other CLI agent | `tinydiff run -- <agent>` or `~/.config/tinydiff/agents.toml` | auto-launch + theme sync with zero hooks |
| Aider | universal shell wrapper | auto-launch, theme sync, auto-commit awareness; no dedicated hook adapter |

**Terminals**

| Terminal | Auto-split |
| --- | --- |
| Windows Terminal | Right vertical split; focus stays in the agent pane |
| tmux | `split-window -h -l 38` |
| WezTerm | Right split at 25% |
| Zellij | Right pane named `tinydiff` |
| Kitty | `--location=vsplit --bias=25` |
| iTerm2 | AppleScript vertical split; focus stays in the agent session |
| Any other TTY | Open a split and run `tinydiff --follow` |

Every merge is non-destructive and idempotent: unrelated hooks and JSON keys survive setup, a second setup adds nothing, and uninstall restores the file. Codex needs its one-time `/hooks` approval; OpenCode needs a restart to load the plugin.

</details>

## Keybindings

<details>
<summary>All keybindings</summary>

| Key | Action |
| --- | --- |
| `↑` / `↓`, `j` / `k` | Move selection, skipping separators |
| `Enter` | Fold / unfold the focused file |
| `a` | Accept the focused hunk into the index |
| `x` | Revert the focused hunk (asks `y` / `n`) |
| `u` | Undo the last revert or turn rollback |
| `s` | Save a shadow turn checkpoint (`refs/tinydiff/`) |
| `R` | Roll back the entire turn to the last checkpoint (confirm `[y/N]`) |
| `Tab` | Cycle scope: `Turn · Unreviewed · All · Commit` |
| `c` | Copy the hunk as `@path:range` plus its patch |
| `C` | Copy the hunk with a note |
| `m` | Add, edit, or delete (empty) a queued review comment on the hunk |
| `M` | Clear all queued review comments for the active repo |
| `S` | Send queued review comments to the adjacent agent pane (clipboard fallback, never presses Enter) |
| `1`–`4` | Switch MRU repo tabs (`--follow`) |
| `[` / `]` | Resize the split narrower / wider; Windows Terminal: `Alt+Shift+←` / `Alt+Shift+→` |
| `w` | Toggle line wrapping |
| `←` / `→` | Pan long lines |
| `z` | Fold the rail to a two-line ticker |
| `q` | Quit and remember this repo as dismissed |
| `?` | Toggle the compact in-app key guide |
| Click / wheel | Select or fold rows, click scope pills and repo tabs, scroll; click the footer `?` for help |

</details>

## Trust, diagnostics, clean uninstall

- **100% local and offline.** No network calls, no telemetry, no account. Diffs come from your local Git plumbing.
- **Read-only until you act.** The rail reads your Git state; it never mutates the worktree or index unless you press `a`, `x`, `u`, or `R`. Turn-start shadow checkpoints (`Turn` scope) live out of band under `refs/tinydiff/` without touching `HEAD` or your working tree.
- **Clean removal.** `tinydiff uninstall` removes only tinydiff's hooks and shell blocks; your own config survives.

Run `tinydiff doctor` for a one-pass check of terminal split support, adapter configs, the stdout contract, and hook latency:

```sh
tinydiff doctor
```

## Contributing

Issues and pull requests are welcome. The local gate is:

```sh
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
```

## License

MIT
