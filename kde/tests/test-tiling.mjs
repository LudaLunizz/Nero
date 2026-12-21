// tiling.mjs (and nero-tiling's logic.js through it) against fake KWin windows and
// tiles: auto-tiling takes the first free tile, retile fills every tile, fill free
// space grows up to the other window. main() gives "OK n" or "FAIL ...".
import * as tiling from "../nero-kwin/contents/code/tiling.mjs";

const out = { name: "A" }, desk = { id: "d1" };
const R = (x, y, width, height) => ({ x: x, y: y, width: width, height: height });
const WA = R(0, 0, 1200, 800);

function setup(frames, padding) {
  const leaf = (r) => ({
    tiles: [], absoluteGeometry: r, got: [],
    manage(w) { w.tile = this; this.got.push(w); return true; },
    unmanage(w) { w.tile = null; return true; },
  });
  const tiles = [leaf(R(0, 0, 400, 800)), leaf(R(400, 0, 400, 800)), leaf(R(800, 0, 400, 800))];
  const root = { tiles: [{ tiles: [tiles[0], tiles[1]] }, tiles[2]], padding: padding }; // nested: layout order kept
  const wins = frames.map((f) => ({
    normalWindow: true, transient: false, skipTaskbar: false, resizeable: true, minimized: false,
    maximizeMode: 0, fullScreen: false, deleted: false, output: out, desktops: [desk], onAllDesktops: false,
    tile: null, frameGeometry: f, setMaximize() {},
  }));
  const env = {
    areas: { maximize: 2 },
    workspace: {
      currentDesktop: desk, currentDesktopForScreen: () => desk, rootTile: () => root,
      stackingOrder: wins, screenAt: () => out, cursorPos: { x: 10, y: 10 }, activeWindow: wins[wins.length - 1],
      clientArea: () => WA,
    },
  };
  const helpers = {
    rect: (r) => R(r.x, r.y, r.width, r.height),
    windows: () => wins,
    setFrame: (w, r) => { w.frameGeometry = r; },
  };
  let auto = true;
  tiling.start(env, helpers, () => ({ autoTile: auto }));
  return { tiles: tiles, wins: wins, setAuto: (v) => { auto = v; } };
}

export function main() {
  const fails = [];
  let n = 0;
  const check = (name, ok) => { n++; if (!ok) fails.push(name); };

  // the left tile is taken: a new window goes into the middle one
  let s = setup([R(0, 0, 400, 800), R(300, 200, 500, 300)]);
  tiling.added(s.wins[1]);
  check("added takes the first free tile", s.wins[1].tile === s.tiles[1]);

  s = setup([R(0, 0, 400, 800), R(300, 200, 500, 300)]);
  s.setAuto(false);
  tiling.added(s.wins[1]);
  check("auto-tiling off leaves it", s.wins[1].tile === null);

  s = setup([R(0, 0, 400, 800), R(300, 200, 500, 300)]);
  s.wins[1].maximizeMode = 3;
  tiling.added(s.wins[1]);
  check("a maximized window is left alone", s.wins[1].tile === null);

  // three windows piled up: each gets its own tile
  s = setup([R(10, 10, 300, 300), R(820, 20, 300, 300), R(420, 30, 300, 300)]);
  tiling.retile();
  const got = s.wins.map((w) => s.tiles.indexOf(w.tile));
  check(`retile gives every window its own tile (${got})`, got.join() === "0,2,1");

  // the right window grows left up to the left one and over the whole height
  s = setup([R(0, 0, 400, 800), R(900, 300, 200, 200)]);
  tiling.fill();
  const f = s.wins[1].frameGeometry;
  check(`fill grows up to the other window (${JSON.stringify(f)})`, f.x === 400 && f.y === 0 && f.width === 800 && f.height === 800);

  // with KWin's tile padding 4: 8 px to the other window, 4 px to the screen edge
  s = setup([R(0, 0, 400, 800), R(900, 300, 200, 200)], 4);
  tiling.fill();
  const g = s.wins[1].frameGeometry;
  check(`fill keeps the tile gaps (${JSON.stringify(g)})`, g.x === 408 && g.y === 4 && g.width === 788 && g.height === 792);

  tiling.stop();
  return fails.length ? `FAIL ${fails.join("; ")}` : `OK ${n}`;
}
