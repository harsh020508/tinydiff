<div align="center">

<img src="assets/banner.svg" alt="tinydiff: a live git diff rail for CLI coding agents" width="100%">

<br>

**A slim, always-on git diff rail that opens next to your CLI coding agent.**<br>
Review every change, stage hunks, commit, and lock pushes without leaving the terminal.

[![CI](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/harsh020508/tinydiff?display_name=tag&sort=semver)](https://github.com/harsh020508/tinydiff/releases/latest)
[![Stars](https://img.shields.io/github/stars/harsh020508/tinydiff?style=flat&color=e8a93a)](https://github.com/harsh020508/tinydiff/stargazers)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-dea584?logo=rust&logoColor=white)
![Platforms](https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-444)
[![License: MIT](https://img.shields.io/badge/license-MIT-3b7a57)](LICENSE)

[Quick start](#-quick-start) · [Features](#-features) · [Supported agents](#-supported-agents-and-terminals) · [Keybindings](#-keybindings) · [FAQ](#-faq)

</div>

<!-- TODO: Record the demo with `vhs assets/demo.tape`, save it as assets/demo.mp4, then replace the image below with the video. -->
<img src="assets/hero-preview.svg" alt="tinydiff beside an AI coding agent: the agent session on the left, the live diff rail on the right" width="100%">

## What is tinydiff?

CLI coding agents like Claude Code, Codex, Gemini CLI and OpenCode edit files fast. **tinydiff** is a small terminal app (a Rust TUI) that sits in a narrow pane beside the agent and shows exactly what changed, live. From the same pane you can accept or revert changes, commit, switch branches, and stop the agent from pushing.

It does not replace Git. It reads your repository and runs normal `git` commands for you.

## The problem it solves

<img src="assets/problem-solution.svg" alt="Without tinydiff you alt-tab and trust the agent's summary. With tinydiff you get a live rail, hunk review, Push Lock, a .env guard and one-key rollback." width="100%">

Reviewing agent edits usually means leaving the terminal, trusting the agent's own summary, or piecing changes together from raw `git diff`. These are real problems people hit:

- Reviewing agent diffs in a terminal split: [terminal diff review](https://www.reddit.com/r/ClaudeAI/comments/1w1atmj/anyone_using_claude_code_in_the_terminal_how_do/), [interpreting Claude Code diffs](https://www.reddit.com/r/ClaudeAI/comments/1krf5a5/interpreting_claude_code_diffs/).
- Keeping push and commit authority with the human: [agent pushed despite instructions](https://www.reddit.com/r/ClaudeCode/comments/1x5pm53/my_agent_pushed_to_git_after_i_told_it_not_to/), [why push deny rules can be bypassed](https://www.reddit.com/r/ClaudeCode/comments/1x5tbps/your_deny_rule_for_git_push_doesnt_stop_git_c/).
- Catching `.env` files before they are staged: [agent wanting to commit `.env`](https://www.reddit.com/r/ClaudeAI/comments/1ps32uj/just_claude_casually_wanting_to_commit_the_env/).
- Staying safe with parallel agents and branches: [worktree and branch state safety](https://www.reddit.com/r/ClaudeCode/comments/1xmvmyk/the_scary_part_of_parallel_agents_in_worktrees_is/).

## Quick start

**1. Install** (pick one):

```bash
curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | sh
```

<details>
<summary>Windows, Homebrew, npm and Cargo</summary>

```powershell
irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
```

```bash
brew install harsh020508/tap/tinydiff
npm install -g @tinydiff/cli
cargo install tinydiff
```

</details>

**2. Run it next to your agent:**

```bash
tinydiff run -- claude      # or: opencode, codex, gemini ...
```

**3. Review.** The rail opens beside the agent. Press `a` to accept a hunk, `g` to commit, `?` for help.

> `tinydiff run -- <agent>` needs no hooks. In terminals with a split API (Windows Terminal, tmux, WezTerm, Zellij, Kitty, iTerm2) the rail opens by itself. In any other terminal, run `tinydiff --follow` in a second pane.

Other commands:

```bash
tinydiff open        # open the rail in the current repository
tinydiff setup       # install hook integrations for detected agents
tinydiff doctor      # check hooks, terminal split support and the signal path
tinydiff uninstall   # remove installed hook integrations
```

## Features

### 1. Live diff rail

<img src="assets/feature-live-diff.svg" alt="Live diff rail with word-level highlights" width="100%">

The rail watches your repo and refreshes whenever a file changes. Files fold like an accordion, and changed words are highlighted inside each line, so you see what the agent really did.

### 2. Hunk-level review

<img src="assets/feature-review.svg" alt="Accept, revert and undo single hunks" width="100%">

Accept the good hunks with `a`, revert the bad ones with `x`, undo with `u`. Press `Tab` to cycle the scope between **Turn**, **Unreviewed**, **All** and **Commit**.

### 3. Checkpoints and one-key rollback

<img src="assets/feature-checkpoints.svg" alt="Turn checkpoints with one-key rollback" width="100%">

Each agent turn is saved as a Git-backed checkpoint under `refs/tinydiff/*`, kept apart from your normal staging. If a turn goes wrong, `R` rolls back to the latest checkpoint and `u` undoes the rollback.

### 4. Push Lock

<img src="assets/feature-push-lock.svg" alt="Push Lock blocks agent pushes until you confirm" width="100%">

Turn the lock on with `L`. While it is on, the agent can commit locally but cannot push. You push yourself with `P` and confirm with `y`. The header always shows whether the lock is on.

### 5. `.env` guard

<img src="assets/feature-env-guard.svg" alt="Warning before staging an unignored .env file" width="100%">

Before stage-all and commit, tinydiff looks for unignored `.env`-style files and asks you to confirm. Safe templates (`.env.example`, `.env.sample`, `.env.template`, `.env.dist`) are skipped.

### 6. Commit from the rail

<img src="assets/feature-commit.svg" alt="Commit prompt with an offline suggested message" width="100%">

`A` stages everything, `g` opens the commit prompt. tinydiff suggests a message from the staged paths, fully offline. `Tab` accepts it, or just type your own.

### 7. Branch switching

<img src="assets/feature-branch.svg" alt="Local branch switcher" width="100%">

Press `b` to list local branches and `Enter` to switch. If local edits block the switch, you get an explicit prompt to carry them over.

### 8. Themes that follow your agent

<img src="assets/themes-showcase.svg" alt="Themes follow the agent automatically" width="100%">

The theme is picked automatically from your agent's own config and your terminal colors, and it hot-reloads. Use `--theme terminal` to match your terminal, or run `tinydiff theme --explain` to see where the theme came from.

## Supported agents and terminals

<img src="assets/agents-terminals.svg" alt="Supported CLI agents and terminals" width="100%">

Built-in adapters cover Claude Code, OpenCode, Codex CLI, Gemini CLI, Qwen Code, GitHub Copilot CLI, Cursor CLI, Factory Droid and Cline CLI. Any other CLI agent works through `tinydiff run -- <command>`, and you can add your own in `~/.config/tinydiff/agents.toml`.

## Keybindings

Press `?` in the rail for the same list.

| Group | Key | Action |
|-------|-----|--------|
| Navigate | `↑` `↓` or `j` `k` | Move selection |
| | `Enter` | Fold or unfold a file |
| | `Tab` | Cycle scope: Turn, Unreviewed, All, Commit |
| | `w` / `z` | Toggle wrap / toggle compact mode |
| | `[` `]` | Resize supported split panes |
| Review | `a` | Accept (stage) the selected hunk |
| | `x` | Revert the selected hunk |
| | `u` | Undo the last hunk action or rollback |
| | `m` / `S` | Add a review note / send review notes |
| | `c` | Copy the selected diff |
| Checkpoints | `s` | Save a manual checkpoint |
| | `R` | Roll back to the latest turn checkpoint |
| Git | `A` | Stage all files, then prompt for commit |
| | `g` | Commit staged files |
| | `P` | Push (asks `[y/N]` first) |
| | `L` | Toggle Push Lock |
| | `b` | Switch local branch |
| Other | `?` | Help |
| | `q` | Quit |

## How it works

- **Live diff.** Reads Git state from the repo root and refreshes on filesystem events plus an idle safety interval. UI is [ratatui](https://ratatui.rs) and crossterm. Git calls are shell-outs to `git`.
- **Checkpoints.** Use Git refs under `refs/tinydiff/*` and a separate index path, so review state never mixes with your normal staging.
- **Push Lock.** `L` writes a `tinydiff-push-lock` marker in the Git directory and manages a fenced block in `pre-push` (when `core.hooksPath` is not custom). Agent hook guards block push commands while it is on. `TINYDIFF_ALLOW_PUSH=1` is set only for the explicit `P` push.
- **`.env` guard.** Scans for unignored `.env`-style files before stage-all and commit.
- **Commit suggestions.** A deterministic, offline suggestion built from staged or pending paths.

## Troubleshooting

Start with:

```bash
tinydiff doctor
tinydiff theme --explain
```

If `tinydiff run -- <agent>` starts the agent but no rail appears, your terminal probably has no split API. Use Windows Terminal, tmux, WezTerm, Zellij, Kitty or iTerm2 for auto-split, or run `tinydiff --follow` in a second pane. In VS Code, Cursor, Ghostty, Apple Terminal and Alacritty, open a second pane and run `tinydiff --follow`.

## FAQ

**Does it replace Git?** No. It reads your repo and runs normal `git` commands.

**Do I need to install hooks?** No. `tinydiff run -- <agent>` is a zero-hook wrapper. `tinydiff setup` adds hooks for deeper integration, and `tinydiff uninstall` removes them.

**Does it work with agents that are not listed?** Yes, through `tinydiff run -- <command>` or a custom entry in `agents.toml`.

**Can the agent still push?** Not while Push Lock is on. Only your own `P` plus `y` gets through.

## Contributing

Issues and pull requests are welcome. Keep changes small, preserve behavior, and add tests for regressions. Please also read [CONTRIBUTING.md](CONTRIBUTING.md) and [SECURITY.md](SECURITY.md).

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs on Ubuntu, macOS and Windows with Rust 1.88 (the MSRV).

## License

[MIT](LICENSE)

<div align="center">

If tinydiff saves you a bad push, consider giving it a star.

</div>
