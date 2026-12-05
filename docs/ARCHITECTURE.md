# `tinydiff` Architecture

`tinydiff` is a single-binary terminal UI diff rail designed around three invariants:

1. **Zero network / zero telemetry** — no background network connections or crash telemetry; the only network action is `git push` when the user explicitly confirms `P`.
2. **Non-blocking UI loop** — Git commands and filesystem watching run off the UI thread so slow disks or missing credentials never freeze rendering (`GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `LC_ALL=C`).
3. **Agent-agnostic plumbing** — lifecycle hooks emit protocol-safe JSON/exit codes via `tinydiff signal` and guard commands via `tinydiff guard`.

## Runtime Data Flow

```mermaid
flowchart LR
    Agent["Coding Agent<br/>(Claude / OpenCode / Codex / Gemini / ...)"] -->|"hook or `run` shim"| Signal["`tinydiff signal`<br/>+ `guard`"]
    Signal -->|"shadow tree snapshot"| Ckpt["`checkpoint`<br/>refs/tinydiff/turns/*"]
    Signal -->|"atomic write"| Session["`session`<br/>focus.json + dismissal lock"]
    Signal -->|"detached split (Stdio::null)"| Launcher["`launcher`<br/>tmux / WT / WezTerm / Zellij / Kitty / iTerm2"]

    Session -->|"focus poll"| UI["UI Thread (`app::App` + `ui`)"]
    FS["`watcher`<br/>notify debounced events"] -->|"Event::Refresh"| UI
    ThemeFS["Theme watcher"] -->|"Event::ThemeChanged"| UI

    UI -->|"JobAction"| Worker["Worker Thread (`event::worker`)"]
    Worker -->|"crate::gitcmd"| Git["`git::Repo`"]
    Worker -->|"JobOutput"| UI
```

## Module Map

| Path | Responsibility |
| :--- | :--- |
| `src/main.rs`, `src/cli.rs` | Clap CLI surface, subcommand dispatch, terminal setup/restore (`B5`), panic restore hook |
| `src/app/mod.rs` | Accordion diff state, scroll/selection/wrapping, MRU tabs, focus polling, navigation (`n`/`p`/`f`/`F`/`U`/`@`/`r`) |
| `src/app/prompt.rs` | Bottom prompt state machine (`StageAll`, `CommitMessage`, `ConfirmPush`, `ConfirmRevert`, `ConfirmRollback`, `BranchPicker`, `ConfirmCarryBranch`, `.env` guards, `Search`, `Note`, `ReviewComment`) |
| `src/gitcmd.rs` | Single shared `git` `Command` builder (`GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `LC_ALL=C`, `core.quotepath=false`, `DIFF_OPTIONS`) |
| `src/git/` | Read/write Git plumbing split into `repo.rs`, `scopes.rs`, `diff_parse.rs`, `push.rs`, `commit_suggest.rs` |
| `src/patch.rs` | Single-hunk patch extraction + verified `git apply` (`-R --check`), staging, unstaging, and durable `.git/tinydiff/undo/` journal |
| `src/checkpoint.rs` | Shadow working-tree checkpoints under `refs/tinydiff/turns/*` via temporary `GIT_INDEX_FILE` |
| `src/push_lock/` | Per-repo Push Lock split into `marker.rs` (common git dir resolution), `hook.rs` (fenced POSIX `pre-push`), `token.rs` (30s one-time nonce), and `guard.rs` (command/argv analyzer + branch/remote policy + opt-in destructive guard) |
| `src/launcher/` | Terminal detection (`detect.rs`), multiplexer split/resize/send drivers (`tmux.rs`, `wezterm.rs`, `kitty.rs`, `zellij.rs`, `windows.rs`), and `PATH` git shim (`shim.rs`) |
| `src/agents/` | Adapter registry, atomic JSON/JSONC/shell config patching with `.tinydiff.bak` backups, `setup --dry-run`, `doctor`, and `doctor --bundle` redaction |
| `src/signal.rs` | Fast-path hook entry point (`--dry-run`, stdout protocol per adapter, session attribution) |
| `src/theme.rs`, `src/theme/generated.rs` | Live theme resolution from agent configs + OSC 11 probing + `NO_COLOR`/high-contrast support |
| `src/config.rs` | Optional `~/.config/tinydiff/config.toml` parser, glob matcher, per-agent overrides, `config --print` |
| `src/secrets.rs` | Offline regex-free secret & key pattern scanner for `.env`, `.pem`, `.key`, AWS/GitHub/Slack/Stripe tokens |
| `src/review.rs`, `src/reviewed.rs` | Multi-hunk review note queue (`@file:lines` dispatch) and persistent per-hunk reviewed marks |
| `src/export.rs` | Non-interactive diff export (`md`, `patch`, `json`) |
| `src/highlight.rs`, `src/clipboard.rs`, `src/terminal_colors.rs` | Word-level inline diff + lightweight syntax tinting, native/OSC 52 clipboard fallback, luminance probing |
| `src/ui/` | Ratatui rendering: `header.rs`, `list.rs`, `footer.rs`, `help.rs` |

## Threading & Locking Rules

- **Never take `.git/index.lock` for reads.** `src/gitcmd.rs` sets `GIT_OPTIONAL_LOCKS=0` on every invocation so `tinydiff` background refreshes never collide with an agent's own `git add` or `git commit`.
- **Single-use push elevation.** Confirmed `P` pushes mint a process-local nonce written to `<git_common_dir>/tinydiff-push-allow` (`0600` on Unix) and injected via `TINYDIFF_PUSH_TOKEN` solely on that child process. A `Drop` guard removes the allow file immediately on success, failure, or unwind.
- **Worktree awareness.** `push_lock::marker::common_dir` resolves `git rev-parse --git-common-dir`, keeping Push Lock active across the main checkout and all linked `git worktree` checkouts.
