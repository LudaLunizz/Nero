// Differential test: kde/nero-kwin/contents/code/core-tiling.mjs against the Rust
// core it ports (nero_core.wasm, called through the same JSON ABI as core/js/nero.js).
// Seeded random and realistic inputs, results compared exactly (-0 too, key order
// free), errors by message. Node 22:
//   node kde/tests/core-tiling-diff.mjs [seed]      (NERO_WASM=path to pick the wasm)
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";
import { fns, hypot } from "../nero-kwin/contents/code/core-tiling.mjs";

const WASM = process.env.NERO_WASM || `${homedir()}/.cache/nero-kde/wasm/nero_core.wasm`;
const N = 2500; // cases per function
const seed = Number(process.argv[2] || 20261221);

// --- the wasm, called like core/js/nero.js does ---
const enc = new TextEncoder(), dec = new TextDecoder();
const mod = new WebAssembly.Module(readFileSync(WASM));
let ex = new WebAssembly.Instance(mod, {}).exports;
function wasm(f, args) {
  const req = enc.encode(JSON.stringify({ f, a: args }));
  try {
    const ptr = ex.nero_alloc(req.length);
    new Uint8Array(ex.memory.buffer, ptr, req.length).set(req);
    const out = ex.nero_call(ptr, req.length);
    return JSON.parse(dec.decode(new Uint8Array(ex.memory.buffer, out, ex.nero_out_len())));
  } catch (e) {
    ex = new WebAssembly.Instance(mod, {}).exports; // a trap leaves the instance broken
    return { trap: String(e) };
  }
}
const coreVersion = readFileSync(fileURLToPath(new URL("../../core/Cargo.toml", import.meta.url)), "utf8").match(/^version = "(.*)"/m)[1];
const wasmVersion = wasm("version", []).ok;
if (wasmVersion !== coreVersion) {
  console.log(`FAIL ${WASM} is core ${wasmVersion}, this tree's core/ is ${coreVersion}: rebuild it (core/build.sh) or point NERO_WASM at the right one`);
  process.exit(2);
}

// serde_json (without float_roundtrip) may read a long fraction 1 ulp off; the JS
// port gets the exact JS number. To compare the logic, the port is fed the numbers
// as the wasm read them (echoed through linkedRect, which returns `start` as is).
const parsed = new Map();
let parseOff = 0, parseAll = 0;
function canon(v) {
  const nums = [];
  const walk = (x) => {
    if (typeof x === "number") {
      if (isFinite(x) && !(Number.isInteger(x) && Math.abs(x) < 2 ** 63) && !parsed.has(x)) nums.push(x);
    } else if (x && typeof x === "object") Object.values(x).forEach(walk);
  };
  walk(v);
  for (let i = 0; i < nums.length; i += 4) {
    const q = nums.slice(i, i + 4);
    while (q.length < 4) q.push(0);
    const r = wasm("linkedRect", [{ x: q[0], y: q[1], width: q[2], height: q[3] }, { x: 0, y: 0, width: 0, height: 0 }]).ok;
    [r.x, r.y, r.width, r.height].forEach((p, k) => {
      if (k < nums.length - i && !parsed.has(q[k])) {
        parsed.set(q[k], p);
        parseAll++;
        if (!Object.is(p, q[k])) parseOff++;
      }
    });
  }
  const map = (x) => {
    if (typeof x === "number") return parsed.has(x) ? parsed.get(x) : x;
    if (Array.isArray(x)) return x.map(map);
    if (x && typeof x === "object") {
      const o = {};
      for (const k of Object.keys(x)) o[k] = map(x[k]);
      return o;
    }
    return x;
  };
  return map(v);
}

function js(f, args) {
  try {
    return { ok: fns[f](...args) };
  } catch (e) {
    return { err: e.message };
  }
}

const same = (a, b) => {
  if (typeof a === "number" && typeof b === "number") return Object.is(a, b);
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return a === b;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => Object.prototype.hasOwnProperty.call(b, k) && same(a[k], b[k]));
};

// --- seeded inputs ---
let s = seed >>> 0;
const rnd = () => {
  s = (s + 0x6d2b79f5) >>> 0;
  let t = s;
  t = Math.imul(t ^ (t >>> 15), t | 1);
  t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
  return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
};
const int = (a, b) => a + Math.floor(rnd() * (b - a + 1));
const pick = (xs) => xs[int(0, xs.length - 1)];
const chance = (p) => rnd() < p;
const R = (x, y, width, height) => ({ x, y, width, height });
// a coordinate-ish number: mostly whole pixels, also halves, long fractions, odd ones
const num = (a, b) => {
  const v = a + rnd() * (b - a);
  return pick([Math.round(v), Math.round(v), Math.round(v), Math.round(v * 2) / 2, v, Math.round(v * 100) / 100, 0, -Math.round(rnd() * 50)]);
};
const size = (a, b) => (chance(0.06) ? pick([0, -num(1, 200), 0.5, 1e-9]) : num(a, b));
const randRect = (wa) => R(num(wa.x - 300, wa.x + wa.width + 100), num(wa.y - 300, wa.y + wa.height + 100), size(1, wa.width), size(1, wa.height));

const AREAS = [
  R(0, 0, 1920, 1080), R(0, 32, 2560, 1408), R(0, 0, 2560, 1440), R(-2560, 0, 2560, 1440), R(1920, -1080, 1920, 1080),
  R(0, 1440, 1080, 1920), R(3840.5, 2160, 1280.25, 720.75), R(-1280, 4000, 1280, 1024), R(0, 0, 1000, 600), R(0, 0, 1200, 600),
];
const area = () => (chance(0.1) ? R(num(-4000, 4000), num(-2000, 6000), size(200, 4000), size(200, 3000)) : pick(AREAS));

// layouts in 0..1, as the layout editor keeps them
const third = 1 / 3;
const LAYOUTS = [
  [[0, 0, 0.5, 1], [0.5, 0, 0.5, 1]],
  [[0, 0, 1, 0.5], [0, 0.5, 1, 0.5]],
  [[0, 0, third, 1], [third, 0, third, 1], [2 * third, 0, third, 1]],
  [[0, 0, 0.5, 0.5], [0.5, 0, 0.5, 0.5], [0, 0.5, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]],
  [[0, 0, 0.6, 1], [0.6, 0, 0.4, 0.5], [0.6, 0.5, 0.4, 0.5]],
  [[0, 0, 0.5, 1], [0.5, 0, 0.5, 0.5], [0.5, 0.5, 0.5, 0.5]],
  [[0, 0, 0.22, 0.5], [0, 0.5, 0.22, 0.5], [0.22, 0, 0.56, 0.5], [0.22, 0.5, 0.56, 0.5], [0.78, 0, 0.22, 0.5], [0.78, 0.5, 0.22, 0.5]],
  [[0, 0, 1, 0.25], [0, 0.25, 1, 0.5], [0, 0.75, 1, 0.25]],
  [[0, 0, 0.25, 1], [0.25, 0, 0.5, 0.5], [0.25, 0.5, 0.5, 0.5], [0.75, 0, 0.25, 1]],
  [[0, 0, third, 0.5], [third, 0, third, 0.5], [2 * third, 0, third, 0.5], [0, 0.5, third, 0.5], [third, 0.5, third, 0.5], [2 * third, 0.5, third, 0.5]],
];
// a random guillotine split of the unit square
function splitLayout(depth = 0, t = [0, 0, 1, 1]) {
  if (depth > 3 || (depth > 0 && chance(0.35))) return [t];
  const [x, y, w, h] = t;
  const f = pick([0.5, third, 0.25, 0.6, 0.22, Math.round(rnd() * 100) / 100, rnd()]);
  if (f <= 0 || f >= 1) return [t];
  const parts = chance(0.5) ? [[x, y, w * f, h], [x + w * f, y, w * (1 - f), h]] : [[x, y, w, h * f], [x, y + h * f, w, h * (1 - f)]];
  return parts.flatMap((p) => splitLayout(depth + 1, p));
}
const layout = () => (chance(0.6) ? pick(LAYOUTS) : splitLayout());
// tiles in pixels the way nero-tiling's logic.js tileRects makes them
function tilesPx(lay, wa) {
  const inner = pick([0, 0, 8, 10, 7]), outer = pick([0, 0, 8, 4]), h = inner / 2;
  const a = R(wa.x + outer, wa.y + outer, wa.width - 2 * outer, wa.height - 2 * outer);
  return lay.map(([tx, ty, tw, th]) => {
    const x = Math.round(a.x + tx * a.width), y = Math.round(a.y + ty * a.height);
    const r = Math.round(a.x + (tx + tw) * a.width), b = Math.round(a.y + (ty + th) * a.height);
    return R(x + h, y + h, r - x - inner, b - y - inner);
  });
}
// a window placed in a tile: as is, shrunk, grown into a neighbour, nudged
function windowIn(t) {
  const d = () => pick([0, 0, num(1, 40), num(1, 300), -num(1, 40)]);
  switch (int(0, 4)) {
    case 0: return Object.assign({}, t);
    case 1: return R(t.x + d(), t.y + d(), t.width - d(), t.height - d());
    case 2: return R(t.x - d(), t.y - d(), t.width + 2 * d(), t.height + 2 * d());
    case 3: return R(t.x, t.y, t.width + d(), t.height);
    default: return R(t.x, t.y + d(), t.width, t.height - d());
  }
}
const subset = (xs, p) => xs.filter(() => chance(p));
function scene() {
  const wa = area();
  const tiles = tilesPx(layout(), wa);
  const wins = subset(tiles, 0.5).map(windowIn);
  for (let i = int(0, 2); i > 0; i--) wins.push(randRect(wa));
  return { wa, tiles, wins: chance(0.08) ? [] : wins };
}
const point = (wa, tiles) => {
  if (tiles.length && chance(0.3)) {
    const t = pick(tiles); // on a tile edge or corner
    return { x: pick([t.x, t.x + t.width, t.x + t.width / 2]), y: pick([t.y, t.y + t.height, t.y + t.height / 2]) };
  }
  return { x: num(wa.x - 50, wa.x + wa.width + 50), y: num(wa.y - 50, wa.y + wa.height + 50) };
};
const SIDE_H = ["left", "right", null, undefined], SIDE_V = ["top", "bottom", null, undefined];
const anySide = () => pick(["left", "right", "top", "bottom", null, undefined]);
const gaps = () => {
  const g = () => pick([0, 0, 8, 4, 2.5, 16, num(0, 30)]);
  return { top: g(), bottom: g(), left: g(), right: g() };
};
// normalised tiles with groups, for the line-group functions
function groupTiles() {
  const lay = layout();
  const ids = [1, 2, 3, 4, 5, 6, 7.5];
  return lay.map(([x, y, width, height]) => ({ x, y, width, height, groups: chance(0.2) ? [] : subset(ids, 0.3) }));
}
function chainFor(tiles) {
  if (chance(0.75)) {
    const ch = wasm("pickChain", [tiles, rnd(), rnd(), 1000, 1000, 1e9]).ok;
    if (ch) return ch;
  }
  const idx = () => int(0, tiles.length + (chance(0.1) ? 2 : -1)); // sometimes past the end
  const seg = () => ({ prev: Array.from({ length: int(0, 2) }, idx), next: Array.from({ length: int(0, 2) }, idx), from: rnd(), to: rnd() });
  return { vertical: chance(0.5), c: pick([0.5, third, 0.22, rnd()]), from: 0, to: 1, segments: Array.from({ length: int(0, 4) }, seg) };
}

const GEN = {
  fitToFreeSpace() {
    const { wa, tiles, wins } = scene();
    const tile = tiles.length && chance(0.9) ? pick(tiles) : randRect(wa);
    const vacant = subset(tiles.filter((t) => t !== tile), 0.5);
    return [tile, wins, wa, pick([vacant, vacant, [], undefined])];
  },
  freeTiles() {
    const { wa, tiles, wins } = scene();
    return [chance(0.05) ? [] : tiles, chance(0.3) ? wins.concat(subset(tiles, 0.5).map(windowIn)) : wins.concat(randRect(wa))];
  },
  growIntoFreeSpace() {
    const { wa, tiles, wins } = scene();
    const r = wins.length && chance(0.7) ? pick(wins) : randRect(wa);
    return [r, chance(0.3) ? wins : wins.filter((w) => w !== r), wa, pick([undefined, 10, 10, 0, 1, 2.5, -5, null, 40])];
  },
  fluidShape() {
    const { wa, tiles, wins } = scene();
    return [tiles, wins, wa, point(wa, tiles), pick([undefined, 0.33, 0.33, 0, 1, 0.5, null])];
  },
  pickChain() {
    const t = groupTiles();
    return [t, num(-0.2, 1.2) * pick([1, 0.001]) + pick([0, rnd()]), pick([rnd(), 0.5, third, -0.1, 1.1]), pick([2560, 1920, 1000, 0, 1e6]), pick([1440, 1080, 1000, 0.5]), pick([2, 10, 20, 40, 60, 0, -1, 1e9])];
  },
  isAttached() {
    const t = groupTiles();
    const ch = chainFor(t);
    if (chance(0.5)) {
      // joined in the wasm first, so attached chains come up too
      const r = wasm("toggleChain", [t, ch]).ok;
      if (r) r.groups.forEach((g, i) => (t[i].groups = g));
    }
    return [t, ch];
  },
  toggleChain() {
    const t = groupTiles();
    const ch = chainFor(t);
    if (chance(0.4)) {
      // toggle once in the wasm first, so joined lines get tested too
      const r = wasm("toggleChain", [t, ch]).ok;
      if (r) r.groups.forEach((g, i) => (t[i].groups = g));
    }
    return [t, ch];
  },
  linkedRect() {
    const wa = area();
    const d = () => pick([0, num(-300, 300), num(-20, 20)]);
    const min = pick([undefined, null, { width: 0, height: 0 }, { width: num(0, 600), height: num(0, 600) }]);
    return [randRect(wa), R(d(), d(), d(), d()), anySide(), anySide(), anySide(), anySide(), min];
  },
  fitToWorkArea() {
    const wa = area();
    return [chance(0.2) ? R(num(-5000, 5000), num(-5000, 5000), size(1, 6000), size(1, 6000)) : randRect(wa), wa];
  },
  linkedFind() {
    const { wa, tiles } = scene();
    const wins = tiles.map((t) => (chance(0.6) ? t : windowIn(t)));
    if (chance(0.3)) wins.push(randRect(wa));
    const i = int(0, Math.max(0, wins.length - 1));
    const drag = wins[i] || randRect(wa);
    return [drag, pick(SIDE_V), pick(SIDE_H), wins.filter((_, k) => k !== i), gaps()];
  },
  linkedSettle() {
    // as nero-tiling does it: the linked windows from linkedFind, moved by
    // linkedRect, and then stuck, followed, half followed or closed
    const { wa, tiles } = scene();
    const i = int(0, Math.max(0, tiles.length - 1));
    const dragStart = tiles[i] || randRect(wa);
    const others = tiles.filter((_, k) => k !== i).map((t) => (chance(0.7) ? t : windowIn(t)));
    const dragH = pick(SIDE_H), dragV = pick(SIDE_V), g = gaps();
    const grow = pick([0, num(-200, 200), 100, 50]);
    const delta = R(dragH === "left" ? -grow : 0, dragV === "top" ? -grow : 0, dragH ? grow : 0, dragV ? grow : 0);
    const dragActual = R(dragStart.x + delta.x, dragStart.y + delta.y, dragStart.width + delta.width, dragStart.height + delta.height);
    const linked = chance(0.85) ? wasm("linkedFind", [dragStart, dragV, dragH, others, g]).ok || [] : [];
    const entries = linked.map((l) => {
      const start = others[l.i];
      const want = wasm("linkedRect", [start, delta, l.h, l.v, dragH, dragV]).ok;
      const half = R(Math.round((start.x + want.x) / 2), Math.round((start.y + want.y) / 2), Math.round((start.width + want.width) / 2), Math.round((start.height + want.height) / 2));
      const e = { start, actual: pick([start, want, half, windowIn(start)]), h: l.h, v: l.v };
      if (chance(0.15)) e.gone = chance(0.5);
      return e;
    });
    for (let k = int(0, 2); k > 0; k--) entries.push({ start: randRect(wa), actual: randRect(wa), h: pick(SIDE_H), v: pick(SIDE_V) });
    return [dragStart, dragActual, dragH, dragV, entries, g];
  },
};

// sometimes one value anywhere in the arguments becomes something the ABI must
// reject (or take as null): the error messages must match too
const ODD = [null, undefined, NaN, Infinity, -Infinity, "x", 'q"\\\n\t\0', true, [], {}, 1.5, -1, 0, 7, 1e21, 2 ** 64, -(2 ** 63), 1.5e-7, 123456.789,
  [1, 2, 3, 4], [1, 2], [1, 2, 3, 4, 5], { left: null }, { left: 1 }, { up: null }, { left: null, right: null }, "up", "left", "top", -0, 5000000000];
function mutate(args) {
  const slots = [];
  const walk = (o) => {
    for (const k of Object.keys(o)) {
      slots.push([o, k]);
      if (o[k] && typeof o[k] === "object") walk(o[k]);
    }
  };
  walk(args);
  if (!slots.length) return args;
  const [o, k] = pick(slots);
  if (!Array.isArray(o) && chance(0.2)) delete o[k];
  else o[k] = pick(ODD);
  if (chance(0.1)) args.length = int(0, args.length);
  return args;
}

// --- run ---
const counts = {};
const firstFail = [];
for (const f of Object.keys(fns)) {
  counts[f] = { pass: 0, fail: 0, err: 0 };
  for (let n = 0; n < N; n++) {
    let args = GEN[f]();
    if (chance(0.08)) args = mutate(JSON.parse(JSON.stringify(args, (k, v) => (v === undefined ? null : v))));
    const want = wasm(f, args), got = js(f, canon(args));
    if (same(want, got)) {
      counts[f].pass++;
      if ("err" in want) counts[f].err++;
    } else {
      counts[f].fail++;
      if (firstFail.length < 5) firstFail.push({ f, args: JSON.stringify(args), wasm: JSON.stringify(want), js: JSON.stringify(got) });
    }
  }
}

// hypot: pickChain on one vertical line, maxPx right at the distance: the wasm
// must find the line at maxPx = d and not at the next number below d
const bits = new DataView(new ArrayBuffer(8));
const below = (d) => {
  bits.setFloat64(0, d);
  let hi = bits.getUint32(0), lo = bits.getUint32(4);
  if (lo === 0) hi--;
  bits.setUint32(0, hi);
  bits.setUint32(4, (lo - 1) >>> 0);
  return bits.getFloat64(0);
};
const two = [{ x: 0, y: 0, width: 0.5, height: 1, groups: [] }, { x: 0.5, y: 0, width: 0.5, height: 1, groups: [] }];
let hyPass = 0, hyFail = 0, hySkip = 0, hyAll = 0, mathHypotOff = 0;
function probe(raw) {
  hyAll++;
  const [nx, ny, w, h] = canon(raw); // the numbers as the wasm reads them
  const a = Math.abs(nx - 0.5) * w, b = (ny - 1) * h, d = hypot(a, b);
  if (Math.hypot(a, b) !== d) mathHypotOff++;
  const [dd, bb] = canon([d, below(d)]);
  if (d === 0 || dd !== d || bb !== below(d)) return hySkip++; // serde_json cannot be sent this maxPx exactly
  const at = wasm("pickChain", [two, ...raw, d]).ok, under = wasm("pickChain", [two, ...raw, below(d)]).ok;
  if (at !== null && under === null) return hyPass++;
  hyFail++;
  if (firstFail.length < 5) firstFail.push({ f: "hypot", args: JSON.stringify([nx, ny, w, h]), wasm: `found at d: ${at !== null}, below d: ${under !== null}`, js: String(d) });
}
for (let n = 0; n < 3000; n++) {
  const scale = () => Math.pow(10, int(-300, 300) * (chance(0.7) ? 0.01 : 1));
  probe([0.5 + (rnd() - 0.5) * pick([1, 1e-3, 1e-12]), 1 + rnd() * pick([1, 1e-3, 1e5]), rnd() * scale(), rnd() * scale()]);
}
// exact ties: whole sides whose hypotenuse is an odd 54-bit number, halfway between two doubles
for (let n = 0; n < 300; ) {
  const m = BigInt(2 ** 26 + int(0, 2 ** 25)), k = BigInt(int(1, 2 ** 26));
  const a = m * m - k * k, b = 2n * m * k, c = m * m + k * k;
  if (a > 0n && a < 2n ** 53n && b < 2n ** 53n && c > 2n ** 53n && c < 2n ** 54n && c % 2n === 1n) {
    probe([1, 2, 2 * Number(a), Number(b)]);
    n++;
  }
}

for (const [f, c] of Object.entries(counts)) console.log(`${f.padEnd(18)} ${c.pass}/${N} pass (${c.err} of them errors)${c.fail ? `  ${c.fail} FAIL` : ""}`);
console.log(`${"hypot (pickChain)".padEnd(18)} ${hyPass}/${hyAll - hySkip} pass, 300 exact ties among them (${hySkip} skipped: maxPx not sendable exactly; Math.hypot would differ in ${mathHypotOff})`);
console.log(`serde_json read ${parseOff} of ${parseAll} fractional input numbers 1 ulp off JS (fed to the port as the wasm read them)`);
for (const x of firstFail) console.log(`\nFIRST FAIL ${x.f}\n  args: ${x.args}\n  wasm: ${x.wasm}\n  js:   ${x.js}`);
const fails = Object.values(counts).reduce((a, c) => a + c.fail, 0) + hyFail;
const total = Object.values(counts).reduce((a, c) => a + c.pass + c.fail, 0) + hyPass + hyFail;
console.log(fails ? `FAIL ${fails} of ${total} cases differ (core ${wasmVersion})` : `OK ${total} cases, ${Object.keys(counts).length} functions + hypot, same as core ${wasmVersion}`);
process.exit(fails ? 1 : 0);
