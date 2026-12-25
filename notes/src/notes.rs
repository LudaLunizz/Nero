//! Sticky notes. Each note is its own small borderless window and its own process
//! (`nero-notes note <id>`), so one note can never break another. `nero-notes serve`
//! (a systemd user service at login) opens them all again.
//!
//! Position, size, colour and text are saved to `notes/<id>.json` while you work.
//! Window positions need X11 or XWayland: native Wayland does not let apps place windows.

#![forbid(unsafe_code)]

use crate::store::{self, Note};
use crate::theme;
use crate::x11;
use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2, ViewportCommand,
};
use std::fs::{File, TryLockError};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// Open one note window. `id == None` creates a new note (optionally at `at`).
/// A saved position moved back so that a corner of the note is still on the desktop
/// (`desk`: its width and height): at least 60 px across and 40 px down are in view.
pub(crate) fn keep_on_desktop(pos: [f32; 2], size: [f32; 2], desk: (i32, i32)) -> [f32; 2] {
    let (dw, dh) = (desk.0 as f32, desk.1 as f32);
    if !pos[0].is_finite() || !pos[1].is_finite() {
        return [60.0, 60.0];
    }
    let x = pos[0].clamp(60.0 - size[0].max(60.0), (dw - 60.0).max(0.0));
    let y = pos[1].clamp(0.0, (dh - 40.0).max(0.0));
    [x, y]
}

/// A window that no monitor shows enough of (a gap of the desktop between two monitors
/// of different sizes, a monitor moved or swapped since): moved onto the primary one.
/// The desktop's bounding box (see [`keep_on_desktop`]) counts such gaps as on screen.
pub(crate) fn keep_on_monitors(pos: [f32; 2], size: [f32; 2], mons: &[[f32; 4]]) -> [f32; 2] {
    let seen = |m: &[f32; 4]| {
        let w = (pos[0] + size[0]).min(m[0] + m[2]) - pos[0].max(m[0]);
        let h = (pos[1] + size[1]).min(m[1] + m[3]) - pos[1].max(m[1]);
        w >= size[0].min(60.0) && h >= size[1].min(40.0)
    };
    match mons.first() {
        Some(m) if !mons.iter().any(seen) => [
            pos[0].clamp(m[0], m[0] + (m[2] - size[0]).max(0.0)),
            pos[1].clamp(m[1], m[1] + (m[3] - size[1]).max(0.0)),
        ],
        _ => pos,
    }
}

/// How far up and left of the pointer a new note opens, so it is under the hand (the
/// extension's "New note" does the same).
pub(crate) const UNDER_HAND: [f32; 2] = [40.0, 20.0];

/// A new note whole on the monitor nearest its spot (`mons` as in [`keep_on_monitors`]):
/// from the eye on a bottom bar it opened with only its header above the screen edge.
pub(crate) fn fit_on_monitor(pos: [f32; 2], size: [f32; 2], mons: &[[f32; 4]]) -> [f32; 2] {
    // nearest to the pointer, not to the corner put up and left of it: that one can be on
    // the next monitor
    let [x, y] = [pos[0] + UNDER_HAND[0], pos[1] + UNDER_HAND[1]];
    let away = |m: &&[f32; 4]| {
        let dx = (m[0] - x).max(x - (m[0] + m[2])).max(0.0);
        let dy = (m[1] - y).max(y - (m[1] + m[3])).max(0.0);
        dx * dx + dy * dy
    };
    match mons.iter().min_by(|a, b| away(a).total_cmp(&away(b))) {
        Some(m) => [
            pos[0].clamp(m[0], m[0] + (m[2] - size[0]).max(0.0)),
            pos[1].clamp(m[1], m[1] + (m[3] - size[1]).max(0.0)),
        ],
        None => pos,
    }
}

/// [`keep_on_desktop`] and [`keep_on_monitors`] with what X11 tells now.
pub(crate) fn keep_on_screen(pos: [f32; 2], size: [f32; 2]) -> [f32; 2] {
    let p = crate::x11::desktop_points().map_or(pos, |d| keep_on_desktop(pos, size, d));
    crate::x11::monitors_points().map_or(p, |m| keep_on_monitors(p, size, &m))
}

pub fn run_note(id: Option<String>, at: Option<[f32; 2]>) -> eframe::Result {
    // a Hide from now on counts, also one while this note still starts (keyring, window)
    let hide_seen = marker_time(HIDE_MARKER);
    let explicit = id.is_some();
    let id = match id {
        Some(id) if store::valid_note_id(&id) => id,
        Some(id) => {
            elog!("nero-notes: invalid note id {id:?}");
            std::process::exit(2);
        }
        None => uuid::Uuid::new_v4().simple().to_string()[..12].to_owned(),
    };
    let dir = store::notes_dir();
    if let Err(e) = std::fs::create_dir_all(&dir) {
        elog!("nero-notes: cannot create {}: {e}", dir.display());
        std::process::exit(1);
    }
    wait_for_key();
    // a short wait: a reopen (workspace setting) holds the note's
    // lock for a moment, and a note started then took that for "already open"
    let lock = match lock_note(&dir.join(format!("{id}.lock")), Duration::from_millis(1500)) {
        Some(l) => l,
        None => return Ok(()), // already open in another process
    };
    let path = store::note_path(&id);
    let mut note: Note = if path.exists() {
        store::load_json(&path)
    } else if explicit {
        // a note asked for by id is an existing one: it was deleted meanwhile (its
        // lock file goes with it), so do not bring it back empty
        elog!("nero-notes: note {id} does not exist");
        // the lock file this run made: the note file is gone, so nothing else needs it
        remove_lock(&dir.join(format!("{id}.lock")));
        drop(lock);
        return Ok(());
    } else {
        Note::default()
    };
    note.id = id;
    note.hidden = false;
    if at.is_some() {
        note.pos = at;
    }
    if let Err(e) = store::save_json(&path, &note) {
        elog!("nero-notes: cannot save note: {e}");
    }

    let mut vp = egui::ViewportBuilder::default()
        .with_title("Sticky note")
        .with_app_id("nero-notes")
        .with_decorations(false)
        .with_taskbar(false)
        .with_inner_size(Vec2::from(note.size))
        // 200 wide: at 150 the header's icons (and the group mark) used all of it and
        // nothing was left to drag the note by
        .with_min_inner_size([200.0, 110.0])
        // see-through paper (`opacity` in ~/.config/nero-notes/settings.json)
        .with_transparent(true)
        // shown in `logic` once the window properties are set
        .with_visible(false);
    if let Some(p) = note.pos {
        // a monitor that was unplugged since: the note would open where nothing shows it
        let p = match x11::monitors_points().filter(|_| !explicit) {
            Some(mons) => fit_on_monitor(p, note.size, &mons),
            None => keep_on_screen(p, note.size),
        };
        vp = vp.with_position(Pos2::from(p));
    }
    if note.on_top {
        vp = vp.with_window_level(egui::WindowLevel::AlwaysOnTop);
    }
    let options = eframe::NativeOptions {
        viewport: vp,
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "nero-notes",
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(note_visuals(note.color));
            cc.egui_ctx.request_repaint();
            crate::quit::install(&cc.egui_ctx);
            crate::quit::watch_file(&cc.egui_ctx, &store::notes_dir(), HIDE_MARKER);
            // the opacity slider and Alt + wheel: every note follows at once
            let settings = store::settings_file();
            if let Some(dir) = settings.parent() {
                if let Err(e) = std::fs::create_dir_all(dir) {
                    elog!("nero-notes: {}: {e}", dir.display());
                }
                crate::quit::watch_file(&cc.egui_ctx, dir, "settings.json");
            }
            let mut app = NoteApp::new(note, lock, hide_seen);
            app.focus_text = !explicit;
            Ok(Box::new(app))
        }),
    )
}

/// The exit code for a key problem a restart cannot fix: the service unit lists it in
/// `RestartPreventExitStatus=`.
const KEY_EXIT: i32 = 3;

/// Notes start at login, maybe a moment before the keyring is ready: try for a minute,
/// then give up quietly (nothing is read or written without the key). The very first
/// start, with no key and no notes yet, makes the key.
pub fn wait_for_key() {
    for i in 0..20 {
        // a stop while this process still waits: nothing is open, nothing to save
        if crate::quit::requested() {
            std::process::exit(0);
        }
        match crate::crypt::init() {
            Ok(()) => return,
            Err(e @ (crate::crypt::KeyError::Missing | crate::crypt::KeyError::WrongKey)) => {
                elog!(
                    "nero-notes: {e}; restore it with `nero-notes restore-key` (it asks for the recovery code)"
                );
                std::process::exit(KEY_EXIT);
            }
            // asking or trying again cannot help: stop, and keep systemd from restarting
            Err(e @ (crate::crypt::KeyError::Dismissed | crate::crypt::KeyError::Unopened(..))) => {
                elog!("nero-notes: {e}");
                std::process::exit(KEY_EXIT);
            }
            Err(e) if i == 19 => {
                elog!("nero-notes: {e}");
                std::process::exit(1);
            }
            Err(_) => std::thread::sleep(Duration::from_secs(3)),
        }
    }
}

/// The note's lock; `wait`: how long a lock held elsewhere is tried again.
pub(crate) fn lock_note(path: &Path, wait: Duration) -> Option<File> {
    let f = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .mode(0o600)
        .open(path)
        .ok()?;
    let until = Instant::now() + wait;
    loop {
        match f.try_lock() {
            Ok(()) => return Some(f),
            Err(TryLockError::WouldBlock) if Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(100))
            }
            Err(TryLockError::WouldBlock) => return None,
            // not opened: a second window on the same note (both save, the last wins and
            // the other's text is lost) is worse than a note that stays shut on a mount
            // without file locks
            Err(TryLockError::Error(e)) => {
                elog!("nero-notes: note lock failed ({e}); the note stays closed");
                return None;
            }
        }
    }
}

/// Open every saved note in its own process, and the board. `all` also opens hidden
/// ones; `notes` / `board`: which of the two.
pub fn open_all(all: bool, notes: bool, board: bool) -> usize {
    let mut n = 0;
    // not read at all for the board alone
    let list = if notes {
        store::list_notes()
    } else {
        Vec::new()
    };
    for note in list {
        // a stop meanwhile: no more launches (it may have looked before these)
        if crate::quit::requested() {
            break;
        }
        if note.hidden && !all {
            continue;
        }
        // already open (its window holds the lock): a new process would only find the
        // lock taken and exit, and "Opened N" would count it. Not a hidden one: that is
        // one fading out after a hide just now, and its new process waits for the lock.
        if !note.hidden && is_open(&store::notes_dir().join(format!("{}.lock", note.id))) {
            continue;
        }
        if spawn_self(&["note", &note.id]).is_ok() {
            n += 1;
        }
    }
    if board
        && !crate::quit::requested()
        && crate::board::wanted(all)
        && spawn_self(&["board-window"]).is_ok()
    {
        n += 1;
    }
    n
}

/// When a hide marker (`HIDE_MARKER`, `BOARD_HIDE_MARKER`) was last written.
pub(crate) fn marker_time(name: &str) -> Option<std::time::SystemTime> {
    std::fs::metadata(store::notes_dir().join(name))
        .and_then(|m| m.modified())
        // lint-allow(swallowed-error): no marker yet is the normal case, and this runs every frame
        .ok()
}

/// A note's lock file goes with the note; one that is gone already is fine.
pub(crate) fn remove_lock(path: &Path) {
    if let Err(e) = std::fs::remove_file(path)
        && e.kind() != std::io::ErrorKind::NotFound
    {
        elog!("nero-notes: cannot remove {}: {e}", path.display());
    }
}

/// Whether GNOME Shell (the nero-notes extension) sees Alt held with the pointer on a
/// note. One session-bus connection for the process; false when there is no answer.
fn shell_alt_on_note() -> bool {
    type Bus = (tokio::runtime::Runtime, oo7::zbus::Connection);
    static BUS: std::sync::OnceLock<Option<Bus>> = std::sync::OnceLock::new();
    let Some((rt, conn)) = BUS.get_or_init(|| {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .inspect_err(|e| elog!("nero-notes: no Alt + wheel ({e})"))
            .ok()?;
        let conn = rt
            .block_on(oo7::zbus::Connection::session())
            .inspect_err(|e| elog!("nero-notes: no Alt + wheel ({e})"))
            .ok()?;
        Some((rt, conn))
    }) else {
        return false;
    };
    rt.block_on(async {
        let call = conn.call_method(
            Some("org.gnome.Shell"),
            "/io/github/LudaLunizz/NeroNotes",
            Some("io.github.LudaLunizz.NeroNotes"),
            "AltOnNote",
            &(),
        );
        // no extension or no answer: a plain wheel, the text scrolls
        let reply = tokio::time::timeout(Duration::from_millis(200), call)
            .await
            .ok()?
            .ok()?;
        reply.body().deserialize::<bool>().ok()
    })
    .unwrap_or(false)
}

const FADE: Duration = Duration::from_millis(200);
/// Watched by every note (the name is older than the board's own marker).
pub(crate) const HIDE_MARKER: &str = "hide-all";
/// Watched by the board.
pub(crate) const BOARD_HIDE_MARKER: &str = "hide-board";

/// "Hide": touch the marker every open note (`notes`) or the board (`board`) watches;
/// each hides itself at once, saved first. Returns how many of them were open.
pub fn hide_all(notes: bool, board: bool) -> std::io::Result<usize> {
    let open = usize::from(notes) * open_notes()
        + usize::from(board && is_open(&crate::board::lock_path()));
    std::fs::create_dir_all(store::notes_dir())?;
    // new content every time, so the time stamp surely moves
    let stamp = format!("{:?}", std::time::SystemTime::now());
    for (on, name) in [(notes, HIDE_MARKER), (board, BOARD_HIDE_MARKER)] {
        if on {
            std::fs::write(store::notes_dir().join(name), &stamp)?;
        }
    }
    Ok(open)
}

/// How many notes are open now, the board counted as one (their window holds the
/// lock). Reads no note, so it needs no key: cheap enough to poll.
pub fn open_count() -> usize {
    open_notes() + usize::from(is_open(&crate::board::lock_path()))
}

pub(crate) fn open_notes() -> usize {
    let dir = store::notes_dir();
    store::note_ids_in(&dir)
        .iter()
        .filter(|id| is_open(&dir.join(format!("{id}.lock"))))
        .count()
}

/// Whether a note window holds this lock now. The file is not created; the test lock is
/// let go at once (the note's own process waits 1.5 s for it anyway).
pub(crate) fn is_open(lock: &Path) -> bool {
    File::options()
        .write(true)
        .open(lock)
        .is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Start `nero-notes <args>` detached from this process.
pub fn spawn_self(args: &[&str]) -> std::io::Result<()> {
    store::spawn_reaped(&mut self_cmd(args)?)
}

pub(crate) fn self_cmd(args: &[&str]) -> std::io::Result<Command> {
    // not `current_exe`: after a new install it ends in " (deleted)" and cannot be started
    let exe = crate::quit::exe_of("self")
        .filter(|p| p.exists())
        .ok_or_else(|| std::io::Error::other("cannot find the nero-notes program"))?;
    let mut cmd = Command::new(exe);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit())
        .process_group(0);
    if std::env::var_os("NERO_NOTES_WAYLAND").is_some() {
        cmd.arg("--wayland");
    }
    Ok(cmd)
}

fn note_visuals(color: usize) -> egui::Visuals {
    let (paper, header) = theme::NOTE_COLORS[color % theme::NOTE_COLORS.len()];
    let mut v = egui::Visuals::light();
    v.panel_fill = paper;
    v.window_fill = paper;
    v.extreme_bg_color = paper;
    v.override_text_color = Some(theme::NOTE_INK);
    v.selection.bg_fill = header;
    v.selection.stroke = Stroke::new(1.0, theme::NOTE_INK);
    v.text_cursor.stroke = Stroke::new(2.0, theme::NOTE_INK);
    v
}

struct NoteApp {
    note: Note,
    saved: Note,
    lock: Option<File>,
    dirty_since: Option<Instant>,
    frames: u64,
    applied_on_top: Option<bool>,
    shown: bool,
    /// A note made just now (`--new`): its text field takes the keyboard when the window
    /// is up. Otherwise the first keys went nowhere until a click.
    focus_text: bool,
    started: Instant,
    on_top_retries: usize,
    confirm_delete: bool,
    gone: bool,
    /// The last save failed: shown on the note; the first close is refused once.
    save_err: Option<String>,
    /// Other trouble (delete, new note, reopen): shown a while, without the close warning.
    info: Option<(String, Instant)>,
    close_warned: bool,
    /// Paper opacity, followed from settings.json while the note is open.
    opacity: f32,
    opacity_checked: Option<(Instant, Option<std::time::SystemTime>)>,
    /// This note's X11 window (for the group mark and group moves).
    xid: Option<u32>,
    /// When the note's workspace was last looked up (see `track_window`).
    workspace_checked: Option<Instant>,
    /// False: the saved workspace did not exist yet at the start (GNOME makes them as they
    /// fill), so the note landed on another one, `landed_on`. The saved one is kept until
    /// the note is moved.
    workspace_there: bool,
    landed_on: Option<u32>,
    /// A Ctrl+drag of a grouped note: the note moves the whole group itself.
    group_move: Option<x11::GroupMove>,
    /// Reopened on the other workspace setting: the new process (its "exited" flag)
    /// and since when; this window waits hidden until the new one holds the note.
    reopening: Option<(u32, std::sync::Arc<std::sync::atomic::AtomicBool>, Instant)>,
    /// The "Hide notes" marker's time stamp when this note last looked (see `hide_all`).
    hide_seen: Option<std::time::SystemTime>,
    /// Fading in (false) or out before closing (true), since when.
    fade: Option<(bool, Instant)>,
    /// Steps back and forward through the text and colour.
    history: crate::history::History<(String, usize)>,
}

impl NoteApp {
    fn new(note: Note, lock: File, hide_seen: Option<std::time::SystemTime>) -> Self {
        // the settings file's time first, then its opacity: a save in between is then
        // seen at the first check (it only took a baseline there)
        let settings_time = std::fs::metadata(store::settings_file())
            .and_then(|m| m.modified())
            // lint-allow(swallowed-error): no settings file means full opacity, as documented
            .ok();
        let opacity = store::read_note_opacity().unwrap_or(1.0);
        let history = crate::history::History::new(&(note.text.clone(), note.color));
        let workspace_there = note.all_workspaces
            || note
                .workspace
                .is_none_or(|w| x11::desktop_count().is_none_or(|n| w < n));
        Self {
            saved: note.clone(),
            note,
            lock: Some(lock),
            dirty_since: None,
            frames: 0,
            focus_text: false,
            applied_on_top: None,
            shown: false,
            started: Instant::now(),
            on_top_retries: 0,
            confirm_delete: false,
            gone: false,
            save_err: None,
            info: store::take_set_aside().map(|m| (m, Instant::now())),
            close_warned: false,
            opacity,
            opacity_checked: Some((Instant::now(), settings_time)),
            xid: None,
            workspace_checked: None,
            workspace_there,
            landed_on: None,
            group_move: None,
            reopening: None,
            hide_seen,
            fade: Some((false, Instant::now())),
            history,
        }
    }

    /// Hide the way the "—" button does: saved with `hidden`, then closed.
    fn hide(&mut self, ctx: &egui::Context) {
        if matches!(self.fade, Some((true, _))) {
            return;
        }
        self.note.hidden = true;
        if self.save_now() {
            // closed by `apply_fade` once faded out
            self.fade = Some((true, Instant::now()));
            ctx.request_repaint();
        } else {
            // hiding would lose the text: stay open, the message shows
            self.note.hidden = false;
        }
    }

    /// Fade the whole note in after it opens and out before a hide closes it.
    fn apply_fade(&mut self, ui: &mut egui::Ui) {
        let Some((out, since)) = self.fade else {
            return;
        };
        let t = (since.elapsed().as_secs_f32() / FADE.as_secs_f32()).min(1.0);
        ui.multiply_opacity(if out { 1.0 - t } else { t });
        if t < 1.0 {
            ui.ctx().request_repaint();
        } else if out {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        } else {
            self.fade = None;
        }
    }

    /// `nero-notes hide` (the eye in the top bar) touched the marker since we last looked: hide.
    /// A stat per frame; `quit::watch_file` wakes every note at the same moment.
    fn follow_hide_all(&mut self, ctx: &egui::Context) {
        let now = marker_time(HIDE_MARKER);
        if now != self.hide_seen {
            self.hide_seen = now;
            if now.is_some() && self.lock.is_some() {
                self.hide(ctx);
                // on another workspace Xwayland lets it paint about once a second, so the
                // fade and close took seconds; nobody sees it, and it is saved: end here
                if matches!(self.fade, Some((true, _)))
                    && self.xid.and_then(x11::iconic) == Some(true)
                {
                    std::process::exit(0);
                }
            }
        }
    }

    /// Follow the opacity setting: a stat of settings.json per frame (`quit::watch_file`
    /// wakes the note when it is written), read only when it changed. A file that is gone
    /// is fully opaque; one that cannot be read (half written) keeps the opacity there was.
    fn follow_opacity(&mut self) {
        let now = Instant::now();
        let mtime = std::fs::metadata(store::settings_file())
            .and_then(|m| m.modified())
            // lint-allow(swallowed-error): no settings file means full opacity, as documented
            .ok();
        let seen = self.opacity_checked.map(|(_, m)| m);
        self.opacity_checked = Some((now, mtime));
        if seen.is_some() && seen != Some(mtime) {
            if mtime.is_none() {
                self.opacity = 1.0;
            } else if let Some(o) = store::read_note_opacity() {
                self.opacity = o;
            }
        }
    }

    /// Alt + mouse wheel over a note: every note's paper 5 % more (up) or less (down)
    /// solid, through settings.json as the slider in the settings does. The wheel events
    /// are taken out, so the text does not scroll as well.
    fn alt_wheel_opacity(&mut self, raw: &mut egui::RawInput) {
        let mut alt = None;
        let mut step = 0.0;
        raw.events.retain(|e| match e {
            egui::Event::MouseWheel {
                delta, modifiers, ..
            } if delta.y != 0.0 => {
                // winit (and XWayland) only know the keys while the note has the keyboard
                if !*alt.get_or_insert_with(|| modifiers.alt || shell_alt_on_note()) {
                    return true;
                }
                // shortcut: one step per wheel event, a touchpad steps fast; scale by unit if one is used
                step += 0.05 * delta.y.signum();
                false
            }
            _ => true,
        });
        if step == 0.0 {
            return;
        }
        let o = (store::clamp_note_opacity(self.opacity + step) * 20.0).round() / 20.0;
        self.opacity = o;
        if let Err(e) = store::write_note_opacity(o) {
            elog!("nero-notes: cannot save the opacity: {e}");
        }
    }

    fn colors(&self) -> (Color32, Color32) {
        let (paper, header) = theme::NOTE_COLORS[self.note.color % theme::NOTE_COLORS.len()];
        let o = store::clamp_note_opacity(self.opacity);
        // header a bit more solid than the paper so the buttons stay easy to see
        (
            paper.gamma_multiply(o),
            header.gamma_multiply((o + 0.15).min(1.0)),
        )
    }

    /// False when the note could not be written (the text is then only in this window).
    fn save_now(&mut self) -> bool {
        if self.gone {
            return true;
        }
        match store::save_json(&store::note_path(&self.note.id), &self.note) {
            Ok(()) => {
                self.saved = self.note.clone();
                self.dirty_since = None;
                self.save_err = None;
                self.close_warned = false;
                true
            }
            Err(e) => {
                elog!("nero-notes: saving note {} failed: {e}", self.note.id);
                self.save_err = Some(format!("Not saved: {e}"));
                // retry after a pause, not every frame
                self.dirty_since = Some(Instant::now() + Duration::from_secs(5));
                false
            }
        }
    }

    /// Ctrl+Z / Ctrl+Shift+Z: the text and colour a step back or forward; else note
    /// a step once the note has been still a moment.
    fn steps(&mut self, ctx: &egui::Context) {
        let now = (self.note.text.clone(), self.note.color);
        // before the text field takes this frame's input
        if crate::history::new_action(ctx) {
            self.history.commit(&now);
        }
        let to = match crate::history::take_key(ctx) {
            Some(false) => self.history.undo(&now),
            Some(true) => self.history.redo(&now),
            None => None,
        };
        if let Some((text, color)) = to {
            self.note.text = text;
            self.note.color = color;
            ctx.set_visuals(note_visuals(color));
        } else if self.history.track(&now, /* hold = */ false) {
            ctx.request_repaint_after(Duration::from_millis(1100));
        }
    }

    fn track_window(&mut self, ctx: &egui::Context) {
        let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        // the rects are in zoomed points; saved in window points, because the note's
        // Ctrl +/- zoom is not kept (else a zoomed note reopens smaller and elsewhere)
        let z = ctx.zoom_factor();
        if let Some(o) = outer {
            // XWayland can report (0,0) before the window is mapped; ignore the first frames.
            if self.frames > 3 {
                self.note.pos = Some([(o.min.x * z).round(), (o.min.y * z).round()]);
            }
        }
        if let Some(r) = inner
            && self.frames > 3
        {
            self.note.size = [(r.width() * z).round(), (r.height() * z).round()];
        }
        // the workspace of a note on one workspace, looked up now and then (a round
        // trip to the X server); a change is saved like a move
        if !self.note.all_workspaces
            && self.frames > 3
            && let Some(win) = self.xid
            && self
                .workspace_checked
                .is_none_or(|t| t.elapsed() > Duration::from_secs(5))
        {
            self.workspace_checked = Some(Instant::now());
            if let Some(n) = x11::desktop_of(win)
                && (self.workspace_there || *self.landed_on.get_or_insert(n) != n)
            {
                self.workspace_there = true;
                self.note.workspace = Some(n);
            }
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let (_, header_col) = self.colors();
        egui::Panel::top("note-header")
            .exact_size(30.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(header_col)
                    .inner_margin(egui::Margin::symmetric(4, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    if self.confirm_delete {
                        ui.label(RichText::new("Delete note?").strong());
                        if ui.button("Yes").clicked() {
                            match std::fs::remove_file(store::note_path(&self.note.id)) {
                                // already gone is as good as deleted
                                Ok(()) => {}
                                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                                Err(e) => {
                                    // kept open and said: the note would come back at the
                                    // next `nero-notes serve`
                                    self.info = Some((format!("Not deleted: {e}"), Instant::now()));
                                    self.confirm_delete = false;
                                    return;
                                }
                            }
                            // its lock file too, while it is still held
                            remove_lock(&store::notes_dir().join(format!("{}.lock", self.note.id)));
                            self.gone = true;
                            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                        }
                        if ui.button("No").clicked() {
                            self.confirm_delete = false;
                        }
                        return;
                    }
                    if icon(ui, "+", "New sticky note").clicked() {
                        let at = self
                            .note
                            .pos
                            .map(|p| format!("{},{}", p[0] + 30.0, p[1] + 30.0));
                        let mut args = vec!["note", "--new"];
                        if let Some(a) = at.as_deref() {
                            args.extend(["--at", a]);
                        }
                        if let Err(e) = spawn_self(&args) {
                            self.info = Some((format!("Could not open a new note: {e}"), Instant::now()));
                        }
                    }
                    if icon(ui, "🎨", "Next colour").clicked() {
                        // (a hand-edited huge colour number must not overflow: overflow checks are on)
                        self.note.color = (self.note.color % theme::NOTE_COLORS.len() + 1) % theme::NOTE_COLORS.len();
                        ui.ctx().set_visuals(note_visuals(self.note.color));
                    }
                    let pin = if self.note.on_top { "📌" } else { "📍" };
                    let pin_tip = if self.note.on_top {
                        "Always on top: on"
                    } else {
                        "Always on top: off"
                    };
                    if icon(ui, pin, pin_tip).clicked() {
                        self.note.on_top = !self.note.on_top;
                        let level = if self.note.on_top {
                            egui::WindowLevel::AlwaysOnTop
                        } else {
                            egui::WindowLevel::Normal
                        };
                        ui.ctx()
                            .send_viewport_cmd(ViewportCommand::WindowLevel(level));
                        self.applied_on_top = Some(self.note.on_top);
                    }
                    let ws = if self.note.all_workspaces {
                        "⊞"
                    } else {
                        "▫"
                    };
                    let ws_tip = if self.note.all_workspaces {
                        "On all workspaces (click: only this one)"
                    } else {
                        "Only on this workspace (click: all workspaces)"
                    };
                    if icon(ui, ws, ws_tip).clicked() {
                        // GNOME only takes this setting when a window appears: reopen the note.
                        self.note.all_workspaces = !self.note.all_workspaces;
                        // "only this one": the workspace it is on now, not one saved long ago
                        self.note.workspace = None;
                        if self.save_now() {
                            self.lock = None;
                            match self_cmd(&["note", &self.note.id]).and_then(|mut c| store::spawn_watched(&mut c)) {
                                // hidden, not closed, until the new window has the note:
                                // one that dies first (no key, ...) would leave the note
                                // off screen (see `follow_reopen`)
                                Ok((pid, gone)) => {
                                    self.reopening = Some((pid, gone, Instant::now()));
                                    ui.ctx().send_viewport_cmd(ViewportCommand::Visible(false));
                                }
                                // no new window (the program was just replaced, ...)
                                Err(e) => self.reopen_failed(ui.ctx(), &e.to_string()),
                            }
                        } else {
                            // the new window would load the old file while this one stays
                            // open: keep this window and its lock, the message shows
                            self.note.all_workspaces = !self.note.all_workspaces;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon(ui, "🗑", "Delete this note").clicked() {
                            self.confirm_delete = true;
                        }
                        if self.note.grouped
                            && icon(ui, "🔗", "In the group (Ctrl+drag moves them all). Click: take it out").clicked()
                        {
                            self.set_grouped(false);
                        }
                        if icon(
                            ui,
                            "—",
                            "Hide (kept; the eye in the top bar brings it back)",
                        )
                        .clicked()
                        {
                            self.hide(ui.ctx());
                        }
                        // the rest of the header is the drag handle
                        let rest = ui.available_rect_before_wrap();
                        let drag = ui.allocate_rect(rest, Sense::click_and_drag());
                        let ctrl = ui.input(|i| i.modifiers.command);
                        if drag.drag_started() {
                            if ctrl && self.note.grouped {
                                self.start_group_move(ui.ctx());
                            }
                            if self.group_move.is_none() {
                                ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                            }
                        }
                        if drag.dragged() {
                            self.follow_group_move();
                        }
                        if drag.drag_stopped() {
                            self.follow_group_move();
                            self.group_move = None;
                        }
                        if drag.clicked() && ctrl {
                            self.set_grouped(!self.note.grouped);
                        }
                        drag.on_hover_cursor(egui::CursorIcon::Grab).on_hover_text(
                            "Drag: move · Ctrl+click: add to the group or take out · Ctrl+drag: move the whole group",
                        );
                    });
                });
            });
    }
}

impl NoteApp {
    /// The reopen did not happen: take the note back (lock, old setting) and show why.
    fn reopen_failed(&mut self, ctx: &egui::Context, why: &str) {
        self.reopening = None;
        let lock_path = store::notes_dir().join(format!("{}.lock", self.note.id));
        // a moment's wait: whoever held it (the new window on its way out)
        // lets go soon
        match lock_note(&lock_path, Duration::from_millis(1500)) {
            Some(l) => {
                self.lock = Some(l);
                self.note.all_workspaces = !self.note.all_workspaces;
                self.save_now();
                self.info = Some((format!("Could not reopen the note: {why}"), Instant::now()));
                // hidden meanwhile, so the window manager dropped its states (all
                // workspaces, on top): set them again before it shows, as at a start
                if let Some(win) = self.xid
                    && let Err(e) = x11::prepare_unmapped(
                        win,
                        /* utility = */ true,
                        self.note.on_top,
                        /* maximized = */ false,
                        self.note.all_workspaces,
                        self.note.workspace,
                    )
                {
                    elog!("nero-notes: window setup failed: {e}");
                }
                self.applied_on_top = None;
                self.on_top_retries = 0;
                self.started = Instant::now();
                ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            }
            // another window took the note meanwhile
            None => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    /// While reopening: close once the new process has its window on screen (it took
    /// the note's lock before that); come back if it ended first, or after 20 s. Not
    /// on the lock alone: a new window can still fail after locking (no display, GL),
    /// and the lock can be held by someone else for a moment.
    fn follow_reopen(&mut self, ctx: &egui::Context) {
        let Some((pid, gone, since)) = &self.reopening else {
            return;
        };
        let (pid, gone, since) = (*pid, gone.load(std::sync::atomic::Ordering::SeqCst), *since);
        // a lock held elsewhere = the new window has it (a probe that gets it lets go at
        // once): the fallback where X cannot tell (a --wayland note is no X client)
        let lock_taken = || {
            let lock_path = store::notes_dir().join(format!("{}.lock", self.note.id));
            File::options()
                .write(true)
                .open(&lock_path)
                .is_ok_and(|f| matches!(f.try_lock(), Err(TryLockError::WouldBlock)))
        };
        let shown = !gone
            && if std::env::var_os("NERO_NOTES_WAYLAND").is_some() {
                lock_taken()
            } else {
                // lint-allow(result-to-default): without an X answer the note lock tells instead
                x11::pid_has_window(pid).unwrap_or_else(|_| lock_taken())
            };
        if shown {
            self.reopening = None;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else if gone {
            self.reopen_failed(ctx, "the new window ended before it opened");
        } else if since.elapsed() >= Duration::from_secs(20) {
            self.reopen_failed(ctx, "the new window did not open in time");
        } else {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn set_grouped(&mut self, grouped: bool) {
        self.note.grouped = grouped;
        if let Some(win) = self.xid
            && let Err(e) = x11::set_grouped(win, grouped)
        {
            elog!("nero-notes: group mark failed: {e}");
        }
    }

    fn start_group_move(&mut self, ctx: &egui::Context) {
        let Some(win) = self.xid else { return };
        let press = ctx.input(|i| {
            i.pointer
                .press_origin()
                .map(|p| p.to_vec2() * i.pixels_per_point)
        });
        let Some(press) = press else { return };
        match x11::GroupMove::start(win, (press.x.round() as i32, press.y.round() as i32)) {
            Ok(m) => self.group_move = Some(m),
            Err(e) => elog!("nero-notes: group move failed: {e}"),
        }
    }

    fn follow_group_move(&mut self) {
        if let Some(m) = &mut self.group_move
            && let Err(e) = m.follow()
        {
            elog!("nero-notes: group move failed: {e}");
            self.group_move = None;
        }
    }
}

const ON_TOP_RETRIES: [Duration; 4] = [
    Duration::from_millis(300),
    Duration::from_millis(1000),
    Duration::from_millis(2500),
    Duration::from_millis(5000),
];

pub fn icon(ui: &mut egui::Ui, s: &str, tip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(s).size(15.0))
            .frame(false)
            .min_size(Vec2::new(22.0, 22.0)),
    )
    .on_hover_text(tip)
}

impl eframe::App for NoteApp {
    /// Clear to nothing: the panels paint the (maybe see-through) paper.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        self.alt_wheel_opacity(raw);
    }

    /// Runs while the window is still hidden: set its type and states as properties,
    /// then show it, so the window manager applies them from the start.
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // a stop signal (`serve` stopping, logout): close the normal way, which saves first
        if crate::quit::requested() {
            // lock None: reopened, the new window owns the file now
            // where it is now: a move is only picked up at the next repaint
            self.track_window(ctx);
            if self.lock.is_some() && self.note != self.saved {
                self.save_now();
            }
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        // here, not in `ui`: the window is hidden meanwhile
        self.follow_reopen(ctx);
        if self.shown {
            return;
        }
        self.shown = true;
        if let Some(win) = x11::window_id(frame) {
            self.xid = Some(win);
            match x11::prepare_unmapped(
                win,
                /* utility = */ true,
                self.note.on_top,
                /* maximized = */ false,
                self.note.all_workspaces,
                self.note.workspace,
            ) {
                Ok(()) => {}
                Err(e) => elog!("nero-notes: window setup failed: {e}"),
            }
            if self.note.grouped
                && let Err(e) = x11::set_grouped(win, /* grouped = */ true)
            {
                elog!("nero-notes: group mark failed: {e}");
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        // a close while `ui` did not run (stop signal, window hidden); not after a
        // reopen (lock None): the new window owns the note and its file
        if self.lock.is_some() && self.note != self.saved {
            self.save_now();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frames += 1;
        let ctx = ui.ctx().clone();
        self.follow_opacity();
        self.follow_hide_all(&ctx);
        self.apply_fade(ui);
        self.track_window(&ctx);
        self.steps(&ctx);

        // GNOME drops the ABOVE state set before the window appeared, and a request sent
        // while it is still appearing is lost too. Ask again through winit (its request
        // is the one GNOME takes) a few times during the first seconds.
        let age = self.started.elapsed();
        while self.on_top_retries < ON_TOP_RETRIES.len()
            && age >= ON_TOP_RETRIES[self.on_top_retries]
        {
            self.on_top_retries += 1;
            self.applied_on_top = None;
        }
        if let Some(next) = ON_TOP_RETRIES.get(self.on_top_retries) {
            ctx.request_repaint_after(next.saturating_sub(age));
        }
        if self.applied_on_top != Some(self.note.on_top) {
            self.applied_on_top = Some(self.note.on_top);
            if self.note.on_top {
                ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
            }
        }
        if self.frames < 5 {
            ctx.request_repaint_after(Duration::from_millis(50));
        }

        self.header(ui);

        let (paper, _header_col) = self.colors();
        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(paper)
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ui, |ui| {
                if let Some(e) = &self.save_err {
                    ui.label(
                        RichText::new(format!(
                            "⚠ {e}. Close again to close anyway (the text is then lost)."
                        ))
                        .small()
                        .color(theme::OVERDUE),
                    );
                }
                // not a failed save: the text is safe, so no close warning, and it goes away
                if self
                    .info
                    .as_ref()
                    .is_some_and(|(_, at)| at.elapsed() > Duration::from_secs(8))
                {
                    self.info = None;
                }
                if let Some((m, at)) = &self.info {
                    ui.label(
                        RichText::new(format!("⚠ {m}"))
                            .small()
                            .color(theme::OVERDUE),
                    );
                    ui.ctx()
                        .request_repaint_after(Duration::from_secs(8).saturating_sub(at.elapsed()));
                }
                // scrolls: text taller than the note ran past the bottom, the caret out of
                // sight, and a note taller than the screen could never be read in full
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        // the whole note at least (inside the scroll area, so the bar fits)
                        let size = ui.available_size();
                        let text = ui.add(
                            egui::TextEdit::multiline(&mut self.note.text)
                                .id_salt("note-text")
                                .frame(egui::Frame::NONE)
                                .font(egui::FontId::proportional(17.0))
                                .text_color(theme::NOTE_INK)
                                .hint_text("Write here…")
                                .lock_focus(true)
                                .desired_width(f32::INFINITY)
                                .min_size(size),
                        );
                        // asked for over the first frames: the window is hidden until its
                        // properties are set, and a request made while it is not up is lost
                        if self.focus_text {
                            text.request_focus();
                            if self.frames > 20 || text.has_focus() && self.frames > 6 {
                                self.focus_text = false;
                            }
                        }
                    });
            });

        // resize grip, bottom-right corner
        let screen = ctx.content_rect();
        let grip = Rect::from_min_max(screen.max - Vec2::splat(18.0), screen.max);
        let resp = ui.interact(grip, egui::Id::unique("note-grip"), Sense::drag());
        let painter = ctx.layer_painter(egui::LayerId::new(
            egui::Order::Foreground,
            egui::Id::unique("grip-layer"),
        ));
        let c = if resp.hovered() {
            theme::NOTE_INK
        } else {
            // the ink, half there: the header colour made 1.4 times brighter saturated, and
            // on a yellow note it was the colour of the paper (the grip was not to be seen)
            theme::NOTE_INK.gamma_multiply(0.5)
        };
        for k in 0..3 {
            let o = 4.0 + k as f32 * 4.0;
            painter.line_segment(
                [
                    Pos2::new(grip.max.x - o, grip.max.y - 3.0),
                    Pos2::new(grip.max.x - 3.0, grip.max.y - o),
                ],
                Stroke::new(1.5, c),
            );
        }
        if resp.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(
                egui::ResizeDirection::SouthEast,
            ));
        }
        resp.on_hover_cursor(egui::CursorIcon::ResizeNwSe);
        // thin border so a note is visible on a same-coloured background; a grouped
        // note gets a thicker blue one
        let border = if self.note.grouped {
            Stroke::new(3.0, theme::NOTE_GROUP)
        } else {
            Stroke::new(1.0, Color32::from_black_alpha(60))
        };
        painter.rect_stroke(screen, CornerRadius::ZERO, border, egui::StrokeKind::Inside);

        // saving: debounce while typing / moving
        if ctx.input(|i| i.viewport().close_requested()) {
            // reopened on the other workspace setting: saved just before, and the new
            // window owns the note (and its lock) now; never keep this one open or write
            if self.lock.is_none() {
                return;
            }
            // a failed save keeps the window open once (the message says why); a second
            // close goes through
            if !self.save_now() && !self.close_warned {
                self.close_warned = true;
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            return;
        }
        // without the lock another window owns the note: never write over its file
        if self.lock.is_some() && self.note != self.saved {
            let since = *self.dirty_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_millis(400) {
                self.save_now();
            } else {
                ctx.request_repaint_after(Duration::from_millis(450));
            }
        }
        // window moves happen outside egui; poll now and then so the position is kept
        ctx.request_repaint_after(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_held_note_lock_reads_as_open() {
        // a name of its own: the pid alone was reused by a later run after one that died
        // before it cleaned up
        let p = std::env::temp_dir().join(format!(
            "nero-notes-open-{}-{}.lock",
            std::process::id(),
            uuid::Uuid::new_v4().simple()
        ));
        assert!(!super::is_open(&p)); // no lock file: not open, and none is made
        assert!(!p.exists());
        let held = super::lock_note(&p, std::time::Duration::ZERO).unwrap();
        assert!(super::is_open(&p));
        drop(held);
        // a flock belongs to the open file description: another test of this process that
        // spawns a program (crypt, chat) in this very moment gives a child a copy of the
        // descriptor until its exec, and the lock then outlives the drop for a millisecond
        let t = std::time::Instant::now();
        while super::is_open(&p) && t.elapsed() < std::time::Duration::from_secs(2) {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!super::is_open(&p));
        std::fs::remove_file(&p).unwrap();
    }

    use super::{fit_on_monitor, keep_on_desktop, keep_on_monitors};

    #[test]
    fn a_new_note_fits_whole_on_the_nearest_monitor() {
        let mons = [[0.0, 0.0, 2560.0, 1440.0], [2560.0, 0.0, 1920.0, 1080.0]];
        let size = [260.0, 240.0];
        // from a bottom bar: pulled up onto the screen
        assert_eq!(
            fit_on_monitor([300.0, 1420.0], size, &mons),
            [300.0, 1200.0]
        );
        // past the right edge of the second monitor
        assert_eq!(
            fit_on_monitor([4400.0, 100.0], size, &mons),
            [4220.0, 100.0]
        );
        // in the gap below the second monitor: onto it, not the primary
        assert_eq!(
            fit_on_monitor([3000.0, 1300.0], size, &mons),
            [3000.0, 840.0]
        );
        // the pointer just inside the second monitor, the corner still on the first
        assert_eq!(
            fit_on_monitor([2540.0, 100.0], size, &mons),
            [2560.0, 100.0]
        );
        // fits already: left alone
        assert_eq!(fit_on_monitor([100.0, 100.0], size, &mons), [100.0, 100.0]);
        assert_eq!(fit_on_monitor([5.0, 5.0], size, &[]), [5.0, 5.0]);
    }

    #[test]
    fn a_note_in_a_gap_between_monitors_goes_to_the_primary_one() {
        // 2560x1440 primary, 1920x1080 to its right: below 1080 on the right is no monitor
        let mons = [[0.0, 0.0, 2560.0, 1440.0], [2560.0, 0.0, 1920.0, 1080.0]];
        let size = [260.0, 240.0];
        assert_eq!(
            keep_on_monitors([3000.0, 1200.0], size, &mons),
            [2300.0, 1200.0]
        );
        // on the right monitor, or partly over its edge: left where it is
        assert_eq!(
            keep_on_monitors([3000.0, 500.0], size, &mons),
            [3000.0, 500.0]
        );
        assert_eq!(
            keep_on_monitors([3000.0, 1000.0], size, &mons),
            [3000.0, 1000.0]
        );
    }

    #[test]
    fn a_note_from_an_unplugged_monitor_comes_back() {
        let desk = (1920, 1080);
        // on the desktop: left alone
        assert_eq!(
            keep_on_desktop([100.0, 50.0], [260.0, 240.0], desk),
            [100.0, 50.0]
        );
        // far to the right (a second monitor that is gone): 60 px of it stay in view
        assert_eq!(
            keep_on_desktop([3000.0, 200.0], [260.0, 240.0], desk),
            [1860.0, 200.0]
        );
        // below the bottom and far to the left
        assert_eq!(
            keep_on_desktop([-900.0, 5000.0], [260.0, 240.0], desk),
            [-200.0, 1040.0]
        );
        // not a number
        assert_eq!(
            keep_on_desktop([f32::NAN, 1.0], [260.0, 240.0], desk),
            [60.0, 60.0]
        );
    }
}
