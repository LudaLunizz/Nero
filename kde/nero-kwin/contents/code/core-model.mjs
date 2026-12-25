// Port of core/src/{keep_model,layout,layout_model,api,fit}.rs and the ko*/ly*/api* arms of abi.rs to plain JS for KWin; keep it in step with the Rust.
//
// KWin's JS engine (Qt V4) has no WebAssembly, so these are the Rust functions
// again, rule for rule, checked against the wasm by kde/tests/core-model-diff.mjs
// (and the Rust unit tests, ported, by kde/tests/core-model-unit.mjs).
// `fns` takes the same positional arguments as the ABI (core/src/abi.rs) and
// returns what the ABI returns in `ok`; where the ABI answers `err`, it throws an
// Error with the same message. The arguments are read the way serde_json reads
// JSON.stringify of them (NaN = null, -0 = 0, missing fields, defaults, the same
// errors). nero-layout's Model is a JSON value the caller keeps and passes back:
// a model made by the Rust works here and the other way round.
//
// Where the Rust itself reads JSON text (the layout file) or writes it (the file,
// and the canonical lists kept in the model), this does what serde_json does:
// its number parser (no float_roundtrip: not always the nearest double), its float
// text (1.0, 1e+16), its error cases (lone surrogates, numbers out of range,
// nesting deeper than 128).

// ---- serde_json, as the Rust reads and writes JSON -----------------------------

const I64_MAX = "9223372036854775807";
const U64_MAX = "18446744073709551615";
/** a <= b for digit strings without leading zeros */
const le = (a, b) => a.length < b.length || (a.length === b.length && a <= b);
const isDigit = (c) => c >= "0" && c <= "9";

/** A JSON number as serde_json keeps it: k 'u' (u64), 'i' (negative i64) with
 * its digits in s, or 'f' (f64); f is the value as a double. */
class Num {
  constructor(k, s, f) {
    this.k = k;
    this.s = s;
    this.f = f;
  }
}
const POW10 = [];
for (let k = 0; k <= 308; k++) POW10.push(Number("1e" + k));
const BAD_JSON = { bad: "json" }; // thrown by the parser, caught by parseFile

/** serde_json's number at t[i] (de.rs parse_integer and on, without float_roundtrip):
 * a u64 significand (digits past its range dropped, counted in the exponent),
 * then one multiplication or division by a power of ten. Returns [Num, end]. */
function readNumber(t, i) {
  const neg = t[i] === "-";
  if (neg) i++;
  let sig = "", exp = 0, float = false; // sig: the significand's digits, "" = 0
  const grow = (d) => {
    const s = sig === "" && d === "0" ? "" : sig + d;
    return s.length > 20 || (s.length === 20 && s > U64_MAX) ? null : s;
  };
  if (t[i] === "0") {
    i++;
    if (isDigit(t[i])) throw BAD_JSON; // only one leading 0
  } else if (t[i] >= "1" && t[i] <= "9") {
    while (isDigit(t[i])) {
      const s = grow(t[i]);
      if (s === null) {
        float = true; // parse_long_integer: the rest only moves the exponent
        while (isDigit(t[i])) {
          i++;
          exp++;
        }
        break;
      }
      sig = s;
      i++;
    }
  } else throw BAD_JSON;
  if (t[i] === ".") {
    float = true;
    i++;
    if (!isDigit(t[i])) throw BAD_JSON;
    while (isDigit(t[i])) {
      const s = grow(t[i]);
      if (s === null) {
        while (isDigit(t[i])) i++; // parse_decimal_overflow: further digits ignored
        break;
      }
      sig = s;
      exp--;
      i++;
    }
  }
  if (t[i] === "e" || t[i] === "E") {
    float = true;
    i++;
    let pos = true;
    if (t[i] === "+") i++;
    else if (t[i] === "-") {
      pos = false;
      i++;
    }
    if (!isDigit(t[i])) throw BAD_JSON;
    let e = 0, over = false;
    while (isDigit(t[i])) {
      const d = t.charCodeAt(i++) - 48;
      if (over) continue;
      if (e >= 214748364 && (e > 214748364 || d > 7)) over = true; // past i32::MAX
      else e = e * 10 + d;
    }
    if (over) {
      if (sig !== "" && pos) throw BAD_JSON; // out of range
      return [new Num("f", null, neg ? -0 : 0), i];
    }
    exp = Math.max(-2147483648, Math.min(2147483647, pos ? exp + e : exp - e)); // saturating i32
  }
  if (!float) {
    if (!neg) return [new Num("u", sig || "0", Number(sig || "0")), i];
    // -0 and anything below i64::MIN are floats
    if (sig !== "" && le(sig, "9223372036854775808")) return [new Num("i", "-" + sig, -Number(sig)), i];
    return [new Num("f", null, -Number(sig || "0")), i];
  }
  // f64_from_parts: u64 as f64 (nearest), then one * or / by 10^|exp|
  let f = Number(sig || "0");
  for (;;) {
    const k = Math.abs(exp);
    if (k <= 308) {
      if (exp >= 0) {
        f *= POW10[k];
        if (!isFinite(f)) throw BAD_JSON;
      } else f /= POW10[k];
      break;
    }
    if (f === 0) break;
    if (exp >= 0) throw BAD_JSON;
    f /= 1e308;
    exp += 308;
  }
  return [new Num("f", null, neg ? -f : f), i];
}

const isJsonObj = (v) => v !== null && typeof v === "object" && !Array.isArray(v) && !(v instanceof Num);

/** serde_json::from_str::<Value>(t): objects come back without a prototype (a key
 * may be "__proto__"), numbers as Num. Throws BAD_JSON where serde_json errs. */
function parseJson(t) {
  let i = 0, depth = 128;
  const fail = () => {
    throw BAD_JSON;
  };
  const ws = () => {
    for (let c = t[i]; c === " " || c === "\n" || c === "\t" || c === "\r"; c = t[++i]);
  };
  const word = (w, v) => (t.startsWith(w, i) ? ((i += w.length), v) : fail());
  const hex4 = () => {
    const h = t.slice(i, i + 4);
    if (!/^[0-9a-fA-F]{4}$/.test(h)) fail();
    i += 4;
    return parseInt(h, 16);
  };
  const string = () => {
    let out = "";
    i++;
    for (;;) {
      const from = i;
      for (let c = t.charCodeAt(i); i < t.length && c !== 34 && c !== 92 && c >= 32; c = t.charCodeAt(++i));
      out += t.slice(from, i);
      if (i >= t.length) fail();
      const c = t.charCodeAt(i++);
      if (c === 34) return out;
      if (c < 32) fail(); // a raw control character
      const e = t[i++];
      const k = '"\\/bfnrt'.indexOf(e);
      if (e !== undefined && k >= 0) {
        out += '"\\/\b\f\n\r\t'[k];
        continue;
      }
      if (e !== "u") fail();
      const n = hex4();
      if (n >= 0xdc00 && n <= 0xdfff) fail(); // a lone trailing surrogate
      if (n >= 0xd800 && n <= 0xdbff) {
        if (t[i] !== "\\" || t[i + 1] !== "u") fail();
        i += 2;
        const n2 = hex4();
        if (n2 < 0xdc00 || n2 > 0xdfff) fail();
        out += String.fromCharCode(n, n2);
      } else out += String.fromCharCode(n);
    }
  };
  const value = () => {
    ws();
    const c = t[i];
    if (c === '"') return string();
    if (c === "-" || isDigit(c)) {
      const [n, end] = readNumber(t, i);
      i = end;
      return n;
    }
    if (c === "n") return word("null", null);
    if (c === "t") return word("true", true);
    if (c === "f") return word("false", false);
    if (c !== "[" && c !== "{") return fail();
    if (--depth === 0) fail(); // serde_json's recursion limit
    i++;
    ws();
    let out;
    if (c === "[") {
      out = [];
      if (t[i] === "]") i++;
      else
        for (;;) {
          out.push(value());
          ws();
          const d = t[i++];
          if (d === "]") break;
          if (d !== ",") fail();
        }
    } else {
      out = Object.create(null);
      if (t[i] === "}") i++;
      else
        for (;;) {
          ws();
          if (t[i] !== '"') fail();
          const key = string();
          ws();
          if (t[i++] !== ":") fail();
          out[key] = value(); // a repeated key: the last one wins
          ws();
          const d = t[i++];
          if (d === "}") break;
          if (d !== ",") fail();
        }
    }
    depth++;
    return out;
  };
  const v = value();
  ws();
  if (i < t.length) fail();
  return v;
}

/** serde_json's float text (zmij): shortest digits, plain from 1e-5 to below
 * 1e16 (with ".0" when whole), else d.ddde±x. */
function floatText(v) {
  if (v === 0) return Object.is(v, -0) ? "-0.0" : "0.0";
  const [m, ex] = v.toExponential().split("e");
  const e = Number(ex), neg = m[0] === "-", d = m.replace("-", "").replace(".", "");
  let s;
  if (e < -5 || e > 15) s = d[0] + (d.length > 1 ? "." + d.slice(1) : "") + "e" + (e < 0 ? "-" : "+") + Math.abs(e);
  else if (e < 0) s = "0." + "0".repeat(-e - 1) + d;
  else if (d.length <= e + 1) s = d + "0".repeat(e + 1 - d.length) + ".0";
  else s = d.slice(0, e + 1) + "." + d.slice(e + 1);
  return (neg ? "-" : "") + s;
}

/** An f64 for writeJson (the other numbers there are integers). */
class Float {
  constructor(v) {
    this.v = v;
  }
}
/** serde_json::to_string (compact) or to_writer_pretty with a one-space indent. */
function writeJson(v, pretty, ind = "") {
  if (v === null) return "null";
  if (v instanceof Float) return isFinite(v.v) ? floatText(v.v) : "null";
  if (typeof v === "string") return JSON.stringify(v);
  if (typeof v !== "object") return String(v);
  const inner = pretty ? ind + " " : "", nl = pretty ? "\n" : "";
  const items = Array.isArray(v)
    ? v.map((x) => inner + writeJson(x, pretty, inner))
    : Object.keys(v).map((k) => inner + JSON.stringify(k) + (pretty ? ": " : ":") + writeJson(v[k], pretty, inner));
  const [open, close] = Array.isArray(v) ? ["[", "]"] : ["{", "}"];
  return items.length ? open + nl + items.join("," + nl) + nl + ind + close : open + close;
}

// ---- abi.rs: the arguments as serde_json reads JSON.stringify(args) ------------

class DeError {
  constructor(message) {
    this.message = message;
  }
}
const missing = (v) => v === undefined || typeof v === "function"; // JSON.stringify leaves these out
const isNull = (v) => v === null || missing(v) || (typeof v === "number" && !isFinite(v));
// JSON.stringify writes these as integers (serde_json: u64 / i64), the rest as floats
const isJsonInt = (v) => Number.isInteger(v) && v > -9223372036854775808 && v < 18446744073709551616;

// Rust's {:?} of a str. shortcut: escapes ASCII and C1 controls only; Rust also escapes other non-printable Unicode (U+00AD, U+200B, combining marks first, ...); add its table if such strings ever reach an error.
const ESC = { "\0": "\\0", "\t": "\\t", "\n": "\\n", "\r": "\\r", '"': '\\"', "\\": "\\\\" };
const debugStr = (s) =>
  '"' +
  s
    .split("")
    .map((ch) => ESC[ch] || (ch < " " || (ch >= "\x7f" && ch <= "\x9f") ? `\\u{${ch.charCodeAt(0).toString(16)}}` : ch))
    .join("") +
  '"';

function unexpected(v) {
  if (isNull(v)) return "null";
  if (typeof v === "boolean") return `boolean \`${v}\``;
  if (typeof v === "number") return isJsonInt(v) ? `integer \`${String(v + 0)}\`` : `floating point \`${floatText(v)}\``;
  if (typeof v === "string") return `string ${debugStr(v)}`;
  return Array.isArray(v) ? "sequence" : "map";
}
const bad = (v, exp) => {
  throw new DeError(`invalid type: ${unexpected(v)}, expected ${exp}`);
};

// A lone UTF-16 surrogate becomes U+FFFD, so the layout file stays readable.
// (Through nero.js the wasm refuses such a request outright: "bad request: ...".)
const wellFormed = (s) =>
  /[\ud800-\udfff]/.test(s) ? s.replace(/[\ud800-\udbff][\udc00-\udfff]|[\ud800-\udfff]/g, (m) => (m.length === 2 ? m : "\ufffd")) : s;
const STR = (v) => (typeof v === "string" ? wellFormed(v) : bad(v, "a string"));
const BOOL = (v) => (typeof v === "boolean" ? v : bad(v, "a boolean"));
const F64 = (v) => (typeof v === "number" && isFinite(v) ? v + 0 : bad(v, "f64")); // -0 becomes 0, as JSON.stringify writes it
const int = (exp, lo, hi) => (v) => {
  if (typeof v !== "number" || !isJsonInt(v)) bad(v, exp);
  if (v < lo || v > hi) throw new DeError(`invalid value: integer \`${String(v + 0)}\`, expected ${exp}`);
  return v + 0;
};
const I64 = int("i64", -Infinity, 9223372036854774784); // the largest double up to i64::MAX (2^63 - 1024)
const U64 = int("u64", 0, Infinity);
const USIZE = int("usize", 0, 4294967295); // the wasm is wasm32
const OPT = (T) => (v) => (isNull(v) ? null : T(v));
const VEC = (T) => (v) => {
  if (!Array.isArray(v)) bad(v, "a sequence");
  const out = [];
  for (let i = 0; i < v.length; i++) out.push(T(v[i] === undefined ? null : v[i]));
  return out;
};
const byNumber = (a, b) => a - b;
/** BTreeSet<u64>: sorted, each once. */
const U64SET = (v) => VEC(U64)(v).sort(byNumber).filter((x, i, a) => i === 0 || x !== a[i - 1]);
/** (A, B) */
const TUPLE2 = (A, B) => (v) => {
  const exp = "a tuple of size 2";
  if (!Array.isArray(v)) bad(v, exp);
  if (v.length < 1) throw new DeError(`invalid length 0, expected ${exp}`);
  const a = A(v[0] === undefined ? null : v[0]);
  if (v.length < 2) throw new DeError(`invalid length 1, expected ${exp}`);
  const b = B(v[1] === undefined ? null : v[1]);
  if (v.length > 2) throw new DeError(`invalid length ${v.length}, expected fewer elements in array`);
  return [a, b];
};

/** A field: key, decoder, and d() its #[serde(default)] (none: required). */
const field = (k, t, d) => ({ k, t, d });
/** An Option field without #[serde(default)]: missing in a map is None. */
const optField = (k, t) => ({ k, t: OPT(t), none: true });
/** A struct from a map (fields read in key order, like serde_json's sorted map)
 * or from an array (fields in order, as serde allows too). */
function struct(name, fields) {
  const exp = `struct ${name}`, n = fields.length;
  const sorted = fields.slice().sort((a, b) => (a.k < b.k ? -1 : 1));
  return (v) => {
    const out = {};
    if (Array.isArray(v)) {
      for (let i = 0; i < n; i++) {
        const fd = fields[i];
        if (i < v.length) out[fd.k] = fd.t(v[i] === undefined ? null : v[i]);
        else if (fd.d) out[fd.k] = fd.d();
        else throw new DeError(`invalid length ${i}, expected ${exp} with ${n} element${n === 1 ? "" : "s"}`);
      }
      if (v.length > n) throw new DeError(`invalid length ${v.length}, expected fewer elements in array`);
      return out;
    }
    if (isNull(v) || typeof v !== "object") bad(v, exp);
    const got = Object.create(null);
    for (const fd of sorted) if (!missing(v[fd.k])) got[fd.k] = fd.t(v[fd.k]);
    for (const fd of fields) {
      if (fd.k in got) out[fd.k] = got[fd.k];
      else if (fd.d) out[fd.k] = fd.d();
      else if (fd.none) out[fd.k] = null;
      else throw new DeError(`missing field \`${fd.k}\``);
    }
    return out; // keys in field order, as serde writes them
  };
}
const no = () => false, yes = () => true, zero = () => 0, none = () => null, empty = () => [], blank = () => "";
const bools = (keys, d) => keys.map((k) => field(k, BOOL, d));

const Rect = struct("Rect", ["x", "y", "width", "height"].map((k) => field(k, F64)));
const KmMonitor = struct("Monitor", [optField("connector", STR), field("name", OPT(STR), none), ...["width", "height", "x", "y"].map((k) => field(k, I64))]);
const FitWin = struct("FitWin", [field("windowType", STR), field("monitor", I64), field("frame", Rect), field("workArea", Rect), ...bools(["maximized", "fullscreen"], no)]);
const SpotDe = struct("Spot", ["fx", "fy", "fw", "fh"].map((k) => field(k, F64)));
const EntryDe = struct("Entry", [field("app", STR), field("title", STR), optField("connector", STR), optField("spot", SpotDe), field("workspace", I64),
  ...bools(["sticky", "maximized", "fullscreen", "minimized", "above"])]);
const RestoreDe = struct("Restore", [field("run", U64, zero), field("saved", VEC(EntryDe), empty), field("used", VEC(BOOL), empty), field("placed", VEC(TUPLE2(U64, USIZE)), empty), field("came", VEC(USIZE), empty)]);
const ModelDe = struct("Model", [field("lastWritten", OPT(STR), none), field("lastCount", USIZE, zero), field("pendingShrink", OPT(STR), none),
  field("restore", OPT(RestoreDe), none), field("run", U64, zero), field("claimed", U64SET, empty)]);
const SnapWinFields = [optField("app", STR), ...bools(["normal", "skipTaskbar", "transient"], no), field("title", STR, blank), field("monitor", I64), optField("connector", STR),
  field("frame", Rect), field("workArea", Rect), field("onAll", BOOL, no), optField("workspace", I64), ...bools(["maximized", "fullscreen", "minimized", "above"], no)];
const SnapWin = struct("SnapWin", SnapWinFields);
const SnapOpts = struct("SnapOpts", [field("skip", VEC(STR), empty), field("onlyOnPrimary", BOOL, no), field("primary", I64, zero)]);
const ClaimOuter = struct("ClaimWin", [field("id", U64), field("live", BOOL, no)]);
/** ClaimWin: id and live, with the SnapWin fields flat beside them (#[serde(flatten)]):
 * its own fields first, then the snapshot's. Never from an array. */
const ClaimWin = (v) => {
  if (isNull(v) || typeof v !== "object" || Array.isArray(v)) bad(v, "struct ClaimWin");
  const o = ClaimOuter(v);
  return { id: o.id, snap: SnapWin(v), live: o.live };
};
const LmMonitor = struct("Monitor", [optField("connector", STR), field("workArea", Rect)]);
const LmPlaceWin = struct("PlaceWin", [field("id", U64), field("live", BOOL), field("onAll", BOOL, no), optField("workspace", I64), field("monitor", I64), field("frame", Rect),
  ...bools(["maximized", "anyMaximized", "fullscreen", "minimized", "above"], no)]);
const PlaceFacts = struct("PlaceFacts", [field("window", LmPlaceWin), field("nWorkspaces", I64), field("monitors", VEC(LmMonitor))]);
const StackWin = struct("StackWin", [field("id", U64), field("monitor", I64), field("live", BOOL), field("minimized", BOOL, no)]);
const AppInfo = struct("AppInfo", [field("id", STR), field("stopped", BOOL), optField("executable", STR)]);
const AutostartEntry = struct("AutostartEntry", [field("name", STR), field("hidden", BOOL, no), field("enabled", BOOL, yes), optField("exec", STR)]);
const ApiWin = struct("Win", [field("id", U64), field("title", STR), optField("app", STR), ...bools(["normal", "skipTaskbar", "transient"]), field("monitor", I64),
  field("frame", Rect), optField("workspace", I64), ...bools(["maximized", "fullscreen", "minimized", "focused"])]);
const ApiPlaceWin = struct("PlaceWin", [field("normal", BOOL), field("monitor", I64), ...bools(["maximized", "anyMaximized", "fullscreen", "minimized"])]);
const ApiSpot = struct("Spot", [field("connector", STR), ...["x", "y", "width", "height"].map((k) => field(k, F64))]);

function arg(a, i, name, T) {
  try {
    return T(a[i] === undefined ? null : a[i]);
  } catch (e) {
    if (e instanceof DeError) throw new Error(`argument ${i} (${name}): ${e.message}`);
    throw e;
  }
}
/** An optional argument: missing or null gives the default, like a JS default parameter. */
const opt = (a, i, name, T, dflt) => (isNull(a[i]) ? dflt : arg(a, i, name, T));

// serde_json writes NaN and +-Infinity as null
const fin = (v) => (isFinite(v) ? v : null);
const outRect = (r) => ({ x: fin(r.x), y: fin(r.y), width: fin(r.width), height: fin(r.height) });

// ---- lib.rs, fit.rs -------------------------------------------------------------

// Rust's f64::min / f64::max as built to wasm: NaN gives the other one, equal
// values (+0 / -0) give the second.
const fmin = (a, b) => (b !== b || a < b ? a : b);
const fmax = (a, b) => (b !== b || a > b ? a : b);
/** JavaScript's `Math.min` / `Math.max` over a list: NaN wins, like in JS. */
const jsMin = (a, b) => (a !== a || b !== b ? NaN : fmin(a, b));
const jsMax = (a, b) => (a !== a || b !== b ? NaN : fmax(a, b));
/** JavaScript's `Math.round`: halves round up (towards +infinity). */
const jsRound = (x) => {
  const f = Math.floor(x);
  return x - f >= 0.5 ? f + 1 : f;
};
/** Rust's f64::round: halves away from zero. */
const round = (x) => {
  const t = Math.trunc(x);
  return Math.abs(x - t) >= 0.5 ? t + Math.sign(x) : t;
};
const rectEq = (a, b) => a.x === b.x && a.y === b.y && a.width === b.width && a.height === b.height;

/** keep-onscreen: the frame shrunk to fit the work area, then moved fully inside it. */
function fitToWorkArea(frame, workArea) {
  const width = jsMin(frame.width, workArea.width);
  const height = jsMin(frame.height, workArea.height);
  const x = jsMin(jsMax(frame.x, workArea.x), workArea.x + workArea.width - width);
  const y = jsMin(jsMax(frame.y, workArea.y), workArea.y + workArea.height - height);
  return { x, y, width, height };
}

// ---- keep_model.rs: keep-onscreen's decisions -----------------------------------

/** The window types that are kept on screen. */
const FIT_TYPES = ["NORMAL", "DIALOG", "MODAL_DIALOG"];

/** The frame the window has to be moved and resized to, or null to leave it:
 * it is maximized or full screen, is not a normal window or dialog, has no
 * monitor, or already fits. */
function fit(w) {
  if (w.maximized || w.fullscreen || w.monitor < 0 || !FIT_TYPES.includes(w.windowType)) return null;
  const r = fitToWorkArea(w.frame, w.workArea);
  return rectEq(r, w.frame) ? null : r;
}

/** GNOME Shell's own password dialogs, by class name. */
const PASSWORD_DIALOGS = ["AuthenticationDialog", "KeyringDialog", "NetworkSecretDialog", "ShellMountPasswordDialog"];
const isPasswordDialog = (className) => PASSWORD_DIALOGS.includes(className);
/** Before the dialog opens: should its overlay be switched off? `dim` is password-prompt-dim. */
const promptBefore = (className, dim) => isPasswordDialog(className) && !dim;
/** After the dialog opened: the monitor to move it to, or null to leave it. */
const promptAfter = (className, monitor) => (isPasswordDialog(className) && monitor >= 0 ? monitor : null);

const cmp = (a, b) => (a < b ? -1 : a > b ? 1 : 0);
function monitorPlace(i, monitors) {
  if (monitors.length < 2) return "";
  // Left to right, top to bottom for monitors in one column (the index keeps Rust's stable sort).
  const order = monitors.map((_, j) => j).sort((a, b) => cmp(monitors[a].x, monitors[b].x) || cmp(monitors[a].y, monitors[b].y) || a - b);
  const pos = Math.max(0, order.indexOf(i));
  if (pos === 0) return "leftmost";
  if (pos === order.length - 1) return "rightmost";
  return pos === 1 ? "2nd from the left" : pos === 2 ? "3rd from the left" : `${pos + 1}th from the left`;
}

function monitorLabel(i, monitors) {
  const m = monitors[i];
  const parts = [m.connector ?? ""];
  if (m.name) parts.push(m.name);
  parts.push(`${m.width}×${m.height}`);
  const where = monitorPlace(i, monitors);
  if (where) parts.push(where);
  return parts.join(" · ");
}

/** The choices of the "password prompts open on" list: GNOME's default, then
 * every connected monitor. `saved` is the connector in password-prompt-monitor
 * ('' or null = off). */
function promptChoices(monitors, saved) {
  const labels = ["Under the pointer (GNOME default)"];
  const values = [""];
  const named = monitors.filter((m) => m.connector);
  named.forEach((m, i) => {
    if (values.includes(m.connector)) return;
    labels.push(monitorLabel(i, named));
    values.push(m.connector);
  });
  // A saved monitor that is unplugged now stays in the list (and selected).
  saved = saved ?? "";
  if (saved && !values.includes(saved)) {
    labels.push(`${saved} (not connected now: prompts open under the pointer)`);
    values.push(saved);
  }
  return { labels, values, selected: values.indexOf(saved) };
}

// ---- layout.rs: spots, title matching, stacking ---------------------------------

/** The frame as fractions of the work area (4 decimals). */
function toSpot(frame, workArea) {
  const q = (v, of) => (of > 0 ? jsRound((v / of) * 10000) / 10000 : 0);
  return {
    fx: q(frame.x - workArea.x, workArea.width),
    fy: q(frame.y - workArea.y, workArea.height),
    fw: q(frame.width, workArea.width),
    fh: q(frame.height, workArea.height),
  };
}

/** The spot back in pixels on this work area, fully inside it. */
function fromSpot(spot, workArea) {
  const frame = {
    x: workArea.x + jsRound(spot.fx * workArea.width),
    y: workArea.y + jsRound(spot.fy * workArea.height),
    width: fmax(jsRound(spot.fw * workArea.width), 1),
    height: fmax(jsRound(spot.fh * workArea.height), 1),
  };
  return fitToWorkArea(frame, workArea);
}

// Unicode classes for title words (Rust's char::is_alphanumeric) and for the
// final-sigma rule of str::to_lowercase, which V4's toLowerCase does not apply:
// runs over all code points of base-36 length + class: A not alphanumeric,
// B alphanumeric, C alphanumeric and Cased, D alphanumeric and Case_Ignorable.
// Unicode 17 (Rust 1.99, node 22). kde/tests/core-model-diff.mjs checks it
// against node's \p{...} and prints a new one when they differ.
const UCLASS_RUNS =
  "1cAaB7AqC6AqC1bA1C7A2B1A1C3A1B1C1A3B1AnC1AvC1A5fC1B4C4B5sC2BqCiD4AcDeA5D7A1D1A1D2eA1DtAdD4C1D1A2C2A1D3C1A1C6A1C1A3C1A1C1AkC1A2bC1A3vC8A4mC1A" +
  "12C2A1D6A15C13AeD1A1D1A2D1A2D1A1D8ArB4A4BtAbD5AwB1DaBdD1A7DaB4A2B1D2rB1A1B7D4A8D4A1DfB2A1BgA1B1DuBgDdA2hBbD1BeA17B9A2D4A1D5AmB2D2AjDjApB7AbB" +
  "5AoB1A7B7A1D8A15B1DaAcD3A7D6AjD1jB1D1B1A4B8D4B1A3B4A3DaB2D2AaB1A1DfB1D2B1A8B2A2B2AmB1A7B1A1B3A4B3A4B4D2A2B2A2B1A1B8A1B4A2B1A3B2D2AcB2A6B2A1B" +
  "4A2D1B1A6B4A2B2AmB1A7B1A2B1A2B1A2B4A3B2D4A2D2A2D4A1D7A4B1A1B7AaB2D3B1DbA2D1B1A9B1A3B1AmB1A7B1A2B1A5B3A4B5D1A2D1B1A2B3A1BfA2B2D2AaB9A1B3D4A1D" +
  "2B1A8B2A2B2AmB1A7B1A2B1A5B3A2B1D1B4D2A2B2A2B9A1D1B4A2B1A3B2D2AaB1A7BaA1D1B1A6B3A3B1A4B3A2B1A1B1A2B3A2B3A3B3AcB4A2B1D2B3A3B1A3B3A1B6A1BeAdBdA" +
  "1D3B1D8B1A3B1AnB1AgB3A1B3D4B1A3D1A3D8A2D1A3B1A2B2A2B2D2AaB8A7B1A1B1D2B1A8B1A3B1AnB1AaB1A5B3A2B1D5B1A1D2B1A2B1D8A2B5A3B1A2B2D2AaB1A3BcA2DbB1A" +
  "3B1A15B2A4B4D1A3B1A3B1A1B5AeB2D2AjB1A6B1A1D2B1AiB3AoB1A9B1A1B2A7B8A3B3D1A1D1A8B6AaB2A2BdA1cB1D2B7D5A6B1D6A1D2AaB13A2B1A1B1A5B1AoB1A1B1AaB1D2" +
  "B6D1A2D1B2A5B1A1D6A1D2AaB2A4BwA1BvAkBcA8B1A10B4AeD1B4D4A5BbD1A10D1vA19B4D1B5D1A1B2A2B2DbB6A8B2D4B3DgB4DdB1D2B2D6B1DfB1D2A12C1A1C5A1C2A17C1A1" +
  "D3C95B1A4B2A7B1A1B1A4B2A15B1A4B2AxB1A4B2A7B1A1B1A4B2AfB1A1lB1A4B2A1vBeAkB3AgBgA2eC2A6C3Ah8B2AhB1AqB5A23B3AbB7AiB2DbAjB2DcAiB2DcAdB1A3B1A2DcA" +
  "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" +
  "2B15AwB2pA37B6ppA4D1A7D1A2D1A83BfA1BtA3B2A1BeA4B8Ab0B1s4A2zB5AdB3A9B7AaB4A1D381AaB152AkBcAkB30ApB3rA2dC1A1zC1A2C2A1C2A2C2A4C1AcC1A1C1A7C1A1t" +
  "C1A4C2A8C1A7C1AsC1A4C1A5C1A1C3A7C1A9gC2ApC1ApC1AvC1ApC1AvC1ApC1AvC1ApC1AvC1ApC1A8C2A1eB1dsAaC1BkC6A6C5xA7D1AhD2A7D1A2D1A5D5A1qDxA1D34A19BaA7" +
  "D2AaB4A1B8xAuBiA18B4AaBd2ArB1D4AaB5yAuB2AbB5hAvB1A3B1D2B1D7B2D5B1D8A1B1D68A7B1A4B1A2B1AfB1A5hB2A9B1cA1wC3A1D3A1D4AaBlzA1nB1A3B1A4B24A19B1AfB" +
  "5eA4B1ArB1A2B1A1B2A1B1AaB1A4B1A1B1A1B6A1B4A1B1A1B1A1B1A3B1A2B1A1B2A1B1A1B1A1B1A1B1A1B1A2B1A1B2A4B1A7B1A4B1A4B1A1B1AaB1AhB5A3B1A5B1AhBg4AdBzA" +
  "qC6AqC6AqC21yAaBsmAwyoBwA3dqB2A4geB2A5rlBfAhaB1wiAf2B15uA3t7B5A6juBjdl2A";
const ucStart = [], ucClass = [];
{
  let cp = 0;
  const re = /([0-9a-z]+)([A-D])/g;
  for (let m; (m = re.exec(UCLASS_RUNS)); ) {
    ucStart.push(cp);
    ucClass.push(m[2].charCodeAt(0) - 65);
    cp += parseInt(m[1], 36);
  }
}
/** 0 not alphanumeric, 1 alphanumeric, 2 and Cased, 3 and Case_Ignorable */
function uclass(cp) {
  let lo = 0, hi = ucStart.length - 1;
  while (lo < hi) {
    const mid = (lo + hi + 1) >> 1;
    if (ucStart[mid] <= cp) lo = mid;
    else hi = mid - 1;
  }
  return ucClass[lo];
}

/** str::to_lowercase of a word: Σ is ς at the end of a word (Final_Sigma). */
function lowercase(w) {
  if (!w.includes("Σ")) return w.toLowerCase();
  const cs = Array.from(w);
  // skip Case_Ignorable, then: is it Cased?
  const casedNext = (i, step) => {
    for (; i >= 0 && i < cs.length; i += step) {
      const c = uclass(cs[i].codePointAt(0));
      if (c !== 3) return c === 2;
    }
    return false;
  };
  return cs.map((c, i) => (c !== "Σ" ? c.toLowerCase() : casedNext(i - 1, -1) && !casedNext(i + 1, 1) ? "ς" : "σ")).join("");
}

function words(s) {
  const out = [];
  let cur = "";
  for (const ch of s) {
    if (uclass(ch.codePointAt(0)) !== 0) cur += ch;
    else if (cur) {
      out.push(lowercase(cur));
      cur = "";
    }
  }
  if (cur) out.push(lowercase(cur));
  out.sort(); // only the set counts: UTF-16 order instead of Rust's byte order is fine
  return out.filter((w, i) => i === 0 || w !== out[i - 1]);
}

/** How alike two titles are: 2 when equal, else the share of words they have in common (0..=1). */
function titleScore(a, b) {
  if (a === b) return 2;
  const wa = words(a), wb = words(b);
  if (!wa.length || !wb.length) return 0;
  const common = wa.filter((w) => wb.includes(w)).length;
  return (common * 2) / (wa.length + wb.length);
}

/** The saved window ({app, title}) a new window of `app` with `title` should take:
 * one of the same app that is not `used` yet, the best title match first; with
 * equal scores the one saved first. */
function matchWindow(saved, used, app, title) {
  let best = null;
  saved.forEach((s, i) => {
    if (s.app !== app || used[i] === true) return;
    const score = titleScore(s.title, title);
    if (best === null || score > best[1]) best = [i, score];
  });
  return best && best[0];
}

/** After window `newIndex` is placed, raise these (saved indices, in this order):
 * the new window and every placed window ({index, monitor}) on its monitor that
 * was saved above it, bottom first. */
function restackOrder(placed, newIndex) {
  const p = placed.find((q) => q.index === newIndex);
  if (!p) return [];
  const order = placed.filter((q) => q.monitor === p.monitor && q.index >= newIndex).map((q) => q.index);
  order.sort(byNumber);
  return order.filter((x, i) => i === 0 || x !== order[i - 1]);
}

// ---- layout_model.rs: nero-layout's bookkeeping --------------------------------

/** The version of the layout file. */
const FILE_VERSION = 1;
/** A Shell process younger than this (seconds) is taken as a fresh login. */
const LOGIN_UPTIME_S = 120;

const defaultModel = () => ({ lastWritten: null, lastCount: 0, pendingShrink: null, restore: null, run: 0, claimed: [] });

/** One entry of the file (a parsed Value) with only well-formed fields, or null
 * when it has no app: one wrong field must not make the whole list unusable. */
function cleanEntry(e) {
  if (!isJsonObj(e)) return null;
  const app = e.app;
  if (typeof app !== "string" || app === "") return null;
  const num = (v) => (v instanceof Num && isFinite(v.f) ? v.f : null);
  let spot = null;
  if (isJsonObj(e.spot)) {
    const s = e.spot, fx = num(s.fx), fy = num(s.fy), fw = num(s.fw), fh = num(s.fh);
    if (fx !== null && fy !== null && fw !== null && fh !== null) spot = { fx, fy, fw, fh };
  }
  // as_i64, or a whole f64 below 1e15
  const whole = (v) => {
    if (!(v instanceof Num)) return null;
    if (v.k === "i" || (v.k === "u" && le(v.s, I64_MAX))) return v.f; // shortcut: exact up to 2^53 only, like every JS number
    return Number.isInteger(v.f) && Math.abs(v.f) < 1e15 ? v.f + 0 : null;
  };
  const ws = whole(e.workspace);
  const flag = (k) => e[k] === true;
  return {
    app,
    title: typeof e.title === "string" ? e.title : "",
    connector: typeof e.connector === "string" ? e.connector : null,
    spot,
    workspace: ws !== null && ws >= 0 ? ws : -1,
    sticky: flag("sticky"),
    maximized: flag("maximized"),
    fullscreen: flag("fullscreen"),
    minimized: flag("minimized"),
    above: flag("above"),
  };
}

/** The file's windows, cleaned, and the time it was saved: [entries, savedAt];
 * null when the text is not a layout file of this version. */
function parseFile(text) {
  let data;
  try {
    data = parseJson(text);
  } catch (e) {
    if (e === BAD_JSON) return null;
    throw e;
  }
  if (!isJsonObj(data)) return null;
  const v = data.version;
  if (!(v instanceof Num && v.k === "u" && v.s === String(FILE_VERSION))) return null;
  if (!Array.isArray(data.windows)) return null;
  const savedAt = typeof data.saved === "string" ? data.saved : "";
  return [data.windows.map(cleanEntry).filter((e) => e !== null), savedAt];
}

const entryJson = (e) => ({
  app: e.app,
  title: e.title,
  connector: e.connector,
  spot: e.spot && { fx: new Float(e.spot.fx), fy: new Float(e.spot.fy), fw: new Float(e.spot.fw), fh: new Float(e.spot.fh) },
  workspace: e.workspace,
  sticky: e.sticky,
  maximized: e.maximized,
  fullscreen: e.fullscreen,
  minimized: e.minimized,
  above: e.above,
});
const canonical = (windows) => writeJson(windows.map(entryJson), false);

/** What a shrink must keep for two saves in a row: the sorted app ids only
 * (titles, places and stacking change all the time). */
const shrinkKey = (windows) => writeJson(windows.map((e) => e.app).sort(), false);

/** What JS needs after reading the file at enable: {model, hasSaved}. */
function start(file) {
  const model = defaultModel();
  const parsed = file === null ? null : parseFile(file);
  if (parsed) {
    model.lastWritten = canonical(parsed[0]);
    model.lastCount = parsed[0].length;
  }
  return { model, hasSaved: parsed !== null };
}

/** The text of a layout file. */
const fileText = (windows, savedAt) => writeJson({ version: FILE_VERSION, saved: savedAt, windows: windows.map(entryJson) }, true) + "\n";

// ---- login ----

// Rust's str::trim (White_Space) and f64::from_str
const trim = (s) => s.replace(/^[\t-\r \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+|[\t-\r \u0085\u00a0\u1680\u2000-\u200a\u2028\u2029\u202f\u205f\u3000]+$/g, "");
function parseF64(s) {
  if (!/^[+-]?(?:inf|infinity|nan|(?:[0-9]+\.?[0-9]*|\.[0-9]+)(?:e[+-]?[0-9]+)?)$/i.test(s)) return null;
  const b = s.toLowerCase().replace(/^[+-]/, "");
  if (b === "nan") return NaN;
  if (b === "inf" || b === "infinity") return s[0] === "-" ? -Infinity : Infinity;
  return Number(s);
}

/** Seconds since this process started, from /proc/self/stat and /proc/uptime
 * (clock ticks taken as 100 per second, as on Linux). */
function processUptime(stat, uptime) {
  const at = stat.lastIndexOf(")");
  if (at < 0) return null;
  // Rust slices at the byte after ") ": that char must exist and be one byte (ASCII)
  if (!(stat.charCodeAt(at + 1) < 0x80)) return null;
  // after the name: state is field 3, starttime field 22 -> index 19 here
  const ticks = stat.slice(at + 2).split(" ")[19];
  const startTicks = ticks === undefined ? null : parseF64(ticks);
  if (startTicks === null) return null;
  const up = parseF64(trim(uptime.split(" ")[0]));
  if (up === null) return null;
  const s = up - startTicks / 100;
  return isFinite(s) ? s : null;
}

/** Is this enable a login? */
function atLogin(doneBefore, startingUp, stat, uptime) {
  if (doneBefore) return false;
  if (startingUp) return true;
  if (stat === null || uptime === null) return false;
  const s = processUptime(stat, uptime);
  return s !== null && s < LOGIN_UPTIME_S;
}

// ---- saving ----

/** The app a window is saved under: dialogs, helper windows and windows without
 * a taskbar button are not saved. */
const appOf = (w) => (!w.normal || w.skipTaskbar || w.transient ? null : w.app || null);

/** The windows to save, in stacking order. */
function snapshot(wins, opts) {
  const out = [];
  for (const w of wins) {
    const app = appOf(w);
    if (app === null || opts.skip.includes(app) || w.monitor < 0) continue;
    // With workspaces on the primary monitor only, windows on the other monitors
    // are on all workspaces anyway: that is not a choice to restore.
    const otherMonitor = opts.onlyOnPrimary && w.monitor !== opts.primary;
    const sticky = w.onAll && !otherMonitor;
    out.push({
      app,
      title: w.title,
      connector: w.connector,
      spot: toSpot(w.frame, w.workArea),
      workspace: sticky || otherMonitor ? -1 : w.workspace ?? -1,
      sticky,
      maximized: w.maximized,
      fullscreen: w.fullscreen,
      minimized: w.minimized,
      above: w.above,
    });
  }
  return out;
}

/** Drop the claimed ids of windows that are gone (`ids` = every window now). */
function forgetGone(model, ids) {
  if (ids !== null) model.claimed = model.claimed.filter((id) => ids.includes(id));
  return model;
}

/** A periodic save (or a forced one): {model, write}. Nothing is written while a
 * restore runs, or when nothing changed; a smaller list only when it is still the
 * same at the next save. */
function save(model, wins, opts, force, now) {
  if (model.restore !== null && !force) return { model, write: null };
  const windows = snapshot(wins, opts);
  const text = canonical(windows);
  if (model.lastWritten === text) {
    // back to what is on disk: a shrink seen before no longer counts as seen
    model.pendingShrink = null;
    return { model, write: null };
  }
  const key = shrinkKey(windows);
  if (!force && windows.length < model.lastCount && model.pendingShrink !== key) {
    model.pendingShrink = key;
    return { model, write: null };
  }
  model.pendingShrink = null;
  const write = fileText(windows, now);
  model.lastWritten = text;
  model.lastCount = windows.length;
  return { model, write };
}

// ---- restoring ----

/** End the restore. With `run`, only if that run is still the current one. */
function restoreEnd(model, run) {
  if (run === null || run === model.run) model.restore = null;
  return model;
}

/** Start a restore from the file text: {model, run, count, savedAt}. */
function restoreStart(model, file, skip, manual) {
  model = restoreEnd(model, null);
  if (manual) model.claimed = [];
  const [all, savedAt] = (file === null ? null : parseFile(file)) || [[], ""];
  const saved = all.filter((e) => !skip.includes(e.app));
  if (!saved.length) return { model, run: null, count: 0, savedAt };
  model.run += 1;
  const run = model.run, count = saved.length;
  model.restore = { run, saved, used: saved.map(() => false), placed: [], came: [] };
  return { model, run, count, savedAt };
}

/** restoreEnd for JS, which also needs to know whether it ended: {model, ended}. */
function end(model, run) {
  model = restoreEnd(model, run);
  return { model, ended: model.restore === null };
}

/** Does this window ({id, snap, live}) take one of the saved places? {model, run}.
 * `others` = every window now, or null: places of closed windows (a splash) are
 * free again, and a place whose title another window of the app has exactly is
 * kept for it. */
function claim(model, w, others) {
  const nothing = () => ({ model, run: null });
  if (!w.live || model.claimed.includes(w.id)) return nothing();
  const app = appOf(w.snap);
  if (app === null) return nothing();
  const r = model.restore;
  if (r === null) return nothing();
  // a model from JS with a short `used` list must not trap
  while (r.used.length < r.saved.length) r.used.push(false);
  if (others) {
    r.placed = r.placed.filter(([id, i]) => {
      const open = others.some((o) => o.id === id);
      if (!open && i < r.used.length) r.used[i] = false;
      return open;
    });
  }
  const taken = r.used.slice();
  for (const o of others ?? []) {
    if (o.id === w.id || o.snap.title === w.snap.title || model.claimed.includes(o.id) || appOf(o.snap) !== app) continue;
    const j = r.saved.findIndex((e, k) => !taken[k] && e.app === app && e.title === o.snap.title);
    if (j >= 0) taken[j] = true;
  }
  const i = matchWindow(r.saved, taken, app, w.snap.title);
  if (i === null) return nothing();
  r.used[i] = true;
  r.placed.push([w.id, i]);
  if (!r.came.includes(i)) r.came.push(i);
  model.claimed.push(w.id);
  model.claimed.sort(byNumber);
  return { model, run: r.run };
}

/** The steps that put a claimed window on its saved place. With `run`, only
 * while that restore is still the current one. Steps are {do: ...} (Action). */
function layoutPlace(model, facts, run) {
  const w = facts.window;
  const r = model.restore;
  if (r === null || (run !== null && run !== r.run)) return [];
  const p = r.placed.find((q) => q[0] === w.id);
  const e = p && r.saved[p[1]];
  if (!e) return [];
  if (!w.live) return []; // closed meanwhile
  const out = [];
  if (e.sticky) {
    if (!w.onAll) out.push({ do: "stick" });
  } else if (e.workspace >= 0 && facts.nWorkspaces > 0) {
    // with dynamic workspaces the last one is empty; filling it adds the next
    const index = Math.min(e.workspace, facts.nWorkspaces - 1);
    if (w.workspace !== index) out.push({ do: "workspace", index });
  }
  const m = e.connector === null ? -1 : facts.monitors.findIndex((x) => x.connector === e.connector);
  // fullscreen is never put back: a window restored fullscreen hides the taskbar on its monitor
  let fullscreen = w.fullscreen, anyMax = w.anyMaximized, maximized = w.maximized;
  // a monitor that is not connected: leave the window where it opened, but its flags still apply
  if (m >= 0) {
    if (fullscreen && !e.fullscreen) {
      out.push({ do: "unfullscreen" });
      fullscreen = false;
    }
    if (anyMax && !e.maximized) {
      out.push({ do: "unmaximize" });
      anyMax = false;
      maximized = false;
    }
    const moved = w.monitor !== m;
    if (moved) out.push({ do: "toMonitor", monitor: m });
    if (e.spot !== null) {
      const rect = fromSpot(e.spot, facts.monitors[m].workArea);
      // after a monitor move the frame is not known here: always set it then
      // not for one saved maximized or fullscreen: its saved frame would become its normal size
      if (!anyMax && !fullscreen && !e.maximized && !e.fullscreen && (moved || !rectEq(rect, w.frame))) out.push({ do: "moveResize", rect: outRect(rect) });
    }
  }
  if (e.maximized && !maximized) out.push({ do: "maximize" });
  if (e.above && !w.above) out.push({ do: "above" });
  if (e.minimized && !w.minimized) out.push({ do: "minimize" });
  else if (!e.minimized && w.minimized) out.push({ do: "unminimize" });
  return out;
}

/** The window ids to raise, in this order, after window `id` was placed. */
function restack(model, wins, id) {
  const r = model.restore;
  if (r === null) return [];
  const indexOf = (wid) => {
    const p = r.placed.find((q) => q[0] === wid);
    return p ? p[1] : null;
  };
  const newIndex = indexOf(id);
  if (newIndex === null) return [];
  const live = [];
  for (const w of wins) {
    if (!w.live || w.minimized) continue;
    const index = indexOf(w.id);
    if (index === null || w.monitor < -2147483648 || w.monitor > 2147483647) continue; // i32::try_from
    live.push([w.id, { index, monitor: w.monitor }]);
  }
  return restackOrder(live.map((p) => p[1]), newIndex)
    .map((i) => live.find((p) => p[1].index === i))
    .filter((p) => p)
    .map((p) => p[0]);
}

/** The apps of saved windows no window took (yet), each once. A place that had a window
 * in this restore does not count: closed since, it stays closed. */
function missingApps(model) {
  const r = model.restore;
  if (r === null) return [];
  const seen = new Set();
  const out = [];
  // a short `used` list from JS: an entry past its end was not taken yet
  r.saved.forEach((e, i) => {
    if (r.used[i] === true || r.came.includes(i) || seen.has(e.app)) return;
    seen.add(e.app);
    out.push(e.app);
  });
  return out;
}

const basename = (p) => p.slice(p.lastIndexOf("/") + 1);
/** Programs that start another program, so their name says nothing about the app. */
const WRAPPERS = ["flatpak", "env", "sh", "bash", "python3", "snap"];

/** Which of the missing apps to start ({start, autostart}), with `run` the
 * current restore. Running apps and apps the session autostarts are left alone. */
function launchPlan(model, run, apps, autostart) {
  const plan = { start: [], autostart: [] };
  if (model.restore === null || model.restore.run !== run) return plan;
  const names = new Set();
  // the user's folder comes first: its entry of a name hides the system one
  const seen = new Set();
  for (const a of autostart) {
    if (seen.has(a.name)) continue;
    seen.add(a.name);
    if (a.hidden || !a.enabled) continue;
    names.add(a.name);
    // a wrapper (`flatpak run x`) names no app: match those by file name only
    const x = a.exec === null ? "" : basename(a.exec);
    if (x && !WRAPPERS.includes(x)) names.add(x);
  }
  for (const id of missingApps(model)) {
    const app = apps.find((a) => a.id === id);
    if (!app || !app.stopped) continue;
    const exe = app.executable === null ? null : basename(app.executable);
    if (names.has(id) || (exe !== null && names.has(exe))) plan.autostart.push(id);
    else plan.start.push(id);
  }
  return plan;
}

// ---- api.rs: the window API (io.github.LudaLunizz.Nero.Windows) ---------------

const round3 = (v) => round(v * 1000) / 1000;
const share = (v, total) => (total <= 0 ? 0 : round3(v / total));
/** Start and size as shares; the end is rounded, not the size (see api.rs). */
const shares = (from, size, total) => {
  const a = share(from, total);
  return [a, round3(share(from + size, total) - a)];
};

/** The app windows (what a taskbar shows), in the order given, with their place
 * as shares of the work area. */
function list(wins, monitors) {
  return wins
    .filter((w) => w.normal && !w.skipTaskbar && !w.transient)
    .map((w) => {
      const m = w.monitor >= 0 && w.monitor < monitors.length ? monitors[w.monitor] : null;
      const wa = m ? m.workArea : w.frame;
      const [x, width] = shares(w.frame.x - wa.x, w.frame.width, wa.width);
      const [y, height] = shares(w.frame.y - wa.y, w.frame.height, wa.height);
      return {
        id: w.id,
        title: w.title,
        app: w.app,
        connector: m ? m.connector : null,
        workspace: w.workspace,
        x: fin(x),
        y: fin(y),
        width: fin(width),
        height: fin(height),
        maximized: w.maximized,
        fullscreen: w.fullscreen,
        minimized: w.minimized,
        focused: w.focused,
      };
    });
}

/** The monitors as the API lists them. */
const listMonitors = (monitors, primary) =>
  monitors.map((m, index) => ({ index, connector: m.connector, workArea: m.workArea, primary: index === primary }));

/** Smallest window side, as a share of the work area. */
const MIN_SHARE = 0.05;
/** Rounding room for "x + width <= 1". */
const EPS = 1e-6;

/** The steps that put `w` on `spot`; throws why not. */
function apiPlace(w, spot, monitors) {
  if (!w.normal) throw new Error("only app windows can be placed");
  if (![spot.x, spot.y, spot.width, spot.height].every(isFinite)) throw new Error("x, y, width and height must be numbers");
  if (spot.x < 0 || spot.y < 0) throw new Error("x and y must be 0 or more");
  if (spot.width < MIN_SHARE || spot.height < MIN_SHARE) throw new Error("width and height must be at least 0.05");
  if (spot.x + spot.width > 1 + EPS || spot.y + spot.height > 1 + EPS)
    throw new Error("the spot must fit on the monitor (x + width and y + height at most 1)");
  const index = monitors.findIndex((m) => m.connector === spot.connector);
  if (index < 0) throw new Error(`no monitor ${debugStr(spot.connector)}`);
  const wa = monitors[index].workArea;
  // edges rounded, not sizes: rounding x and width apart can end 1 px past the work area
  const left = round(wa.x + spot.x * wa.width), top = round(wa.y + spot.y * wa.height);
  const rect = {
    x: left,
    y: top,
    width: round(wa.x + (spot.x + spot.width) * wa.width) - left,
    height: round(wa.y + (spot.y + spot.height) * wa.height) - top,
  };
  const steps = [];
  if (w.fullscreen) steps.push({ do: "unfullscreen" });
  if (w.maximized || w.anyMaximized) steps.push({ do: "unmaximize" });
  if (w.minimized) steps.push({ do: "unminimize" });
  if (w.monitor !== index) steps.push({ do: "toMonitor", monitor: index });
  steps.push({ do: "moveResize", rect: outRect(rect) });
  return steps;
}

/** What `Act` can do to a window. */
const ACTS = ["focus", "maximize", "unmaximize", "minimize", "close", "standby", "wake"];
/** `name` checked against the actions `Act` knows. */
function act(name) {
  if (!ACTS.includes(name)) throw new Error(`unknown action ${debugStr(name)} (focus, maximize, unmaximize, minimize, close, standby, wake)`);
  return name;
}

// ---- abi.rs: the ko*, ly* and api* functions --------------------------------------

export const fns = {
  koFit: (...a) => {
    const r = fit(arg(a, 0, "window", FitWin));
    return r && outRect(r);
  },
  koPromptBefore: (...a) => promptBefore(arg(a, 0, "className", STR), arg(a, 1, "dim", BOOL)),
  koPromptAfter: (...a) => promptAfter(arg(a, 0, "className", STR), arg(a, 1, "monitor", I64)),
  koPromptChoices: (...a) => promptChoices(arg(a, 0, "monitors", VEC(KmMonitor)), opt(a, 1, "saved", OPT(STR), null)),
  lyStart: (...a) => start(opt(a, 0, "file", OPT(STR), null)),
  lyAtLogin: (...a) =>
    atLogin(arg(a, 0, "doneBefore", BOOL), arg(a, 1, "startingUp", BOOL), opt(a, 2, "stat", OPT(STR), null), opt(a, 3, "uptime", OPT(STR), null)),
  lySave: (...a) => {
    // ids of all windows now (optional): closed ones are dropped from `claimed`
    const model = forgetGone(arg(a, 0, "model", ModelDe), opt(a, 5, "ids", OPT(VEC(U64)), null));
    return save(model, arg(a, 1, "windows", VEC(SnapWin)), arg(a, 2, "opts", SnapOpts), arg(a, 3, "force", BOOL), arg(a, 4, "now", STR));
  },
  lyRestoreStart: (...a) =>
    restoreStart(arg(a, 0, "model", ModelDe), opt(a, 1, "file", OPT(STR), null), arg(a, 2, "skip", VEC(STR)), arg(a, 3, "manual", BOOL)),
  lyRestoreEnd: (...a) => end(arg(a, 0, "model", ModelDe), opt(a, 1, "run", OPT(U64), null)),
  // a[2]: every window now (optional), see claim
  lyClaim: (...a) => claim(arg(a, 0, "model", ModelDe), arg(a, 1, "window", ClaimWin), opt(a, 2, "windows", OPT(VEC(ClaimWin)), null)),
  lyPlace: (...a) => layoutPlace(arg(a, 0, "model", ModelDe), arg(a, 1, "facts", PlaceFacts), opt(a, 2, "run", OPT(U64), null)),
  lyRestack: (...a) => restack(arg(a, 0, "model", ModelDe), arg(a, 1, "windows", VEC(StackWin)), arg(a, 2, "id", U64)),
  lyMissingApps: (...a) => missingApps(arg(a, 0, "model", ModelDe)),
  lyLaunchPlan: (...a) =>
    launchPlan(arg(a, 0, "model", ModelDe), arg(a, 1, "run", U64), arg(a, 2, "apps", VEC(AppInfo)), arg(a, 3, "autostart", VEC(AutostartEntry))),
  apiList: (...a) => list(arg(a, 0, "windows", VEC(ApiWin)), arg(a, 1, "monitors", VEC(LmMonitor))),
  apiMonitors: (...a) => listMonitors(arg(a, 0, "monitors", VEC(LmMonitor)), arg(a, 1, "primary", I64)),
  apiPlace: (...a) => apiPlace(arg(a, 0, "window", ApiPlaceWin), arg(a, 1, "spot", ApiSpot), arg(a, 2, "monitors", VEC(LmMonitor))),
  apiAct: (...a) => act(arg(a, 0, "name", STR)),
};

/** The Rust functions under their own names, for kde/tests (internal shapes:
 * decoded values; ClaimWin is {id, snap, live}; actions are {do: ...}). */
export const internals = {
  fitToWorkArea, fit, isPasswordDialog, promptBefore, promptAfter, promptChoices,
  toSpot, fromSpot, titleScore, matchWindow, restackOrder,
  parseJson, cleanEntry, parseFile, fileText, start, processUptime, atLogin, snapshot, forgetGone, save,
  restoreStart, restoreEnd, end, claim, layoutPlace, restack, missingApps, launchPlan,
  list, listMonitors, apiPlace, act, defaultModel, decodeModel: ModelDe, readNumber, floatText, uclass, words,
};
