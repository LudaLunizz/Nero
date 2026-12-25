// Nero Tiling settings: tray icon gear, the Extensions app (Settings), or
//   gnome-extensions prefs nero-tiling@LudaLunizz
//
// Every feature has a switch here (all on by default; the shell reads them
// live, no re-login), plus gaps, the snap assistant distance, the shortcuts,
// the apps saved with "Always open on this screen", and a page that lists
// every mouse and keyboard action.
import Adw from 'gi://Adw';
import Gdk from 'gi://Gdk';
import Gio from 'gi://Gio';
import GioUnix from 'gi://GioUnix';
import GLib from 'gi://GLib';
import Gtk from 'gi://Gtk';
import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

// lint-allow(duplicate-fn-body): each extension ships alone so it keeps its own copy
function switchRow(title, subtitle, settings, key) {
    const row = new Adw.SwitchRow({title, subtitle});
    settings.bind(key, row, 'active', Gio.SettingsBindFlags.DEFAULT);
    return row;
}

function spinRow(title, subtitle, settings, key, lower, upper, step) {
    const row = new Adw.SpinRow({
        title,
        subtitle,
        adjustment: new Gtk.Adjustment({lower, upper, step_increment: step, page_increment: step * 10}),
    });
    settings.bind(key, row.adjustment, 'value', Gio.SettingsBindFlags.DEFAULT);
    return row;
}

function group(page, title, description = null) {
    const g = new Adw.PreferencesGroup({title, description});
    page.add(g);
    return g;
}

// A read-only line: what to do (title) and how (the keys/mouse, on the right).
function infoRow(title, how, subtitle = null) {
    const row = new Adw.ActionRow({title, subtitle});
    if (how !== null) {
        row._how = new Gtk.Label({label: how, css_classes: ['dim-label'], valign: Gtk.Align.CENTER, wrap: how.length > 28, xalign: 1, max_width_chars: 28}); // short ones on one line
        row.add_suffix(row._how);
    }
    return row;
}

const accelLabel = accel => {
    if (!accel)
        return 'Off';
    const [ok, key, mods] = Gtk.accelerator_parse(accel);
    return ok ? Gtk.accelerator_get_label(key, mods) : accel;
};

// A shortcut row: click the button, press the new keys. Esc cancels,
// Backspace turns the shortcut off.
function shortcutRow(title, settings, key, parent) {
    const row = new Adw.ActionRow({title});
    const button = new Gtk.Button({valign: Gtk.Align.CENTER, css_classes: ['flat']});
    const show = () => button.set_label(accelLabel(settings.get_strv(key)[0]));
    show();
    const id = settings.connect(`changed::${key}`, show);
    row.connect('destroy', () => settings.disconnect(id));
    button.connect('clicked', () => {
        const dialog = new Adw.AlertDialog({
            heading: title,
            body: 'Press the new shortcut, with Super, Ctrl or Alt (F-keys also alone).\nEsc cancels, Backspace turns it off.',
        });
        dialog.add_response('cancel', 'Cancel');
        const keys = new Gtk.EventControllerKey();
        keys.connect('key-pressed', (_c, keyval, _code, state) => {
            const mods = state & Gtk.accelerator_get_default_mod_mask();
            if (keyval === 0xff1b && !mods) // Escape
                return dialog.close(), true;
            if (keyval === 0xff08 && !mods) { // BackSpace
                settings.set_strv(key, []);
                return dialog.close(), true;
            }
            // a global shortcut needs a modifier besides Shift, or it takes a typing key from every app
            const ok = keyval >= 0xffbe && keyval <= 0xffc9 || // F1-F12 alone
                (mods & ~Gdk.ModifierType.SHIFT_MASK) !== 0 && Gtk.accelerator_valid(keyval, mods);
            if (!ok)
                return true; // only modifiers so far, or a key that cannot be a shortcut
            settings.set_strv(key, [Gtk.accelerator_name(keyval, mods)]);
            dialog.close();
            return true;
        });
        dialog.add_controller(keys);
        dialog.present(parent);
    });
    row.add_suffix(button);
    row.set_activatable_widget(button);
    return row;
}

// The apps saved with "Always open on this screen", each with a remove button.
function appScreensGroup(page, settings) {
    const g = group(page, 'Always open on this screen',
        'Apps you gave a screen from the taskbar right-click menu. Their new windows open there, also after logout and reboot.');
    let rows = [];
    const fill = () => {
        rows.forEach(r => g.remove(r));
        const map = settings.get_value('app-screens').deepUnpack();
        rows = Object.entries(map).sort().map(([id, connector]) => {
            const info = GioUnix.DesktopAppInfo.new(id);
            const row = new Adw.ActionRow({title: GLib.markup_escape_text(info?.get_display_name() ?? id, -1), subtitle: `Screen ${connector}`});
            const remove = new Gtk.Button({icon_name: 'user-trash-symbolic', valign: Gtk.Align.CENTER, css_classes: ['flat'], tooltip_text: 'Forget this screen'});
            remove.connect('clicked', () => {
                const now = settings.get_value('app-screens').deepUnpack();
                delete now[id];
                settings.set_value('app-screens', new GLib.Variant('a{ss}', now));
            });
            row.add_suffix(remove);
            return row;
        });
        if (!rows.length)
            rows = [infoRow('No apps yet', null, 'Right-click an app on the taskbar, then "Always open on this screen".')];
        rows.forEach(r => g.add(r));
    };
    fill();
    return settings.connect('changed::app-screens', fill);
}

// The GNOME settings Nero Tiling switches off while it runs (put back when
// it is turned off), so nobody wonders where they went.
const OVERRIDE_NAMES = {
    'org.gnome.mutter/edge-tiling': 'GNOME edge tiling (half screen on a drag to the side)',
    'org.gnome.mutter.keybindings/toggle-tiled-left': 'GNOME Super+Left (half screen left)',
    'org.gnome.mutter.keybindings/toggle-tiled-right': 'GNOME Super+Right (half screen right)',
    'org.gnome.desktop.wm.keybindings/maximize': 'GNOME Super+Up (maximize)',
    'org.gnome.desktop.wm.keybindings/unmaximize': 'GNOME Super+Down (unmaximize)',
};

export default class NeroTilingPrefs extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();
        window._settings = settings; // keep the bindings alive
        window.set_default_size(760, 720);
        window.set_search_enabled(true);

        // ---- Tiling ----
        const tiling = new Adw.PreferencesPage({title: 'Tiling', icon_name: 'view-grid-symbolic'});
        const auto = group(tiling, 'New windows');
        auto.add(switchRow('Auto-tiling', 'Every new window goes into the first free tile of its screen\'s layout.', settings, 'enable-autotiling'));

        const drag = group(tiling, 'Dragging a window');
        drag.add(switchRow('Ctrl-drag tiling', 'Hold Ctrl while dragging: the layout shows, the window drops into the free space or tile under the pointer; the top edge is shut while Ctrl is held, and the top row fills the screen.', settings, 'ctrl-drag-tiling'));
        drag.add(switchRow('Span tiles', 'While Ctrl-dragging, press Alt too: the window covers every tile from where Alt went down to the pointer.', settings, 'span-tiles'));
        drag.add(switchRow('Screen edges', 'A plain drag to a screen edge snaps into the layout tile at that spot of the edge.', settings, 'screen-edges'));
        drag.add(switchRow('Top edge fills the screen', 'Drag to the very top of a screen, beside the layout bar: the window fills the whole screen. On the main screen (with the snap assistant on) the whole layout-bar band works. Under another screen only with Ctrl.', settings, 'top-edge-maximize'));
        drag.add(switchRow('Snap assistant', 'Drag to the top of a screen: every layout shows as small tiles, drop on one.', settings, 'snap-assistant'));
        drag.add(spinRow('Snap assistant distance', 'Pixels from the top of the screen where it opens.', settings, 'snap-assistant-distance', 10, 300, 1));
        drag.add(switchRow('Restore original size', 'A tiled window gets its old size back when you drag it out of the tile.', settings, 'restore-original-size'));

        const size = group(tiling, 'Size');
        size.add(switchRow('Linked resize', 'Resize with Ctrl held: the windows next to it move their edge along. Let go of Ctrl and they go back.', settings, 'linked-resize'));
        size.add(switchRow('Keep in screen', 'A window that cannot get as small as its tile goes to the tile corner, fully inside the screen.', settings, 'keep-in-screen'));

        const gaps = group(tiling, 'Gaps');
        gaps.add(spinRow('Between tiles', 'Pixels.', settings, 'inner-gaps', 0, 100, 1));
        gaps.add(spinRow('At the screen edge', 'Pixels.', settings, 'outer-gaps', 0, 100, 1));
        window.add(tiling);

        // ---- Menus and keys ----
        const keysPage = new Adw.PreferencesPage({title: 'Menus and keys', icon_name: 'input-keyboard-symbolic'});
        const menus = group(keysPage, 'Menus and mouse');
        menus.add(switchRow('Fill free space', 'Super+right-click on a window: it grows into the empty space around it.', settings, 'fill-free-space'));
        menus.add(switchRow('Window menu', 'Right-click a title bar (or Alt+Space): every layout as small tiles, click one to put the window there, and Fill free space.', settings, 'window-menu'));
        menus.add(switchRow('Tray icon', 'Pick the layout per screen, Edit Layouts..., New Layout... and this settings window. Off: layouts cannot be edited.', settings, 'show-indicator'));
        menus.add(switchRow('Taskbar menu', 'Right-click an app on the taskbar: Move to screen N and Always open on this screen.', settings, 'taskbar-menu'));
        menus.add(switchRow('Mouse wheel in Alt-Tab', 'While Alt-Tab is open: wheel up = next window (right), wheel down = previous (left).', settings, 'alt-tab-wheel'));

        const shortcuts = group(keysPage, 'Shortcuts', 'Click a shortcut to change it.');
        shortcuts.add(shortcutRow('Move window one tile left (or to the next screen)', settings, 'move-window-left', window));
        shortcuts.add(shortcutRow('Move window one tile right (or to the next screen)', settings, 'move-window-right', window));
        shortcuts.add(shortcutRow('Move window one tile up (or to the next screen)', settings, 'move-window-up', window));
        shortcuts.add(shortcutRow('Move window one tile down (or to the next screen)', settings, 'move-window-down', window));
        shortcuts.add(shortcutRow('Put the windows on the screen under the pointer back into its layout', settings, 'retile-monitor', window));
        window.add(keysPage);

        // ---- Screens and layouts ----
        const screens = new Adw.PreferencesPage({title: 'Screens', icon_name: 'video-display-symbolic'});
        const layouts = group(screens, 'Layouts', 'Layouts are made and picked in the tray icon.');
        const count = infoRow('Saved layouts', '');
        const showCount = () => {
            let n;
            try {
                n = JSON.parse(settings.get_string('layouts-json') || '[]').length;
            } catch {
                n = 0; // unreadable saved layouts count as none
            }
            count._how.set_label(`${n}`);
        };
        layouts.add(count);
        layouts.add(infoRow('Pick a layout for a screen', 'Tray icon, click a layout under that screen', 'For the current workspace; with Nero Workspaces for every workspace of that screen.'));
        layouts.add(infoRow('Edit or delete layouts', 'Tray icon › Edit Layouts...', 'Open, move ‹ ›, delete, or + for a new one.'));
        layouts.add(infoRow('Which layouts a screen offers', 'Tray icon › Edit Layouts..., the screen numbers under a layout', 'Lit = offered on that screen. All lit = every screen.'));
        layouts.add(infoRow('Make a new layout', 'Tray icon › New Layout...'));
        layouts.add(infoRow('In the layout editor', 'Click: side by side\nCtrl+click: top/bottom\nRight-click: remove\nDrag a line, L joins a line\nTab: next screen\nSave/Cancel: tray icon, Esc cancels'));
        const ids = [settings.connect('changed::layouts-json', showCount)];
        showCount();
        ids.push(appScreensGroup(screens, settings));

        const gnome = group(screens, 'GNOME settings switched off while Nero Tiling runs',
            'They come back as they were when Nero Tiling is turned off.');
        for (const [id, name] of Object.entries(OVERRIDE_NAMES))
            gnome.add(infoRow(name, 'off', id.replace('/', ' › ')));
        window.add(screens);
        window.connect('close-request', () => ids.forEach(i => settings.disconnect(i)));

        // ---- Help: everything Nero Tiling does, in one list ----
        const help = new Adw.PreferencesPage({title: 'Help', icon_name: 'help-about-symbolic'});
        const mouse = group(help, 'With the mouse');
        mouse.add(infoRow('Drop into the free space or a tile', 'Ctrl + drag'));
        mouse.add(infoRow('Cover several tiles', 'Ctrl + drag, then Alt too'));
        mouse.add(infoRow('Snap into the tile at a screen edge', 'Drag to the edge'));
        mouse.add(infoRow('Snap assistant: any layout, any tile', 'Drag to the top'));
        mouse.add(infoRow('Fill the screen (main screen: the whole top band)', 'Drag to the very top'));
        mouse.add(infoRow('Fill the empty space around a window', 'Super + right-click'));
        mouse.add(infoRow('Resize the windows next to it too', 'Ctrl + resize'));
        mouse.add(infoRow('Put a window in a tile of any layout', 'Right-click the title bar'));
        mouse.add(infoRow('Move an app to another screen', 'Right-click it on the taskbar'));
        const kb = group(help, 'With the keyboard', 'Change these on the Menus and keys page.');
        for (const [what, key] of [
            ['Next tile left, right, up, down; past the last tile, the next screen', 'move-window-left'],
            ['Windows on the screen under the pointer back into its layout', 'retile-monitor']]) {
            const row = infoRow(what, '');
            const set = () => row._how.set_label(key === 'move-window-left'
                ? ['left', 'right', 'up', 'down'].map(d => accelLabel(settings.get_strv(`move-window-${d}`)[0])).join('  ')
                : accelLabel(settings.get_strv(key)[0]));
            set();
            ids.push(settings.connect('changed', set));
            kb.add(row);
        }
        window.add(help);
    }
}
