# tinydiff

**A slim, always-on git diff rail that opens next to your CLI coding agent.**
Watch every change as it happens. Accept, revert, commit and lock pushes without leaving the terminal.

[![CI](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/harsh020508/tinydiff?display_name=tag&sort=semver)](https://github.com/harsh020508/tinydiff/releases/latest)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-dea584?logo=rust&logoColor=white)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b7a57)](LICENSE)

<!-- TODO: Record the demo with `vhs assets/demo.tape`, save it as assets/demo.gif, then replace the image below with it. -->
![tinydiff next to Claude Code](assets/hero-claude-code.svg)

## Why

Coding agents edit files fast. Checking their work usually means leaving the terminal, trusting the agent's summary, or piecing changes together from `git diff`. tinydiff fixes that with a narrow pane that shows exactly what changed, live, right beside the agent.

It also covers the things people worry about with agents: **pushes you didn't approve**, **secrets getting committed**, and **a bad turn you can't undo**.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | sh
```

<details>
<summary>Windows, Homebrew, npm, Cargo</summary>

```powershell
irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
```

```bash
brew install harsh020508/tap/tinydiff
npm install -g @tinydiff/cli
cargo install tinydiff
```

</details>

## Use

```bash
tinydiff run -- claude     # also: opencode, codex, gemini, or any CLI agent
```

The rail opens beside your agent. Press `?` for help.

In tmux, WezTerm, Zellij, Kitty, iTerm2 and Windows Terminal it opens by itself. In any other terminal, run `tinydiff --follow` in a second pane.

## What you get

| Feature | Key | What it does |
|---|---|---|
| **Live diff** | | Refreshes on every file change, with word-level highlights and syntax colors |
| **Hunk review** | `a` / `x` / `u` | Accept, revert or undo one hunk at a time |
| **Scopes** | `Tab` | Switch between Turn, Unreviewed, All and Commit views |
| **Rollback** | `R` / `s` | Undo a whole bad agent turn from a Git-backed checkpoint, or save one by hand |
| **Push Lock** | `L` / `P` | Agents can commit but not push. You push with `P`, then confirm |
| **`.env` guard** | | Asks before staging or committing unignored `.env` files |
| **Commit** | `A` / `g` | Stage all and commit, with an offline suggested message (`Tab` accepts) |
| **Branches** | `b` | Switch local branches, optionally carrying your edits |
| **Themes** | | Matches your agent's theme and terminal colors automatically |

## Works with

Claude Code, OpenCode, Codex CLI, Gemini CLI, Qwen Code, GitHub Copilot CLI, Cursor CLI, Factory Droid and Cline CLI have built-in adapters. Anything else works through `tinydiff run -- <command>`, or add your own in `~/.config/tinydiff/agents.toml`.

## Keybindings

| Key | Action |
|---|---|
| `↑` `↓` / `j` `k` | Move |
| `Enter` | Fold or unfold a file |
| `Tab` | Cycle scope |
| `a` / `A` | Accept hunk / stage all, then commit |
| `x` / `u` | Revert hunk / undo |
| `g` / `P` | Commit / push (asks `[y/N]`) |
| `L` | Toggle Push Lock |
| `b` | Switch branch |
| `R` / `s` | Roll back turn / save checkpoint |
| `m` / `S` | Add review note / send notes |
| `c` | Copy selected diff |
| `w` / `z` | Toggle wrap / compact mode |
| `[` `]` | Resize split panes |
| `?` / `q` | Help / quit |

## Commands

```bash
tinydiff open        # open the rail in this repo
tinydiff setup       # install hook integrations
tinydiff doctor      # check hooks, terminal support and signals
tinydiff theme --explain
tinydiff uninstall   # remove hooks
```

If the agent starts but no rail appears, your terminal has no split API. Run `tinydiff --follow` in a second pane.

## How it works

- Reads Git state from the repo root and refreshes on file changes. UI is [ratatui](https://ratatui.rs). Git calls are plain `git` commands.
- Checkpoints live under `refs/tinydiff/*`, separate from your normal staging.
- Push Lock writes a marker in the Git directory, manages a fenced `pre-push` block, and uses agent hooks to block pushes. Only your `P` push is allowed through.

## Contributing

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs on Ubuntu, macOS and Windows with Rust 1.88. Keep changes small and add tests for regressions. See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[MIT](LICENSE)
