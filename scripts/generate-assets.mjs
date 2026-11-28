#!/usr/bin/env node
// Generates README visuals from src/theme.rs palettes. No dependencies.
// Rasterizes PNG via local Chrome/Edge so crate graph stays untouched.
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
    text: 0xe0e0e0,
    muted: 0x808080,
    accent: 0xe6a817,
    added: 0x4fd6be,
    removed: 0xc53b53,
  },
  claude: {
    bg: 0x141413,
    panel: 0x1e1c19,
    active: 0x2a2722,
    border: 0x3a3630,
    text: 0xd8d0c4,
    muted: 0x8a8278,
    accent: 0xd97757,
    added: 0x7ec49d,
    removed: 0xd97777,
  },
  everforest: {
    bg: 0x2d353b,
    panel: 0x343f44,
    active: 0x3d484d,
    border: 0x475258,
    text: 0xd3c6aa,
    muted: 0x859289,
    accent: 0xa7c080,
    added: 0xa7c080,
    removed: 0xe67e80,
  },
};

const hex = (n) => "#" + n.toString(16).padStart(6, "0");
const clamp = (n) => Math.max(0, Math.min(255, Math.round(n)));
const mix = (a, b, t) => {
  const ar = (a >> 16) & 255,
    ag = (a >> 8) & 255,
    ab = a & 255;
  const br = (b >> 16) & 255,
    bg = (b >> 8) & 255,
    bb = b & 255;
  return (
    (clamp(ar + (br - ar) * t) << 16) |
    (clamp(ag + (bg - ag) * t) << 8) |
    clamp(ab + (bb - ab) * t)
  );
};

function theme(seed) {
  return {
    bg: hex(seed.bg),
    panel: hex(seed.panel),
    active: hex(seed.active),
    border: hex(seed.border),
    text: hex(seed.text),
    muted: hex(seed.muted),
    accent: hex(seed.accent),
    added: hex(seed.added),
    removed: hex(seed.removed),
    addedBg: hex(mix(seed.bg, seed.added, 0.22)),
    removedBg: hex(mix(seed.bg, seed.removed, 0.22)),
    addedWordBg: hex(mix(seed.bg, seed.added, 0.38)),
    removedWordBg: hex(mix(seed.bg, seed.removed, 0.38)),
  };
}

const T = {
  opencode: theme(seeds.opencode),
  claude: theme(seeds.claude),
  everforest: theme(seeds.everforest),
};

// --- svg helpers -----------------------------------------------------------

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

function run({ x, y, value, fill, size, cw, weight = 400, opacity = 1 }) {
  return `<text x="${x}" y="${y}" fill="${fill}" font-family="${MONO}" font-size="${size}" font-weight="${weight}" textLength="${(value.length * cw).toFixed(2)}" lengthAdjust="spacingAndGlyphs" opacity="${opacity}" xml:space="preserve">${esc(value)}</text>`;
}

const rect = ({ x, y, width, height, fill, stroke, rx = 0, opacity = 1, strokeWidth = 1 }) =>
  `<rect x="${x}" y="${y}" width="${width}" height="${height}" rx="${rx}" fill="${fill}"${stroke ? ` stroke="${stroke}" stroke-width="${strokeWidth}"` : ""} opacity="${opacity}"/>`;

const line = ({ x1, y1, x2, y2, stroke, width = 1, opacity = 1 }) =>
  `<line x1="${x1}" y1="${y1}" x2="${x2}" y2="${y2}" stroke="${stroke}" stroke-width="${width}" opacity="${opacity}"/>`;

const dot = ({ cx, cy, r, fill, opacity = 1 }) =>
  `<circle cx="${cx}" cy="${cy}" r="${r}" fill="${fill}" opacity="${opacity}"/>`;

function seg(value, color = "text", bg = null) {
  return { value, color, bg };
}
const wseg = (value, color = "text", bg = "addedWordBg") => seg(value, color, bg);

let clipSeq = 0;
const nextClip = (prefix) => `${prefix}-${clipSeq++}`;

// --- rail renderer ---------------------------------------------------------

const HINTS = [
  ["a", "keep"],
  ["g", "commit"],
  ["P", "push"],
  ["L", "lock"],
  ["b", "branch"],
  ["?", "help"],
];

function fitHints(innerChars) {
  let used = 1;
  const chosen = [];
  for (const [k, v] of HINTS) {
    const cost = k.length + 1 + v.length + (chosen.length ? 3 : 0);
    if (used + cost > innerChars) break;
    chosen.push([k, v]);
    used += cost;
  }
  return chosen;
}

function renderRail({
  x,
  y,
  w,
  h,
  t,
  repo = "tinydiff",
  agent = "opencode",
  branch = "main",
  added = 5,
  removed = 1,
  scope = "Unreviewed",
  lock = "locked",
  files = [],
  fontSize = 11.5,
  cw = 6.9,
  lineHeight = 17,
  pad = 7,
  footer = true,
}) {
  const contentX = x + 1 + pad;
  const rightX = x + w - pad;
  const inner = w - 1 - 2 * pad;
  const innerChars = Math.floor(inner / cw);
  const base = (top) => top + lineHeight * 0.72;
  let out = rect({ x, y, width: w, height: h, fill: t.bg });
  out += line({ x1: x + 0.5, y1: y, x2: x + 0.5, y2: y + h, stroke: t.border, width: 1 });

  // row 1: dot repo · branch · agent   +N -M
  const r1 = base(y);
  out += dot({ cx: contentX + 3.2, cy: r1 - 4, r: 2.9, fill: t.accent });
  let cx = contentX + 2 * cw;
  out += text({ x: cx, y: r1, value: repo, fill: t.text, size: fontSize });
  cx += repo.length * cw;
  out += text({ x: cx, y: r1, value: " · ", fill: t.muted, size: fontSize });
  cx += 3 * cw;
  out += text({ x: cx, y: r1, value: branch, fill: t.muted, size: fontSize });
  cx += branch.length * cw;
  out += text({ x: cx, y: r1, value: " · ", fill: t.muted, size: fontSize });
  cx += 3 * cw;
  out += text({ x: cx, y: r1, value: agent, fill: t.muted, size: fontSize });
  const rem = `-${removed}`;
  const addText = `+${added}`;
  out += text({ x: rightX, y: r1, value: rem, fill: t.removed, size: fontSize, anchor: "end" });
  out += text({ x: rightX - (rem.length + 1) * cw, y: r1, value: addText, fill: t.added, size: fontSize, anchor: "end" });

  // row 2: scopes + lock pill
  const r2Top = y + lineHeight;
  const r2 = base(r2Top);
  const scopes = ["Turn", "Unreviewed", "All", "Commit"];
  let sx = contentX;
  scopes.forEach((s, i) => {
    if (i > 0) {
      out += text({ x: sx, y: r2, value: " · ", fill: t.muted, size: fontSize });
      sx += 3 * cw;
    }
    const active = s === scope;
    if (active) {
      out += rect({ x: sx - 2, y: r2Top + 2, width: s.length * cw + 4, height: lineHeight - 4, fill: t.panel, rx: 2 });
    }
    out += text({ x: sx, y: r2, value: s, fill: active ? t.text : t.muted, size: fontSize, weight: active ? 600 : 400 });
    sx += s.length * cw;
  });
  const lockLabel = lock === "locked" ? "● Push: Locked" : "○ Push: Open";
  const lockFill = lock === "locked" ? t.accent : t.added;
  const lockW = lockLabel.length * cw + 10;
  const lockX = rightX - lockW;
  out += rect({ x: lockX, y: r2Top + 2, width: lockW, height: lineHeight - 4, fill: t.panel, stroke: t.border, rx: 3 });
  out += text({ x: lockX + 5, y: r2, value: lockLabel, fill: lockFill, size: fontSize - 0.5, weight: 600 });

  out += line({ x1: x, y1: y + 2 * lineHeight + lineHeight / 2, x2: x + w, y2: y + 2 * lineHeight + lineHeight / 2, stroke: t.border });

  // file rows
  const listTop = y + 3 * lineHeight;
  const listBottom = footer ? y + h - 2 * lineHeight : y + h;
  const clipId = nextClip("rail");
  out += `<clipPath id="${clipId}"><rect x="${x}" y="${listTop}" width="${w}" height="${Math.max(0, listBottom - listTop)}"/></clipPath>`;
  out += `<g clip-path="url(#${clipId})">`;
  let ry = listTop;
  for (const file of files) {
    if (ry >= listBottom) break;
    const fbg = file.active ? t.active : t.bg;
    out += rect({ x: x + 1, y: ry, width: w - 1, height: lineHeight, fill: fbg });
    if (file.active) out += rect({ x, y: ry, width: 1.5, height: lineHeight, fill: t.accent });
    const marker = file.expanded ? "▾" : "▸";
    out += text({ x: contentX, y: base(ry), value: marker, fill: file.active ? t.accent : t.muted, size: fontSize });
    const slash = file.path.lastIndexOf("/");
    const dir = slash >= 0 ? file.path.slice(0, slash + 1) : "";
    const name = slash >= 0 ? file.path.slice(slash + 1) : file.path;
    let fx = contentX + 2 * cw;
    out += text({ x: fx, y: base(ry), value: dir, fill: t.muted, size: fontSize });
    fx += dir.length * cw;
    out += text({ x: fx, y: base(ry), value: name, fill: t.text, size: fontSize, weight: 700 });
    out += text({ x: rightX, y: base(ry), value: `-${file.removed}`, fill: t.removed, size: fontSize, anchor: "end" });
    out += text({ x: rightX - (`-${file.removed}`.length + 1) * cw, y: base(ry), value: `+${file.added}`, fill: t.added, size: fontSize, anchor: "end" });
    ry += lineHeight;
    if (!file.expanded) continue;
    for (const dl of file.lines || []) {
      if (ry >= listBottom) break;
      const lbg = dl.kind === "add" ? t.addedBg : dl.kind === "remove" ? t.removedBg : t.bg;
      out += rect({ x: x + 1, y: ry, width: w - 1, height: lineHeight, fill: lbg });
      out += rect({ x: contentX, y: ry + 2, width: 1.5, height: lineHeight - 4, fill: t.accent, opacity: 0.8 });
      const num = dl.kind === "remove" ? dl.old : dl.new;
      out += text({ x: contentX + 3.2 * cw, y: base(ry), value: String(num ?? ""), fill: t.muted, size: fontSize, anchor: "end" });
      const sign = dl.kind === "add" ? "+" : dl.kind === "remove" ? "-" : " ";
      const sc = dl.kind === "add" ? t.added : dl.kind === "remove" ? t.removed : t.muted;
      if (sign !== " ") out += text({ x: contentX + 4.2 * cw, y: base(ry), value: sign, fill: sc, size: fontSize });
      let col = 6.2;
      for (const part of dl.segs || []) {
        if (part.bg) {
          out += rect({ x: contentX + col * cw, y: ry + 1, width: part.value.length * cw, height: lineHeight - 2, fill: t[part.bg] || part.bg });
        }
        out += run({ x: contentX + col * cw, y: base(ry), value: part.value, fill: t[part.color] || t.text, size: fontSize, cw });
        col += part.value.length;
      }
      ry += lineHeight;
    }
  }
  out += "</g>";

  if (footer) {
    const ft = y + h - lineHeight;
    out += line({ x1: x, y1: ft - lineHeight / 2, x2: x + w, y2: ft - lineHeight / 2, stroke: t.border });
    const hints = fitHints(innerChars);
    let hx = contentX;
    out += text({ x: hx, y: base(ft), value: " ", fill: t.muted, size: fontSize });
    hx += cw;
    hints.forEach(([k, v], i) => {
      if (i > 0) {
        out += text({ x: hx, y: base(ft), value: " · ", fill: t.muted, size: fontSize });
        hx += 3 * cw;
      }
      out += text({ x: hx, y: base(ft), value: k, fill: t.text, size: fontSize });
      hx += k.length * cw;
      out += text({ x: hx, y: base(ft), value: " " + v, fill: t.muted, size: fontSize });
      hx += (1 + v.length) * cw;
    });
  }
  return out;
}

// --- content ---------------------------------------------------------------

const heroFiles = [
  {
    path: "src/app.rs",
    added: 18,
    removed: 4,
    active: true,
    expanded: true,
    lines: [
      { kind: "context", old: 224, new: 224, segs: [seg("pub fn open_commit_prompt(&mut self) {", "text")] },
      { kind: "add", new: 225, segs: [seg("    if let Some(name) = self.staged_unignored_env_paths.first() {", "text")] },
      { kind: "add", new: 226, segs: [seg("        self.prompt = Some(Prompt { kind: ConfirmCommitEnv { name } });", "text")] },
      { kind: "add", new: 227, segs: [seg("        return;", "keyword")] },
      { kind: "add", new: 228, segs: [seg("    }", "text")] },
      { kind: "context", old: 225, new: 229, segs: [seg("    let suggestion = ", "text"), seg("suggest_commit_message", "type"), seg("(&self.root, None);", "text")] },
      { kind: "remove", old: 226, segs: [seg("    self.prompt = Some(Prompt { input: String::new() });", "text")] },
      { kind: "add", new: 230, segs: [seg("    self.prompt = Some(Prompt { input: String::new(), ", "text"), wseg("suggestion"), seg(" });", "text")] },
      { kind: "context", old: 227, new: 231, segs: [seg("}", "text")] },
    ],
  },
  { path: "src/git.rs", added: 9, removed: 2, active: false, expanded: false, lines: [] },
  { path: "src/push_lock.rs", added: 6, removed: 0, active: false, expanded: false, lines: [] },
];

function windowChrome({ x, y, w, h, title, t }) {
  let out = rect({ x, y, width: w, height: h, fill: "#101112", stroke: t.border, rx: 12 });
  out += `<path d="M ${x} ${y + 12} A 12 12 0 0 1 ${x + 12} ${y} H ${x + w - 12} A 12 12 0 0 1 ${x + w} ${y + 12} V ${y + 34} H ${x} Z" fill="${t.panel}"/>`;
  out += dot({ cx: x + 20, cy: y + 17, r: 4.5, fill: "#e0655b" });
  out += dot({ cx: x + 38, cy: y + 17, r: 4.5, fill: "#d9a441" });
  out += dot({ cx: x + 56, cy: y + 17, r: 4.5, fill: "#63a85f" });
  out += text({ x: x + w / 2, y: y + 22, value: title, fill: t.muted, size: 11, anchor: "middle", family: SANS });
  return out;
}

function renderAgentPane({ x, y, w, h, t }) {
  let out = rect({ x, y, width: w, height: h, fill: t.bg });
  const left = x + 20;
  out += text({ x: left, y: y + 28, value: "opencode", fill: t.accent, size: 12, weight: 700 });
  out += text({ x: left + 72, y: y + 28, value: "~/tinydiff", fill: t.muted, size: 11 });
  out += text({ x: x + w - 20, y: y + 28, value: "main", fill: t.muted, size: 11, anchor: "end" });
  out += line({ x1: left, y1: y + 40, x2: x + w - 20, y2: y + 40, stroke: t.border });
  out += text({ x: left, y: y + 68, value: "❯", fill: t.accent, size: 14 });
  out += text({ x: left + 18, y: y + 68, value: "Add the .env guard before commit and keep push locked by default.", fill: t.text, size: 12, family: SANS });
  out += text({ x: left, y: y + 102, value: "✎", fill: t.accent, size: 12 });
  out += text({ x: left + 18, y: y + 102, value: "Edit src/app.rs", fill: t.text, size: 11.5, family: SANS });
  out += text({ x: x + w - 48, y: y + 102, value: "+18 -4", fill: t.added, size: 11, anchor: "end" });
  out += rect({ x: left, y: y + 118, width: w - 40, height: 210, fill: t.panel, stroke: t.border, rx: 8 });
  out += text({ x: left + 14, y: y + 140, value: "src/app.rs", fill: t.text, size: 11, weight: 700 });
  out += text({ x: x + w - 34, y: y + 140, value: "Rust", fill: t.muted, size: 10, anchor: "end" });
  out += line({ x1: left + 14, y1: y + 150, x2: x + w - 34, y2: y + 150, stroke: t.border });
  const code = [
    ["224", " ", "pub fn open_commit_prompt(&mut self) {", t.text, t.bg],
    ["225", "+", "    if let Some(name) = self.staged_unignored_env_paths.first() {", t.added, t.addedBg],
    ["226", "+", "        self.prompt = Some(Prompt { kind: ConfirmCommitEnv { name } });", t.added, t.addedBg],
    ["227", "+", "        return;", t.added, t.addedBg],
    ["228", "+", "    }", t.added, t.addedBg],
    ["229", " ", "    let suggestion = suggest_commit_message(&self.root, None);", t.text, t.bg],
    ["230", "+", "    self.prompt = Some(Prompt { input, suggestion });", t.added, t.addedBg],
  ];
  let cy = y + 172;
  for (const [n, s, c, sc, bg] of code) {
    out += rect({ x: left + 1, y: cy - 12, width: w - 42, height: 18, fill: bg });
    out += text({ x: left + 36, y: cy, value: n, fill: t.muted, size: 10.5, anchor: "end" });
    out += text({ x: left + 46, y: cy, value: s, fill: sc, size: 10.5 });
    out += text({ x: left + 62, y: cy, value: c, fill: t.text, size: 10.5 });
    cy += 18;
  }
  out += text({ x: left, y: y + 356, value: "●", fill: t.accent, size: 11 });
  out += text({ x: left + 16, y: y + 356, value: "working", fill: t.accent, size: 10.5, family: SANS });
  out += text({ x: left + 70, y: y + 356, value: "review the rail, then press g to commit", fill: t.muted, size: 10.5, family: SANS });
  return out;
}

function heroSvg() {
  const t = T.opencode;
  const w = 1280, h = 720;
  let out = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-labelledby="heroTitle heroDesc">`;
  out += `<title id="heroTitle">tinydiff side-by-side with a CLI coding agent</title>`;
  out += `<desc id="heroDesc">A split terminal showing an agent session on the left and the tinydiff live diff rail on the right with Push Lock, scope bar, inline diff, and review hints.</desc>`;
  out += `<defs><linearGradient id="heroBg" x1="0" y1="0" x2="0" y2="1"><stop offset="0%" stop-color="#0d0e11"/><stop offset="100%" stop-color="#0b0c0f"/></linearGradient></defs>`;
  out += rect({ x: 0, y: 0, width: w, height: h, fill: "url(#heroBg)" });
  const wx = 40, wy = 36, ww = 1200, wh = 648;
  out += windowChrome({ x: wx, y: wy, w: ww, h: wh, title: "tinydiff · opencode", t });
  const bodyY = wy + 34;
  const bodyH = wh - 34;
  const leftW = 760;
  out += `<clipPath id="heroBody"><rect x="${wx}" y="${bodyY}" width="${ww}" height="${bodyH}" rx="0"/></clipPath>`;
  out += `<g clip-path="url(#heroBody)">`;
  out += renderAgentPane({ x: wx, y: bodyY, w: leftW, h: bodyH, t });
  out += line({ x1: wx + leftW + 0.5, y1: bodyY, x2: wx + leftW + 0.5, y2: bodyY + bodyH, stroke: t.border });
  out += renderRail({ x: wx + leftW + 1, y: bodyY, w: ww - leftW - 1, h: bodyH, t, repo: "tinydiff", agent: "opencode", branch: "main", added: 33, removed: 6, scope: "Unreviewed", lock: "locked", files: heroFiles, fontSize: 11.2, cw: 6.72, lineHeight: 17, pad: 7, footer: true });
  out += `</g>`;
  out += `</svg>`;
  return out;
}

function themesShowcaseSvg() {
  const w = 1280, h = 360;
  const cards = [
    { name: "opencode", label: "opencode · dark", t: T.opencode, lock: "locked" },
    { name: "claude", label: "claude · warm", t: T.claude, lock: "open" },
    { name: "everforest", label: "everforest · calm", t: T.everforest, lock: "locked" },
  ];
  const cardW = 392, cardH = 230, gap = 24, startX = 28, topY = 44;
  let out = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-labelledby="themesTitle themesDesc">`;
  out += `<title id="themesTitle">tinydiff theme showcase</title>`;
  out += `<desc id="themesDesc">Three compact tinydiff theme cards: opencode, claude, and everforest.</desc>`;
  out += rect({ x: 0, y: 0, width: w, height: h, fill: "#0d0e11" });
  out += text({ x: 28, y: 28, value: "Themes follow the agent automatically", fill: "#8b8f96", size: 13, family: SANS });
  cards.forEach((c, i) => {
    const x = startX + i * (cardW + gap);
    const files = [{
      path: "src/auth.ts", added: 5, removed: 1, active: true, expanded: true,
      lines: [
        { kind: "add", new: 12, segs: [seg("  if (!", "text"), seg("rateLimit", "type"), seg("(ip)) return 429;", "text")] },
        { kind: "remove", old: 12, segs: [seg("  const ok = verify(pw, user.", "text"), wseg("hash", "text", "removedWordBg"), seg(");", "text")] },
        { kind: "add", new: 13, segs: [seg("  const ok = verify(pw, user.", "text"), wseg("passwordHash"), seg(");", "text")] },
      ],
    }];
    out += rect({ x, y: topY, width: cardW, height: cardH, fill: c.t.bg, stroke: c.t.border, rx: 10 });
    out += `<clipPath id="theme-${i}"><rect x="${x}" y="${topY}" width="${cardW}" height="${cardH}" rx="10"/></clipPath>`;
    out += `<g clip-path="url(#theme-${i})">`;
    out += renderRail({ x, y: topY, w: cardW, h: cardH, t: c.t, repo: "repo", agent: c.name === "opencode" ? "opencode" : c.name, branch: "main", added: 5, removed: 1, scope: "Unreviewed", lock: c.lock, files, fontSize: 9.4, cw: 5.64, lineHeight: 14, pad: 6, footer: false });
    out += `</g>`;
    out += text({ x: x + cardW / 2, y: topY + cardH + 28, value: c.label, fill: "#9aa0a6", size: 12, anchor: "middle", family: SANS });
  });
  out += `</svg>`;
  return out;
}

function pushLockSvg() {
  const w = 960, h = 260;
  const t = T.opencode;
  let out = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-labelledby="lockTitle lockDesc">`;
  out += `<title id="lockTitle">Push Lock toggle</title>`;
  out += `<desc id="lockDesc">Push Lock blocks agent pushes while P still pushes with TINYDIFF_ALLOW_PUSH=1.</desc>`;
  out += rect({ x: 0, y: 0, width: w, height: h, fill: "#0d0e11" });
  const card = (x, label, lock, note) => {
    out += rect({ x, y: 24, width: 440, height: 170, fill: t.panel, stroke: t.border, rx: 10 });
    out += text({ x: x + 20, y: 54, value: label, fill: t.text, size: 13, weight: 700, family: SANS });
    const pill = lock ? "● Push: Locked" : "○ Push: Open";
    const fill = lock ? t.accent : t.added;
    out += rect({ x: x + 20, y: 72, width: pill.length * 7.2 + 16, height: 28, fill: t.bg, stroke: t.border, rx: 6 });
    out += text({ x: x + 28, y: 91, value: pill, fill, size: 12, weight: 700 });
    out += text({ x: x + 20, y: 128, value: note, fill: t.muted, size: 12, family: SANS });
    out += text({ x: x + 20, y: 152, value: lock ? "Agent git push: blocked by pre-push guard" : "Agent git push: allowed by repo policy", fill: lock ? t.removed : t.added, size: 11.5, family: SANS });
  };
  card(28, "Locked for agents", true, "Press P in tinydiff: pushes with TINYDIFF_ALLOW_PUSH=1");
  card(492, "Open when you want", false, "Press L to toggle the marker and managed pre-push hook");
  out += text({ x: 28, y: 228, value: "L toggles · P confirms push · agents get a clear block reason", fill: "#8b8f96", size: 12, family: SANS });
  out += `</svg>`;
  return out;
}

function workflowSvg() {
  const w = 1120, h = 340;
  const t = T.opencode;
  let out = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-labelledby="wfTitle wfDesc">`;
  out += `<title id="wfTitle">tinydiff workflow actions</title>`;
  out += `<desc id="wfDesc">Stage all and commit with Tab suggestion, branch picker, and .env warning.</desc>`;
  out += rect({ x: 0, y: 0, width: w, height: h, fill: "#0d0e11" });
  const panel = (x, title, lines) => {
    out += rect({ x, y: 24, width: 344, height: 268, fill: t.panel, stroke: t.border, rx: 10 });
    out += text({ x: x + 18, y: 52, value: title, fill: t.text, size: 13, weight: 700, family: SANS });
    let yLine = 82;
    for (const [k, v, c] of lines) {
      out += text({ x: x + 18, y: yLine, value: k, fill: t.accent, size: 11.5, weight: 700 });
      out += text({ x: x + 64, y: yLine, value: v, fill: c || t.muted, size: 11.5, family: SANS });
      yLine += 28;
    }
  };
  panel(24, "Stage and commit", [
    ["A", "stage all tracked + untracked files"],
    ["g", "Commit message (2 files) > Update docs [Tab]", t.text],
    ["Tab", "accept offline suggestion", t.added],
    ["Enter", "commit and show short oid", t.muted],
  ]);
  panel(388, "Branch switch", [
    ["b", "open local branch picker"],
    ["↓/j", "move selection", t.muted],
    ["Enter", "switch branch, or prompt to carry edits", t.text],
    ["Esc", "close picker", t.muted],
  ]);
  panel(752, ".env guard", [
    ["A/g", "detect unignored .env files"],
    ["warn", "Unignored .env file detected (.env). Stage anyway? [y/N]", t.removed],
    ["y", "explicit confirmation required", t.text],
    ["n/Esc", "cancel safely", t.muted],
  ]);
  out += `</svg>`;
  return out;
}

function socialSvg() {
  const w = 1280, h = 640;
  const t = T.opencode;
  let out = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}" role="img" aria-labelledby="socialTitle socialDesc">`;
  out += `<title id="socialTitle">tinydiff social preview</title>`;
  out += `<desc id="socialDesc">tinydiff: a slim, always-on terminal git diff rail for CLI coding agents.</desc>`;
  out += rect({ x: 0, y: 0, width: w, height: h, fill: "#0e1014" });
  out += text({ x: 72, y: 150, value: "tinydiff", fill: "#f0f3f6", size: 88, weight: 700, family: SANS, letterSpacing: -2 });
  out += text({ x: 72, y: 214, value: "A slim, always-on terminal git diff rail for CLI coding agents.", fill: "#b7bec7", size: 28, family: SANS });
  out += text({ x: 72, y: 262, value: "Rust · ~1.8 MB · MIT", fill: "#8b949e", size: 22, family: SANS });
  // small preview on right
  const px = 760, py = 110, pw = 448, ph = 420;
  out += rect({ x: px - 1, y: py - 1, width: pw + 2, height: ph + 2, fill: "#151922", stroke: "#2a313c", rx: 12 });
  const files = [{
    path: "src/app.rs", added: 12, removed: 2, active: true, expanded: true,
    lines: [
      { kind: "add", new: 42, segs: [seg("  if push_locked { ", "text"), seg("block_agent_push()", "type"), seg("; }", "text")] },
      { kind: "remove", old: 42, segs: [seg("  push_now();", "text")] },
      { kind: "context", old: 43, new: 43, segs: [seg("  render_footer(frame, app);", "text")] },
    ],
  }, { path: "src/git.rs", added: 4, removed: 0, active: false, expanded: false, lines: [] }];
  out += `<clipPath id="socialClip"><rect x="${px}" y="${py}" width="${pw}" height="${ph}" rx="12"/></clipPath>`;
  out += `<g clip-path="url(#socialClip)">`;
  out += renderRail({ x: px, y: py, w: pw, h: ph, t, repo: "tinydiff", agent: "opencode", branch: "main", added: 16, removed: 2, scope: "Unreviewed", lock: "locked", files, fontSize: 10.5, cw: 6.3, lineHeight: 15.5, pad: 7, footer: true });
  out += `</g>`;
  out += `</svg>`;
  return out;
}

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
    "/usr/bin/chromium-browser",
    "/usr/bin/chromium",
  ].filter(Boolean);
  for (const c of candidates) {
    try { execFileSync(c, ["--version"], { stdio: "ignore" }); return c; } catch {}
  }
  return null;
}

function pngSize(file) {
  const b = readFileSync(file);
  return { width: b.readUInt32BE(16), height: b.readUInt32BE(20) };
}

function renderPng(svgFile, pngFile, width, height) {
  const browser = findBrowser();
  if (!browser) throw new Error("No Chrome/Edge found. Set CHROME_PATH to rasterize PNG.");
  const profile = path.join(tmpdir(), `tinydiff-assets-${process.pid}`);
  mkdirSync(profile, { recursive: true });
  try {
    execFileSync(browser, [
      "--headless=new", "--disable-gpu", "--hide-scrollbars", "--no-first-run",
      "--no-default-browser-check", "--disable-extensions", "--force-device-scale-factor=1",
      `--window-size=${width},${height}`, `--user-data-dir=${profile}`,
      "--run-all-compositor-stages-before-draw", "--virtual-time-budget=2500",
      `--screenshot=${pngFile}`, pathToFileURL(svgFile).href,
    ], { stdio: "ignore" });
  } finally {
    rmSync(profile, { recursive: true, force: true });
  }
  const size = pngSize(pngFile);
  if (size.width !== width || size.height !== height) {
    throw new Error(`Expected ${width}x${height}, got ${size.width}x${size.height} for ${path.basename(pngFile)}`);
  }
  return size;
}

const heroFile = path.join(ASSETS, "hero-preview.svg");
const themesFile = path.join(ASSETS, "themes-showcase.svg");
const lockFile = path.join(ASSETS, "push-lock-toggle.svg");
const workflowFile = path.join(ASSETS, "workflow-actions.svg");
const socialSvgFile = path.join(ASSETS, "social-preview.svg");
const socialPngFile = path.join(ASSETS, "social-preview.png");

writeFileSync(heroFile, heroSvg());
writeFileSync(themesFile, themesShowcaseSvg());
writeFileSync(lockFile, pushLockSvg());
writeFileSync(workflowFile, workflowSvg());
writeFileSync(socialSvgFile, socialSvg());
const social = renderPng(socialSvgFile, socialPngFile, 1280, 640);

console.log(`wrote ${path.relative(ROOT, heroFile)} (1280x720)`);
console.log(`wrote ${path.relative(ROOT, themesFile)} (1280x360)`);
console.log(`wrote ${path.relative(ROOT, lockFile)} (960x260)`);
console.log(`wrote ${path.relative(ROOT, workflowFile)} (1120x340)`);
console.log(`wrote ${path.relative(ROOT, socialSvgFile)} (1280x640)`);
console.log(`wrote ${path.relative(ROOT, socialPngFile)} (${social.width}x${social.height})`);
