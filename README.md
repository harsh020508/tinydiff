# tinydiff

A slim, always-on terminal git diff rail that opens alongside CLI coding agents — inspect per-turn diffs, lock AI pushes, guard `.env` secrets, commit with `Tab` suggestions, recover reverts, and switch branches without leaving the terminal.

[![CI](https://img.shields.io/github/actions/workflow/status/harsh020508/tinydiff/ci.yml?branch=main&style=flat&label=CI)](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/harsh020508/tinydiff?style=flat)](https://github.com/harsh020508/tinydiff/releases)
[![Rust 1.88+](https://img.shields.io/badge/rust-1.88%2B-orange?style=flat)](https://www.rust-lang.org/)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue?style=flat)](LICENSE)
[![Platform](https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-6e7681?style=flat)](#install)

[Why tinydiff](#why-tinydiff) · [Features](#features) · [Themes](#themes) · [Install](#install) · [Quick start](#quick-start) · [Keybindings](#keybindings) · [Agents & Terminals](#supported-agents-and-terminals) · [Under the hood](#under-the-hood)

![tinydiff showcase — live diff rail beside CLI coding agent, @file:lines notes, 3-layer AI Push Lock, and theme sync](assets/demo.gif)

---

## Why tinydiff

> Writing code with CLI agents is the fast part now. Reviewing, rolling back, and containing what they touch inside the terminal is still the messy part.

I hit a few of these walls myself while using CLI coding agents, and kept seeing developers run into the exact same problems across Reddit and X. Rather than juggling raw `git` commands, IDE windows, and fragile prompt rules, I built `tinydiff` — a slim terminal rail that sits right beside your agent and fixes five recurring failure modes:

| The problem | How `tinydiff` fixes it |
| :--- | :--- |
| **Diffs vanish into scrollback**<br>Agents edit multiple files faster than a terminal can show them, pushing you to either rubber-stamp changes or open an IDE just to read a diff.<br><sub>[r/ClaudeAI](https://www.reddit.com/r/ClaudeAI/comments/1w1atmj/anyone_using_claude_code_in_the_terminal_how_do/) · [r/ExperiencedDevs](https://www.reddit.com/r/ExperiencedDevs/comments/1y5bh5q/how_do_you_review_code_changes_that_claude_code/) · [r/ClaudeCode](https://www.reddit.com/r/ClaudeCode/comments/1vqun37/im_new_to_claude_code_and_am_baffled_by_the_way/) · [X @jeremytwei](https://x.com/jeremytwei/status/2015886793955229705) · [X @steipete](https://x.com/steipete/status/1956465968835915897) · [X @bcherny](https://x.com/bcherny/status/2007179861115511237)</sub> | **Live side-by-side diff rail**<br>Pins this turn's hunks right next to the agent (`Turn` · `Unreviewed` · `Staged` · `All (HEAD)` · `Last Commit`). Keep (`a`), unstage/undo (`x`/`u`), mark reviewed (`r`), or queue `@file:lines` notes (`m` → `S`) without leaving the terminal. |
| **`/rewind` misses shell side effects**<br>Built-in agent rewind skips files changed by bash commands or subagents, leaving a half-reverted working tree.<br><sub>[r/ClaudeAI — rewind & bash](https://www.reddit.com/r/ClaudeAI/comments/1u8cgpc/claude_codes_rewind_isnt_an_undo_button_it_doesnt/) · [r/ClaudeAI — what rewind tracks](https://www.reddit.com/r/ClaudeAI/comments/1xjl1ue/before_you_trust_rewind_in_claude_code_check/)</sub> | **Shadow Git turn rollback (`R`)**<br>Snapshots the real working tree under `refs/tinydiff/*` without touching `HEAD`, `.git/index`, or `git stash`. `R` restores shell edits and untracked files cleanly; `u` recovers reverts even after a restart. |
| **"Never push" in `CLAUDE.md` is not a lock**<br>Agents ignore written rules and slip past naive deny lists via `git -C`, shell wrappers, aliases, or `--no-verify`.<br><sub>[r/ClaudeCode — pushed anyway](https://www.reddit.com/r/ClaudeCode/comments/1x5pm53/my_agent_pushed_to_git_after_i_told_it_not_to/) · [r/ClaudeCode — `git -C` bypass](https://www.reddit.com/r/ClaudeCode/comments/1x5tbps/your_deny_rule_for_git_push_doesnt_stop_git_c/) · [r/ClaudeCode — unauthorized commits](https://www.reddit.com/r/ClaudeCode/comments/1sqtmjf/stop_commit_without_permission/)</sub> | **Multi-layer AI Push Lock (`L`)**<br>Blocks agent pushes across a one-time-token `pre-push` hook, hardened pre-tool guard, and `PATH` git shim (`tinydiff run`), while your own confirmed `P` push still goes through. |
| **Unignored `.env` files slip into commits**<br>When moving fast with AI staging, local secrets can hit the index before anyone reads `git status`.<br><sub>[r/ClaudeAI — committing `.env`](https://www.reddit.com/r/ClaudeAI/comments/1ps32uj/just_claude_casually_wanting_to_commit_the_env/) · [r/ClaudeAI — default reads](https://www.reddit.com/r/ClaudeAI/comments/1lgudw2/security_claude_code_reads_env_files_by_default/) · [X @matthieunapoli](https://x.com/matthieunapoli/status/1990092916690501957)</sub> | **Pre-stage & pre-commit `.env` guard**<br>Prompts `[y/N]` before staging (`A`) or committing (`g`) any unignored `.env` / `.env.*` file, while letting safe templates like `.env.example` pass untouched. |
| **Branch juggling breaks review flow**<br>Switching branches or carrying dirty edits by hand mid-session is tedious and easy to botch across agent worktrees.<br><sub>[r/ClaudeCode — worktree cleanup](https://www.reddit.com/r/ClaudeCode/comments/1xmvmyk/the_scary_part_of_parallel_agents_in_worktrees_is/)</sub> | **Safe in-rail branch picker (`b`)**<br>Lists local branches in place and gates dirty-tree carryover (`git switch --merge`) behind an explicit `[y/N]` prompt—never force-resetting uncommitted work. |

---

## Features

### Live diff rail & five review scopes

The rail tracks the focused repository and agent automatically, redraws on debounced filesystem events, and keeps numbered tabs (`1`–`4`) for recent repositories. Press `Tab` or click the row-two pills to switch scopes:

- **Turn** — changes since the latest shadow turn checkpoint.
- **Unreviewed** — unstaged worktree changes plus untracked files.
- **Staged** — index changes relative to `HEAD` (`x` unstages a single hunk back to the worktree).
- **All (HEAD)** — every change relative to `HEAD`.
- **Last Commit** — `HEAD~1..HEAD` (or the root commit).

Jump directly between hunks (`n`/`p`), files (`f`/`F`), noted hunks (`@`), or unreviewed files (`U`), filter paths live with `/` (`Esc` clears), and mark reviewed hunks persistently with `r`. Clamp width with `--width`, resize the multiplexer pane with `[` / `]`, and keep narrow rails readable with word-level highlights, lightweight syntax tinting, line wrap (`w`), and one-line ticker mode (`z`).

### Shadow turn checkpoints, durable rollback & revert journal

- **Whole-turn checkpoints (`s` / `R` / `u`):** `s` captures a manual snapshot; `R` rolls back or opens an inline checkpoint picker across attributed turns via a temporary `GIT_INDEX_FILE` and `refs/tinydiff/turns/*` without touching `HEAD`, `.git/index`, or `git stash`. Pressing `u` restores the pre-rollback tree; `tinydiff turns --list` and `tinydiff turns --rollback <id>` expose the same history on the CLI.
- **Race-safe hunk reverts (`x`):** Before writing to disk, `tinydiff` verifies the target hunk against the current file with `git apply -R --check`. If the agent edited the file underneath the rail, it aborts with `file changed, refreshed` instead of corrupting the file.
- **Persistent revert journal:** Every `x` revert writes its inverse patch (including full untracked file contents) to `.git/tinydiff/undo/` (`0600` on Unix) before modifying disk. Even after closing or restarting the rail, recover reverts via `u`, `tinydiff undo --list`, or `tinydiff undo --restore <id>` (keeps the newest 50 entries, prunes anything older than 7 days).

### Multi-hunk review feedback to the agent

Press `m` to attach a note to any hunk across multiple files (`M` clears the queue), then press `S` to dispatch a structured `@file:lines` review prompt straight into the adjacent agent pane. Paste is bracketed and `tinydiff` **never sends Enter**, so the feedback waits in the agent's input box for your review. Outside a supported multiplexer, `S` copies the prompt to your clipboard.

### AI Push Lock (`L`)

Click the `Push: Locked` / `Push: Open` pill in row two or press `L`. While locked, `tinydiff` enforces three layers:

- **Managed Git hook:** Installs a fenced `pre-push` block in the repository's shared `.git/hooks/pre-push` — the same file for every linked worktree — and stores lock state in the common git directory (leaving `git status` clean).
- **Hardened pre-tool guard:** Blocks agent pushes in Claude Code (`PreToolUse`), OpenCode (`tool.execute.before`), and Gemini/Qwen (`BeforeTool`), seeing through leading `VAR=val` assignments, `env`/`sudo`/`xargs` wrappers, `sh -c`/`eval`, quoted payloads, git aliases, and `git submodule foreach`.
- **Session `PATH` shim:** Wraps `git` in a temporary directory for any agent launched through `tinydiff run`, and forwards the real argv (quoted paths included) to the guard.

Your own confirmed `P` push inside the rail still works: `tinydiff` mints a short-lived one-time nonce in `.git/tinydiff-push-allow` (`0600`), passes `TINYDIFF_PUSH_TOKEN` only to its own `git push` child process, and removes the file immediately on success, failure, or panic. The legacy `TINYDIFF_ALLOW_PUSH=1` value is rejected.

> **Scope note:** Push Lock is a defense-in-depth guardrail against agent mistakes, not an OS sandbox. Optional branch/remote scoping (`protected_branches`, `protected_remotes`) and opt-in destructive-command blocking (`destructive_guard`) can be configured in `~/.config/tinydiff/config.toml` (`tinydiff config --print`). Custom `core.hooksPath` repos, non-shell `pre-push` hooks, `--no-verify` outside guarded shells, and third-party API CLIs such as `gh pr create` are documented in [docs/PUSH_LOCK.md](docs/PUSH_LOCK.md) and [SECURITY.md](SECURITY.md).

![Push Lock toggle states — Push: Locked vs Push: Open](assets/feature-push-lock.png)

### Stage, smart commit (`Tab` suggestions), push & secret guard

- `a` stages one hunk; `A` stages all changes (`x` unstages one hunk in the `Staged` scope).
- `g` opens the inline commit prompt with a deterministic, offline commit message suggestion — hit `Tab` to accept and `Enter` to commit.
- `P` previews the target branch and commit count and requires `[y/N]` confirmation before running a non-force push.
- **Secret & `.env` safety check:** Before `A` stages or `g` commits, any unignored `.env`, `.env.*`, `.pem`, `.key`, private key header, or common API token pattern (AWS, GitHub, Slack, Stripe) triggers an explicit `[y/N]` confirmation. Safe templates (`.env.example`, `.env.sample`, `.env.template`, `.env.dist`) pass without nagging.

### Safe local branch switching (`b`)

Press `b` to open an inline numbered picker of local branches. Clean working trees switch immediately with `git switch`; dirty working trees show an explicit `[y/N]` prompt to carry edits with `git switch --merge` rather than discarding uncommitted work.

![Commit suggestions, branch switcher, and .env guard](assets/feature-workflow.png)

---

## Themes

`tinydiff` reads the paired agent's active theme and updates live when the agent writes an atomic `/theme` change. Use `--theme terminal` for OSC 11 terminal-native colors, choose accessibility presets (`high-contrast`, `high-contrast-light`, `monochrome`), or set `NO_COLOR=1` for reverse-video monochrome rendering. Run `tinydiff theme --explain` to inspect the resolved palette, source, and watched paths. Built-in presets cover common OpenCode, Claude, Codex, Gemini, and terminal palettes.

![OpenCode Dark, GitHub Light, Claude Dark, and Everforest themes](assets/themes-showcase.png)

---

## Install

Install the binary, then jump straight to [Quick start](#quick-start) — there is nothing else to configure. The installers only place the binary on `PATH`; pass `--setup` (`-Setup` on Windows) if you also want agent hooks wired up.

**macOS / Linux**

```sh
# newest release
curl -fsSL https://github.com/harsh020508/tinydiff/releases/latest/download/install.sh | sh

# or pin the installer and the binary to one release
curl -fsSL https://github.com/harsh020508/tinydiff/releases/download/v0.1.1/install.sh | sh
```

**Windows (PowerShell)**

```powershell
# newest release
irm https://github.com/harsh020508/tinydiff/releases/latest/download/install.ps1 | iex

# or pin the installer and the binary to one release
irm https://github.com/harsh020508/tinydiff/releases/download/v0.1.1/install.ps1 | iex
```

Both installers accept an explicit version (`sh -s -- --version v0.1.1`,
`-Version v0.1.1`). The installer and the archive come from the same release, so
the pinned URL can never install a binary newer than the script you read.

**Homebrew** (macOS and Linux)

```sh
brew install harsh020508/tap/tinydiff
```

**From source** (`cargo` requires Rust `1.88+`)

```sh
cargo install --path .   # or: cargo install tinydiff, once the crate is published
```

`@tinydiff/cli` and `tinydiff` on crates.io are not published in this release;
use the script installers above or `cargo install --path .` from a checkout
until the registry tokens are configured.

### Verify what you download

Every archive is published with a `.sha256` file and a Sigstore build-provenance
attestation. The installers check the checksum always, and also verify the
attestation when `gh` is on `PATH`. To check a download yourself:

```sh
gh attestation verify tinydiff-x86_64-unknown-linux-gnu.tar.gz --repo harsh020508/tinydiff
sha256sum -c tinydiff-x86_64-unknown-linux-gnu.tar.gz.sha256
```

The attestation binds the archive to the GitHub Actions release workflow that
built it (`gh attestation verify` prints the workflow, commit and signer), so a
compromised release would have to compromise the repository's OIDC identity too.

---

## Quick start

One command opens a single new terminal window with your agent on the left and the rail on the right. No `tinydiff setup`, no config file, no prompt rules:

```sh
tinydiff claude
tinydiff opencode
tinydiff codex
tinydiff gemini
```

Every supported agent works the same way — `qwen`, `copilot`, `cursor`, `droid`, `cline` — and trailing arguments are forwarded to the agent (`tinydiff claude --resume`). They use the current directory by default; set `TINYDIFF_REPO` to an absolute project path to open that same project from any terminal, even outside a Git checkout.

Already sitting in the pane you want to keep? Split it in place instead:

```sh
tinydiff --here opencode
```

`tinydiff --here` on its own splits just the rail into the current terminal.

The rail reads that agent's own theme on the first frame, guards unignored `.env` files, and enforces Push Lock for the session. It also injects a temporary `PATH` git shim while the agent runs, then removes it when the agent exits.

Wrapping a command that has no adapter still works:

```sh
tinydiff run -- <cmd>
```

### Optional: auto-open without the prefix

`tinydiff setup` is only needed if you want the rail to appear when you run `claude` or `opencode` directly instead of typing `tinydiff` in front, or if you want permanent `PreToolUse` / `BeforeTool` hooks. It wires hooks for every coding agent it detects (`--all` installs every adapter).

Preview first with `--dry-run`: it prints the exact config diff (unified, per file) and writes nothing. The preview runs the real installer against a sandboxed copy of your config, so it cannot describe a change the real run would not make. `tinydiff uninstall` is the inverse: it removes only its own entries and restores each file byte-for-byte when you have not edited it since, leaving a `.tinydiff.bak` backup of the original.

```sh
tinydiff setup --all --dry-run   # show the diff, write nothing
tinydiff setup --all             # apply it
tinydiff uninstall               # remove it again
```

### Everyday flow

1. **Start your agent** — `tinydiff <agent>` opens the window; the rail follows the turn live as files change.
2. **Review hunks** — scroll (`↑`/`↓`) or click: `a` keeps a hunk, `x` reverts it, `u` restores it, `m` → `S` sends review notes back to the agent, and `R` rolls back the full turn.
3. **Commit & push** — `g` opens the commit prompt (`Tab` accepts the offline suggestion); `P` → `y` pushes cleanly.
4. **Lock pushes** — press `L` or click the `Push: Locked` pill in row two to keep agents from pushing mid-task.

---

## Keybindings

| Key | Action |
| :--- | :--- |
| `↑` `↓` / `j` `k` / click | Move selection |
| `a` / `A` | Keep one hunk / keep all changes |
| `x` / `u` | Revert hunk / undo revert or rollback (journal-backed) |
| `Tab` / `s` / `R` | Cycle scope / save checkpoint / roll back turn |
| `m` / `S` / `M` | Note hunk / send notes to agent / clear notes |
| `g` then `Tab` | Commit with offline ghost suggestion |
| `P` / `L` | Confirm push / toggle AI Push Lock |
| `b` | Switch local branch |
| `?` | Toggle help overlay |

<details>
<summary>All keybindings and CLI commands</summary>

### Full keymap

| Key | Action |
| :--- | :--- |
| `?` | Toggle help overlay |
| `q` / `Ctrl+C` | Quit |
| `↑` `↓` / `j` `k` | Move selection |
| `n` / `p` | Jump to next / previous hunk |
| `f` / `F` | Jump to next / previous file |
| `r` / `U` | Toggle hunk reviewed mark / jump next unreviewed file |
| `@` | Jump to next hunk with a review note |
| `/` | Live path filter (`Esc` clears) |
| `←` / `→` | Pan unwrapped lines |
| `Enter` | Fold or unfold selected file |
| `1`–`4` | Switch repository tab |
| Mouse click | Select rows, scope pills, workflow pills, help |
| `Esc` | Clear toast / reset pan / close prompt |
| `a` / `A` | Stage hunk / stage all |
| `x` | Revert selected hunk (or unstage in `Staged` scope) |
| `u` | Undo revert, turn rollback, or journal entry |
| `s` | Save manual turn checkpoint |
| `R` | Roll back turn checkpoint (opens picker when multiple exist) |
| `m` / `M` | Add or edit hunk note / clear all notes |
| `S` | Send queued review notes to agent pane |
| `c` / `C` | Copy hunk / open note prompt |
| `g` | Commit prompt (`Tab` accepts ghost suggestion) |
| `P` | Confirm non-force push |
| `b` | Local branch picker |
| `L` | Toggle AI Push Lock |
| `w` / `z` | Toggle wrap / one-line ticker mode |
| `[` / `]` | Resize rail pane |

### CLI reference

```sh
tinydiff [PATH] [--all] [--width COLS] [--follow] [--theme THEME] [--agent ID] [--window-key KEY]
tinydiff --here
tinydiff <AGENT> [ARGS...] [--here]
tinydiff run [--here] [--] CMD...
tinydiff setup [AGENT...] [--agents IDS] [--all] [--dry-run]
tinydiff uninstall [AGENT...]
tinydiff doctor [--bundle [PATH]]
tinydiff config --print [--agent AGENT]
tinydiff turns [--list] [--rollback ID] [PATH]
tinydiff export [--scope SCOPE] [--format md|patch|json] [PATH]
tinydiff completions SHELL
tinydiff theme [--explain] [--agent AGENT] [PATH]
tinydiff open [PATH]
tinydiff guard <push|pre-push|destructive> --agent AGENT [--command CMD] [--remote REMOTE] [-- ARGS...]
tinydiff undo [--list] [--restore ID]
tinydiff signal --agent AGENT --event EVENT [--dry-run]
```

</details>

---

## Supported agents and terminals

<details>
<summary>Agent coverage (9 coding agents + shell/tmux)</summary>

| Agent | Hook integration | Push Lock coverage |
| :--- | :--- | :--- |
| **Claude Code** | Wrapped hooks in `~/.claude/settings.json` | `PreToolUse` guard + `pre-push` hook + `run` shim |
| **OpenCode** | ESM plugin at `~/.config/opencode/plugins/tinydiff.js` | `tool.execute.before` guard + `pre-push` hook + `run` shim |
| **Gemini CLI** | Wrapped hooks in `~/.gemini/settings.json` | `BeforeTool` guard + `pre-push` hook + `run` shim |
| **Qwen Code** | Wrapped hooks in `~/.qwen/settings.json` | `BeforeTool` guard + `pre-push` hook + `run` shim |
| **Codex CLI** | Wrapped hooks in `~/.codex/hooks.json` | `pre-push` hook + `run` shim |
| **GitHub Copilot CLI** | Flat hooks in `~/.copilot/hooks/tinydiff.json` | `pre-push` hook + `run` shim |
| **Cursor CLI** | Flat hooks in `~/.cursor/hooks.json` | `pre-push` hook + `run` shim |
| **Factory Droid** | Wrapped hooks in `~/.factory/settings.json` | `pre-push` hook + `run` shim |
| **Cline CLI** | Executable `~/.cline/hooks/TaskStart` | `pre-push` hook + `run` shim |
| **Shell / tmux** | Shell hooks | `pre-push` hook + `run` shim |

</details>

<details>
<summary>Terminal split support</summary>

| Terminal | Behaviour |
| :--- | :--- |
| **tmux** | Auto-split right rail, 38 columns |
| **Windows Terminal** | Auto vertical split (including WSL), focus stays left |
| **WezTerm** | Auto right split, 25% |
| **Zellij** | Auto right pane |
| **Kitty** | Auto vertical split, 25%, keeps focus |
| **iTerm2** | Auto vertical split |
| **VS Code / Cursor, Ghostty, Apple Terminal, Alacritty** | Manual split with `tinydiff --follow` |

</details>

---

## Under the hood

- **100% local & offline:** Zero telemetry, zero external LLM calls; network traffic only happens when you confirm `P`.
- **Pure Git CLI plumbing:** No `libgit2`, no `syntect`, no bundled syntax database.
- **Non-blocking worker:** Git commands run off the UI thread with `GIT_TERMINAL_PROMPT=0` so missing credentials never freeze the rail.
- **Lean single binary:** Release builds use `opt-level = "z"`, full LTO, one codegen unit, `strip` and `panic = "abort"`, so the shipped binary stays a single small file.
- **Verified cross-platform:** Rust tests plus the npm launcher tests run on Ubuntu, macOS, and Windows in CI, with MSRV `1.88` checked on Linux.

See [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) for the module map and threading model, and [docs/PUSH_LOCK.md](docs/PUSH_LOCK.md) for the Push Lock threat model.

## Diagnostics

Run `tinydiff doctor` to check terminal split support, `git` and clipboard availability, installed agent configs and hook binaries, adapter stdout protocols, theme resolution, per-agent Push Lock coverage, and warnings when a custom `core.hooksPath` bypasses the managed `pre-push` hook. Run `tinydiff doctor --bundle [PATH]` to generate a telemetry-free diagnostic file with home/repository paths and tokens scrubbed for bug reports.

## Security

Push Lock is defense in depth, not a hard security boundary. See [SECURITY.md](SECURITY.md) for exact guarantees, known limits, and private vulnerability reporting via GitHub Security Advisories.

## Contributing

Development setup, local verification gates, and theme generation are documented in [CONTRIBUTING.md](CONTRIBUTING.md).

## License

MIT — see [LICENSE](LICENSE).
