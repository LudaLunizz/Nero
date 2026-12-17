// Nero Notes' run.js: commands, failures and the settings file the notes read.
// Run with XDG_CONFIG_HOME pointing at an empty temp folder (run.sh does).
import GLib from 'gi://GLib';
import System from 'system';
import {readOpacity, run, writeSettings} from '../nero-notes/nero-notes@LudaLunizz/run.js';

const loop = new GLib.MainLoop(null, /* is_running = */ false);
const assert = (c, m) => { if (!c) { printerr(`FAIL: ${m}`); System.exit(1); } };
(async () => {
    let r = await run(['sh', '-c', 'echo 3; echo oops >&2']);
    assert(r.ok && r.out === '3\noops', `stdout+stderr: ${JSON.stringify(r)}`);
    r = await run(['sh', '-c', 'exit 4']);
    assert(!r.ok, 'a failing command is not ok');
    r = await run(['/nonexistent/nero-notes', 'status']);
    assert(!r.ok && r.out.length > 0, 'a missing program is not ok and says why');
    // a stand-in for the gsettings object
    const keys = {opacity: 0.55, board: true, 'board-monitor': 'DP-3', 'board-workspace': 4};
    const get = k => keys[k];
    writeSettings({get_double: get, get_boolean: get, get_string: get, get_uint: get});
    const path = GLib.build_filenamev([GLib.get_user_config_dir(), 'nero-notes', 'settings.json']);
    const [, bytes] = GLib.file_get_contents(path);
    const json = JSON.parse(new TextDecoder().decode(bytes));
    assert(json.opacity === 0.55, 'opacity written');
    assert(json.board === true && json.board_monitor === 'DP-3' && json.board_workspace === 4, 'board keys written');
    assert(readOpacity() === 0.55, 'opacity read back');
    // as a note writes it on Alt + wheel; a half-written file reads as nothing
    GLib.file_set_contents(path, '{"opacity":0.35}\n');
    assert(readOpacity() === 0.35, 'opacity written by a note');
    GLib.file_set_contents(path, '{ half');
    assert(readOpacity() === null, 'a broken file is no opacity');
    print('test-notes-run ok');
    loop.quit();
})().catch(e => { printerr(e); System.exit(1); });
loop.run();
