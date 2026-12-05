set windows-shell := ["powershell.exe", "-NoLogo", "-Command"]

# Format check
fmt:
    cargo fmt --check

# Clippy lint gate across all targets
lint:
    cargo clippy --all-targets -- -D warnings

# Run all Rust tests
test:
    cargo test

# Build docs without dependencies
doc:
    cargo doc --no-deps

# Verify crate packaging with lockfile
package:
    cargo package --locked

# Run npm wrapper unit tests
npm-test:
    node --test npm/tinydiff/test/launcher.test.js

# Verify generated theme palettes are up to date
themes-check:
    node scripts/gen-themes.mjs --check

# Regenerate theme palettes from upstream definitions
themes:
    node scripts/gen-themes.mjs

# Supply-chain / advisory / license checks (requires cargo-deny)
deny:
    cargo deny check

# Run the full local verification gate
ci: fmt lint test package doc npm-test themes-check
