# Contributing to `tinydiff`

Thank you for contributing!

## Development Setup

Requires Rust **1.85+** (`rust-version` in `Cargo.toml`) and Node.js (for `npm` launcher tests and theme generation).

Run the local verification gate before opening a pull request:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo doc --no-deps
node --test npm/tinydiff/test/launcher.test.js
```

## Theme Palette Generation

Built-in OpenCode and Gemini CLI palettes live in `src/theme/generated.rs` and are produced by:

```sh
node scripts/gen-themes.mjs
```

Run `node scripts/gen-themes.mjs --check` to verify there is no drift.
