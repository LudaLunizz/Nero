// Nero for KDE Plasma: the KWin script. The logic is in ../code/*.mjs (plain
// JS, tested in node and in Qt's V4 by kde/tests/run.sh); this file hands
// KWin's objects to it and holds the shortcuts.
import QtQuick
import QtQuick.Window as QuickWindow
import org.kde.kwin
import "../code/kwin.mjs" as Nero

Item {
    id: root

    // One D-Bus call (declarative scripts have DBusCall instead of callDBus).
    function dbus(service, path, iface, method, args, done) {
        const c = Qt.createQmlObject("import org.kde.kwin; DBusCall {}", root);
        c.service = service;
        c.path = path;
        c.dbusInterface = iface;
        c.method = method;
        c.arguments = args || [];
        c.finished.connect((r) => { c.destroy(); if (done) done(r, null); });
        c.failed.connect(() => { c.destroy(); if (done) done(null, "failed"); });
        c.call();
    }

    // A timer; the function it gives back stops it.
    function timer(ms, repeat, fn) {
        const t = Qt.createQmlObject("import QtQuick; Timer {}", root);
        let done = false;
        const end = () => { if (!done) { done = true; t.stop(); t.destroy(); } };
        t.interval = ms;
        t.repeat = repeat;
        t.triggered.connect(() => { if (!repeat) end(); fn(); });
        t.start();
        return end;
    }

    Component.onCompleted: Nero.start({
        workspace: Workspace,
        config: (key, fallback) => KWin.readConfig(key, fallback),
        dbus: dbus,
        timer: timer,
        log: (msg) => console.warn(msg), // print() does not reach the journal
        qrect: (x, y, width, height) => Qt.rect(x, y, width, height),
        preview: {
            show: (r) => { preview.x = r.x; preview.y = r.y; preview.width = r.width; preview.height = r.height; preview.visible = true; },
            hide: () => { preview.visible = false; },
        },
        areas: { maximize: KWin.MaximizeArea, work: KWin.WorkArea },
    })
    Component.onDestruction: Nero.stop()

    Connections {
        target: Options
        function onConfigChanged() { Nero.reconfigure(); }
    }

    // Where a dragged window will land (KWin's own outline is hidden by KWin on
    // every drag step). Click-through, never focused, not managed by KWin.
    QuickWindow.Window {
        id: preview
        flags: Qt.BypassWindowManagerHint | Qt.FramelessWindowHint | Qt.WindowTransparentForInput | Qt.WindowDoesNotAcceptFocus
        color: "transparent"
        transientParent: null // top-level: a child Window waits for its parent to be shown, and this Item never is
        visible: false
        Rectangle {
            anchors.fill: parent
            anchors.margins: 6
            radius: 10
            color: Qt.rgba(1, 0.54, 0.24, 0.18)
            border.color: "#ff8a3d"
            border.width: 3
        }
    }

    ShortcutHandler {
        name: "Nero Fill Free Space"
        text: "Nero: the active window fills the free space around it"
        sequence: "Meta+F"
        onActivated: Nero.fill()
    }

    ShortcutHandler {
        name: "Nero Retile Screen"
        text: "Nero: put the windows of the screen under the pointer back into its tiles"
        sequence: "Meta+Shift+T"
        onActivated: Nero.retile()
    }

    ShortcutHandler {
        name: "Nero Shut Top Edge"
        text: "Nero: shut the top edge (tap while dragging a window)"
        sequence: "Meta+Ctrl+Space"
        onActivated: Nero.shutKey()
    }
}
