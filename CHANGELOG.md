# Changelog

All notable changes to `tinydiff` will be documented in this file.

## [0.1.1] - 2026-12-09

### Added

- Five-scope cycling including `Staged`, where `x` unstages a single hunk back to
  the worktree without prompting for a destructive revert.
- Hunk/file/note navigation (`n`/`p`, `f`/`F`, `@`) and live `/` path substring
  filtering (`Esc` clears).
- Persistent per-repo reviewed hunk marks (`r` toggles, `U` jumps to the next
  unreviewed file) stored alongside session state.
- Optional `~/.config/tinydiff/config.toml` configuration (default scope, wrap,
  ticker, theme, extra `.env` patterns, `protected_branches` /
  `protected_remotes`, `destructive_guard`, per-agent overrides) and
  `tinydiff config --print`.
- Branch- and remote-aware Push Lock policies in config and `pre-push` hook
  evaluation, plus an opt-in destructive-command guard (`destructive_guard`) for
  `git reset --hard`, `git clean -fd`, `git checkout -- .`, `git restore .`,
  `git branch -D`, force-pushes, and repo-root `rm -rf`.
- Offline secret scanning (S3) for private key headers and AWS/GitHub/Slack/Stripe
  token patterns alongside `.env`, `.pem`, and `.key` filenames before `A`/`g`.
- Shell completions (`tinydiff completions <shell>`) and release-archive man page
  generation via `clap_complete` / `clap_mangen`.
- Turn attribution labels in header and checkpoints, `tinydiff turns --list` /
  `--rollback`, and inline `R` turn-checkpoint picker.
- `tinydiff export --scope <scope> --format md|patch|json` for non-interactive
  diff export.
- `high-contrast`, `high-contrast-light`, and `monochrome` theme presets plus
  automatic live `NO_COLOR` selection preserving reverse-video selection markers.
- `tinydiff doctor --bundle [PATH]` generating a telemetry-free diagnostic file
  with home paths, working directory paths, and secret tokens redacted.
- Windows `cmd /c` PATH shim CI job and integration scenario test.
- Architecture and Push Lock documentation (`docs/ARCHITECTURE.md`,
  `docs/PUSH_LOCK.md`), GitHub issue/PR templates, `CODE_OF_CONDUCT.md`, and
  `justfile`.
- Animated `assets/demo.gif` (1280x720, 12s at 10fps) rendered from the real
  Ratatui buffers — `cargo run --example render_assets -- --demo` then
  `node scripts/capture-demo.mjs` — replacing the never-rendered VHS demo
  placeholder as the README hero visual.

### Changed

- Split large source modules (`push_lock`, `launcher`, `git`, `app`) into
  single-purpose submodules with zero behavior change (R1).
- The MSRV job also checks the `x86_64-pc-windows-msvc` target, so a
  Windows-only dependency cannot silently raise the floor (DEP4).
- A scheduled `agent-drift` workflow installs the latest npm-distributed agent
  CLIs, previews their hooks with `setup --dry-run` and runs `doctor`, opening
  or updating an issue when a vendor changes its schema (S6).
- The release workflow now regenerates the Homebrew formula from the
  published checksums and commits it to the tap, skipping with a warning
  when `HOMEBREW_TAP_TOKEN` is absent (D2).
- Every `git` invocation goes through one shared command builder, which sets
  `GIT_OPTIONAL_LOCKS=0`, `GIT_TERMINAL_PROMPT=0`, `core.quotepath=false` and
  `LC_ALL=C`, so background reads no longer take the agent's index lock and
  parsed output is never localized (R3, B6).
- README drops the stale binary-size and test-count claims and the unused demo
  placeholder, and documents the installer setup flag and the real Push Lock
  limits. SECURITY.md gains supported versions, a response timeline and the new
  worktree/non-shell/indirection limits.
- CI moves the upstream theme drift check to its own scheduled, non-blocking
  workflow, runs tests on the MSRV job, and adds Dependabot. The release
  workflow scopes `contents: write` to the release job and records skipped
  registry publishes in the job summary.
- CI gains a `lint` job that runs `cargo audit`, `cargo deny check` against a
  reviewed `deny.toml`, `actionlint` and `shellcheck` on the workflows and
  installer scripts.
- Every workflow action is pinned to a full commit SHA with its release tag in
  a trailing comment, so a moved tag cannot change what runs while Dependabot
  still opens the bump pull requests.

### Fixed

- `tinydiff doctor` reports adapters Push Lock only reaches through the
  `pre-push` hook and the `tinydiff run` shim as `part` instead of `ok`, and
  the session directory is created `0700`, refusing a pre-existing one owned by
  another user on the shared temp-dir fallback (B7).
- Non-UTF-8 files are refused by hunk revert/stage with a clear "not valid
  UTF-8" message instead of the misleading "file changed" toast, and a
  rejected `git apply` is reported as a patch failure rather than a race
  (B3, R4).
- `All (HEAD)` lists untracked files in a repository without commits, so a
  fresh repo is no longer blank in that scope on its first day (B4).
- Quitting, panicking and killing the rail now share one terminal-restore
  function that disables focus reporting and mouse capture, and SIGTERM/SIGHUP
  stop the rail instead of leaving its pane tracking the mouse (B5).
- Hunk revert/stage works with `diff.noprefix=true` and paths stay plain with
  `diff.mnemonicPrefix=true`: `git diff` now runs with explicit
  `--src-prefix=a/` / `--dst-prefix=b/` and `--no-textconv` flags (B1, B2).
- Push Lock now works in linked worktrees: the marker, allow file and managed
  `pre-push` hook live in the common git directory, so one lock covers the main
  checkout and every worktree of the repository.
- The `PATH` git shim forwards the real argv (`guard push --agent shim -- "$@"`),
  so a quoted path with spaces can no longer hide a push from the guard.
- An existing `pre-push` hook that is not a POSIX-shell script (Python, Node,
  Ruby) is left byte-for-byte untouched instead of being corrupted, and
  `tinydiff doctor` plus the rail footer report it.
- Hooks running under `set -u` (`#!/bin/sh -eu`) accept the rail's one-time
  token instead of failing on an unset variable.
- Terminal splits single-quote every argument, so `$`, backticks, `;`, `&` and
  quotes in agent arguments are passed through literally.
- The agent guard blocks inline `git -c alias.*=push` aliases, `send-pack`,
  `http-push`, `$`-expanded command words and command substitution.
- The one-time push nonce is seeded from the OS on Windows as well, instead of
  being derived from the clock and pid alone.
- Repository tabs are documented as `1`-`4`, matching the UI cap.
- The installers no longer edit agent configs unless `--setup` (`-Setup`) is
  passed, no longer create an empty PowerShell profile, and no longer
  recommend unpublished registries in their error text.
- The Linux gnu release build targets an older glibc, and `install.sh` falls
  back to the static musl binary on systems with an old C library.
- `tinydiff --here` without an agent now splits the rail into the current
  terminal, instead of failing as an unknown clap flag while the in-app help
  lists `--here` as a CLI surface.
- The opt-in destructive guard blocks `rm -rf` of the repository root when
  the command names it through a symlink (macOS reports `/var` as
  `/private/var`).
- `tinydiff setup --dry-run` mirrors only the agent config paths instead of the
  whole home directory, so the preview stays instant on machines with large
  `Downloads` or `Documents` trees.

- The release workflow installs `cross` again (Dependabot replaced the
  action's `cross` tag with a SHA and dropped the `tool` input), runs the
  artifact smoke test with `bash` instead of `sh`, and treats a binary the
  runner cannot execute as a probe skip rather than a failure.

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

[Unreleased]: https://github.com/harsh020508/tinydiff/compare/v0.1.1...HEAD
[0.1.1]: https://github.com/harsh020508/tinydiff/compare/v0.1.0...v0.1.1
[0.1.0]: https://github.com/harsh020508/tinydiff/releases/tag/v0.1.0
