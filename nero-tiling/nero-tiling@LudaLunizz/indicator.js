// The tray icon: per monitor, its layouts as small pictures; a click makes
// it that monitor's layout on the current workspace (all of its own with Nero Workspaces). Under them: Edit
// Layouts..., New Layout... and a gear for the settings window. While the editor is open the menu is Menu
// (back to the layout list), Info, Save and Cancel. The menu is rebuilt each
// time it opens, so it always shows the current monitors and layouts.
import Clutter from "gi://Clutter";
import GLib from "gi://GLib";
import GObject from "gi://GObject";
import St from "gi://St";
import * as Main from "resource:///org/gnome/shell/ui/main.js";
import * as PanelMenu from "resource:///org/gnome/shell/ui/panelMenu.js";
import * as PopupMenu from "resource:///org/gnome/shell/ui/popupMenu.js";
import { assistantLayout, layoutFor, withSelected, newLayout } from "./logic.js";
import { connectorOf } from "./appmenu.js";

export const Indicator = GObject.registerClass(
  class Indicator extends PanelMenu.Button {
    _init(ext) {
      super._init(0.5, "Nero Tiling");
      this._ext = ext;
      this.add_child(new St.Icon({ icon_name: "view-grid-symbolic", style_class: "system-status-icon" }));
      // build before opening: GNOME does not open a menu without items
      const open = this.menu.open.bind(this.menu);
      this.menu.open = (animate) => {
        this._build();
        open(animate);
      };
    }

    _build() {
      this.menu.removeAll();
      const ext = this._ext;
      if (ext._editor.isOpen) {
        this.menu.addAction("Menu", () => ext.openPicker());
        this.menu.addAction("Info", () => ext._editor.showHelp());
        this.menu.addAction("Save", () => ext._editor.close(true));
        this.menu.addAction("Cancel", () => ext._editor.close());
        return;
      }
      const settings = ext._settings;
      const ws = global.workspace_manager.get_active_workspace_index();
      const selected = settings.get_value("selected-layouts").deepUnpack();
      for (let mon = 0; mon < global.display.get_n_monitors(); mon++) {
        const g = global.display.get_monitor_geometry(mon);
        const connector = connectorOf(mon); // layoutManager's monitors carry no connector
        const layouts = ext._layouts(mon);
        this.menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem(`Monitor ${mon + 1}${connector ? ` (${connector})` : ""}`));
        const current = layoutFor(layouts, selected, ws, mon);
        const sa = assistantLayout(layouts, { x: 0, y: 0, width: g.width, height: g.height }, 36, 8, 0);
        const item = new PopupMenu.PopupBaseMenuItem({ activate: false, can_focus: false });
        const box = new St.Widget({ width: sa.panel.width, height: sa.panel.height });
        layouts.forEach((l, li) => {
          const mine = sa.minis.filter((m) => m.layout === li);
          const x0 = Math.min(...mine.map((m) => m.rect.x)), y0 = Math.min(...mine.map((m) => m.rect.y));
          const w = Math.max(...mine.map((m) => m.rect.x + m.rect.width)) - x0, h = Math.max(...mine.map((m) => m.rect.y + m.rect.height)) - y0;
          const b = new St.Button({ style_class: "nero-tiling-pick", can_focus: true, x: x0 - sa.panel.x, y: y0 - sa.panel.y, width: w, height: h, accessible_name: l.id });
          if (l === current) b.add_style_pseudo_class("checked");
          const pic = new St.Widget({ width: w, height: h });
          for (const m of mine) {
            const t = new St.Widget({ style_class: "nero-tiling-mini", x: m.rect.x - x0, y: m.rect.y - y0, width: m.rect.width, height: m.rect.height });
            pic.add_child(t);
          }
          b.set_child(pic);
          b.connect("clicked", () => {
            const now = settings.get_value("selected-layouts").deepUnpack();
            settings.set_value("selected-layouts", new GLib.Variant("aas", withSelected(now, ws, mon, l.id)));
            this.menu.close();
          });
          box.add_child(b);
        });
        item.add_child(box);
        this.menu.addMenuItem(item);
      }
      const row = new PopupMenu.PopupBaseMenuItem({ activate: false, can_focus: false, style_class: "nero-tiling-menu-buttons" });
      const button = (icon, text, fn) => {
        const b = new St.Button({ style_class: "nero-tiling-button", can_focus: true, x_expand: !!text, accessible_name: text || "Settings" });
        const inner = new St.BoxLayout({ x_align: Clutter.ActorAlign.CENTER });
        inner.add_child(new St.Icon({ icon_name: icon, icon_size: 16 }));
        if (text) inner.add_child(new St.Label({ text: ` ${text}`, y_align: Clutter.ActorAlign.CENTER }));
        b.set_child(inner);
        b.connect("clicked", () => {
          this.menu.close();
          fn();
        });
        row.add_child(b);
      };
      button("document-edit-symbolic", "Edit Layouts...", () => ext.openPicker());
      button("list-add-symbolic", "New Layout...", () => ext.editLayout(newLayout(ext._layouts()), true));
      button("emblem-system-symbolic", "", () => ext.openPreferences()); // the settings window, like a gear
      this.menu.addMenuItem(row);
    }
  }
);
