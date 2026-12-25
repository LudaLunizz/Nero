// The Rust unit tests of core/src/{keep_model,layout,layout_model,api}.rs (and the
// ones of core/tests/core.rs that cover them), ported to the JS core in
// kde/nero-kwin/contents/code/core-model.mjs, plus checks of what depends on the JS
// engine (float text, serde_json's number reading, lowercase, JSON escapes). Runs in
// node and in Qt's V4 (KWin's engine): main() returns "OK <n>" or "FAIL <what>".
//   node -e 'import("./kde/tests/core-model-unit.mjs").then(m => console.log(m.main()))'
//   kde/tests/.v4run kde/tests/core-model-unit.mjs
import { fns, internals as I } from "../nero-kwin/contents/code/core-model.mjs";

const R = (x, y, width, height) => ({ x, y, width, height });
const clone = (v) => JSON.parse(JSON.stringify(v));
const same = (a, b) => {
  if (typeof a === "number" && typeof b === "number") return Object.is(a, b);
  if (a === null || b === null || typeof a !== "object" || typeof b !== "object") return a === b;
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const ka = Object.keys(a), kb = Object.keys(b);
  return ka.length === kb.length && ka.every((k) => Object.prototype.hasOwnProperty.call(b, k) && same(a[k], b[k]));
};
class Fail extends Error {}
const eq = (got, want, what = "") => {
  if (!same(got, want)) throw new Fail(`${what} got ${JSON.stringify(got)}, want ${JSON.stringify(want)}`);
};
const ok = (cond, what = "") => {
  if (!cond) throw new Fail(`${what} is false`);
};
const throws = (f, what = "") => {
  try {
    f();
  } catch (e) {
    return e.message;
  }
  throw new Fail(`${what} did not throw`);
};

const tests = [];
const test = (name, f) => tests.push([name, f]);

// ---- keep_model.rs ----

const kwin = (windowType, frame) => ({ windowType, monitor: 0, frame, workArea: R(0, 32, 1000, 600), maximized: false, fullscreen: false });

test("fit_moves_and_shrinks", () => {
  eq(I.fit(kwin("NORMAL", R(-50, 0, 1200, 400))), R(0, 32, 1000, 400));
  // already inside: nothing
  eq(I.fit(kwin("DIALOG", R(10, 40, 100, 100))), null);
});

test("fit_leaves_what_it_should", () => {
  const off = R(-50, 0, 1200, 400);
  for (const t of ["DOCK", "MENU", "SPLASHSCREEN", "UTILITY", "DESKTOP"]) eq(I.fit(kwin(t, off)), null, t);
  for (const t of ["NORMAL", "DIALOG", "MODAL_DIALOG"]) ok(I.fit(kwin(t, off)) !== null, t);
  const w = kwin("NORMAL", off);
  w.maximized = true;
  eq(I.fit(w), null);
  w.maximized = false;
  w.fullscreen = true;
  eq(I.fit(w), null);
  w.fullscreen = false;
  w.monitor = -1;
  eq(I.fit(w), null);
});

test("password_prompts", () => {
  ok(I.promptBefore("AuthenticationDialog", false));
  ok(!I.promptBefore("AuthenticationDialog", true));
  ok(!I.promptBefore("SomeOtherDialog", false));
  eq(I.promptAfter("KeyringDialog", 1), 1);
  eq(I.promptAfter("KeyringDialog", 0), 0);
  eq(I.promptAfter("KeyringDialog", -1), null);
  eq(I.promptAfter("SomeOtherDialog", 1), null);
  for (const c of ["NetworkSecretDialog", "ShellMountPasswordDialog"]) ok(I.isPasswordDialog(c), c);
});

const mon = (connector, name, width, height, x, y) => ({ connector, name, width, height, x, y });
const three = () => [mon("DP-1", "Dell U2415", 1920, 1200, 1440, 0), mon("DP-3", "", 1440, 2560, 0, 0), mon("HDMI-2", "7inch", 1024, 600, 3360, 0)];

test("choices_off_lists_every_monitor", () => {
  const c = I.promptChoices(three(), "");
  eq(c.selected, 0);
  eq(c.values, ["", "DP-1", "DP-3", "HDMI-2"]);
  eq(c.labels[1], "DP-1 · Dell U2415 · 1920×1200 · 2nd from the left");
  eq(c.labels[2], "DP-3 · 1440×2560 · leftmost");
  ok(c.labels[3].endsWith("rightmost"));
});

test("choices_keep_the_saved_monitor", () => {
  eq(I.promptChoices(three(), "HDMI-2").selected, 3);
  const c = I.promptChoices(three(), "HDMI-1");
  eq([c.values.length, c.selected], [5, 4]);
  ok(c.labels[4].startsWith("HDMI-1 (not connected"));
});

test("choices_edge_cases", () => {
  let c = I.promptChoices([mon("DP-1", "Dell U2415", 1920, 1200, 0, 0), mon(null, "", 1, 1, 0, 0)], null);
  eq(c.values, ["", "DP-1"]);
  eq(c.labels[1], "DP-1 · Dell U2415 · 1920×1200");
  eq(c.selected, 0);
  // a repeated connector is listed once; four monitors get "4th"; one column sorts by y
  const m = [mon("A", "", 1, 1, 0, 0), mon("A", "", 1, 1, 5, 0), mon("B", "", 1, 1, 10, 0), mon("C", "", 1, 1, 15, 0), mon("D", "", 1, 1, 20, 0)];
  c = I.promptChoices(m, "");
  eq(c.values, ["", "A", "B", "C", "D"]);
  eq(c.labels[3], "C · 1×1 · 4th from the left");
  ok(I.promptChoices([mon("T", "", 1, 1, 0, 100), mon("U", "", 1, 1, 0, 0)], null).labels[1].endsWith("rightmost"));
});

// ---- layout.rs ----

const pl = (index, monitor) => ({ index, monitor });

test("restacking", () => {
  // saved bottom first: 4, 5 (verticals) below 6, 7 (horizontals) on monitor 0,
  // 2 on monitor 1. Window 6 opened late, above 7: raise 6, then 7 over it.
  const placed = [pl(7, 0), pl(4, 0), pl(2, 1), pl(5, 0), pl(6, 0)];
  eq(I.restackOrder(placed, 6), [6, 7]);
  eq(I.restackOrder(placed, 4), [4, 5, 6, 7]);
  eq(I.restackOrder(placed, 7), [7]);
  eq(I.restackOrder(placed, 2), [2]);
  eq(I.restackOrder(placed, 9), []);
});

const WA = R(1080, 1120, 2560, 1392);

test("spot_round_trip", () => {
  const f = R(1380, 1200, 1200, 800);
  eq(I.fromSpot(I.toSpot(f, WA), WA), f);
});

test("spot_follows_a_smaller_work_area_and_stays_inside", () => {
  eq(I.fromSpot({ fx: 0.5, fy: 0.5, fw: 0.8, fh: 0.8 }, R(0, 0, 1000, 500)), R(200, 100, 800, 400));
});

test("zero_work_area_gives_zero_spot", () => {
  eq(I.toSpot(R(5, 5, 5, 5), R(0, 0, 0, 0)).fw, 0);
});

test("matching", () => {
  const sv = (app, title) => ({ app, title });
  const saved = [sv("brave.desktop", "Inbox - Mail - Brave"), sv("org.gnome.Nautilus.desktop", "Downloads"), sv("brave.desktop", "GitHub - Nero - Brave")];
  const none = [false, false, false];
  // exact title wins over order
  eq(I.matchWindow(saved, none, "brave.desktop", "GitHub - Nero - Brave"), 2);
  // closest title
  eq(I.matchWindow(saved, none, "brave.desktop", "Pull requests - Nero - Brave"), 2);
  // nothing in common: first saved
  eq(I.matchWindow(saved, none, "brave.desktop", "New Tab"), 0);
  // used ones are skipped
  eq(I.matchWindow(saved, [true, false, false], "brave.desktop", "New Tab"), 2);
  // other app or all used: none
  eq(I.matchWindow(saved, none, "x.desktop", "Downloads"), null);
  eq(I.matchWindow(saved, [true, true, true], "brave.desktop", "x"), null);
});

// ---- layout_model.rs ----

const LWA = R(0, 32, 2560, 1408);
const snap = (app, title, monitor) => ({
  app, normal: true, skipTaskbar: false, transient: false, title, monitor, connector: ["DP-1", "HDMI-2"][monitor],
  frame: R(100, 132, 1280, 704), workArea: LWA, onAll: false, workspace: 0, maximized: false, fullscreen: false, minimized: false, above: false,
});
const file = (windows) => I.fileText(windows, "2026-11-27T06:00:00.000Z");
const opts0 = () => ({ skip: [], onlyOnPrimary: false, primary: 0 });
const cleanEntry = (text) => I.cleanEntry(I.parseJson(text));

test("clean_entry_keeps_what_is_good", () => {
  const e = cleanEntry('{"app": "a.desktop", "title": 5, "connector": "DP-1", "spot": {"fx": 0.1, "fy": 0, "fw": "x", "fh": 1}, "workspace": 2.0, "maximized": true, "above": "yes"}');
  eq(e.title, "");
  eq(e.spot, null);
  eq(e.workspace, 2);
  ok(e.maximized && !e.above);
  eq(cleanEntry('{"app": ""}'), null);
  eq(cleanEntry('"a.desktop"'), null);
  eq(cleanEntry('{"app": "a", "workspace": -3}').workspace, -1);
  eq(cleanEntry('{"app": "a", "workspace": 1.5}').workspace, -1);
});

test("parse_file_drops_bad_entries_not_the_file", () => {
  const [w, at] = I.parseFile('{"version":1,"saved":"x","windows":[{"app":"a"},7,{"title":"no app"},{"app":"b"}]}');
  eq(w.map((e) => e.app), ["a", "b"]);
  eq(at, "x");
  eq(I.parseFile('{"version":2,"windows":[]}'), null);
  eq(I.parseFile('{"version":1,"windows":{}}'), null);
  eq(I.parseFile("{"), null);
});

test("snapshot_rules", () => {
  const dialog = snap("d.desktop", "", 0);
  dialog.normal = false;
  const sticky = snap("s.desktop", "", 1);
  sticky.onAll = true;
  const none = snap("x", "", 0);
  none.app = null;
  const wins = [snap("a.desktop", "A", 0), dialog, clone(sticky), none, snap("skip.desktop", "", 0)];
  const opts = { skip: ["skip.desktop"], onlyOnPrimary: false, primary: 0 };
  const s = I.snapshot(wins, opts);
  eq(s.map((e) => e.app), ["a.desktop", "s.desktop"]);
  eq([s[1].sticky, s[1].workspace], [true, -1]);
  eq(s[0].spot.fw, 0.5);
  // only on primary: the window on monitor 1 is on all workspaces, but not by choice
  const s2 = I.snapshot([sticky], Object.assign({}, opts, { onlyOnPrimary: true }));
  eq([s2[0].sticky, s2[0].workspace], [false, -1]);
});

test("save_writes_changes_and_waits_on_a_shrink", () => {
  const opts = opts0();
  const two = [snap("a.desktop", "A", 0), snap("b.desktop", "B", 0)];
  const out = I.save(I.defaultModel(), two, opts, false, "t1");
  const text = out.write;
  ok(text.startsWith('{\n "version": 1,\n "saved": "t1",\n "windows": ['), "file header");
  const m = out.model;
  // unchanged: nothing
  eq(I.save(clone(m), two, opts, false, "t2").write, null);
  // one window less: only on the second time
  const one = two.slice(0, 1);
  const o1 = I.save(clone(m), one, opts, false, "t3");
  eq(o1.write, null);
  ok(I.save(o1.model, one, opts, false, "t4").write !== null, "second shrink");
  // forced: at once
  ok(I.save(clone(m), one, opts, true, "t5").write !== null, "forced");
  // shrink seen, back to the written list, then the same shrink again: a first sighting again
  const p1 = I.save(clone(m), one, opts, false, "t7");
  const back = I.save(p1.model, two, opts, false, "t8");
  eq(back.write, null);
  eq(I.save(back.model, one, opts, false, "t9").write, null);
  // a title that changes between the two sightings does not hold the shrink back
  const q1 = I.save(clone(m), one, opts, false, "t10");
  ok(I.save(q1.model, [snap("a.desktop", "A - new title", 0)], opts, false, "t11").write.includes("A - new title"), "retitled");
  // a file read at start counts as written
  const started = I.start(text);
  ok(started.hasSaved, "hasSaved");
  eq(I.save(started.model, two, opts, false, "t6").write, null);
});

test("no_saving_during_a_restore_unless_forced", () => {
  const e = I.snapshot([snap("a.desktop", "A", 0)], opts0());
  const r = I.restoreStart(I.defaultModel(), file(e), [], false);
  const wins = [snap("b.desktop", "B", 0)];
  eq(I.save(clone(r.model), wins, opts0(), false, "t").write, null);
  ok(I.save(r.model, wins, opts0(), true, "t").write !== null, "forced");
});

test("login_detection", () => {
  const stat = "1234 (gnome-shell) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 50000 21";
  eq(I.processUptime(stat, "560.5 1000.0\n"), 60.5);
  ok(I.atLogin(false, false, stat, "560.5 1"), "young shell");
  ok(!I.atLogin(false, false, stat, "9000 1"), "old shell");
  ok(!I.atLogin(true, true, stat, "560.5 1"), "done before");
  ok(I.atLogin(false, true, null, null), "starting up");
  ok(!I.atLogin(false, false, null, null), "no uptime");
  // a name with spaces and brackets
  eq(I.processUptime("1 (a) b) S 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 100 21", "2 0"), 1);
  // cut off right after the name, or a multi-byte char after it: no panic
  eq(I.processUptime("1 (gnome-shell)", "2 0"), null);
  eq(I.processUptime("1 (x)é", "2 0"), null);
});

const restoring = (entries) => I.restoreStart(I.defaultModel(), file(entries), [], false).model;
const claimWin = (id, app, title) => ({ id, snap: snap(app, title, 0), live: true });

test("claim_takes_the_best_free_place_once", () => {
  const entries = I.snapshot([snap("b.desktop", "Mail - Brave", 0), snap("b.desktop", "GitHub - Brave", 1)], opts0());
  const c = I.claim(restoring(entries), claimWin(7, "b.desktop", "GitHub - Brave"));
  eq(c.run, 1);
  eq(c.model.restore.placed, [[7, 1]]);
  // claimed already: not again
  eq(I.claim(clone(c.model), claimWin(7, "b.desktop", "GitHub - Brave")).run, null);
  // the next one gets the other place
  const c2 = I.claim(c.model, claimWin(8, "b.desktop", "New Tab"));
  eq(c2.model.restore.placed, [[7, 1], [8, 0]]);
  // nothing left
  eq(I.claim(clone(c2.model), claimWin(9, "b.desktop", "x")).run, null);
  // a short `used` list from JS does not trap, and still lists every saved app as missing
  const short = clone(c2.model);
  short.restore.used = [];
  short.restore.came = [];
  short.claimed = [];
  eq(I.missingApps(short), ["b.desktop"]);
  ok(I.claim(short, claimWin(10, "b.desktop", "x")).run !== null, "short used");
  // closed windows leave `claimed` at the next save
  eq(I.forgetGone(clone(c2.model), [8]).claimed, [8]);
  eq(I.forgetGone(clone(c2.model), null).claimed, c2.model.claimed);
  // a restore-now frees the claimed windows
  const again = I.restoreStart(c2.model, file(entries), [], true);
  eq(again.run, 2);
  eq(I.claim(again.model, claimWin(7, "b.desktop", "x")).run, 2);
});

test("restore_skips_apps_and_empty_files", () => {
  const entries = I.snapshot([snap("a.desktop", "A", 0)], opts0());
  const r = I.restoreStart(I.defaultModel(), file(entries), ["a.desktop"], false);
  eq([r.run, r.model.restore === null], [null, true]);
  eq(I.restoreStart(I.defaultModel(), null, [], false).run, null);
});

test("old_timers_do_not_end_a_new_restore", () => {
  const entries = I.snapshot([snap("a.desktop", "A", 0)], opts0());
  const r1 = I.restoreStart(I.defaultModel(), file(entries), [], false);
  const r2 = I.restoreStart(r1.model, file(entries), [], true);
  const o = I.end(r2.model, r1.run);
  ok(!o.ended, "ended");
  ok(o.model.restore !== null, "restore kept");
  eq(I.restoreEnd(o.model, r2.run).restore, null);
});

const monitors = () => [{ connector: "DP-1", workArea: LWA }, { connector: "HDMI-2", workArea: R(2560, 0, 1920, 1080) }];
const placeWin = (id, monitor) => ({
  id, live: true, onAll: false, workspace: 0, monitor, frame: R(0, 0, 10, 10), maximized: false, anyMaximized: false, fullscreen: false, minimized: false, above: false,
});
const claimed = (entry) => {
  const w = { id: 1, snap: Object.assign(snap("x", "", 0), { app: entry.app, title: entry.title }), live: true };
  return I.claim(restoring([entry]), w).model;
};

test("place_steps", () => {
  const e = I.snapshot([snap("a.desktop", "A", 1)], opts0())[0];
  e.workspace = 3;
  e.above = true;
  const m = claimed(clone(e));
  const facts = { window: placeWin(1, 0), nWorkspaces: 3, monitors: monitors() };
  const rect = I.fromSpot(e.spot, monitors()[1].workArea);
  eq(I.layoutPlace(m, facts, null), [{ do: "workspace", index: 2 }, { do: "toMonitor", monitor: 1 }, { do: "moveResize", rect }, { do: "above" }]);
  // already there: nothing
  const there = placeWin(1, 1);
  there.workspace = 2;
  there.frame = rect;
  there.above = true;
  eq(I.layoutPlace(m, Object.assign({}, facts, { window: there }), null), []);
  // another run's timer: nothing
  eq(I.layoutPlace(m, facts, 9), []);
  // closed: nothing
  const gone = clone(facts);
  gone.window.live = false;
  eq(I.layoutPlace(m, gone, null), []);
});

test("place_unmaximizes_before_moving_and_maximizes_after", () => {
  const e = I.snapshot([snap("a.desktop", "A", 0)], opts0())[0];
  const w = placeWin(1, 0);
  w.maximized = true;
  w.anyMaximized = true;
  const facts = { window: w, nWorkspaces: 5, monitors: monitors() };
  const a = I.layoutPlace(claimed(clone(e)), facts, null);
  eq(a[0], { do: "unmaximize" });
  eq(a[1].do, "moveResize");
  // saved maximized and maximized now: no move, no unmaximize
  e.maximized = true;
  eq(I.layoutPlace(claimed(clone(e)), facts, null), []);
  // monitor not connected: the workspace part, no move; flags still apply
  e.connector = "DP-9";
  e.sticky = true;
  eq(I.layoutPlace(claimed(clone(e)), facts, null), [{ do: "stick" }]);
  e.above = true;
  e.minimized = true;
  e.maximized = false;
  eq(I.layoutPlace(claimed(clone(e)), Object.assign({}, facts, { window: placeWin(1, 0) }), null), [{ do: "stick" }, { do: "above" }, { do: "minimize" }]);
});

test("restack_by_saved_order_on_one_monitor", () => {
  const entries = I.snapshot([snap("a.desktop", "1", 0), snap("a.desktop", "2", 0), snap("a.desktop", "3", 0)], opts0());
  let m = restoring(entries);
  // windows open in the order 3, 1, 2
  for (const [id, t] of [[30, "3"], [10, "1"], [20, "2"]]) m = I.claim(m, claimWin(id, "a.desktop", t)).model;
  const sw = (id, monitor) => ({ id, monitor, live: true, minimized: false });
  const wins = [sw(30, 0), sw(10, 0), sw(20, 0)];
  eq(I.restack(m, wins, 20), [20, 30]);
  eq(I.restack(m, wins, 10), [10, 20, 30]);
  eq(I.restack(m, wins, 99), []);
});

test("launch_only_stopped_non_autostart_apps", () => {
  const entries = I.snapshot(["a", "b", "c", "d", "a"].map((x) => snap(`${x}.desktop`, "", 0)), opts0());
  const r = I.restoreStart(I.defaultModel(), file(entries), [], false);
  const m = I.claim(r.model, claimWin(1, "d.desktop", "")).model;
  eq(I.missingApps(m), ["a.desktop", "b.desktop", "c.desktop"]);
  const app = (id, stopped, executable) => ({ id, stopped, executable });
  const apps = [app("a.desktop", true, "/usr/bin/aa"), app("b.desktop", false, null), app("c.desktop", true, "cc")];
  const auto = [{ name: "whatever.desktop", hidden: false, enabled: true, exec: "/opt/cc" }];
  const plan = I.launchPlan(m, 1, apps, auto);
  eq(plan.start, ["a.desktop"]);
  eq(plan.autostart, ["c.desktop"]);
  // a disabled autostart entry does not count
  eq(I.launchPlan(m, 1, apps, [Object.assign({}, auto[0], { enabled: false })]).start, ["a.desktop", "c.desktop"]);
  // an older run: nothing
  eq(I.launchPlan(m, 7, apps, auto), { start: [], autostart: [] });
});

test("model_survives_json", () => {
  const entries = I.snapshot([snap("a.desktop", "A", 0)], opts0());
  const m = I.claim(restoring(entries), claimWin(4294967297, "a.desktop", "A")).model;
  eq(I.decodeModel(JSON.parse(JSON.stringify(m))), m);
});

// ---- api.rs ----

const amons = () => [{ connector: "DP-1", workArea: R(0, 32, 2560, 1408) }, { connector: "HDMI-1", workArea: R(2560, 0, 1440, 2560) }];
const apw = () => ({ normal: true, monitor: 0, maximized: false, anyMaximized: false, fullscreen: false, minimized: false });
const aspot = (connector, x, y, width, height) => ({ connector, x, y, width, height });
const awin = (id, normal) => ({
  id, title: `w${id}`, app: null, normal, skipTaskbar: false, transient: false, monitor: 1, frame: R(2560, 1280, 720, 1280),
  workspace: 0, maximized: false, fullscreen: false, minimized: false, focused: true,
});

test("list_keeps_app_windows_as_shares", () => {
  const l = I.list([awin(1, true), awin(2, false)], amons());
  eq(l.length, 1);
  eq(l[0].connector, "HDMI-1");
  eq([l[0].x, l[0].y, l[0].width, l[0].height], [0, 0.5, 0.5, 0.5]);
});

test("list_survives_a_window_without_monitor", () => {
  const w = awin(1, true);
  w.monitor = -1;
  const l = I.list([w], amons());
  eq(l[0].connector, null);
  eq([l[0].x, l[0].width], [0, 1]);
});

test("monitors_mark_the_primary", () => {
  const m = I.listMonitors(amons(), 1);
  ok(!m[0].primary && m[1].primary);
});

test("place_on_the_same_monitor_is_one_move", () => {
  eq(I.apiPlace(apw(), aspot("DP-1", 0.5, 0, 0.5, 1), amons()), [{ do: "moveResize", rect: R(1280, 32, 1280, 1408) }]);
});

test("place_stays_inside_an_odd_work_area", () => {
  const m = amons();
  m[0].workArea = R(0, 0, 1001, 1001);
  // 500.5 rounds up for x; the far edge still ends on the work area's
  eq(I.apiPlace(apw(), aspot("DP-1", 0.5, 0.5, 0.5, 0.5), m), [{ do: "moveResize", rect: R(501, 501, 500, 500) }]);
});

test("place_unmaximizes_and_changes_monitor_first", () => {
  const w = apw();
  w.maximized = true;
  w.minimized = true;
  eq(I.apiPlace(w, aspot("HDMI-1", 0, 0, 1, 0.5), amons()), [
    { do: "unmaximize" }, { do: "unminimize" }, { do: "toMonitor", monitor: 1 }, { do: "moveResize", rect: R(2560, 0, 1440, 1280) },
  ]);
});

test("place_refuses_bad_spots", () => {
  const m = amons();
  for (const s of [aspot("DP-9", 0, 0, 0.5, 0.5), aspot("DP-1", -0.1, 0, 0.5, 0.5), aspot("DP-1", 0.6, 0, 0.5, 0.5), aspot("DP-1", 0, 0, 0.01, 0.5), aspot("DP-1", NaN, 0, 0.5, 0.5)])
    throws(() => I.apiPlace(apw(), s, m), JSON.stringify(s));
  const w = apw();
  w.normal = false;
  throws(() => I.apiPlace(w, aspot("DP-1", 0, 0, 1, 1), m), "not normal");
});

test("act_knows_its_names_only", () => {
  eq(I.act("close"), "close");
  eq(I.act("focus"), "focus");
  eq(I.act("standby"), "standby");
  eq(I.act("wake"), "wake");
  throws(() => I.act("kill"), "kill");
  throws(() => I.act(""), "empty");
});

// ---- core/tests/core.rs ----

test("fit_keep_onscreen", () => {
  const wa = R(0, 32, 1024, 568);
  eq(I.fitToWorkArea(R(500, 300, 800, 900), wa), R(224, 32, 800, 568));
  eq(I.fitToWorkArea(R(10, 40, 100, 100), wa), R(10, 40, 100, 100));
});

test("json_boundary (koFit)", () => {
  eq(fns.koFit({ windowType: "NORMAL", monitor: 0, frame: R(-5, 0, 10, 10), workArea: R(0, 0, 100, 100), maximized: false, fullscreen: false }), R(0, 0, 10, 10));
});

test("layout_through_the_json_boundary", () => {
  // the same JSON shapes nero-layout/extension.js sends
  const win = {
    app: "a.desktop", normal: true, skipTaskbar: false, transient: false, title: "Two", monitor: 0, connector: "DP-1", frame: R(1380, 1200, 1280, 696),
    workArea: R(1080, 1120, 2560, 1392), onAll: false, workspace: 0, maximized: false, fullscreen: false, minimized: false, above: false,
  };
  const saved = fns.lySave({}, [win], { skip: [], onlyOnPrimary: false, primary: 0 }, false, "now");
  ok(saved.write.includes('"spot": {') && saved.write.includes('"fx": 0.1172'), saved.write);
  const start = fns.lyStart(saved.write);
  eq(start.hasSaved, true);
  const restore = fns.lyRestoreStart(start.model, saved.write, [], false);
  eq(restore.run, 1);
  // ClaimWin is the snapshot fields plus id and live, flat
  eq(fns.lyClaim(restore.model, Object.assign({}, win, { id: 4294967297, live: true })).run, 1);
  ok(throws(() => fns.lyClaim({}, { id: 1 })).startsWith("argument 1 (window)"), "error text");
});

// ---- the port in this engine: what the JS engine itself decides ----

test("port: serde_json float text", () => {
  const t = I.floatText;
  eq([t(1), t(-0), t(0), t(0.5), t(1e15), t(1e16), t(1.5e16), t(0.00001), t(0.000001), t(123.456), t(5e-324), t(0.1 + 0.2), t(-2.5e-7), t(1.7976931348623157e308)],
    ["1.0", "-0.0", "0.0", "0.5", "1000000000000000.0", "1e+16", "1.5e+16", "0.00001", "1e-6", "123.456", "5e-324", "0.30000000000000004", "-2.5e-7", "1.7976931348623157e+308"]);
});

test("port: serde_json number reading", () => {
  const r = (s) => I.readNumber(s, 0)[0];
  // not always the nearest double (no float_roundtrip), as the wasm reads them
  eq(r("916207400734978.5").f, 916207400734978.4);
  eq(r("2.2250738585072011e-308").f, 2.2250738585072014e-308);
  eq(r("2.7438518936354918e-15").f, 2.743851893635492e-15);
  eq([r("1").k, r("-1").k, r("-0").k, r("1.0").k, r("1e0").k, r("18446744073709551616").k, r("-9223372036854775809").k], ["u", "i", "f", "f", "f", "f", "f"]);
  ok(Object.is(r("-0").f, -0) && Object.is(r("-1e-400").f, -0), "-0");
  eq(r("1844674407370955161.5").f, 1844674407370955300);
  eq(I.parseFile('{"version":1,"windows":[{"app":"a","spot":{"fx":1e400,"fy":0,"fw":1,"fh":1}}]}'), null); // out of range: the whole file
  eq(I.parseFile('{"version":1.0,"windows":[]}'), null);
  eq(I.parseFile('{"version":1,"windows":[],"x":"\\ud800"}'), null); // lone surrogate
  // nesting limit: 127 levels with the file's own object, not 128
  eq(I.parseFile(`{"version":1,"x":${"[".repeat(126)}${"]".repeat(126)},"windows":[]}`), [[], ""]);
  eq(I.parseFile(`{"version":1,"x":${"[".repeat(127)}${"]".repeat(127)},"windows":[]}`), null);
  eq(I.parseFile('{"version":1,"windows":[{"app":"a","__proto__":5,"title":"\\ud83d\\ude00\\u00e9"}]}')[0][0].title, "😀é");
});

test("port: title words, lowercase and final sigma", () => {
  // ʰ is Case_Ignorable: skipped, so the Σ of AΣʰ ends its word and the one of ʰΣ has nothing cased before it
  eq(I.words("ΟΔΥΣΣΕΥΣ ΣΑΣ Σ ʰΣ AΣʰ"), ["aςʰ", "ʰσ", "οδυσσευς", "σ", "σας"].sort());
  // a combining accent is not Alphabetic: it splits the word, as in Rust
  eq(I.words("日本語 a\u0301b x² ١٢٣ İ"), ["a", "b", "i\u0307", "x²", "١٢٣", "日本語"].sort());
  eq(I.words("GitHub - Nero · Brave\u200b𝐀𝐁"), ["brave", "github", "nero", "𝐀𝐁"].sort());
  eq(I.titleScore("Pull requests - Nero - Brave", "GitHub - Nero - Brave"), 4 / 7);
});

test("port: file text, JSON escapes and rounding", () => {
  const e = { app: "a", title: "\u0001\u001f\u007f\"\\\u2028é", connector: null, spot: { fx: 0.5, fy: 1, fw: -0, fh: 1e-7 }, workspace: -1, sticky: false, maximized: false, fullscreen: false, minimized: false, above: false };
  eq(I.fileText([e], "t"), '{\n "version": 1,\n "saved": "t",\n "windows": [\n  {\n   "app": "a",\n   "title": "\\u0001\\u001f\u007f\\"\\\\\u2028é",\n   "connector": null,\n   "spot": {\n    "fx": 0.5,\n    "fy": 1.0,\n    "fw": -0.0,\n    "fh": 1e-7\n   },\n   "workspace": -1,\n   "sticky": false,\n   "maximized": false,\n   "fullscreen": false,\n   "minimized": false,\n   "above": false\n  }\n ]\n}\n');
  eq(I.fileText([], "t"), '{\n "version": 1,\n "saved": "t",\n "windows": []\n}\n');
  // Math.round-style for spots, f64::round (halves away from zero) for the API
  // (Rust's js_round(-0.5) is +0 where Math.round gives -0)
  eq(I.toSpot(R(-0.5, 0.00005, 1, 1), R(0, 0, 10000, 1)), { fx: 0, fy: 0.0001, fw: 0.0001, fh: 1 });
  eq(fns.apiList([{ id: 1, title: "", app: null, normal: true, skipTaskbar: false, transient: false, monitor: 0, frame: R(-0.5, 0, 1, 1), workspace: null, maximized: false, fullscreen: false, minimized: false, focused: false }],
    [{ connector: null, workArea: R(0, 0, 1000, 1) }])[0].x, -0.001);
  // an edge that overflows to -Infinity comes back null, as serde_json writes it
  eq(fns.koFit({ windowType: "NORMAL", monitor: 0, frame: R(0, 0, 10, 1), workArea: R(-1e308, 0, -1e308, 1) }), { x: null, y: 0, width: -1e308, height: 1 });
});

test("port: arguments read like serde_json", () => {
  eq(throws(() => fns.koFit({ windowType: "NORMAL", monitor: 1.5, frame: R(0, 0, 1, 1), workArea: R(0, 0, 1, 1) })), "argument 0 (window): invalid type: floating point `1.5`, expected i64");
  eq(throws(() => fns.koFit({ windowType: "NORMAL", frame: R(0, 0, 1, 1), workArea: R(0, 0, 1, 1) })), "argument 0 (window): missing field `monitor`");
  eq(throws(() => fns.koFit(["NORMAL", 0, [0, 0, 1, 1]])), "argument 0 (window): invalid length 3, expected struct FitWin with 6 elements");
  eq(throws(() => fns.lySave({ lastCount: 4294967296 }, [], {}, false, "t")), "argument 0 (model): invalid value: integer `4294967296`, expected usize");
  eq(throws(() => fns.apiAct("kill\n")), 'unknown action "kill\\n" (focus, maximize, unmaximize, minimize, close, standby, wake)');
  eq(throws(() => fns.apiPlace(apw(), aspot("X", 0, 0, 1, 1), [])), 'no monitor "X"');
  eq(fns.lyRestoreEnd({ claimed: [5, 3, 5], restore: { run: 2 } }, 1).model.claimed, [3, 5]);
  eq(fns.koPromptChoices([], NaN).selected, 0); // NaN is null, as JSON.stringify writes it
});

export function main() {
  for (const [name, f] of tests) {
    try {
      f();
    } catch (e) {
      return `FAIL ${name}: ${e instanceof Fail ? e.message : e && e.stack ? e.stack : e}`;
    }
  }
  return `OK ${tests.length}`;
}
