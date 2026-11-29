#!/usr/bin/env node
// Rasterize the real Tinydiff renders in target/asset-html at 2x DPR.
//
//   cargo run --example render_assets
//   node scripts/capture-assets.mjs
//
// Uses a locally installed headless Edge/Chrome. No npm or Rust dependencies.

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const htmlDir = path.join(root, 'target', 'asset-html');
const assetDir = path.join(root, 'assets');

const targets = [
  { name: 'hero-preview', width: 1600, height: 900 },
  { name: 'feature-push-lock', width: 1280, height: 420 },
  { name: 'feature-workflow', width: 1440, height: 520 },
  { name: 'themes-showcase', width: 1440, height: 560 },
  { name: 'social-preview', width: 1280, height: 640, maxBytes: 1024 * 1024 },
];

function fail(message) {
  console.error(`capture-assets: ${message}`);
  process.exit(1);
}

function findBrowser() {
  const candidates = [
    process.env.CHROME_PATH,
    process.env.MSEDGE_PATH,
    'C:/Program Files (x86)/Microsoft/Edge/Application/msedge.exe',
    'C:/Program Files/Microsoft/Edge/Application/msedge.exe',
    'C:/Program Files/Google/Chrome/Application/chrome.exe',
    'C:/Program Files (x86)/Google/Chrome/Application/chrome.exe',
    '/Applications/Google Chrome.app/Contents/MacOS/Google Chrome',
    '/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge',
    '/usr/bin/google-chrome',
    '/usr/bin/google-chrome-stable',
    '/usr/bin/chromium',
    '/usr/bin/chromium-browser',
    '/snap/bin/chromium',
  ].filter(Boolean);
  for (const candidate of candidates) {
    if (fs.existsSync(candidate)) {
      return candidate;
    }
  }
  for (const name of ['google-chrome', 'chromium', 'chromium-browser', 'msedge', 'chrome']) {
    try {
      const found = execFileSync(process.platform === 'win32' ? 'where' : 'which', [name], {
        encoding: 'utf8',
        stdio: ['ignore', 'pipe', 'ignore'],
      })
        .split(/\r?\n/)
        .map((line) => line.trim())
        .find(Boolean);
      if (found && fs.existsSync(found)) {
        return found;
      }
    } catch {
      // Keep looking.
    }
  }
  return undefined;
}

function pngSize(file) {
  const buffer = fs.readFileSync(file);
  if (buffer.length < 24 || buffer.toString('ascii', 1, 4) !== 'PNG') {
    fail(`${file} is not a PNG`);
  }
  return {
    width: buffer.readUInt32BE(16),
    height: buffer.readUInt32BE(20),
    bytes: buffer.length,
  };
}

const browser = findBrowser();
if (!browser) {
  fail('no headless Edge/Chrome found; set CHROME_PATH to a browser executable');
}
if (!fs.existsSync(htmlDir)) {
  fail('target/asset-html is missing; run `cargo run --example render_assets` first');
}
fs.mkdirSync(assetDir, { recursive: true });

const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'tinydiff-capture-'));
const results = [];
try {
  for (const target of targets) {
    const html = path.join(htmlDir, `${target.name}.html`);
    if (!fs.existsSync(html)) {
      fail(`missing ${html}`);
    }
    const out = path.join(assetDir, `${target.name}.png`);
    fs.rmSync(out, { force: true });
    execFileSync(
      browser,
      [
        '--headless=new',
        '--disable-gpu',
        '--hide-scrollbars',
        '--force-device-scale-factor=2',
        `--window-size=${target.width / 2},${target.height / 2}`,
        `--user-data-dir=${profile}`,
        '--virtual-time-budget=2500',
        '--no-first-run',
        '--disable-extensions',
        `--screenshot=${out}`,
        `file:///${html.replace(/\\/g, '/')}`,
      ],
      { stdio: ['ignore', 'ignore', 'pipe'], timeout: 120_000 }
    );
    if (!fs.existsSync(out)) {
      fail(`browser did not write ${out}`);
    }
    const size = pngSize(out);
    if (size.width !== target.width || size.height !== target.height) {
      fail(
        `${target.name}: expected ${target.width}x${target.height}, got ${size.width}x${size.height}`
      );
    }
    if (target.maxBytes && size.bytes >= target.maxBytes) {
      fail(`${target.name}: ${size.bytes} bytes must stay under ${target.maxBytes}`);
    }
    results.push({ ...target, ...size });
  }
} finally {
  fs.rmSync(profile, { recursive: true, force: true });
}

for (const result of results) {
  console.log(
    `${result.name}.png  ${result.width}x${result.height}  ${(result.bytes / 1024).toFixed(1)} KiB`
  );
}
console.log(`capture-assets: ${results.length} PNGs at 2x DPR`);
