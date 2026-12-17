// Nero Notes: an eye in the top bar for the nero-notes sticky notes.
//   click        show every note (hidden ones too) or hide them all
//   right-click  menu: show, hide, new note, start / stop / restart the
//                nero-notes service, settings
// The eye is open while notes are on screen, shut while none are, and dimmed
// while the service is not running.
// Alt + wheel on a note changes every note's opacity; the note asks here whether Alt
// is held (a note without the keyboard is not told), and its change comes back into
// the opacity setting.
import Clutter from 'gi://Clutter';
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';
import GObject from 'gi://GObject';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PanelMenu from 'resource:///org/gnome/shell/ui/panelMenu.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import {SERVICE, notes, readOpacity, settingsPath, state, systemctl, writeSettings} from './run.js';

const BUS_PATH = '/io/github/LudaLunizz/NeroNotes';
const BUS_IFACE = `<node><interface name="io.github.LudaLunizz.NeroNotes">
  <method name="AltOnNote"><arg type="b" direction="out"/></method>
</interface></node>`;

const POLL_SECONDS = 5;

const Eye = GObject.registerClass(
class NeroNotesEye extends PanelMenu.Button {
    _init(ext) {
        // no built-in menu: its click gesture would open it on the left click too
        super._init(0.5, 'Nero Notes', /* dontCreateMenu = */ true);
        this._ext = ext;
        this.add_style_class_name('nero-notes-eye');
        this._icon = new St.Icon({icon_name: 'view-reveal-symbolic', style_class: 'system-status-icon'});
        this.add_child(this._icon);

        this._menu = new PopupMenu.PopupMenu(this, 0.5, St.Side.TOP);
        this._menu.actor.add_style_class_name('panel-menu');
        Main.uiGroup.add_child(this._menu.actor);
        this._menu.actor.hide();
        this._manager = new PopupMenu.PopupMenuManager(this);
        this._manager.addMenu(this._menu);
        this._menu.connect('open-state-changed', (_m, open) => {
            if (open) {
                this.add_style_pseudo_class('active');
            } else {
                this.remove_style_pseudo_class('active');
            }
        });

        const acts = {
            [Clutter.BUTTON_PRIMARY]: () => this._toggle(),
            [Clutter.BUTTON_SECONDARY]: () => {
                // fill it first: PopupMenu.open() refuses an empty menu
                if (!this._menu.isOpen)
                    this._build();
                this._menu.toggle();
            },
        };
        if (Clutter.ClickGesture) {
            // gestures, as GNOME 50 app icons do: the panel's own click gestures win over
            // a plain button-press handler, so the right-click never reached the menu
            for (const [button, act] of Object.entries(acts)) {
                const click = new Clutter.ClickGesture({required_button: Number(button), recognize_on_press: true});
                click.connect('recognize', act);
                this.add_action(click);
            }
        } else {
            // GNOME 46-48 have no ClickGesture
            this.connect('button-press-event', (_a, event) => {
                const act = acts[event.get_button()];
                act?.();
                return act ? Clutter.EVENT_STOP : Clutter.EVENT_PROPAGATE;
            });
        }
        // panel buttons have no tooltip: a label like the dash's app names
        this._tip = new St.Label({text: 'Notes by Nero', style_class: 'dash-label', visible: false});
        Main.uiGroup.add_child(this._tip);
        this.connect('notify::hover', () => this._showTip(this.hover && !this._menu.isOpen));
        this._menu.connect('open-state-changed', () => this._showTip(false));
        this.connect('destroy', () => {
            this._menu.destroy();
            this._tip.destroy();
        });
        this._watchWindows();
        this.refresh();
    }

    // below the eye, or above it when the panel sits at the bottom of the screen
    _showTip(on) {
        if (!on) {
            this._tip.hide();
            return;
        }
        const [x, y] = this.get_transformed_position();
        const [w, h] = this.get_transformed_size();
        const mon = Main.layoutManager.findMonitorForActor(this);
        this._tip.show();
        const tw = this._tip.width, th = this._tip.height;
        const below = !mon || y + h + 6 + th <= mon.y + mon.height;
        const left = mon ? Math.min(Math.max(x + (w - tw) / 2, mon.x), mon.x + mon.width - tw) : x;
        this._tip.set_position(Math.round(left), Math.round(below ? y + h + 6 : y - th - 6));
    }

    _apply(s) {
        this._state = s;
        this.opacity = s.running ? 255 : 120;
    }

    // The eye follows the note windows themselves (notes and board): open only while one
    // is mapped, shut once the last is gone. Not the lock files: a hiding note holds its
    // lock while it fades, a starting one has none yet.
    _watchWindows() {
        const count = () => this._countWindows(null);
        global.window_manager.connectObject(
            'map', count, 'minimize', count, 'unminimize', count,
            // still listed while it goes
            'destroy', (_wm, actor) => this._countWindows(actor), this);
        this._countWindows(null);
    }

    _countWindows(gone) {
        const open = global.get_window_actors().filter(a => a !== gone &&
            a.meta_window?.get_wm_class() === 'nero-notes' && !a.meta_window.minimized).length;
        if (open !== this._open)
            this._busy = false;
        this._open = open;
        this._icon.icon_name = this._open > 0 ? 'view-reveal-symbolic' : 'view-conceal-symbolic';
    }

    async refresh() {
        const s = await state();
        if (this._ext._eye === this)
            this._apply(s);
    }

    async _do(promise, what) {
        const r = await promise;
        if (!r.ok)
            Main.notify('Nero Notes', `${what} failed${r.out ? `: ${r.out}` : ''}`);
        // the notes fade and save for a moment before their lock changes; new ones may
        // wait for the keyring first
        for (const ms of [600, 2000]) {
            GLib.timeout_add(GLib.PRIORITY_DEFAULT, ms, () => {
                this.refresh();
                return GLib.SOURCE_REMOVE;
            });
        }
    }

    _toggle() {
        this._showHide(this._open > 0);
    }

    // The icon is not touched here: it changes when the windows do. One command at a
    // time, so a second click while the notes are still coming does not start them twice;
    // free again once the windows change or the command ends (`show` ends only when its
    // notes do: they keep its output pipe).
    async _showHide(hide) {
        if (this._busy)
            return;
        this._busy = true;
        const cmd = notes(hide ? 'hide' : 'show');
        this._do(cmd, hide ? 'Hiding the notes' : 'Showing the notes');
        const r = await cmd;
        this._busy = false;
        if (!hide && r.ok && /opened 0 note/.test(r.out))
            Main.notify('Nero Notes', 'There are no notes to show');
    }

    _build() {
        const m = this._menu;
        m.removeAll();
        const s = this._state ?? {open: 0, running: false, installed: false};
        if (!s.installed) {
            m.addMenuItem(new PopupMenu.PopupSeparatorMenuItem('nero-notes is not installed'));
        } else {
            m.addMenuItem(new PopupMenu.PopupSeparatorMenuItem(
                `${this._open} note${this._open === 1 ? '' : 's'} open · service ${s.running ? 'running' : 'stopped'}`));
        }
        m.addAction('Show notes', () => this._showHide(false));
        m.addAction('Hide notes', () => this._showHide(true));
        // under the pointer: the notes cannot ask XWayland where it is over the panel
        m.addAction('New note', () => {
            const [x, y] = global.get_pointer();
            this._do(notes('new', '--at', `${x - 40},${y - 20}`), 'A new note');
        });
        m.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        if (s.running) {
            m.addAction('Restart the notes service', () => this._do(systemctl('restart', SERVICE), 'Restart'));
            m.addAction('Stop the notes service', () => this._do(systemctl('stop', SERVICE), 'Stop'));
        } else {
            m.addAction('Start the notes service', () => this._do(systemctl('start', SERVICE), 'Start'));
        }
        m.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
        m.addAction('Settings', () => this._ext.openPreferences());
    }
});

export default class NeroNotesExtension extends Extension {
    enable() {
        this._settings = this.getSettings();
        this._settings.connectObject(
            'changed::show-eye', () => this._showEye(),
            'changed::opacity', () => {
                if (!this._fromFile)
                    this._writeSettings();
            },
            'changed::monitor', () => this._place(),
            // the board follows the file: closes when off, moves to another screen
            'changed::board-monitor', () => this._writeSettings(),
            'changed::board-workspace', () => this._writeSettings(),
            'changed::board', () => {
                this._writeSettings();
                if (this._settings.get_boolean('board'))
                    notes('board').then(() => this._eye?.refresh());
            },
            this);
        this._box = null;
        this._boxId = 0;
        this._writeSettings();
        // Alt + wheel on a note writes the file: keep the setting (and its slider) in step
        this._fileMon = Gio.File.new_for_path(settingsPath()).monitor_file(Gio.FileMonitorFlags.WATCH_MOVES, null);
        this._fileMon.connect('changed', () => this._opacityFromFile());
        this._dbus = Gio.DBusExportedObject.wrapJSObject(BUS_IFACE, this);
        this._dbus.export(Gio.DBus.session, BUS_PATH);
        this._showEye();
        // the timer also places the eye: Dash to Panel may load later or rebuild its panels
        this._poll = GLib.timeout_add_seconds(GLib.PRIORITY_DEFAULT, POLL_SECONDS, () => {
            this._eye?.refresh();
            this._place();
            return GLib.SOURCE_CONTINUE;
        });
    }

    disable() {
        this._dbus.unexport();
        this._dbus = null;
        this._fileMon.cancel();
        this._fileMon = null;
        GLib.source_remove(this._poll);
        this._poll = 0;
        this._forgetBox();
        this._settings.disconnectObject(this);
        this._settings = null;
        this._eye?.destroy();
        this._eye = null;
    }

    _writeSettings() {
        try {
            writeSettings(this._settings);
        } catch (e) {
            console.warn(`nero-notes: cannot write the notes settings: ${e.message}`);
        }
    }

    _opacityFromFile() {
        const o = readOpacity();
        if (o === null || Math.abs(o - this._settings.get_double('opacity')) < 0.001)
            return;
        // not written back: a note may already have written the next step
        this._fromFile = true;
        this._settings.set_double('opacity', o);
        this._fromFile = false;
    }

    // D-Bus, for the notes: Alt held with the pointer on a note window. Nothing is told
    // about the keys anywhere else.
    AltOnNote() {
        const [x, y, mods] = global.get_pointer();
        if (!(mods & Clutter.ModifierType.MOD1_MASK))
            return false;
        return global.get_window_actors().some(a => {
            const w = a.meta_window;
            const r = w.get_frame_rect();
            return w.get_wm_class() === 'nero-notes' && !w.minimized &&
                x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height;
        });
    }

    _showEye() {
        const on = this._settings.get_boolean('show-eye');
        if (on && !this._eye) {
            this._eye = new Eye(this);
            Main.panel.addToStatusArea(this.uuid, this._eye, 0, 'right');
            this._place();
        } else if (!on && this._eye) {
            this._forgetBox();
            this._eye.destroy();
            this._eye = null;
        }
    }

    // With the budsd extension (Nord Buds headphones button): just left of that button,
    // wherever it is. Else plain GNOME: left of the system menu. Else Dash to Panel (one
    // panel per screen, the one in the `monitor` key, else the primary): its center box,
    // as its panel only lays out its own elements; order them clock, center box, system
    // menu in its settings to get clock | eye | mic.
    _place() {
        const eye = this._eye?.container;
        if (!eye) return;
        const buds = Main.extensionManager.lookup('budsd@ludalunizz')?.stateObj?._button?.container;
        let box, before = null;
        if (buds?.get_parent()) {
            box = buds.get_parent();
            before = buds;
        } else {
            const panels = global.dashToPanel?.panels;
            const connector = this._settings.get_string('monitor');
            const idx = connector
                ? global.backend.get_monitor_manager().get_monitor_for_connector(connector) : -1;
            const panel = panels?.find(p => p.monitor?.index === idx) ?? panels?.find(p => p.isPrimary);
            before = panel ? null : Main.panel.statusArea.quickSettings?.container;
            box = panel ? panel._centerBox : before?.get_parent();
        }
        if (!box || (eye.get_parent() === box && (!before || eye.get_next_sibling() === before))) return;
        if (box !== this._box) {
            this._forgetBox();
            this._box = box;
            // Dash to Panel destroys a panel with everything in it: take the eye home
            // first, the timer then moves it into the new panel
            this._boxId = box.connect('destroy', () => {
                this._forgetBox();
                eye.get_parent()?.remove_child(eye);
                Main.panel._rightBox.insert_child_at_index(eye, 0);
            });
        }
        eye.get_parent()?.remove_child(eye);
        if (before) box.insert_child_below(eye, before);
        else box.add_child(eye);
    }

    // lint-allow(duplicate-fn-body): each extension ships alone so it keeps its own copy
    _forgetBox() {
        if (this._boxId) this._box.disconnect(this._boxId);
        this._box = null;
        this._boxId = 0;
    }
}
