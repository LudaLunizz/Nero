// Taskbar right-click menu (GNOME's app menu, which Dash to Panel and the
// dash build on): "Move to screen N" sends the app's windows to that monitor,
// "Always open on this screen" saves the taskbar's monitor for the app, so its
// new windows open there, also after logout and reboot. Dash to Panel's
// "Isolate monitors" makes the icon follow the windows to that taskbar.
import GLib from "gi://GLib";
import Meta from "gi://Meta";
import * as AppMenu from "resource:///org/gnome/shell/ui/appMenu.js";
import * as PopupMenu from "resource:///org/gnome/shell/ui/popupMenu.js";

// Connector name (DP-1, HDMI-2 ...) of monitor index, or "".
export function connectorOf(index) {
  const lm = global.backend.get_monitor_manager().get_logical_monitors().find((l) => l.get_number() === index);
  return lm?.get_monitors()[0]?.get_connector() ?? "";
}

// Monitor index for a connector name, or -1 if it is empty or not connected.
export const monitorForConnector = (c) => (c ? global.backend.get_monitor_manager().get_monitor_for_connector(c) : -1);

// Adds our section each time an app menu opens. Returns the undo function.
export function hookAppMenu(ext) {
  const proto = AppMenu.AppMenu.prototype;
  const own = Object.hasOwn(proto, "open"), old = proto.open;
  const hook = { on: true };
  const ours = function (...args) {
    if (hook.on) {
      try {
        addSection(ext, this);
      } catch (e) {
        console.error(`nero-tiling: app menu: ${e}`);
      }
    }
    return old.apply(this, args);
  };
  proto.open = ours;
  return () => {
    hook.on = false;
    if (proto.open !== ours) return; // someone wrapped us later; they keep calling through
    if (own) proto.open = old;
    else delete proto.open;
  };
}

function addSection(ext, menu) {
  menu._neroSection?.destroy();
  menu._neroSection = null;
  const app = menu._app, id = app?.get_id();
  if (!id) return;
  const settings = ext._settings;
  if (!settings.get_boolean("taskbar-menu")) return;
  const screens = () => settings.get_value("app-screens").deepUnpack();
  const save = (map) => settings.set_value("app-screens", new GLib.Variant("a{ss}", map));
  const here = menu.sourceActor?.dtpPanel?.monitor?.index ?? -1; // the taskbar's monitor (Dash to Panel)
  const wins = app.get_windows().filter((w) => w.get_window_type() === Meta.WindowType.NORMAL && !w.is_skip_taskbar());
  const n = global.display.get_n_monitors();
  const section = new PopupMenu.PopupMenuSection();
  if (wins.length && n > 1) {
    for (let m = 0; m < n; m++) {
      if (wins.every((w) => w.get_monitor() === m)) continue;
      const c = connectorOf(m);
      section.addAction(`Move to screen ${m + 1}${c ? ` (${c})` : ""}`, () => {
        ext.moveApp(app, m);
        const map = screens();
        if (map[id] && c) save({ ...map, [id]: c }); // a saved screen moves along
      });
    }
  }
  const c = here >= 0 ? connectorOf(here) : "";
  if (c) {
    const sw = new PopupMenu.PopupSwitchMenuItem("Always open on this screen", screens()[id] === c);
    sw.connect("toggled", (_i, on) => {
      const map = screens();
      if (on) {
        save({ ...map, [id]: c });
        ext.moveApp(app, here);
      } else {
        delete map[id];
        save(map);
      }
    });
    section.addMenuItem(sw);
  }
  if (section.isEmpty()) return section.destroy();
  section.addMenuItem(new PopupMenu.PopupSeparatorMenuItem(), 0);
  menu.addMenuItem(section);
  menu._neroSection = section;
}
