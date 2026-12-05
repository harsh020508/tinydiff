'use strict';

// Runs the published launcher against a fake platform package, so the success
// path (resolve optionalDependency -> spawn binary -> forward stdio and exit
// code) is exercised without downloading a real release.

const assert = require('node:assert/strict');
const { spawnSync } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { test } = require('node:test');

const LAUNCHER = path.join(__dirname, '..', 'bin', 'tinydiff.js');
const PLATFORM = `${process.platform}-${process.arch}`;
const PACKAGES = {
  'darwin-arm64': '@tinydiff/darwin-arm64',
  'darwin-x64': '@tinydiff/darwin-x64',
  'linux-arm64': '@tinydiff/linux-arm64',
  'linux-x64': '@tinydiff/linux-x64',
  'win32-arm64': '@tinydiff/win32-arm64',
  'win32-x64': '@tinydiff/win32-x64',
};
const BINARY = process.platform === 'win32' ? 'tinydiff.exe' : 'tinydiff';
const SKIP = PACKAGES[PLATFORM]
  ? false
  : `no prebuilt package for ${PLATFORM}`;

// Builds a throwaway install tree: app/bin/tinydiff.js plus one optional
// dependency under app/node_modules, exactly where require.resolve looks.
function sandbox({ manifest = true, binary = true } = {}) {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'tinydiff-launcher-'));
  const app = path.join(root, 'app');
  fs.mkdirSync(path.join(app, 'bin'), { recursive: true });
  fs.copyFileSync(LAUNCHER, path.join(app, 'bin', 'tinydiff.js'));

  const packageDir = path.join(
    app,
    'node_modules',
    ...PACKAGES[PLATFORM].split('/')
  );
  fs.mkdirSync(path.join(packageDir, 'bin'), { recursive: true });

  if (manifest) {
    fs.writeFileSync(
      path.join(packageDir, 'package.json'),
      JSON.stringify({ name: PACKAGES[PLATFORM], version: '0.0.0-test' })
    );
  }

  if (binary) {
    // The fake native binary exercises spawn/stdio/exit-code forwarding.
    const target = path.join(packageDir, 'bin', BINARY);
    if (process.platform === 'win32') {
      // Windows Node is self-contained; a copy works.
      fs.copyFileSync(process.execPath, target);
    } else {
      // Unix Node may `@rpath`-link `libnode.*.dylib` relative to its own
      // location; copying it would break dyld. Use a `#!/bin/sh` shim that
      // execs the REAL `node` (so `@executable_path/../lib` still resolves),
      // no shell features, no wrapper rewriting, no tinydiff involvement.
      fs.writeFileSync(target, `#!/bin/sh\nexec ${shellQuote(process.execPath)} "$@"\n`);
      fs.chmodSync(target, 0o755);
    }
  }

  return { app, root };
}

function shellQuote(value) {
  // Single-quote for /bin/sh; escape embedded single quotes.
  return `'` + value.replace(/'/g, `'\\''`) + `'`;
}

function run(app, args) {
  return spawnSync(
    process.execPath,
    [path.join(app, 'bin', 'tinydiff.js'), ...args],
    { encoding: 'utf8' }
  );
}

function withSandbox(t, options) {
  const sandboxed = sandbox(options);
  t.after(() =>
    fs.rmSync(sandboxed.root, {
      recursive: true,
      force: true,
      // Windows keeps the handle of a just-exited `.exe` open for a moment,
      // so a single unlink can fail with EBUSY. Retry with backoff (100 ms,
      // 200 ms, ...) instead of flaking during teardown.
      maxRetries: 10,
      retryDelay: 100,
    })
  );
  return sandboxed.app;
}

test(
  'launcher forwards argv and stdout to the platform binary',
  { skip: SKIP },
  (t) => {
    const app = withSandbox(t);

    const result = run(app, [
      '-e',
      'process.stdout.write(process.argv.slice(1).join("|"))',
      'alpha',
      'beta',
    ]);

    assert.equal(result.status, 0, result.stderr);
    assert.equal(result.stdout, 'alpha|beta');
    assert.equal(result.stderr, '');
  }
);

test('launcher propagates the binary exit code', { skip: SKIP }, (t) => {
  const app = withSandbox(t);

  const result = run(app, ['-e', 'process.exit(7)']);

  assert.equal(result.status, 7, result.stderr);
});

test('launcher reports a missing optional dependency', { skip: SKIP }, (t) => {
  const app = withSandbox(t, { manifest: false, binary: false });

  const result = run(app, ['--version']);

  assert.equal(result.status, 1);
  assert.match(
    result.stderr,
    new RegExp(`optional dependency ${PACKAGES[PLATFORM]} is missing`)
  );
  assert.match(result.stderr, /npm i -g @tinydiff\/cli/);
});

test('platform map matches optionalDependencies and platform directories', () => {
  const source = fs.readFileSync(LAUNCHER, 'utf8');
  const block = source.match(/const PLATFORM_PACKAGES = \{([\s\S]*?)\};/);
  assert.ok(block, 'PLATFORM_PACKAGES block is present');
  const keys = [...block[1].matchAll(/'([a-z0-9]+-[a-z0-9]+)':/g)]
    .map((match) => match[1])
    .sort();

  const manifest = JSON.parse(
    fs.readFileSync(path.join(__dirname, '..', 'package.json'), 'utf8')
  );
  const dependencies = Object.keys(manifest.optionalDependencies)
    .map((name) => name.replace('@tinydiff/', ''))
    .sort();
  const directories = fs
    .readdirSync(path.join(__dirname, '..', '..', 'platforms'))
    .sort();

  assert.deepEqual(keys, dependencies);
  assert.deepEqual(keys, directories);
});

test('launcher reports a package without a binary', { skip: SKIP }, (t) => {
  const app = withSandbox(t, { binary: false });

  const result = run(app, ['--version']);

  assert.equal(result.status, 1);
  assert.match(result.stderr, /does not contain bin\//);
  assert.match(result.stderr, /reinstall with `npm i -g @tinydiff\/cli`/i);
});
