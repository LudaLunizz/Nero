// gjs -m tests/test-tiling-logic.mjs : layout lookup, tile pixels and new-window placement.
import { layoutFor, tileRects, placeNew } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";

const eq = (n, a, b) => { if (JSON.stringify(a) !== JSON.stringify(b)) throw new Error(`${n}: ${JSON.stringify(a)} != ${JSON.stringify(b)}`); };
const R = (x, y, width, height) => ({ x, y, width, height });
const half = { id: "half", tiles: [{ x: 0, y: 0, width: 0.5, height: 1 }, { x: 0.5, y: 0, width: 0.5, height: 1 }] };
const rows = { id: "rows", tiles: [{ x: 0, y: 0, width: 1, height: 0.25 }, { x: 0, y: 0.25, width: 1, height: 0.75 }] };
const L = [half, rows];

eq("layoutFor own pick", layoutFor(L, [["half", "rows"]], 0, 1).id, "rows");
eq("layoutFor falls back to workspace 0", layoutFor(L, [["half", "rows"]], 3, 1).id, "rows");
eq("layoutFor unknown id -> first", layoutFor(L, [["nope"]], 0, 0).id, "half");
eq("layoutFor no layouts", layoutFor([], [], 0, 0), null);

const wa = R(100, 32, 2560, 1408);
eq("tileRects", tileRects(half, wa), [R(100, 32, 1280, 1408), R(1380, 32, 1280, 1408)]);
eq("tileRects gaps", tileRects(half, wa, 8, 4), [R(108, 40, 1268, 1392), R(1384, 40, 1268, 1392)]);

const T = tileRects(half, wa);
eq("placeNew empty screen -> first tile", placeNew(T, [], wa), T[0]);
eq("placeNew left taken -> right tile", placeNew(T, [T[0]], wa), T[1]);
eq("placeNew all taken", placeNew(T, [T[0], T[1]], wa), null);
// a window that grew 200 px into the right tile: the new window fits beside it
eq("placeNew fits free space", placeNew(T, [R(100, 32, 1480, 1408)], wa), R(1580, 32, 1080, 1408));
// with an inner gap the new window keeps it to its neighbour instead of growing into it
const GAP = tileRects(half, wa, 10);
eq("placeNew keeps the inner gap", placeNew(GAP, [GAP[0]], wa, 10), GAP[1]);
print("test-logic: all passed");

// drag: tile under the pointer, span, fluid shape, restore size
import { tileAt, spanRect, dropTarget, restoreRect, fillRect } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
const q = { id: "q", tiles: [{ x: 0, y: 0, width: 0.5, height: 0.5 }, { x: 0.5, y: 0, width: 0.5, height: 0.5 }, { x: 0, y: 0.5, width: 0.5, height: 0.5 }, { x: 0.5, y: 0.5, width: 0.5, height: 0.5 }] };
const A = R(0, 0, 2000, 1000), Q = tileRects(q, A);
eq("tileAt", tileAt(Q, { x: 1500, y: 700 }), 3);
eq("tileAt outside", tileAt(Q, { x: 2500, y: 700 }), -1);
eq("spanRect", spanRect(Q, 0, 3), A);
eq("spanRect row", spanRect(Q, 1, 0), R(0, 0, 2000, 500));
eq("dropTarget span", dropTarget(Q, [], A, { x: 10, y: 900 }, 1), A);
eq("dropTarget off-layout", dropTarget(Q, [], A, { x: -5, y: 10 }), null);
// pointer over a window: no fluid shape, the plain tile
eq("dropTarget over window", dropTarget(Q, [R(0, 0, 900, 400)], A, { x: 100, y: 100 }), Q[0]);
const fluid = dropTarget(Q, [], A, { x: 100, y: 100 });
if (!(fluid.width >= Q[0].width && fluid.height >= Q[0].height)) throw new Error(`fluid shape smaller than its tile: ${JSON.stringify(fluid)}`);
// gaps: the fluid shape keeps the tiles' gap to the screen edge (outer 4 + inner 8 / 2)
const fluidGap = dropTarget(tileRects(q, A, 8, 4), [], A, { x: 100, y: 100 }, -1, 8, 4);
eq("dropTarget keeps the edge gap", [fluidGap.x, fluidGap.y], [8, 8]);
eq("restoreRect keeps pointer share", restoreRect(R(0, 0, 1000, 800), R(0, 0, 400, 300), { x: 250, y: 10 }), R(150, 0, 400, 300));
// Fill free space with gaps: inner gap to the neighbour, edge gap as the tiles
eq("fillRect no gaps", fillRect(R(100, 100, 200, 200), [R(600, 0, 400, 1000)], R(0, 0, 1000, 1000)), R(0, 0, 600, 1000));
eq("fillRect gaps", fillRect(R(100, 100, 200, 200), [R(600, 0, 400, 1000)], R(0, 0, 1000, 1000), 8, 4), R(8, 8, 584, 984));
// a neighbour already flush against it still stops it with a gap wider than the core's 10 px tolerance
eq("fillRect flush neighbour, wide gap", fillRect(R(100, 100, 500, 200), [R(600, 0, 400, 1000)], R(0, 0, 1000, 1000), 16, 0), R(8, 8, 576, 984));
print("test-logic drag: all passed");

// screen edges
import { edgeTarget } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
const G = R(0, 0, 2000, 1032), WA = R(0, 32, 2000, 1000), QT = tileRects(q, WA);
eq("edge: middle of the screen", edgeTarget(QT, G, WA, { x: 1000, y: 500 }), null);
eq("edge: left, lower half", edgeTarget(QT, G, WA, { x: 0, y: 900 }), QT[2]);
eq("edge: right within offset", edgeTarget(QT, G, WA, { x: 1998, y: 100 }), QT[1]);
eq("edge: right outside offset", edgeTarget(QT, G, WA, { x: 1997, y: 100 }), null);
eq("edge: top bar pulled into the work area", edgeTarget(QT, G, WA, { x: 1500, y: 0 }), QT[1]);
eq("edge: bottom", edgeTarget(QT, G, WA, { x: 10, y: 1031 }), QT[2]);
print("test-logic edges: all passed");

// snap assistant
import { assistantLayout, miniAt } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
const SA = assistantLayout([half, q], R(0, 32, 1600, 1000));
eq("assistant panel centred under the top bar", SA.panel, R(642, 40, 316, 100));
eq("assistant has one mini per tile", SA.minis.length, 6);
eq("assistant first mini", SA.minis[0].rect, R(652, 50, 71, 80));
eq("assistant second layout starts after the gap", SA.minis[2].rect, R(806, 50, 71, 40));
eq("miniAt hit", miniAt(SA.minis, { x: 900, y: 110 }), { layout: 1, tile: 3, rect: R(877, 90, 71, 40) });
eq("miniAt gap", miniAt(SA.minis, { x: 800, y: 60 }), null);
// every screen (portrait DP-3, flat DP-1, the 7" HDMI-2) gets the same size picture
const SP = assistantLayout([half], R(0, 0, 1440, 2560), 36, 8, 0);
eq("assistant portrait panel", SP.panel, R(688, 8, 64, 36));
const sizes = [R(0, 0, 2560, 1440), R(0, 0, 1024, 600), R(0, 0, 1440, 2560)].map((wa) => assistantLayout([half], wa).panel).map((p) => [p.width, p.height]);
eq("assistant same size on every screen", sizes, [sizes[0], sizes[0], sizes[0]]);
print("test-logic assistant: all passed");

// held once at every shared top edge (your layout: HDMI-1 above DP-1, HDMI-2 under DP-1), never at a side
import { holdEdges, holdSpan, holdStep } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
const MONS = [R(1536, 2560, 1024, 600), R(0, 1120, 2560, 1440), R(640, 40, 1920, 1080), R(2560, 0, 2560, 1440)];
eq("hold edges: HDMI-2/DP-1 and DP-1/HDMI-1 (shared width only); DP-3 is a side, none",
  holdEdges(MONS), [{ mon: 0, y: 2560, x1: 1536, x2: 2560 }, { mon: 1, y: 1120, x1: 640, x2: 2560 }]);
eq("hold edges: side by side only = none", holdEdges([R(0, 0, 100, 100), R(100, 0, 100, 100)]), []);
import { screenWalls } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
eq("game walls on DP-1: HDMI-2 below, HDMI-1 above, DP-3 right (shared part only)", screenWalls(MONS, 1), [
  { x1: 1536, y1: 2560, x2: 2560, y2: 2560, back: "-y" }, { x1: 640, y1: 1120, x2: 2560, y2: 1120, back: "+y" }, { x1: 2560, y1: 1120, x2: 2560, y2: 1440, back: "-x" }]);
eq("game walls on DP-3: its left side where DP-1 and HDMI-1 are", screenWalls(MONS, 3), [{ x1: 2560, y1: 1120, x2: 2560, y2: 1440, back: "+x" }, { x1: 2560, y1: 40, x2: 2560, y2: 1120, back: "+x" }]);
eq("game walls: one screen = none", screenWalls([R(0, 0, 100, 100)], 0), []);
eq("game walls: corner touch only = none", screenWalls([R(0, 0, 100, 100), R(100, 100, 100, 100)], 0), []);
const walk = (h, ys, x = 700) => ys.map((y) => holdStep(h, { x, y }));
const HE = () => ({ y: 1120, x1: 640, x2: 2560, dir: "up", held: false, span: [640, 2560] });
// up from DP-1: held on its top row, pull back 10 px, push through, then held again coming down
eq("hold up: stop, back, through, re-armed down", walk(HE(), [1500, 1120, 1125, 1131, 1120, 1112, 1105, 1121]), ["up", "up", "up", null, null, null, "down", "down"]);
const h2 = HE(); walk(h2, [1500, 1120]);
eq("hold up: held on the top row", h2.held, true);
eq("hold up: a small wiggle does not open it", walk(h2, [1125, 1130, 1120]), ["up", "up", "up"]);
const h3 = { ...HE(), dir: "down" };
eq("hold down: stop, back up, through, held again going up", walk(h3, [500, 1120, 1105, 1110, 1200, 1500]), ["down", "down", null, null, "up", "up"]);
eq("hold down: past the edge's x range, then holds going up", walk({ ...HE(), dir: "down" }, [500, 1300], 300), ["down", "up"]);
const h4 = HE(); walk(h4, [1120], 300);
eq("hold up: outside the edge's x range never held", h4.held, false);
const h5 = HE(); walk(h5, [1500, 1120]);
eq("hold up closed (Ctrl): pulled back and pushed, still shut", h5.held && [1131, 1120, 1135].map((y) => holdStep(h5, { x: 700, y }, true)), ["up", "up", "up"]);
const h6 = { ...HE(), span: null };
eq("hold up without a barrier: crosses, then counts as above", walk(h6, [1500, 1120, 1105]), ["up", "up", "down"]);
// the bar on DP-1 (x 660..1900): without Ctrl only it holds, only going up; Ctrl = whole edge both ways
const BAR = { x: 660, y: 1128, width: 1240, height: 100 };
eq("span: no Ctrl, up = the bar only", holdSpan(HE(), false, BAR), [660, 1900]);
eq("span: no Ctrl, down = none", holdSpan({ ...HE(), dir: "down" }, false, BAR), null);
eq("span: no Ctrl, no bar = none", holdSpan(HE(), false, null), null);
eq("span: no Ctrl, bar outside the shared edge = none", holdSpan({ ...HE(), x1: 2000 }, false, BAR), null);
eq("span: Ctrl = the whole edge", [holdSpan(HE(), true, BAR), holdSpan({ ...HE(), dir: "down" }, true, null)], [[640, 2560], [640, 2560]]);
eq("span: let through = none", holdSpan({ ...HE(), dir: null }, true, BAR), null);
print("test-logic hold: all passed");

// Ctrl-linked resize
import { grabSides, linkedStep } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
import { call } from "../nero-tiling/nero-tiling@LudaLunizz/nero.js";
eq("grabSides E", grabSides("RESIZING_E"), ["right", null]);
eq("grabSides NW", grabSides("RESIZING_NW"), ["left", "top"]);
eq("grabSides move", grabSides("MOVING"), null);
eq("grabSides keyboard", grabSides("KEYBOARD_RESIZING_E"), null);
const L0 = R(0, 0, 1000, 1000), R0 = R(1000, 0, 1000, 1000), far = R(0, 1200, 500, 200);
const gz = { top: 0, bottom: 0, left: 0, right: 0 };
const linked = call("linkedFind", L0, null, "right", [R0, far], gz);
eq("linkedFind finds the right neighbour only", linked, [{ i: 0, v: null, h: "left" }]);
eq("linkedStep: neighbour's left edge follows", linkedStep(linked, [R0, far], L0, R(0, 0, 1300, 1000), "right", null), [R(1300, 0, 700, 1000)]);
print("test-logic linked: all passed");

// move window with the keyboard
import { tileOf, nextTile, enteringTile } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
// Q: 0 top-left, 1 top-right, 2 bottom-left, 3 bottom-right (2000 x 1000)
eq("tileOf exact", tileOf(Q, Q[3]), 3);
eq("tileOf loose window", tileOf(Q, R(100, 100, 300, 300)), -1);
eq("nextTile right", nextTile(Q, 0, "right"), 1);
eq("nextTile down", nextTile(Q, 1, "down"), 3);
eq("nextTile left at the edge", nextTile(Q, 0, "left"), -1);
eq("nextTile up at the edge", nextTile(Q, 0, "up"), -1);
const cols = tileRects({ tiles: [{ x: 0, y: 0, width: 0.22, height: 1 }, { x: 0.22, y: 0, width: 0.56, height: 1 }, { x: 0.78, y: 0, width: 0.22, height: 0.5 }, { x: 0.78, y: 0.5, width: 0.22, height: 0.5 }] }, A);
eq("nextTile from the wide middle into the split column picks the closer row", nextTile(cols, 1, "right"), 2);
eq("enteringTile from the left, lower half", enteringTile(Q, "right", 900), 2);
eq("enteringTile from the right, upper half", enteringTile(Q, "left", 100), 1);
eq("enteringTile going up lands on the bottom row", enteringTile(Q, "up", 1800), 3);
print("test-logic keyboard: all passed");

// tray: picking a layout
import { withSelected } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
eq("withSelected replaces", withSelected([["a", "b"]], 0, 1, "c"), [["a", "c"]]);
eq("withSelected new workspace row copies workspace 0", withSelected([["a", "b"]], 2, 0, "c"), [["a", "b"], [], ["c"]]);
// monitor 1 had no pick: it keeps falling back to the first layout, not to c
eq("withSelected new monitor", withSelected([["a"]], 0, 2, "c"), [["a", "", "c"]]);
eq("withSelected fresh install", withSelected([], 0, 1, "B"), [["", "B"]]);
eq("withSelected fresh install: monitor 0 keeps the first layout", layoutFor(L, withSelected([], 0, 1, "rows"), 0, 0).id, "half");
eq("layoutFor: an empty pick falls back to workspace 0", layoutFor(L, [["rows"], [""]], 1, 0).id, "rows");
const before = [["a", "b"]];
withSelected(before, 0, 0, "z");
eq("withSelected leaves its input alone", before, [["a", "b"]]);
print("test-logic tray: all passed");

// layout editor model
import { splitTile, removeTile, moveLine, piecesToMove } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
const one = [{ x: 0, y: 0, width: 1, height: 1, groups: [] }];
const two = splitTile(one, 0, 0.4, /* vertical = */ true);
eq("split vertical", two.map((t) => [t.x, t.width, t.groups]), [[0, 0.4, [1]], [0.4, 0.6, [1]]]);
eq("split at the edge does nothing", splitTile(one, 0, 0.0001, /* vertical = */ true).length, 1);
const three = splitTile(two, 1, 0.5, /* vertical = */ false);
eq("split horizontal gets a new group", three.map((t) => [t.x, t.y, t.width, t.height, t.groups]), [[0, 0, 0.4, 1, [1]], [0.4, 0, 0.6, 0.5, [1, 2]], [0.4, 0.5, 0.6, 0.5, [1, 2]]]);
eq("remove: the lower right tile goes to its upper neighbour", removeTile(three, 2).map((t) => [t.x, t.y, t.width, t.height]), [[0, 0, 0.4, 1], [0.4, 0, 0.6, 1]]);
eq("remove: the left tile has no single neighbour lining up", removeTile(three, 0).length, 3);
eq("remove the last tile: no", removeTile(one, 0).length, 1);
const ch = call("pickChain", two, 0.41, 0.5, 1000, 1000, 20);
eq("pickChain finds the line", [ch.vertical, ch.c], [true, 0.4]);
eq("moveLine", moveLine(two, ch, ch.segments, 0.7).map((t) => [t.x, t.width]), [[0, 0.7], [0.7, 0.30000000000000004]]);
eq("moveLine clamps", moveLine(two, ch, ch.segments, 0.999).map((t) => [t.x, t.width])[1], [0.97, 0.030000000000000027]);
// a line in two pieces: |a|b| over |c|d| with the middle lines not joined
const grid = [{ x: 0, y: 0, width: 0.5, height: 0.5, groups: [1] }, { x: 0.5, y: 0, width: 0.5, height: 0.5, groups: [1] }, { x: 0, y: 0.5, width: 0.5, height: 0.5, groups: [2] }, { x: 0.5, y: 0.5, width: 0.5, height: 0.5, groups: [2] }];
const vch = call("pickChain", grid, 0.5, 0.8, 1000, 1000, 20);
eq("two pieces", vch.segments.length, 2);
eq("not joined: only the lower piece moves", moveLine(grid, vch, piecesToMove(vch, /* attached = */ false, 0.8), 0.6).map((t) => t.width), [0.5, 0.5, 0.6, 0.4]);
eq("joined: both move", moveLine(grid, vch, piecesToMove(vch, /* attached = */ true, 0.8), 0.6).map((t) => t.width), [0.6, 0.4, 0.6, 0.4]);
print("test-logic editor: all passed");

// full layout + back to the layout (Super+R)
import { withFull, retileAssign, FULL } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
eq("withFull adds the one-tile layout", withFull(L).map((l) => l.id), ["half", "rows", "Full"]);
eq("withFull keeps a list that has one", withFull([half, FULL]).length, 2);
eq("withFull: id Full already used by another layout", withFull([{ ...half, id: "Full" }]).at(-1).id, "Full screen");
eq("withFull on no layouts", withFull([]).map((l) => l.id), ["Full"]);
const H = tileRects(half, R(0, 0, 2000, 1000));
eq("retile: windows keep the tile they mostly cover", retileAssign(H, [R(1100, 50, 800, 900), R(10, 10, 900, 900)]), [1, 0]);
eq("retile: two in one tile, the other free tile is used", retileAssign(H, [R(0, 0, 1000, 1000), R(100, 100, 500, 500)]), [0, 1]);
eq("retile: more windows than tiles stack by centre", retileAssign(H, [R(0, 0, 1000, 1000), R(1000, 0, 1000, 1000), R(1500, 400, 200, 200)]), [0, 1, 1]);
eq("retile: one-tile layout takes them all", retileAssign(tileRects(FULL, R(0, 0, 1024, 600)), [R(0, 0, 500, 600), R(500, 0, 524, 600)]), [0, 0]);
eq("retile: no tiles", retileAssign([], [R(0, 0, 9, 9)]), [-1]);
eq("retile: window off every tile takes a free one", retileAssign(H, [R(5000, 0, 10, 10)]), [0]);
print("test-logic retile: all passed");

// layout list: new, reorder, save
import { newLayout, moveLayout, withLayout } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
const nl = newLayout(L, () => 0.5);
eq("new layout: 8-digit id, 30/70 side by side", [nl.id, nl.tiles.map((t) => [t.x, t.width])], ["55000000", [[0, 0.3], [0.3, 0.7]]]);
let calls = 0;
eq("new layout: an id already taken is drawn again", newLayout([{ id: "55000000" }], () => (calls++ ? 0.1 : 0.5)).id, "19000000");
eq("move right", moveLayout(L, 0, 1).map((l) => l.id), ["rows", "half"]);
eq("move past the end: same", moveLayout(L, 1, 1).map((l) => l.id), ["half", "rows"]);
eq("save an edited layout in place", withLayout(L, { id: "half", tiles: [] }).map((l) => [l.id, l.tiles.length]), [["half", 0], ["rows", L[1].tiles.length]]);
eq("save a new layout at the end", withLayout(L, nl).map((l) => l.id), ["half", "rows", "55000000"]);
print("test-logic layout list: all passed");

import { onScreen, withScreen } from "../nero-tiling/nero-tiling@LudaLunizz/logic.js";
const S = ["DP-1", "HDMI-1"];
const tall = { ...rows, screens: ["HDMI-1"] };
eq("onScreen: no list = every screen", onScreen([half, tall], "DP-1").map((l) => l.id), ["half"]);
eq("onScreen: listed screen", onScreen([half, tall], "HDMI-1").map((l) => l.id), ["half", "rows"]);
eq("onScreen: nothing left -> all", onScreen([tall], "DP-1").map((l) => l.id), ["rows"]);
eq("withScreen off from all", withScreen([half], "half", "DP-1", /* on = */ false, S)[0].screens, ["HDMI-1"]);
eq("withScreen back on all drops the list", withScreen([tall], "rows", "DP-1", /* on = */ true, S)[0].screens, undefined);
eq("withScreen last screen stays", withScreen([tall], "rows", "HDMI-1", /* on = */ false, S)[0].screens, ["HDMI-1"]);
eq("withScreen other layouts untouched", withScreen([half, tall], "rows", "DP-1", /* on = */ true, S)[0], half);
print("test-logic screens: all passed");
