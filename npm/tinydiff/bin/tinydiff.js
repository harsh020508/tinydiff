#!/usr/bin/env node
'use strict';

// Thin launcher: resolve the prebuilt native binary from the matching
// optionalDependency and exec it with inherited stdio. No runtime deps.

const { spawn } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');

const PLATFORM_PACKAGES = {
  'darwin-arm64': '@tinydiff/darwin-arm64',
  'darwin-x64': '@tinydiff/darwin-x64',
  'linux-x64': '@tinydiff/linux-x64',
  'linux-arm64': '@tinydiff/linux-arm64',
  'win32-arm64': '@tinydiff/win32-arm64',
  'win32-x64': '@tinydiff/win32-x64',
};

function fail(message) {
  process.stderr.write(`tinydiff: ${message}\n`);
  process.exitCode = 1;
}

function main() {
  const platform = `${process.platform}-${process.arch}`;
  const packageName = PLATFORM_PACKAGES[platform];

  if (!packageName) {
    fail(
      `no prebuilt binary for ${platform}. ` +
        'Install from source with `cargo install tinydiff`, or open an issue.'
    );
    return;
  }

  let manifest;
  try {
    manifest = require.resolve(`${packageName}/package.json`);
  } catch {
    fail(
      `the optional dependency ${packageName} is missing. ` +
        'Reinstall with `npm i -g @tinydiff/cli` (or use `npx @tinydiff/cli@latest`).'
    );
    return;
  }

  const executable =
    process.platform === 'win32' ? 'tinydiff.exe' : 'tinydiff';
  const binary = path.join(path.dirname(manifest), 'bin', executable);

  if (!fs.existsSync(binary)) {
    fail(
      `the ${packageName} package does not contain bin/${executable}. ` +
        'Reinstall with `npm i -g @tinydiff/cli`.'
    );
    return;
  }

  const child = spawn(binary, process.argv.slice(2), { stdio: 'inherit' });

  const forward = (signal) => {
    if (!child.killed) {
      child.kill(signal);
    }
  };
  process.on('SIGINT', forward);
  process.on('SIGTERM', forward);

  child.on('error', (error) => {
    fail(`cannot start ${binary}: ${error.message}`);
  });

  child.on('exit', (code, signal) => {
    if (signal) {
      process.kill(process.pid, signal);
      return;
    }
    process.exitCode = code === null ? 1 : code;
  });
}

main();
