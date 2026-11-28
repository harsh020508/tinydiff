#!/usr/bin/env node
// Generates `src/theme/generated.rs` from upstream OpenCode and Gemini CLI
// theme definitions. Run with `--check` in CI to verify there is no drift.

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const OUT = path.join(ROOT, "src", "theme", "generated.rs");

const OPENCODE_TREE_URL =
  "https://api.github.com/repos/anomalyco/opencode/contents/packages/tui/src/theme/assets?ref=dev";
const GEMINI_DARK_URL =
  "https://api.github.com/repos/google-gemini/gemini-cli/contents/packages/cli/src/ui/themes/builtin/dark";
const GEMINI_LIGHT_URL =
  "https://api.github.com/repos/google-gemini/gemini-cli/contents/packages/cli/src/ui/themes/builtin/light";

const CSS_COLORS = {
  white: 0xffffff,
  black: 0x101010,
  red: 0xd1383d,
  green: 0x2f7a44,
  blue: 0x2b5fa8,
  yellow: 0xb0851f,
  cyan: 0x318795,
  magenta: 0x9b4dca,
  gray: 0x6c7380,
  grey: 0x6c7380,
};

function normalize(name) {
  return name
    .toLowerCase()
    .replace(/[^a-z0-9]/g, "");
}

function parseHex(text) {
  if (typeof text !== "string") return null;
  const trimmed = text.trim().toLowerCase();
  if (trimmed in CSS_COLORS) return CSS_COLORS[trimmed];
  const hex = trimmed.startsWith("#") ? trimmed.slice(1) : trimmed;
  if (/^[0-9a-f]{6}$/.test(hex)) {
    return Number.parseInt(hex, 16);
  }
  if (/^[0-9a-f]{3}$/.test(hex)) {
    const r = hex[0] + hex[0];
    const g = hex[1] + hex[1];
    const b = hex[2] + hex[2];
    return Number.parseInt(r + g + b, 16);
  }
  if (/^[0-9a-f]{8}$/.test(hex)) {
    return Number.parseInt(hex.slice(0, 6), 16);
  }
  return null;
}

function mix(from, to, amount) {
  const ch = (shift) => {
    const a = (from >> shift) & 0xff;
    const b = (to >> shift) & 0xff;
    return Math.max(0, Math.min(255, Math.round(a + (b - a) * amount)));
  };
  return ((ch(16) << 16) | (ch(8) << 8) | ch(0)) >>> 0;
}

function luminance(rgb) {
  const r = (rgb >> 16) & 0xff;
  const g = (rgb >> 8) & 0xff;
  const b = rgb & 0xff;
  return (0.2126 * r + 0.7152 * g + 0.0722 * b) / 255.0;
}

function avoidPureBlack(rgb) {
  return rgb === 0 ? 0x101010 : rgb;
}

function resolveOpenCodeToken(value, defs, mode, seen = new Set()) {
  if (typeof value === "string") {
    const hex = parseHex(value);
    if (hex !== null) return hex;
    if (defs && value in defs && !seen.has(value)) {
      seen.add(value);
      return resolveOpenCodeToken(defs[value], defs, mode, seen);
    }
    return null;
  }
  if (value && typeof value === "object") {
    const picked = value[mode] ?? value.default ?? value.dark ?? value.light;
    if (picked !== undefined) {
      return resolveOpenCodeToken(picked, defs, mode, seen);
    }
  }
  return null;
}

function buildSeedFromOpenCode(json, mode) {
  const defs = json.defs ?? {};
  const tokens = json.theme ?? {};
  const pick = (...keys) => {
    for (const key of keys) {
      if (key in tokens) {
        const c = resolveOpenCodeToken(tokens[key], defs, mode);
        if (c !== null) return c;
      }
    }
    return null;
  };
  const fallbackBg = mode === "light" ? 0xfafafa : 0x181818;
  const fallbackText = mode === "light" ? 0x1c1c1c : 0xe4e4e4;
  const bg = avoidPureBlack(pick("background", "bg") ?? fallbackBg);
  const panel = avoidPureBlack(
    pick("backgroundPanel", "backgroundElement") ??
      mix(bg, mode === "light" ? 0xe5e5e5 : 0x2a2a2a, 0.5)
  );
  const active = avoidPureBlack(
    pick("backgroundElement", "backgroundMenu") ??
      mix(bg, mode === "light" ? 0xdcdcdc : 0x353535, 0.6)
  );
  const border = avoidPureBlack(
    pick("border", "borderSubtle") ?? mix(bg, fallbackText, 0.2)
  );
  const text = avoidPureBlack(pick("text") ?? fallbackText);
  const muted = avoidPureBlack(
    pick("textMuted", "syntaxComment") ?? mix(bg, text, 0.55)
  );
  const accent = avoidPureBlack(pick("primary", "accent", "secondary") ?? 0x7aa2f7);
  const added = avoidPureBlack(
    pick("diffAdded", "success") ?? (mode === "light" ? 0x1f7a42 : 0x7fd88f)
  );
  const removed = avoidPureBlack(
    pick("diffRemoved", "error") ?? (mode === "light" ? 0xb83a3a : 0xe06c75)
  );
  const keyword = avoidPureBlack(pick("syntaxKeyword") ?? accent);
  const string = avoidPureBlack(pick("syntaxString") ?? added);
  const comment = avoidPureBlack(pick("syntaxComment") ?? muted);
  const number = avoidPureBlack(pick("syntaxNumber") ?? accent);
  const ty = avoidPureBlack(pick("syntaxType") ?? accent);
  return {
    bg,
    panel,
    active,
    border,
    text,
    muted,
    accent,
    added,
    removed,
    keyword,
    string,
    comment,
    number,
    ty,
  };
}

function extractGeminiSeed(tsSource, defaultMode) {
  const nameMatch = tsSource.match(/new Theme\(\s*['"]([^'"]+)['"]\s*,\s*['"](dark|light)['"]/);
  if (!nameMatch) return null;
  const displayName = nameMatch[1];
  const mode = nameMatch[2] || defaultMode;
  if (displayName.toLowerCase() === "ansi" || displayName.toLowerCase() === "ansi light") {
    return null;
  }

  const readField = (field) => {
    const re = new RegExp(`${field}\\s*:\\s*['"]([^'"]+)['"]`);
    const m = tsSource.match(re);
    return m ? parseHex(m[1]) : null;
  };

  const fallbackBg = mode === "light" ? 0xf9fafc : 0x131720;
  const fallbackText = mode === "light" ? 0x1a1e26 : 0xe2e6ee;
  const bg = avoidPureBlack(readField("Background") ?? fallbackBg);
  const text = avoidPureBlack(readField("Foreground") ?? fallbackText);
  const isLight = luminance(bg) >= 0.5 || mode === "light";
  const panel = avoidPureBlack(mix(bg, isLight ? 0xe5e8ee : 0x2a2f3a, 0.35));
  const active = avoidPureBlack(mix(bg, isLight ? 0xd8dde6 : 0x353b48, 0.5));
  const muted = avoidPureBlack(readField("Comment") ?? readField("Gray") ?? mix(bg, text, 0.5));
  const border = avoidPureBlack(mix(bg, text, 0.22));
  const accent = avoidPureBlack(readField("AccentBlue") ?? readField("LightBlue") ?? 0x8ab4f8);
  const added = avoidPureBlack(
    readField("AccentGreen") ?? (isLight ? 0x1f7a42 : 0x7ddba0)
  );
  const removed = avoidPureBlack(
    readField("AccentRed") ?? (isLight ? 0xb0323c : 0xef7a85)
  );
  const keyword = avoidPureBlack(readField("AccentPurple") ?? accent);
  const string = avoidPureBlack(readField("AccentGreen") ?? added);
  const comment = avoidPureBlack(readField("Comment") ?? muted);
  const number = avoidPureBlack(readField("AccentYellow") ?? accent);
  const ty = avoidPureBlack(readField("AccentCyan") ?? accent);

  return {
    key: normalize(displayName),
    mode,
    seed: {
      bg,
      panel,
      active,
      border,
      text,
      muted,
      accent,
      added,
      removed,
      keyword,
      string,
      comment,
      number,
      ty,
    },
  };
}

function authHeaders() {
  const headers = { "User-Agent": "tinydiff-gen-themes" };
  const token = process.env.GITHUB_TOKEN || process.env.GH_TOKEN;
  if (token) {
    headers.Authorization = `Bearer ${token}`;
  }
  return headers;
}

async function fetchWithRetry(url, retries = 3) {
  let lastErr;
  for (let i = 0; i < retries; i++) {
    try {
      const res = await fetch(url, { headers: authHeaders() });
      if (!res.ok) {
        throw new Error(`HTTP ${res.status} for ${url}`);
      }
      return res;
    } catch (err) {
      lastErr = err;
      if (i + 1 < retries) {
        await new Promise((r) => setTimeout(r, 400 * (i + 1)));
      }
    }
  }
  throw lastErr;
}

async function fetchJson(url) {
  const res = await fetchWithRetry(url);
  return res.json();
}

async function fetchText(url) {
  const res = await fetchWithRetry(url);
  return res.text();
}

function fmtHex(n) {
  return `0x${(n >>> 0).toString(16).padStart(6, "0")}`;
}

function fmtSeed(s) {
  return `seed!(${[
    s.bg,
    s.panel,
    s.active,
    s.border,
    s.text,
    s.muted,
    s.accent,
    s.added,
    s.removed,
    s.keyword,
    s.string,
    s.comment,
    s.number,
    s.ty,
  ]
    .map(fmtHex)
    .join(", ")})`;
}

async function main() {
  const checkOnly = process.argv.includes("--check");
  const entries = new Map(); // `${key}:${mode}` -> Seed

  // 1. OpenCode themes
  const ocList = await fetchJson(OPENCODE_TREE_URL);
  const ocFiles = ocList.filter((f) => f.type === "file" && f.name.endsWith(".json"));
  await Promise.all(
    ocFiles.map(async (f) => {
      const json = await fetchJson(f.download_url);
      const baseName = f.name.replace(/\.json$/, "");
      const key = normalize(baseName);
      for (const mode of ["dark", "light"]) {
        const seed = buildSeedFromOpenCode(json, mode);
        entries.set(`${key}:${mode}`, { key, mode, seed });
      }
    })
  );

  // 2. Gemini CLI themes (dark & light)
  for (const [url, defaultMode] of [
    [GEMINI_DARK_URL, "dark"],
    [GEMINI_LIGHT_URL, "light"],
  ]) {
    const list = await fetchJson(url);
    const tsFiles = list.filter((f) => f.type === "file" && f.name.endsWith(".ts"));
    await Promise.all(
      tsFiles.map(async (f) => {
        const src = await fetchText(f.download_url);
        const parsed = extractGeminiSeed(src, defaultMode);
        if (!parsed) return;
        entries.set(`${parsed.key}:${parsed.mode}`, parsed);
        // Gemini light-only themes (e.g. "Google Code", "Xcode") must resolve
        // to their light palette even when the terminal is dark.
        if (parsed.mode === "light" && !entries.has(`${parsed.key}:dark`)) {
          entries.set(`${parsed.key}:dark`, {
            key: parsed.key,
            mode: "dark",
            seed: parsed.seed,
          });
        }
      })
    );
  }

  const sorted = [...entries.values()].sort((a, b) =>
    `${a.key}:${a.mode}`.localeCompare(`${b.key}:${b.mode}`)
  );

  const lines = [
    "// @generated by scripts/gen-themes.mjs — do not edit by hand.",
    "",
    "use super::{Mode, Seed};",
    "",
    "#[rustfmt::skip]",
    "pub(super) fn lookup(key: &str, mode: Mode) -> Option<Seed> {",
    "    let mode_key = match mode {",
    "        Mode::Dark => \"dark\",",
    "        Mode::Light => \"light\",",
    "    };",
    "    Some(match (key, mode_key) {",
  ];
  for (const item of sorted) {
    lines.push(
      `        (${JSON.stringify(item.key)}, ${JSON.stringify(item.mode)}) => ${fmtSeed(item.seed)},`
    );
  }
  lines.push("        _ => return None,");
  lines.push("    })");
  lines.push("}");
  lines.push("");

  const output = lines.join("\n");
  if (checkOnly) {
    const current = fs.existsSync(OUT) ? fs.readFileSync(OUT, "utf8") : "";
    if (current !== output) {
      console.error("src/theme/generated.rs is out of date; run `node scripts/gen-themes.mjs`");
      process.exit(1);
    }
    console.log(`src/theme/generated.rs is up to date (${sorted.length} entries)`);
    return;
  }

  fs.writeFileSync(OUT, output, "utf8");
  console.log(`wrote ${OUT} (${sorted.length} entries)`);
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
