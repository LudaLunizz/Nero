// "Select the layout to edit": every layout as a small picture with
// ‹ delete › under it, with more than one screen a row of screen numbers
// (lit = the layout is offered on that screen), a + for a new layout, and Close. A click on a picture
// opens it in the editor.
import Clutter from "gi://Clutter";
import St from "gi://St";
import * as Main from "resource:///org/gnome/shell/ui/main.js";
import { moveLayout, newLayout, withScreen } from "./logic.js";
import { connectorOf } from "./appmenu.js";

const PIC_W = 128, PIC_H = 72;

export class Picker {
  constructor(ext) {
    this._ext = ext;
  }

  get isOpen() {
    return !!this._actor;
  }

  open() {
    this.close();
    const mon = this._ext._editorMonitor ?? Main.layoutManager.primaryIndex;
    const g = Main.layoutManager.monitors[mon] ?? Main.layoutManager.primaryMonitor;
    this._actor = new St.BoxLayout({ vertical: true, reactive: true, style_class: "nero-tiling-picker" });
    this._actor.add_child(new St.Label({ text: "Select the layout to edit", style_class: "nero-tiling-help-title", x_align: Clutter.ActorAlign.CENTER }));
    this._row = new St.BoxLayout({ style_class: "nero-tiling-picker-row" });
    this._actor.add_child(this._row);
    const close = new St.Button({ label: "Close", style_class: "nero-tiling-button", can_focus: true, x_expand: true });
    close.connect("clicked", () => this.close());
    this._actor.add_child(close);
    Main.layoutManager.addTopChrome(this._actor);
    this._grab = Main.pushModal(this._actor);
    this._actor.connect("key-press-event", (_a, e) => {
      if (e.get_key_symbol() === Clutter.KEY_Escape) this.close();
      return Clutter.EVENT_STOP;
    });
    this._actor.connect("notify::allocation", () => this._actor.set_position(g.x + Math.round((g.width - this._actor.width) / 2), g.y + g.height - this._actor.height - 24));
    this._fill();
  }

  close() {
    if (!this._actor) return;
    if (this._grab) Main.popModal(this._grab);
    this._grab = null;
    this._actor.destroy();
    this._actor = null;
  }

  _fill() {
    this._row.destroy_all_children();
    const ext = this._ext, layouts = ext._layouts();
    const screens = Array.from({ length: global.display.get_n_monitors() }, (_, m) => connectorOf(m));
    layouts.forEach((l, i) => {
      const col = new St.BoxLayout({ vertical: true, style_class: "nero-tiling-picker-entry" });
      const pic = new St.Button({ style_class: "nero-tiling-pick nero-tiling-picker-pic", can_focus: true, accessible_name: l.id });
      const box = new St.Widget({ width: PIC_W, height: PIC_H });
      for (const t of l.tiles)
        box.add_child(new St.Widget({ style_class: "nero-tiling-mini", x: Math.round(t.x * PIC_W), y: Math.round(t.y * PIC_H), width: Math.round((t.x + t.width) * PIC_W) - Math.round(t.x * PIC_W), height: Math.round((t.y + t.height) * PIC_H) - Math.round(t.y * PIC_H) }));
      pic.set_child(box);
      pic.connect("clicked", () => this._edit(l, /* isNew = */ false));
      col.add_child(pic);
      const tools = new St.BoxLayout({ x_align: Clutter.ActorAlign.CENTER, style_class: "nero-tiling-picker-tools" });
      const tool = (icon, name, fn) => {
        const b = new St.Button({ style_class: "nero-tiling-round-button", can_focus: true, accessible_name: name, child: new St.Icon({ icon_name: icon, icon_size: 14 }) });
        b.connect("clicked", fn);
        tools.add_child(b);
      };
      if (i > 0) tool("go-previous-symbolic", "Move left", () => this._set(moveLayout(ext._layouts(), i, -1)));
      // the last layout stays: without one there is nothing to tile into
      if (layouts.length > 1) tool("user-trash-symbolic", "Delete", () => this._set(ext._layouts().filter((o) => o.id !== l.id)));
      if (i < layouts.length - 1) tool("go-next-symbolic", "Move right", () => this._set(moveLayout(ext._layouts(), i, 1)));
      col.add_child(tools);
      if (screens.length > 1) {
        const row = new St.BoxLayout({ x_align: Clutter.ActorAlign.CENTER, style_class: "nero-tiling-picker-tools" });
        screens.forEach((c, m) => {
          const on = !l.screens?.length || l.screens.includes(c);
          const b = new St.Button({ label: `${m + 1}`, style_class: "nero-tiling-round-button nero-tiling-screen-button", can_focus: true, toggle_mode: true, checked: on, accessible_name: `Screen ${m + 1} (${c})` });
          b.connect("clicked", () => this._set(withScreen(ext._layouts(), l.id, c, !on, screens)));
          row.add_child(b);
        });
        col.add_child(row);
      }
      this._row.add_child(col);
    });
    const add = new St.Button({ style_class: "nero-tiling-pick nero-tiling-picker-pic", can_focus: true, accessible_name: "New layout", child: new St.Icon({ icon_name: "list-add-symbolic", icon_size: 32 }) });
    add.set_size(PIC_W + 8, PIC_H + 8);
    add.connect("clicked", () => this._edit(newLayout(ext._layouts()), true));
    const col = new St.BoxLayout({ vertical: true, style_class: "nero-tiling-picker-entry" });
    col.add_child(add);
    this._row.add_child(col);
  }

  _set(layouts) {
    this._ext._settings.set_string("layouts-json", JSON.stringify(layouts));
    this._fill();
  }

  _edit(l, isNew) {
    this.close();
    this._ext.editLayout(l, isNew);
  }
}
