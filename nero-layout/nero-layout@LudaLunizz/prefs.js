// Nero Layout settings: open it from the Extensions app (Settings), or
//   gnome-extensions prefs nero-layout@LudaLunizz
//
// Only window standby is here; the layout keys are gsettings only (see the schema).
import Adw from 'gi://Adw';
import Gio from 'gi://Gio';
import GObject from 'gi://GObject';
import Gtk from 'gi://Gtk';
import {ExtensionPreferences} from 'resource:///org/gnome/Shell/Extensions/js/extensions/prefs.js';

const WAKE = ['focus', 'manual'];

export default class NeroLayoutPrefs extends ExtensionPreferences {
    fillPreferencesWindow(window) {
        const settings = this.getSettings();
        const page = new Adw.PreferencesPage();
        const group = new Adw.PreferencesGroup({
            title: 'Window standby',
            description: 'Standby in a window menu shows a dimmed still picture of the window, and the app stops drawing it. ' +
                'The app keeps running (sound, downloads). Wayland windows only.',
        });

        const on = new Adw.SwitchRow({title: 'Window standby', subtitle: 'Adds Standby to the window menu'});
        settings.bind('standby', on, 'active', Gio.SettingsBindFlags.DEFAULT);
        group.add(on);

        const wake = new Adw.ComboRow({
            title: 'Wake up',
            model: Gtk.StringList.new(['When the window gets the focus', 'Only with Wake in the window menu']),
        });
        wake.selected = Math.max(0, WAKE.indexOf(settings.get_string('standby-wake')));
        wake.connect('notify::selected', () => settings.set_string('standby-wake', WAKE[wake.selected]));
        on.bind_property('active', wake, 'sensitive', GObject.BindingFlags.SYNC_CREATE);
        group.add(wake);

        page.add(group);
        window.add(page);
    }
}
