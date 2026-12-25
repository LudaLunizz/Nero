// Shared by the shell part and the settings window: running nero-notes and
// systemctl, and the settings file the notes read. Gio/GLib only.
import Gio from 'gi://Gio';
import GLib from 'gi://GLib';

export const SERVICE = 'nero-notes.service';

// GNOME Shell's PATH often lacks ~/.local/bin, where install.sh puts it.
export function notesBin() {
    return GLib.find_program_in_path('nero-notes') ??
        GLib.build_filenamev([GLib.get_home_dir(), '.local', 'bin', 'nero-notes']);
}

// Run argv, resolve {ok, out}: ok = exit 0, out = stdout + stderr trimmed.
export function run(argv) {
    return new Promise(resolve => {
        let proc;
        try {
            proc = Gio.Subprocess.new(argv,
                Gio.SubprocessFlags.STDOUT_PIPE | Gio.SubprocessFlags.STDERR_MERGE);
        } catch (e) {
            resolve({ok: false, out: e.message});
            return;
        }
        proc.communicate_utf8_async(null, null, (p, res) => {
            try {
                const [, out] = p.communicate_utf8_finish(res);
                resolve({ok: p.get_successful(), out: (out ?? '').trim()});
            } catch (e) {
                resolve({ok: false, out: e.message});
            }
        });
    });
}

export const notes = (...args) => run([notesBin(), ...args]);
export const systemctl = (...args) => run(['systemctl', '--user', ...args]);

// What the eye shows: how many notes are open, and whether the service runs.
export async function state() {
    const [st, active] = await Promise.all([notes('status'), systemctl('is-active', SERVICE)]);
    const open = st.ok ? parseInt(st.out, 10) : NaN;
    return {open: Number.isFinite(open) ? open : 0, running: active.out === 'active', installed: st.ok};
}

// ~/.config/nero-notes/settings.json, which every open note follows (and changes
// on Alt + wheel).
export const settingsPath = () =>
    GLib.build_filenamev([GLib.get_user_config_dir(), 'nero-notes', 'settings.json']);

// The opacity and the board keys from the gsettings; keys only set by hand in the
// file (date_headers) are kept.
export function writeSettings(s) {
    let text = '', json = null;
    try {
        text = new TextDecoder().decode(GLib.file_get_contents(settingsPath())[1]).trim();
        json = JSON.parse(text);
    } catch {}
    if (typeof json !== 'object' || json === null || Array.isArray(json)) {
        json = {};
        // a typo made by hand: kept as settings.json.bad, with the keys only set there
        if (text) {
            console.warn('nero-notes: settings.json is not valid; kept as settings.json.bad');
            GLib.rename(settingsPath(), `${settingsPath()}.bad`);
        }
    }
    Object.assign(json, {
        opacity: s.get_double('opacity'),
        board: s.get_boolean('board'),
        board_monitor: s.get_string('board-monitor'),
        board_workspace: s.get_uint('board-workspace'),
    });
    GLib.mkdir_with_parents(GLib.path_get_dirname(settingsPath()), 0o700);
    GLib.file_set_contents(settingsPath(), JSON.stringify(json) + '\n');
}

// The opacity in the file, or null when it cannot be read.
export function readOpacity() {
    try {
        const o = JSON.parse(new TextDecoder().decode(GLib.file_get_contents(settingsPath())[1])).opacity;
        return typeof o === 'number' ? o : null;
    } catch {
        return null;
    }
}
