// Nero Notes settings: open it from the eye's right-click menu, the Extensions
// app, or   gnome-extensions prefs nero-notes@LudaLunizz
import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import Gtk from 'gi://Gtk';
import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';
import {SERVICE, notes, state, systemctl} from './run.js';

function buttonRow(title, subtitle, buttons) {
    const row = new Adw.ActionRow({title, subtitle});
    for (const [label, action] of buttons) {
        const b = new Gtk.Button({label, valign: Gtk.Align.CENTER});
        b.connect('clicked', action);
        row.add_suffix(b);
    }
    return row;
}

// a text setting saved on Enter or the apply button, not per keystroke: half-typed
// connectors ("DP-") would move the eye or the board on the way
function entryRow(settings, key, title) {
    const row = new Adw.EntryRow({title, show_apply_button: true, text: settings.get_string(key)});
    row.connect('apply', () => settings.set_string(key, row.text.trim()));
    return row;
}

export default class NeroNotesPrefs extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();
        const page = new Adw.PreferencesPage({title: 'Notes', icon_name: 'view-reveal-symbolic'});
        window.add(page);

        const look = new Adw.PreferencesGroup({title: 'Top bar and notes'});
        page.add(look);
        const eye = new Adw.SwitchRow({
            title: 'Show the eye in the top bar',
            subtitle: 'Click: show or hide every note. Right-click: the notes menu.',
        });
        settings.bind('show-eye', eye, 'active', Gio.SettingsBindFlags.DEFAULT);
        look.add(eye);
        look.add(entryRow(settings, 'monitor', 'Screen of the eye (connector, e.g. DP-1; empty = main panel)'));

        const opacity = new Adw.ActionRow({title: 'Note opacity', subtitle: 'How solid the paper is; the text stays solid. Open notes follow at once. Alt + wheel on a note changes it too.'});
        const adj = new Gtk.Adjustment({lower: 0.3, upper: 1.0, step_increment: 0.05, page_increment: 0.1});
        const scale = new Gtk.Scale({adjustment: adj, digits: 2, draw_value: true, hexpand: true, width_request: 240, valign: Gtk.Align.CENTER});
        scale.set_format_value_func((_s, v) => `${Math.round(v * 100)} %`);
        settings.bind('opacity', adj, 'value', Gio.SettingsBindFlags.DEFAULT);
        opacity.add_suffix(scale);
        look.add(opacity);

        const board = new Adw.PreferencesGroup({
            title: 'Board',
            description: 'An endless canvas: paste or drop pictures, links and text on it, zoom with Ctrl + wheel. It stays open when the eye hides the notes; the Board switch in the right-click menu of the eye hides it.',
        });
        page.add(board);
        const boardOn = new Adw.SwitchRow({title: 'Board on'});
        settings.bind('board', boardOn, 'active', Gio.SettingsBindFlags.DEFAULT);
        board.add(boardOn);
        board.add(entryRow(settings, 'board-monitor', 'Screen of the board (connector, e.g. DP-3; empty = main screen)'));
        const boardWs = new Adw.SpinRow({
            title: 'Workspace of the board',
            subtitle: '1 = the first; 0 = the last one',
            adjustment: new Gtk.Adjustment({lower: 0, upper: 36, step_increment: 1}),
        });
        settings.bind('board-workspace', boardWs, 'value', Gio.SettingsBindFlags.DEFAULT);
        board.add(boardWs);

        const shown = new Adw.PreferencesGroup({title: 'Notes'});
        page.add(shown);
        shown.add(buttonRow('Visible', 'Show brings back every note, hidden ones too.', [
            ['Show', () => notes('show').then(refresh)],
            ['Hide', () => notes('hide').then(refresh)],
            ['New note', () => notes('new').then(refresh)],
        ]));

        const svc = new Adw.PreferencesGroup({title: 'Service'});
        page.add(svc);
        const status = new Adw.ActionRow({title: 'nero-notes.service'});
        svc.add(status);
        svc.add(buttonRow('Run', null, [
            ['Start', () => systemctl('start', SERVICE).then(refresh)],
            ['Stop', () => systemctl('stop', SERVICE).then(refresh)],
            ['Restart', () => systemctl('restart', SERVICE).then(refresh)],
        ]));
        const login = new Adw.SwitchRow({title: 'Start at login', subtitle: 'Opens the notes that are not hidden after you log in.'});
        svc.add(login);
        let syncing = false;
        login.connect('notify::active', () => {
            if (!syncing)
                systemctl(login.active ? 'enable' : 'disable', SERVICE).then(refresh);
        });

        async function refresh() {
            const [s, enabled] = await Promise.all([state(), systemctl('is-enabled', SERVICE)]);
            status.subtitle = !s.installed
                ? 'nero-notes is not installed (run nero-notes/install.sh in the Nero folder)'
                : `${s.running ? 'Running' : 'Stopped'} · ${s.open} note${s.open === 1 ? '' : 's'} open`;
            syncing = true;
            login.active = enabled.out === 'enabled';
            syncing = false;
        }
        refresh();
    }
}
