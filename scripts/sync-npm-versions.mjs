#!/usr/bin/env node
// Keep Cargo.toml, npm/tinydiff and every npm/platforms package on one version.
//
//   node scripts/sync-npm-versions.mjs              # use the Cargo.toml version
//   node scripts/sync-npm-versions.mjs --version v1.2.3
//   node scripts/sync-npm-versions.mjs --check      # exit 1 if anything drifts

import { readdir, readFile, writeFile } from 'node:fs/promises';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const args = process.argv.slice(2);
const check = args.includes('--check');
const versionFlag = args.indexOf('--version');
const requested = versionFlag >= 0 ? args[versionFlag + 1] : undefined;

function die(message) {
  console.error(`sync-npm-versions: ${message}`);
  process.exit(1);
}

const semver =
  /^\d+\.\d+\.\d+(?:-[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?(?:\+[0-9A-Za-z.-]+)?$/;

const cargoPath = path.join(root, 'Cargo.toml');
const cargo = await readFile(cargoPath, 'utf8');
const cargoMatch = cargo.match(/^version\s*=\s*"([^"]+)"/m);
if (!cargoMatch) {
  die('could not find the package version in Cargo.toml');
}
const cargoVersion = cargoMatch[1];

const version = (requested ?? cargoVersion).replace(/^v/, '');
if (!semver.test(version)) {
  die(`invalid version "${version}"`);
}

const drift = [];
let written = 0;

function aligned(data) {
  const next = { ...data, version };
  if (data.optionalDependencies) {
    next.optionalDependencies = Object.fromEntries(
      Object.entries(data.optionalDependencies).map(([name]) => [name, version])
    );
  }
  return `${JSON.stringify(next, null, 2)}\n`;
}

async function syncJson(file) {
  const original = await readFile(file, 'utf8');
  const data = JSON.parse(original);
  const optionalDrift = Object.values(data.optionalDependencies ?? {}).some(
    (value) => value !== version
  );
  if (data.version === version && !optionalDrift) {
    return;
  }
  drift.push(path.relative(root, file));
  if (!check) {
    await writeFile(file, aligned(data));
    written += 1;
  }
}

if (cargoVersion !== version) {
  drift.push('Cargo.toml');
  if (!check) {
    const next = cargo.replace(
      /^version\s*=\s*"[^"]+"/m,
      `version = "${version}"`
    );
    await writeFile(cargoPath, next);
    written += 1;
  }
}

await syncJson(path.join(root, 'npm/tinydiff/package.json'));

const platformsDir = path.join(root, 'npm/platforms');
for (const entry of (await readdir(platformsDir, { withFileTypes: true })).sort(
  (a, b) => a.name.localeCompare(b.name)
)) {
  if (!entry.isDirectory()) {
    continue;
  }
  await syncJson(path.join(platformsDir, entry.name, 'package.json'));
}

if (check && drift.length > 0) {
  console.error(`sync-npm-versions: out of sync: ${drift.join(', ')}`);
  process.exit(1);
}

if (written > 0) {
  console.log(`sync-npm-versions: aligned ${written} file(s) to ${version}`);
} else {
  console.log(`sync-npm-versions: already at ${version}`);
}
