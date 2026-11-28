# Changelog

All notable changes to `tinydiff` will be documented in this file.

## [0.1.0] - Unreleased

- Live diff rail with Git plumbing discovery, word-level inline diffs, and syntax highlighting.
- Single-hunk accept (`a`), revert (`x`), and undo (`u`), plus `@path:range` clipboard copy (`c`, `C`).
- Auto-opening terminal splits for tmux, Windows Terminal, WezTerm, Zellij, Kitty, and iTerm2, plus `--follow` IPC for all other terminals.
- Adapters for OpenCode, Claude Code, Codex CLI, Gemini CLI, Qwen Code, GitHub Copilot CLI, Cursor CLI, Factory Droid, Cline CLI, and shell/tmux hooks.
- Universal `tinydiff run -- <agent>` wrapper and `~/.config/tinydiff/agents.toml` custom agent support.
- Automatic live theme engine with OSC 11 terminal color detection, `--theme terminal`, Claude `custom:<slug>` `overrides` support, upstream OpenCode/Gemini palettes, `tinydiff theme --explain`, and filtered/polled hot-reload.
