# Contributing to `tinydiff`

Thank you for contributing!

## Development Setup

Requires Rust **1.88+** (`rust-version` in `Cargo.toml`) and Node.js (for `npm` launcher tests and theme generation).

Run the local verification gate before opening a pull request:

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo package --locked
cargo doc --no-deps
node --test npm/tinydiff/test/launcher.test.js
```

The release binary must stay dependency-free beyond the crates already listed in
`Cargo.toml`. New runtime dependencies need a clear justification and a measured
size cost; the `examples/` and `scripts/` trees never ship with the crate.

## Theme Palette Generation

Built-in OpenCode and Gemini CLI palettes live in `src/theme/generated.rs` and are produced by:

```sh
node scripts/gen-themes.mjs
```

Run `node scripts/gen-themes.mjs --check` to verify there is no drift.
