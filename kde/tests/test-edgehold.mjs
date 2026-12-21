// Edge-hold logic: runs in node and in Qt's V4 (kde/tests/run.sh). main() -> "OK n" | "FAIL ...".
import { holdEdges, holdBegin, holdStep } from "../nero-kwin/contents/code/edgehold.mjs";

const U = { x: 0, y: 0, width: 1920, height: 1080 }, B = { x: 0, y: 1080, width: 1920, height: 1080 };
const win = (y) => ({ x: 600, y: y, width: 800, height: 600 }); // KWin's proposal: titlebar grab 20 px under the pointer
const at = (x, y) => ({ x: x, y: y });

export function main() {
  let n = 0;
  const fails = [];
  const eq = (name, got, want) => {
    n++;
    if (JSON.stringify(got) !== JSON.stringify(want)) fails.push(`${name}: got ${JSON.stringify(got)} want ${JSON.stringify(want)}`);
  };
  // drive a drag along pointer ys at x; returns the forced y (or null) per step
  const drag = (o, x, ys, start) => {
    const d = holdBegin([U, B], win((start ?? ys[0]) - 20));
    return ys.map((y, i) => { const r = holdStep(d, win(y - 20), at(x, y), typeof o === "function" ? o(y, i) : o); return r && r.y; });
  };

  eq("edges: one screen above another", holdEdges([U, B]), [{ y: 1080, x1: 0, x2: 1920 }]);
  eq("edges: side by side never hold", holdEdges([U, { x: 1920, y: 0, width: 1920, height: 1080 }]), []);
  eq("edges: partial overlap", holdEdges([{ x: 0, y: 0, width: 1000, height: 500 }, { x: 600, y: 500, width: 1920, height: 1080 }]), [{ y: 500, x1: 600, x2: 1000 }]);

  eq("plain, no bar: free going up", drag({}, 900, [1300, 1081, 1000, 500]), [null, null, null, null]);
  eq("shut going up: held, never through", drag({ shut: true }, 900, [1300, 1081, 1000, 500, 1200]), [null, null, 1060, 1060, null]);
  eq("bar: held, then pushed through past resist", drag({ bar: [800, 1100] }, 900, [1300, 1050, 990, 970, 900]), [null, 1060, 1060, null, null]);
  eq("bar: beside it is free", drag({ bar: [800, 1100] }, 100, [1300, 1050, 900]), [null, null, null]);
  eq("bar: pull back 10 px, next push goes through", drag({ bar: [800, 1100] }, 900, [1300, 1050, 1095, 1050]), [null, 1060, null, null]);
  eq("bar: pull back 5 px keeps holding", drag({ bar: [800, 1100] }, 900, [1300, 1050, 1085, 1050]), [null, 1060, null, 1060]);
  eq("plain coming down is free", drag({ bar: [800, 1100] }, 900, [500, 1079, 1200], 500), [null, null, null]);
  eq("shut coming down: once, through past resist", drag({ shut: true }, 900, [500, 1100, 1150, 1300], 500), [null, 1059, 1059, null]);
  eq("shut coming down: pull back then through", drag({ shut: true }, 900, [500, 1100, 1060, 1100], 500), [null, 1059, null, null]);
  eq("shut switched on mid-drag", drag((y) => ({ shut: y < 1100 }), 900, [1300, 1150, 1050, 900]), [null, null, 1060, 1060]);
  eq("shut after going through does not pull back", drag((y) => ({ shut: y < 1000 }), 900, [1300, 1050, 990, 900]), [null, null, null, null]);
  // through, then 10 px past: the edge holds again the other way (shut coming back down holds once)
  eq("after going through it holds the other way", drag((y, i) => ({ bar: [800, 1100], shut: i >= 3 }), 900, [1300, 900, 500, 1100]), [null, null, null, 1059]);
  // KWin starts the move a few px late: the pointer may already be across the edge
  eq("window below, pointer already across at start", drag({ shut: true }, 900, [1070, 1050], 1095), [1060, 1060]);
  return fails.length ? "FAIL " + fails.join("\n") : "OK " + n;
}
