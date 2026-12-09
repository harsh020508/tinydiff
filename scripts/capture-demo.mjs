#!/usr/bin/env node
// Encode the animated demo GIF from the real renders in target/demo-html.
//
//   cargo run --example render_assets -- --demo
//   node scripts/capture-demo.mjs   # ffmpeg -> assets/demo.gif (1280x720)
//
// The Rust example emits DEMO_FRAMES frames at DEMO_FPS (120 @ 10fps =
// 12s): typed prompt, spinners, diff lines revealing one by one, moving
// selection, pulsing rail highlight, sliding captions, progress bar.
// Each frame is screenshot with a fresh headless Edge/Chrome launch
// (same browser lookup as capture-assets.mjs; a reused CDP session
// proved flaky in headless Edge — single frames hang unresponsively),
// then ffmpeg encodes a palette GIF. No tmux/VHS required
// (assets/demo.tape remains the live-terminal variant).

import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import process from 'node:process';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const htmlDir = path.join(root, 'target', 'demo-html');
const frameDir = path.join(root, 'target', 'demo-frames');
const out = path.join(root, 'assets', 'demo.gif');

// Must match DEMO_FPS in examples/render_assets.rs.
const FPS = 10;
const WIDTH = 1280;
const HEIGHT = 720;

function fail(message) {
  console.error(`capture-demo: ${message}`);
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
    if (fs.existsSync(candidate)) return candidate;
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
      if (found && fs.existsSync(found)) return found;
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
  return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) };
}

const browser = findBrowser();
if (!browser) fail('no headless Edge/Chrome found; set CHROME_PATH to a browser executable');
if (!fs.existsSync(htmlDir)) {
  fail('target/demo-html is missing; run `cargo run --example render_assets -- --demo` first');
}
try {
  execFileSync('ffmpeg', ['-version'], { stdio: 'ignore' });
} catch {
  fail('ffmpeg not on PATH; install it (e.g. `winget install Gyan.FFmpeg` on Windows)');
}

const frames = fs
  .readdirSync(htmlDir)
  .filter((name) => /^demo-\d+\.html$/.test(name))
  .sort();
if (frames.length === 0) fail(`no demo frames in ${htmlDir}`);
const numbers = frames.map((name) => Number(name.slice(5, -5)));
if (!numbers.every((value, index) => value === numbers[0] + index)) {
  fail(`demo frames in ${htmlDir} are not contiguous; re-run render_assets --demo`);
}

fs.rmSync(frameDir, { recursive: true, force: true });
fs.mkdirSync(frameDir, { recursive: true });
fs.mkdirSync(path.dirname(out), { recursive: true });

const profile = fs.mkdtempSync(path.join(os.tmpdir(), 'tinydiff-demo-'));
try {
  frames.forEach((name, index) => {
    const html = path.join(htmlDir, name);
    const png = path.join(frameDir, name.replace(/\.html$/, '.png'));
    let lastError;
    for (let attempt = 0; attempt < 2 && !fs.existsSync(png); attempt += 1) {
      try {
        execFileSync(
          browser,
          [
            '--headless=new',
            '--disable-gpu',
            '--hide-scrollbars',
            '--force-device-scale-factor=1.6',
            '--window-size=800,450',
            `--user-data-dir=${profile}`,
            '--virtual-time-budget=2500',
            '--no-first-run',
            '--disable-extensions',
            `--screenshot=${png}`,
            `file:///${html.replace(/\\/g, '/')}`,
          ],
          { stdio: ['ignore', 'ignore', 'pipe'], timeout: 120_000 }
        );
      } catch (error) {
        lastError = error;
        fs.rmSync(png, { force: true });
      }
    }
    if (!fs.existsSync(png)) {
      fail(`browser did not write ${png} after 2 attempts: ${lastError?.message ?? 'unknown error'}`);
    }
    const size = pngSize(png);
    if (size.width !== WIDTH || size.height !== HEIGHT) {
      fail(`${name}: expected ${WIDTH}x${HEIGHT}, got ${size.width}x${size.height}`);
    }
    if ((index + 1) % 20 === 0) console.log(`capture-demo: ${index + 1}/${frames.length} frames`);
  });
} finally {
  try {
    fs.rmSync(profile, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
  } catch {
    // Browser may still be releasing the profile; it is under os.tmpdir().
  }
}

execFileSync(
  'ffmpeg',
  [
    '-y',
    '-framerate',
    String(FPS),
    '-i',
    path.join(frameDir, 'demo-%03d.png'),
    '-filter_complex',
    '[0:v]split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=bayer:bayer_scale=5',
    '-loop',
    '0',
    out,
  ],
  { stdio: ['ignore', 'ignore', 'pipe'], timeout: 300_000 }
);
if (!fs.existsSync(out)) fail(`ffmpeg did not write ${out}`);

const seconds = (frames.length / FPS).toFixed(1);
console.log(
  `demo.gif  ${WIDTH}x${HEIGHT}  ${frames.length} frames @ ${FPS}fps  ${seconds}s  ` +
    `${(fs.statSync(out).size / 1024).toFixed(1)} KiB`
);
console.log('capture-demo: wrote assets/demo.gif');
