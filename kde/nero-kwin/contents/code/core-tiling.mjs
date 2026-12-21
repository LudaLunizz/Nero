// Port of core/src/{lib,fit,free_space,line_groups,resize,abi}.rs (the tiling maths) to plain JS for KWin; keep it in step with the Rust.
//
// KWin's JS engine (Qt V4) has no WebAssembly, so these are the Rust functions
// again, rule for rule, checked against the wasm by kde/tests/core-tiling-diff.mjs.
// `fns` takes the same positional arguments as the ABI (core/src/abi.rs) and
// returns what the ABI returns in `ok`; where the ABI answers `err`, it throws an
// Error with the same message. The arguments are read the way serde_json reads
// JSON.stringify of them (NaN = null, -0 = 0, missing fields, the same errors), so
// a caller sees no difference from GNOME's nero.js.
//
// Numbers follow the wasm build to the bit: min/max like Rust's f64::min/max there
// (NaN gives the other one, equal gives the second), hypot correctly rounded like
// its libm, sorts stable (V4's Array.prototype.sort is not), non-finite results null.

// --- lib.rs ------------------------------------------------------------------

const rect = (x, y, width, height) => ({ x, y, width, height });
const right = (r) => r.x + r.width;
const bottom = (r) => r.y + r.height;
const center = (r) => ({ x: r.x + r.width / 2, y: r.y + r.height / 2 });
/** Half-open: the left/top edge is inside, the right/bottom edge is not. */
const contains = (r, p) => p.x >= r.x && p.x < r.x + r.width && p.y >= r.y && p.y < r.y + r.height;
const fromEdges = (l, t, r, b) => rect(l, t, r - l, b - t);

// Rust's f64::min / f64::max as built to wasm: NaN gives the other one, equal
// values (+0 / -0) give the second.
const fmin = (a, b) => (b !== b || a < b ? a : b);
const fmax = (a, b) => (b !== b || a > b ? a : b);
/** JavaScript's `Math.min` / `Math.max` over a list: NaN wins, like in JS. */
const jsMin = (a, b) => (a !== a || b !== b ? NaN : fmin(a, b));
const jsMax = (a, b) => (a !== a || b !== b ? NaN : fmax(a, b));

/** Overlap as [width, height], or null when the rects do not overlap. */
function overlapSize(a, b) {
  const w = fmin(right(a), right(b)) - fmax(a.x, b.x);
  const h = fmin(bottom(a), bottom(b)) - fmax(a.y, b.y);
  return w > 0 && h > 0 ? [w, h] : null;
}

// Rust's f64::hypot in the wasm build is correctly rounded (checked by the diff
// test); Math.hypot and musl's hypot are not always, so: sqrt(x² + y²) rounded
// once, decided with exact sums of doubles.
const bits = new DataView(new ArrayBuffer(8));
const expOf = (x) => (bits.setFloat64(0, x), bits.getUint32(0) >>> 20);
// the next double up / down from a positive finite x
function step(x, d) {
  bits.setFloat64(0, x);
  const hi = bits.getUint32(0), lo = bits.getUint32(4);
  const nlo = (lo + d) >>> 0;
  bits.setUint32(0, d > 0 ? (nlo === 0 ? hi + 1 : hi) : lo === 0 ? hi - 1 : hi);
  bits.setUint32(4, nlo);
  return bits.getFloat64(0);
}
// a * b = p + e exactly (Dekker; |a|, |b| small here)
function twoProd(a, b) {
  const p = a * b;
  const ca = 134217729 * a, ah = ca - (ca - a), al = a - ah;
  const cb = 134217729 * b, bh = cb - (cb - b), bl = b - bh;
  return [p, ah * bh - p + ah * bl + al * bh + al * bl];
}
// the sign of the exact sum of these doubles (Shewchuk's grow-expansion)
function signOfSum(terms) {
  let e = [];
  for (const b of terms) {
    const out = [];
    let q = b;
    for (const c of e) {
      const s = q + c, bb = s - q, err = q - (s - bb) + (c - bb);
      if (err !== 0) out.push(err);
      q = s;
    }
    if (q !== 0) out.push(q);
    e = out;
  }
  return e.length ? Math.sign(e[e.length - 1]) : 0;
}
// shortcut: a result in the subnormal range (inputs below ~1e-300) is rounded twice; pixel maths never gets there.
export function hypot(x, y) {
  x = Math.abs(x);
  y = Math.abs(y);
  if (x === Infinity || y === Infinity) return Infinity;
  if (x !== x || y !== y) return NaN;
  if (x < y) [x, y] = [y, x];
  if (y === 0) return x;
  if (x < 1e-290) return hypot(x * Math.pow(2, 600), y * Math.pow(2, 600)) * Math.pow(2, -600);
  const ex = expOf(x);
  if (ex - expOf(y) > 30) return x; // y² is far below half an ulp of x²
  const e = ex - 1023, X = x * Math.pow(2, -e), Y = y * Math.pow(2, -e); // X in [1, 2), exact
  const [p1, e1] = twoProd(X, X), [p2, e2] = twoProd(Y, Y);
  let r = Math.sqrt(p1 + p2);
  // move r to the nearest double of sqrt(S), S = X² + Y²: compare S with the
  // square of the midpoint to each neighbour; an exact tie goes to the even one
  const even = (v) => (bits.setFloat64(0, v), (bits.getUint32(4) & 1) === 0);
  for (;;) {
    const [q1, q2] = twoProd(r, r);
    const up = step(r, 1), u = up - r;
    const dUp = signOfSum([e2, e1, -q2, -(u * u) / 4, -r * u, p2, p1, -q1]); // S - (r + u/2)²
    if (dUp > 0 || (dUp === 0 && even(up))) {
      r = up;
      continue;
    }
    const down = step(r, -1), w = r - down;
    const dDown = signOfSum([e2, e1, -q2, -(w * w) / 4, r * w, p2, p1, -q1]); // S - (r - w/2)²
    if (dDown < 0 || (dDown === 0 && even(down))) {
      r = down;
      continue;
    }
    return r * Math.pow(2, e);
  }
}

// --- fit.rs: keep-onscreen ---------------------------------------------------

/** The frame shrunk to fit the work area, then moved fully inside it. */
function fitToWorkArea(frame, workArea) {
  const width = jsMin(frame.width, workArea.width);
  const height = jsMin(frame.height, workArea.height);
  const x = jsMin(jsMax(frame.x, workArea.x), workArea.x + workArea.width - width);
  const y = jsMin(jsMax(frame.y, workArea.y), workArea.y + workArea.height - height);
  return rect(x, y, width, height);
}

// --- free_space.rs: free space between windows, fill free space, fluid drag shape

const MIN_KEEP = 0.33;

/** A tile is taken when a window covers its center or most of its area. */
export function isTileVacant(tile, occupied) {
  const c = center(tile);
  return !occupied.some((o) => {
    if (contains(o, c)) return true;
    const s = overlapSize(tile, o);
    return s !== null && s[0] * s[1] > (tile.width * tile.height) / 2;
  });
}

/** tile: the layout tile in pixels; occupied: frame rects of the other tiled
 * windows on this monitor; vacantTiles: the other empty tiles, which the window
 * must not grow into. */
function fitToFreeSpace(tile, all, vacantTiles) {
  // A window covering most of the tile is the one being replaced (or sits
  // underneath): it is not an edge to snap against.
  const half = (tile.width * tile.height) / 2;
  const occupied = [], covering = [];
  for (const o of all) {
    const s = overlapSize(tile, o);
    (s !== null && s[0] * s[1] > half ? covering : occupied).push(o);
  }
  let left = tile.x, top = tile.y, rgt = right(tile), bot = bottom(tile);

  // Shrink away from windows that grew into the tile.
  for (const o of occupied) {
    const s = overlapSize(fromEdges(left, top, rgt, bot), o);
    if (s === null) continue;
    const [ow, oh] = s;
    const oc = center(o);
    const rcx = (left + rgt) / 2, rcy = (top + bot) / 2;
    if (oh <= ow) {
      if (oc.y < rcy) top = jsMax(top, bottom(o));
      else bot = jsMin(bot, o.y);
    } else if (oc.x < rcx) left = jsMax(left, right(o));
    else rgt = jsMin(rgt, o.x);
  }
  if (rgt - left < tile.width * MIN_KEEP || bot - top < tile.height * MIN_KEEP) return tile;

  // Grow into gaps left by windows that shrank, up to the next window, but
  // never across another empty tile and never past the tile to a bare edge.
  const blocked = (s) =>
    s.width > 0 &&
    s.height > 0 &&
    (vacantTiles.some((v) => contains(s, center(v))) || covering.some((o) => overlapSize(s, o) !== null));
  const spansX = (o, l, r) => o.x < r && right(o) > l;
  const spansY = (o, t, b) => o.y < b && bottom(o) > t;
  let e = null;
  for (const o of occupied) if (spansX(o, left, rgt) && bottom(o) <= top) e = jsMax(e ?? -Infinity, bottom(o));
  if (e !== null && !blocked(rect(left, e, rgt - left, top - e))) top = e;
  e = null;
  for (const o of occupied) if (spansX(o, left, rgt) && o.y >= bot) e = jsMin(e ?? Infinity, o.y);
  if (e !== null && !blocked(rect(left, bot, rgt - left, e - bot))) bot = e;
  e = null;
  for (const o of occupied) if (spansY(o, top, bot) && right(o) <= left) e = jsMax(e ?? -Infinity, right(o));
  if (e !== null && !blocked(rect(e, top, left - e, bot - top))) left = e;
  e = null;
  for (const o of occupied) if (spansY(o, top, bot) && o.x >= rgt) e = jsMin(e ?? Infinity, o.x);
  if (e !== null && !blocked(rect(rgt, top, e - rgt, bot - top))) rgt = e;
  return fromEdges(left, top, rgt, bot);
}

/** Each window belongs to the tile it matches best (intersection over union);
 * tiles that belong to no window are free. Returns the indexes of the free tiles. */
function freeTiles(tiles, rects) {
  const taken = tiles.map(() => false);
  for (const r of rects) {
    let best = null, bestScore = 0;
    tiles.forEach((t, i) => {
      const s = overlapSize(t, r);
      if (s === null) return;
      const inter = s[0] * s[1];
      const score = inter / (t.width * t.height + r.width * r.height - inter);
      if (score > bestScore) {
        bestScore = score;
        best = i;
      }
    });
    if (best !== null) taken[best] = true;
  }
  return tiles.map((_, i) => i).filter((i) => !taken[i]);
}

/** Window menu "Fill free space": grow left/right, then up/down, until another
 * window or the screen edge. Windows it already overlaps do not stop it. tol:
 * touching edges count as touching, not overlapping. */
function growIntoFreeSpace(r0, others, area, tol) {
  const al = area.x, at = area.y, ar = right(area), ab = bottom(area);
  let l = jsMax(al, r0.x), t = jsMax(at, r0.y), r = jsMin(ar, right(r0)), b = jsMin(ab, bottom(r0));
  const blockers = others.filter((o) => {
    const s = overlapSize(o, r0);
    return s === null || s[0] <= tol || s[1] <= tol;
  });
  const side = blockers.filter((o) => o.y < b - tol && bottom(o) > t + tol);
  const l0 = l, rr0 = r;
  l = side.filter((o) => right(o) <= l0 + tol).map((o) => right(o)).reduce((m, v) => jsMax(m, v), al);
  r = side.filter((o) => o.x >= rr0 - tol).map((o) => o.x).reduce((m, v) => jsMin(m, v), ar);
  const ends = blockers.filter((o) => o.x < r - tol && right(o) > l + tol);
  const t0 = t, b0 = b;
  t = ends.filter((o) => bottom(o) <= t0 + tol).map((o) => bottom(o)).reduce((m, v) => jsMax(m, v), at);
  b = ends.filter((o) => o.y >= b0 - tol).map((o) => o.y).reduce((m, v) => jsMin(m, v), ab);
  return fromEdges(l, t, r, b);
}

// Fluid drag shape (2026-10-28): while dragging, the preview takes the shape of
// the open space under the pointer instead of the fixed tile. When the open space
// holds two or more tiles, the shape is the tile under the pointer, stretched out
// to the edge of the open space on the sides where no other tile of it lies.

/** Largest empty rectangle around point p: grow sideways then up/down, and
 * up/down then sideways; keep the bigger one. */
export function openSpaceAt(p, obstacles, area) {
  const al = area.x, at = area.y, ar = right(area), ab = bottom(area);
  const sideways = (bx) => {
    for (const o of obstacles) {
      if (!(o.y < bx.b && bottom(o) > bx.t)) continue;
      if (right(o) <= p.x) bx.l = jsMax(bx.l, right(o));
      // an edge exactly at the pointer bounds the space too
      if (o.x >= p.x) bx.r = jsMin(bx.r, o.x);
    }
  };
  const upDown = (bx) => {
    for (const o of obstacles) {
      if (!(o.x < bx.r && right(o) > bx.l)) continue;
      if (bottom(o) <= p.y) bx.t = jsMax(bx.t, bottom(o));
      if (o.y >= p.y) bx.b = jsMin(bx.b, o.y);
    }
  };
  // the first pass only looks at the pointer's row (or column)
  const grow = (horizontalFirst) => {
    const bx = { l: al, t: at, r: ar, b: ab };
    if (horizontalFirst) {
      bx.t = bx.b = p.y;
      sideways(bx);
      bx.t = at;
      bx.b = ab;
      upDown(bx);
    } else {
      bx.l = bx.r = p.x;
      upDown(bx);
      bx.l = al;
      bx.r = ar;
      sideways(bx);
    }
    return fromEdges(bx.l, bx.t, bx.r, bx.b);
  };
  const a = grow(true), c = grow(false);
  return a.width * a.height >= c.width * c.height ? a : c;
}

function intersect(a, b) {
  const l = jsMax(a.x, b.x), t = jsMax(a.y, b.y);
  const r = jsMin(right(a), right(b)), bt = jsMin(bottom(a), bottom(b));
  return r > l && bt > t ? fromEdges(l, t, r, bt) : null;
}

/** tiles: layout tiles in pixels; obstacles: the other visible windows. null
 * when the pointer is over a window or the open space is too small: then the
 * plain tile under the pointer is used. */
function fluidShape(tiles, obstacles, area, p, minSize) {
  if (obstacles.some((o) => contains(o, p))) return null;
  const free = openSpaceAt(p, obstacles, area);
  // free tiles that reach into the open space; a tile mostly covered by a window is not free
  const inside = tiles.filter((t) => {
    const i = intersect(t, free);
    return i !== null && i.width > 2 && i.height > 2 && isTileVacant(t, obstacles);
  });
  // a shape much smaller than the tile under the pointer is no use, however it came about
  const under = tiles.find((t) => contains(t, p));
  const fits = (s) => (under && (s.width < under.width * minSize || s.height < under.height * minSize) ? null : s);
  if (inside.length <= 1) return fits(free);
  let home = inside.findIndex((t) => contains(t, p));
  if (home < 0) {
    let best = Infinity;
    inside.forEach((t, k) => {
      const c = center(t);
      const dx = c.x - p.x, dy = c.y - p.y;
      const d = dx * dx + dy * dy; // Rust powi(2): the same x * x
      if (d < best) {
        best = d;
        home = k;
      }
    });
    if (home < 0) return null;
  }
  const s = intersect(inside[home], free);
  if (s === null) return null;
  let l = s.x, t = s.y, r = right(s), b = bottom(s);
  // by position, not by value: two equal tiles are still two tiles
  const others = inside.filter((_, k) => k !== home);
  const tol = 2;
  const rows = (o, t, b) => o.y < b - tol && bottom(o) > t + tol;
  const cols = (o, l, r) => o.x < r - tol && right(o) > l + tol;
  if (!others.some((o) => rows(o, t, b) && right(o) <= l + tol)) l = free.x;
  if (!others.some((o) => rows(o, t, b) && o.x >= r - tol)) r = right(free);
  if (!others.some((o) => cols(o, l, r) && bottom(o) <= t + tol)) t = free.y;
  if (!others.some((o) => cols(o, l, r) && o.y >= b - tol)) b = bottom(free);
  // Follow the windows already placed (2026-11-28): the windows that border the
  // open space above or below set its columns. Rows stay from the layout.
  // Portrait screens never split into columns.
  if (area.height > area.width) {
    l = free.x;
    r = right(free);
  } else {
    const f = followColumns(free, obstacles, p.x, tol);
    if (f !== null) [l, r] = f;
  }
  return fits(fromEdges(l, t, r, b));
}

/** The open space's span around x, cut at the side edges of the windows that
 * touch its top or bottom. null when no window touches it there. */
function followColumns(free, obstacles, x, tol) {
  const lo = free.x, hi = right(free);
  let l = lo, r = hi, any = false;
  for (const o of obstacles) {
    const touches = Math.abs(bottom(o) - free.y) <= tol || Math.abs(o.y - bottom(free)) <= tol;
    if (!touches || o.x >= hi - tol || right(o) <= lo + tol) continue;
    any = true;
    for (const e of [o.x, right(o)]) {
      if (e > lo + tol && e < hi - tol) {
        if (e <= x) l = jsMax(l, e);
        else r = jsMin(r, e);
      }
    }
  }
  return any ? [l, r] : null;
}

// --- line_groups.rs: line groups for the layout editor ------------------------
// A "line" is one tile edge shared by tiles on both sides; tiles sharing a group
// id belong to one slider. Tiles are referred to by index, like the Rust.

const EPS = 0.002;
const near = (a, b) => Math.abs(a - b) < EPS;

/** Tiles on both sides of the line at coordinate c, pieces = connected parts.
 * vertical -> line x=c (tiles left/right of it); else line y=c. */
function segmentsAt(tiles, vertical, c) {
  const pos = (t) => (vertical ? t.x : t.y);
  const len = (t) => (vertical ? t.width : t.height);
  const apos = (t) => (vertical ? t.y : t.x);
  const alen = (t) => (vertical ? t.height : t.width);
  const all = tiles.map((_, i) => i);
  const prev = all.filter((i) => near(pos(tiles[i]) + len(tiles[i]), c));
  const next = all.filter((i) => near(pos(tiles[i]), c));

  // union-find with path halving
  const parent = tiles.map(() => null);
  const find = (t) => {
    while (parent[t] !== t) {
      parent[t] = parent[parent[t]];
      t = parent[t];
    }
    return t;
  };
  const touched = []; // insertion order
  for (const p of prev) {
    for (const n of next) {
      const tp = tiles[p], tn = tiles[n];
      const overlap = jsMin(apos(tp) + alen(tp), apos(tn) + alen(tn)) - jsMax(apos(tp), apos(tn));
      if (overlap <= EPS) continue;
      for (const t of [p, n]) if (parent[t] === null) parent[t] = t;
      const rp = find(p), rn = find(n);
      parent[rp] = rn;
      for (const t of [p, n]) if (!touched.includes(t)) touched.push(t);
    }
  }
  const comps = []; // [root, members], insertion order
  for (const t of touched) {
    const r = find(t);
    const comp = comps.find((k) => k[0] === r);
    if (comp) comp[1].push(t);
    else comps.push([r, [t]]);
  }
  return comps.map(([, members]) => ({
    prev: members.filter((t) => prev.includes(t)),
    next: members.filter((t) => next.includes(t)),
    from: members.map((t) => apos(tiles[t])).reduce((m, v) => jsMin(m, v), Infinity),
    to: members.map((t) => apos(tiles[t]) + alen(tiles[t])).reduce((m, v) => jsMax(m, v), -Infinity),
  }));
}

/** Every internal straight line as chains of touching pieces. */
export function findChains(tiles) {
  const out = [];
  for (const vertical of [true, false]) {
    const coords = [];
    for (const t of tiles) {
      const c = vertical ? t.x + t.width : t.y + t.height;
      if (c > EPS && c < 1 - EPS && !coords.some((k) => near(k, c))) coords.push(c);
    }
    for (const c of coords) {
      const segs = segmentsAt(tiles, vertical, c);
      // stable insertion sort by `from`, like Rust's sort_by (V4's sort is not stable)
      for (let i = 1; i < segs.length; i++) {
        const s = segs[i];
        let j = i;
        for (; j > 0 && s.from < segs[j - 1].from; j--) segs[j] = segs[j - 1];
        segs[j] = s;
      }
      let current = null; // index into out
      for (const s of segs) {
        if (current !== null && s.from <= out[current].to + EPS) {
          out[current].to = jsMax(out[current].to, s.to);
          out[current].segments.push(s);
        } else {
          out.push({ vertical, c, from: s.from, to: s.to, segments: [s] });
          current = out.length - 1;
        }
      }
    }
  }
  return out;
}

/** Chain nearest to a pointer (normalised 0..1 coords) within maxPx pixels. */
function pickChain(tiles, nx, ny, width, height, maxPx) {
  let best = null, bestD = maxPx;
  for (const ch of findChains(tiles)) {
    const gap = (v) => (v < ch.from ? ch.from - v : v > ch.to ? v - ch.to : 0);
    const d = ch.vertical
      ? hypot(Math.abs(nx - ch.c) * width, gap(ny) * height)
      : hypot(gap(nx) * width, Math.abs(ny - ch.c) * height);
    if (d <= bestD) {
      bestD = d;
      best = ch;
    }
  }
  return best;
}

/** Group ids that run along this segment: shared by a tile on each side, and
 * every tile of the group has an edge on the chain's line. */
function segmentIds(tiles, seg, chain) {
  const onLine = (t) => {
    const pos = chain.vertical ? t.x : t.y, len = chain.vertical ? t.width : t.height;
    return near(pos, chain.c) || near(pos + len, chain.c);
  };
  const ids = [];
  for (const p of seg.prev)
    for (const n of seg.next)
      for (const g of tiles[p].groups)
        if (tiles[n].groups.includes(g) && !ids.includes(g) && tiles.filter((t) => t.groups.includes(g)).every(onLine)) ids.push(g);
  return ids;
}

function chainTiles(chain) {
  const set = [];
  for (const s of chain.segments) for (const t of s.prev.concat(s.next)) if (!set.includes(t)) set.push(t);
  return set;
}

function freshId(tiles) {
  let m = 0;
  for (const t of tiles) for (const g of t.groups) m = jsMax(m, g);
  return m + 1;
}

/** "attached" when one group id runs through every piece of a multi-piece chain. */
function isAttached(tiles, chain) {
  if (chain.segments.length < 2) return false;
  const all = chain.segments.map((s) => segmentIds(tiles, s, chain));
  return all[0].some((g) => all.every((s) => s.includes(g)));
}

/** Toggle the chain: attached -> one group per piece; else -> one group for all.
 * Changes the tiles' groups. Returns "separated" | "attached" | "single". */
function toggleChain(tiles, chain0) {
  // a piece needs a tile on each side of the line; one-sided or empty pieces
  // (only possible from a hand-built chain) join nothing
  const chain = Object.assign({}, chain0, { segments: chain0.segments.filter((s) => s.prev.length && s.next.length) });
  if (!chain.segments.length) return "single";
  const members = chainTiles(chain);
  const old = [];
  for (const s of chain.segments) for (const g of segmentIds(tiles, s, chain)) if (!old.includes(g)) old.push(g);
  const strip = () => {
    for (const t of members) tiles[t].groups = tiles[t].groups.filter((g) => !old.includes(g));
  };
  if (isAttached(tiles, chain)) {
    strip();
    let id = freshId(tiles);
    for (const s of chain.segments) {
      for (const t of s.prev.concat(s.next)) tiles[t].groups.push(id);
      id += 1;
    }
    return "separated";
  }
  if (chain.segments.length === 1 && old.length === 1) return "single";
  strip();
  const id = freshId(tiles);
  for (const t of members) tiles[t].groups.push(id);
  return "attached";
}

// --- resize.rs: Ctrl-linked resize ---------------------------------------------
// Sides are "left" | "right" | "top" | "bottom", null = none.

const OPPOSITE = { left: "right", right: "left", top: "bottom", bottom: "top" };

/** How far from a window's `side` edge a neighbour may sit and still be linked:
 * the gap on that side plus four times the right gap (a gap of 0 counts as 2). */
export function reach(gaps, side) {
  const g = (v) => (v === 0 ? 2 : v);
  return g(gaps[side]) + g(gaps.right) * 4;
}

/** Does o touch w's `side` edge? A gap up to `reach` px counts, and so does a
 * small overlap (up to a quarter of the smaller window). A corner touch is not
 * a shared edge. */
export function isAdjacent(w, o, side, reach) {
  const horiz = side === "left" || side === "right";
  const [p, len, op, olen] = horiz ? [w.x, w.width, o.x, o.width] : [w.y, w.height, o.y, o.height];
  const shared = horiz ? jsMin(bottom(w), bottom(o)) - jsMax(w.y, o.y) : jsMin(right(w), right(o)) - jsMax(w.x, o.x);
  if (shared < 8) return false;
  const maxOverlap = jsMin(len, olen) / 4;
  if (side === "right" || side === "bottom") {
    const edge = p + len;
    return op <= edge + reach && op >= edge - maxOverlap && op + olen > edge;
  }
  const oEnd = op + olen;
  return oEnd >= p - reach && oEnd <= p + maxOverlap && op < p;
}

/** Is o beside w with its `side` edge on the same line (within tol px)? */
export function isCollinear(w, o, side, reach) {
  const tol = jsMax(reach, 16);
  const diff =
    side === "top" ? o.y - w.y : side === "left" ? o.x - w.x : side === "bottom" ? bottom(o) - bottom(w) : right(o) - right(w);
  if (Math.abs(diff) > tol) return false;
  const [a, b] = side === "top" || side === "bottom" ? ["left", "right"] : ["top", "bottom"];
  return isAdjacent(w, o, a, reach) || isAdjacent(w, o, b, reach);
}

/** Where a linked window goes while the dragged window's edge moves. Only the
 * moving edge moves; the far edge stays, also when the window cannot get
 * smaller than `min`. */
function linkedRect(start, delta, h, v, dragH, dragV, min) {
  // how far the held edge moved
  const mh = dragH === "left" ? delta.x : dragH === "right" ? delta.width : 0;
  const mv = dragV === "top" ? delta.y : dragV === "bottom" ? delta.height : 0;
  const r = rect(start.x, start.y, start.width, start.height);
  if (h === "left") {
    r.width = jsMax(jsMax(start.width - mh, min.width), 0);
    r.x = right(start) - r.width;
  } else if (h === "right") r.width = jsMax(jsMax(start.width + mh, min.width), 0);
  if (v === "top") {
    r.height = jsMax(jsMax(start.height - mv, min.height), 0);
    r.y = bottom(start) - r.height;
  } else if (v === "bottom") r.height = jsMax(jsMax(start.height + mv, min.height), 0);
  return r;
}

/** After a Ctrl-resize: a window whose `side` edge moved (start -> now) may not
 * end up further into its neighbours than it was at grab start. partners:
 * [rect at grab start, rect now]; only those that touched that edge count. */
export function clampEdge(start, now, side, partners, reach) {
  const r = rect(now.x, now.y, now.width, now.height);
  for (const [pStart, pNow] of partners) {
    if (!isAdjacent(start, pStart, side, reach)) continue;
    // the signed offset at grab start: an overlap stays, and so does a gap
    if (side === "right") {
      const limit = pNow.x + (right(start) - pStart.x);
      if (right(r) > limit && limit > r.x) r.width = limit - r.x;
    } else if (side === "left") {
      const limit = right(pNow) - (right(pStart) - start.x);
      if (r.x < limit && limit < right(r)) {
        r.width = right(r) - limit;
        r.x = limit;
      }
    } else if (side === "bottom") {
      const limit = pNow.y + (bottom(start) - pStart.y);
      if (bottom(r) > limit && limit > r.y) r.height = limit - r.y;
    } else {
      const limit = bottom(pNow) - (bottom(pStart) - start.y);
      if (r.y < limit && limit < bottom(r)) {
        r.height = bottom(r) - limit;
        r.y = limit;
      }
    }
  }
  return r;
}

/** The windows reached from `rect` over its `side` edge: touching it, beside it
 * on the same line, and whatever follows on from those. [[index, side], ...] */
function findAdjacent(r, side, remaining, others, gaps) {
  const rch = reach(gaps, side);
  const opposite = OPPOSITE[side];
  const result = [], touching = [], collinear = [];
  let rest = [];
  for (const i of remaining) {
    if (isAdjacent(r, others[i], side, rch)) {
      result.push([i, opposite]);
      touching.push(i);
    } else if (isCollinear(r, others[i], side, rch)) {
      result.push([i, side]);
      collinear.push(i);
    } else rest.push(i);
  }
  for (const [list, next] of [[touching, opposite], [collinear, side]]) {
    for (const i of list) {
      for (const [j, s] of findAdjacent(others[i], next, rest, others, gaps)) {
        result.push([j, s]);
        rest = rest.filter((x) => x !== j);
      }
    }
  }
  return result;
}

/** Ctrl-resize: every window of `others` that moves along when the dragged
 * window's dragV / dragH edge moves: [{i, v, h}], v/h = the edge of it that moves. */
function findLinked(drag, dragV, dragH, others, gaps) {
  const all = others.map((_, i) => i);
  const out = [];
  if (dragV !== null) for (const [i, s] of findAdjacent(drag, dragV, all, others, gaps)) out.push({ i, v: s, h: null });
  if (dragH !== null) {
    for (const [i, s] of findAdjacent(drag, dragH, all, others, gaps)) {
      const l = out.find((l) => l.i === i);
      if (l) l.h = s;
      else out.push({ i, v: null, h: s });
    }
  }
  return out;
}

const differs = (a, b) =>
  Math.abs(a.x - b.x) > 1 || Math.abs(a.y - b.y) > 1 || Math.abs(a.width - b.width) > 1 || Math.abs(a.height - b.height) > 1;

/** After the grab: the dragged window (and the windows whose edge moved along)
 * may not reach further than the windows on the other side of the line could give
 * way. Returns the windows to put back: [{i, rect}], i = -1 for the dragged one. */
function linkedSettle(dragStart, dragActual, dragH, dragV, entries, gaps) {
  const movers = [[-1, dragStart, dragActual, dragH, dragV]];
  entries.forEach((e, i) => {
    if (e.gone) return;
    const h = e.h !== null && e.h === dragH ? e.h : null;
    const v = e.v !== null && e.v === dragV ? e.v : null;
    if (h !== null || v !== null) movers.push([i, e.start, e.actual, h, v]);
  });
  const out = [];
  for (const [idx, start, actual, h, v] of movers) {
    let r = actual;
    for (const side of [h, v]) {
      if (side === null) continue;
      const opposite = OPPOSITE[side];
      const partners = [];
      entries.forEach((e, i) => {
        if (!e.gone && i !== idx && (e.h === opposite || e.v === opposite)) partners.push([e.start, e.actual]);
      });
      if (partners.length) r = clampEdge(start, r, side, partners, reach(gaps, side));
    }
    if (differs(r, actual)) out.push({ i: idx, rect: r });
  }
  return out;
}

// --- abi.rs: the arguments as serde_json reads JSON.stringify(args) -----------

const isNull = (v) => v === null || v === undefined || (typeof v === "number" && !isFinite(v));
// JSON.stringify writes these as integers (serde_json: u64 / i64), the rest as floats
const isJsonInt = (v) => Number.isInteger(v) && v > -9223372036854775808 && v < 18446744073709551616;

// serde_json's float text in messages: shortest digits, plain from 1e-5 to below 1e16, else d.ddde±x.
function floatText(v) {
  const [m, ex] = v.toExponential().split("e");
  const e = Number(ex), neg = m[0] === "-", d = m.replace("-", "").replace(".", "");
  let s;
  if (e < -5 || e > 15) s = d[0] + (d.length > 1 ? "." + d.slice(1) : "") + "e" + (e < 0 ? "-" : "+") + Math.abs(e);
  else if (e < 0) s = "0." + "0".repeat(-e - 1) + d;
  else if (d.length <= e + 1) s = d + "0".repeat(e + 1 - d.length) + ".0";
  else s = d.slice(0, e + 1) + "." + d.slice(e + 1);
  return (neg ? "-" : "") + s;
}

// Rust's {:?} of a str. shortcut: escapes ASCII controls only, Rust also escapes non-printable Unicode (U+00AD, U+200B, ...); add its table if such strings ever reach an error.
const ESC = { "\0": "\\0", "\t": "\\t", "\n": "\\n", "\r": "\\r", '"': '\\"', "\\": "\\\\" };
const debugStr = (s) =>
  '"' + s.split("").map((ch) => ESC[ch] || (ch < " " || ch === "\x7f" ? `\\u{${ch.charCodeAt(0).toString(16)}}` : ch)).join("") + '"';

function unexpected(v) {
  if (isNull(v)) return "null";
  if (typeof v === "boolean") return `boolean \`${v}\``;
  if (typeof v === "number") return isJsonInt(v) ? `integer \`${String(v)}\`` : `floating point \`${floatText(v)}\``;
  if (typeof v === "string") return `string ${debugStr(v)}`;
  return Array.isArray(v) ? "sequence" : "map";
}
const invalidType = (v, what) => new Error(`invalid type: ${unexpected(v)}, expected ${what}`);

function f64(v) {
  if (typeof v === "number" && isFinite(v)) return v + 0; // -0 becomes 0, as JSON.stringify writes it
  throw invalidType(v, "f64");
}
function bool(v) {
  if (typeof v === "boolean") return v;
  throw invalidType(v, "a boolean");
}
function usize(v) {
  if (typeof v !== "number" || !isJsonInt(v)) throw invalidType(v, "usize");
  if (v < 0 || v > 4294967295) throw new Error(`invalid value: integer \`${String(v)}\`, expected usize`); // wasm32 usize
  return v + 0;
}
const vec = (dec) => (v) => {
  if (!Array.isArray(v)) throw invalidType(v, "a sequence");
  const out = [];
  for (let i = 0; i < v.length; i++) out.push(dec(v[i]));
  return out;
};
const SIDES = ["left", "right", "top", "bottom"];
/** Option<Side>: null, or a variant name (also as a map {"left": null}, like serde). */
function side(v) {
  if (isNull(v)) return null;
  let name = v, val = null;
  if (typeof v === "object" && !Array.isArray(v)) {
    const keys = Object.keys(v).filter((k) => v[k] !== undefined);
    if (keys.length !== 1) throw new Error("invalid value: map, expected map with a single key");
    name = keys[0];
    val = v[name];
  } else if (typeof v !== "string") throw invalidType(v, "string or map");
  if (!SIDES.includes(name)) throw new Error(`unknown variant \`${name}\`, expected one of \`left\`, \`right\`, \`top\`, \`bottom\``);
  if (!isNull(val)) throw invalidType(val, "unit");
  return name;
}
/** A struct from a map (fields read in key order, like serde_json's sorted map)
 * or from an array (fields in order). fields: [name, decode, valueWhenMissing?,
 * missingInArrayToo?]; no third entry = required. */
function struct(name, fields) {
  const sorted = fields.slice().sort((a, b) => (a[0] < b[0] ? -1 : 1));
  return (v) => {
    const out = {};
    if (Array.isArray(v)) {
      fields.forEach((f, i) => {
        if (i < v.length) out[f[0]] = f[1](v[i]);
        else if (f[3]) out[f[0]] = f[2];
        else throw new Error(`invalid length ${v.length}, expected struct ${name} with ${fields.length} elements`);
      });
      if (v.length > fields.length) throw new Error(`invalid length ${v.length}, expected fewer elements in array`);
      return out;
    }
    if (isNull(v) || typeof v !== "object") throw invalidType(v, `struct ${name}`);
    const got = {};
    for (const f of sorted) if (v[f[0]] !== undefined) got[f[0]] = f[1](v[f[0]]);
    for (const f of fields) {
      if (f[0] in got) out[f[0]] = got[f[0]];
      else if (f.length < 3) throw new Error(`missing field \`${f[0]}\``);
      else out[f[0]] = f[2];
    }
    return out; // keys in field order, as serde writes them
  };
}

const Rect = struct("Rect", [["x", f64], ["y", f64], ["width", f64], ["height", f64]]);
const Point = struct("Point", [["x", f64], ["y", f64]]);
const MinSize = struct("MinSize", [["width", f64], ["height", f64]]);
const Gaps = struct("Gaps", [["top", f64], ["bottom", f64], ["left", f64], ["right", f64]]);
const Tile = struct("Tile", [["x", f64], ["y", f64], ["width", f64], ["height", f64], ["groups", vec(f64)]]);
const Segment = struct("Segment", [["prev", vec(usize)], ["next", vec(usize)], ["from", f64], ["to", f64]]);
const Chain = struct("Chain", [["vertical", bool], ["c", f64], ["from", f64], ["to", f64], ["segments", vec(Segment)]]);
const SettleWin = struct("SettleWin", [["start", Rect], ["actual", Rect], ["h", side, null], ["v", side, null], ["gone", bool, false, true]]);

function arg(a, i, name, dec) {
  try {
    return dec(a[i]);
  } catch (e) {
    throw new Error(`argument ${i} (${name}): ${e.message}`);
  }
}
/** An optional argument: missing or null gives the default, like a JS default parameter. */
const opt = (a, i, name, dec, dflt) => (isNull(a[i]) ? dflt : arg(a, i, name, dec));

/** A chain from JS refers to tiles by index: they must exist. */
function checkChain(chain, n) {
  if (chain.segments.some((s) => s.prev.concat(s.next).some((t) => t >= n))) throw new Error("chain refers to a tile that is not in tiles");
}

// serde_json writes NaN and +-Infinity as null
function fin(v) {
  if (typeof v === "number") return isFinite(v) ? v : null;
  if (v !== null && typeof v === "object") for (const k of Object.keys(v)) v[k] = fin(v[k]);
  return v;
}

const abi = {
  fitToFreeSpace: (a) =>
    // a[2] is the work area the caller still sends; the fit does not need it
    fitToFreeSpace(arg(a, 0, "tile", Rect), arg(a, 1, "occupied", vec(Rect)), opt(a, 3, "vacantTiles", vec(Rect), [])),
  freeTiles: (a) => freeTiles(arg(a, 0, "tiles", vec(Rect)), arg(a, 1, "rects", vec(Rect))),
  growIntoFreeSpace: (a) =>
    growIntoFreeSpace(arg(a, 0, "rect", Rect), arg(a, 1, "others", vec(Rect)), arg(a, 2, "area", Rect), opt(a, 3, "tol", f64, 10)),
  fluidShape: (a) =>
    fluidShape(arg(a, 0, "tiles", vec(Rect)), arg(a, 1, "obstacles", vec(Rect)), arg(a, 2, "area", Rect), arg(a, 3, "p", Point), opt(a, 4, "minSize", f64, 0.33)),
  pickChain: (a) =>
    pickChain(arg(a, 0, "tiles", vec(Tile)), arg(a, 1, "nx", f64), arg(a, 2, "ny", f64), arg(a, 3, "width", f64), arg(a, 4, "height", f64), arg(a, 5, "maxPx", f64)),
  isAttached: (a) => {
    const tiles = arg(a, 0, "tiles", vec(Tile));
    const chain = arg(a, 1, "chain", Chain);
    checkChain(chain, tiles.length);
    return isAttached(tiles, chain);
  },
  toggleChain: (a) => {
    // returns {result, groups}: the new groups of every tile
    const tiles = arg(a, 0, "tiles", vec(Tile));
    const chain = arg(a, 1, "chain", Chain);
    checkChain(chain, tiles.length);
    const result = toggleChain(tiles, chain);
    return { result, groups: tiles.map((t) => t.groups) };
  },
  linkedRect: (a) =>
    linkedRect(arg(a, 0, "start", Rect), arg(a, 1, "delta", Rect), opt(a, 2, "h", side, null), opt(a, 3, "v", side, null),
      opt(a, 4, "dragH", side, null), opt(a, 5, "dragV", side, null), opt(a, 6, "min", MinSize, { width: 0, height: 0 })),
  fitToWorkArea: (a) => fitToWorkArea(arg(a, 0, "frame", Rect), arg(a, 1, "workArea", Rect)),
  linkedFind: (a) =>
    findLinked(arg(a, 0, "drag", Rect), opt(a, 1, "dragV", side, null), opt(a, 2, "dragH", side, null), arg(a, 3, "others", vec(Rect)), arg(a, 4, "gaps", Gaps)),
  linkedSettle: (a) =>
    linkedSettle(arg(a, 0, "dragStart", Rect), arg(a, 1, "dragActual", Rect), opt(a, 2, "dragH", side, null), opt(a, 3, "dragV", side, null),
      arg(a, 4, "entries", vec(SettleWin)), arg(a, 5, "gaps", Gaps)),
};

export const fns = {};
for (const [name, f] of Object.entries(abi)) fns[name] = (...a) => fin(f(a));
