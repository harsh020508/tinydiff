#!/usr/bin/env node
// Generate a Homebrew formula for a tinydiff release.
//
// Usage:
//   node scripts/generate-homebrew-formula.mjs --version v0.1.0 --checksums dist/
//   node scripts/generate-homebrew-formula.mjs --version 0.1.0 --sha256-darwin-arm64 <sha> ...
//
// Outputs a Ruby formula to stdout. Intended for publishing to harsh020508/homebrew-tap.

import { readdir, readFile } from 'node:fs/promises';
import path from 'node:path';
import process from 'node:process';

const args = process.argv.slice(2);

function arg(name) {
  const i = args.indexOf(name);
  return i >= 0 ? args[i + 1] : undefined;
}

function die(msg) {
  console.error(`generate-homebrew-formula: ${msg}`);
  process.exit(1);
}

const rawVersion = arg('--version') ?? die('missing --version');
const version = rawVersion.replace(/^v/, '');
if (!/^\d+\.\d+\.\d+(?:[-+][0-9A-Za-z.-]+)?$/.test(version)) {
  die(`invalid version: ${rawVersion}`);
}

const checksumsDir = arg('--checksums');
const repo = arg('--repo') ?? 'harsh020508/tinydiff';
const formulaName = arg('--name') ?? 'Tinydiff';
const className = formulaName.replace(/[^A-Za-z0-9]/g, '');

const targets = {
  'aarch64-apple-darwin': { os: 'macos', arch: 'arm', key: 'sha256-darwin-arm64' },
  'x86_64-apple-darwin': { os: 'macos', arch: 'intel', key: 'sha256-darwin-x64' },
  'x86_64-unknown-linux-gnu': { os: 'linux', arch: 'intel', key: 'sha256-linux-x64' },
  'aarch64-unknown-linux-gnu': { os: 'linux', arch: 'arm', key: 'sha256-linux-arm64' },
};

const shas = {};
for (const [target, meta] of Object.entries(targets)) {
  const fromArg = arg(`--${meta.key}`);
  if (fromArg) shas[target] = fromArg.trim();
}

if (checksumsDir) {
  for (const entry of await readdir(checksumsDir)) {
    const m = entry.match(/^tinydiff-(.+)\.tar\.gz\.sha256$/);
    if (!m || !targets[m[1]]) continue;
    const content = await readFile(path.join(checksumsDir, entry), 'utf8');
    const sha = content.trim().split(/\s+/)[0];
    if (sha) shas[m[1]] = sha;
  }
}

const missing = Object.keys(targets).filter((t) => !shas[t]);
if (missing.length) {
  die(`missing checksums for: ${missing.join(', ')} (provide --checksums dir or --sha256-* args)`);
}

const base = `https://github.com/${repo}/releases/download/v${version}`;

const formula = `class ${className} < Formula
  desc "Universal, auto-opening live diff rail for terminal AI coding agents"
  homepage "https://github.com/${repo}"
  version "${version}"
  license "MIT"

  on_macos do
    on_arm do
      url "${base}/tinydiff-aarch64-apple-darwin.tar.gz"
      sha256 "${shas['aarch64-apple-darwin']}"
    end
    on_intel do
      url "${base}/tinydiff-x86_64-apple-darwin.tar.gz"
      sha256 "${shas['x86_64-apple-darwin']}"
    end
  end

  on_linux do
    on_arm do
      url "${base}/tinydiff-aarch64-unknown-linux-gnu.tar.gz"
      sha256 "${shas['aarch64-unknown-linux-gnu']}"
    end
    on_intel do
      url "${base}/tinydiff-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "${shas['x86_64-unknown-linux-gnu']}"
    end
  end

  def install
    bin.install "tinydiff"
    generate_completions_from_executable(bin/"tinydiff", "completions")
    man1.install "tinydiff.1" if File.exist?("tinydiff.1")
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/tinydiff --version")
  end
end
`;

process.stdout.write(formula);
