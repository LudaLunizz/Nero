// Nero Layout on KDE: remembers where every app window is, puts the windows back
// after the next login, and answers the window API (nero-mcp). A port of
// nero-layout/extension.js: every decision is the core's (core-model.mjs, the JS
// port of layout_model.rs and api.rs); this file reads KWin's windows and does the
// core's steps. nero-session (kde/session) owns the D-Bus name, the file and the
// app starts, since a KWin script can do none of those; it hands API calls to
// this script, which waits for them with Next and answers with Reply.
import { call } from "./nero.mjs";

const SVC = "io.github.LudaLunizz.Nero";
const PATH = "/io/github/LudaLunizz/Nero/Session";
const IFACE = "io.github.LudaLunizz.Nero.Session";
const NO_RECT = { x: 0, y: 0, width: 0, height: 0 };

let env = null; // kwin.mjs's env, plus timer
let k = null; // kwin.mjs's helpers: rect, windows, setFrame
let cfg = null;
let model = null; // the core's state (layout_model.rs Model), opaque here
let gen = 0; // stop() ends the timers and the poll loop of the run before it
let saveTimer = null;
let hooked = false; // a restore runs: new windows are claimed
let nextId = 1;
const ids = new Map(); // window -> id, for the core and the API
const known = new Set(); // the windows KWin manages now
const unplaced = new Set(); // opened during the restore, no saved place was free

const log = (msg) => env.log(`nero: ${msg}`);
const idOf = (w) => {
  if (!ids.has(w)) ids.set(w, nextId++);
  return ids.get(w);
};
function byId(id) {
  for (const [w, i] of ids) if (i === id && known.has(w)) return w;
  return null;
}
// managed, and not being closed
const live = (w) => known.has(w) && !w.deleted;

// A one-shot timer that does nothing once this run has stopped.
function later(ms, fn) {
  const g = gen;
  env.timer(ms, false, () => {
    if (g === gen) fn();
  });
}

// A call to nero-session; done gets its first return value.
function session(method, args, done, failed) {
  const g = gen;
  env.dbus(SVC, PATH, IFACE, method, args, (r, err) => {
    if (g !== gen) return;
    if (err) {
      if (failed) failed();
      else log(`nero-session ${method} failed`);
    } else if (done) done(r[0]);
  });
}

function readConfig() {
  const c = env.config;
  cfg = {
    on: !!c("RememberLayout", true),
    skip: String(c("SkipApps", "") || "").split(",").map((s) => s.trim()).filter((s) => s),
    launchApps: !!c("LaunchApps", true),
    launchDelay: Number(c("LaunchDelay", 15)),
    restoreSeconds: Number(c("RestoreSeconds", 120)),
    saveInterval: Number(c("SaveInterval", 60)),
  };
}

// ---- what KWin shows, in the core's terms ----

const screens = () => env.workspace.screens;
const monitorOf = (w) => (w.output ? screens().findIndex((o) => o.name === w.output.name) : -1);
const maximized = (w) => w.maximizeMode === 3; // KWin::MaximizeFull

// The desktop file id of a window's app (GNOME's are "x.desktop"), or null.
function appIdOf(w) {
  const d = String(w.desktopFileName || "");
  if (!d) return null;
  return d.endsWith(".desktop") ? d : `${d}.desktop`;
}

// The index of a window's virtual desktop; null on all of them.
function workspaceOf(w) {
  if (w.onAllDesktops || !w.desktops.length) return null;
  const id = w.desktops[0].id;
  const i = env.workspace.desktops.findIndex((d) => d.id === id);
  return i >= 0 ? i : null;
}

function workArea(o) {
  return k.rect(env.workspace.clientArea(env.areas.maximize, o, env.workspace.currentDesktop));
}

function monitorList() {
  return screens().map((o) => ({ connector: o.name, workArea: workArea(o) }));
}

function primaryIndex() {
  const p = env.workspace.screenOrder[0];
  return p ? Math.max(0, screens().findIndex((o) => o.name === p.name)) : 0;
}

// Bottom of the stack first.
const stacking = () => env.workspace.stackingOrder.filter((w) => known.has(w));

function snapWin(w) {
  const monitor = monitorOf(w);
  return {
    app: appIdOf(w),
    normal: !!w.normalWindow,
    skipTaskbar: !!w.skipTaskbar,
    transient: !!w.transient,
    title: String(w.caption || ""),
    monitor: monitor,
    connector: monitor >= 0 ? w.output.name : null,
    frame: k.rect(w.frameGeometry),
    workArea: monitor >= 0 ? k.rect(env.workspace.clientArea(env.areas.maximize, w)) : NO_RECT,
    onAll: !!w.onAllDesktops,
    workspace: workspaceOf(w),
    maximized: maximized(w),
    fullscreen: !!w.fullScreen,
    minimized: !!w.minimized,
    above: !!w.keepAbove,
  };
}

// One step from the core (layout_model.rs / api.rs Action) done on w.
function doStep(w, a) {
  switch (a.do) {
    case "stick": w.onAllDesktops = true; break;
    case "workspace": {
      const d = env.workspace.desktops[a.index];
      if (d) w.desktops = [d];
      break;
    }
    case "unfullscreen": w.fullScreen = false; break;
    case "unmaximize": w.setMaximize(false, false); break;
    case "toMonitor": {
      const o = screens()[a.monitor];
      if (o) env.workspace.sendClientToScreen(w, o);
      break;
    }
    case "moveResize":
      if (w.tile) w.tile.unmanage(w); // else KWin keeps fitting it to its tile
      k.setFrame(w, a.rect);
      break;
    case "maximize": w.setMaximize(true, true); break;
    case "above": w.keepAbove = true; break;
    case "minimize": w.minimized = true; break;
    case "unminimize": w.minimized = false; break;
    default: log(`unknown action ${a.do}`);
  }
}

// ---- saving ----

function startSaveTimer() {
  if (saveTimer) saveTimer();
  saveTimer = cfg.on ? env.timer(Math.max(10, cfg.saveInterval) * 1000, true, () => save(false)) : null;
}

// force: write now, also during a restore and also when windows were closed.
// done(why) when written or not needed (why null), or failed.
function save(force, done = () => {}) {
  if (!model) return done("no layout yet: nero-session has not answered the script's Hello");
  let out;
  try {
    const wins = stacking();
    out = call("lySave", model, wins.map(snapWin), { skip: cfg.skip, onlyOnPrimary: false, primary: primaryIndex() },
      force, new Date().toISOString(), wins.map(idOf));
  } catch (e) {
    log(`layout snapshot failed: ${e.message}`);
    return done(`layout snapshot failed: ${e.message}`);
  }
  // The write is a D-Bus call and claims may change the model meanwhile, so the new
  // model counts at once; a failed write puts the old one back (the next save tries
  // again, as on GNOME) unless the model changed since.
  const before = model;
  model = out.model;
  if (out.write === null) return done(null);
  const mine = model;
  session("Save", [out.write], () => done(null), () => {
    log("saving the layout failed");
    if (model === mine) model = before;
    done("saving the layout failed");
  });
}

// ---- restoring ----

// manual: restore now in a running session (windows already open are placed again).
// True when there was something to restore.
function startRestore(file, manual) {
  if (!model) return false;
  const st = call("lyRestoreStart", model, file, cfg.skip, manual);
  model = st.model;
  if (st.run === null) return false;
  const run = st.run;
  unplaced.clear();
  log(`restoring ${st.count} windows (saved ${st.savedAt})`);
  for (const w of stacking()) claim(w);
  hooked = true;
  if (cfg.launchApps) later(cfg.launchDelay * 1000, () => launchMissing(run));
  later(cfg.restoreSeconds * 1000, () => endRestore(run));
  return true;
}

// run: only if that restore is still the current one.
function endRestore(run) {
  if (!model) return;
  const out = call("lyRestoreEnd", model, run);
  model = out.model;
  if (out.ended) {
    hooked = false;
    unplaced.clear();
  }
}

function claim(w) {
  if (!model) return;
  let out;
  try {
    out = call("lyClaim", model, Object.assign({ id: idOf(w) }, snapWin(w), { live: live(w) }), stacking().map((x) => Object.assign({ id: idOf(x) }, snapWin(x), { live: live(x) })));
  } catch (e) {
    log(`layout match failed: ${e.message}`);
    return;
  }
  model = out.model;
  if (out.run === null) {
    if (hooked) unplaced.add(w);
    return;
  }
  unplaced.delete(w);
  const id = idOf(w), run = out.run;
  place(w, null);
  restack(id);
  // slow clients (XWayland, Electron) may still resize or raise themselves: once more
  // (the core does nothing if a newer restore has started meanwhile)
  later(1200, () => {
    place(w, run);
    restack(id);
  });
}

// The saved file is in stacking order, but windows open in whatever order their
// apps start and each new one lands on top. The core says which to raise, bottom first.
function restack(id) {
  if (!model) return;
  const wins = [];
  for (const [w, i] of ids) {
    if (known.has(w)) wins.push({ id: i, monitor: monitorOf(w), live: live(w), minimized: !!w.minimized });
  }
  let order;
  try {
    order = call("lyRestack", model, wins, id);
  } catch (e) {
    log(`restack failed: ${e.message}`);
    return;
  }
  for (const i of order) {
    const w = byId(i);
    if (w) env.workspace.raiseWindow(w);
  }
}

function place(w, run) {
  if (!model || !known.has(w)) return;
  try {
    const facts = {
      window: {
        id: idOf(w),
        live: live(w),
        onAll: !!w.onAllDesktops,
        workspace: workspaceOf(w),
        monitor: monitorOf(w),
        frame: k.rect(w.frameGeometry),
        maximized: maximized(w),
        anyMaximized: w.maximizeMode !== 0,
        fullscreen: !!w.fullScreen,
        minimized: !!w.minimized,
        above: !!w.keepAbove,
      },
      nWorkspaces: env.workspace.desktops.length,
      monitors: monitorList(),
    };
    for (const a of call("lyPlace", model, facts, run)) doStep(w, a);
  } catch (e) {
    log(`placing ${w.caption} failed: ${e.message}`);
  }
}

// Start each saved app that still has no window, once. An app is "stopped" while it
// has no window, as GNOME counts it; nero-session knows the programs and autostart.
function launchMissing(run) {
  if (!model) return;
  const missing = call("lyMissingApps", model);
  if (!missing.length) return;
  session("Apps", [JSON.stringify(missing)], (text) => {
    if (!model) return;
    const facts = JSON.parse(text);
    const open = new Set(stacking().filter(live).map(appIdOf));
    const apps = facts.apps.map((a) => ({ id: a.id, stopped: !open.has(a.id), executable: a.executable }));
    const plan = call("lyLaunchPlan", model, run, apps, facts.autostart);
    for (const id of plan.autostart) log(`not starting ${id}: the session autostarts it`);
    if (plan.start.length) session("Launch", [JSON.stringify(plan.start)]);
  });
}

// ---- the window API (nero-layout's WindowApi); a throw is the caller's D-Bus error ----

function apiWindow(id) {
  const w = byId(Number(id));
  if (!w || !live(w)) throw new Error(`no window ${id}`);
  return w;
}

const API = {
  list() {
    const focus = env.workspace.activeWindow;
    const wins = stacking().map((w) => ({
      id: idOf(w),
      title: String(w.caption || ""),
      app: appIdOf(w),
      normal: !!w.normalWindow,
      skipTaskbar: !!w.skipTaskbar,
      transient: !!w.transient,
      monitor: monitorOf(w),
      frame: k.rect(w.frameGeometry),
      workspace: workspaceOf(w),
      maximized: maximized(w),
      fullscreen: !!w.fullScreen,
      minimized: !!w.minimized,
      focused: w === focus,
    }));
    return JSON.stringify(call("apiList", wins, monitorList()));
  },
  monitors() {
    return JSON.stringify(call("apiMonitors", monitorList(), primaryIndex()));
  },
  place(a) {
    const w = apiWindow(a.id);
    const facts = {
      normal: !!w.normalWindow,
      monitor: monitorOf(w),
      maximized: maximized(w),
      anyMaximized: w.maximizeMode !== 0,
      fullscreen: !!w.fullScreen,
      minimized: !!w.minimized,
    };
    const to = { connector: a.connector, x: a.x, y: a.y, width: a.width, height: a.height };
    for (const s of call("apiPlace", facts, to, monitorList())) doStep(w, s);
  },
  act(a) {
    const what = call("apiAct", a.action); // throws on an unknown action
    const w = apiWindow(a.id);
    switch (what) {
      case "focus": env.workspace.activeWindow = w; break;
      case "maximize": w.setMaximize(true, true); break;
      case "unmaximize": w.setMaximize(false, false); break;
      case "minimize": w.minimized = true; break;
      case "close": w.closeWindow(); break; // asks the app; unsaved work prompts as usual
      default: throw new Error(`${what}: window standby is not part of Nero on KDE`);
    }
  },
};

// Calls that answer once nero-session has written or read the file: done(why or null).
const API_LATER = {
  saveNow(a, done) {
    save(true, done);
  },
  restoreNow(a, done) {
    session("Load", [], (text) => {
      try {
        done(startRestore(JSON.parse(text).file, true) ? null : "no saved layout to restore");
      } catch (e) {
        done(e);
      }
    }, () => done("nero-session could not read the saved layout"));
  },
};

const own = (o, key) => Object.prototype.hasOwnProperty.call(o, key);

function answer(c) {
  const reply = (err, ok) => session("Reply", [JSON.stringify(err
    ? { id: c.id, err: String(err.message || err) }
    : { id: c.id, ok: ok === undefined ? "" : ok })]);
  try {
    if (own(API_LATER, c.method)) API_LATER[c.method](c.args, reply);
    else if (own(API, c.method)) reply(null, API[c.method](c.args));
    else throw new Error(`unknown call ${c.method}`);
  } catch (e) {
    reply(e);
  }
}

// Wait for the next API call (nero-session answers {} after 20 s without one).
function poll() {
  session("Next", [], (text) => {
    let c = {};
    try {
      c = JSON.parse(text);
    } catch (e) {
      log(`bad call from nero-session: ${e.message}`);
    }
    if (c.id !== undefined) answer(c);
    poll();
  }, () => later(5000, poll)); // nero-session gone: D-Bus activation starts it again
}

function hello() {
  session("Hello", [], (text) => {
    const h = JSON.parse(text);
    const st = call("lyStart", h.file);
    model = st.model;
    startSaveTimer();
    if (cfg.on && h.atLogin && st.hasSaved) {
      // the session's apps are still starting: they are claimed as they appear
      startRestore(h.file, false);
    }
    poll();
  }, () => {
    log("nero-session did not answer: no saved layout and no window API until it does (kde/install.sh installs it)");
    later(30000, hello);
  });
}

export function start(e, helpers) {
  env = e;
  k = helpers;
  gen++;
  readConfig();
  ids.clear();
  known.clear();
  for (const w of k.windows()) known.add(w);
  hello();
}

export function stop() {
  gen++;
  if (saveTimer) saveTimer();
  saveTimer = null;
  hooked = false;
  model = null;
  ids.clear();
  known.clear();
  unplaced.clear();
  env = null;
}

export function reconfigure() {
  readConfig();
  if (model) startSaveTimer();
}

// A restore puts the windows where they were: tiling leaves new ones alone meanwhile.
export const restoring = () => hooked;

export function added(w) {
  known.add(w);
  // after keep-onscreen's fit, and once the title has settled
  if (hooked) later(400, () => claim(w));
}

export function removed(w) {
  known.delete(w);
  ids.delete(w);
  unplaced.delete(w);
  // a splash gives its place back when it closes: for the main window, open already
  if (hooked && unplaced.size) later(100, () => [...unplaced].forEach(claim));
}
