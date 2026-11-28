# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in `tinydiff`, please do **not** open a public issue.
Instead, report it privately via GitHub Security Advisories on `harsh020508/tinydiff`.

## Design Guarantees

- `tinydiff` makes zero network calls at runtime and collects zero telemetry.
- Hook scripts invoke `tinydiff signal` with `Stdio::null()` and write only the adapter's expected stdout protocol.
- JSON config edits create a `.tinydiff.bak` backup before modifying existing files and refuse to strip JSONC comments silently.
