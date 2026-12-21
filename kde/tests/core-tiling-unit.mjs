// core/tests/core.rs for the tiling maths, ported to the JS core (core-tiling.mjs).
// Runs in node and in Qt's V4 (kde/tests/run.sh). main() -> "OK n" | "FAIL ...".
// Left out: touching_rects, group_line and linked_min (not in the ABI, not ported),
// and the koFit / layout / version / unknown-function parts of the JSON tests
// (core-model.mjs and nero.mjs).
import { fns, isTileVacant, openSpaceAt, findChains, isAdjacent, isCollinear, reach, clampEdge, hypot } from "../nero-kwin/contents/code/core-tiling.mjs";

const r = (x, y, width, height) => ({ x, y, width, height });
const row = (y, h) => r(0, y, 1440, h);
const TOP = row(0, 640), MID = row(640, 1280), BOT = row(1920, 640);
const p = (x, y) => ({ x, y });
const tile = (x, y, width, height, groups) => ({ x, y, width, height, groups });
const l1 = () => [
  tile(0, 0, 0.22, 0.5, [1]),
  tile(0, 0.5, 0.22, 0.5, [3]),
  tile(0.22, 0, 0.56, 0.5, [4, 1]),
  tile(0.22, 0.5, 0.56, 0.5, [5, 3]),
  tile(0.78, 0, 0.22, 0.5, [4]),
  tile(0.78, 0.5, 0.22, 0.5, [5]),
];
const GAPS = { top: 8, bottom: 8, left: 8, right: 8 };
const same = (a, b) => {
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return a === b;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => kb.includes(k) && same(a[k], b[k]));
};
const overlaps = (a, b) => a.x < b.x + b.width && a.x + a.width > b.x && a.y < b.y + b.height && a.y + a.height > b.y;
// the editor applies toggleChain's answer like this (editor.js)
const toggle = (t, chain) => {
  const out = fns.toggleChain(t, chain);
  out.groups.forEach((g, i) => (t[i].groups = g));
  return out.result;
};

export function main() {
  let n = 0;
  const fails = [];
  const eq = (name, got, want) => {
    n++;
    if (!same(got, want)) fails.push(`${name}: got ${JSON.stringify(got)} want ${JSON.stringify(want)}`);
  };
  const ok = (name, cond) => eq(name, !!cond, true);
  const throws = (name, f, want) => {
    let msg = null;
    try {
      f();
    } catch (e) {
      msg = e.message;
    }
    eq(name, msg, want);
  };
  const fit = (t, occ, vacant) => fns.fitToFreeSpace(t, occ, r(0, 0, 1440, 2560), vacant);

  // fit_and_vacancy
  ok("vacant", isTileVacant(MID, [row(0, 1000)]));
  eq("fit 1", fit(MID, [row(0, 1000)], [BOT]), row(1000, 920));
  eq("fit 2", fit(MID, [row(0, 400), BOT], []), row(400, 1520));
  eq("fit 3", fit(MID, [row(0, 640)], [BOT]), MID);
  eq("fit 4", fit(row(1280, 1280), [row(0, 1500)], []), row(1500, 1060));
  eq("fit 5", fit(TOP, [row(0, 700)], [MID, BOT]), TOP);
  eq("fit 6", fit(MID, [row(0, 2000)], []), MID);
  eq("fit 7", fit(MID, [row(0, 610)], [BOT]), row(610, 1310));
  eq("fit 8", fit(TOP, [row(2200, 360)], [MID]), TOP);
  eq("fit 9", fit(BOT, [TOP, row(640, 1920)], []), BOT);

  // grow_into_free_space_cases
  const a = r(0, 0, 2560, 1440);
  const g = (rect, others) => fns.growIntoFreeSpace(rect, others, a, 10);
  eq("grow 1", g(r(800, 300, 600, 400), []), a);
  eq("grow 2", g(r(600, 0, 1000, 1440), [r(1600, 0, 960, 1440)]), r(0, 0, 1600, 1440));
  eq("grow 3", g(r(600, 0, 1000, 1440), [r(600, 0, 1000, 1440), r(1600, 0, 960, 1440)]), r(0, 0, 1600, 1440));
  eq("grow 4", g(r(900, 0, 700, 1440), [r(0, 0, 400, 1440)]), r(400, 0, 2160, 1440));
  eq("grow 5", g(r(0, 400, 1000, 400), [r(0, 0, 2560, 300)]), r(0, 300, 2560, 1140));
  eq("grow 6", g(r(0, 600, 1000, 400), [r(1200, 0, 1360, 500), r(1200, 500, 1360, 940)]), r(0, 0, 1200, 1440));
  // grow_into_free_space_overlap_still_blocks
  eq("grow overlap", g(r(600, 0, 1005, 1440), [r(1600, 0, 960, 1440)]), r(0, 0, 1600, 1440));

  // open_space_stops_at_an_edge_in_the_pointer_column
  const area1 = r(0, 0, 1000, 1000);
  let win = r(500, 0, 500, 400);
  let free = openSpaceAt(p(500, 600), [win], area1);
  eq("open space column", free, r(0, 400, 1000, 600));
  ok("open space column clear", !overlaps(free, win));
  win = r(0, 500, 400, 500);
  ok("open space row clear", !overlaps(openSpaceAt(p(600, 500), [win], area1), win));

  // fluid
  const area = r(0, 0, 1000, 600);
  const tiles = [r(0, 0, 500, 600), r(500, 0, 500, 300), r(500, 300, 500, 300)];
  const f = (obstacles, pt) => fns.fluidShape(tiles, obstacles, area, pt, 0.33);
  eq("fluid 1", f([], p(700, 100)), tiles[1]);
  eq("fluid 2", f([tiles[0]], p(100, 100)), null);
  const shrunk = [r(0, 0, 400, 600)];
  eq("fluid 3", f(shrunk, p(700, 100)), r(400, 0, 600, 300));
  eq("fluid 4", f(shrunk, p(450, 100)), r(400, 0, 600, 300));
  eq("fluid 5", f([r(0, 0, 520, 600), r(500, 0, 500, 260)], p(800, 400)), r(520, 260, 480, 340));
  eq("fluid 6", f([r(0, 0, 990, 600)], p(995, 300)), null);
  // fluid_more_cases
  eq("fluid more 1", f([], p(100, 100)), tiles[0]);
  eq("fluid more 2", f(shrunk, p(700, 500)), r(400, 300, 600, 300));
  eq("fluid more 3", f([r(500, 0, 500, 300)], p(100, 100)), tiles[0]);
  eq("fluid more 4", f([r(500, 0, 500, 300)], p(700, 500)), tiles[2]);

  // fluid_follows_placed_windows
  const area3 = r(0, 0, 1200, 600);
  const cols = [r(0, 0, 400, 600), r(400, 0, 400, 600), r(800, 0, 400, 600)];
  const fc = (obstacles, pt) => fns.fluidShape(cols, obstacles, area3, pt, 0.33);
  eq("follow full top 1", fc([r(0, 0, 1200, 250)], p(500, 400)), r(0, 250, 1200, 350));
  eq("follow full top 2", fc([r(0, 0, 1200, 250)], p(100, 500)), r(0, 250, 1200, 350));
  eq("follow full bottom", fc([r(0, 350, 1200, 250)], p(1000, 100)), r(0, 0, 1200, 350));
  const halves = [r(0, 0, 600, 250), r(600, 0, 600, 250)];
  eq("follow halves 1", fc(halves, p(500, 400)), r(0, 250, 600, 350));
  eq("follow halves 2", fc(halves, p(700, 400)), r(600, 250, 600, 350));
  eq("follow nothing placed", fc([], p(500, 400)), cols[1]);
  const tall = r(0, 0, 1080, 1920);
  eq("portrait no columns", fns.fluidShape([r(0, 0, 540, 960), r(540, 0, 540, 960), r(0, 960, 1080, 960)], [], tall, p(200, 300), 0.33), r(0, 0, 1080, 960));
  const rows = [r(0, 0, 1080, 640), r(0, 640, 1080, 640), r(0, 1280, 1080, 640)];
  eq("portrait rows", fns.fluidShape(rows, [rows[0]], tall, p(500, 1000), 0.33), rows[1]);

  // adjacency
  const left = r(0, 1631, 360, 929), right = r(317, 1681, 806, 879);
  ok("adjacent 1", isAdjacent(left, right, "right", 10));
  ok("adjacent 2", isAdjacent(right, left, "left", 10));
  ok("adjacent 3", isAdjacent(r(0, 0, 300, 500), r(305, 0, 300, 500), "right", 10));
  ok("adjacent 4", !isAdjacent(r(0, 0, 300, 500), r(320, 0, 300, 500), "right", 10));
  ok("adjacent 5", !isAdjacent(r(0, 0, 300, 500), r(100, 0, 300, 500), "right", 10));
  ok("adjacent 6", !isAdjacent(r(0, 0, 500, 300), r(0, 0, 500, 300), "bottom", 10));
  const l = r(0, 215, 465, 600), m = r(465, 215, 1195, 600), rt = r(1660, 215, 600, 600);
  ok("collinear 1", isCollinear(m, l, "top", 10) && isCollinear(m, rt, "top", 10));
  ok("collinear 2", !isCollinear(m, r(0, 400, 465, 400), "top", 10));
  ok("collinear 3", !isCollinear(m, r(2400, 215, 300, 600), "top", 10));
  // adjacency_more_cases
  ok("no shared length", !isAdjacent(r(0, 0, 300, 500), r(300, 600, 300, 500), "right", 10));
  ok("adjacent below", isAdjacent(r(0, 0, 500, 300), r(0, 290, 500, 300), "bottom", 10));
  ok("adjacent above", isAdjacent(r(0, 290, 500, 300), r(0, 0, 500, 300), "top", 10));
  ok("not collinear far", !isCollinear(r(465, 215, 1195, 600), r(0, 1000, 465, 300), "top", 10));

  // line_groups
  let t = l1();
  let h = findChains(t).find((c) => !c.vertical);
  eq("chain pieces", h.segments.length, 3);
  ok("not attached", !fns.isAttached(t, h));
  const pc = fns.pickChain(t, 0.1, 0.51, 2560, 1440, 60);
  ok("picked horizontal", pc && !pc.vertical);
  eq("attach", toggle(t, pc), "attached");
  h = findChains(t).find((c) => !c.vertical);
  ok("attached", fns.isAttached(t, h));
  const g0 = t[0].groups.find((x) => t[1].groups.includes(x));
  eq("one group for the line", t.filter((u) => u.groups.includes(g0)).length, 6);
  eq("separate", toggle(t, h), "separated");
  eq("nothing near", fns.pickChain(l1(), 0.11, 0.25, 2560, 1440, 40), null);

  // a_crossing_lines_group_is_not_this_lines
  const cross = [tile(0, 0, 0.5, 0.5, [1, 2]), tile(0.5, 0, 0.5, 0.5, [1, 2]), tile(0, 0.5, 1, 0.5, [2])];
  const v = fns.pickChain(cross, 0.5, 0.25, 2560, 1440, 40);
  ok("crossing: vertical", v && v.vertical);
  ok("crossing: not attached", !fns.isAttached(cross, v));
  eq("crossing: single", fns.toggleChain(cross, v), { result: "single", groups: [[1, 2], [1, 2], [2]] });

  // toggle_chain_without_real_pieces_changes_nothing
  const seg = (prev, next) => ({ prev, next, from: 0, to: 1 });
  const chain = { vertical: false, c: 0.5, from: 0, to: 1, segments: [] };
  const groups = l1().map((u) => u.groups);
  eq("no pieces", fns.toggleChain(l1(), chain), { result: "single", groups });
  chain.segments = [seg([0], []), seg([], [1])];
  eq("one-sided pieces", fns.toggleChain(l1(), chain), { result: "single", groups });

  // line_groups_attach_and_separate
  const checkSeparate = (name, t) => {
    for (const c of findChains(t).filter((c) => !c.vertical)) {
      eq(`${name}: pieces`, c.segments.length, 3);
      ok(`${name}: not attached`, !fns.isAttached(t, c));
      for (const s of c.segments) eq(`${name}: one shared group`, t[s.prev[0]].groups.filter((x) => t[s.next[0]].groups.includes(x)).length, 1);
    }
  };
  t = l1();
  eq("h attach", toggle(t, fns.pickChain(t, 0.1, 0.51, 2560, 1440, 60)), "attached");
  eq("h separate", toggle(t, findChains(t).find((c) => !c.vertical)), "separated");
  checkSeparate("h", t);
  t = l1();
  const vc = fns.pickChain(t, 0.221, 0.25, 2560, 1440, 60);
  ok("v picked", vc.vertical);
  const at22 = (t) => findChains(t).find((c) => c.vertical && Math.abs(c.c - 0.22) < 0.01);
  eq("v attach", toggle(t, vc), "attached");
  ok("v attached", fns.isAttached(t, at22(t)));
  eq("v separate", toggle(t, at22(t)), "separated");
  eq("tiles untouched", [t.length, t[2].x], [6, 0.22]);

  // fit_keep_onscreen + linked_find_and_settle_through_the_json_boundary
  const wa = r(0, 32, 1024, 568);
  eq("keep onscreen 1", fns.fitToWorkArea(r(500, 300, 800, 900), wa), r(224, 32, 800, 568));
  eq("keep onscreen 2", fns.fitToWorkArea(r(10, 40, 100, 100), wa), r(10, 40, 100, 100));
  eq("linkedFind json", fns.linkedFind(r(400, 0, 400, 1000), null, "right", [r(800, 0, 400, 1000)], GAPS), [{ i: 0, v: null, h: "left" }]);

  // json_boundary
  eq("fluid null", fns.fluidShape([r(0, 0, 500, 600)], [r(0, 0, 500, 600)], r(0, 0, 1000, 600), p(100, 100), 0.33), null);
  const grow = (tol) => fns.growIntoFreeSpace(r(0, 0, 10, 10), [r(15, 0, 10, 10)], r(0, 0, 100, 100), tol);
  eq("tol defaults to 10", grow(), grow(10));
  ok("tol is used", !same(grow(10), grow(1)));
  throws("bad argument", () => fns.fitToFreeSpace(1), "argument 0 (tile): invalid type: integer `1`, expected struct Rect");
  const badChain = (i) => ({ vertical: true, c: 0.5, from: 0, to: 1, segments: [{ prev: [i], next: [], from: 0, to: 1 }] });
  throws("toggleChain bad tile", () => fns.toggleChain([], badChain(3)), "chain refers to a tile that is not in tiles");
  throws("isAttached bad tile", () => fns.isAttached([tile(0, 0, 1, 1, [])], badChain(5)), "chain refers to a tile that is not in tiles");

  // linked_resize_keeps_the_far_edge (linked_min's part: its answer, 500 wide, used as min)
  const rgt = r(1497, 0, 500, 1440), growBy = r(0, 0, 100, 0);
  const min = { width: 500, height: 0 };
  eq("far edge 1", fns.linkedRect(rgt, growBy, "left", null, "right", null), r(1597, 0, 400, 1440));
  eq("far edge 2", fns.linkedRect(rgt, growBy, "left", null, "right", null, min), r(1497, 0, 500, 1440));
  eq("far edge 3", fns.linkedRect(rgt, r(0, 0, -50, 0), "left", null, "right", null, min), r(1447, 0, 550, 1440));
  eq("far edge 4", fns.linkedRect(r(0, 0, 563, 1440), r(100, 0, -100, 0), "right", null, "left", null), r(0, 0, 663, 1440));
  eq("far edge 5", fns.linkedRect(r(0, 700, 800, 300), r(0, 0, 0, 200), null, "top", null, "bottom", { width: 0, height: 250 }), r(0, 750, 800, 250));
  eq("far edge 6", fns.linkedRect(r(0, 1500, 1497, 500), growBy, "right", null, "right", null), r(0, 1500, 1597, 500));
  // linked_resize_through_the_json_boundary
  eq("linkedRect json", fns.linkedRect(r(1497, 0, 500, 1440), r(0, 0, 100, 0), "left", null, "right", null, min), r(1497, 0, 500, 1440));

  // clamp_edge_stops_at_a_stuck_neighbour
  const start = r(563, 0, 934, 1440), now = r(563, 0, 1034, 1440), pStart = r(1497, 0, 500, 1440);
  eq("clamp stuck", clampEdge(start, now, "right", [[pStart, pStart]], 10), start);
  eq("clamp part", clampEdge(start, now, "right", [[pStart, r(1557, 0, 440, 1440)]], 10), r(563, 0, 994, 1440));
  eq("clamp followed", clampEdge(start, now, "right", [[pStart, r(1597, 0, 400, 1440)]], 10), now);
  eq("clamp far", clampEdge(start, now, "right", [[r(1600, 0, 300, 1440), r(1600, 0, 300, 1440)]], 10), now);
  eq("clamp keeps overlap", clampEdge(start, now, "right", [[r(1477, 0, 520, 1440), r(1477, 0, 520, 1440)]], 10), start);
  eq("clamp left", clampEdge(r(1497, 0, 500, 1440), r(1397, 0, 600, 1440), "left", [[start, start]], 10), r(1497, 0, 500, 1440));

  // reach_of_the_gaps
  eq("reach 1", reach(GAPS, "left"), 8 + 8 * 4);
  eq("reach 2", reach({ top: 0, bottom: 0, left: 0, right: 0 }, "top"), 2 + 2 * 4);
  const g2 = { top: 0, bottom: 4, left: 6, right: 10 };
  eq("reach 3", reach(g2, "top"), 2 + 40);
  eq("reach 4", reach(g2, "bottom"), 4 + 40);

  // linked_windows_follow_the_line
  const c3 = [r(0, 0, 400, 1000), r(400, 0, 400, 1000), r(800, 0, 400, 1000)];
  eq("follow line", fns.linkedFind(c3[1], null, "right", [c3[0], c3[2]], GAPS), [{ i: 1, v: null, h: "left" }]);
  eq("follow stack", fns.linkedFind(c3[1], null, "right", [r(800, 0, 400, 500), r(800, 500, 400, 500)], GAPS).map((x) => [x.i, x.h]), [[0, "left"], [1, "left"]]);
  eq("follow corner", fns.linkedFind(c3[1], "bottom", "right", [r(400, 1000, 400, 500), r(800, 0, 400, 1000)], GAPS), [
    { i: 0, v: "top", h: "right" },
    { i: 1, v: "bottom", h: "left" },
  ]);
  eq("follow nothing", fns.linkedFind(c3[1], null, "right", [r(2000, 0, 100, 100)], GAPS), []);

  // settle_puts_the_edge_back
  const nb = { start: pStart, actual: pStart, h: "left", v: null, gone: false };
  const grown = r(563, 0, 1034, 1440);
  eq("settle no side", fns.linkedSettle(start, grown, null, null, [nb], GAPS), []);
  eq("settle back", fns.linkedSettle(start, grown, "right", null, [nb], GAPS), [{ i: -1, rect: start }]);
  eq("settle followed", fns.linkedSettle(start, grown, "right", null, [Object.assign({}, nb, { actual: r(1597, 0, 400, 1440) })], GAPS), []);
  eq("settle gone", fns.linkedSettle(start, grown, "right", null, [Object.assign({}, nb, { gone: true })], GAPS), []);

  // Not in core.rs: what this engine must get right to match the wasm (the
  // answers are the wasm's): correctly rounded hypot, serde_json's messages.
  for (const [x, y, want] of [[2703.947, 43.092, 2704.290350401192], [1048.483, 1838.171, 2116.1732505941], [1101.149, 207.64, 1120.554991868315], [2353.25, 1115.498, 2604.250631276491]])
    eq(`hypot(${x}, ${y})`, hypot(x, y), want);
  const R = r(0, 0, 10, 10);
  throws("float text", () => fns.fitToWorkArea(1.5e-7, R), "argument 0 (frame): invalid type: floating point `1.5e-7`, expected struct Rect");
  throws("float text big", () => fns.fitToWorkArea(Math.pow(2, 64), R), "argument 0 (frame): invalid type: floating point `1.8446744073709552e+19`, expected struct Rect");
  throws("float text small", () => fns.isAttached([], badChain(0.00001)), "argument 1 (chain): invalid type: floating point `0.00001`, expected usize");
  throws("usize range", () => fns.isAttached([], badChain(5000000000)), "argument 1 (chain): invalid value: integer `5000000000`, expected usize");
  throws("NaN is null", () => fns.pickChain([], 0, 0, 0, 0, NaN), "argument 5 (maxPx): invalid type: null, expected f64");
  throws("unknown side", () => fns.linkedRect(R, R, "up"), "argument 2 (h): unknown variant `up`, expected one of `left`, `right`, `top`, `bottom`");
  throws("string text", () => fns.fluidShape([], [], R, 'q"\n\t\u001b'), 'argument 3 (p): invalid type: string "q\\"\\n\\t\\u{1b}", expected struct Point');
  throws("missing field", () => fns.linkedSettle(R, R, null, null, [], { top: 0, bottom: 0, left: 0 }), "argument 5 (gaps): missing field `right`");
  throws("short array", () => fns.linkedSettle(R, R, null, null, [[R, R]], GAPS), "argument 4 (entries): invalid length 2, expected struct SettleWin with 5 elements");
  eq("-0 reads as 0", 1 / fns.fitToWorkArea(r(-0, 5, 1, 1), r(-0, 0, 100, 100)).x, Infinity);

  return fails.length ? `FAIL ${fails.length}/${n}: ${fails.join("; ")}` : `OK ${n}`;
}
