// Nero Tiling: per-monitor tile layouts and auto-tiling for GNOME Shell.
// Written from scratch for Nero (MIT); it reads no code from other tiling
// extensions. The first start copies your layouts out of Tiling Shell's
// settings (your data) when Nero Tiling has none yet.
//
// This file only talks to GNOME; the decisions are in logic.js.
import Gio from "gi://Gio";
import GLib from "gi://GLib";
import Clutter from "gi://Clutter";
import Meta from "gi://Meta";
import Shell from "gi://Shell";
import St from "gi://St";
import * as DND from "resource:///org/gnome/shell/ui/dnd.js";
import * as Main from "resource:///org/gnome/shell/ui/main.js";
import * as PopupMenu from "resource:///org/gnome/shell/ui/popupMenu.js";
import * as SwitcherPopup from "resource:///org/gnome/shell/ui/switcherPopup.js";
import { Extension } from "resource:///org/gnome/shell/extensions/extension.js";
import { layoutFor, tileRects, placeNew, tileAt, dropTarget, restoreRect, edgeTarget, assistantLayout, miniAt, holdEdges, screenWalls, holdSpan, holdStep, grabSides, linkedStep, tileOf, nextTile, enteringTile, withFull, retileAssign, onScreen, fillRect } from "./logic.js";
import { hookAppMenu, monitorForConnector, connectorOf } from "./appmenu.js";
import { Overlay } from "./overlay.js";
import { Indicator } from "./indicator.js";
import { Editor } from "./editor.js";
import { Picker } from "./picker.js";
import { call } from "./nero.js";

// A game started by Steam: Proton windows are steam_app_<id>, native games carry SteamAppId/SteamGameId
// (the Steam client itself has neither)
const games = new WeakMap();
const isGame = (w) => {
  if (!games.has(w)) {
    let env = "";
    try {
      env = new TextDecoder().decode(GLib.file_get_contents(`/proc/${w.get_pid()}/environ`)[1]);
    } catch {}
    games.set(w, (w.get_wm_class() ?? "").startsWith("steam_app_") || /(^|\0)Steam(App|Game)Id=[1-9]/.test(env));
  }
  return games.get(w);
};

const plain = (r) => ({ x: r.x, y: r.y, width: r.width, height: r.height });
const isMax = (w) => (w.get_maximized ? w.get_maximized() !== 0 : w.maximizedHorizontally || w.maximizedVertically);

// Windows auto-tiling takes part in: normal, top-level, resizable app windows.
const tileable = (w) =>
  w.get_window_type() === Meta.WindowType.NORMAL && !w.get_transient_for() && !w.is_skip_taskbar() && w.allows_resize();

// Frames of the other visible tileable windows on this workspace and monitor.
const othersOn = (ws, mon, w) =>
  ws
    .list_windows()
    .filter((o) => o !== w && o.get_monitor() === mon && !o.minimized && tileable(o) && !isMax(o) && !o.is_fullscreen())
    .map((o) => plain(o.get_frame_rect()));

// Index of the monitor under point p, or -1.
function monitorAt(p) {
  for (let i = 0; i < global.display.get_n_monitors(); i++) {
    const g = global.display.get_monitor_geometry(i);
    if (p.x >= g.x && p.x < g.x + g.width && p.y >= g.y && p.y < g.y + g.height) return i;
  }
  return -1;
}

// The Meta.GrabOp name of op without the "unconstrained" flag (1024).
// WINDOW_BASE has the same value as MOVING (1), so it is skipped.
const grabName = (op) => Object.keys(Meta.GrabOp).find((k) => k !== "WINDOW_BASE" && Meta.GrabOp[k] === (op & ~1024));

const moveTo = (w, r) => {
  if (w.get_compositor_private()) w.move_resize_frame(/* user_op = */ true, r.x, r.y, r.width, r.height);
};

const DIRS = ["left", "right", "up", "down"];
const MONITOR_DIR = { left: Meta.DisplayDirection.LEFT, right: Meta.DisplayDirection.RIGHT, up: Meta.DisplayDirection.UP, down: Meta.DisplayDirection.DOWN };

// [schema, key, value while Nero Tiling is on]
const OVERRIDES = [
  ["org.gnome.mutter", "edge-tiling", "false"],
  ["org.gnome.mutter.keybindings", "toggle-tiled-left", "@as []"],
  ["org.gnome.mutter.keybindings", "toggle-tiled-right", "@as []"],
  ["org.gnome.desktop.wm.keybindings", "maximize", "@as []"],
  ["org.gnome.desktop.wm.keybindings", "unmaximize", "@as []"],
];

const superHeld = () => (global.get_pointer()[2] & (Clutter.ModifierType.MOD4_MASK | Clutter.ModifierType.SUPER_MASK)) !== 0;

// An app drag is a browser tab: what Chromium browsers (Brave, Chrome, Edge) offer with one.
const tabOffered = () => global.display.get_selection().get_mimetypes(Meta.SelectionType.SELECTION_DND).some((t) => t.startsWith("chromium/x-window"));

// A value from another extension's dconf path as a GVariant, or null.
function readDconf(key) {
  try {
    const [ok, out] = GLib.spawn_command_line_sync(`dconf read /org/gnome/shell/extensions/tilingshell/${key}`);
    const text = ok ? new TextDecoder().decode(out).trim() : "";
    return text ? GLib.Variant.parse(null, text, null, null) : null;
  } catch {
    return null;
  }
}

export default class NeroTiling extends Extension {
  enable() {
    this._settings = this.getSettings();
    this._importLayouts();
    const d = global.display;
    this._sigs = [
      [d, d.connect("window-created", (_d, w) => this._onCreated(w))],
      [d, d.connect("grab-op-begin", (_d, w, op) => this._onGrabBegin(w, op))],
      [d, d.connect("grab-op-end", (_d, w) => this._onGrabEnd(w))],
      [d, d.connect("notify::focus-window", () => this._gameWalls())],
      [d, d.connect("window-entered-monitor", () => this._gameWalls())],
      [Main.layoutManager, Main.layoutManager.connect("monitors-changed", () => this._gameWalls())],
      [Main.overview, Main.overview.connect("showing", () => this._gameWalls())],
      [Main.overview, Main.overview.connect("hidden", () => this._gameWalls())],
    ];
    this._gameWalls();
    this._overlay = new Overlay();
    this._timers = new Set();
    this._override();
    this._editor = new Editor(this);
    this._picker = new Picker(this);
    this._showIndicator();
    this._sigs.push([this._settings, this._settings.connect("changed::show-indicator", () => this._showIndicator())]);
    for (const dir of DIRS)
      Main.wm.addKeybinding(`move-window-${dir}`, this._settings, Meta.KeyBindingFlags.NONE, Shell.ActionMode.NORMAL, () => this.moveFocused(dir));
    Main.wm.addKeybinding("retile-monitor", this._settings, Meta.KeyBindingFlags.NONE, Shell.ActionMode.NORMAL, () => this.retile());
    this._hookWindowMenu();
    this._appMenu = hookAppMenu(this);
    this._hookSwitcherWheel();
    // Dash to Panel opens the overview, or raises an app, as soon as a drag from an app
    // touches a panel. A browser tab only passes there on its way to the next screen.
    this._tabGuard = { dragMotion: () => (tabOffered() && !Main.overview.visible ? DND.DragMotionResult.NO_DROP : DND.DragMotionResult.CONTINUE) };
    DND.addDragMonitor(this._tabGuard);
  }

  disable() {
    DND.removeDragMonitor(this._tabGuard);
    this._tabGuard = null;
    // someone wrapped ours later: they keep calling through it (ours reads no settings then)
    const proto = SwitcherPopup.SwitcherPopup.prototype;
    if (this._switcherShow && proto.show === this._switcherOurs) proto.show = this._switcherShow;
    this._switcherShow = this._switcherOurs = null;
    this._appMenu?.();
    this._appMenu = null;
    this._unhookWindowMenu();
    this._picker?.close();
    this._picker = null;
    this._editor?.close();
    this._editor = null;
    this._indicator?.destroy();
    this._indicator = null;
    this._stopDrag();
    this._stopResize();
    for (const id of this._timers) GLib.Source.remove(id);
    this._timers = null;
    this._overlay = null;
    for (const dir of DIRS) Main.wm.removeKeybinding(`move-window-${dir}`);
    Main.wm.removeKeybinding("retile-monitor");
    this._restoreOverrides();
    for (const [obj, id] of this._sigs ?? []) obj.disconnect(id);
    this._walls?.forEach((b) => b.destroy());
    this._walls = null;
    for (const [obj, ...ids] of this._pending ?? []) for (const id of ids) obj.disconnect(id);
    this._sigs = this._pending = null;
    this._settings = null;
  }

  // Mouse wheel in Alt-Tab (and Super+Tab): up = next (right), down = previous (left).
  // GNOME's own handler does it the other way round; with the switch off it runs as before.
  _hookSwitcherWheel() {
    const proto = SwitcherPopup.SwitcherPopup.prototype, show = proto.show, ext = this;
    this._switcherShow = show;
    proto.show = function (...args) {
      this._neroWheel ??= this.connect("scroll-event", (_a, ev) => {
        const d = ev.get_scroll_direction(), { UP, DOWN } = Clutter.ScrollDirection;
        if (!ext._on("alt-tab-wheel") || (d !== UP && d !== DOWN)) return Clutter.EVENT_PROPAGATE;
        this._disableHover();
        this._scrollHandler(d === UP ? DOWN : UP);
        return Clutter.EVENT_STOP;
      });
      return show.apply(this, args);
    };
    this._switcherOurs = proto.show;
  }

  // A feature switch from the settings window (all on by default).
  _on(key) {
    return this._settings?.get_boolean(key) ?? false;
  }

  // The tray icon, there or not as the show-indicator switch says.
  _showIndicator() {
    const on = this._on("show-indicator");
    if (on && !this._indicator) {
      this._indicator = new Indicator(this);
      Main.panel.addToStatusArea(this.uuid, this._indicator);
    } else if (!on && this._indicator) {
      this._indicator.destroy();
      this._indicator = null;
    }
  }

  // GNOME settings that would fight ours, off while we run. The old values
  // are kept in our own settings, so a crash cannot lose them: the next
  // enable keeps the first saved value, disable puts them all back.
  _override() {
    const saved = JSON.parse(this._settings.get_string("overridden") || "{}");
    for (const [schema, key, ours] of OVERRIDES) {
      const s = new Gio.Settings({ schema_id: schema });
      saved[`${schema}/${key}`] ??= s.get_value(key).print(true);
      s.set_value(key, GLib.Variant.parse(null, ours, null, null));
    }
    this._settings.set_string("overridden", JSON.stringify(saved));
  }

  _restoreOverrides() {
    const saved = JSON.parse(this._settings.get_string("overridden") || "{}");
    for (const [id, text] of Object.entries(saved)) {
      const cut = id.lastIndexOf("/");
      try {
        new Gio.Settings({ schema_id: id.slice(0, cut) }).set_value(id.slice(cut + 1), GLib.Variant.parse(null, text, null, null));
      } catch (e) {
        console.error(`nero-tiling: could not put back ${id}: ${e}`);
      }
    }
    this._settings.set_string("overridden", "{}");
  }

  // The layout list (tray: Edit Layouts..., or Menu while editing).
  openPicker() {
    this._editor.close();
    this._picker.open();
  }

  // Edit layout l on the screen last picked with Tab (first time: the primary).
  editLayout(l, isNew) {
    this._picker.close();
    // the screen picked last may be unplugged since
    const m = this._editorMonitor;
    this._editor.open(l, m !== undefined && m < global.display.get_n_monitors() ? m : Main.layoutManager.primaryIndex, isNew);
  }

  // Super+arrow: the focused window goes to the next tile that way; past the
  // last tile, into the monitor on that side. A window in no tile first snaps
  // into the tile under its centre.
  moveFocused(dir) {
    const w = global.display.focus_window;
    if (!w || !tileable(w) || w.is_fullscreen()) return;
    const max = isMax(w);
    if (max) w.get_maximized ? w.unmaximize(Meta.MaximizeFlags.BOTH) : w.unmaximize();
    const ws = w.get_workspace(), mon = w.get_monitor();
    if (!ws || mon < 0) return;
    const frame = plain(w.get_frame_rect());
    const tiles = this._tiles(ws, mon);
    let i = tileOf(tiles, frame);
    if (i < 0) {
      i = tileAt(tiles, { x: frame.x + frame.width / 2, y: frame.y + frame.height / 2 });
      // just unmaximized: on Wayland the frame is still the full screen until the app answers
      if (i >= 0 && !max) w._neroOrig ??= frame;
      return void (i >= 0 && this._place(w, tiles[i]));
    }
    const j = nextTile(tiles, i, dir);
    if (j >= 0) return this._place(w, tiles[j]);
    const other = global.display.get_monitor_neighbor_index(mon, MONITOR_DIR[dir]);
    if (other < 0) return;
    const there = this._tiles(ws, other);
    // the window's centre on the other axis, in screen pixels
    const at = dir === "left" || dir === "right" ? frame.y + frame.height / 2 : frame.x + frame.width / 2;
    const k = enteringTile(there, dir, at);
    if (k >= 0) this._place(w, there[k]);
  }

  // Super+R: every window on the monitor under the pointer (current
  // workspace) goes back into a tile of that monitor's layout.
  retile() {
    const [x, y] = global.get_pointer();
    const mon = monitorAt({ x, y });
    const ws = global.workspace_manager.get_active_workspace();
    if (mon < 0) return;
    const tiles = this._tiles(ws, mon);
    const wins = global.display
      .sort_windows_by_stacking(ws.list_windows().filter((w) => w.get_monitor() === mon && !w.minimized && tileable(w) && !w.is_fullscreen()))
      .reverse();
    retileAssign(tiles, wins.map((w) => plain(w.get_frame_rect()))).forEach((i, k) => {
      if (i < 0) return;
      const w = wins[k];
      if (isMax(w)) w.get_maximized ? w.unmaximize(Meta.MaximizeFlags.BOTH) : w.unmaximize();
      this._place(w, tiles[i]);
    });
  }

  // Taskbar menu "Move to screen": the app's windows go to monitor mon, each
  // into a free tile there (or kept where it lands when auto-tiling is off).
  moveApp(app, mon) {
    for (const w of app.get_windows()) {
      if (w.get_window_type() !== Meta.WindowType.NORMAL || w.is_skip_taskbar() || w.get_monitor() === mon) continue;
      w.move_to_monitor(mon);
      // a menu Dash to Panel kept from before a disable still calls this
      if (!this._on("enable-autotiling")) continue;
      // a moment later: Nero Workspaces first puts a parked window on its workspace there
      const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 100, () => {
        this._timers.delete(id);
        if (w.get_compositor_private()) this._autoTile(w);
        return GLib.SOURCE_REMOVE;
      });
      this._timers.add(id);
    }
  }

  // Super+right-click on a window fills the free space around it instead of
  // opening the window menu. Mutter turns Super+right-click into a window-menu
  // request before the app sees the click, so this works on windows that draw
  // their own title bar too.
  _hookWindowMenu() {
    const mm = Main.wm._windowMenuManager;
    if (!mm) return;
    const old = mm.showWindowMenuForWindow;
    const hook = { on: true };
    const ours = (w, type, rect) => {
      // still called after disable when another extension wrapped us later
      if (hook.on && superHeld() && this._on("fill-free-space") && this.fill(w)) return;
      old.call(mm, w, type, rect);
      if (hook.on && this._on("window-menu")) this._extendMenu(mm._manager?.activeMenu, w);
    };
    this._menuHook = { mm, old, ours, hook, own: Object.hasOwn(mm, "showWindowMenuForWindow") };
    mm.showWindowMenuForWindow = ours;
  }

  // The window menu gets, on top: every layout as a small picture (click a
  // tile to put the window there) and "Fill free space".
  _extendMenu(menu, w) {
    if (!menu || !tileable(w) || w.is_fullscreen()) return;
    const ws = w.get_workspace(), mon = w.get_monitor();
    if (!ws || mon < 0) return;
    const wa = plain(ws.get_work_area_for_monitor(mon));
    const layouts = this._layouts(mon);
    menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem(), 0);
    menu.addAction("Fill free space", () => this.fill(w)).setOrnament(PopupMenu.Ornament.NONE);
    menu.moveMenuItem(menu._getMenuItems().at(-1), 0);
    if (!layouts.length) return;
    const sa = assistantLayout(layouts, wa, 36, 8, 0);
    const item = new PopupMenu.PopupBaseMenuItem({ activate: false, can_focus: false, style_class: "nero-tiling-menu-item" });
    const box = new St.Widget({ width: sa.panel.width, height: sa.panel.height });
    for (const m of sa.minis) {
      const b = new St.Button({ style_class: "nero-tiling-mini nero-tiling-menu-tile", can_focus: true, x: m.rect.x - sa.panel.x, y: m.rect.y - sa.panel.y, width: m.rect.width, height: m.rect.height });
      b.connect("clicked", () => {
        menu.close();
        const r = tileRects(layouts[m.layout], wa, ...this._gaps())[m.tile];
        if (isMax(w)) w.get_maximized ? w.unmaximize(Meta.MaximizeFlags.BOTH) : w.unmaximize();
        else w._neroOrig ??= plain(w.get_frame_rect());
        this._place(w, r);
      });
      box.add_child(b);
    }
    item.add_child(box);
    menu.addMenuItem(item, 0);
  }

  _unhookWindowMenu() {
    const h = this._menuHook;
    if (!h) return;
    h.hook.on = false;
    // only take ours off when it is on top; a wrapper above us keeps calling through
    if (h.mm.showWindowMenuForWindow === h.ours) {
      if (h.own) h.mm.showWindowMenuForWindow = h.old;
      else delete h.mm.showWindowMenuForWindow;
    }
    this._menuHook = null;
  }

  // Grow w into the empty space around it, up to other windows or the screen
  // edge. False when w is not a window this works on.
  fill(w) {
    if (!tileable(w) || isMax(w) || w.is_fullscreen()) return false;
    const ws = w.get_workspace(), mon = w.get_monitor();
    if (!ws || mon < 0) return false;
    const r = fillRect(plain(w.get_frame_rect()), othersOn(ws, mon, w), plain(ws.get_work_area_for_monitor(mon)), ...this._gaps());
    if (r.width > 0 && r.height > 0) {
      w._neroOrig ??= plain(w.get_frame_rect());
      this._place(w, r);
    }
    return true;
  }

  // All layouts, or with mon only those shown on that monitor; [] when there
  // are none or the setting is broken.
  _layouts(mon) {
    try {
      const all = JSON.parse(this._settings.get_string("layouts-json") || "[]");
      return mon === undefined ? all : onScreen(all, connectorOf(mon));
    } catch (e) {
      console.error(`nero-tiling: layouts-json is not valid JSON: ${e}`);
      return [];
    }
  }

  _gaps() {
    return [this._settings.get_uint("inner-gaps"), this._settings.get_uint("outer-gaps")];
  }

  // The layout's tiles in pixels for a workspace and monitor, [] without layouts.
  _tiles(ws, mon) {
    const layout = layoutFor(this._layouts(mon), this._settings.get_value("selected-layouts").deepUnpack(), ws.index(), mon);
    return layout ? tileRects(layout, plain(ws.get_work_area_for_monitor(mon)), ...this._gaps()) : [];
  }

  // Dragging a window: with Ctrl held the layout shows and the window drops
  // into the open space under the pointer (or the tile); Alt as well spans
  // from the tile where Alt went down to the tile under the pointer. A
  // window that was tiled gets its old size back once it moves.
  _onGrabBegin(w, op) {
    if (!w) return;
    // the user has the window now: no pull back to the tile it was placed in
    for (const id of w._neroKeepIds ?? []) this._dropTimer(id);
    const name = grabName(op);
    // a browser tab in the hand: Mutter flags it "unconstrained" (1024), as it does a Super+drag
    const tab = name === "MOVING" && (op & 1024) !== 0 && !superHeld();
    // with Ctrl, every moved window is held at a top edge, also one Nero does not tile
    if (name === "MOVING" && !(tileable(w) || w.is_fullscreen() || isMax(w)) && w.get_window_type() === Meta.WindowType.NORMAL) {
      this._stopDrag();
      const [x, y] = global.get_pointer();
      this._drag = { w, tab, start: { x, y }, holdOnly: true };
      this._makeHolds(this._drag);
      if (tab) this._follow(this._drag);
      this._dragTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 16, () => this._dragTick());
      return;
    }
    // a fullscreen or maximized window reports allows_resize() false, and the drag pulls it out: take it too
    if (!(tileable(w) || w.is_fullscreen() || isMax(w))) return;
    const sides = grabSides(name);
    if (sides) return void (this._on("linked-resize") && this._startResize(w, ...sides));
    if (name !== "MOVING") return;
    this._stopDrag();
    const [x, y] = global.get_pointer();
    this._drag = { w, tab, start: { x, y }, startFrame: plain(w.get_frame_rect()), fromMax: isMax(w) || w.is_fullscreen(), spanFrom: -1, target: null, moved: false };
    this._makeHolds(this._drag);
    if (tab) this._follow(this._drag);
    this._dragTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, 16, () => this._dragTick());
  }

  // A dragged tab stays exactly under the pointer. Mutter holds a window side
  // back for up to 32 px at every screen edge (no setting turns that off), so a
  // tab stuck on each edge and then jumped. This runs after Mutter's own move
  // in the same frame, so only the right place is painted. Shift keeps
  // Mutter's snapping.
  _follow(d) {
    const f = d.w.get_frame_rect(), share = (p, at, size) => Math.min(Math.max((p - at) / size, 0), 1);
    const sx = share(d.start.x, f.x, f.width), sy = share(d.start.y, f.y, f.height);
    d.follow = global.compositor.get_laters().add(Meta.LaterType.BEFORE_REDRAW, () => {
      const [px, py, mods] = global.get_pointer(), r = d.w.get_frame_rect();
      if (mods & Clutter.ModifierType.SHIFT_MASK || isMax(d.w) || d.w.is_fullscreen()) return GLib.SOURCE_CONTINUE;
      const x = Math.round(px - sx * r.width), y = Math.round(py - sy * r.height);
      if (x !== r.x || y !== r.y) d.w.move_frame(/* user_op = */ true, x, y);
      return GLib.SOURCE_CONTINUE;
    });
    // the ends of GNOME's and Dash to Panel's panels stop the pointer at the side of the screen: let it through
    const walls = [Main.layoutManager, ...(global.dashToPanel?.panels ?? [])].flatMap((p) => [p._leftPanelBarrier, p._rightPanelBarrier]).filter(Boolean);
    d.walls = walls.map((b) => [b, b.connect("hit", (_b, ev) => b.release(ev))]);
  }

  // A drag over the top edge of a screen (going down onto it, or up off it)
  // stops on that screen's top row, so its top band's maximize can be hit.
  // Side edges never stop (user, 15 + 16 Dec). Without Ctrl only the layout
  // bar stops a drag going up (pull back 10 px and push again to go
  // through); beside it the drag leaves freely. With Ctrl the whole top is
  // shut going up; coming down it stops once (user, 18 + 20 Dec). A dragged
  // tab passes the layout bar too (user, 28 Dec)
  _makeHolds(d) {
    const mons = [...Array(global.display.get_n_monitors()).keys()].map((i) => plain(global.display.get_monitor_geometry(i)));
    const ws = d.w.get_workspace() ?? global.workspace_manager.get_active_workspace();
    const bar = (mon) => {
      if (d.tab || d.holdOnly || !this._on("snap-assistant")) return null;
      const { sa } = this._monInfo(d, ws, mon);
      return sa.minis.length ? sa.panel : null;
    };
    d.ctrl = (global.get_pointer()[2] & Clutter.ModifierType.CONTROL_MASK) !== 0;
    d.holds = holdEdges(mons).map((e) => ({ ...e, dir: d.start.y < e.y ? "down" : "up", held: false, barrier: null, span: null, key: "", bar: bar(e.mon) }));
    d.holds.forEach((h) => this._arm(h, d.ctrl));
  }

  // While a Steam game has focus its screen's borders with other screens are
  // walls, so edge-scrolling works; everything else stays seamless
  _gameWalls() {
    this._walls?.forEach((b) => b.destroy());
    this._walls = [];
    const w = global.display.focus_window;
    if (!w || w.get_monitor() < 0 || Main.overview.visible || !isGame(w)) return;
    const B = Meta.BarrierDirection, back = { "+x": B.POSITIVE_X, "-x": B.NEGATIVE_X, "+y": B.POSITIVE_Y, "-y": B.NEGATIVE_Y };
    const mons = [...Array(global.display.get_n_monitors()).keys()].map((i) => plain(global.display.get_monitor_geometry(i)));
    for (const e of screenWalls(mons, w.get_monitor())) {
      try {
        this._walls.push(new Meta.Barrier({ backend: global.backend, x1: e.x1, y1: e.y1, x2: e.x2, y2: e.y2, directions: back[e.back] }));
      } catch (err) {
        console.error(`nero-tiling: no game wall: ${err}`);
      }
    }
  }

  // (Re)makes h's barrier for its dir and span; a no-op when neither changed,
  // so a drag does not tear barriers down and up on every tick
  _arm(h, ctrl) {
    h.span = holdSpan(h, ctrl, h.bar);
    const key = h.span ? `${h.dir}:${h.span}` : "";
    if (key === h.key) return;
    h.key = key;
    h.barrier?.destroy();
    h.barrier = null;
    if (!h.span) return;
    // down: a barrier just under row y that lets the pointer back up; up: one on row y that lets it back down
    const y = h.dir === "down" ? h.y + 1 : h.y;
    try {
      h.barrier = new Meta.Barrier({ backend: global.backend, x1: h.span[0], y1: y, x2: h.span[1], y2: y, directions: h.dir === "down" ? Meta.BarrierDirection.NEGATIVE_Y : Meta.BarrierDirection.POSITIVE_Y });
    } catch (err) {
      console.error(`nero-tiling: no pointer barrier: ${err}`);
    }
  }

  _dragTick() {
    const d = this._drag;
    if (!d) return GLib.SOURCE_REMOVE;
    const [x, y, mods] = global.get_pointer();
    const p = { x, y };
    const ctrl = (mods & Clutter.ModifierType.CONTROL_MASK) !== 0, flip = ctrl !== d.ctrl;
    d.ctrl = ctrl;
    for (const h of d.holds) {
      const was = h.dir;
      if (holdStep(h, p, ctrl && h.dir === "up") !== was || flip) this._arm(h, ctrl);
    }
    if (d.holdOnly) return GLib.SOURCE_CONTINUE;
    if (Math.hypot(x - d.start.x, y - d.start.y) > 4) d.moved = true;
    // the size from before the tile; Mutter takes none while the window is still maximized
    if (d.moved && !d.sized && !isMax(d.w) && !d.w.is_fullscreen()) {
      d.sized = true;
      d.orig = d.w._neroOrig ?? null;
      d.w._neroOrig = null;
      if (d.orig && this._on("restore-original-size")) {
        const r = restoreRect(plain(d.w.get_frame_rect()), d.orig, p);
        d.w.move_resize_frame(/* user_op = */ true, r.x, r.y, r.width, r.height);
        d.startFrame = r;
        d.fromMax = false;
      }
    }
    d.max = false;
    const ws = d.w.get_workspace(), mon = monitorAt(p);
    if (!ws || mon < 0) {
      this._overlay.hide();
      d.target = null;
      return GLib.SOURCE_CONTINUE;
    }
    const info = this._monInfo(d, ws, mon), { g, wa, tiles, sa, dist } = info;
    if (!(mods & Clutter.ModifierType.CONTROL_MASK) || !this._on("ctrl-drag-tiling")) {
      d.spanFrom = -1;
      // near the top: the snap assistant; dropping on one of its small tiles
      // puts the window in that tile of that layout
      // it stays open while the pointer is just below it on the same screen, else it closes
      // (also when the drag crosses to another screen)
      const keep = d.assist?.mon === mon && p.y <= d.assist.sa.panel.y + d.assist.sa.panel.height + 30;
      if (d.assist && !keep) {
        d.assist = null;
        this._overlay.hideAssistant();
      }
      // it opens from the middle of the top band only (above its pictures); the band's sides go full screen
      if (!d.assist && this._on("snap-assistant") && p.y <= g.y + dist) {
        if (p.x >= sa.panel.x && p.x < sa.panel.x + sa.panel.width) d.assist = { mon, sa, tiles: info.layoutTiles };
      }
      if (d.assist) {
        const m = miniAt(d.assist.sa.minis, p);
        this._overlay.showAssistant(d.assist.sa, m);
        if (m) {
          d.target = d.assist.tiles[m.layout][m.tile];
          this._overlay.show([], d.target);
          return GLib.SOURCE_CONTINUE;
        }
      }
      // the very top, beside the assistant: the whole work area (maximize on drop);
      // on the main screen the whole assistant band; it maximizes, never F11 (user, 15 Dec).
      // Not under another screen: there a plain drag passes on without a flash (Ctrl maximizes, user 20 Dec)
      const main = mon === Main.layoutManager.primaryIndex && this._on("snap-assistant");
      if (this._on("top-edge-maximize") && p.y <= g.y + (main ? dist : 1) && monitorAt({ x: p.x, y: g.y - 1 }) < 0) {
        d.max = true;
        d.mon = mon;
        d.target = wa;
        this._overlay.show([], d.target);
        return GLib.SOURCE_CONTINUE;
      }
      // a plain drag snaps only at a screen edge, and shows just the target;
      // a tab crosses to the next screen without a flash of the tile at that edge
      const crossing = d.tab && [[-2, 0], [2, 0], [0, -2], [0, 2]].some(([dx, dy]) => ![-1, mon].includes(monitorAt({ x: p.x + dx, y: p.y + dy })));
      d.target = !crossing && this._on("screen-edges") ? edgeTarget(tiles, g, wa, p) : null;
      if (d.target) this._overlay.show([], d.target);
      else this._overlay.hideTarget();
      return GLib.SOURCE_CONTINUE;
    }
    d.assist = null;
    this._overlay.hideAssistant();
    // Ctrl-drag: the top row (where the hold stops the pointer), above the layout, maximizes (user, 18 Dec)
    if (this._on("top-edge-maximize") && p.y <= g.y + 1) {
      d.max = true;
      d.mon = mon;
      d.target = wa;
      this._overlay.show(tiles, d.target);
      return GLib.SOURCE_CONTINUE;
    }
    if (!(mods & Clutter.ModifierType.MOD1_MASK) || !this._on("span-tiles")) d.spanFrom = -1;
    else if (d.spanFrom < 0) d.spanFrom = tileAt(tiles, p);
    try {
      d.target = dropTarget(tiles, othersOn(ws, mon, d.w), wa, p, d.spanFrom, ...this._gaps());
    } catch (e) {
      console.error(`nero-tiling: drop target: ${e}`);
      d.target = tiles[tileAt(tiles, p)] ?? null;
    }
    this._overlay.show(tiles, d.target);
    return GLib.SOURCE_CONTINUE;
  }

  // A screen's layouts, tiles and snap assistant, worked out once per drag:
  // redoing them (settings + JSON) on every 16 ms tick made the top edge lag
  _monInfo(d, ws, mon) {
    const key = `${ws.index()}:${mon}`;
    d.mons ??= new Map();
    if (!d.mons.has(key)) {
      const wa = plain(ws.get_work_area_for_monitor(mon)), layouts = this._layouts(mon), gaps = this._gaps();
      d.mons.set(key, {
        g: plain(global.display.get_monitor_geometry(mon)), wa, layouts, tiles: this._tiles(ws, mon),
        sa: assistantLayout(layouts, wa), layoutTiles: layouts.map((l) => tileRects(l, wa, ...gaps)),
        dist: this._settings.get_uint("snap-assistant-distance"),
      });
    }
    return d.mons.get(key);
  }

  // Ctrl-resize: the windows touching the dragged edge (and those in line
  // with it) move their edge along while Ctrl is held; letting go of Ctrl puts
  // them back. Without Ctrl a resize is a plain resize.
  _startResize(w, dragH, dragV) {
    this._stopResize();
    const ws = w.get_workspace(), mon = w.get_monitor();
    if (!ws || mon < 0) return;
    const others = ws.list_windows().filter((o) => o !== w && o.get_monitor() === mon && !o.minimized && tileable(o) && !isMax(o) && !o.is_fullscreen());
    const starts = others.map((o) => plain(o.get_frame_rect()));
    const inner = this._settings.get_uint("inner-gaps");
    const gaps = { top: inner, bottom: inner, left: inner, right: inner };
    const dragStart = plain(w.get_frame_rect());
    let linked;
    try {
      linked = call("linkedFind", dragStart, dragV, dragH, starts, gaps);
    } catch (e) {
      console.error(`nero-tiling: linked resize: ${e}`);
      return;
    }
    if (!linked.length) return;
    const r = { w, dragH, dragV, dragStart, others, starts, linked, gaps, used: false };
    r.sig = w.connect("size-changed", () => this._resizeStep(r));
    this._resize = r;
  }

  _resizeStep(r) {
    const ctrl = (global.get_pointer()[2] & Clutter.ModifierType.CONTROL_MASK) !== 0;
    if (!ctrl) {
      if (r.used) r.linked.forEach((l) => moveTo(r.others[l.i], r.starts[l.i]));
      r.used = false;
      return;
    }
    r.used = true;
    try {
      linkedStep(r.linked, r.starts, r.dragStart, plain(r.w.get_frame_rect()), r.dragH, r.dragV).forEach((rect, k) => moveTo(r.others[r.linked[k].i], rect));
    } catch (e) {
      console.error(`nero-tiling: linked resize: ${e}`);
    }
  }

  // After a Ctrl-resize, the core may pull edges back where the windows on the
  // other side could not give way.
  _endResize() {
    const r = this._resize;
    this._stopResize();
    if (!r?.used) return;
    const entries = r.linked.map((l) => ({ start: r.starts[l.i], actual: plain(r.others[l.i].get_frame_rect()), h: l.h, v: l.v, gone: !r.others[l.i].get_compositor_private() }));
    try {
      for (const put of call("linkedSettle", r.dragStart, plain(r.w.get_frame_rect()), r.dragH, r.dragV, entries, r.gaps))
        moveTo(put.i < 0 ? r.w : r.others[r.linked[put.i].i], put.rect);
    } catch (e) {
      console.error(`nero-tiling: linked settle: ${e}`);
    }
  }

  // Put w on rect r. An app that cannot get as small as r keeps its own
  // minimum size and may land elsewhere or stick out past the screen edge:
  // once it has settled, it goes back to r's corner, slid fully inside the
  // work area. Wayland apps resize later, slow ones later still: check 3x.
  _place(w, r) {
    moveTo(w, r);
    for (const id of w._neroKeepIds ?? []) this._dropTimer(id);
    w._neroKeepIds = [300, 900, 2000].map((ms) => {
      const id = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
        this._timers.delete(id);
        w._neroKeepIds = w._neroKeepIds?.filter((i) => i !== id);
        this._keepIn(w, r);
        return GLib.SOURCE_REMOVE;
      });
      this._timers.add(id);
      return id;
    });
  }

  _keepIn(w, r) {
    if (!this._on("keep-in-screen") || !w.get_compositor_private() || w.minimized || isMax(w) || w.is_fullscreen()) return;
    if (this._drag?.w === w || this._resize?.w === w) return; // the user has it now
    const f = plain(w.get_frame_rect());
    const at = f.x === r.x && f.y === r.y;
    if (at && f.width <= r.width && f.height <= r.height) return;
    // moved off r since (nero-layout's restore, D-Bus Place): only slide it inside its own screen
    const ws = w.get_workspace(), mon = at ? monitorAt({ x: r.x + r.width / 2, y: r.y + r.height / 2 }) : w.get_monitor();
    if (!ws || mon < 0) return;
    const fit = call("fitToWorkArea", f, plain(ws.get_work_area_for_monitor(mon)));
    if (fit.x !== f.x || fit.y !== f.y || fit.width !== f.width || fit.height !== f.height) moveTo(w, fit);
  }

  _dropTimer(id) {
    if (this._timers.delete(id)) GLib.Source.remove(id);
  }

  _stopResize() {
    if (this._resize) this._resize.w.disconnect(this._resize.sig);
    this._resize = null;
  }

  _onGrabEnd(w) {
    if (this._resize?.w === w) return this._endResize();
    const d = this._drag;
    this._stopDrag();
    if (!d || d.w !== w) return;
    // Escape (the button is still down): Mutter put the window back, so it stays there
    if (global.get_pointer()[2] & Clutter.ModifierType.BUTTON1_MASK) {
      if (d.orig) w._neroOrig = d.orig;
      return;
    }
    // a click without a move is no drop
    if (!d.target || !d.moved) return;
    // a maximized window dragged sideways onto another screen stays maximized in Mutter
    if (!d.max && isMax(w)) w.get_maximized ? w.unmaximize(Meta.MaximizeFlags.BOTH) : w.unmaximize();
    if (!tileable(w)) return;
    // GNOME keeps the old size itself and gives it back on a drag out
    // GNOME fills the screen under the window's centre: put it under the pointer's first
    if (d.max && w.get_monitor() !== d.mon) w.move_to_monitor(d.mon);
    if (d.max) return void (w.get_maximized ? w.maximize(Meta.MaximizeFlags.BOTH) : w.maximize());
    const r = d.target;
    // a maximized or fullscreen start frame is the whole screen, not a size to go back to
    if (!d.fromMax) w._neroOrig = { ...d.startFrame };
    this._place(w, r);
  }

  _stopDrag() {
    for (const h of this._drag?.holds ?? []) h.barrier?.destroy();
    if (this._drag?.follow) global.compositor.get_laters().remove(this._drag.follow);
    for (const [b, id] of this._drag?.walls ?? []) b.disconnect(id);
    if (this._dragTimer) GLib.Source.remove(this._dragTimer);
    this._dragTimer = 0;
    this._drag = null;
    this._overlay?.hide();
  }

  // One-time copy of the user's own layouts from Tiling Shell's settings.
  // The Full layout (one plain field) is added here once, so deleting it sticks.
  _importLayouts() {
    if (this._settings.get_string("layouts-json")) return;
    const layouts = readDconf("layouts-json");
    let list = [];
    try {
      list = layouts ? JSON.parse(layouts.unpack()) : [];
    } catch (e) {
      console.error(`nero-tiling: Tiling Shell's layouts-json is not valid JSON: ${e}`);
    }
    this._settings.set_string("layouts-json", JSON.stringify(withFull(list)));
    if (!layouts) return;
    const sel = readDconf("selected-layouts");
    if (sel) this._settings.set_value("selected-layouts", sel);
    // the rest of the user's Tiling Shell choices that Nero Tiling also has
    for (const key of ["enable-autotiling", "inner-gaps", "outer-gaps"]) {
      const v = readDconf(key);
      if (v) this._settings.set_value(key, v);
    }
    console.log("nero-tiling: imported layouts from Tiling Shell's settings");
  }

  // Place a new window once it has drawn its first frame (before that, apps
  // still move and size themselves).
  _onCreated(w) {
    if (w.get_window_type() !== Meta.WindowType.NORMAL || w.get_transient_for() || w.is_skip_taskbar()) return;
    const actor = w.get_compositor_private();
    if (!actor) return;
    this._pending ??= [];
    const entry = [actor, 0, 0];
    const done = () => {
      actor.disconnect(entry[1]);
      actor.disconnect(entry[2]);
      this._pending = this._pending?.filter((e) => e !== entry) ?? null;
    };
    // a window closed before its first frame: no disconnect on a disposed actor later
    entry[2] = actor.connect("destroy", done);
    entry[1] = actor.connect("first-frame", () => {
      done();
      if (!this._settings) return;
      this._toHome(w);
      if (this._settings.get_boolean("enable-autotiling") && tileable(w)) this._autoTile(w);
    });
    this._pending.push(entry);
  }

  // A window of an app with a saved screen opens there (when it is connected).
  _toHome(w) {
    // on Wayland a dialog gets its parent after window-created: it stays by its parent
    if (w.get_transient_for() || w.is_skip_taskbar()) return;
    const id = Shell.WindowTracker.get_default().get_window_app(w)?.get_id();
    const home = id && this._settings.get_value("app-screens").deepUnpack()[id];
    const mon = monitorForConnector(home);
    if (mon >= 0 && w.get_monitor() !== mon) w.move_to_monitor(mon);
  }

  _autoTile(w) {
    if (w.minimized || isMax(w) || w.is_fullscreen()) return;
    const ws = w.get_workspace(), mon = w.get_monitor();
    if (!ws || mon < 0) return;
    const tiles = this._tiles(ws, mon);
    if (!tiles.length) return;
    const r = placeNew(tiles, othersOn(ws, mon, w), plain(ws.get_work_area_for_monitor(mon)), this._gaps()[0]);
    if (r) this._place(w, r);
  }
}
