// Nero Layout: remembers where every app window is and puts the windows back after
// the next login.
//
// Saved per window: app (desktop file id), title, monitor (connector name), position
// and size as a share of that monitor's work area, workspace, maximized (not full screen: that would hide the taskbar),
// minimized, always on top; the list is in stacking order. After a login, each new
// window of a saved app takes the saved window of that app with the closest title and
// is put on its spot and back in its saved stacking order; apps that
// have no window and are not running are started once. What is inside a window (tabs,
// files) is the app's own business: many apps reopen it themselves.
//
// All decisions and all state are Rust (Nero's core/src/layout_model.rs), run as
// WebAssembly through nero.js. This file reads GNOME's windows, files and apps for
// the core, and carries out what it gets back. The core's model is kept here
// between calls without being read.
import GLib from 'gi://GLib';
import Gio from 'gi://Gio';
import GioUnix from 'gi://GioUnix';
import Meta from 'gi://Meta';
import Shell from 'gi://Shell';
import * as Main from 'resource:///org/gnome/shell/ui/main.js';
import {Extension} from 'resource:///org/gnome/shell/extensions/extension.js';
import {ExtensionState} from 'resource:///org/gnome/shell/misc/extensionUtils.js';
import {call, plainRect} from './nero.js';
import {makeLog, connectorOf, Registry} from './helpers.js';
import {Standby} from './standby.js';

// nero-workspaces sets up the fixed workspaces the saved workspace numbers refer to.
const WORKSPACES_UUID = 'nero-workspaces@LudaLunizz';
// How long a login restore waits for nero-workspaces at most, and how long after it
// is active (GNOME applies its workspace settings a moment later).
const WORKSPACES_WAIT_MS = 10000;
const WORKSPACES_SETTLE_MS = 500;
// Set once per GNOME Shell process: a re-enable (after the lock screen, or by hand)
// is not a login and must not restore or start apps again.
const DONE_FLAG = '__neroLayoutLoginDone';
const NO_RECT = {x: 0, y: 0, width: 0, height: 0};

// The window API on the session bus (for the nero-mcp helper and scripts).
// Positions are shares (0..1) of a monitor's work area; ids are Meta window ids.
const API_PATH = '/io/github/LudaLunizz/Nero/Windows';
const API_IFACE = `<node><interface name="io.github.LudaLunizz.Nero.Windows">
  <method name="ListWindows"><arg type="s" direction="out" name="json"/></method>
  <method name="ListMonitors"><arg type="s" direction="out" name="json"/></method>
  <method name="Place"><arg type="t" direction="in" name="id"/><arg type="s" direction="in" name="connector"/>
    <arg type="d" direction="in" name="x"/><arg type="d" direction="in" name="y"/>
    <arg type="d" direction="in" name="width"/><arg type="d" direction="in" name="height"/></method>
  <method name="Act"><arg type="t" direction="in" name="id"/><arg type="s" direction="in" name="action"/></method>
</interface></node>`;

const stateFile = () => Gio.File.new_for_path(GLib.build_filenamev([GLib.get_user_state_dir(), 'nero', 'layout.json']));

const log = makeLog('nero-layout');

// A text file's contents, or null.
function readText(path) {
    try {
        return new TextDecoder().decode(GLib.file_get_contents(path)[1]);
    } catch {
        return null;
    }
}

const isMaximized = w => w.get_maximized ? w.get_maximized() === Meta.MaximizeFlags.BOTH
    : w.maximizedHorizontally && w.maximizedVertically;
const anyMaximized = w => w.get_maximized ? w.get_maximized() !== 0
    : w.maximizedHorizontally || w.maximizedVertically;
const maximize = w => w.get_maximized ? w.maximize(Meta.MaximizeFlags.BOTH) : w.maximize();
const unmaximize = w => w.get_maximized ? w.unmaximize(Meta.MaximizeFlags.BOTH) : w.unmaximize();

// One step from the core (layout_model.rs Action) carried out on w.
function doStep(w, a) {
    switch (a.do) {
    case 'stick': w.stick(); break;
    case 'workspace': w.change_workspace_by_index(a.index, /* append = */ false); break;
    case 'unfullscreen': w.unmake_fullscreen(); break;
    case 'unmaximize': unmaximize(w); break;
    case 'toMonitor': w.move_to_monitor(a.monitor); break;
    case 'moveResize': w.move_resize_frame(/* user_op = */ false, a.rect.x, a.rect.y, a.rect.width, a.rect.height); break;
    case 'maximize': maximize(w); break;
    case 'above': w.make_above(); break;
    case 'minimize': w.minimize(); break;
    case 'unminimize': w.unminimize(); break;
    default: log(`unknown action ${a.do}`);
    }
}

// A stable id per window for the core (kept on the window object).
let nextId = 1;
const idOf = w => (w._neroLayoutId ??= nextId++);
const windowById = id => global.display.list_all_windows().find(w => w._neroLayoutId === id) ?? null;
// shown, and not being closed (its actor stays during the close animation)
const live = w => !!w.get_compositor_private() && !w._neroLayoutGone;

// The desktop file id of a window's app (null for apps without a desktop file).
function appIdOf(w) {
    const app = Shell.WindowTracker.get_default().get_window_app(w);
    return app && !app.is_window_backed() ? app.get_id() : null;
}

// A window as the core's snapshot and claim rules want it.
function snapWin(w) {
    const monitor = w.get_monitor();
    return {
        app: appIdOf(w),
        normal: w.get_window_type() === Meta.WindowType.NORMAL,
        skipTaskbar: w.is_skip_taskbar(),
        transient: !!w.get_transient_for(),
        title: w.get_title() ?? '',
        monitor,
        connector: monitor >= 0 ? connectorOf(monitor) : null,
        frame: plainRect(w.get_frame_rect()),
        workArea: monitor >= 0 ? plainRect(w.get_work_area_for_monitor(monitor)) : NO_RECT,
        onAll: w.is_on_all_workspaces(),
        workspace: w.get_workspace()?.index() ?? null,
        maximized: isMaximized(w),
        fullscreen: w.is_fullscreen(),
        minimized: w.minimized,
        above: w.is_above(),
    };
}

// The session's autostart entries (desktop files in the autostart folders); the
// core decides what they mean.
function autostartEntries() {
    const out = [];
    const dirs = [GLib.get_user_config_dir(), ...GLib.get_system_config_dirs()].map(d => GLib.build_filenamev([d, 'autostart']));
    for (const dir of dirs) {
        let en;
        try {
            en = Gio.File.new_for_path(dir).enumerate_children('standard::name', Gio.FileQueryInfoFlags.NONE, null);
        } catch {
            continue;
        }
        for (let info; (info = en.next_file(null));) {
            const name = info.get_name();
            if (!name.endsWith('.desktop'))
                continue;
            try {
                const kf = new GLib.KeyFile();
                kf.load_from_file(GLib.build_filenamev([dir, name]), GLib.KeyFileFlags.NONE);
                const get = k => {
                    try {
                        return kf.get_string('Desktop Entry', k);
                    } catch {
                        return null;
                    }
                };
                let exec = null;
                try {
                    exec = GLib.shell_parse_argv(get('Exec') ?? '')[1]?.[0] ?? null;
                } catch { // lint-allow(empty-catch): no or unparsable Exec line leaves exec null
                }
                // not for this desktop (OnlyShowIn, NotShowIn), or its program is not there
                const here = GioUnix.DesktopAppInfo.new_from_keyfile(kf)?.get_show_in(null) ?? false;
                out.push({name, hidden: get('Hidden') === 'true', enabled: here && get('X-GNOME-Autostart-enabled') !== 'false', exec});
            } catch (e) {
                log(`autostart entry ${name} skipped: ${e.message}`);
            }
        }
    }
    return out;
}

// A restore cut off by a screen lock or a "rebase" (see _pause), else null.
let paused = null;

// Takes it; null too when Nero Layout was switched off by hand since.
function takePaused() {
    const p = paused;
    paused = null;
    return p && (p.locked || GLib.get_monotonic_time() - p.at < 5_000_000) ? p : null;
}

export default class NeroLayout extends Extension {
    enable() {
        this._settings = this.getSettings();
        this._reg = new Registry(); // everything below that lives as long as the extension
        this._restoreReg = null; // the window-created hook of a running restore
        this._wait = null; // a Registry while waiting for nero-workspaces
        this._watched = new WeakSet(); // windows with an 'unmanaging' handler (_watchGone)
        this._unplaced = new Set(); // windows opened in this restore that found no place
        this._held = new WeakSet(); // windows the user dragged during this restore
        this._login = false; // the login restore still has to start
        this._timers = null; // when the running restore starts the missing apps and ends (monotonic, us)
        // GNOME Shell does not call disable() when enable() throws: undo it here,
        // or the save timer and the settings handlers would stay connected.
        try {
            this._enable();
        } catch (e) {
            try {
                this.disable();
            } catch (e2) {
                logError(e2, '[nero-layout] undo after a failed enable');
            }
            throw e;
        }
    }

    _enable() {
        const file = this._loadText();
        const start = call('lyStart', file);
        this._model = start.model; // the core's state (core/src/layout_model.rs Model), opaque here

        this._reg.connect(this._settings, 'changed::save-now', () => {
            if (!this._settings.get_boolean('save-now'))
                return;
            this._settings.set_boolean('save-now', false);
            this._save(true);
        });
        this._reg.connect(this._settings, 'changed::restore-now', () => {
            if (!this._settings.get_boolean('restore-now'))
                return;
            this._settings.set_boolean('restore-now', false);
            this._startRestore(this._loadText(), true);
        });
        this._reg.connect(this._settings, 'changed::save-interval', () => this._startSaveTimer());
        this._reg.connect(this._settings, 'changed::standby', () => this._syncStandby());
        this._syncStandby();
        this._startSaveTimer();

        const atLogin = call('lyAtLogin', !!globalThis[DONE_FLAG], !!Main.layoutManager._startingUp,
            readText('/proc/self/stat'), readText('/proc/uptime'));
        globalThis[DONE_FLAG] = true;
        const resume = takePaused();
        if (atLogin && start.hasSaved) {
            // keep the layout of the last session apart, in case the new one is not wanted
            try {
                stateFile().copy(stateFile().get_parent().get_child('layout.prev.json'), Gio.FileCopyFlags.OVERWRITE, null, null);
            } catch (e) {
                log(`no copy of the last layout: ${e.message}`);
            }
            this._loginRestore(file);
        } else if (resume) {
            if (resume.model) {
                this._model = resume.model;
                this._runRestore(resume.run, resume.launchMs, resume.endMs);
            } else {
                this._loginRestore(file);
            }
        }
        this._api = Gio.DBusExportedObject.wrapJSObject(API_IFACE, new WindowApi(() => this._monitors(), () => this._standby));
        this._api.export(Gio.DBus.session, API_PATH);
    }

    disable() {
        this._api?.unexport();
        this._api = null;
        // first: a window left in standby would keep its real picture hidden
        this._standby?.destroy();
        this._standby = null;
        this._pause();
        // the rest runs also when the core call throws (a broken wasm): no timer or
        // handler may outlive the extension
        try {
            this._endRestore(null);
        } catch (e) {
            logError(e, '[nero-layout] ending the restore');
        }
        this._stopWaiting();
        this._restoreReg?.destroy();
        this._restoreReg = null;
        this._reg?.destroy();
        this._reg = null;
        this._saveTimer = 0;
        this._model = null;
        this._settings = null;
    }

    // The restore at login, once the workspaces are there.
    _loginRestore(file) {
        this._login = true;
        this._whenWorkspacesReady(() => {
            this._login = false;
            this._startRestore(file, /* manual = */ false);
        });
    }

    // GNOME switches this extension off at a screen lock (and off and on at once to
    // "rebase" it): a restore that still runs goes on when it is enabled again.
    _pause() {
        const now = GLib.get_monotonic_time();
        const left = t => Math.max(0, Math.round((t - now) / 1000));
        const what = this._login ? {}
            : this._timers && {model: this._model, run: this._timers.run, launchMs: left(this._timers.launch), endMs: left(this._timers.end)};
        if (what)
            paused = {...what, at: now, locked: Main.sessionMode.currentMode !== 'user'};
    }

    // Window standby only while the setting is on; turning it off wakes every window.
    _syncStandby() {
        const on = this._settings.get_boolean('standby');
        if (on && !this._standby) {
            this._standby = new Standby(this._settings);
        } else if (!on && this._standby) {
            this._standby.destroy();
            this._standby = null;
        }
    }

    _later(ms, fn) {
        this._reg?.timeout(ms, fn); // nothing once disabled
    }

    // At login the saved workspace numbers only fit once nero-workspaces has fixed the
    // number of workspaces; restoring before that would pile windows on the last one.
    // Waits for it when it is enabled (at most 10 s), else runs fn at once.
    _whenWorkspacesReady(fn) {
        const em = Main.extensionManager;
        const pending = () => {
            if (global.settings.get_boolean('disable-user-extensions') ||
                !global.settings.get_strv('enabled-extensions').includes(WORKSPACES_UUID))
                return false;
            const state = em.lookup(WORKSPACES_UUID)?.state;
            return state === undefined || state === ExtensionState.INITIALIZED || state === ExtensionState.ACTIVATING;
        };
        if (!pending()) {
            fn();
            return;
        }
        const go = why => {
            this._stopWaiting();
            log(why);
            this._later(WORKSPACES_SETTLE_MS, fn);
        };
        const wait = this._wait = new Registry();
        wait.connect(em, 'extension-state-changed', (_m, ext) => {
            if (ext.uuid === WORKSPACES_UUID && !pending())
                go('nero-workspaces is ready: restoring');
        });
        wait.timeout(WORKSPACES_WAIT_MS, () => go('nero-workspaces did not come up in time: restoring anyway'));
    }

    _stopWaiting() {
        this._wait?.destroy();
        this._wait = null;
    }

    // ---- saving ----

    _startSaveTimer() {
        this._reg.remove(this._saveTimer);
        this._saveTimer = this._reg.timeoutSeconds(this._settings.get_uint('save-interval'), () => {
            this._save(false);
            return GLib.SOURCE_CONTINUE;
        }, GLib.PRIORITY_LOW);
    }

    _snapOpts() {
        return {
            skip: this._settings.get_strv('skip-apps'),
            onlyOnPrimary: Meta.prefs_get_workspaces_only_on_primary(),
            primary: Main.layoutManager.primaryIndex,
        };
    }

    // force: write now, also during a restore and also when windows were closed.
    _save(force) {
        let out;
        try {
            const wins = global.display.sort_windows_by_stacking(global.display.list_all_windows()); // bottom first
            out = call('lySave', this._model, wins.map(snapWin), this._snapOpts(), force, new Date().toISOString(), wins.map(idOf));
        } catch (e) {
            log(`snapshot failed: ${e.message}`);
            return;
        }
        if (out.write === null) {
            this._model = out.model;
            return;
        }
        try {
            const file = stateFile();
            GLib.mkdir_with_parents(file.get_parent().get_path(), 0o700);
            file.replace_contents(new TextEncoder().encode(out.write), null, false,
                Gio.FileCreateFlags.PRIVATE | Gio.FileCreateFlags.REPLACE_DESTINATION, null);
            this._model = out.model; // only once it is on disk
        } catch (e) {
            log(`save failed: ${e.message}`);
        }
    }

    // Nero Workspaces wrote which workspace each monitor shows: the layout with it.
    // Not before the login restore: only a few windows are open then.
    saveLayout() {
        if (this._model && !this._login)
            this._save(/* force = */ false);
    }

    _loadText() {
        return readText(stateFile().get_path());
    }

    // ---- restoring ----

    // manual: restore-now in a running session (windows already open are placed again).
    _startRestore(file, manual) {
        this._restoreReg?.destroy();
        this._restoreReg = null;
        const start = call('lyRestoreStart', this._model, file, this._settings.get_strv('skip-apps'), manual);
        this._model = start.model;
        if (start.run === null)
            return;
        log(`restoring ${start.count} windows (saved ${start.savedAt})`);
        this._runRestore(start.run, this._settings.get_uint('launch-delay') * 1000, this._settings.get_uint('restore-seconds') * 1000);
    }

    // The restore `run` of the model: the windows there are and those that open, the apps
    // still missing after launchMs, the end after endMs.
    _runRestore(run, launchMs, endMs) {
        const now = GLib.get_monotonic_time();
        this._timers = {run, launch: now + launchMs * 1000, end: now + endMs * 1000};
        this._unplaced.clear();
        this._held = new WeakSet();
        for (const w of global.display.sort_windows_by_stacking(global.display.list_all_windows()))
            this._claim(w);
        const hooks = this._restoreReg = new Registry();
        // The user decides where a window in the hand goes. A browser tab torn off is
        // such a new window: it was pulled to a saved spot in the middle of the drag.
        hooks.connect(global.display, 'grab-op-begin', (_d, w) => w && this._held.add(w));
        hooks.connect(global.display, 'window-created', (_d, w) => {
            const actor = w.get_compositor_private();
            if (!actor)
                return;
            const id = hooks.connect(actor, 'first-frame', () => {
                hooks.disconnectObject(actor);
                this._watchGone(w);
                // after keep-onscreen's fit, and once the title has settled
                this._later(400, () => this._claim(w));
            });
            // closed before it ever drew: drop the hooks now, not at restore end
            // (that would hold the dead actor and disconnect from a disposed object)
            hooks.connect(actor, 'destroy', () => hooks.disconnectObject(actor));
        });
        if (this._settings.get_boolean('launch-apps'))
            this._later(launchMs, () => this._launchMissing(run));
        this._later(endMs, () => this._endRestore(run));
    }

    // Marks w as gone when it starts closing, so a timeout that still holds it
    // does not move a window that is being unmanaged. Once per window.
    _watchGone(w) {
        if (!this._reg || this._watched.has(w))
            return;
        this._watched.add(w);
        const id = this._reg.connect(w, 'unmanaging', () => {
            w._neroLayoutGone = true;
            this._reg?.disconnect(w, id);
            this._unplaced.delete(w);
            // a splash gives its place back: for the main window, open already
            if (this._restoreReg && this._unplaced.size)
                this._later(100, () => [...this._unplaced].forEach(x => this._claim(x)));
        });
    }

    // run: only if that restore is still the current one; null: whatever runs.
    _endRestore(run) {
        if (!this._model)
            return;
        const out = call('lyRestoreEnd', this._model, run);
        this._model = out.model;
        if (out.ended) {
            this._timers = null;
            this._unplaced.clear();
            // also the windows that have not drawn their first frame yet: nothing to wait for any more
            this._restoreReg?.destroy();
            this._restoreReg = null;
        }
    }

    _claim(w) {
        if (!this._model || this._held.has(w))
            return;
        let out;
        try {
            // every window now: a closed splash frees its place, an exact title keeps its own
            const all = global.display.list_all_windows().map(x => ({id: idOf(x), ...snapWin(x), live: live(x)}));
            out = call('lyClaim', this._model, {id: idOf(w), ...snapWin(w), live: live(w)}, all);
        } catch (e) {
            log(`match failed: ${e.message}`);
            return;
        }
        this._model = out.model;
        if (out.run === null) {
            // no place free (yet), see _watchGone
            if (this._restoreReg && this._watched.has(w))
                this._unplaced.add(w);
            return;
        }
        this._unplaced.delete(w);
        const id = idOf(w);
        this._place(w, null);
        this._restack(id);
        // slow clients (XWayland, Electron) may still resize or raise themselves: once more
        // (the core does nothing if a newer restore has started meanwhile)
        const run = out.run;
        this._watchGone(w);
        this._later(1200, () => {
            if (this._held.has(w))
                return;
            this._place(w, run);
            this._restack(id);
        });
    }

    // The saved file is in stacking order (bottom first), but windows open in
    // whatever order their apps start and each new one lands on top. The core says
    // which windows to raise, bottom first.
    _restack(id) {
        if (!this._model)
            return;
        const wins = global.display.list_all_windows().filter(w => w._neroLayoutId !== undefined)
            .map(w => ({id: w._neroLayoutId, monitor: w.get_monitor(), live: live(w), minimized: w.minimized}));
        let order;
        try {
            order = call('lyRestack', this._model, wins, id);
        } catch (e) {
            log(`restack failed: ${e.message}`);
            return;
        }
        for (const i of order)
            windowById(i)?.raise();
    }

    _monitors() {
        const ws = global.workspace_manager.get_active_workspace();
        return Array.from({length: global.display.get_n_monitors()}, (_, i) => ({
            connector: connectorOf(i),
            workArea: plainRect(ws.get_work_area_for_monitor(i)),
        }));
    }

    _place(w, run) {
        if (!this._model)
            return;
        const facts = {
            window: {
                id: idOf(w),
                live: live(w),
                onAll: w.is_on_all_workspaces(),
                workspace: w.get_workspace()?.index() ?? null,
                monitor: w.get_monitor(),
                frame: plainRect(w.get_frame_rect()),
                maximized: isMaximized(w),
                anyMaximized: anyMaximized(w),
                fullscreen: w.is_fullscreen(),
                minimized: w.minimized,
                above: w.is_above(),
            },
            nWorkspaces: global.workspace_manager.get_n_workspaces(),
            monitors: this._monitors(),
        };
        try {
            for (const a of call('lyPlace', this._model, facts, run))
                doStep(w, a);
        } catch (err) {
            log(`placing ${w.get_title()} failed: ${err.message}`);
        }
    }

    // Start each saved app that still has no window and is not running, once.
    _launchMissing(run) {
        if (!this._model)
            return;
        const appSys = Shell.AppSystem.get_default();
        const apps = [];
        for (const id of call('lyMissingApps', this._model)) {
            const app = appSys.lookup_app(id);
            if (app)
                apps.push({id, stopped: app.get_state() === Shell.AppState.STOPPED, executable: app.get_app_info()?.get_executable() ?? null});
        }
        const plan = call('lyLaunchPlan', this._model, run, apps, autostartEntries());
        for (const id of plan.autostart)
            log(`not starting ${id}: the session autostarts it`);
        for (const id of plan.start) {
            try {
                appSys.lookup_app(id).open_new_window(-1);
                log(`started ${id}`);
            } catch (e) {
                log(`could not start ${id}: ${e.message}`);
            }
        }
    }
}

// The D-Bus window API. Every check and decision is the core's (core/src/api.rs);
// a refused request throws, which the caller gets as a D-Bus error.
class WindowApi {
    constructor(monitors, standby) {
        this._monitors = monitors;
        this._standby = standby; // the Standby, or null while the setting is off
    }

    _window(id) {
        const w = global.display.list_all_windows().find(x => x.get_id() === Number(id));
        if (!w || !w.get_compositor_private())
            throw new Error(`no window ${id}`);
        return w;
    }

    ListWindows() {
        const focus = global.display.get_focus_window();
        const wins = global.display.sort_windows_by_stacking(global.display.list_all_windows()).map(w => ({
            id: w.get_id(),
            title: w.get_title() ?? '',
            app: appIdOf(w),
            normal: w.get_window_type() === Meta.WindowType.NORMAL,
            skipTaskbar: w.is_skip_taskbar(),
            transient: !!w.get_transient_for(),
            monitor: w.get_monitor(),
            frame: plainRect(w.get_frame_rect()),
            workspace: w.is_on_all_workspaces() ? null : w.get_workspace()?.index() ?? null,
            maximized: isMaximized(w),
            fullscreen: w.is_fullscreen(),
            minimized: w.minimized,
            focused: w === focus,
        }));
        return JSON.stringify(call('apiList', wins, this._monitors()));
    }

    ListMonitors() {
        return JSON.stringify(call('apiMonitors', this._monitors(), Main.layoutManager.primaryIndex));
    }

    Place(id, connector, x, y, width, height) {
        const w = this._window(id);
        const facts = {
            normal: w.get_window_type() === Meta.WindowType.NORMAL,
            monitor: w.get_monitor(),
            maximized: isMaximized(w),
            anyMaximized: anyMaximized(w),
            fullscreen: w.is_fullscreen(),
            minimized: w.minimized,
        };
        for (const a of call('apiPlace', facts, {connector, x, y, width, height}, this._monitors()))
            doStep(w, a);
    }

    Act(id, action) {
        const what = call('apiAct', action); // throws on an unknown action
        const w = this._window(id);
        switch (what) {
        case 'focus': Main.activateWindow(w); break;
        case 'maximize': maximize(w); break;
        case 'unmaximize': unmaximize(w); break;
        case 'minimize': w.minimize(); break;
        case 'close': w.delete(global.get_current_time()); break; // asks the app; unsaved work prompts as usual
        case 'standby':
        case 'wake': {
            const sb = this._standby();
            if (!sb)
                throw new Error('window standby is off (nero-layout setting "standby")');
            if (what === 'standby')
                sb.sleep(w);
            else
                sb.wake(w);
            break;
        }
        }
    }
}
