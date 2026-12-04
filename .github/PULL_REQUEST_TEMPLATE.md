## Summary

- What does this change do, and why?

## Verification Gate

- [ ] `cargo fmt --check`
- [ ] `cargo clippy --all-targets -- -D warnings`
- [ ] `cargo test`
- [ ] `cargo package --locked`
- [ ] `cargo doc --no-deps`
- [ ] `node --test npm/tinydiff/test/launcher.test.js`
- [ ] `node scripts/gen-themes.mjs --check`

## Invariants

- [ ] No runtime network calls or telemetry added
- [ ] All Git invocations use `crate::gitcmd`
- [ ] Push Lock guarantees and documented limits remain intact
- [ ] New runtime dependencies (if any) are justified with binary size impact
