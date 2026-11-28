#!/usr/bin/env node
// Generates the README visuals from the palettes in src/theme.rs and the rail
// layout in src/ui/. No dependencies; the PNG is rasterized by a local Chrome
// or Edge, so the Rust binary and crate graph stay untouched.
//
//   node scripts/generate-assets.mjs

import { execFileSync } from "node:child_process";
import { mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { pathToFileURL } from "node:url";

const ROOT = path.resolve(import.meta.dirname, "..");
const ASSETS = path.join(ROOT, "assets");
mkdirSync(ASSETS, { recursive: true });

const MONO =
  "'JetBrains Mono', 'SFMono-Regular', Menlo, Consolas, 'Liberation Mono', monospace";
const SANS =
  "Inter, 'Segoe UI', system-ui, -apple-system, BlinkMacSystemFont, sans-serif";

// --- palettes from src/theme.rs -------------------------------------------

const seeds = {
  opencode: {
    bg: 0x141414,
    panel: 0x1c1c1c,
    active: 0x262626,
    border: 0x2e2e2e,
    text: 0xe6e6e6,
    muted: 0x9a9a9a,
    accent: 0xfab283,
    added: 0x7fd88f,
    removed: 0xe06c75,
    keyword: 0xfab283,
    string: 0xa8d8a8,
    comment: 0x6b6b6b,
    number: 0xf0c987,
    type: 0x5c9cf5,
  },
  claude: {
    bg: 0x191817,
    panel: 0x201f1d,
    active: 0x2a2825,
    border: 0x34312d,
    text: 0xf0eee6,
    muted: 0xa09c93,
    accent: 0xd97757,
    added: 0x8ab27a,
    removed: 0xe0715f,
    keyword: 0xd97757,
    string: 0xa8c090,
    comment: 0x7a766e,
    number: 0xe0b080,
    type: 0x9db8d2,
  },
  everforest: {
    bg: 0x2b3339,
    panel: 0x232a2e,
    active: 0x323c42,
    border: 0x3a464c,
    text: 0xd3c6aa,
    muted: 0x859289,
    accent: 0xa7c080,
    added: 0xa7c080,
    removed: 0xe67e80,
    keyword: 0xe67e80,
    string: 0xa7c080,
    comment: 0x7a8478,
    number: 0xdbbc7f,
    type: 0x7fbbb3,
  },
  githubLight: {
    bg: 0xffffff,
    panel: 0xf6f8fa,
    active: 0xeaeef2,
    border: 0xd0d7de,
    text: 0x1f2328,
    muted: 0x59636e,
    accent: 0x0969da,
    added: 0x1a7f37,
    removed: 0xcf222e,
    keyword: 0xcf222e,
    string: 0x0a3069,
    comment: 0x6e7781,
    number: 0x0550ae,
    type: 0x953800,
  },
  latte: {
    bg: 0xeff1f5,
    panel: 0xe6e9ef,
    active: 0xdce0e8,
    border: 0xccd0da,
    text: 0x4c4f69,
    muted: 0x8c8fa1,
    accent: 0x8839ef,
    added: 0x40a02b,
    removed: 0xd20f39,
    keyword: 0x8839ef,
    string: 0x40a02b,
    comment: 0x9ca0b0,
    number: 0xfe640b,
    type: 0x1e66f5,
  },
  nord: {
    bg: 0x2e3440,
    panel: 0x292e39,
    active: 0x3b4252,
    border: 0x434c5e,
    text: 0xd8dee9,
    muted: 0x7f8a9f,
    accent: 0x88c0d0,
    added: 0xa3be8c,
    removed: 0xbf616a,
    keyword: 0x81a1c1,
    string: 0xa3be8c,
    comment: 0x616e88,
    number: 0xb48ead,
    type: 0x8fbcbb,
  },
  githubDark: {
    bg: 0x0d1117,
    panel: 0x161b22,
    active: 0x21262d,
    border: 0x30363d,
    text: 0xe6edf3,
    muted: 0x8b949e,
    accent: 0x58a6ff,
    added: 0x3fb950,
    removed: 0xf85149,
    keyword: 0xff7b72,
    string: 0xa5d6ff,
    comment: 0x8b949e,
    number: 0x79c0ff,
    type: 0xffa657,
  },
  mocha: {
    bg: 0x1e1e2e,
    panel: 0x181825,
    active: 0x313244,
    border: 0x313244,
    text: 0xcdd6f4,
    muted: 0x7f849c,
    accent: 0xcba6f7,
    added: 0xa6e3a1,
    removed: 0xf38ba8,
    keyword: 0xcba6f7,
    string: 0xa6e3a1,
    comment: 0x6c7086,
    number: 0xfab387,
    type: 0x89b4fa,
  },
  dracula: {
    bg: 0x282a36,
    panel: 0x21222c,
    active: 0x343746,
    border: 0x3c3f52,
    text: 0xf8f8f2,
    muted: 0x737a95,
    accent: 0xbd93f9,
    added: 0x50fa7b,
    removed: 0xff5555,
    keyword: 0xff79c6,
    string: 0xf1fa8c,
    comment: 0x6272a4,
    number: 0xbd93f9,
    type: 0x8be9fd,
  },
  tokyoNight: {
    bg: 0x1a1b26,
    panel: 0x1f2335,
    active: 0x292e42,
    border: 0x2f3549,
    text: 0xc0caf5,
    muted: 0x7b85a8,
    accent: 0x7aa2f7,
    added: 0x9ece6a,
    removed: 0xf7768e,
    keyword: 0xbb9af7,
    string: 0x9ece6a,
    comment: 0x565f89,
    number: 0xff9e64,
    type: 0x2ac3de,
  },
  gruvboxDark: {
    bg: 0x1d2021,
    panel: 0x282828,
    active: 0x32302f,
    border: 0x3c3836,
    text: 0xebdbb2,
    muted: 0xa89984,
    accent: 0xfabd2f,
    added: 0xb8bb26,
    removed: 0xfb4934,
    keyword: 0xfb4934,
    string: 0xb8bb26,
    comment: 0x928374,
    number: 0xd3869b,
    type: 0x83a598,
  },
  solarizedLight: {
    bg: 0xfdf6e3,
    panel: 0xeee8d5,
    active: 0xe4ddc8,
    border: 0xd3cbb7,
    text: 0x586e75,
    muted: 0x93a1a1,
    accent: 0x268bd2,
    added: 0x859900,
    removed: 0xdc322f,
    keyword: 0x859900,
    string: 0x2aa198,
    comment: 0x93a1a1,
    number: 0xd33682,
    type: 0xb58900,
  },
};

const hex = (value) => `#${value.toString(16).padStart(6, "0")}`;
const channel = (value, shift) => (value >> shift) & 0xff;
const mix = (from, to, amount) => {
  const blend = (shift) => {
    const a = channel(from, shift);
    const b = channel(to, shift);
    return Math.round(a + (b - a) * amount);
  };
  return (blend(16) << 16) | (blend(8) << 8) | blend(0);
};

const theme = (seed) => ({
  bg: hex(seed.bg),
  panel: hex(seed.panel),
  active: hex(seed.active),
  border: hex(seed.border),
  text: hex(seed.text),
  muted: hex(seed.muted),
  accent: hex(seed.accent),
  added: hex(seed.added),
  removed: hex(seed.removed),
  keyword: hex(seed.keyword),
  string: hex(seed.string),
  comment: hex(seed.comment),
  number: hex(seed.number),
  type: hex(seed.type),
  selected: hex(mix(seed.bg, seed.accent, 0.14)),
  addedBg: hex(mix(seed.bg, seed.added, 0.13)),
  addedWordBg: hex(mix(seed.bg, seed.added, 0.3)),
  removedBg: hex(mix(seed.bg, seed.removed, 0.12)),
  removedWordBg: hex(mix(seed.bg, seed.removed, 0.28)),
});

const T = {
  opencode: theme(seeds.opencode),
  claude: theme(seeds.claude),
  everforest: theme(seeds.everforest),
  githubLight: theme(seeds.githubLight),
  githubDark: theme(seeds.githubDark),
  latte: theme(seeds.latte),
  mocha: theme(seeds.mocha),
  nord: theme(seeds.nord),
  dracula: theme(seeds.dracula),
  tokyoNight: theme(seeds.tokyoNight),
  gruvboxDark: theme(seeds.gruvboxDark),
  solarizedLight: theme(seeds.solarizedLight),
};

// --- SVG helpers -----------------------------------------------------------

const esc = (value) =>
  String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");

function text({
  x,
  y,
  value,
  fill,
  size = 12,
  weight = 400,
  anchor = "start",
  family = MONO,
  opacity = 1,
  letterSpacing = 0,
}) {
  return `<text x="${x}" y="${y}" fill="${fill}" font-family="${family}" font-size="${size}" font-weight="${weight}" text-anchor="${anchor}" opacity="${opacity}" letter-spacing="${letterSpacing}" xml:space="preserve">${esc(value)}</text>`;
}

function run({
  x,
  y,
  value,
  fill,
  size,
  cw,
  weight = 400,
  family = MONO,
  opacity = 1,
}) {
  return `<text x="${x}" y="${y}" fill="${fill}" font-family="${family}" font-size="${size}" font-weight="${weight}" textLength="${(value.length * cw).toFixed(2)}" lengthAdjust="spacingAndGlyphs" opacity="${opacity}" xml:space="preserve">${esc(value)}</text>`;
}

const rect = ({ x, y, width, height, fill, stroke, rx = 0, opacity = 1 }) =>
  `<rect x="${x}" y="${y}" width="${width}" height="${height}" rx="${rx}" fill="${fill}"${
    stroke ? ` stroke="${stroke}"` : ""
  } opacity="${opacity}"/>`;

const line = ({ x1, y1, x2, y2, stroke, width = 1, opacity = 1 }) =>
  `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${stroke}" stroke-width="${width}" opacity="${opacity}"/>`;

const dot = ({ cx, cy, r, fill, opacity = 1 }) =>
  `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${fill}" opacity="${opacity}"/>`;

function triangle({ x, y, direction, fill, size = 4 }) {
  if (direction === "down") {
    return `<path d="M ${x} ${y - size * 0.55} L ${x + size * 1.15} ${y - size * 0.55} L ${x + size * 0.575} ${y + size * 0.65} Z" fill="${fill}"/>`;
  }
  return `<path d="M ${x} ${y - size * 0.7} L ${x + size * 1.15} ${y} L ${x} ${y + size * 0.7} Z" fill="${fill}"/>`;
}

// --- diff content ----------------------------------------------------------

const seg = (value, color = "text", bg = null) => ({ value, color, bg });
const add = (value, color = "text") => seg(value, color);
const word = (value, color = "text", bg = "addedWordBg") => seg(value, color, bg);

const heroLines = [
  { kind: "context", old: 1, new: 1, segs: [add("import ", "keyword"), add("{ db }"), add(" from ", "keyword"), add('"./db"', "string"), add(";")] },
  { kind: "context", old: 2, new: 2, segs: [add("import ", "keyword"), add("{ session, unauthorized }"), add(" from ", "keyword"), add('"./session"', "string"), add(";")] },
  { kind: "add", new: 3, segs: [add("import ", "keyword"), add("{ rateLimit }"), add(" from ", "keyword"), add('"./rate-limit"', "string"), add(";")] },
  { kind: "context", old: 3, new: 4, segs: [] },
  { kind: "context", old: 4, new: 5, segs: [add("export ", "keyword"), add("async ", "keyword"), add("function ", "keyword"), add("login", "type"), add("(req: "), add("Request", "type"), add(") {")] },
  { kind: "add", new: 6, segs: [add("  "), add("const ", "keyword"), add("ip = req.headers.get("), add('"x-forwarded-for"', "string"), add(");")] },
  { kind: "add", new: 7, segs: [add("  "), add("if ", "keyword"), add("(!(await "), add("rateLimit", "type"), add("(ip))) {")] },
  { kind: "add", new: 8, segs: [add("    "), add("return ", "keyword"), add("tooMany", "type"), add("();")] },
  { kind: "add", new: 9, segs: [add("  }")] },
  { kind: "remove", old: 6, segs: [add("  "), add("const ", "keyword"), add("{ email, password } = "), add("await ", "keyword"), add("req.json();")] },
  { kind: "add", new: 10, segs: [add("  "), add("const ", "keyword"), add("body = "), add("await ", "keyword"), add("req.json("), word("{ limit: "), word('"8kb"', "string"), word(" }"), add(");")] },
  { kind: "context", old: 7, new: 11, segs: [add("  "), add("const ", "keyword"), add("user = "), add("await ", "keyword"), add("db.user.findUnique(email);")] },
  { kind: "remove", old: 8, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("await ", "keyword"), add("verify(pw, user."), word("hash", "text", "removedWordBg"), add(");")] },
  { kind: "add", new: 12, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("await ", "keyword"), add("verify(pw, user."), word("passwordHash"), add(");")] },
  { kind: "context", old: 9, new: 13, segs: [add("  "), add("if ", "keyword"), add("(!user || !ok) "), add("return ", "keyword"), add("unauthorized();")] },
  { kind: "context", old: 10, new: 14, segs: [add("  "), add("return ", "keyword"), add("session(user);")] },
  { kind: "context", old: 11, new: 15, segs: [add("}")] },
];

const showcaseLines = [
  { kind: "context", old: 1, new: 1, segs: [add("export ", "keyword"), add("async ", "keyword"), add("function ", "keyword"), add("login", "type"), add("(req: "), add("Request", "type"), add(") {")] },
  { kind: "add", new: 2, segs: [add("  "), add("const ", "keyword"), add("ip = req.ip;")] },
  { kind: "add", new: 3, segs: [add("  "), add("if ", "keyword"), add("(!(await "), add("rateLimit", "type"), add("(ip))) {")] },
  { kind: "add", new: 4, segs: [add("    "), add("return ", "keyword"), add("tooMany", "type"), add("();")] },
  { kind: "add", new: 5, segs: [add("  }")] },
  { kind: "remove", old: 3, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("verify", "type"), add("(pw, user."), word("hash", "text", "removedWordBg"), add(");")] },
  { kind: "add", new: 6, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("verify", "type"), add("(pw, user."), word("passwordHash"), add(");")] },
  { kind: "context", old: 4, new: 7, segs: [add("  "), add("return ", "keyword"), add("session(user);")] },
];

const miniLines = [
  { kind: "context", old: 1, new: 1, segs: [add("export ", "keyword"), add("async ", "keyword"), add("function ", "keyword"), add("login", "type"), add("(")] },
  { kind: "add", new: 2, segs: [add("  "), add("const ", "keyword"), add("ip = req.ip;")] },
  { kind: "add", new: 3, segs: [add("  "), add("if ", "keyword"), add("(!limit(ip)) {")] },
  { kind: "add", new: 4, segs: [add("    "), add("return ", "keyword"), add("tooMany", "type"), add("();")] },
  { kind: "remove", old: 3, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("verify", "type"), add("(pw, "), word("hash", "text", "removedWordBg"), add(");")] },
  { kind: "add", new: 5, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("verify", "type"), add("(pw, "), word("pwHash"), add(");")] },
  { kind: "context", old: 4, new: 6, segs: [add("  "), add("return ", "keyword"), add("session(user);")] },
];

const heroCodeLines = [
  { kind: "hunk", text: "@@ -1,8 +1,12 @@" },
  { kind: "context", old: 1, new: 1, segs: [add("import ", "keyword"), add("{ db }"), add(" from ", "keyword"), add('"./db"', "string"), add(";")] },
  { kind: "context", old: 2, new: 2, segs: [add("import ", "keyword"), add("{ session, unauthorized }"), add(" from ", "keyword"), add('"./session"', "string"), add(";")] },
  { kind: "add", new: 3, segs: [add("import ", "keyword"), add("{ rateLimit }"), add(" from ", "keyword"), add('"./rate-limit"', "string"), add(";")] },
  { kind: "context", old: 3, new: 4, segs: [] },
  { kind: "context", old: 4, new: 5, segs: [add("export ", "keyword"), add("async ", "keyword"), add("function ", "keyword"), add("login", "type"), add("(req: "), add("Request", "type"), add(") {")] },
  { kind: "add", new: 6, segs: [add("  "), add("const ", "keyword"), add("ip = req.headers.get("), add('"x-forwarded-for"', "string"), add(") ?? "), add('"local"', "string"), add(";")] },
  { kind: "add", new: 7, segs: [add("  "), add("if ", "keyword"), add("(!(await "), add("rateLimit", "type"), add("(ip))) {")] },
  { kind: "add", new: 8, segs: [add("    "), add("return ", "keyword"), add("new ", "keyword"), add("Response", "type"), add("("), add('"Too many requests"', "string"), add(", { "), add("status", "text"), add(": "), add("429", "number"), add(" });")] },
  { kind: "add", new: 9, segs: [add("  }")] },
  { kind: "remove", old: 6, segs: [add("  "), add("const ", "keyword"), add("{ email, password } = "), add("await ", "keyword"), add("req.json();")] },
  { kind: "add", new: 10, segs: [add("  "), add("const ", "keyword"), add("body = "), add("await ", "keyword"), add("req.json("), word("{ limit: "), word('"8kb"', "string"), word(" }"), add(");")] },
  { kind: "context", old: 7, new: 11, segs: [add("  "), add("const ", "keyword"), add("user = "), add("await ", "keyword"), add("db.user.findUnique({ where: { email } });")] },
  { kind: "remove", old: 8, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("await ", "keyword"), add("verify(password, user."), word("hash", "text", "removedWordBg"), add(");")] },
  { kind: "add", new: 12, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("await ", "keyword"), add("verify(password, user."), word("passwordHash"), add(");")] },
];

const miniCodeLines = [
  { kind: "hunk", text: "@@ -1,6 +1,9 @@" },
  { kind: "context", old: 1, new: 1, segs: [add("export ", "keyword"), add("async ", "keyword"), add("function ", "keyword"), add("login", "type"), add("(")] },
  { kind: "add", new: 2, segs: [add("  "), add("const ", "keyword"), add("ip = req.ip;")] },
  { kind: "add", new: 3, segs: [add("  "), add("if ", "keyword"), add("(!limit(ip)) {")] },
  { kind: "add", new: 4, segs: [add("    "), add("return ", "keyword"), add("tooMany", "type"), add("();")] },
  { kind: "remove", old: 3, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("verify", "type"), add("(pw, "), word("hash", "text", "removedWordBg"), add(");")] },
  { kind: "add", new: 5, segs: [add("  "), add("const ", "keyword"), add("ok = "), add("verify", "type"), add("(pw, "), word("pwHash"), add(");")] },
];

// --- rail renderer ---------------------------------------------------------

const HINTS = [
  ["↑↓", "nav"],
  ["↵", "fold"],
  ["a", "accept"],
  ["x", "revert"],
  ["u", "undo"],
  ["Tab", "scope"],
  ["c", "copy"],
  ["[ ]", "size"],
];
const QUIT = ["q", "quit"];
const SEPARATOR = " · ";

function fitHints(innerChars) {
  const budget = innerChars - 1;
  const reserve = (QUIT[0] + " " + QUIT[1]).length + SEPARATOR.length;
  const chosen = [];
  let used = 0;
  for (const hint of HINTS) {
    const cost =
      hint[0].length + 1 + hint[1].length + (chosen.length ? SEPARATOR.length : 0);
    if (used + cost + reserve > budget) break;
    used += cost;
    chosen.push(hint);
  }
  return chosen;
}

function footerSpans(innerChars) {
  const chosen = fitHints(innerChars);
  if (chosen.length === 0) {
    return [{ value: " " + QUIT[0] + " " + QUIT[1], key: true }];
  }
  const out = [{ value: " ", key: false }];
  chosen.forEach((hint, index) => {
    if (index > 0) out.push({ value: SEPARATOR, key: false });
    out.push({ value: hint[0], key: true });
    out.push({ value: " " + hint[1], key: false });
  });
  out.push({ value: SEPARATOR, key: false });
  out.push({ value: QUIT[0], key: true });
  out.push({ value: " " + QUIT[1], key: false });
  return out;
}

let clipId = 0;

function renderRail({
  x,
  y,
  w,
  h,
  t,
  repo = "my-app",
  agent = "opencode",
  added = 18,
  removed = 5,
  files = [],
  fontSize = 12.2,
  cw = 7.32,
  lineHeight = 18,
  pad = 7.32,
  footer = true,
  compact = false,
  selectedLine = null,
}) {
  const contentX = x + 1 + pad;
  const rightX = x + w - pad;
  const inner = w - 1 - 2 * pad;
  const innerChars = Math.floor(inner / cw);
  const baseline = (top) => top + lineHeight * 0.72;

  let out = rect({ x, y, width: w, height: h, fill: t.bg });
  out += line({ x1: x + 0.5, y1: y, x2: x + 0.5, y2: y + h, stroke: t.border, width: 1 });

  // Header row 1: `● repo · agent` and right-aligned `+N -M`.
  const row1 = baseline(y);
  out += dot({ cx: contentX + 3.4, cy: row1 - 4.3, r: 3.1, fill: t.accent });
  const repoX = contentX + 2 * cw;
  out += text({ x: repoX, y: row1, value: repo, fill: t.text, size: fontSize });
  const agentX = repoX + (repo.length + 3) * cw;
  out += text({ x: repoX + repo.length * cw, y: row1, value: " · ", fill: t.muted, size: fontSize });
  out += text({ x: agentX, y: row1, value: agent, fill: t.muted, size: fontSize });
  const removedText = `-${removed}`;
  const addedText = `+${added}`;
  out += text({ x: rightX, y: row1, value: removedText, fill: t.removed, size: fontSize, anchor: "end" });
  out += text({
    x: rightX - (removedText.length + 1) * cw,
    y: row1,
    value: addedText,
    fill: t.added,
    size: fontSize,
    anchor: "end",
  });

  // Header row 2: ` Unreviewed · All · Commit`.
  const row2Top = y + lineHeight;
  const row2 = baseline(row2Top);
  const active = compact ? " All " : " Unreviewed ";
  const firstTab = compact ? " Unseen " : " All ";
  const secondTab = compact ? " Done " : " Commit ";
  out += rect({
    x: contentX,
    y: row2Top + 2,
    width: active.length * cw,
    height: lineHeight - 4,
    fill: t.panel,
  });
  out += text({ x: contentX, y: row2, value: active, fill: t.text, size: fontSize });
  let tabX = contentX + active.length * cw;
  out += text({ x: tabX, y: row2, value: SEPARATOR, fill: t.muted, size: fontSize });
  tabX += SEPARATOR.length * cw;
  out += text({ x: tabX, y: row2, value: firstTab, fill: t.muted, size: fontSize });
  tabX += firstTab.length * cw;
  out += text({ x: tabX, y: row2, value: SEPARATOR, fill: t.muted, size: fontSize });
  tabX += SEPARATOR.length * cw;
  out += text({ x: tabX, y: row2, value: secondTab, fill: t.muted, size: fontSize });

  // Header separator.
  out += line({
    x1: x,
    y1: y + 2 * lineHeight + lineHeight / 2,
    x2: x + w,
    y2: y + 2 * lineHeight + lineHeight / 2,
    stroke: t.border,
  });

  const listTop = y + 3 * lineHeight;
  const listHeight = h - 5 * lineHeight;
  const id = `rail-clip-${clipId++}`;
  out += `<clipPath id="${id}"><rect x="${x}" y="${listTop}" width="${w}" height="${listHeight}"/></clipPath>`;
  out += `<g clip-path="url(#${id})">`;

  let rowY = listTop;
  for (const file of files) {
    if (rowY >= listTop + listHeight) break;
    const bg = file.active ? t.active : t.bg;
    out += rect({ x: x + 1, y: rowY, width: w - 1, height: lineHeight, fill: bg });
    if (file.active) {
      out += rect({ x, y: rowY, width: 1.5, height: lineHeight, fill: t.accent });
    }
    const cy = rowY + lineHeight / 2;
    out += triangle({
      x: contentX + 1,
      y: cy,
      direction: file.expanded ? "down" : "right",
      fill: file.active ? t.accent : t.muted,
      size: 4.1,
    });
    const slash = file.path.lastIndexOf("/");
    const directory = slash >= 0 ? file.path.slice(0, slash + 1) : "";
    const name = slash >= 0 ? file.path.slice(slash + 1) : file.path;
    const dirX = contentX + 2 * cw;
    out += text({ x: dirX, y: baseline(rowY), value: directory, fill: t.muted, size: fontSize });
    out += text({
      x: dirX + directory.length * cw,
      y: baseline(rowY),
      value: name,
      fill: t.text,
      size: fontSize,
      weight: 700,
    });
    const fileRemoved = `-${file.removed}`;
    const fileAdded = `+${file.added}`;
    out += text({ x: rightX, y: baseline(rowY), value: fileRemoved, fill: t.removed, size: fontSize, anchor: "end" });
    out += text({
      x: rightX - (fileRemoved.length + 1) * cw,
      y: baseline(rowY),
      value: fileAdded,
      fill: t.added,
      size: fontSize,
      anchor: "end",
    });
    rowY += lineHeight;
    if (!file.expanded) continue;

    for (const item of file.lines) {
      if (rowY >= listTop + listHeight) break;
      if (item.kind === "hunk") {
        out += text({ x: contentX + cw, y: baseline(rowY), value: item.text, fill: t.muted, size: fontSize });
        rowY += lineHeight;
        continue;
      }
      const lineBg = item.kind === "add" ? t.addedBg : item.kind === "remove" ? t.removedBg : t.bg;
      const selected = selectedLine === item;
      out += rect({ x: x + 1, y: rowY, width: w - 1, height: lineHeight, fill: lineBg });
      if (selected) {
        out += rect({ x, y: rowY, width: 1.5, height: lineHeight, fill: t.accent });
      }
      out += rect({
        x: contentX,
        y: rowY + 3,
        width: 1.5,
        height: lineHeight - 6,
        fill: t.accent,
        opacity: 0.9,
      });
      const gutter = 2;
      const number = item.kind === "remove" ? item.old : item.new;
      const numberColor = selected ? t.text : t.muted;
      out += text({
        x: contentX + (1 + gutter) * cw,
        y: baseline(rowY),
        value: String(number),
        fill: numberColor,
        size: fontSize,
        anchor: "end",
      });
      const sign = item.kind === "add" ? "+" : item.kind === "remove" ? "-" : " ";
      const signColor = item.kind === "add" ? t.added : item.kind === "remove" ? t.removed : t.muted;
      if (sign !== " ") {
        out += text({
          x: contentX + (1 + gutter + 1) * cw,
          y: baseline(rowY),
          value: sign,
          fill: signColor,
          size: fontSize,
        });
      }
      let col = gutter + 4;
      const codeX = contentX + col * cw;
      for (const part of item.segs) {
        if (part.bg) {
          out += rect({
            x: contentX + col * cw,
            y: rowY + 1,
            width: part.value.length * cw,
            height: lineHeight - 2,
            fill: t[part.bg],
          });
        }
        out += run({
          x: contentX + col * cw,
          y: baseline(rowY),
          value: part.value,
          fill: t[part.color] ?? t.text,
          size: fontSize,
          cw,
        });
        col += part.value.length;
      }
      void codeX;
      rowY += lineHeight;
    }
  }
  out += "</g>";

  if (footer) {
    const footerTop = y + h - lineHeight;
    out += line({
      x1: x,
      y1: footerTop - lineHeight / 2,
      x2: x + w,
      y2: footerTop - lineHeight / 2,
      stroke: t.border,
    });
    let cursor = contentX;
    for (const span of footerSpans(innerChars)) {
      out += text({
        x: cursor,
        y: baseline(footerTop),
        value: span.value,
        fill: span.key ? t.text : t.muted,
        size: fontSize,
      });
      cursor += span.value.length * cw;
    }
  }

  return out;
}

// --- agent pane ------------------------------------------------------------

function renderCodeBlock({
  x,
  y,
  w,
  h,
  t,
  lines,
  title,
  language,
  fontSize = 12.2,
  cw = 7.32,
  lineHeight = 17.5,
  pad = 14,
}) {
  let out = rect({ x, y, width: w, height: h, fill: t.panel, stroke: t.border, rx: 8 });
  out += text({ x: x + pad, y: y + 20, value: title, fill: t.text, size: 11.5, weight: 700 });
  out += text({ x: x + w - pad, y: y + 20, value: language, fill: t.muted, size: 10.5, anchor: "end" });
  out += line({ x1: x + pad, y1: y + 30, x2: x + w - pad, y2: y + 30, stroke: t.border });

  const contentX = x + pad;
  const rightX = x + w - pad;
  const id = `code-clip-${clipId++}`;
  out += `<clipPath id="${id}"><rect x="${x}" y="${y + 32}" width="${w}" height="${h - 34}"/></clipPath>`;
  out += `<g clip-path="url(#${id})">`;
  let rowY = y + 46;
  const gutter = 2;
  for (const item of lines) {
    if (item.kind === "hunk") {
      out += text({ x: contentX, y: rowY + lineHeight * 0.72, value: item.text, fill: t.muted, size: fontSize });
      rowY += lineHeight;
      continue;
    }
    const lineBg = item.kind === "add" ? t.addedBg : item.kind === "remove" ? t.removedBg : t.panel;
    out += rect({ x: x + 1, y: rowY, width: w - 2, height: lineHeight, fill: lineBg });
    const base = rowY + lineHeight * 0.72;
    const number = item.kind === "remove" ? item.old : item.new;
    out += text({ x: contentX + gutter * cw, y: base, value: String(number), fill: t.muted, size: fontSize, anchor: "end" });
    const sign = item.kind === "add" ? "+" : item.kind === "remove" ? "-" : " ";
    const signColor = item.kind === "add" ? t.added : item.kind === "remove" ? t.removed : t.muted;
    if (sign !== " ") {
      out += text({ x: contentX + (gutter + 1) * cw, y: base, value: sign, fill: signColor, size: fontSize });
    }
    let col = gutter + 3;
    for (const part of item.segs) {
      if (part.bg) {
        out += rect({
          x: contentX + col * cw,
          y: rowY + 1,
          width: part.value.length * cw,
          height: lineHeight - 2,
          fill: t[part.bg],
        });
      }
      out += run({
        x: contentX + col * cw,
        y: base,
        value: part.value,
        fill: t[part.color] ?? t.text,
        size: fontSize,
        cw,
      });
      col += part.value.length;
    }
    rowY += lineHeight;
  }
  out += "</g>";
  void rightX;
  return out;
}

function renderAgentPane({ x, y, w, h, t }) {
  let out = rect({ x, y, width: w, height: h, fill: t.bg });
  const left = x + 24;
  const right = x + w - 24;

  out += text({ x: left, y: y + 32, value: "claude", fill: t.accent, size: 12.5, weight: 700 });
  out += text({ x: left + 6 * 7.5, y: y + 32, value: "  ~/my-app", fill: t.muted, size: 12 });
  out += text({ x: right, y: y + 32, value: "main", fill: t.muted, size: 11.5, anchor: "end" });
  out += line({ x1: left, y1: y + 46, x2: right, y2: y + 46, stroke: t.border });

  out += text({ x: left, y: y + 78, value: "❯", fill: t.accent, size: 15 });
  out += text({
    x: left + 18,
    y: y + 78,
    value: "Add per-IP rate limiting to the login handler.",
    fill: t.text,
    size: 13,
  });
  out += text({
    x: left + 18,
    y: y + 106,
    value: "I'll add a token-bucket limiter and wire it into the auth middleware.",
    fill: t.muted,
    size: 12,
  });

  out += text({ x: left, y: y + 140, value: "✎", fill: t.accent, size: 13 });
  out += text({ x: left + 18, y: y + 140, value: "Edit", fill: t.accent, size: 12, weight: 700 });
  out += text({ x: left + 52, y: y + 140, value: "src/auth.ts", fill: t.text, size: 12 });
  out += text({ x: right, y: y + 140, value: "-3", fill: t.removed, size: 12, anchor: "end" });
  out += text({ x: right - 24, y: y + 140, value: "+8", fill: t.added, size: 12, anchor: "end" });

  out += renderCodeBlock({
    x: left,
    y: y + 156,
    w: right - left,
    h: 320,
    t,
    lines: heroCodeLines,
    title: "src/auth.ts",
    language: "TypeScript",
  });

  out += text({ x: left, y: y + 490, value: "1 file changed", fill: t.muted, size: 11.5 });
  out += text({ x: left + 96, y: y + 490, value: "+8", fill: t.added, size: 11.5 });
  out += text({ x: left + 124, y: y + 490, value: "-3", fill: t.removed, size: 11.5 });

  out += text({ x: left, y: y + 522, value: "❯", fill: t.accent, size: 15 });
  out += text({ x: left + 18, y: y + 522, value: "add a test for the 429 path", fill: t.text, size: 13 });
  out += rect({ x: left + 18 + 27 * 7.5 + 2, y: y + 510, width: 7, height: 15, fill: t.accent, opacity: 0.7 });

  out += text({ x: left, y: y + 552, value: "●", fill: t.accent, size: 12 });
  out += text({ x: left + 16, y: y + 552, value: "working", fill: t.accent, size: 11.5 });
  out += text({ x: left + 72, y: y + 552, value: "esc interrupt", fill: t.muted, size: 11 });
  out += text({ x: left + 158, y: y + 552, value: "ctrl+p commands", fill: t.muted, size: 11 });
  out += text({ x: right, y: y + 552, value: "claude-sonnet-4", fill: t.muted, size: 11, anchor: "end" });

  return out;
}

// --- hero ------------------------------------------------------------------

function heroSvg() {
  const t = T.claude;
  const files = [
    { path: "src/auth.ts", added: 8, removed: 3, active: true, expanded: true, lines: heroLines },
    { path: "src/session.ts", added: 4, removed: 2, active: false, expanded: false, lines: [] },
    { path: "src/rate-limit.ts", added: 6, removed: 0, active: false, expanded: false, lines: [] },
    { path: "src/middleware.ts", added: 2, removed: 1, active: false, expanded: false, lines: [] },
    { path: "src/config.ts", added: 1, removed: 1, active: false, expanded: false, lines: [] },
    { path: "package.json", added: 0, removed: 1, active: false, expanded: false, lines: [] },
  ];
  const selected = heroLines[13];

  return `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="680" viewBox="0 0 1200 680" role="img" aria-labelledby="heroTitle heroDesc">
<title id="heroTitle">tinydiff live diff rail beside Claude Code</title>
<desc id="heroDesc">A terminal split: Claude Code edits src/auth.ts on the left while the tinydiff rail on the right shows a live, word-level diff with accept and revert keys.</desc>
<defs>
  <radialGradient id="heroGlow" cx="0.68" cy="0.34" r="0.62">
    <stop offset="0" stop-color="${t.accent}" stop-opacity="0.075"/>
    <stop offset="0.55" stop-color="${t.accent}" stop-opacity="0.018"/>
    <stop offset="1" stop-color="${t.accent}" stop-opacity="0"/>
  </radialGradient>
  <pattern id="heroGrid" width="40" height="40" patternUnits="userSpaceOnUse">
    <path d="M 40 0 L 0 0 0 40" fill="none" stroke="#ffffff" stroke-opacity="0.022" stroke-width="1"/>
  </pattern>
  <filter id="heroShadow" x="-20%" y="-20%" width="140%" height="150%">
    <feDropShadow dx="0" dy="18" stdDeviation="24" flood-color="#000000" flood-opacity="0.6"/>
  </filter>
</defs>
<rect width="1200" height="680" fill="#0b0c0d"/>
<rect width="1200" height="680" fill="url(#heroGlow)"/>
<rect width="1200" height="680" fill="url(#heroGrid)"/>

<g filter="url(#heroShadow)">
  <rect x="32" y="28" width="1136" height="624" rx="14" fill="#101112" stroke="#2a2d31"/>
  <path d="M 32 42 A 14 14 0 0 1 46 28 H 1154 A 14 14 0 0 1 1168 42 V 62 H 32 Z" fill="#17181a"/>
  <circle cx="52" cy="45" r="5" fill="#e0655b"/>
  <circle cx="70" cy="45" r="5" fill="#d9a441"/>
  <circle cx="88" cy="45" r="5" fill="#63a85f"/>
  <text x="600" y="50" fill="#8b8f96" font-family="${MONO}" font-size="11.5" text-anchor="middle">my-app — Claude Code + tinydiff</text>
  <text x="1148" y="50" fill="#5f646b" font-family="${MONO}" font-size="10.5" text-anchor="end">zsh</text>
</g>

<g clip-path="url(#heroClip)">
  <clipPath id="heroClip"><path d="M 32 62 H 1168 V 638 A 14 14 0 0 1 1154 652 H 46 A 14 14 0 0 1 32 638 Z"/></clipPath>
  ${renderAgentPane({ x: 32, y: 62, w: 704, h: 590, t })}
  <line x1="736.5" y1="62" x2="736.5" y2="652" stroke="#2a2d31"/>
  ${renderRail({
    x: 737,
    y: 62,
    w: 431,
    h: 590,
    t,
    repo: "my-app",
    agent: "claude",
    added: 21,
    removed: 8,
    files,
    selectedLine: selected,
  })}
</g>
</svg>`;
}

// --- theme showcase --------------------------------------------------------

function renderMiniClaudePane({ x, y, w, h, t }) {
  const pad = 7;
  let out = rect({ x, y, width: w, height: h, fill: t.bg });
  out += text({ x: x + pad, y: y + 15, value: "claude", fill: t.accent, size: 9, weight: 700 });
  out += text({
    x: x + w - pad,
    y: y + 15,
    value: "~/my-app",
    fill: t.muted,
    size: 8,
    anchor: "end",
  });
  out += line({ x1: x + pad, y1: y + 22, x2: x + w - pad, y2: y + 22, stroke: t.border });
  out += text({ x: x + pad, y: y + 40, value: "❯ rate-limit login", fill: t.text, size: 8.5 });
  out += text({ x: x + pad, y: y + 56, value: "Editing src/auth.ts", fill: t.muted, size: 8 });

  out += rect({
    x: x + pad,
    y: y + 64,
    width: w - pad * 2,
    height: 62,
    fill: t.panel,
    stroke: t.border,
    rx: 5,
  });
  const rows = [
    { value: "const ip = req.ip;", color: "text" },
    { value: "if (!limit(ip))", color: "keyword" },
    { value: "  return tooMany();", color: "type" },
  ];
  rows.forEach((row, index) => {
    const rowY = y + 79 + index * 14;
    out += rect({
      x: x + pad + 1,
      y: rowY - 8,
      width: w - pad * 2 - 2,
      height: 12,
      fill: t.addedBg,
    });
    out += run({
      x: x + pad + 6,
      y: rowY,
      value: row.value,
      fill: t[row.color],
      size: 8,
      cw: 4.6,
    });
  });

  out += text({ x: x + pad, y: y + 142, value: "+8", fill: t.added, size: 8.5, weight: 700 });
  out += text({ x: x + pad + 22, y: y + 142, value: "-3", fill: t.removed, size: 8.5, weight: 700 });
  out += text({
    x: x + w - pad,
    y: y + 142,
    value: "claude-sonnet-4",
    fill: t.muted,
    size: 7.5,
    anchor: "end",
  });
  return out;
}

function themePanel({ x, y, w, h, t, files }) {
  const chromeH = 22;
  const leftW = 200;
  const bodyY = y + chromeH;
  const id = `panel-clip-${clipId++}`;
  return `<clipPath id="${id}"><rect x="${x}" y="${y}" width="${w}" height="${h}" rx="11"/></clipPath>
<g clip-path="url(#${id})">
  ${rect({ x, y, width: w, height: h, fill: t.bg })}
  ${rect({ x, y, width: w, height: chromeH, fill: t.panel })}
  ${dot({ cx: x + 11, cy: y + 11, r: 2.6, fill: "#e0655b" })}
  ${dot({ cx: x + 21, cy: y + 11, r: 2.6, fill: "#d9a441" })}
  ${dot({ cx: x + 31, cy: y + 11, r: 2.6, fill: "#63a85f" })}
  ${text({
    x: x + w / 2,
    y: y + 14,
    value: "my-app — Claude Code + tinydiff",
    fill: t.muted,
    size: 8,
    anchor: "middle",
    family: SANS,
  })}
  ${line({ x1: x, y1: y + chromeH, x2: x + w, y2: y + chromeH, stroke: t.border })}
  ${renderMiniClaudePane({ x: x + 1, y: bodyY, w: leftW - 1, h: h - chromeH - 1, t })}
  ${line({ x1: x + leftW, y1: bodyY, x2: x + leftW, y2: y + h, stroke: "#3a3d42" })}
  ${renderRail({
    x: x + leftW,
    y: bodyY,
    w: w - leftW - 1,
    h: h - chromeH - 1,
    t,
    repo: "my-app",
    agent: "claude",
    added: 7,
    removed: 1,
    files,
    fontSize: 8.1,
    cw: 4.85,
    lineHeight: 11.2,
    pad: 4.85,
    footer: false,
    compact: true,
  })}
</g>
<rect x="${x}" y="${y}" width="${w}" height="${h}" rx="11" fill="none" stroke="#3a3d42"/>`;
}

function themesSvg() {
  const panelW = 352;
  const panelH = 184;
  const xs = [36, 424, 812];
  const rowYs = [48, 272, 496, 720];
  const miniShowcaseLines = [
    { kind: "add", new: 2, segs: [add("  "), add("const ", "keyword"), add("ip = req.ip;")] },
    { kind: "add", new: 3, segs: [add("  "), add("if ", "keyword"), add("(!limit(ip)) {")] },
    { kind: "add", new: 4, segs: [add("    "), add("return ", "keyword"), add("tooMany();")] },
    { kind: "remove", old: 3, segs: [add("  const ok = verify(pw);")] },
    { kind: "add", new: 5, segs: [add("  }")] },
  ];
  const singleFile = () => [
    {
      path: "src/auth.ts",
      added: 5,
      removed: 1,
      active: true,
      expanded: true,
      lines: miniShowcaseLines,
    },
  ];

  const panels = [
    { t: T.opencode, label: "OpenCode", caption: "Agent default · OpenCode" },
    { t: T.claude, label: "Claude", caption: "Agent default · Claude Code" },
    { t: T.githubDark, label: "GitHub Dark", caption: "Preset · GitHub Dark" },
    { t: T.githubLight, label: "GitHub Light", caption: "White theme · GitHub Light" },
    { t: T.mocha, label: "Catppuccin", caption: "Preset · Catppuccin Mocha" },
    { t: T.latte, label: "Catppuccin Latte", caption: "Light preset · Catppuccin Latte" },
    { t: T.nord, label: "Nord", caption: "Preset · Nord" },
    { t: T.dracula, label: "Dracula", caption: "Preset · Dracula" },
    { t: T.tokyoNight, label: "Tokyo Night", caption: "Preset · Tokyo Night" },
    { t: T.gruvboxDark, label: "Gruvbox", caption: "Preset · Gruvbox Dark" },
    { t: T.solarizedLight, label: "Solarized", caption: "Light preset · Solarized" },
    { t: T.everforest, label: "Everforest", caption: "Preset · Everforest" },
  ];

  let body = "";
  panels.forEach((panel, index) => {
    const x = xs[index % xs.length];
    const y = rowYs[Math.floor(index / xs.length)];
    body += themePanel({ x, y, w: panelW, h: panelH, t: panel.t, files: singleFile() });
    body += text({
      x: x + panelW / 2,
      y: y + panelH + 22,
      value: panel.label,
      fill: "#e6e6e6",
      size: 11,
      weight: 700,
      anchor: "middle",
      family: SANS,
    });
    body += text({
      x: x + panelW / 2,
      y: y + panelH + 38,
      value: panel.caption,
      fill: "#8b8f96",
      size: 9.5,
      anchor: "middle",
      family: SANS,
    });
  });

  return `<svg xmlns="http://www.w3.org/2000/svg" width="1200" height="960" viewBox="0 0 1200 960" role="img" aria-labelledby="themesTitle themesDesc">
<title id="themesTitle">tinydiff automatic live theme sync</title>
<desc id="themesDesc">Claude Code with tinydiff running alongside in twelve palettes: OpenCode, Claude Code, GitHub Dark and Light, Catppuccin Mocha and Latte, Nord, Dracula, Tokyo Night, Gruvbox, Solarized and Everforest, including a true white theme.</desc>
<defs>
  <radialGradient id="themesGlow" cx="0.5" cy="0" r="0.85">
    <stop offset="0" stop-color="#fab283" stop-opacity="0.05"/>
    <stop offset="1" stop-color="#fab283" stop-opacity="0"/>
  </radialGradient>
</defs>
<rect width="1200" height="960" fill="#0b0c0d"/>
<rect width="1200" height="960" fill="url(#themesGlow)"/>
<text x="36" y="24" fill="#8b8f96" font-family="${SANS}" font-size="12">Claude Code + tinydiff · 12 palettes · white theme included</text>
<text x="1164" y="24" fill="#5f646b" font-family="${SANS}" font-size="12" text-anchor="end">zero config · hot reload</text>
${body}
</svg>`;
}

// --- social card -----------------------------------------------------------

function socialSvg() {
  const t = T.claude;
  const files = [
    { path: "src/auth.ts", added: 8, removed: 3, active: true, expanded: true, lines: miniLines },
    { path: "src/session.ts", added: 2, removed: 0, active: false, expanded: false, lines: [] },
  ];

  return `<svg xmlns="http://www.w3.org/2000/svg" width="1280" height="640" viewBox="0 0 1280 640" role="img" aria-labelledby="socialTitle socialDesc">
<title id="socialTitle">tinydiff — slim, always-on live git diff rail for CLI coding agents</title>
<desc id="socialDesc">Dark social card with the tinydiff wordmark, tagline, binary size, zero-config and theme-sync specs, and a miniature Claude Code + tinydiff split pane.</desc>
<defs>
  <radialGradient id="socialGlow" cx="0.72" cy="0.48" r="0.55">
    <stop offset="0" stop-color="${t.accent}" stop-opacity="0.11"/>
    <stop offset="0.6" stop-color="${t.accent}" stop-opacity="0.025"/>
    <stop offset="1" stop-color="${t.accent}" stop-opacity="0"/>
  </radialGradient>
  <pattern id="socialGrid" width="40" height="40" patternUnits="userSpaceOnUse">
    <path d="M 40 0 L 0 0 0 40" fill="none" stroke="#ffffff" stroke-opacity="0.022" stroke-width="1"/>
  </pattern>
  <filter id="socialShadow" x="-20%" y="-20%" width="140%" height="160%">
    <feDropShadow dx="0" dy="24" stdDeviation="30" flood-color="#000000" flood-opacity="0.62"/>
  </filter>
  <filter id="softGlow" x="-50%" y="-50%" width="200%" height="200%">
    <feGaussianBlur stdDeviation="34"/>
  </filter>
</defs>
<rect width="1280" height="640" fill="#0b0c0d"/>
<rect width="1280" height="640" fill="url(#socialGlow)"/>
<rect width="1280" height="640" fill="url(#socialGrid)"/>

<text x="72" y="128" fill="#8b8f96" font-family="${SANS}" font-size="14">Live diff rail for CLI coding agents</text>
<text x="72" y="250" fill="#f5f3ee" font-family="${SANS}" font-size="112" font-weight="700" letter-spacing="-5">tinydiff</text>
<rect x="76" y="276" width="64" height="5" rx="2.5" fill="${t.accent}"/>
<text x="72" y="334" fill="#c9c5bc" font-family="${SANS}" font-size="25">Slim, always-on live git diff rail</text>
<text x="72" y="368" fill="#c9c5bc" font-family="${SANS}" font-size="25">for CLI coding agents.</text>

<text x="72" y="438" fill="#f5f3ee" font-family="${SANS}" font-size="15" font-weight="600">~1.5 MB</text>
<text x="146" y="438" fill="#8b8f96" font-family="${SANS}" font-size="15">Rust binary</text>
<line x1="292" y1="420" x2="292" y2="446" stroke="#2a2d31"/>
<text x="316" y="438" fill="#a8a49b" font-family="${SANS}" font-size="14">Zero config</text>
<line x1="426" y1="420" x2="426" y2="446" stroke="#2a2d31"/>
<text x="450" y="438" fill="#a8a49b" font-family="${SANS}" font-size="14">Auto-matches agent themes</text>

<text x="72" y="560" fill="#8b8f96" font-family="${MONO}" font-size="14">github.com/harsh020508/tinydiff</text>
<text x="72" y="590" fill="#5f646b" font-family="${SANS}" font-size="13">OpenCode · Claude Code · Codex · Gemini CLI</text>

<ellipse cx="940" cy="330" rx="310" ry="230" fill="${t.accent}" opacity="0.08" filter="url(#softGlow)"/>
<g filter="url(#socialShadow)">
  <rect x="660" y="92" width="548" height="456" rx="14" fill="#101112" stroke="#2a2d31"/>
  <path d="M 660 106 A 14 14 0 0 1 674 92 H 1194 A 14 14 0 0 1 1208 106 V 126 H 660 Z" fill="#17181a"/>
  <circle cx="682" cy="109" r="4.5" fill="#e0655b"/>
  <circle cx="700" cy="109" r="4.5" fill="#d9a441"/>
  <circle cx="718" cy="109" r="4.5" fill="#63a85f"/>
  <text x="934" y="114" fill="#7c8087" font-family="${MONO}" font-size="10.5" text-anchor="middle">my-app — Claude Code + tinydiff</text>
</g>

<g clip-path="url(#socialCardClip)">
  <clipPath id="socialCardClip"><path d="M 660 126 H 1208 V 534 A 14 14 0 0 1 1194 548 H 674 A 14 14 0 0 1 660 534 Z"/></clipPath>
  <rect x="660" y="126" width="324" height="422" fill="${t.bg}"/>
  <text x="684" y="156" fill="${t.accent}" font-family="${MONO}" font-size="11.5" font-weight="700">claude</text>
  <text x="748" y="156" fill="${t.muted}" font-family="${MONO}" font-size="11">  ~/my-app</text>
  <text x="960" y="156" fill="${t.muted}" font-family="${MONO}" font-size="10.5" text-anchor="end">main</text>
  <line x1="684" y1="170" x2="960" y2="170" stroke="${t.border}"/>
  <text x="684" y="198" fill="${t.accent}" font-family="${MONO}" font-size="13">❯</text>
  <text x="702" y="198" fill="${t.text}" font-family="${MONO}" font-size="11.5">add per-IP rate limiting</text>
  <text x="702" y="222" fill="${t.muted}" font-family="${MONO}" font-size="10.5">Editing src/auth.ts</text>
  ${renderCodeBlock({
    x: 684,
    y: 240,
    w: 276,
    h: 206,
    t,
    lines: miniCodeLines,
    title: "src/auth.ts",
    language: "TypeScript",
    fontSize: 9.5,
    cw: 5.7,
    lineHeight: 15,
    pad: 12,
  })}
  <text x="684" y="490" fill="${t.accent}" font-family="${MONO}" font-size="10.5">● working</text>
  <text x="754" y="490" fill="${t.muted}" font-family="${MONO}" font-size="10">esc interrupt</text>
  <text x="684" y="520" fill="${t.accent}" font-family="${MONO}" font-size="13">❯</text>
  <text x="702" y="520" fill="${t.text}" font-family="${MONO}" font-size="10.5">add a test for the 429 path</text>
  <rect x="869" y="509" width="6" height="13" fill="${t.accent}" opacity="0.7"/>
  <line x1="984.5" y1="126" x2="984.5" y2="548" stroke="#2a2d31"/>
  ${renderRail({
    x: 985,
    y: 126,
    w: 223,
    h: 422,
    t,
    repo: "my-app",
    agent: "claude",
    added: 10,
    removed: 3,
    files,
    fontSize: 8.5,
    cw: 5.1,
    lineHeight: 12.5,
    pad: 5.1,
  })}
</g>
</svg>`;
}

// --- write + rasterize -----------------------------------------------------

function findBrowser() {
  const candidates = [
    process.env.CHROME_PATH,
    "C:\\Program Files\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files (x86)\\Google\\Chrome\\Application\\chrome.exe",
    "C:\\Program Files\\Microsoft\\Edge\\Application\\msedge.exe",
    "C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
    "/usr/bin/chromium-browser",
  ].filter(Boolean);
  for (const candidate of candidates) {
    try {
      execFileSync(candidate, ["--version"], { stdio: "ignore" });
      return candidate;
    } catch {
      // Try the next browser.
    }
  }
  return null;
}

function pngSize(file) {
  const buffer = readFileSync(file);
  return { width: buffer.readUInt32BE(16), height: buffer.readUInt32BE(20) };
}

function renderPng(svgFile, pngFile, width, height) {
  const browser = findBrowser();
  if (!browser) {
    throw new Error(
      "No Chrome or Edge found. Set CHROME_PATH to rasterize assets/social-preview.png.",
    );
  }
  const profile = path.join(tmpdir(), `tinydiff-assets-${process.pid}`);
  mkdirSync(profile, { recursive: true });
  try {
    execFileSync(
      browser,
      [
        "--headless=new",
        "--disable-gpu",
        "--hide-scrollbars",
        "--no-first-run",
        "--no-default-browser-check",
        "--disable-extensions",
        "--force-device-scale-factor=1",
        `--window-size=${width},${height}`,
        `--user-data-dir=${profile}`,
        "--run-all-compositor-stages-before-draw",
        "--virtual-time-budget=2500",
        `--screenshot=${pngFile}`,
        pathToFileURL(svgFile).href,
      ],
      { stdio: "ignore" },
    );
  } finally {
    rmSync(profile, { recursive: true, force: true });
  }
  const size = pngSize(pngFile);
  if (size.width !== width || size.height !== height) {
    throw new Error(
      `Expected ${width}x${height}, got ${size.width}x${size.height} from ${path.basename(pngFile)}`,
    );
  }
  return size;
}

const heroFile = path.join(ASSETS, "hero-preview.svg");
const themesFile = path.join(ASSETS, "themes-showcase.svg");
const socialSvgFile = path.join(ASSETS, "social-preview.svg");
const socialPngFile = path.join(ASSETS, "social-preview.png");

writeFileSync(heroFile, heroSvg());
writeFileSync(themesFile, themesSvg());
writeFileSync(socialSvgFile, socialSvg());
const social = renderPng(socialSvgFile, socialPngFile, 1280, 640);

console.log(`wrote ${path.relative(ROOT, heroFile)} (1200x680)`);
console.log(`wrote ${path.relative(ROOT, themesFile)} (1200x960)`);
console.log(`wrote ${path.relative(ROOT, socialSvgFile)} (1280x640)`);
console.log(`wrote ${path.relative(ROOT, socialPngFile)} (${social.width}x${social.height})`);
