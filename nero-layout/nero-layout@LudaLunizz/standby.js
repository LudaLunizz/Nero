// Window standby (issue #189, the `standby` setting, off by default).
//
// A window in standby shows a dimmed still picture of itself, and its real
// picture (the app's surfaces) is hidden. Mutter sends a Wayland app its "draw
// the next frame" callbacks only for surfaces that are on screen, so the app
// stops drawing that window; the app itself keeps running (sound, network). An
// X11 (Xwayland) app draws without those callbacks, so it gets no Standby item.
// The window stays in the overview, Alt+Tab and the dock, as the still picture.
//
// Wake: on focus (the `standby-wake` setting 'focus', the default) or only with
// Wake in the window menu ('manual'). The real picture comes back at once; the
// app draws again on its next frame.
import Clutter from 'gi://Clutter';
import Meta from 'gi://Meta';
import St from 'gi://St';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import * as PopupMenu from 'resource:///org/gnome/shell/ui/popupMenu.js';
import {makeLog, Registry} from './helpers.js';

const log = makeLog('nero-layout');
const DIM = -0.35; // brightness of the still picture (-1 black .. 0 as is)

// Only normal Wayland windows with a picture on screen.
export const canSleep = w => w.get_client_type() === Meta.WindowClientType.WAYLAND &&
    w.get_window_type() === Meta.WindowType.NORMAL && !!w.get_compositor_private();

export class Standby {
    constructor(settings) {
        this._settings = settings;
        this._asleep = new Map(); // MetaWindow -> {still, hidden, badge}
        this._reg = new Registry();
        this._reg.connect(global.display, 'notify::focus-window', () => {
            const w = global.display.get_focus_window();
            if (w && this._asleep.has(w) && this._settings.get_string('standby-wake') === 'focus')
                this.wake(w);
        });
        this._reg.connect(this._settings, 'changed::standby-wake', () => {
            for (const s of this._asleep.values())
                s.badge.text = this._badgeText();
        });
        this._hookWindowMenu();
    }

    destroy() {
        this._unhookWindowMenu();
        for (const w of [...this._asleep.keys()])
            this.wake(w);
        this._reg.destroy();
        this._reg = null;
    }

    isAsleep(w) {
        return this._asleep.has(w);
    }

    sleep(w) {
        if (this._asleep.has(w))
            return;
        if (!canSleep(w))
            throw new Error('standby works on normal Wayland windows only');
        const actor = w.get_compositor_private();
        // throws (or gives null) when there is no picture yet: then no standby
        const content = actor.paint_to_content(null);
        if (!content)
            throw new Error('the window has no picture to show');
        // covers the whole actor (paint_to_content paints exactly that area) and
        // follows it when the window is moved or resized while asleep
        const still = new Clutter.Actor({content, reactive: true});
        still.add_constraint(new Clutter.BindConstraint({source: actor, coordinate: Clutter.BindCoordinate.SIZE}));
        const dim = new Clutter.BrightnessContrastEffect();
        dim.set_brightness(DIM);
        still.add_effect(dim);
        const badge = new St.Label({
            text: this._badgeText(),
            style: 'background-color: rgba(0,0,0,0.75); color: white; border-radius: 8px; padding: 6px 12px; font-weight: bold;',
        });
        badge.add_constraint(new Clutter.AlignConstraint({source: still, align_axis: Clutter.AlignAxis.BOTH, factor: 0.5}));
        still.add_child(badge);
        // a click on the still picture lands here, not in the app. Wake directly: a
        // window that already has the focus gets no focus change.
        still.connect('button-press-event', () => {
            if (this._settings.get_string('standby-wake') === 'focus')
                this.wake(w);
            Main.activateWindow(w);
            return Clutter.EVENT_STOP;
        });
        const hidden = actor.get_children().filter(c => c.visible);
        for (const c of hidden)
            c.hide();
        actor.add_child(still);
        const s = {still, hidden, badge};
        this._asleep.set(w, s);
        this._reg.connect(w, 'unmanaging', () => this.wake(w));
        log(`standby: ${w.get_title()}`);
    }

    wake(w) {
        const s = this._asleep.get(w);
        if (!s)
            return;
        this._asleep.delete(w);
        this._reg?.disconnectObject(w);
        for (const c of s.hidden)
            c.show();
        s.still.destroy();
        log(`awake: ${w.get_title()}`);
    }

    _badgeText() {
        return this._settings.get_string('standby-wake') === 'focus' ? 'Standby: click to wake'
            : 'Standby: wake it in the window menu (Alt+Space)';
    }

    // The window menu (title bar right-click, Alt+Space) gets Standby or Wake at the
    // bottom. Wrapped like nero-tiling's hook, so the two stack in any order.
    _hookWindowMenu() {
        const mm = Main.wm._windowMenuManager;
        if (!mm)
            return;
        const old = mm.showWindowMenuForWindow;
        const hook = {on: true};
        const ours = (w, type, rect) => {
            old.call(mm, w, type, rect);
            const menu = mm._manager?.activeMenu;
            // still called after destroy when another extension wrapped us later
            if (!hook.on || !menu || !canSleep(w))
                return;
            menu.addMenuItem(new PopupMenu.PopupSeparatorMenuItem());
            if (this.isAsleep(w))
                menu.addAction('Wake from standby', () => this.wake(w));
            else
                menu.addAction('Standby', () => {
                    try {
                        this.sleep(w);
                    } catch (e) {
                        log(`no standby for ${w.get_title()}: ${e.message}`);
                    }
                });
        };
        this._menuHook = {mm, old, ours, hook, own: Object.hasOwn(mm, 'showWindowMenuForWindow')};
        mm.showWindowMenuForWindow = ours;
    }

    _unhookWindowMenu() {
        const h = this._menuHook;
        if (!h)
            return;
        h.hook.on = false;
        // only take ours off when it is on top; a wrapper above us keeps calling through
        if (h.mm.showWindowMenuForWindow === h.ours) {
            if (h.own)
                h.mm.showWindowMenuForWindow = h.old;
            else
                delete h.mm.showWindowMenuForWindow;
        }
        this._menuHook = null;
    }
}
