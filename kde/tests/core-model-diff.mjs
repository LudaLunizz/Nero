// Differential test: kde/nero-kwin/contents/code/core-model.mjs against the Rust
// core it ports (nero_core.wasm, called through the same JSON ABI as core/js/nero.js).
// Seeded random inputs for every ko*/ly*/api* function, whole nero-layout sessions
// (start, saves, a login, a restore with windows appearing one by one, claim, place,
// restack, missing apps, launch plan, restore-now, end) where the wasm's model feeds
// the next wasm step and the JS model the next JS step, damaged and hand-edited
// layout files, and a sweep of title words over Unicode. Results compared exactly
// (-0 too, key order free), errors by message. Node 22:
//   node kde/tests/core-model-diff.mjs [seed]      (NERO_WASM=path to pick the wasm)
import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { fileURLToPath } from "node:url";
import { fns, internals } from "../nero-kwin/contents/code/core-model.mjs";

const WASM = process.env.NERO_WASM || `${homedir()}/.cache/nero-kde/wasm/nero_core.wasm`;
const N = 2000; // random cases per function
const SESSIONS = 400;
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

// serde_json (without float_roundtrip) may read a long fraction 1 ulp off; the JS
// port gets the exact JS number. To compare the logic, the port is fed the numbers
// as the wasm read them (echoed through apiMonitors, which returns the work areas
// as read). The same reading is the port's own (readNumber, for the layout file):
// it must agree with the echo. A fraction the wasm reads as a whole number cannot be
// given to the port (JS has no 1.0 apart from 1): such a case is skipped.
const SKIP = Symbol("skip");
const parsed = new Map();
let parseAll = 0, parseOff = 0, readerOff = 0, readerFirst = null;
const isJsonInt = (v) => Number.isInteger(v) && v > -9223372036854775808 && v < 18446744073709551616;
function canon(v) {
  const nums = [];
  const walk = (x) => {
    if (typeof x === "number") {
      if (isFinite(x) && !isJsonInt(x) && !parsed.has(x) && !nums.includes(x)) nums.push(x);
    } else if (x && typeof x === "object") Object.values(x).forEach(walk);
  };
  walk(v);
  for (let i = 0; i < nums.length; i += 256) {
    const q = nums.slice(i, i + 256);
    const mons = [];
    for (let k = 0; k < q.length; k += 4) mons.push({ connector: null, workArea: { x: q[k], y: q[k + 1] ?? 0, width: q[k + 2] ?? 0, height: q[k + 3] ?? 0 } });
    const r = wasm("apiMonitors", [mons, 0]).ok;
    q.forEach((x, k) => {
      const wa = r[k >> 2].workArea, p = [wa.x, wa.y, wa.width, wa.height][k & 3];
      parsed.set(x, p);
      parseAll++;
      if (!Object.is(p, x)) parseOff++;
      const mine = internals.readNumber(String(x), 0)[0].f;
      if (!Object.is(mine, p)) {
        readerOff++;
        readerFirst ??= `${x}: wasm read ${p}, readNumber ${mine}`;
      }
    });
  }
  let skip = false;
  const map = (x) => {
    if (typeof x === "number") {
      if (!parsed.has(x)) return x;
      const p = parsed.get(x);
      if (isJsonInt(p)) skip = true;
      return p;
    }
    if (Array.isArray(x)) return x.map(map);
    if (x && typeof x === "object") {
      const o = {};
      for (const k of Object.keys(x)) o[k] = map(x[k]);
      return o;
    }
    return x;
  };
  const out = map(v);
  return skip ? SKIP : out;
}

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
const size = (a, b) => (chance(0.06) ? pick([0, -num(1, 200), 0.5, 1e-9, 1e300]) : num(a, b));
const randRect = (wa) => R(num(wa.x - 300, wa.x + wa.width + 100), num(wa.y - 300, wa.y + wa.height + 100), size(1, wa.width), size(1, wa.height));
const AREAS = [
  R(0, 0, 1920, 1080), R(0, 32, 2560, 1408), R(0, 0, 2560, 1440), R(-2560, 0, 2560, 1440), R(1920, -1080, 1920, 1080),
  R(0, 1440, 1080, 1920), R(3840.5, 2160, 1280.25, 720.75), R(-1280, 4000, 1280, 1024), R(0, 0, 1000, 600), R(1080, 1120, 2560, 1392),
];
const area = () => (chance(0.1) ? R(num(-4000, 4000), num(-2000, 6000), size(200, 4000), size(200, 3000)) : pick(AREAS));

const APPS = ["brave-browser.desktop", "org.kde.dolphin.desktop", "org.kde.konsole.desktop", "firefox.desktop", "code.desktop", "org.kde.kate.desktop", "steam.desktop", "a.desktop"];
const app = () => (chance(0.04) ? pick([null, "", undefined]) : pick(APPS));
const CONNECTORS = ["DP-1", "DP-2", "DP-3", "HDMI-A-1", "HDMI-2", "eDP-1", "Virtual-1"];
const conn = () => (chance(0.04) ? pick([null, ""]) : pick(CONNECTORS));
const WORDS = ["GitHub", "Nero", "Brave", "Inbox", "Mail", "Downloads", "Pull", "requests", "New", "Tab", "Kate", "Untitled", "Konsole", "dolphin", "Café", "naïve",
  "Straße", "日本語", "Ελληνικά", "ΣΟΦΟΣ", "ΟΔΥΣΣΕΥΣ", "σοφός", "İstanbul", "ǅemal", "x²", "Ⅻ", "١٢٣", "a\u0301b", "😀", "𝐀𝐁", "ﬁle", "ß", "ΣΣ", "Σ", "ʰΣ", "AΣʰ",
  "README.md", "main.rs", "2026", "v0.2.38", "user@host", "~/project", "Ⓐ", "ª", "ǈ", "ꞵ", "\u{1E900}", "\u{10400}x"];
const SEPS = [" ", " - ", " — ", " | ", " · ", ": ", "/", "\t", "  ", "(", ")", ", ", "\n", "\u00a0", "\u200b", "_", "-", "."];
const randChar = () => {
  for (;;) {
    const cp = chance(0.7) ? int(0x20, 0xffff) : int(0x10000, 0x10ffff);
    if (cp < 0xd800 || cp > 0xdfff) return String.fromCodePoint(cp);
  }
};
function title() {
  if (chance(0.05)) return pick(["", " ", "-", "\u0000", '"quoted"', "back\\slash", "\u0007bell\u001f", "\u2028"]);
  let t = "";
  for (let n = int(1, 5); n > 0; n--) t += (t ? pick(SEPS) : "") + (chance(0.1) ? randChar() + randChar() : pick(WORDS));
  return t;
}
// window ids and run numbers: small, sometimes large (u64 in Rust, exact in JS up to 2^53)
const id = () => (chance(0.9) ? int(1, 40) : pick([0, 4294967297, 2 ** 53, int(1, 1e9)]));

const randMonitors = (lo = 0, hi = 4) => {
  const n = int(lo, hi);
  const out = [];
  for (let i = 0; i < n; i++) out.push({ connector: chance(0.9) ? CONNECTORS[(i + int(0, 1)) % CONNECTORS.length] : conn(), workArea: area() });
  return out;
};
const maybe = (o, k, v, p = 0.9) => {
  if (chance(p)) o[k] = v;
  return o;
};
function randSnapWin(mons) {
  const m = mons.length && chance(0.95) ? int(0, mons.length - 1) : int(-1, 3);
  const wa = mons[m]?.workArea ?? area();
  const w = { monitor: m, frame: randRect(wa), workArea: chance(0.95) ? wa : R(0, 0, 0, 0) };
  maybe(w, "app", app());
  maybe(w, "normal", chance(0.9));
  maybe(w, "skipTaskbar", chance(0.05));
  maybe(w, "transient", chance(0.05));
  maybe(w, "title", title());
  maybe(w, "connector", mons[m]?.connector ?? null);
  maybe(w, "onAll", chance(0.1));
  maybe(w, "workspace", chance(0.1) ? null : int(0, 5));
  for (const k of ["maximized", "fullscreen", "minimized", "above"]) maybe(w, k, chance(0.1));
  return w;
}
const shareNum = () => pick([0, 0.5, 0.25, 0.3333, 1, rnd(), Math.round(rnd() * 10000) / 10000, -0.1, 1.2, 1e-7, 0.1 + 0.2]);
function randEntry() {
  return {
    app: chance(0.97) ? pick(APPS) : "",
    title: title(),
    connector: conn(),
    spot: chance(0.9) ? { fx: shareNum(), fy: shareNum(), fw: shareNum(), fh: shareNum() } : null,
    workspace: pick([-1, 0, 1, 2, 5, 9]),
    sticky: chance(0.1),
    maximized: chance(0.2),
    fullscreen: chance(0.1),
    minimized: chance(0.1),
    above: chance(0.1),
  };
}
function randModel() {
  const m = {};
  maybe(m, "lastWritten", chance(0.5) ? null : title(), 0.5);
  maybe(m, "lastCount", int(0, 6), 0.7);
  maybe(m, "pendingShrink", chance(0.5) ? null : title(), 0.3);
  maybe(m, "run", int(0, 5), 0.8);
  maybe(m, "claimed", Array.from({ length: int(0, 5) }, id), 0.7);
  if (chance(0.75)) {
    const saved = Array.from({ length: int(0, 6) }, randEntry);
    const r = { run: chance(0.8) ? m.run ?? 0 : int(0, 5), saved };
    maybe(r, "used", Array.from({ length: Math.max(0, saved.length + int(-2, 1)) }, () => chance(0.3)), 0.9);
    if (saved.length) maybe(r, "came", saved.map((_, i) => i).filter(() => chance(0.2)), 0.3);
    maybe(r, "placed", Array.from({ length: int(0, 4) }, () => [id(), int(0, saved.length + 1)]), 0.9);
    m.restore = r;
  } else maybe(m, "restore", null, 0.5);
  return m;
}

// --- layout files: written ones, hand-edited ones, damaged ones ---
const raw = (t) => ({ raw: t });
function emit(v, ind) {
  if (v && v.raw !== undefined) return v.raw;
  const nl = ind === undefined ? "" : "\n" + ind, inner = ind === undefined ? undefined : ind + "  ";
  if (Array.isArray(v)) return v.length ? "[" + v.map((x) => (nl ? nl + "  " : "") + emit(x, inner)).join(",") + nl + "]" : "[]";
  if (v && typeof v === "object")
    return "{" + Object.keys(v).map((k) => (nl ? nl + "  " : "") + JSON.stringify(k) + (nl ? ": " : ":") + emit(v[k], inner)).join(",") + nl + "}";
  return JSON.stringify(v) ?? "null";
}
const FLOATS = ["0", "-0", "0.0", "-0.0", "0.5", "1", "1.0", "1e0", "1E-1", "2.5e-1", "0.1000000000000000055511151231257827021181583404541015625",
  "123456789012345678901234567890", "1e-400", "5e-324", "1.7976931348623157e308", "0.30000000000000004", "1e16", "1e15", "0.00001", "0.000001",
  "18446744073709551615", "18446744073709551616", "-9223372036854775808", "-9223372036854775809", "1844674407370955161.5", "99999999999999999999.9",
  "3.14159265358979323846264338327950288", "1e400", "-1e400", "0e999999999999", "1e-99999999999", "1.5e+3", "12345678901234567890123e-30"];
const randFloatText = () => {
  if (chance(0.5)) return pick(FLOATS);
  let t = (chance(0.2) ? "-" : "") + (chance(0.3) ? "0" : String(int(1, 9)) + Array.from({ length: int(0, 24) }, () => int(0, 9)).join(""));
  if (chance(0.7)) t += "." + Array.from({ length: int(1, 25) }, () => int(0, 9)).join("");
  if (chance(0.3)) t += pick(["e", "E"]) + pick(["", "+", "-"]) + int(0, 330);
  return t;
};
const WS_TOKENS = ["2", "2.0", "1.5", "-3", "-0", "1e2", "999999999999999", "1000000000000000", "1e15", "9007199254740991", "1e15", '"2"', "true", "null", "[]", "0", "-1"];
const JUNK_TOKENS = ["5", '"x"', "true", "false", "null", "[]", "{}", "[1,2]", '{"fx":1}', "1.5", "-0", '""'];
function fileValue(entries, savedAt) {
  return { version: 1, saved: savedAt, windows: entries.map((e) => Object.assign({}, e)) };
}
// hand edits on a file value: wrong types, odd numbers, missing fields, junk entries
function handEdit(f) {
  for (let n = int(1, 4); n > 0; n--) {
    const ws = Array.isArray(f.windows) ? f.windows : [];
    const e = ws.length && ws[0].raw === undefined ? pick(ws.filter((x) => x.raw === undefined)) : null;
    switch (int(0, 13)) {
      case 0: if (e && e.spot) e.spot[pick(["fx", "fy", "fw", "fh"])] = raw(randFloatText()); break;
      case 1: if (e) e.workspace = raw(pick(WS_TOKENS)); break;
      case 2: if (e) e[pick(["app", "title", "connector", "spot", "sticky", "maximized", "above", "minimized", "fullscreen"])] = raw(pick(JUNK_TOKENS)); break;
      case 3: if (e) delete e[pick(["app", "title", "connector", "spot", "workspace", "sticky"])]; break;
      case 4: ws.splice(int(0, ws.length), 0, raw(pick(JUNK_TOKENS))); break;
      case 5: f.version = raw(pick(["1", "1", "1.0", '"1"', "2", "0", "-1", "1e0", "true", "null", "10"])); break;
      case 6: f.saved = raw(pick(['"x"', "5", "null", '"2026-12-21T06:00:00.000Z"'])); break;
      case 7: if (e) e.title = pick(["\u00e9t\u00e9", "\\u00e9", "Tab \\ud83d\\ude00", "x"]); break;
      case 8: if (e) e.extra = raw(pick(["[[[[1]]]]", '{"a":{"b":null}}', '"\\u0041"'])); break;
      case 9: if (e) e.spot = raw(pick(["null", "[0,0,1,1]", '{"fx":0,"fy":0,"fw":1}', '{"fx":0,"fy":0,"fw":1,"fh":1,"x":2}'])); break;
      case 10: if (ws.length) ws.push(Object.assign({}, pick(ws))); break; // a duplicate
      case 11: if (e) e.app = pick(APPS); break; // duplicate app classes
      case 12: if (chance(0.3)) delete f.windows; else if (chance(0.3)) f.windows = raw(pick(["{}", "null", "[]"])); break;
      default: if (e) e.connector = pick(CONNECTORS); break;
    }
  }
  return f;
}
// damage at the text level: truncated, a flipped char, garbage, nesting, escapes
// (toWellFormed: a cut can split an emoji, and text read from a file never holds half of one)
function damageText(t) {
  switch (int(0, 11)) {
    case 0: return t.slice(0, int(0, t.length)).toWellFormed();
    case 1: { const i = int(0, Math.max(0, t.length - 1)); return (t.slice(0, i) + pick(["x", "}", "]", ",", '"', "\\", "\u0001", " ", "0"]) + t.slice(i + 1)).toWellFormed(); }
    case 2: return t + pick(["x", " ", "\n", "}", ",", "\t\r\n"]);
    case 3: return "\ufeff" + t;
    case 4: return t.replace('"app": "', '"app": "dup.desktop", "app": "');
    case 5: { const d = int(124, 129); return t.replace('"windows"', `"deep": ${"[".repeat(d)}${"]".repeat(d)}, "windows"`); } // serde_json stops at 128 levels
    case 6: return t.replace(/"title": "/, '"title": "\\ud800');
    case 7: return t.replace(/"title": "/, '"title": "\\udc00x');
    case 8: return t.replace(/"title": "/, '"title": "\\ud83d\\ude00\\u00e9\\/\\b\\f\\n\\r\\t');
    case 9: return t.replace(/"title": "/, '"title": "\u0001');
    case 10: return t.replace(/: /g, pick([":", " : ", ":\t"])).replace(/\n/g, pick(["", "\r\n", "\n\n"]));
    default: return pick(["", "null", "[]", "{}", "{", '{"version":1}', '{"version":1,"windows":[]}', '{"version":1,"windows":[{"app":"a"}]}', "1", '"text"', '{"version":1,"windows":[{"app":"a"},7,{"title":"no app"},{"app":"b"}]}']);
  }
}
function randFile() {
  const entries = Array.from({ length: int(0, 6) }, randEntry);
  let f = fileValue(entries, pick(["2026-11-27T06:00:00.000Z", "", "x"]));
  if (chance(0.5)) f = handEdit(f);
  let t = emit(f, chance(0.5) ? "" : undefined);
  if (chance(0.3)) t = damageText(t);
  return t;
}

// --- random inputs per function ---
const CLASSES = ["AuthenticationDialog", "KeyringDialog", "NetworkSecretDialog", "ShellMountPasswordDialog", "SomeOtherDialog", "", "authenticationdialog", "ModalDialog"];
const STATS = () => {
  const name = pick(["gnome-shell", "kwin_wayland", "a) b", "x", "(", "é", "a b c"]);
  const fields = ["S", 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, pick(["50000", "5e4", "inf", "-0", "+1", ".5", "1.", "abc", "", "1_0", "١٢", "NaN", "-inf", "1e999", "00012", "12000"]), 21];
  let t = `${int(1, 99999)} (${name})` + pick([" ", " ", "é", "", "  "]) + fields.slice(0, chance(0.9) ? 21 : int(0, 21)).join(" ");
  if (chance(0.1)) t = t.slice(0, int(0, t.length));
  return t;
};
const UPTIMES = () => pick(["560.5 1000.0\n", "100 1", " 12.5 3", "\u00a012\u00a0 1", "\ufeff12 1", "NaN 1", "", "9000 1", "130.0 2", "\u0085119.9\u3000 5", "inf 1", "1e2", "\t\n50"]);
const KIND = ["NORMAL", "DIALOG", "MODAL_DIALOG", "UTILITY", "DOCK", "", "normal", "MENU"];
const ACTS = ["focus", "maximize", "unmaximize", "minimize", "close", "standby", "wake", "kill", "", "Focus", "focus ", "wake\n", "é", "\u0001x"];

const gens = {
  koFit: () => {
    const wa = area();
    const w = { windowType: pick(KIND), monitor: int(-2, 3), frame: randRect(wa), workArea: wa };
    maybe(w, "maximized", chance(0.15), 0.7);
    maybe(w, "fullscreen", chance(0.1), 0.7);
    return [w];
  },
  koPromptBefore: () => [pick(CLASSES), chance(0.5)],
  koPromptAfter: () => [pick(CLASSES), int(-3, 5)],
  koPromptChoices: () => {
    const ms = Array.from({ length: int(0, 6) }, () => {
      const m = { width: pick([1920, 2560, 1440, 1024, 1, 3840]), height: pick([1080, 1440, 2560, 600, 1]), x: pick([0, 0, 1440, 1920, 2560, 3360, -1920, 5]), y: pick([0, 0, 100, -1080, 1440]) };
      maybe(m, "connector", conn(), 0.95);
      maybe(m, "name", pick(["Dell U2415", "", null, "7inch", "LG ÜltraFine"]), 0.7);
      return m;
    });
    const a = [ms];
    if (chance(0.8)) a.push(pick([null, "", ...CONNECTORS]));
    return a;
  },
  lyStart: () => (chance(0.1) ? pick([[], [null]]) : [randFile()]),
  lyAtLogin: () => {
    const a = [chance(0.3), chance(0.3)];
    if (chance(0.9)) a.push(chance(0.1) ? null : STATS());
    if (chance(0.9)) a.push(chance(0.1) ? null : UPTIMES());
    return a;
  },
  lySave: () => {
    const mons = randMonitors();
    const a = [randModel(), Array.from({ length: int(0, 6) }, () => randSnapWin(mons)), { skip: chance(0.3) ? [pick(APPS)] : [], onlyOnPrimary: chance(0.3), primary: int(0, 2) }, chance(0.2), "2026-12-21T06:00:00.000Z"];
    if (chance(0.7)) a.push(chance(0.1) ? null : Array.from({ length: int(0, 6) }, id));
    return a;
  },
  lyRestoreStart: () => [randModel(), chance(0.1) ? null : randFile(), chance(0.3) ? [pick(APPS), pick(APPS)] : [], chance(0.5)],
  lyRestoreEnd: () => {
    const a = [randModel()];
    if (chance(0.7)) a.push(chance(0.3) ? null : int(0, 5));
    return a;
  },
  lyClaim: () => {
    const mons = randMonitors();
    const m = randModel();
    const w = Object.assign({ id: chance(0.3) ? pick(m.claimed ?? [1]) : id() }, randSnapWin(mons));
    if (m.restore?.saved?.length && chance(0.6)) {
      const e = pick(m.restore.saved);
      w.app = e.app;
      w.normal = true;
      w.skipTaskbar = w.transient = false;
      w.title = chance(0.5) ? e.title : title();
    }
    maybe(w, "live", chance(0.9), 0.95);
    if (chance(0.3)) return chance(0.5) ? [m, w] : [m, w, null];
    // every window now, as nero-layout sends it: some placed ones, some of the same app
    const all = [w, ...(m.restore?.placed ?? []).filter(() => chance(0.6)).map((p) => Object.assign({ id: p[0] }, randSnapWin(mons), { live: true })),
      ...Array.from({ length: int(0, 4) }, () => {
        const o = Object.assign({ id: id() }, randSnapWin(mons), { live: chance(0.9) });
        if (m.restore?.saved?.length && chance(0.7)) {
          const e = pick(m.restore.saved);
          Object.assign(o, { app: chance(0.7) ? w.app : e.app, normal: true, skipTaskbar: false, transient: false, title: chance(0.7) ? e.title : title() });
        }
        return o;
      })];
    return [m, w, all];
  },
  lyPlace: () => {
    const m = randModel();
    const mons = randMonitors();
    const r = m.restore;
    const wid = r?.placed?.length && chance(0.8) ? pick(r.placed)[0] : id();
    if (r?.saved?.length && chance(0.5)) for (const e of r.saved) if (chance(0.6)) e.connector = pick(mons)?.connector ?? e.connector;
    const wm = mons.length ? int(-1, mons.length) : -1;
    const w = { id: wid, live: chance(0.95), monitor: wm, frame: randRect(mons[wm]?.workArea ?? area()) };
    maybe(w, "onAll", chance(0.2));
    maybe(w, "workspace", chance(0.1) ? null : int(0, 6));
    for (const k of ["maximized", "anyMaximized", "fullscreen", "minimized", "above"]) maybe(w, k, chance(0.2));
    const a = [m, { window: w, nWorkspaces: pick([0, 1, 2, 3, 4, 10, -1]), monitors: mons }];
    if (chance(0.6)) a.push(chance(0.3) ? null : chance(0.7) ? r?.run ?? 1 : int(0, 6));
    return a;
  },
  lyRestack: () => {
    const m = randModel();
    const placed = m.restore?.placed ?? [];
    const ids = [...placed.map((p) => p[0]), id(), id()];
    const wins = Array.from({ length: int(0, 7) }, () => maybe({ id: pick(ids), monitor: pick([0, 0, 1, 2, -1, 2147483648, -2147483649]), live: chance(0.9) }, "minimized", chance(0.15)));
    return [m, wins, chance(0.8) && placed.length ? pick(placed)[0] : id()];
  },
  lyMissingApps: () => [randModel()],
  lyLaunchPlan: () => {
    const m = randModel();
    const apps = Array.from({ length: int(0, 6) }, () => ({ id: pick(APPS), stopped: chance(0.7), executable: pick([null, "/usr/bin/brave", "brave", "", "/opt/x/", "dolphin", "/usr/bin/konsole", "code"]) }));
    const auto = Array.from({ length: int(0, 4) }, () => {
      const e = { name: pick(["org.kde.dolphin.desktop", "whatever.desktop", "brave-browser.desktop", "x.desktop", ""]) };
      maybe(e, "hidden", chance(0.2), 0.7);
      maybe(e, "enabled", chance(0.8), 0.7);
      maybe(e, "exec", pick([null, "/usr/bin/brave", "dolphin", "", "/opt/", "konsole"]), 0.8);
      return e;
    });
    return [m, chance(0.7) ? m.restore?.run ?? m.run ?? 0 : int(0, 5), apps, auto];
  },
  apiList: () => {
    const mons = randMonitors();
    const wins = Array.from({ length: int(0, 6) }, () => {
      const m = int(-1, mons.length);
      return { id: id(), title: title(), app: app() ?? null, normal: chance(0.85), skipTaskbar: chance(0.1), transient: chance(0.1), monitor: m, frame: randRect(mons[m]?.workArea ?? area()),
        workspace: chance(0.2) ? null : int(0, 4), maximized: chance(0.2), fullscreen: chance(0.1), minimized: chance(0.1), focused: chance(0.2) };
    });
    return [wins, mons];
  },
  apiMonitors: () => [randMonitors(), int(-1, 4)],
  apiPlace: () => {
    const mons = randMonitors();
    const w = { normal: chance(0.9), monitor: int(-1, 3), maximized: chance(0.2), anyMaximized: chance(0.2), fullscreen: chance(0.1), minimized: chance(0.1) };
    const sh = () => pick([0, 0.5, 0.25, 1 / 3, 2 / 3, 1, 0.05, 0.04999, 1.0000005, 1.000002, rnd(), -0.1, Math.round(rnd() * 100) / 100]);
    const spot = { connector: chance(0.9) ? pick(mons)?.connector ?? "DP-1" : pick(["DP-9", "", 'quote"d', "tab\t"]), x: sh(), y: sh(), width: sh(), height: sh() };
    if (chance(0.03)) spot[pick(["x", "y", "width", "height"])] = pick([NaN, Infinity, null]);
    return [w, spot, mons];
  },
  apiAct: () => [chance(0.05) ? pick([5, null, true]) : pick(ACTS)],
};

// malformed arguments: a value of the wrong type, a missing field, an array for a struct
const JUNK = [null, true, false, 0, -1, 1.5, -0.5, 1e21, 2 ** 53, 2 ** 63, 2 ** 64, -(2 ** 63), 4294967296, "x", "", "NORMAL", [], [1, 2], {}, { x: 1 }, NaN, Infinity, -0, 0.1 + 0.2];
function mutate(v) {
  const spots = [];
  const walk = (x) => {
    if (x && typeof x === "object")
      for (const k of Object.keys(x)) {
        spots.push([x, k]);
        walk(x[k]);
      }
  };
  walk(v);
  if (!spots.length) return v;
  const [o, k] = pick(spots);
  switch (int(0, 4)) {
    case 0:
      if (!Array.isArray(o)) delete o[k];
      else o[k] = pick(JUNK);
      break;
    case 1:
      if (o[k] && typeof o[k] === "object" && !Array.isArray(o[k])) o[k] = Object.values(o[k]).slice(0, int(0, Object.keys(o[k]).length + 1));
      else o[k] = pick(JUNK);
      break;
    default:
      o[k] = pick(JUNK);
  }
  return v;
}

const counts = {};
const firstFail = [];
let skipped = 0;
function check(f, args, where) {
  const c = (counts[f] ??= { pass: 0, err: 0, fail: 0 });
  const forJs = canon(args);
  if (forJs === SKIP) {
    skipped++;
    return null;
  }
  const want = wasm(f, args), got = js(f, forJs);
  if (same(want, got)) {
    c.pass++;
    if ("err" in want) c.err++;
    return [want, got];
  }
  c.fail++;
  if (!firstFail.some((x) => x.f.startsWith(f + " "))) firstFail.push({ f: `${f} (${where})`, args: JSON.stringify(args), wasm: JSON.stringify(want), js: JSON.stringify(got) });
  return null;
}

const t0 = Date.now();
for (const f of Object.keys(gens)) {
  for (let n = 0; n < N; n++) {
    let args = gens[f]();
    if (chance(0.08)) args = mutate(JSON.parse(JSON.stringify(args, (k, v) => (v === undefined ? null : v))));
    check(f, args, "random");
  }
}

// --- picked edge cases (the random ones hit these too, but not every seed) ---
{
  const wa = R(0, 0, 100, 100), fr = R(-5, 0, 10, 10);
  const deep = (d) => `{"version":1,"x":${"[".repeat(d)}${"]".repeat(d)},"windows":[{"app":"a"}]}`;
  const entryText = (extra) => `{"version":1,"saved":"s","windows":[{"app":"a","title":"t","connector":"DP-1","spot":{"fx":0.1,"fy":0,"fw":0.5,"fh":1}${extra}}]}`;
  const cases = [
    ["koFit", [["NORMAL", 0, [-5, 0, 10, 10], [0, 0, 100, 100]]]], // structs from arrays, defaults at the end
    ["koFit", [["NORMAL", 0, [-5, 0, 10, 10], [0, 0, 100, 100], true]]],
    ["koFit", [["NORMAL", 0, [-5, 0, 10, 10]]]],
    ["koFit", [["NORMAL", 0, fr, wa, false, false, 1]]],
    ["koFit", [{ windowType: "NORMAL", monitor: 0, frame: R(916207400734978.5, 2.7438518936354918e-15, 10, 10), workArea: R(2.2250738585072011e-308, 0, 1e300, 1e300) }]],
    ["koFit", [{ windowType: "NORMAL", monitor: 0, frame: R(-1e308, -1e308, 1e308, 1e308), workArea: R(1e308, 1e308, 1e308, 1e308) }]], // overflow: null
    ["koFit", [{ windowType: "NORMAL", monitor: -(2 ** 63), frame: fr, workArea: wa }]],
    ["koFit", [{ windowType: "NORMAL", monitor: 2 ** 63, frame: fr, workArea: wa }]],
    ["koFit", [{ windowType: "NORMAL", monitor: 2 ** 63 - 1024, frame: fr, workArea: wa }]],
    ["koFit", []],
    ["koPromptAfter", ["KeyringDialog", 2 ** 53]],
    ["koPromptChoices", [[{ connector: "A", width: 1, height: 1, x: 0, y: 0 }, { connector: "A", width: 1, height: 1, x: 5, y: 0 }, { connector: "B", width: 1, height: 1, x: 10, y: 0 },
      { connector: "C", width: 1, height: 1, x: 15, y: 0 }, { connector: "D", width: 1, height: 1, x: 20, y: 0 }], ""]],
    ["koPromptChoices", [[{ connector: "T", width: 1, height: 1, x: 0, y: 100 }, { connector: "U", width: 1, height: 1, x: 0, y: 0 }, { connector: "V", width: 1, height: 1, x: 0, y: 100 }]]],
    ["koPromptChoices", [[], "HDMI-1"]],
    ["koPromptChoices", [[["DP-1", "x", 1, 2, 3, 4]], "DP-1"]],
    ["lyStart", [deep(126)]], ["lyStart", [deep(127)]], ["lyStart", [deep(128)]],
    ["lyStart", ['{"version":1.0,"windows":[]}']], ["lyStart", ['{"version":1,"windows":[],"version":2}']], ["lyStart", ['{"version":2,"windows":[],"version":1}']],
    ["lyStart", [entryText(',"workspace":1e400')]], ["lyStart", [entryText(',"workspace":-1e400')]], ["lyStart", [entryText(',"workspace":1e-400')]],
    ["lyStart", [entryText(',"workspace":2.0,"sticky":true')]], ["lyStart", [entryText(',"workspace":999999999999999')]], ["lyStart", [entryText(',"workspace":1000000000000000')]],
    ["lyStart", [entryText(',"workspace":-0')]], ["lyStart", [entryText(',"workspace":9223372036854775808')]], ["lyStart", [entryText(',"x":"\\ud800"')]],
    ["lyStart", [entryText(',"x":"\\ud83d\\ude00"')]], ["lyStart", [entryText(',"x":"\\ud83dx"')]], ["lyStart", [entryText(',"x":01')]], ["lyStart", [entryText(',"x":1.')]],
    ["lyStart", [entryText(',"x":-')]], ["lyStart", [entryText(',"x":1e')]], ["lyStart", [entryText(',"x":tru')]], ["lyStart", [entryText(",")]], ["lyStart", [entryText(',"x":1e99999999999')]],
    ["lyStart", [entryText(',"x":0e99999999999')]], ["lyStart", [entryText(',"x":"\\x"')]], ["lyStart", [entryText(',"x":"\\u12"')]], ["lyStart", [entryText(',"x":"a\tb"')]],
    ["lyStart", [entryText(',"__proto__":{"app":"b"},"app":"c"')]], ["lyStart", [" \n\t\r" + entryText("") + " \r\n"]], ["lyStart", ["\f" + entryText("")]], ["lyStart", [entryText("") + "\u00a0"]],
    ["lyStart", ['{"version":1,"windows":[{"app":"a","spot":{"fx":916207400734978.5,"fy":2.2250738585072011e-308,"fw":5e-324,"fh":1e16},"title":"\\u00e9\\u0001\\u001f\\u007f\\u2028"}]}']],
    ["lyAtLogin", [false, false, "1 (gnome-shell)", "2 0"]], ["lyAtLogin", [false, false, "1 (x)é", "2 0"]], ["lyAtLogin", [false, false, "1 (a) b) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 100 21", "2 0"]],
    ["lyAtLogin", [false, false, "1 (a) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 -inf 21", "2 0"]], ["lyAtLogin", [false, false, "1 (a) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 1e99999 21", "1e99999 0"]],
    ["lyAtLogin", [false, false, "1 (a) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 11999.9 21", "\u0085\u00a0239.99\u3000\u2028 1"]], ["lyAtLogin", [false, false, "1 (a) S", "1"]],
    ["lyAtLogin", [false, false, "1 (a) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 +.5e1 21", "\ufeff1 0"]], ["lyAtLogin", [false, false, "1 (a) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 INFINITY 21", "nAn"]],
    ["lySave", [{ claimed: [5, 3, 5, 1] }, [], {}, false, "t", [1, 5, 5]]],
    ["lySave", [{ lastCount: 4294967296 }, [], {}, false, "t"]], ["lySave", [{ lastCount: 4294967295 }, [], {}, false, "t"]],
    ["lySave", [[null, 0, null, null, 0, []], [], [[], false, 0], false, "t"]],
    ["lyRestoreEnd", [{ run: 3, restore: { run: 3 } }, 3]], ["lyRestoreEnd", [{ run: 3, restore: {} }, 0]], ["lyRestoreEnd", [{ restore: { placed: [[1, 2, 3]] } }]], ["lyRestoreEnd", [{ restore: { placed: [[1]] } }]],
    ["lyRestoreEnd", [{ restore: { placed: [[1, -1]] } }]], ["lyRestoreEnd", [{ restore: { placed: [{ 0: 1, 1: 2 }] } }]], ["lyRestoreEnd", [{ claimed: {} }]], ["lyRestoreEnd", [{ restore: { used: [true, null] } }]],
    ["lyClaim", [{}, { id: 1 }]], ["lyClaim", [{}, [1, true]]], ["lyClaim", [{}, { id: -1, monitor: 0 }]], ["lyClaim", [{}, { live: 5, monitor: "x" }]],
    ["lyClaim", [{ restore: { run: 2, saved: [{ app: "a", title: "x", connector: null, spot: null, workspace: -1, sticky: false, maximized: false, fullscreen: false, minimized: false, above: false }], used: [], placed: [] } },
      { id: 4294967297, app: "a", normal: true, title: "x", monitor: 0, frame: R(0, 0, 1, 1), workArea: R(0, 0, 1, 1), live: true }]],
    ["lyRestack", [{ restore: { placed: [[1, 0], [2, 1], [1, 5]] } }, [{ id: 1, monitor: 0, live: true }, { id: 2, monitor: 0, live: true }, { id: 2, monitor: 2147483647, live: true }], 1]],
    ["apiPlace", [{ normal: true, monitor: 0, maximized: false, anyMaximized: false, fullscreen: false, minimized: false }, { connector: "D\u00e9\u0007\"\\", x: 0, y: 0, width: 1, height: 1 }, []]],
    ["apiPlace", [{ normal: true, monitor: 0, maximized: false, anyMaximized: false, fullscreen: false, minimized: false }, { connector: "D", x: 0.95, y: 0, width: 0.0500001, height: 1 }, [{ connector: "D", workArea: R(0.5, 0, 1001, 1001) }]]],
    ["apiPlace", [{ normal: true, monitor: 0, maximized: false, anyMaximized: false, fullscreen: false, minimized: false }, { connector: "D", x: 0, y: 0, width: 1, height: 1 }, [{ connector: "D", workArea: R(-0.5, -1.5, 3, 5) }]]],
    ["apiAct", ["focus"]], ["apiAct", ["clos\u0000e"]], ["apiAct", ["\u0085"]], ["apiAct", []],
  ];
  for (const [f, args] of cases) check(f, args, "edge");
}

// --- whole sessions: the wasm's model feeds the wasm, the JS model the JS ---
class Abort extends Error {}
const cov = { restores: 0, claimed: 0, steps: 0, writes: 0, refused: 0 };
function session() {
  const W = { model: null, disk: null }, J = { model: null, disk: null };
  // one step: args built for each side from its own model; returns the wasm's answer
  const step = (f, mk) => {
    const aw = mk(W), aj = canon(mk(J));
    if (aj === SKIP) {
      skipped++;
      throw new Abort();
    }
    const c = (counts[f] ??= { pass: 0, err: 0, fail: 0 });
    const want = wasm(f, aw), got = js(f, aj);
    if (!same(want, got)) {
      c.fail++;
      if (firstFail.length < 5) firstFail.push({ f: `${f} (session step)`, args: JSON.stringify(aw), wasm: JSON.stringify(want), js: JSON.stringify(got) });
      throw new Abort();
    }
    c.pass++;
    if ("err" in want) {
      c.err++;
      throw new Abort();
    }
    return [want.ok, got.ok];
  };
  const keep = ([w, j]) => {
    W.model = w.model;
    J.model = j.model;
    return w;
  };

  let mons = randMonitors(1, 3);
  let wins = []; // bottom of the stack first
  let nextId = int(1, 5);
  const snapOf = (w) => {
    const m = mons[w.monitor];
    return { app: w.app, normal: w.normal, skipTaskbar: w.skipTaskbar, transient: w.transient, title: w.title, monitor: w.monitor, connector: m ? m.connector : null,
      frame: w.frame, workArea: m ? m.workArea : R(0, 0, 0, 0), onAll: w.onAll, workspace: w.workspace, maximized: w.maximized, fullscreen: w.fullscreen, minimized: w.minimized, above: w.above };
  };
  const open = (a, t) => {
    const m = mons.length ? int(0, mons.length - 1) : -1;
    const w = { id: nextId++, app: a, title: t, normal: chance(0.92), skipTaskbar: chance(0.04), transient: chance(0.04), monitor: chance(0.03) ? -1 : m,
      frame: randRect(mons[m]?.workArea ?? area()), onAll: chance(0.1), workspace: chance(0.1) ? null : int(0, 4), maximized: chance(0.15), anyMax: false,
      fullscreen: chance(0.05), minimized: chance(0.08), above: chance(0.05), live: true };
    w.anyMax = w.maximized || chance(0.05);
    wins.push(w);
    return w;
  };
  const opts = () => ({ skip: chance(0.2) ? [pick(APPS)] : [], onlyOnPrimary: chance(0.2), primary: int(0, 1) });
  const fiddle = () => {
    const w = wins.length ? pick(wins) : null;
    switch (int(0, 7)) {
      case 0: case 1: open(app() ?? null, title()); break;
      case 2: if (w) wins.splice(wins.indexOf(w), 1); break; // closed
      case 3: if (w) w.frame = randRect(mons[w.monitor]?.workArea ?? area()); break;
      case 4: if (w) w.title = chance(0.5) ? title() : w.title + " *"; break;
      case 5: if (w) wins.push(wins.splice(wins.indexOf(w), 1)[0]); break; // raised
      case 6: if (w) Object.assign(w, { maximized: chance(0.3), minimized: chance(0.1), onAll: chance(0.1), workspace: int(0, 4) }); break;
      default: if (w) w.monitor = mons.length ? int(0, mons.length - 1) : -1;
    }
  };
  const doSave = (force, withIds = chance(0.8)) => {
    const o = opts();
    const now = `2026-12-${String(int(1, 28)).padStart(2, "0")}T0${int(0, 9)}:00:00.000Z`;
    const [w, j] = step("lySave", (S) => {
      const a = [S.model, wins.map(snapOf), o, force, now];
      if (withIds) a.push(wins.map((x) => x.id));
      return a;
    });
    if (w.write === null || chance(0.95)) {
      // the extension keeps the new model once the file is written (or nothing was to write)
      W.model = w.model;
      J.model = j.model;
      if (w.write !== null) {
        cov.writes++;
        W.disk = w.write;
        J.disk = j.write;
      }
    }
  };

  // a session: an old file (or none), work, periodic saves
  const oldFile = chance(0.3) ? randFile() : null;
  keep(step("lyStart", () => [oldFile]));
  for (let n = int(2, 8); n > 0; n--) open(app() ?? null, title());
  for (let n = int(2, 10); n > 0; n--) {
    for (let k = int(0, 3); k > 0; k--) fiddle();
    doSave(chance(0.1));
  }
  // the file as the next login finds it: maybe edited by hand or damaged
  if (W.disk !== null && chance(0.3)) {
    let t = W.disk;
    if (chance(0.6)) {
      try {
        t = emit(handEdit(JSON.parse(t)), chance(0.5) ? "" : undefined);
      } catch {
        // not JSON: left as is
      }
    }
    if (chance(0.3)) t = damageText(t);
    W.disk = J.disk = t;
  }

  // the login
  const login = [false, chance(0.5), STATS(), UPTIMES()];
  step("lyAtLogin", () => login);
  keep(step("lyStart", (S) => [S.disk]));
  // monitors changed meanwhile: one gone, renamed, resized, or reordered
  if (chance(0.4)) {
    mons = mons.map((m) => Object.assign({}, m));
    switch (int(0, 3)) {
      case 0: mons.splice(int(0, mons.length - 1), 1); break;
      case 1: pick(mons).connector = pick(CONNECTORS); break;
      case 2: pick(mons).workArea = area(); break;
      default: mons.reverse();
    }
  }
  const savedApps = wins.map((w) => [w.app, w.title]);
  wins = [];
  const skip = chance(0.2) ? [pick(APPS)] : [];
  const start = step("lyRestoreStart", (S) => [S.model, S.disk, skip, false]);
  keep(start);
  let run = start[0].run;
  if (run !== null) cov.restores++;
  else if (W.disk !== null) cov.refused++;
  if (run === null) {
    doSave(false);
    return;
  }

  // windows appear one by one; each claimed one is placed, restacked, placed again later
  const later = []; // [window, run] of the second try
  const placeFacts = (w) => ({ window: { id: w.id, live: w.live, onAll: w.onAll, workspace: w.workspace, monitor: w.monitor, frame: w.frame, maximized: w.maximized,
    anyMaximized: w.anyMax, fullscreen: w.fullscreen, minimized: w.minimized, above: w.above }, nWorkspaces: pick([1, 2, 4, 5, 10]), monitors: mons });
  const stackWins = () => wins.map((w) => ({ id: w.id, monitor: w.monitor, live: w.live, minimized: w.minimized }));
  const apply = (w, a) => {
    switch (a.do) {
      case "stick": w.onAll = true; break;
      case "workspace": w.workspace = a.index; break;
      case "unfullscreen": w.fullscreen = false; break;
      case "unmaximize": w.maximized = w.anyMax = false; break;
      case "toMonitor": w.monitor = a.monitor; break;
      case "moveResize": if (a.rect.x !== null) w.frame = a.rect; break;
      case "maximize": w.maximized = w.anyMax = true; break;
      case "above": w.above = true; break;
      case "minimize": w.minimized = true; break;
      case "unminimize": w.minimized = false; break;
      default: throw new Error(`unknown step ${a.do}`);
    }
  };
  const placeAndRestack = (w, r) => {
    const facts = placeFacts(w);
    const noRun = r === null && chance(0.5);
    const [acts] = step("lyPlace", (S) => (noRun ? [S.model, facts] : [S.model, facts, r]));
    cov.steps += acts.length;
    if (w.live) for (const a of acts) apply(w, a);
    for (const i of step("lyRestack", (S) => [S.model, stackWins(), w.id])[0]) {
      const x = wins.find((y) => y.id === i);
      if (x) wins.push(wins.splice(wins.indexOf(x), 1)[0]);
    }
  };
  const queue = [...savedApps.map(([a, t]) => [a, chance(0.6) ? t : chance(0.5) ? title() : t + " - changed"]), ...Array.from({ length: int(0, 3) }, () => [app() ?? null, title()])];
  for (let i = queue.length - 1; i > 0; i--) {
    const j = int(0, i);
    [queue[i], queue[j]] = [queue[j], queue[i]];
  }
  for (const [a, t] of queue) {
    if (chance(0.15)) continue; // that app did not come back
    const w = open(a, t);
    const claim = step("lyClaim", (S) => [S.model, Object.assign({ id: w.id }, snapOf(w), { live: w.live }), wins.map((x) => Object.assign({ id: x.id }, snapOf(x), { live: x.live }))]);
    keep(claim);
    if (claim[0].run !== null) {
      cov.claimed++;
      placeAndRestack(w, null);
      later.push([w, claim[0].run]);
    }
    switch (int(0, 9)) {
      case 0: { // the second try of an earlier window (maybe closed meanwhile)
        const l = later.shift();
        if (l) {
          if (chance(0.2)) l[0].live = false;
          placeAndRestack(l[0], l[1]);
        }
        break;
      }
      case 1: doSave(chance(0.3)); break; // nothing during a restore unless forced
      case 2: {
        const missing = step("lyMissingApps", (S) => [S.model])[0];
        const apps = missing.filter(() => chance(0.8)).map((x) => ({ id: x, stopped: chance(0.7), executable: pick([null, `/usr/bin/${x.split(".")[0]}`, x, ""]) }));
        const auto = Array.from({ length: int(0, 3) }, () => ({ name: pick(missing.length ? missing : APPS), hidden: chance(0.2), enabled: chance(0.8), exec: pick([null, "/usr/bin/brave-browser", "konsole"]) }));
        const which = chance(0.8) ? run : run + 1;
        step("lyLaunchPlan", (S) => [S.model, which, apps, auto]);
        break;
      }
      case 3: if (chance(0.3)) { // restore-now: placed windows take part again; old timers do nothing
        const again = step("lyRestoreStart", (S) => [S.model, S.disk, skip, true]);
        keep(again);
        const old = run;
        if (again[0].run !== null) run = again[0].run;
        keep(step("lyRestoreEnd", (S) => [S.model, old]));
        for (const x of wins) keep(step("lyClaim", (S) => [S.model, Object.assign({ id: x.id }, snapOf(x), { live: x.live })]));
      }
        break;
      case 4: fiddle(); break;
      default:
    }
  }
  for (const [w, r] of later) placeAndRestack(w, r);
  step("lyMissingApps", (S) => [S.model]);
  const endRun = chance(0.5);
  keep(step("lyRestoreEnd", (S) => (endRun ? [S.model, run] : [S.model])));
  // closed windows leave `claimed` at the next saves
  for (let n = int(1, 4); n > 0; n--) {
    fiddle();
    doSave(chance(0.2));
  }
}
let sessionsDone = 0, sessionsCut = 0;
for (let n = 0; n < SESSIONS; n++) {
  try {
    session();
    sessionsDone++;
  } catch (e) {
    if (!(e instanceof Abort)) throw e;
    sessionsCut++; // an error answer (the same on both sides) or a difference ends the session
  }
}

// --- title words over Unicode: alphanumeric, Cased / Case_Ignorable (final sigma), lowercase ---
// Each claim tells which of two saved titles a crafted title matched best, so a
// different word split or lowercase in JS shows as another placed index.
const uniModel = (a, b) => ({ restore: { run: 1, saved: [a, b].map((t) => ({ app: "u", title: t, connector: null, spot: null, workspace: -1, sticky: false, maximized: false, fullscreen: false, minimized: false, above: false })), used: [false, false], placed: [] }, run: 1, claimed: [] });
const uniWin = (t) => ({ id: 1, app: "u", normal: true, title: t, monitor: 0, frame: R(0, 0, 1, 1), workArea: R(0, 0, 1, 1), live: true });
let uniPass = 0, uniFail = 0, uniFirst = null;
const uni = (model, t) => {
  const want = wasm("lyClaim", [model, uniWin(t)]), got = js("lyClaim", [model, uniWin(t)]);
  if (same(want, got)) uniPass++;
  else {
    uniFail++;
    uniFirst ??= `title ${JSON.stringify(t)}: wasm ${JSON.stringify(want.ok?.model?.restore?.placed ?? want)}, js ${JSON.stringify(got.ok?.model?.restore?.placed ?? got)}`;
  }
};
const alnumRe = /^[\p{Alphabetic}\p{Nd}\p{Nl}\p{No}]$/u, unassigned = /^\p{Cn}$/u;
const mA = uniModel("qq", "x");
for (let cp = 0; cp <= 0x10ffff; cp += cp < 0x30000 ? 1 : 97) {
  if (cp >= 0xd800 && cp <= 0xdfff) continue;
  const c = String.fromCodePoint(cp);
  // a wasm from a newer Rust knows letters node's Unicode (and so the table) does not yet;
  // the table check below still covers these code points against node
  if (unassigned.test(c)) continue;
  uni(mA, "x" + c + "x");
  if (!alnumRe.test(c) || cp % 2) continue; // half of the alphanumerics for the case rules
  uni(uniModel(c + "ς", c + "σ"), c + "Σ");
  uni(uniModel("a" + c + "ς", "a" + c + "σ"), "A" + c + "Σ");
  uni(uniModel("zz", c.toLowerCase()), c);
}

// --- the Unicode table in core-model.mjs against node's own properties ---
const ci = /^\p{Case_Ignorable}$/u, cased = /^\p{Cased}$/u;
const runs = [];
let tableOff = 0, tableFirst = null;
for (let cp = 0, prev = -1, len = 0; cp <= 0x110000; cp++) {
  const ch = cp <= 0x10ffff ? String.fromCodePoint(cp) : "";
  const want = cp > 0x10ffff ? -1 : !alnumRe.test(ch) ? 0 : ci.test(ch) ? 3 : cased.test(ch) ? 2 : 1;
  if (cp <= 0x10ffff && internals.uclass(cp) !== want) {
    tableOff++;
    tableFirst ??= `U+${cp.toString(16)}: table ${internals.uclass(cp)}, node ${want}`;
  }
  if (want === prev) len++;
  else {
    if (prev >= 0) runs.push(len.toString(36) + "ABCD"[prev]);
    prev = want;
    len = 1;
  }
}

const total = Object.values(counts).reduce((a, c) => a + c.pass + c.fail, 0);
for (const [f, c] of Object.entries(counts)) console.log(`${f.padEnd(15)} ${String(c.pass).padStart(6)} pass (${c.err} of them errors)${c.fail ? `  ${c.fail} FAIL` : ""}`);
console.log(`sessions        ${cov.writes} files written, ${cov.restores} restores (${cov.refused} saved files refused as damaged), ${cov.claimed} windows took a saved place, ${cov.steps} placing steps`);
console.log(`sessions        ${sessionsDone} whole, ${sessionsCut} ended early by an error answer (same on both sides); ${skipped} cases skipped (a fraction serde_json reads as a whole number)`);
console.log(`unicode words   ${uniPass} pass${uniFail ? `  ${uniFail} FAIL: ${uniFirst}` : ""}`);
console.log(`unicode table   ${tableOff ? `${tableOff} code points differ from node (${tableFirst}); node's table:\n${runs.join("")}` : "same as node's \\p{...} for all code points"}`);
console.log(`serde_json read ${parseOff} of ${parseAll} fractional input numbers 1 ulp off JS (fed to the port as the wasm read them); readNumber ${readerOff ? `differs in ${readerOff}: ${readerFirst}` : "agrees on all"}`);
for (const x of firstFail) console.log(`\nFIRST FAIL ${x.f}\n  args: ${x.args}\n  wasm: ${x.wasm}\n  js:   ${x.js}`);
const fails = Object.values(counts).reduce((a, c) => a + c.fail, 0) + uniFail + (tableOff ? 1 : 0) + (readerOff ? 1 : 0);
console.log(`(${((Date.now() - t0) / 1000).toFixed(1)} s)`);
console.log(fails ? `FAIL ${fails} differences in ${total + uniPass + uniFail} cases (core ${wasmVersion})` : `OK ${total + uniPass} cases, ${Object.keys(counts).length} functions + sessions + unicode, same as core ${wasmVersion}`);
process.exit(fails ? 1 : 0);
