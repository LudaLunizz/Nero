// Nero core on KDE: the same call(fn, ...args) as GNOME's core/js/nero.js, but
// the functions are the plain-JS ports in core-tiling.mjs and core-model.mjs
// (KWin's JS engine has no WebAssembly). Errors read as on GNOME.
import { fns as tiling } from "./core-tiling.mjs";
import { fns as model } from "./core-model.mjs";

const fns = Object.assign({}, tiling, model);

export function call(fn, ...args) {
  const f = fns[fn];
  if (!f) throw new Error(`nero core: ${fn}: unknown function`);
  try {
    return f(...args);
  } catch (err) {
    throw new Error(`nero core: ${fn}: ${err && err.message ? err.message : err}`);
  }
}

// Plain {x, y, width, height} from anything rect-like (QML rects are live).
export const plainRect = (r) => (r ? { x: r.x, y: r.y, width: r.width, height: r.height } : r);
export const plainRects = (rs) => rs.map(plainRect);
