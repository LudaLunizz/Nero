// Nero Tiling: the decisions, without GNOME. extension.js feeds it plain
// rects and carries out the answer; tests/test-logic.mjs runs it under gjs.
// Free-space maths is Nero's Rust core (nero_core.wasm through nero.js).
import { call } from "./nero.js";

// The layout for workspace ws on monitor mon: that workspace's pick, else
// workspace 0's pick for the monitor, else the first layout. null when there
// are no layouts.
export function layoutFor(layouts, selected, ws, mon) {
  // "" = no pick there (withSelected fills up with it)
  const id = selected[ws]?.[mon] || selected[0]?.[mon];
  return layouts.find((l) => l.id === id) ?? layouts[0] ?? null;
}

// The layout's tiles in pixels on this work area.
// shortcut: a tile on the screen edge gets outer + inner/2 there, not outer alone; split the inset per side if gaps get used.
export function tileRects(layout, wa, inner = 0, outer = 0) {
  const a = { x: wa.x + outer, y: wa.y + outer, width: wa.width - 2 * outer, height: wa.height - 2 * outer };
  const h = inner / 2;
  return layout.tiles.map((t) => {
    const x = Math.round(a.x + t.x * a.width), y = Math.round(a.y + t.y * a.height);
    const r = Math.round(a.x + (t.x + t.width) * a.width), b = Math.round(a.y + (t.y + t.height) * a.height);
    return { x: x + h, y: y + h, width: r - x - inner, height: b - y - inner };
  });
}

// The work area less the gap tiles keep to the screen edge.
const edgeArea = (wa, inner, outer) => {
  const n = outer + inner / 2;
  return { x: wa.x + n, y: wa.y + n, width: wa.width - 2 * n, height: wa.height - 2 * n };
};

// Windows grown by the inner gap on every side: free space found around them then
// keeps that gap, as the tiles do.
const padded = (rects, gap) =>
  gap ? rects.map((r) => ({ x: r.x - gap, y: r.y - gap, width: r.width + 2 * gap, height: r.height + 2 * gap })) : rects;

// Where a new window goes: the first free tile, shrunk to the free space
// between the windows already there (occupied), keeping the inner gap to them.
// null when every tile is taken.
export function placeNew(tiles, occupied, wa, gap = 0) {
  const free = call("freeTiles", tiles, occupied);
  if (!free.length) return null;
  const others = free.slice(1).map((i) => tiles[i]);
  return call("fitToFreeSpace", tiles[free[0]], padded(occupied, gap), wa, others);
}

const inside = (r, p) => p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height;

// Index of the tile under point p, or -1.
export const tileAt = (tiles, p) => tiles.findIndex((t) => inside(t, p));

// The smallest rect covering tiles i and j (a drag that spans tiles).
export function spanRect(tiles, i, j) {
  const a = tiles[i], b = tiles[j];
  const x = Math.min(a.x, b.x), y = Math.min(a.y, b.y);
  return { x, y, width: Math.max(a.x + a.width, b.x + b.width) - x, height: Math.max(a.y + a.height, b.y + b.height) - y };
}

// Where a Ctrl-drag drops the window: the span from spanFrom (a tile index)
// to the tile under the pointer, else the open space under the pointer shaped
// by the layout (core fluidShape), else the plain tile under the pointer.
// null when the pointer is over no tile.
export function dropTarget(tiles, obstacles, wa, p, spanFrom = -1, gap = 0, outer = 0) {
  const i = tileAt(tiles, p);
  if (i < 0) return null;
  if (spanFrom >= 0) return spanRect(tiles, spanFrom, i);
  return call("fluidShape", tiles, padded(obstacles, gap), edgeArea(wa, gap, outer), p) ?? tiles[i];
}

// Window menu "Fill free space": frame grown up to the other windows and the
// screen edge, keeping the gaps the tiles keep.
export function fillRect(frame, others, wa, inner = 0, outer = 0) {
  // a neighbour touching at the gap overlaps its padded copy by up to the gap: still touching (core tol 10)
  return call("growIntoFreeSpace", frame, padded(others, inner), edgeArea(wa, inner, outer), 10 + inner);
}

// A tiled window dragged out gets its size from before it was tiled back,
// with the pointer at the same share of its width.
export function restoreRect(frame, orig, p) {
  const share = frame.width > 0 ? (p.x - frame.x) / frame.width : 0.5;
  return { x: Math.round(p.x - share * orig.width), y: frame.y, width: orig.width, height: orig.height };
}

// Screen edges, adaptive: a plain drag that touches an edge of monitor g
// (within offset px) snaps into the layout tile at that spot of the edge.
// The pointer is first pulled into the work area (the top bar sits on the
// top edge). null away from the edges.
export function edgeTarget(tiles, g, wa, p, offset = 1) {
  const near = p.x <= g.x + offset || p.x >= g.x + g.width - 1 - offset || p.y <= g.y + offset || p.y >= g.y + g.height - 1 - offset;
  if (!near) return null;
  const q = {
    x: Math.min(Math.max(p.x, wa.x), wa.x + wa.width - 1),
    y: Math.min(Math.max(p.y, wa.y), wa.y + wa.height - 1),
  };
  return tiles[tileAt(tiles, q)] ?? null;
}

// Snap assistant: a row of small pictures of every layout, at the top of the
// work area wa. Returns the panel rect and, per tile of every layout, its
// small rect on screen: {panel, minis: [{layout, tile, rect}]}.
export function assistantLayout(layouts, wa, size = 80, gap = 12, pad = 10) {
  // one fixed 16:9 picture on every screen (portrait and the 7" too), so the row looks the same everywhere (user, 15 Dec)
  const miniW = Math.round((size * 16) / 9), miniH = size;
  const width = pad * 2 + layouts.length * miniW + Math.max(0, layouts.length - 1) * gap;
  const panel = { x: Math.round(wa.x + (wa.width - width) / 2), y: wa.y + 8, width, height: miniH + pad * 2 };
  const minis = [];
  layouts.forEach((l, li) => {
    const box = { x: panel.x + pad + li * (miniW + gap), y: panel.y + pad, width: miniW, height: miniH };
    tileRects(l, box, 0, 0).forEach((rect, ti) => minis.push({ layout: li, tile: ti, rect }));
  });
  return { panel, minis };
}

// Where a window drag can be held: every top edge one screen shares with a
// screen above it (never a side edge); holdSpan picks the part that blocks.
// Row y = the lower screen's top row. [{mon, y, x1, x2}]
export function holdEdges(monitors) {
  const out = [];
  monitors.forEach((b, i) => monitors.forEach((u, j) => {
    if (i === j || b.y !== u.y + u.height) return;
    const x1 = Math.max(u.x, b.x), x2 = Math.min(u.x + u.width, b.x + b.width);
    if (x2 > x1) out.push({ mon: i, y: b.y, x1, x2 });
  }));
  return out;
}

// The edges screen i shares with other screens, each with the way back into
// i ("+x" = rightwards...). A focused game gets a wall on each, so the
// pointer stops at its screen border and edge-scrolling works (user, 31 Dec).
export function screenWalls(monitors, i) {
  const m = monitors[i], r = m.x + m.width, b = m.y + m.height, out = [];
  monitors.forEach((o, j) => {
    if (j === i) return;
    const y1 = Math.max(m.y, o.y), y2 = Math.min(b, o.y + o.height), x1 = Math.max(m.x, o.x), x2 = Math.min(r, o.x + o.width);
    if (y2 > y1 && o.x + o.width === m.x) out.push({ x1: m.x, y1, x2: m.x, y2, back: "+x" });
    if (y2 > y1 && o.x === r) out.push({ x1: r, y1, x2: r, y2, back: "-x" });
    if (x2 > x1 && o.y + o.height === m.y) out.push({ x1, y1: m.y, x2, y2: m.y, back: "+y" });
    if (x2 > x1 && o.y === b) out.push({ x1, y1: b, x2, y2: b, back: "-y" });
  });
  return out;
}

// Where hold h blocks now, [x1, x2] or null (user, 20 Dec): with Ctrl the
// whole shared edge, both ways; without Ctrl only the layout bar (bar = the
// lower screen's snap assistant panel, or null) and only going up, so a drag
// leaves a screen freely beside the bar and never stops coming down.
export function holdSpan(h, ctrl, bar) {
  if (!h.dir) return null;
  if (ctrl) return [h.x1, h.x2];
  if (h.dir !== "up" || !bar) return null;
  const x1 = Math.max(h.x1, bar.x), x2 = Math.min(h.x2, bar.x + bar.width);
  return x2 > x1 ? [x1, x2] : null;
}

// One drag tick for hold h ({y, dir, held, span}) at pointer p. dir is the
// way it blocks: "down" (from above), "up" (from below) or null (let
// through); span = where its barrier is now (holdSpan). Held = resting on
// row y inside the span; pulled back 10 px = the next push goes through,
// unless closed (Ctrl going up: the top stays shut). Once the pointer is
// 10 px past the edge it holds again the other way. Returns the new dir.
export function holdStep(h, p, closed = false) {
  if (h.span && p.x >= h.span[0] && p.x <= h.span[1] && p.y >= h.y && p.y <= h.y + 1) h.held = true;
  const above = p.y < h.y - 10, below = p.y > h.y + 10;
  if (h.held && !closed && ((h.dir === "down" && above) || (h.dir === "up" && below))) {
    h.dir = null;
    h.from = above ? "above" : "below";
  } else if (h.dir === null ? (h.from === "above" ? below : above) : (h.dir === "down" ? below : above)) {
    h.dir = below ? "up" : "down";
  } else return h.dir;
  h.held = false;
  return h.dir;
}

// The small tile under point p, or null.
export const miniAt = (minis, p) => minis.find((m) => inside(m.rect, p)) ?? null;

// Which edges a resize grab holds, from the Meta.GrabOp name (RESIZING_NE ...):
// [dragH, dragV] as "left"/"right"/"top"/"bottom" or null. null for other grabs.
export function grabSides(name) {
  const m = /^RESIZING_([NS]?)([EW]?)$/.exec(name ?? "");
  if (!m || !(m[1] || m[2])) return null;
  return [{ E: "right", W: "left" }[m[2]] ?? null, { N: "top", S: "bottom" }[m[1]] ?? null];
}

// Ctrl-resize, one step: where each linked window goes now that the dragged
// window went from dragStart to dragNow. linked: core linkedFind output;
// starts: the frames of `others` at grab start.
export function linkedStep(linked, starts, dragStart, dragNow, dragH, dragV) {
  const delta = { x: dragNow.x - dragStart.x, y: dragNow.y - dragStart.y, width: dragNow.width - dragStart.width, height: dragNow.height - dragStart.height };
  // shortcut: min size 0, so a neighbour can be squeezed below what its app allows; pass the app's minimum if that shows
  return linked.map((l) => call("linkedRect", starts[l.i], delta, l.h, l.v, dragH, dragV));
}

const area = (r) => Math.max(0, r.width) * Math.max(0, r.height);
function iou(a, b) {
  const w = Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x);
  const h = Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y);
  const i = w > 0 && h > 0 ? w * h : 0;
  return i / (area(a) + area(b) - i || 1);
}
const centre = (r) => ({ x: r.x + r.width / 2, y: r.y + r.height / 2 });
const AXIS = { left: ["x", -1], right: ["x", 1], up: ["y", -1], down: ["y", 1] };

// The tile a window sits in (mostly covers), or -1.
export const tileOf = (tiles, frame) => tiles.findIndex((t) => iou(t, frame) > 0.8);

// The tile next to tile `from` in direction dir (left/right/up/down): the
// closest one beyond it that lines up with it, or -1.
export function nextTile(tiles, from, dir) {
  const [ax, sign] = AXIS[dir];
  const per = ax === "x" ? "y" : "x", len = ax === "x" ? "height" : "width";
  const f = tiles[from], fc = centre(f);
  let best = -1, bestKey = null;
  tiles.forEach((t, i) => {
    const c = centre(t);
    const ahead = (c[ax] - fc[ax]) * sign;
    const lined = Math.min(t[per] + t[len], f[per] + f[len]) - Math.max(t[per], f[per]) > 0;
    if (i === from || ahead <= 1 || !lined) return;
    const key = [ahead, Math.abs(c[per] - fc[per])];
    if (!bestKey || key[0] < bestKey[0] || (key[0] === bestKey[0] && key[1] < bestKey[1])) [best, bestKey] = [i, key];
  });
  return best;
}

// Coming from another monitor in direction dir: the tile on the edge the
// window enters through, closest to `at` (its centre on the other axis).
export function enteringTile(tiles, dir, at) {
  const [ax, sign] = AXIS[dir];
  const per = ax === "x" ? "y" : "x";
  const edge = (t) => (sign > 0 ? t[ax] : -(t[ax] + (ax === "x" ? t.width : t.height)));
  let best = -1;
  tiles.forEach((t, i) => {
    if (best < 0) return void (best = i);
    const b = tiles[best];
    const d = edge(t) - edge(b) || Math.abs(centre(t)[per] - at) - Math.abs(centre(b)[per] - at);
    if (d < 0) best = i;
  });
  return best;
}

// selected-layouts with layout id picked for workspace ws and monitor mon.
// Rows and entries that do not exist yet are filled with that monitor's
// pick on workspace 0 (what layoutFor falls back to), so nothing else moves.
export function withSelected(selected, ws, mon, id) {
  const out = selected.map((row) => [...row]);
  for (let w = out.length; w <= ws; w++) out.push([]);
  for (let m = out[ws].length; m <= mon; m++) out[ws].push(out[0]?.[m] ?? "");
  out[ws][mon] = id;
  return out;
}

// The one-tile layout: a screen as one plain field.
export const FULL = { id: "Full", tiles: [{ x: 0, y: 0, width: 1, height: 1, groups: [] }] };

const EPS = 0.002;
const near = (a, b) => Math.abs(a - b) < EPS;

// layouts with FULL added when none of them is a single whole-screen tile.
export function withFull(layouts) {
  const whole = (l) => l.tiles?.length === 1 && near(l.tiles[0].x, 0) && near(l.tiles[0].y, 0) && near(l.tiles[0].width, 1) && near(l.tiles[0].height, 1);
  return layouts.some(whole) ? layouts : [...layouts, Object.assign({}, FULL, { id: layouts.some((l) => l.id === FULL.id) ? "Full screen" : FULL.id })];
}

// Back to the layout: which tile each window (frames, top of the stack first)
// goes to. The window covering a tile most keeps it; the rest take the free
// tiles in stack order; with more windows than tiles the extra ones go to the
// tile under their centre (else the first), stacked on top of its owner.
export function retileAssign(tiles, frames) {
  const out = frames.map(() => -1);
  if (!tiles.length) return out;
  const pairs = [];
  frames.forEach((f, w) => tiles.forEach((t, i) => { const s = iou(t, f); if (s > 0) pairs.push([s, w, i]); }));
  pairs.sort((a, b) => b[0] - a[0] || a[1] - b[1] || a[2] - b[2]);
  const taken = new Set();
  for (const [, w, i] of pairs) {
    if (out[w] >= 0 || taken.has(i)) continue;
    out[w] = i;
    taken.add(i);
  }
  const free = tiles.map((_t, i) => i).filter((i) => !taken.has(i));
  frames.forEach((f, w) => {
    if (out[w] >= 0) return;
    out[w] = free.length ? free.shift() : Math.max(0, tileAt(tiles, centre(f)));
  });
  return out;
}

// ---- layout editor model: tiles in 0..1 shares, {x, y, width, height, groups}
// No object spread or flatMap in this file: KWin's JS engine (Nero on KDE) has neither.
const copyTiles = (tiles) => tiles.map((t) => Object.assign({}, t, { groups: [...(t.groups ?? [])] }));

// Split tile i at share `at` (x when vertical, else y). The two halves share
// a new group id: the new line is its own slider.
export function splitTile(tiles, i, at, vertical) {
  const out = copyTiles(tiles), t = out[i];
  const [pos, len] = vertical ? ["x", "width"] : ["y", "height"];
  if (at <= t[pos] + EPS || at >= t[pos] + t[len] - EPS) return out;
  const id = Math.max(0, ...[].concat(...out.map((u) => u.groups))) + 1;
  const b = Object.assign({}, t, { groups: [...t.groups, id] });
  b[pos] = at;
  b[len] = t[pos] + t[len] - at;
  t[len] = at - t[pos];
  t.groups.push(id);
  out.splice(i + 1, 0, b);
  return out;
}

// Remove tile i: a neighbour sharing one whole edge with it grows over it.
// Unchanged when no neighbour lines up (or it is the last tile).
export function removeTile(tiles, i) {
  if (tiles.length < 2) return copyTiles(tiles);
  const t = tiles[i];
  const j = tiles.findIndex((u, k) => k !== i && (
    (near(u.y, t.y) && near(u.height, t.height) && (near(u.x + u.width, t.x) || near(t.x + t.width, u.x))) ||
    (near(u.x, t.x) && near(u.width, t.width) && (near(u.y + u.height, t.y) || near(t.y + t.height, u.y)))));
  if (j < 0) return copyTiles(tiles);
  const out = copyTiles(tiles), u = out[j];
  const x = Math.min(u.x, t.x), y = Math.min(u.y, t.y);
  Object.assign(u, { x, y, width: Math.max(u.x + u.width, t.x + t.width) - x, height: Math.max(u.y + u.height, t.y + t.height) - y });
  out.splice(i, 1);
  return out;
}

// Move the line of `chain` (core pickChain) to share c. Only the given
// segments move (all of them for a joined line). No tile gets thinner than
// min: c is clamped.
export function moveLine(tiles, chain, segments, c, min = 0.03) {
  const out = copyTiles(tiles);
  const [pos, len] = chain.vertical ? ["x", "width"] : ["y", "height"];
  const prev = [...new Set([].concat(...segments.map((s) => s.prev)))], next = [...new Set([].concat(...segments.map((s) => s.next)))];
  const lo = Math.max(...prev.map((k) => out[k][pos] + min)), hi = Math.min(...next.map((k) => out[k][pos] + out[k][len] - min));
  if (!(lo <= hi)) return out;
  const v = Math.min(Math.max(c, lo), hi);
  for (const k of prev) out[k][len] = v - out[k][pos];
  for (const k of next) {
    out[k][len] = out[k][pos] + out[k][len] - v;
    out[k][pos] = v;
  }
  return out;
}

// The pieces of the chain a drag at share `along` moves: all when the line is
// joined, else the piece under the pointer (or the nearest one).
export function piecesToMove(chain, attached, along) {
  if (attached) return chain.segments;
  const d = (s) => (along < s.from ? s.from - along : along > s.to ? along - s.to : 0);
  return [chain.segments.reduce((a, b) => (d(b) < d(a) ? b : a))];
}

// A new layout: two tiles side by side (30/70), with a number id no layout has.
export function newLayout(layouts, rand = Math.random) {
  let id;
  do id = String(Math.floor(10_000_000 + rand() * 90_000_000));
  while (layouts.some((l) => l.id === id));
  return { id, tiles: [{ x: 0, y: 0, width: 0.3, height: 1, groups: [1] }, { x: 0.3, y: 0, width: 0.7, height: 1, groups: [1] }] };
}

// layouts with entry i moved one place left (step -1) or right (+1).
export function moveLayout(layouts, i, step) {
  const j = i + step, out = [...layouts];
  if (j < 0 || j >= out.length) return out;
  [out[i], out[j]] = [out[j], out[i]];
  return out;
}

// layouts with l put in place of the one with its id, or added at the end.
export function withLayout(layouts, l) {
  const i = layouts.findIndex((o) => o.id === l.id);
  return i < 0 ? [...layouts, l] : layouts.map((o, k) => (k === i ? l : o));
}

// The layouts shown on the screen with this connector: those without a
// screens list (every screen) or with the connector in it. All of them when
// none is left, so a screen always has something to tile into.
export function onScreen(layouts, connector) {
  const mine = layouts.filter((l) => !l.screens?.length || l.screens.includes(connector));
  return mine.length ? mine : layouts;
}

// layouts with layout id shown on connector c, or no longer (on = false).
// all = the connectors of every screen now; a layout on all of them drops
// its screens list. The last screen of a layout stays on.
export function withScreen(layouts, id, c, on, all) {
  return layouts.map((l) => {
    if (l.id !== id) return l;
    const now = l.screens?.length ? l.screens : all;
    const screens = on ? [...new Set([...now, c])] : now.filter((s) => s !== c);
    if (!screens.length) return l;
    const rest = Object.assign({}, l);
    delete rest.screens;
    return all.every((s) => screens.includes(s)) ? rest : Object.assign(rest, { screens });
  });
}
