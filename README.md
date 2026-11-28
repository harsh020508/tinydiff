# tinydiff

**The compact live diff rail from ChatGPT/T3 Code, native in any terminal — ~1.5 MB single binary.**

[![CI](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml/badge.svg)](https://github.com/harsh020508/tinydiff/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/harsh020508/tinydiff?sort=semver)](https://github.com/harsh020508/tinydiff/releases)
[![npm](https://img.shields.io/npm/v/tinydiff?logo=npm)](https://www.npmjs.com/package/tinydiff)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

<!-- TODO: add `assets/demo.gif` (see `assets/demo.tape`, `vhs assets/demo.tape`); placeholder until the recorded demo is added. -->
<!-- ![tinydiff demo](assets/demo.gif) -->

Your agent edits five files. Your terminal shows one scrollback of tool calls. `tinydiff` puts the actual diff in a narrow rail beside the prompt and keeps it live while the agent works: review hunks, accept them to the index, revert a bad one, copy it back with file and line numbers, all without leaving the session.

No daemon, no editor plugin, no 400 MB Electron app. One binary, Git plumbing, and a split pane.

## Quick install

```bash
# any platform with Node
npx tinydiff

# global npm install (optional platform binary)
npm install -g tinydiff

# from source
cargo install tinydiff
```

```bash
# macOS / Linux
curl -fsSL https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.sh | bash

# Windows PowerShell
irm https://raw.githubusercontent.com/harsh020508/tinydiff/main/scripts/install.ps1 | iex
```

The shell installers verify the release SHA256 and place the binary in `~/.local/bin` or `%LOCALAPPDATA%\tinydiff\bin`.

## Auto-open in 30 seconds

```bash
tinydiff setup     # detects installed agents and registers hooks
tinydiff doctor    # validates configs, the hook contract and your terminal
```

Run your coding agent in a supported terminal. On session start (and on every directory change) tinydiff writes the focused repo and opens a rail on the right — **without stealing keyboard focus**.

```bash
tinydiff setup --agents opencode,shell  # register specific adapters
tinydiff setup --all      # register every adapter, detected or not
tinydiff uninstall        # remove only tinydiff's hooks, keep your own
```

Auto-open works in **tmux**, **Windows Terminal**, **WezTerm**, **Zellij** and **Kitty**. Terminals without a split API (e.g. Ghostty) fall back to focus IPC: open `tinydiff --follow` in your own split and it still follows the agent.

## Supported agents

| Agent | Config written | Lifecycle events |
| --- | --- | --- |
| Claude Code | `~/.claude/settings.json` | `SessionStart`, `CwdChanged`, `SessionEnd` |
| Codex CLI | `~/.codex/hooks.json` | `SessionStart`, `SessionEnd` |
| Gemini CLI | `~/.gemini/settings.json` | `SessionStart`, `SessionEnd` |
| GitHub Copilot CLI | `~/.copilot/hooks/tinydiff.json` | `sessionStart`, `sessionEnd` |
| Cursor CLI | `~/.cursor/hooks.json` | `sessionStart`, `sessionEnd` |
| OpenCode | `~/.config/opencode/plugins/tinydiff.js` | `session.created`, `file.edited`, `session.deleted` |
| Factory Droid | `~/.factory/settings.json` | `SessionStart`, `SessionEnd` |
| Cline CLI | `~/.cline/hooks/TaskStart` | `TaskStart` |
| Shell + tmux | `~/.zshrc`, `~/.bashrc`, fish, PowerShell profile, `~/.tmux.conf` | prompt, `pane-focus-in` |

Every merge is non-destructive and idempotent: your unrelated hooks and JSON keys survive setup, a second setup adds nothing, and uninstall restores the file. Cline's existing `TaskStart` script is chained and restored byte for byte. Codex requires its one-time `/hooks` trust review; OpenCode needs a restart to load the plugin.

## Zero-config theme matching

tinydiff **automatically matches the paired agent's active theme** — no theme key, no setup. It reads each agent's real config (OpenCode `kv.json`/`tui.json(c)`, Claude `settings*.json` + `custom:`, Codex `config.toml`, Gemini `settings.json`, Copilot, Cursor, Droid, Cline, Aider; `COLORFGBG` for shell), resolves shared presets (`everforest`, `nord`, `catppuccin`, `gruvbox`, `tokyonight`, `dracula`, `rosepine`, `solarized`, `monokai`, `github-dark`, …), and **live-reloads** on any change, including atomic temp-file rewrites, honoring `NO_COLOR`. Scope switcher: `Unreviewed · All · Commit`. Matte truecolor; no pure-black seams.

## Keys and mouse

| Key | Action |
| --- | --- |
| `j` / `k`, `↓` / `↑` | Move selection, skipping separators |
| `Enter` | Fold / unfold a file |
| `Tab` | Cycle scope: `Unreviewed · All · Commit` |
| `a` | Accept the focused hunk into the index |
| `x` | Revert the focused hunk (asks first) |
| `u` | Undo the last revert |
| `c` | Copy hunk with `@path:range` |
| `C` | Copy hunk with a note |
| `w` | Toggle wrapping |
| `z` | Fold to a two-line ticker |
| `←` / `→` | Pan long lines |
| `[` / `]` | Resize the split pane narrower / wider (native `tmux`/`wezterm`/`zellij`/`kitty`; Windows Terminal: `Alt+Shift+←` / `Alt+Shift+→`) |
| `1`–`4` | Switch MRU repo tabs (`--follow`) |
| Wheel / click | Scroll, select, fold, switch tabs |
| `q` | Quit (and remember this repo as dismissed) |

`--follow` tracks the focused repository across panes and keeps each repo's scroll position, folds and scope in memory. The header shows the active agent badge, e.g. `my-app · claude · api · opencode`.

## Why it feels small

- **Read-only until you act.** Diffs come from `git diff`/`git show`; nothing writes to your tree unless you press `a`/`x`.
- **One hunk at a time.** No whole-file staging, no accidental `git add .`.
- **No daemon, no IPC server.** Per-window `focus.json` plus a PID lockfile; a hook costs a filesystem walk (no Git subprocess).
- **One binary.** About 1.5 MB stripped, with a sub-millisecond hook path (no Git subprocess).

## Troubleshooting

**The rail does not open.**
- Check the global switch: `echo $TINYDIFF_AUTO` — `0` disables auto-open.
- Run `tinydiff doctor`; it reports terminal split support, config validity, the exact stdout contract and hook latency.
- Ghostty and plain TTYs have no split API. Open a split yourself and run `tinydiff --follow`.
- On Windows Terminal, the launcher appends `move-focus left`, so your cursor stays in the coding pane.

**Hooks are not firing.**
- Restart the agent after setup.
- Codex: approve the hook once in `/hooks`.
- OpenCode: restart to load `tinydiff.js`.
- Cline: ensure `~/.cline/hooks/TaskStart` is executable.

**The wrong repository is focused.**
Window keys are pane-independent (`wt`, tmux session, WezTerm socket, Zellij session, Kitty listen socket). The launcher also passes `--window-key` so every split shares one `focus.json` and lockfile. Pass the same `--window-key` if you wire a terminal yourself.

**I pressed `q` and it stopped opening.**
That is the dismissal cooldown: the rail stays quiet for that repo in that window. Switch repositories, run `tinydiff` manually, or delete `~/.tinydiff/state/<key>.lock`.

**Remove everything.**
```bash
tinydiff uninstall
```
Your own hooks, keys and shell lines are preserved.

## Development

```bash
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt --check
cargo build --release
node --test npm/tinydiff/test/launcher.test.js
```

Packaging lives in `npm/`, workflows in `.github/workflows/`, installers in `scripts/`, and the demo tape in `assets/demo.tape` (`vhs assets/demo.tape`). `node --test npm/tinydiff/test/launcher.test.js` runs the launcher against a fake platform package, so it needs no release download.

Pushing a `v*` tag runs the release workflow: it builds every target, publishes the GitHub release, publishes the five platform packages plus `tinydiff` to npm (`NPM_TOKEN`), and publishes the crate to crates.io (`CARGO_REGISTRY_TOKEN`). The tag must match the version in `Cargo.toml`.

## License

MIT
