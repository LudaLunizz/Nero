// Nero on KDE: the top-edge hold for window moves, without KWin.
//
// On GNOME a pointer barrier stops the pointer on the edge. A KWin script can
// neither stop the pointer nor keep a window on one screen while the pointer is
// on another (KWin puts it back under the pointer on each commit of the app).
// So the hold here says where the window lands: where it would be had the
// pointer stopped on the edge row (KWin's proposal moved back by the pointer's
// overshoot). kwin.mjs outlines that spot during the drag and puts the window
// there on drop; KWin's own edge barrier gives the pointer its pause.
//
// Rules (user, 20 Dec): only a top edge that one screen shares with a screen
// above it holds; side edges never do.
//  - shut (KDE's stand-in for holding Ctrl): going up, the whole shared edge
//    stays shut; coming down it holds once.
//  - plain: only the layout bar (its span on the lower screen) holds, only
//    going up, once.
// Once: pull the pointer back 10 px and the next push goes through. On KDE a
// push of `resist` px past the edge also goes through, so a window never stays
// behind while the pointer is far away on the other screen. Once the pointer
// is 10 px past an edge it holds again the other way.

const BAND = 10;

// Every top edge a screen shares with a screen above it: [{y, x1, x2}], y =
// the lower screen's top row.
export function holdEdges(screens) {
  const out = [];
  screens.forEach((b, i) => screens.forEach((u, j) => {
    if (i === j || b.y !== u.y + u.height) return;
    const x1 = Math.max(u.x, b.x), x2 = Math.min(u.x + u.width, b.x + b.width);
    if (x2 > x1) out.push({ y: b.y, x1: x1, x2: x2 });
  }));
  return out;
}

// A drag's hold state, from the screens and the window's frame at drag start.
// The side is the window's (its centre), not the pointer's: KWin starts a move
// only after a few px, so the pointer may already be across when it does.
export function holdBegin(screens, f) {
  const cy = f.y + f.height / 2;
  return {
    edges: holdEdges(screens).map((e) => Object.assign(e, { from: cy < e.y ? "above" : "below", through: false, held: false })),
    rect: null, // the frame the hold forced last, or null
    edge: null, // the edge holding now
  };
}

// Where edge e blocks now, [x1, x2] or null. bar: the layout bar's span on the
// lower screen ([x1, x2]) or null.
export function blockSpan(e, shut, bar) {
  if (shut) return [e.x1, e.x2];
  if (e.from !== "below" || !bar) return null;
  const x1 = Math.max(e.x1, bar[0]), x2 = Math.min(e.x2, bar[1]);
  return x2 > x1 ? [x1, x2] : null;
}

// One drag step. g: KWin's proposed frame, p: the pointer, o: {shut, bar,
// resist}. Returns the frame to force, or null to keep KWin's.
export function holdStep(d, g, p, o) {
  const resist = o.resist ?? 100;
  let dy = 0, edge = null;
  for (const e of d.edges) {
    const up = e.from === "below";
    const row = up ? e.y : e.y - 1; // the last row on the approach side
    const over = up ? row - p.y : p.y - row; // px past the row, > 0 once across
    const span = blockSpan(e, o.shut, o.bar ?? null);
    const closed = o.shut && up; // shut going up: no way through
    if (over <= 0) {
      // back on the approach side: a pull-back of BAND px opens a once-hold
      if (e.held && -over >= BAND && !closed) e.through = true;
      if (-over >= BAND) e.held = false;
      continue;
    }
    const blocks = !e.through && span && p.x >= span[0] && p.x <= span[1];
    if (blocks && (closed || over < resist)) {
      e.held = true;
      if (!edge) { edge = e; dy = up ? over : -over; }
      continue;
    }
    if (blocks) e.through = true; // pushed through the resistance
    e.held = false;
    if (over >= BAND) Object.assign(e, { from: up ? "above" : "below", through: false });
  }
  d.edge = edge;
  d.rect = dy ? { x: g.x, y: g.y + dy, width: g.width, height: g.height } : null;
  return d.rect;
}
