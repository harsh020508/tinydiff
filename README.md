# tinydiff

A slim, always-on terminal git diff rail that opens alongside CLI coding agents.

[![CI](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/harsh020508/tinydiff?display_name=tag&sort=semver)](https://github.com/harsh020508/tinydiff/releases/latest)
![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-dea584?logo=rust&logoColor=white)
![License](https://img.shields.io/badge/license-MIT-3b7a57)

<!-- TODO: Record the demo with `vhs assets/demo.tape`, save it as assets/demo.mp4, then replace the image below with the video. -->
![tinydiff side-by-side preview](assets/hero-preview.svg)

## Why

CLI coding agents edit files fast. Reviewing those edits usually means leaving the terminal, trusting the agent's summary, or reconstructing changes from raw `git diff`. A few real workflow problems that come up repeatedly:

- Reviewing agent diffs in a terminal split without leaving the CLI. [r/ClaudeAI — terminal diff review discussion](https://www.reddit.com/r/ClaudeAI/comments/1w1atmj/anyone_using_claude_code_in_the_terminal_how_do/) and [r/ClaudeAI — interpreting Claude Code diffs](https://www.reddit.com/r/ClaudeAI/comments/1krf5a5/interpreting_claude_code_diffs/).
- Keeping push and commit authority with the user, not the agent. [r/ClaudeCode — agent pushed to git despite instructions](https://www.reddit.com/r/ClaudeCode/comments/1x5pm53/my_agent_pushed_to_git_after_i_told_it_not_to/) and [r/ClaudeCode — why push deny rules can be bypassed](https://www.reddit.com/r/ClaudeCode/comments/1x5tbps/your_deny_rule_for_git_push_doesnt_stop_git_c/).
- Catching unignored `.env` files before staging or committing. [r/ClaudeAI — agent wanting to commit `.env` file](https://www.reddit.com/r/ClaudeAI/comments/1ps32uj/just_claude_casually_wanting_to_commit_the_env/).
- Switching branches or doing small commit/push steps without dropping into raw Git commands while the agent is still in the terminal. [r/ClaudeCode — worktree/branch cleanup & state safety](https://www.reddit.com/r/ClaudeCode/comments/1xmvmyk/the_scary_part_of_parallel_agents_in_worktrees_is/).

tinydiff is a small Rust TUI for that loop: it watches the repository, renders a narrow diff rail, and keeps review, stage, commit, push lock, and branch actions close to the agent session.

## Install

```bash
curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | sh
```

```powershell
irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
```

```bash
brew install harsh020508/tap/tinydiff
```

```bash
npm install -g @tinydiff/cli
```

```bash
cargo install tinydiff
```

Run it next to an agent:

```bash
tinydiff run -- claude
tinydiff run -- opencode
tinydiff run -- codex
tinydiff run -- gemini
```

Useful commands:

```bash
tinydiff open              # open the rail in the current repository
tinydiff doctor            # check hooks, terminal split support, and signal path
tinydiff uninstall         # remove installed hook integrations
```

`tinydiff run -- <agent>` sends a launch signal and then runs the agent. In terminals with split APIs (Windows Terminal, tmux, WezTerm, Zellij, Kitty, iTerm2), tinydiff can open the rail automatically. In a plain shell without split support, run `tinydiff --follow` in a second pane, or start from Windows Terminal with `wt -d . powershell -NoExit -Command "tinydiff run -- opencode.cmd"`.

## Everyday flow

```text
A / a      stage all or accept the selected hunk
g          commit staged files; Tab accepts the local suggestion
Enter      confirm commit message
P          push after an explicit [y/N] prompt
y          confirm push
L          toggle Push Lock
b          switch local branches
R / u      undo turn / undo last hunk action
```

The footer shows the next useful action when there is staged work (`N staged · g commit`) or commits ahead (`↑N · P push`). The `?` overlay contains the same key map at every supported width.

## How it works

- **Live diff rail.** tinydiff reads Git state from the repository root, renders a compact accordion diff, and refreshes on filesystem changes and an idle safety interval. The UI is ratatui/crossterm; Git calls are shell-outs to `git`.
- **Checkpoints and undo.** Review actions use Git-backed checkpoints/refs under `refs/tinydiff/*` and a separate index path where needed, so the rail can revert hunks or roll back a turn without mixing review state into normal staging.
- **Push Lock.** `L` writes a marker under the resolved Git directory (`tinydiff-push-lock`) and manages a fenced block in `pre-push` when `core.hooksPath` is not custom. Agent hook guards block push commands while the lock is on; tinydiff sets `TINYDIFF_ALLOW_PUSH=1` only for the explicit `P` push path.
- **`.env` guards.** Before stage-all/commit flows, tinydiff scans for unignored `.env`-style files (excluding `.env.example`, `.env.sample`, `.env.template`, `.env.dist`) and requires explicit confirmation.
- **Local commit suggestions.** `g` shows an offline deterministic suggestion from staged or pending paths. `Tab` or `Right` accepts it when the input is empty; typing replaces it.
- **Branch switch.** `b` lists local branches, switches with `git switch`, and can carry dirty work with an explicit confirmation when the normal switch is blocked by local changes.

![Push Lock toggle states](assets/push-lock-toggle.svg)

![Workflow actions: stage, commit suggestion, branch switch, .env guard](assets/workflow-actions.svg)

![Theme showcase](assets/themes-showcase.svg)

## Keybindings

| Key | Action |
|-----|--------|
| `↑`/`↓` or `j`/`k` | Move selection |
| `Enter` | Fold/unfold file |
| `Tab` | Cycle scope: Turn, Unreviewed, All, Commit |
| `a` | Accept/stage selected hunk |
| `A` | Stage all files, then prompt for commit |
| `g` | Commit staged files |
| `P` | Push with explicit confirmation |
| `L` | Toggle Push Lock |
| `b` | Switch local branch |
| `x` | Revert selected hunk |
| `u` | Undo last hunk action / undo turn rollback |
| `R` | Roll back to latest turn checkpoint |
| `s` | Save manual turn checkpoint |
| `m` / `S` | Add review note / send review notes |
| `c` | Copy selected diff |
| `[` / `]` | Resize supported split panes |
| `w` | Toggle wrap |
| `z` | Toggle ticker/compact mode |
| `?` | Toggle help |
| `q` | Quit |

## Supported agents and terminals

<details>
<summary>Agents</summary>

tinydiff can run beside Claude Code, OpenCode, Codex, Gemini CLI, and other CLI agents. `tinydiff run -- <agent>` is the zero-hook wrapper; `tinydiff setup` installs hook integrations for supported adapters.

</details>

<details>
<summary>Terminals</summary>

Auto-split is supported in Windows Terminal, tmux, WezTerm, Zellij, Kitty, and iTerm2. In VS Code/Cursor, Ghostty, Apple Terminal, Alacritty, or plain shells, open a second pane and run `tinydiff --follow`.

</details>

## Diagnostics

```bash
tinydiff doctor
tinydiff theme --explain
```

If `tinydiff run -- <agent>` starts the agent but no rail appears, the terminal likely has no split API. Use Windows Terminal/tmux/WezTerm/Zellij/Kitty/iTerm2 for auto-split, or run `tinydiff --follow` in a second pane.

## Contributing

```bash
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

CI runs on Ubuntu, macOS, Windows, and Rust 1.88 (MSRV). Keep changes small, preserve behavior, and add tests for regressions.

## License

[MIT](LICENSE)
