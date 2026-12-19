// Layout editor: one layout full screen on one monitor.
//   click: split side by side   Ctrl+click: split top/bottom (Shift too)
//   right-click: remove a tile  drag a line (or its handle): move it
//   L: join / split the pieces of the line under the pointer
//   Tab / Shift+Tab: the same layout on the next / previous monitor
//   Esc: cancel. Save, Cancel, Info and Menu are in the tray icon's menu
//   while the editor is open (it is not modal, so the panel stays usable).
// Line logic is Nero's Rust core (pickChain, isAttached, toggleChain).
import Clutter from "gi://Clutter";
import GLib from "gi://GLib";
import Meta from "gi://Meta";
import Shell from "gi://Shell";
import St from "gi://St";
import * as Main from "resource:///org/gnome/shell/ui/main.js";
import { call } from "./nero.js";
import { tileAt, splitTile, removeTile, moveLine, piecesToMove, withLayout } from "./logic.js";

const round4 = (v) => Math.round(v * 10000) / 10000;
const KEYS = ["Escape", "Tab", "<Shift>Tab", "<Shift>ISO_Left_Tab", "l", "<Shift>l"];
const HELP = [
  [["LEFT CLICK"], "to split a tile."],
  [["LEFT CLICK", "CTRL"], "to split a tile vertically."],
  [["RIGHT CLICK"], "to delete a tile."],
  [[null], "use the indicator button to save or cancel."],
];

export class Editor {
  constructor(ext) {
    this._ext = ext;
  }

  get isOpen() {
    return !!this._actor;
  }

  // Edit layout l on monitor mon. isNew: l is not in the list yet (Save adds it).
  open(l, mon, isNew = false) {
    this.close();
    const ws = global.workspace_manager.get_active_workspace();
    this._mon = mon;
    this._layout = l;
    this._isNew = isNew;
    this._tiles = l.tiles.map((t) => ({ ...t, groups: [...(t.groups ?? [])] }));
    const wa = ws.get_work_area_for_monitor(mon);
    this._wa = { x: wa.x, y: wa.y, width: wa.width, height: wa.height };
    this._actor = new St.Widget({ reactive: true, style_class: "nero-tiling-editor", x: wa.x, y: wa.y, width: wa.width, height: wa.height });
    this._layer = new St.Widget({ width: wa.width, height: wa.height });
    this._preview = new St.Widget({ style_class: "nero-tiling-edit-preview", visible: false });
    this._line = new St.Widget({ style_class: "nero-tiling-edit-line", visible: false });
    this._actor.add_child(this._layer);
    this._actor.add_child(this._preview);
    this._actor.add_child(this._line);
    // below the panel, so the tray icon (Save / Cancel) stays clickable
    Main.layoutManager.addChrome(this._actor);
    Main.layoutManager.uiGroup.set_child_below_sibling(this._actor, Main.layoutManager.panelBox);
    this._actor.connect("button-press-event", (_a, e) => this._press(e));
    this._actor.connect("motion-event", (_a, e) => this._motion(e));
    this._actor.connect("button-release-event", () => this._release());
    this._grabKeys();
    this._draw();
    this.showHelp();
    const n = global.display.get_n_monitors();
    const screen = n > 1 ? `Screen ${mon + 1} of ${n} (${wa.width}×${wa.height})   Tab: next screen   ` : "";
    this.flash(`${screen}L: join / split the line under the pointer   Drag a line to move it   Esc: cancel`, 6000);
  }

  // Take the editor down, saving first when save is true.
  close(save = false) {
    if (!this._actor) return;
    if (save) this._save();
    this._ungrabKeys();
    if (this._flashTimer) GLib.Source.remove(this._flashTimer);
    this._flashTimer = 0;
    this._help = null;
    // the next open starts clean: no drag of this layout's line, no label destroyed with the actor
    this._drag = this._pointer = this._flashLabel = null;
    this._actor.destroy();
    this._actor = null;
  }

  _save() {
    const l = { ...this._layout, tiles: this._tiles.map((t) => ({ x: round4(t.x), y: round4(t.y), width: round4(t.width), height: round4(t.height), groups: t.groups })) };
    const s = this._ext._settings;
    s.set_string("layouts-json", JSON.stringify(withLayout(this._ext._layouts(), l)));
  }

  // The "How to use the editor" card; clicks edit only once it is gone.
  showHelp() {
    if (!this._actor || this._help) return;
    const card = new St.BoxLayout({ vertical: true, reactive: true, style_class: "nero-tiling-help" });
    card.add_child(new St.Label({ text: "How to use the editor", style_class: "nero-tiling-help-title", x_align: Clutter.ActorAlign.CENTER }));
    for (const [keys, text] of HELP) {
      const row = new St.BoxLayout({ style_class: "nero-tiling-help-row" });
      keys.forEach((k, i) => {
        if (i) row.add_child(new St.Label({ text: " + ", y_align: Clutter.ActorAlign.CENTER }));
        row.add_child(k ? new St.Label({ text: k, style_class: "nero-tiling-keycap" }) : new St.Icon({ icon_name: "view-grid-symbolic", style_class: "nero-tiling-keycap" }));
      });
      row.add_child(new St.Label({ text: ` ${text}`, y_align: Clutter.ActorAlign.CENTER }));
      card.add_child(row);
    }
    const start = new St.Button({ label: "Start editing", style_class: "nero-tiling-button", can_focus: true, x_expand: true });
    start.connect("clicked", () => {
      card.destroy();
      this._help = null;
    });
    card.add_child(start);
    this._actor.add_child(card);
    card.connect("notify::allocation", () => card.set_position(Math.round((this._wa.width - card.width) / 2), Math.round((this._wa.height - card.height) / 2)));
    this._help = card;
  }

  // Short message at the bottom of the editor.
  flash(text, ms = 2500) {
    if (!this._actor) return;
    if (this._flashTimer) GLib.Source.remove(this._flashTimer);
    this._flashLabel?.destroy();
    const label = new St.Label({ text, style_class: "nero-tiling-edit-hint" });
    this._actor.add_child(label);
    label.connect("notify::allocation", () => label.set_position(Math.round((this._wa.width - label.width) / 2), this._wa.height - label.height - 24));
    this._flashLabel = label;
    this._flashTimer = GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
      this._flashTimer = 0;
      label.destroy();
      if (this._flashLabel === label) this._flashLabel = null;
      return GLib.SOURCE_REMOVE;
    });
  }

  // Esc, Tab and L work while the editor is up, without a modal grab.
  _grabKeys() {
    this._actions = new Map();
    for (const k of KEYS) {
      const action = global.display.grab_accelerator(k, Meta.KeyBindingFlags.NONE);
      if (action === Meta.KeyBindingAction.NONE) continue;
      Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.ALL);
      this._actions.set(action, k);
    }
    this._keySig = global.display.connect("accelerator-activated", (_d, action) => {
      const k = this._actions?.get(action);
      if (k) this._key(k);
    });
  }

  _ungrabKeys() {
    if (this._keySig) global.display.disconnect(this._keySig);
    this._keySig = 0;
    for (const action of this._actions?.keys() ?? []) {
      Main.wm.allowKeybinding(Meta.external_binding_name_for_action(action), Shell.ActionMode.NONE);
      global.display.ungrab_accelerator(action);
    }
    this._actions = null;
  }

  _key(k) {
    if (k === "Escape") return this.close();
    if (k === "l" || k === "<Shift>l") {
      const chain = this._pointer && this._chainAt(this._pointer);
      if (!chain) return this.flash("No line near the pointer");
      const { groups } = call("toggleChain", this._tiles, chain);
      this._tiles.forEach((t, i) => (t.groups = groups[i]));
      this._draw();
      this._showLine(chain);
      return this.flash(call("isAttached", this._tiles, chain) ? "Line joined across all columns" : "Line split: every column moves on its own");
    }
    // Tab: the same layout, edits kept, on the next monitor
    const n = global.display.get_n_monitors();
    if (n < 2) return;
    const next = (this._mon + (k === "Tab" ? 1 : n - 1)) % n;
    const l = { ...this._layout, tiles: this._tiles };
    this._ext._editorMonitor = next;
    this.open(l, next, this._isNew);
    this._help?.destroy();
    this._help = null;
  }

  // Pointer position as shares of the work area.
  _share(e) {
    const [x, y] = e.get_coords();
    return { x: (x - this._wa.x) / this._wa.width, y: (y - this._wa.y) / this._wa.height };
  }

  _chainAt(n) {
    return call("pickChain", this._tiles, n.x, n.y, this._wa.width, this._wa.height, 10);
  }

  _press(e) {
    if (this._help) return Clutter.EVENT_PROPAGATE; // the card's button needs the click
    const n = this._share(e), button = e.get_button();
    const chain = this._chainAt(n);
    if (chain && button === 1) {
      const attached = call("isAttached", this._tiles, chain);
      this._drag = { chain, segments: piecesToMove(chain, attached, chain.vertical ? n.y : n.x) };
      return Clutter.EVENT_STOP;
    }
    const i = tileAt(this._tiles, n);
    if (i < 0) return Clutter.EVENT_STOP;
    if (button === 3) this._tiles = removeTile(this._tiles, i);
    else if (button === 1) this._tiles = this._across(e) ? splitTile(this._tiles, i, n.y, /* vertical = */ false) : splitTile(this._tiles, i, n.x, /* vertical = */ true);
    this._draw();
    this._showPreview(n, e);
    return Clutter.EVENT_STOP;
  }

  // Ctrl (or Shift) held: the split runs across, top/bottom.
  _across(e) {
    return (e.get_state() & (Clutter.ModifierType.CONTROL_MASK | Clutter.ModifierType.SHIFT_MASK)) !== 0;
  }

  _motion(e) {
    const n = this._share(e);
    this._pointer = n;
    if (this._drag) {
      const d = this._drag;
      this._tiles = moveLine(this._tiles, d.chain, d.segments, d.chain.vertical ? n.x : n.y);
      this._draw();
      this._showLine(this._chainAt(n)); // d.chain still has the old position
      return Clutter.EVENT_STOP;
    }
    const chain = this._help ? null : this._chainAt(n);
    this._showLine(chain);
    if (chain || this._help) this._preview.visible = false;
    else this._showPreview(n, e);
    return Clutter.EVENT_STOP;
  }

  _release() {
    this._drag = null;
    return this._help ? Clutter.EVENT_PROPAGATE : Clutter.EVENT_STOP;
  }

  // A thin line where a click would split the tile under the pointer.
  _showPreview(n, e) {
    const i = tileAt(this._tiles, n);
    if (i < 0) return void (this._preview.visible = false);
    const t = this._tiles[i], { width: W, height: H } = this._wa;
    const x0 = Math.round(t.x * W), y0 = Math.round(t.y * H), x1 = Math.round((t.x + t.width) * W), y1 = Math.round((t.y + t.height) * H);
    if (this._across(e)) {
      this._preview.set_position(x0, Math.round(n.y * H) - 1);
      this._preview.set_size(x1 - x0, 2);
    } else {
      this._preview.set_position(Math.round(n.x * W) - 1, y0);
      this._preview.set_size(2, y1 - y0);
    }
    this._preview.visible = true;
  }

  // Tiles with their size in pixels, and a handle in the middle of each line.
  _draw() {
    this._layer.destroy_all_children();
    const { width: W, height: H } = this._wa;
    for (const t of this._tiles) {
      const x = Math.round(t.x * W), y = Math.round(t.y * H), w = Math.round((t.x + t.width) * W) - x, h = Math.round((t.y + t.height) * H) - y;
      const tile = new St.Widget({ style_class: "nero-tiling-edit-tile", x, y, width: w, height: h, layout_manager: new Clutter.BinLayout() });
      tile.add_child(new St.Label({ text: `${w}x${h}`, style_class: "nero-tiling-edit-size", x_align: Clutter.ActorAlign.CENTER, y_align: Clutter.ActorAlign.CENTER }));
      this._layer.add_child(tile);
    }
    const seen = new Set();
    for (const t of this._tiles) {
      const edges = [];
      if (t.x + t.width < 0.999) edges.push({ x: t.x + t.width, y: t.y + t.height / 2 });
      if (t.y + t.height < 0.999) edges.push({ x: t.x + t.width / 2, y: t.y + t.height });
      for (const p of edges) {
        const chain = call("pickChain", this._tiles, p.x, p.y, W, H, 2);
        if (!chain) continue;
        const piece = piecesToMove(chain, call("isAttached", this._tiles, chain), chain.vertical ? p.y : p.x);
        const from = Math.min(...piece.map((s) => s.from)), to = Math.max(...piece.map((s) => s.to));
        const key = `${chain.vertical}:${round4(chain.c)}:${round4(from)}:${round4(to)}`;
        if (seen.has(key)) continue;
        seen.add(key);
        const mid = (from + to) / 2;
        const [hx, hy, hw, hh] = chain.vertical ? [chain.c * W - 4, mid * H - 22, 8, 44] : [mid * W - 22, chain.c * H - 4, 44, 8];
        this._layer.add_child(new St.Widget({ style_class: "nero-tiling-edit-handle", x: Math.round(hx), y: Math.round(hy), width: hw, height: hh }));
      }
    }
  }

  // Light up the line under the pointer: the pieces that move together.
  _showLine(chain) {
    if (!chain) return void (this._line.visible = false);
    const { width: W, height: H } = this._wa;
    const joined = call("isAttached", this._tiles, chain);
    const piece = this._pointer ? piecesToMove(chain, joined, chain.vertical ? this._pointer.y : this._pointer.x) : chain.segments;
    const from = Math.min(...piece.map((s) => s.from)), to = Math.max(...piece.map((s) => s.to));
    if (chain.vertical) this._line.set_position(Math.round(chain.c * W) - 3, Math.round(from * H));
    else this._line.set_position(Math.round(from * W), Math.round(chain.c * H) - 3);
    this._line.set_size(chain.vertical ? 6 : Math.round((to - from) * W), chain.vertical ? Math.round((to - from) * H) : 6);
    this._line.visible = true;
  }
}
