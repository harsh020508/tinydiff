# Security Policy

## Reporting a Vulnerability

If you discover a security vulnerability in `tinydiff`, please do **not** open a public issue.
Instead, report it privately via GitHub Security Advisories on `harsh020508/tinydiff`.

- Acknowledgement within 3 business days.
- An initial assessment (affected versions, severity) within 10 business days.
- A fix or mitigation released as a patch version as soon as practical, credited
  in the advisory unless you ask otherwise.

## Supported Versions

| Version | Supported |
| :--- | :--- |
| Latest `0.x` release | Yes |
| Older `0.x` releases | No — upgrade to the latest patch |

The project is pre-1.0; security fixes ship in the newest release only.

## Design Guarantees

- `tinydiff` makes zero network calls at runtime and collects zero telemetry. A
  push only happens after the user confirms `P` in the rail.
- Hook scripts invoke `tinydiff signal` with `Stdio::null()` and write only the
  adapter's expected stdout protocol.
- JSON config edits create a `.tinydiff.bak` backup before modifying existing
  files and refuse to strip JSONC comments silently.
- `tinydiff setup --dry-run` writes nothing and prints the real diff: the
  preview runs the installer against a sandboxed copy of the config. Uninstall
  removes only the managed entries and restores a file byte-for-byte when
  nothing else changed; a config you edit after installing is never overwritten
  from the backup. Both properties are covered by
  `tests/setup_roundtrip_tests.rs` for every adapter.
- Reverts are journaled under `.git/tinydiff/undo/` with mode `0600` on Unix.
- Push Lock's one-time allow file is mode `0600`, expires after 30 seconds and
  is removed by a drop guard on success, failure and panic.

## Verifying a release

Releases are built by the GitHub Actions workflow in
`.github/workflows/release.yml`, and each archive gets a Sigstore build-provenance
attestation (`actions/attest-build-provenance`) next to its `.sha256` file. The
installers always verify the checksum; they also verify the attestation when
`gh` is installed.

```sh
gh attestation verify tinydiff-<target>.tar.gz --repo harsh020508/tinydiff
sha256sum -c tinydiff-<target>.tar.gz.sha256
```

`gh attestation verify` fails unless the archive was built by this repository's
release workflow from a run identified by the GitHub OIDC token. A checksum
alone only proves the bytes arrived intact; the attestation is what ties them to
the build.

The npm packages are published with `npm publish --provenance`, so
`npm audit signatures` in a project that installed `@tinydiff/cli` verifies the
same link.

## Push Lock: a guardrail, not a sandbox

Push Lock is defense in depth against an agent that ignores instructions. It is
not an operating-system security boundary and it cannot stop a determined
process with the same privileges as the user.

Layers, from strongest to weakest:

1. A managed `pre-push` hook in the repository's **shared** `.git/hooks/pre-push`.
   A confirmed `P` push mints a one-time nonce in `.git/tinydiff-push-allow`,
   passes `TINYDIFF_PUSH_TOKEN` only to that child, and deletes the file
   afterwards. The lock marker and the allow file live in the common git
   directory, so one lock covers the main worktree and every linked worktree.
2. Agent pre-tool guards for Claude Code (`PreToolUse`), OpenCode
   (`tool.execute.before`), and Gemini/Qwen (`BeforeTool`). The guard sees
   through env assignments, wrappers such as `env`/`sudo`/`xargs`, nested
   `sh -c`/`eval` payloads, git aliases and `git submodule foreach`.
3. A temporary `git` shim prepended to `PATH` by `tinydiff run -- <agent>` for
   adapters without a documented pre-tool hook. The shim forwards the real
   argv (`guard push --agent shim -- "$@"`), so a quoted path such as
   `git -C "my dir" push` keeps its argument boundaries.

Known limits, stated honestly:

- A repository with a custom `core.hooksPath` never has its hook files edited.
  The marker, agent guard and shim still apply, and `tinydiff doctor` plus the
  rail footer say so. A pre-push hook the user installs elsewhere is not
  managed.
- An existing `pre-push` hook that is not a POSIX-shell script (Python, Node,
  Ruby, ...) is left byte-for-byte untouched: injecting the managed block under
  a foreign shebang would break every push. Those repositories keep the agent
  guard and the `run` shim only, and `tinydiff doctor` plus the rail footer
  report it.
- The guard blocks `git send-pack`, `git http-push`, inline `-c alias.*=push`
  aliases, `$`-expanded command words (`g=git; $g push`) and command
  substitution (`$(echo git) push`) while the lock is on. It cannot inspect a
  program that builds a push at runtime inside an interpreter (`python -c ...`);
  such commands are caught only when the literal text `git ... push` appears.
  Inline `gh`/API tools are outside the scope described below.
- `git push --no-verify` skips hooks. It is still blocked by the agent guard and
  the `tinydiff run` shim, but a shell outside those layers is not covered.
- Third-party API tools that push on the user's behalf (`gh pr create`,
  `gh repo sync`, hosting dashboards) do not invoke `git push` and are outside
  Push Lock's scope.
- Agents without a documented pre-tool hook are only covered by the managed
  hook and the `tinydiff run` shim. Running the agent directly, outside
  `tinydiff run`, leaves only the hook.
- The guard is deliberately conservative: a command that merely mentions a push
  (for example `echo "git push"`) is blocked. Unlock with `L` when that is too
  strict.
