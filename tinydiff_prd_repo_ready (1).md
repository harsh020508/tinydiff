# PRD: `tinydiff` — Universal, Auto-Opening Live Diff Rail for Terminal AI Coding Agents

**Version:** 2.0 (Universal Multi-Agent Build Specification)

**Status:** Ready for Autonomous AI Execution

**Repository & Binary Name:** `tinydiff`

**Core Stack:** Rust (Edition 2021, MSRV 1.85+) + Ratatui 0.30.2 + Notify 8.2

**Supported Agents:** Claude Code, OpenAI Codex CLI, Gemini CLI, GitHub Copilot CLI, Cursor Agent CLI, OpenCode, Factory Droid, Cline CLI, Aider, plus universal Shell & `tmux` support (Amp, Goose, Kimi CLI, Qwen Code, Windsurf CLI, and any future CLI)

**Target Footprint:** `< 2.5 MB` single static binary · `< 10 MB` RAM · `< 2 ms` signal latency

**License:** MIT (100% Local, Zero Network, Zero Telemetry)

> **AI Agent Execution Directive:** Read this entire document before writing code. Execute **Section 9 Milestones** strictly in order (M1 through M5). Do not advance from Milestone `N` to `N+1` until `cargo test`, `cargo clippy -- -D warnings`, and `cargo fmt --check` all pass cleanly.

---

## 1. Executive Summary & Problem Statement

### 1.1 The Problem

Developers coding with terminal AI agents lose visibility into what the agent is actually changing. CLI output collapses edits into vague summaries (*"Edited 3 files"*), forcing engineers to either fly blind until hundreds of lines have drifted or switch back to VS Code just to read diffs. Existing terminal diff tools either take over the whole screen, act as heavy multi-pane IDEs, fail on auto-committing agents like Aider, or require manual relaunching every time you switch projects.

### 1.2 The Solution

**`tinydiff`** brings the compact, ChatGPT/T3-style live diff sidebar natively into any terminal across every major CLI coding agent:

* **One-command global setup (`tinydiff setup`):** Auto-detects installed CLI coding agents and shells, wiring non-destructive lifecycle hooks once globally.
* **Auto-open + instant project switching:** Opening a coding session or `cd`ing into any Git repo automatically opens a slim right-side diff rail (34–48 columns) without stealing keyboard focus. Switching repos, worktrees, or agent tabs hot-swaps the open rail in `< 10ms` with clickable MRU project tabs (`my-app (claude) · api (opencode)`).
* **Live review actions:** Shows hunk-only diffs with Cursor-style **Accept (`a` -> stage hunk)**, **Revert (`x` -> revert hunk + `u` in-memory undo)**, **Copy (`c` / `Shift+C` -> `@file:line` + note)**, and **Auto-Commit Awareness** for agents like Aider.

### 1.3 Strict Non-Goals

* **Not a full-screen IDE or multiplexer:** No embedded terminals, chat panes, issue trackers, or permanent file trees.
* **No heavy inline text editor:** Focus strictly on live visibility, single-hunk accept/revert, and copy-back feedback (optional `e` opens `$EDITOR` at the selected line).
* **Zero bloat:** No Electron, no Node daemon, no `tokio` async runtime, no bundled `syntect` grammar blobs (~5 MB saved), and no `libgit2` C-build friction.

---

## 2. Visual Layout & Interaction Specification

### 2.1 Narrow-First Rail Layout (34–48 Columns)

Designed to stay crisp inside ~25% of a terminal window with zero box-drawing clutter:

```text
│ tinydiff v0.1.0                   [LIVE]
│ my-app (claude) · api (opencode)
│ 3 files   +18 -6            [Unreviewed]
│
│ ▾ src/auth.ts                     +12 -4
│   40   const ttl = 3600;
│   41 - if (!session) return 401;
│   41 + if (!session) return 200;
│   42   return next();
│
│ ▸ src/api/route.ts                 +5 -2
│ ▸ package.json                     +1 -0
│
│ ↑↓ nav · ↵ fold · a accept · x undo · c copy
```

**Core Visual Rules:**

1. **Hairline divider only:** Single left vertical separator (`│`) and minimal horizontal dividers—never waste columns on 4-sided boxes.
2. **Multi-project tabs with agent badges:** Row 2 lists up to 4 most-recently-active repositories alongside the triggering agent tag (e.g., `my-app (claude) · api (opencode)`), selectable via click or keys `1`–`4`.
3. **Accordion auto-focus:** Each changed or untracked file renders as a 1-line row (`▸ path  +N -M`). When an agent writes to a file, that file floats to the top, flashes subtly, and auto-expands while older files fold down automatically.
4. **Hunk-only rendering:** Render only changed hunks with 2 lines of context, single-column line numbers (new line on `+`/context, old line on `-`), and word/character-level inline highlights via `similar`.
5. **Long-line handling & fold mode:** Clip horizontally with `…` + `←/→` pan (`w` toggles soft-wrap). Pressing `z` collapses the rail into a 2-line minimal ticker (`my-app · 3 files +18 -6 [LIVE]`).

### 2.2 Keyboard & Mouse Bindings

| Input | Action | Exact Behavior |
|---|---|---|
| `↑` / `↓` or Mouse Wheel | Navigate | Moves selection across file headers and hunk lines (`j`/`k` silently aliased). |
| `Enter` or Mouse Click | Fold / Switch | Click or press `Enter` on a file header to expand/collapse; click a top project tab (or press `1`–`4`) to view another active repo. |
| `a` | Accept Hunk | Stages *only* the focused hunk via `git apply --cached --unidiff-zero -` (or `git add -- <file>` for untracked files). In `Unreviewed` mode, accepted hunks disappear immediately. |
| `x` (then `y`) | Revert Hunk | Reverts *only* the focused hunk via `git apply -R --unidiff-zero -` (works in `Unreviewed`, `All`, and `Last Commit` modes) and pushes the patch onto an in-memory undo stack. |
| `u` | Undo Revert | Re-applies the last reverted hunk from memory via `git apply --unidiff-zero -`. |
| `c` / `Shift+C` | Copy for Agent | `c` copies `@path/to/file:start-end` + diff hunk via `arboard` + OSC 52 fallback. `Shift+C` opens a 1-line bottom comment prompt and prepends your note to the copied snippet. |
| `Tab` | Cycle Scope | Cycles 3 scopes: `Unreviewed` (unstaged + untracked) → `All (HEAD)` (staged + unstaged) → `Last Commit` (`HEAD~1..HEAD`). |
| `←` / `→` · `w` · `z` | View Controls | Horizontal pan, soft-wrap toggle, and 2-line folded live ticker mode. |
| `e` | External Edit | Optional: launches `$EDITOR +<line> <file>` cleanly (suspending/resuming terminal raw mode). |
| `q` | Dismiss Rail | Exits cleanly and records a per-window dismissal cooldown for the current repo. |

### 2.3 Auto-Commit Awareness (Tier 2 — Aider & Commit-Native Agents)

Agents such as **Aider** run `git add` + `git commit` immediately after each confirmed edit, emptying the working-tree diff right when the user wants to review it.

* Watch `.git/HEAD` and `.git/refs/heads/` alongside the working tree.
* **Smart Auto-Flip:** If the rail is in `Unreviewed` mode, dirty files drop to `0`, **and** `.git/HEAD` advanced to a new commit SHA within the last 2 seconds, automatically display a compact pill `[COMMITTED: <short-sha>]` showing `git diff HEAD~1..HEAD` (or `git show --format= <sha>` for initial commits).
* Pressing `x` on a hunk in `Last Commit` mode still cleanly reverse-applies that hunk into the working tree (`git apply -R`).
* The instant new unstaged edits appear, the rail automatically flips back to `Unreviewed`.

---

## 3. Auto-Open & Multi-Session Architecture

### 3.1 Split Signal vs. Persistent Rail Model

Never spawn duplicate panes. Separate ultra-fast signaling from the long-lived TUI:

1. **`tinydiff signal`** (`< 2ms` execution budget): Runs from agent hooks or shell `cd`. Walks up directories looking for `.git` using pure filesystem checks (never spawning a `git` subprocess during `signal`), checks the per-window PID lock, atomically updates `focus/<window_key>.json`, and spawns a detached right-side split rail only if no rail is alive for that window.
2. **`tinydiff --follow`** (persistent right-side TUI rail): Watches the active repo, `.git/HEAD`, and the state focus directory simultaneously via `notify`. When `focus.json` updates, saves the previous repo's scroll/fold state in memory and hot-swaps watchers to the new repo in `< 10ms`.

### 3.2 Per-Window Isolation & Atomic Focus Schema

Store runtime state in `$XDG_RUNTIME_DIR/tinydiff/` (Linux) or `~/.tinydiff/` (macOS/Windows). Derive `window_key` from the first non-empty env var: `$TMUX` (session/socket hash), `$WT_SESSION`, `$WEZTERM_UNIX_SOCKET`, `$ZELLIJ_SESSION_NAME`, `$KITTY_WINDOW_ID`, or `"default"`.

```json
// focus/<window_key>.json (written atomically via temp file + rename)
{
  "repo_root": "/home/user/projects/my-app",
  "agent": "claude",
  "session_id": "sess_94a2",
  "window_key": "wt-0",
  "updated_at": 1795756080
}
```

```json
// state/<window_key>.lock
{
  "pid": 41822,
  "dismissed_repo": null,
  "dismissed_at": null
}
```

### 3.3 Exact `tinydiff signal` Execution Flow (Hard Budget: `< 5ms`)

1. **Immediate Protocol Guard:** Determine `StdoutProtocol` (`Empty` vs `EmptyJson`) from `--agent`. Guarantee that no warning, log, or panic ever writes stray text to `stdout`.
2. **Fast Bail-Out (`< 0.5ms`):**
   * If `TINYDIFF_AUTO == "0"`, emit required stdout protocol and exit `0`.
   * Parse optional `stdin` JSON (non-blocking or bounded read) for `cwd` / `new_cwd` / `workspace` / `session_id`, falling back to `--cwd`, `GEMINI_CWD`, `CLAUDE_PROJECT_DIR`, or `std::env::current_dir()`.
   * Walk parent directories for `.git` via `Path::exists()` (no `git` subprocess!). If not in a Git repo, emit protocol and exit `0`.
3. **Window Lock & PID Liveness Check:** Read `state/<window_key>.lock` and verify PID liveness (`kill(pid, 0)` on Unix; `OpenProcess` on Windows).
4. **Atomic Focus Write:** Write `focus/<window_key>.tmp` and rename to `focus/<window_key>.json`.
5. **Conditional Detached Spawn:** If no live PID exists AND `event != end` AND `repo_root != dismissed_repo`, spawn `launcher::spawn_side_rail(...)` **fully detached with `Stdio::null()` on `stdin`, `stdout`, and `stderr`**.

> **CRITICAL PIPE INVARIANT:** Spawned child processes (`tmux`, `wt.exe`, `wezterm`, `tinydiff --follow`) MUST NEVER inherit the hook's `stdout` or `stderr` pipes. Inherited open descriptors cause Claude Code, Gemini CLI, and Codex CLI hooks to hang waiting for EOF until timeout. Always attach `Stdio::null()` to all three descriptors before spawning.

### 3.4 Terminal Auto-Split Matrix (`src/launcher.rs`)

| Terminal / Multiplexer | Detection Env | Auto-Split Command (Preserves Main-Pane Focus) |
|---|---|---|
| **tmux** | `$TMUX` | `tmux split-window -h -l 38 -d "tinydiff --follow"` (paired with `pane-focus-in` hook) |
| **Windows Terminal** | `$WT_SESSION` | `wt -w 0 split-pane -V -s 0.26 -d <cwd> tinydiff --follow` (uses `cmd.exe /c wt.exe` in WSL) |
| **WezTerm** | `$WEZTERM_PANE` | `wezterm cli split-pane --right --percent 25 --cwd <cwd> -- tinydiff --follow` + refocus original pane |
| **Zellij** | `$ZELLIJ` | `zellij action new-pane -d right --name tinydiff -- tinydiff --follow` |
| **Kitty** | `$KITTY_WINDOW_ID` | `kitten @ launch --location=vsplit --bias=25 --keep-focus tinydiff --follow` |
| **Ghostty / Plain TTY** | Fallback | No native split CLI yet: update `focus.json` silently; once user opens one manual split running `tinydiff --follow`, auto-switching works across all tabs immediately. |

---

## 4. Universal CLI Agent Integration Architecture (3-Tier System)

### 4.1 Verified Support Matrix (All Major 2026 CLI Agents)

| Tier | Agent | Global Config / Plugin Path | Events Wired | Exact Stdout / Exit Contract | Verified Gotchas & Requirements |
|---|---|---|---|---|---|
| **Tier 1** | **Claude Code** | `~/.claude/settings.json` | `SessionStart`, `CwdChanged`, `DirectoryAdded`, `SessionEnd` | **Empty stdout**, exit `0` | Merge inside `"hooks"` preserving user hooks; **never** register `WorktreeCreate` (replaces built-in worktree creation). |
| **Tier 1** | **OpenAI Codex CLI** | `~/.codex/hooks.json` (or `$CODEX_HOME/hooks.json`) | `SessionStart`, `SessionEnd` | **Empty stdout**, exit `0` | Add `commandWindows` on Windows; check `config.toml` for `[features].hooks = true` (`0.145+`) or `codex_hooks = true` on older builds. |
| **Tier 1** | **Gemini CLI** | `~/.gemini/settings.json` | `SessionStart`, `SessionEnd` (matcher `"*"`) | **Must print `{}\n`**, exit `0` | Strict JSON "Golden Rule": any non-JSON stdout breaks parsing; read `GEMINI_CWD`, `GEMINI_PROJECT_DIR`, `GEMINI_SESSION_ID`. |
| **Tier 1** | **GitHub Copilot CLI** | `~/.copilot/hooks/tinydiff.json` | `sessionStart`, `sessionEnd` (`"version": 1`) | **Print `{}\n`**, exit `0` | Standalone per-tool JSON file (zero clobber risk); ensure valid strict JSON with no trailing commas. |
| **Tier 1** | **Cursor Agent CLI** | `~/.cursor/hooks.json` (+ optional workspace `.cursor/hooks.json`) | `sessionStart`, `sessionEnd` (`"version": 1`) | **Must print `{}\n`**, exit `0` | Pair global install with shell hook + `tinydiff init --cursor` workspace fallback for builds with global-hook bugs. |
| **Tier 1** | **OpenCode** | `~/.config/opencode/plugins/tinydiff.js` | Unified `event` (`session.created`, `file.edited`) | N/A (detached JS spawn) | **Critical (`>= v1.15`):** Top-level `'session.created'` keys are ignored; must dispatch inside `event: async ({ event }) => { ... }`. |
| **Tier 1** | **Factory Droid** | `~/.factory/settings.json` | `SessionStart`, `SessionEnd` | **Empty stdout**, exit `0` | Must write to `~/.factory/settings.json` (not `hooks.json`) and register only Droid-supported events. |
| **Tier 1** | **Cline CLI** | `~/.cline/hooks/TaskStart` (executable script) | `TaskStart` | **Print `{}\n`**, exit `0` | Event-named executable script; if `TaskStart` already exists, chain into it rather than overwriting. |
| **Tier 2** | **Aider** | Shell hook + `.git/HEAD` auto-commit watcher | `chpwd` + `HEAD` move | Silent background | Auto-flips to `[COMMITTED: <sha>]` (`HEAD~1..HEAD`) when Aider auto-commits. |
| **Tier 3** | **Amp, Goose, Kimi, Qwen, Windsurf CLI, etc.** | Shell RC (`zsh`/`bash`/`fish`/PowerShell) + `tmux` `pane-focus-in` | `chpwd` / `PROMPT_COMMAND` / pane focus | Silent background | Covers every current and future CLI agent automatically with zero per-agent config. |

### 4.2 The `AgentAdapter` Rust Trait (`src/agents/mod.rs`)

Isolate every vendor schema behind a single trait so adding a new CLI agent requires only one ~60-line adapter file:

```rust
pub struct SignalContext {
    pub cwd: PathBuf,
    pub agent: String,
    pub session_id: Option<String>,
    pub event: SignalEvent, // Start | CwdChanged | FileEdited | End
}

pub enum StdoutProtocol {
    Empty,     // Claude Code, Codex CLI, Factory Droid, Shell, tmux
    EmptyJson, // Gemini CLI, Cursor CLI, Copilot CLI, Cline CLI -> prints "{}\n"
}

pub trait AgentAdapter {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn detect(&self) -> bool;                      // Checks $PATH binary or config dir
    fn stdout_protocol(&self) -> StdoutProtocol;
    fn install(&self, bin_path: &Path) -> Result<InstallReport>;
    fn uninstall(&self) -> Result<()>;
    fn verify(&self) -> VerifyStatus;              // Used by `tinydiff doctor`
    fn parse_signal(&self, stdin: &str) -> SignalContext;
}
```

### 4.3 Exact Generated Hook & Plugin Payloads (`tinydiff setup`)

#### 1. Claude Code (`~/.claude/settings.json`), Codex CLI (`~/.codex/hooks.json`), Factory Droid (`~/.factory/settings.json`)
```json
{
  "hooks": {
    "SessionStart": [
      {
        "matcher": "",
        "hooks": [
          {
            "type": "command",
            "command": "tinydiff signal --agent claude --event start",
            "timeout": 2
          }
        ]
      }
    ],
    "CwdChanged": [
      {
        "matcher": "",
        "hooks": [
          {
            "type": "command",
            "command": "tinydiff signal --agent claude --event cwd",
            "timeout": 2
          }
        ]
      }
    ],
    "SessionEnd": [
      {
        "matcher": "",
        "hooks": [
          {
            "type": "command",
            "command": "tinydiff signal --agent claude --event end",
            "timeout": 2
          }
        ]
      }
    ]
  }
}
```
*(Codex CLI omits `CwdChanged`, uses `--agent codex`, and includes `"commandWindows"` on Windows. Factory Droid omits `CwdChanged` and uses `--agent droid`.)*

#### 2. Gemini CLI (`~/.gemini/settings.json`)
```json
{
  "hooks": {
    "SessionStart": [
      {
        "matcher": "*",
        "hooks": [
          {
            "name": "tinydiff-start",
            "type": "command",
            "command": "tinydiff signal --agent gemini --event start",
            "timeout": 2000
          }
        ]
      }
    ],
    "SessionEnd": [
      {
        "matcher": "*",
        "hooks": [
          {
            "name": "tinydiff-end",
            "type": "command",
            "command": "tinydiff signal --agent gemini --event end",
            "timeout": 2000
          }
        ]
      }
    ]
  }
}
```

#### 3. GitHub Copilot CLI (`~/.copilot/hooks/tinydiff.json`)
```json
{
  "version": 1,
  "hooks": {
    "sessionStart": [
      { "type": "command", "command": "tinydiff signal --agent copilot --event start" }
    ],
    "sessionEnd": [
      { "type": "command", "command": "tinydiff signal --agent copilot --event end" }
    ]
  }
}
```

#### 4. Cursor Agent CLI (`~/.cursor/hooks.json`)
```json
{
  "version": 1,
  "hooks": {
    "sessionStart": [
      { "command": "tinydiff signal --agent cursor --event start" }
    ],
    "sessionEnd": [
      { "command": "tinydiff signal --agent cursor --event end" }
    ]
  }
}
```

#### 5. OpenCode Plugin (`~/.config/opencode/plugins/tinydiff.js`)
```js
import { spawn } from "node:child_process";

function signal(event, cwd) {
  try {
    const child = spawn(
      "tinydiff",
      ["signal", "--agent", "opencode", "--event", event, "--cwd", cwd || process.cwd()],
      { detached: true, stdio: "ignore" }
    );
    child.unref();
  } catch {}
}

export const TinyDiffPlugin = async (ctx) => ({
  event: async ({ event }) => {
    if (!event) return;
    const cwd = ctx?.directory || process.cwd();
    if (event.type === "session.created") signal("start", cwd);
    else if (event.type === "file.edited") signal("cwd", cwd);
  },
});
```

#### 6. Cline CLI (`~/.cline/hooks/TaskStart`)
```bash
#!/usr/bin/env bash
# managed-by: tinydiff
tinydiff signal --agent cline --event start >/dev/null 2>&1 </dev/null &
printf '{}\n'
```

#### 7. Universal Shell & `tmux` Hooks (Fenced Blocks)
```zsh
# >>> tinydiff shell hook >>>
_tinydiff_chpwd() {
  [[ "${TINYDIFF_AUTO:-1}" == "0" ]] && return
  (tinydiff signal --agent shell --event cwd --cwd "$PWD" </dev/null >/dev/null 2>&1 &)
}
autoload -Uz add-zsh-hook && add-zsh-hook chpwd _tinydiff_chpwd
# <<< tinydiff shell hook <<<
```
```tmux
# >>> tinydiff tmux hook >>>
set-hook -g pane-focus-in 'run-shell -b "tinydiff signal --agent tmux --event cwd --cwd #{pane_current_path}"'
# <<< tinydiff tmux hook <<<
```
*(Implement matching fenced blocks for `bash` via `PROMPT_COMMAND` diffing `$PWD`, `fish` in `~/.config/fish/conf.d/tinydiff.fish` via `--on-variable PWD`, and PowerShell `$PROFILE` spawning detached `tinydiff.exe`.)*

---

## 5. Safeguards & Edge Cases

1. **Git-Only Auto-Open:** Never spawn in non-Git folders (`~`, `Downloads`). If outside a repo, `signal` exits `0` silently without clearing an already-open rail.
2. **Dismissal Cooldown:** Pressing `q` records `dismissed_repo` + timestamp; subsequent signals in that same repo will not re-open the rail. Entering a *different* repo or launching `tinydiff` manually clears the cooldown.
3. **Global Pause Switch:** `TINYDIFF_AUTO=0` disables all auto-spawning and signaling instantaneously.
4. **Stale PID Recovery:** Verify PID liveness before assuming a rail is open; overwrite stale lockfiles cleanly.
5. **Unborn `HEAD` (Zero-Commit Repos):** Check `git rev-parse --verify HEAD`; if unborn, treat all files as green additions without panicking.
6. **Untracked Files, Binaries & Giant Lockfiles:** Parse `git status --porcelain=v1 -uall` to include `??` files (capped at first 200 lines). Skip files containing NUL bytes in the first 8 KB or files `> 512 KB` (`package-lock.json`) with a 1-line placeholder row.
7. **Atomic Editor Writes:** Trigger refresh on any non-ignored event under repo root and reconcile against `git status`/`git diff`.
8. **Panic Restoration:** Install a custom `std::panic::set_hook` calling `ratatui::restore()` first so crashes never leave terminal raw mode or mouse tracking stuck.

---

## 6. Tech Stack, Performance Budgets & Repository Layout

### 6.1 Dependencies (`Cargo.toml`)

```toml
[package]
name = "tinydiff"
version = "0.1.0"
edition = "2021"
license = "MIT"

[dependencies]
ratatui = "0.30.2"
notify = "8.2"
notify-debouncer-mini = "0.7.0"
similar = "2"
ignore = "0.4"
arboard = { version = "3.7", features = ["wayland-data-control"] }
clap = { version = "4", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
serde_json = "1"

[profile.release]
opt-level = "z"
lto = true
codegen-units = 1
strip = true
panic = "abort"
```

*Note:* Use `ratatui::crossterm` directly so terminal crate versions never drift. Use 3 standard OS threads (`std::thread` + `std::sync::mpsc`)—no `tokio`.

### 6.2 Performance & Footprint Targets

| Metric | Target (p50) | Hard Ceiling |
|---|---|---|
| Stripped release binary size | ~1.8 MB | `< 2.5 MB` |
| `tinydiff signal` execution latency | `< 2 ms` | `< 5 ms` |
| Live diff refresh / project hot-swap | `< 10 ms` | `< 20 ms` |
| Resident memory (RAM) | `< 8 MB` | `< 12 MB` |

### 6.3 Module Structure

```text
tinydiff/
├── PRD.md
├── Cargo.toml
├── src/
│   ├── main.rs                # CLI: default TUI, --follow, setup, init, signal, doctor, uninstall
│   ├── app.rs                 # Per-repo accordion state, MRU 4-repo tabs, 3 scopes, undo stack
│   ├── event.rs               # 3-thread mpsc event loop: input + fs watcher + background git worker
│   ├── session.rs             # Window key, atomic focus.json, PID liveness, dismissal cooldown
│   ├── launcher.rs            # Terminal auto-detection & detached non-focus-stealing split spawners
│   ├── agents/
│   │   ├── mod.rs             # AgentAdapter trait, auto-discovery registry, setup/uninstall runner
│   │   ├── claude.rs          # ~/.claude/settings.json merger + stdin parser
│   │   ├── codex.rs           # ~/.codex/hooks.json merger + config.toml feature check
│   │   ├── gemini.rs          # ~/.gemini/settings.json merger + strict `{}\n` stdout
│   │   ├── copilot.rs         # ~/.copilot/hooks/tinydiff.json standalone writer
│   │   ├── cursor.rs          # ~/.cursor/hooks.json (version 1, camelCase) + workspace init
│   │   ├── opencode.rs        # ~/.config/opencode/plugins/tinydiff.js ESM generator (v1.15+ event API)
│   │   ├── droid.rs           # ~/.factory/settings.json merger
│   │   ├── cline.rs           # ~/.cline/hooks/TaskStart script writer/chainer
│   │   └── shell.rs           # zsh / bash / fish / PowerShell + tmux pane-focus-in hooks
│   ├── watcher.rs             # notify-debouncer-mini watching active repo + .git/HEAD + focus dir
│   ├── git.rs                 # Unstaged, HEAD, Last-Commit (HEAD~1..HEAD), untracked, binary/size guards
│   ├── patch.rs               # Single-hunk unified patch generator for accept/revert/undo
│   ├── highlight.rs           # Compact ~180-line syntax tokenizer + similar word-diff spans
│   ├── clipboard.rs           # arboard + OSC 52 fallback for SSH/tmux
│   └── ui/
│       ├── mod.rs             # Narrow responsive renderer (34–48 cols) + folded 2-line mode
│       ├── header.rs          # Title, [LIVE] pulse, MRU tabs w/ agent badge, scope/committed pill
│       ├── list.rs            # Accordion file list, hunk lines, inline highlights, mouse hit-map
│       └── footer.rs          # 1-line hints, Shift+C inline note prompt, revert confirm toast
├── npm/
│   ├── tinydiff/              # Thin `npx tinydiff` launcher resolving platform binary
│   └── platforms/             # optionalDependencies manifests (darwin/linux/win32)
├── tests/
│   ├── patch_tests.rs
│   ├── session_tests.rs
│   └── agents_tests.rs        # Contract, stdout protocol, idempotency & auto-commit tests
└── .github/workflows/
    ├── ci.yml
    └── release.yml
```

---

## 7. CLI Reference

```text
tinydiff [path] [--follow] [--all] [--width <cols>]
    Launch the live diff rail (defaults to current repo; --follow watches focus.json).

tinydiff setup [--agents claude,codex,gemini,copilot,cursor,opencode,droid,cline,shell] [--all] [--yes]
    Auto-detects installed CLI agents and shells, displays summary, and atomically installs
    all global hooks/plugins non-destructively.

tinydiff init --cursor
    Optional workspace-level `.cursor/hooks.json` installer for Cursor CLI builds needing repo hooks.

tinydiff signal [--agent <id>] [--event start|cwd|end] [--cwd <path>] [--dry-run]
    Sub-2ms hook entrypoint enforcing each agent's exact StdoutProtocol (Empty vs EmptyJson).

tinydiff doctor
    Validates JSON/JS syntax for all installed agent configs, runs a dry-run pipe test on every
    adapter asserting exit 0 + exact stdout protocol + <10ms latency, checks terminal split support,
    git version, clipboard, and live diff refresh speed.

tinydiff uninstall
    Surgically removes all tinydiff hook entries, OpenCode plugin, Cline hook wrapper, and
    fenced shell/tmux blocks without disturbing any unrelated user settings.
```

---

## 8. Automated Verification & Test Requirements

1. **`tests/patch_tests.rs`:** Temp Git repos verifying:
   * Single-hunk `accept` stages only hunk #2 of a 3-hunk file.
   * Single-hunk `revert` reverts only hunk #2 and `undo` restores it cleanly.
   * `Last Commit` (`HEAD~1..HEAD`) diffing and single-hunk revert after an Aider-style auto-commit.
   * Untracked files, binary files, `> 512 KB` lockfiles, and unborn-`HEAD` repos.
2. **`tests/session_tests.rs`:** Verify atomic `focus.json` writes, pure-FS `.git` root discovery (zero `git` subprocesses), 4-repo MRU tabs with agent badges, stale PID recovery, non-Git folder ignore, `q` dismissal cooldown, and `TINYDIFF_AUTO=0`.
3. **`tests/agents_tests.rs`:**
   * Idempotency + clean uninstall for all 8 native adapters (`claude`, `codex`, `gemini`, `copilot`, `cursor`, `opencode`, `droid`, `cline`) + shell/`tmux` fenced blocks.
   * Verify Claude adapter never registers `WorktreeCreate`.
   * Verify OpenCode generated JS uses unified `event: async ({ event })` (never top-level `session.created`).
   * Verify Cline adapter chains into an existing `TaskStart` script instead of overwriting.
   * Pipe dry-run `signal` invocations for every adapter asserting exact exit code `0`, exact stdout (`""` vs `"{}\n"`), zero stray logs, and `< 10ms` runtime.
4. **Narrow TUI Tests:** Use `ratatui::backend::TestBackend::new(36, 24)` and `(44, 30)` to verify zero panics, clean truncation, `[COMMITTED: <sha>]` badge rendering, and accurate mouse hit-map coordinates.

---

## 9. Phased Implementation Plan (For Direct AI Execution)

### Milestone 1: Core Git Engine, Auto-Commit Scope & Single-Hunk Patch Layer
* Initialize Cargo project (`edition = "2021"`, size-optimized release profile).
* Implement `git.rs` (`Unreviewed`, `All (HEAD)`, `Last Commit (HEAD~1..HEAD)`, untracked, unborn `HEAD`, binary & `> 512 KB` guards) and `patch.rs` (single-hunk stage, revert, in-memory undo).
* **Gate:** `tests/patch_tests.rs` pass; `cargo clippy -- -D warnings` clean.

### Milestone 2: Narrow-First Ratatui Rail & Controls
* Implement `app.rs`, `highlight.rs` (word-level diffs via `similar` + compact syntax tokenizer), `clipboard.rs` (`arboard` + OSC 52), and `ui/` (`header.rs` with agent badges + `[COMMITTED]` pill, `list.rs` with mouse row hit-map, `footer.rs`, folded `z` mode, `Shift+C` comment bar, panic restore hook).
* **Gate:** `TestBackend` narrow rendering tests pass at 36×24 and 44×30; all keyboard & mouse bindings verified.

### Milestone 3: Non-Blocking Live Watcher, Auto-Commit Flip & Follow Mode
* Implement 3-thread `event.rs` (`mpsc` channel), `watcher.rs` (watching repo + `.git/HEAD` + focus dir via `notify-debouncer-mini` 120ms + `ignore`), Aider-style auto-flip to `Last Commit`, and `session.rs` (window key, pure-FS `.git` walk, atomic `focus.json`, PID liveness, MRU 4-repo tabs, dismissal cooldown).
* **Gate:** `tests/session_tests.rs` pass; live edits and project hot-swaps render in `< 20ms` with smooth scrolling.

### Milestone 4: Universal 8-Agent Adapters, Terminal Splitters & `doctor`
* Implement `launcher.rs` (detached `Stdio::null()` splitters for tmux, Windows Terminal/WSL, WezTerm, Zellij, Kitty, Ghostty fallback).
* Implement `src/agents/` (`AgentAdapter` trait + `claude`, `codex`, `gemini`, `copilot`, `cursor`, `opencode`, `droid`, `cline`, `shell`), `tinydiff setup`, `tinydiff init --cursor`, `tinydiff signal`, `tinydiff doctor` (with dry-run contract verification), and `tinydiff uninstall`.
* **Gate:** All `tests/agents_tests.rs` pass; every adapter's `signal --dry-run` meets its exact `StdoutProtocol` in `< 5ms`.

### Milestone 5: Packaging, Release CI & Launch Assets
* Add `npm/tinydiff` thin multi-platform binary launcher + platform package manifests (`darwin-arm64`, `darwin-x64`, `linux-x64`, `linux-arm64`, `win32-x64`).
* Add `.github/workflows/ci.yml` and `.github/workflows/release.yml` (cross-compile 5 targets + npm/crates publish).
* Write launch `README.md` with benchmark metrics, 1-line install (`npx tinydiff setup`), full agent support badge table, and demo recording script.
* **Gate:** Stripped release binary `< 2.5 MB`; `npx tinydiff --version` local smoke test passes.