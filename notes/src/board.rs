//! The board: one window with an endless canvas to pan (drag the background) and zoom
//! (Ctrl + wheel, pinch), with text cards, links and pictures on it. Paste (Ctrl+V) or
//! drop anything on it. Its own process (`nero-notes board-window`), saved like the
//! notes: `board.json` and `board/<id>.png` in the data folder, encrypted.
//!
//! It shows and hides with the notes (the eye; also on its own from the eye's menu), and
//! opens on the screen and workspace of the settings (`board`, `board_monitor`,
//! `board_workspace` in settings.json). It is not in the taskbar.
//!
//! Topics: besides the main board, named boards in `topics/<folder>/` (same files).
//! Every item has a date (see `dated`); Sort lays a board out by date, Finish writes
//! it, by date, as HTML + PDF (mkpdf) to `~/Documents/Nero topics/`.

#![forbid(unsafe_code)]

use crate::notes::{
    BOARD_HIDE_MARKER, icon, is_open, lock_note, marker_time, remove_lock, self_cmd,
};
use crate::{dated, store, theme, x11};
use eframe::egui::{
    self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2, ViewportCommand,
};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Board {
    pub items: Vec<Item>,
    /// The part of the canvas in view: min x, min y, max x, max y.
    pub view: Option<[f32; 4]>,
    /// Outer window position and inner size, in desktop points (as a note's).
    pub pos: Option<[f32; 2]>,
    pub size: Option<[f32; 2]>,
    pub maximized: bool,
    /// The screen and workspace setting it was placed for: another one places it anew.
    pub placed_for: Option<(String, u32)>,
    /// Hidden with the notes (the eye): `serve` does not open it.
    pub hidden: bool,
    /// A topic's name; empty on the main board.
    pub name: String,
    /// Main board only: the folder of the topic that is open (None: the main board).
    pub topic: Option<String>,
    /// Laid out by date; each item's own spot waits in `free`.
    pub sorted: bool,
    /// Made into a PDF with Finish.
    pub finished: bool,
    /// Keys a newer build wrote, kept.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub id: String,
    /// Top-left corner and size on the canvas.
    pub pos: [f32; 2],
    pub size: [f32; 2],
    #[serde(flatten)]
    pub what: What,
    /// `YYYY-MM-DD HH:MM` it was made (see `dated`); empty on items from before dates.
    #[serde(default)]
    pub date: String,
    /// Where the date came from: header, metadata, file time, pasted, edited.
    #[serde(default)]
    pub date_from: String,
    /// Its own spot while the board is sorted by date.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub free: Option<[f32; 2]>,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum What {
    Text {
        text: String,
        #[serde(default)]
        color: usize,
    },
    Link {
        url: String,
    },
    /// A picture, in `board/<id>.png`.
    Image,
    /// A copy of any other file, in `board/<id>.file`.
    File {
        name: String,
    },
}

pub fn board_path() -> PathBuf {
    store::data_dir().join("board.json")
}

pub fn lock_path() -> PathBuf {
    store::data_dir().join("board.lock")
}

fn picture_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("board").join(format!("{id}.png"))
}

fn file_path(dir: &Path, id: &str) -> PathBuf {
    dir.join("board").join(format!("{id}.file"))
}

fn topics_dir() -> PathBuf {
    store::data_dir().join("topics")
}

/// Files bigger than this stay where they are, as a link: each copy is read and
/// encrypted in memory.
const MAX_FILE: u64 = 200 << 20;

/// Whether `show` (`all`) or `serve` should open the board: it is on in the settings,
/// not open yet, and (for `serve`) was not hidden.
pub fn wanted(all: bool) -> bool {
    store::read_board_settings().is_some_and(|s| s.board)
        && !is_open(&lock_path())
        && (all || !store::try_load_json::<Board>(&board_path()).is_ok_and(|b| b.hidden))
}

/// What a pasted or dropped piece of text becomes.
#[derive(Debug, PartialEq)]
enum Pasted {
    Picture(PathBuf),
    File(PathBuf),
    Link(String),
    Text(String),
}

fn is_picture(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "png" | "jpg" | "jpeg" | "webp"
        )
    })
}

/// `%20` and the like in a file:// address.
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = b
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok());
        match (b[i], hex.and_then(|h| u8::from_str_radix(h, 16).ok())) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (c, _) => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A path: a picture or a file to copy in, else (a folder, gone) a link to it.
fn of_path(p: PathBuf) -> Pasted {
    if is_picture(&p) && p.is_file() {
        Pasted::Picture(p)
    } else if p.is_file() {
        Pasted::File(p)
    } else {
        Pasted::Link(format!("file://{}", p.display()))
    }
}

fn classify(text: &str) -> Option<Pasted> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    if t.contains('\n') {
        return Some(Pasted::Text(t.to_owned()));
    }
    // a file copied in the file manager comes as a file:// address
    let file = t
        .strip_prefix("file://")
        .map(|p| PathBuf::from(percent_decode(p)))
        .or_else(|| t.starts_with('/').then(|| PathBuf::from(t)));
    if let Some(p) = file {
        return Some(of_path(p));
    }
    if t.starts_with("http://") || t.starts_with("https://") {
        return Some(Pasted::Link(t.to_owned()));
    }
    if t.starts_with("www.") && !t.contains(' ') {
        return Some(Pasted::Link(format!("https://{t}")));
    }
    Some(Pasted::Text(t.to_owned()))
}

/// Pictures are kept at most this many pixels across: a 50 MP photo would make the
/// board slow to open and its file huge.
const MAX_PICTURE: u32 = 2048;

/// Save a picture for item `id`; its size on the canvas (at most 400 across).
fn save_picture(dir: &Path, id: &str, img: image::RgbaImage) -> std::io::Result<[f32; 2]> {
    let img = if img.width().max(img.height()) > MAX_PICTURE {
        image::DynamicImage::ImageRgba8(img)
            .resize(
                MAX_PICTURE,
                MAX_PICTURE,
                image::imageops::FilterType::Triangle,
            )
            .to_rgba8()
    } else {
        img
    };
    let mut png = zeroize::Zeroizing::new(Vec::new());
    img.write_to(
        &mut std::io::Cursor::new(&mut *png),
        image::ImageFormat::Png,
    )
    .map_err(std::io::Error::other)?;
    let path = picture_path(dir, id);
    store::write_atomic(
        &path,
        &crate::crypt::seal_file(&store::label_of(&path), &png)?,
    )?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let k = (400.0 / w.max(h)).min(1.0);
    Ok([w * k, h * k])
}

fn load_picture(dir: &Path, id: &str) -> std::io::Result<egui::ColorImage> {
    let png = store::read_file(&picture_path(dir, id))?;
    let img = image::load_from_memory_with_format(&png, image::ImageFormat::Png)
        .map_err(std::io::Error::other)?
        .to_rgba8();
    let size = [img.width() as usize, img.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_owned()
}

pub fn run_board() -> eframe::Result {
    // a Hide from now on counts, also one while the board still starts
    let hide_seen = marker_time(BOARD_HIDE_MARKER);
    // the notes folder too: the hide marker is watched there
    if let Err(e) = std::fs::create_dir_all(store::notes_dir()) {
        eprintln!(
            "nero-notes: cannot create {}: {e}",
            store::notes_dir().display()
        );
        std::process::exit(1);
    }
    crate::notes::wait_for_key();
    let settings = store::read_board_settings().unwrap_or_default();
    if !settings.board {
        eprintln!("nero-notes: the board is off in the settings");
        return Ok(());
    }
    // a reopen (other screen) holds it a moment
    let Some(lock) = lock_note(&lock_path(), Duration::from_millis(1500)) else {
        return Ok(()); // open already
    };
    // decrypted copies an earlier board opened: plain text must not pile up there
    // (shortcut: shared by every data folder, so a second board on another
    // NERO_NOTES_DATA_DIR loses its open copies; key it by data folder if that matters)
    match std::fs::remove_dir_all(open_dir()) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            eprintln!("nero-notes: cannot clear {}: {e}", open_dir().display());
        }
        _ => {}
    }
    let path = board_path();
    let mut board: Board = if path.exists() {
        store::load_json(&path)
    } else {
        Board::default()
    };
    board.hidden = false;
    let placed = (settings.board_monitor.clone(), settings.board_workspace);
    let mon = x11::monitor_named(&settings.board_monitor)
        .or_else(|| x11::monitors_points()?.first().copied());
    // a new screen or workspace setting: maximized on that screen
    if board.placed_for.as_ref() != Some(&placed) {
        board.pos = mon.map(|m| [m[0] + 40.0, m[1] + 40.0]);
        board.size = mon.map(|m| [(m[2] - 80.0).max(400.0), (m[3] - 80.0).max(300.0)]);
        board.maximized = true;
        board.placed_for = Some(placed);
    }
    if let Err(e) = store::save_json(&path, &board) {
        eprintln!("nero-notes: cannot save the board: {e}");
    }
    let size = board.size.unwrap_or([1000.0, 700.0]);
    let mut vp = egui::ViewportBuilder::default()
        .with_title("Nero board") // the eye tells the board from the notes by it
        .with_app_id("nero-notes")
        .with_decorations(false)
        .with_inner_size(Vec2::from(size))
        .with_min_inner_size([400.0, 300.0])
        .with_visible(false);
    if let Some(p) = board.pos {
        vp = vp.with_position(Pos2::from(crate::notes::keep_on_screen(p, size)));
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
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            crate::quit::install(&cc.egui_ctx);
            crate::quit::watch_file(&cc.egui_ctx, &store::notes_dir(), BOARD_HIDE_MARKER);
            let sf = store::settings_file();
            if let Some(dir) = sf.parent() {
                crate::quit::watch_file(&cc.egui_ctx, dir, "settings.json");
            }
            Ok(Box::new(BoardApp::new(board, lock, settings, hide_seen)))
        }),
    )
}

struct BoardApp {
    board: Board,
    saved: Board,
    lock: Option<File>,
    dirty_since: Option<Instant>,
    frames: u64,
    shown: bool,
    textures: HashMap<String, Option<egui::TextureHandle>>,
    hide_seen: Option<std::time::SystemTime>,
    settings: store::BoardSettings,
    settings_seen: Option<std::time::SystemTime>,
    info: Option<(String, Instant)>,
    /// A text card made just now: its text takes the keyboard.
    focus: Option<String>,
    /// Where new things go: the pointer on the canvas, else the middle of the view.
    drop_at: Pos2,
    /// Closing for a hide, a stop or a reopen: saved, nothing more to do.
    closing: bool,
    clipboard: Option<arboard::Clipboard>,
    /// What the last click pasted: a stray click does not paste it twice.
    clicked_last: Option<u64>,
    /// A click on empty canvas, pasted once it is clearly not a double-click.
    click_at: Option<(Instant, Pos2)>,
    /// The mouse went down while a card had the keyboard: that click only ends typing.
    pressed_typing: bool,
    /// The open topic; None: the main board (`board` itself).
    topic: Option<Topic>,
    /// Every topic: folder, name, finished.
    topics: Vec<(String, String, bool)>,
    /// The name being typed for a new topic.
    naming: Option<String>,
    /// A Finish under way: its result.
    export: Option<std::sync::mpsc::Receiver<String>>,
}

struct Topic {
    folder: String,
    board: Board,
    saved: Board,
}

fn load_topic(folder: String) -> Topic {
    let board: Board = store::load_json(&topics_dir().join(&folder).join("board.json"));
    Topic {
        folder,
        saved: board.clone(),
        board,
    }
}

/// Every topic on disk: folder, name, finished; by name.
fn list_topics() -> Vec<(String, String, bool)> {
    let mut v: Vec<_> = std::fs::read_dir(topics_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let folder = e.file_name().to_str()?.to_owned();
            let b = match store::try_load_json::<Board>(&e.path().join("board.json")) {
                Ok(b) => b,
                Err(err) => {
                    eprintln!("nero-notes: topic {folder} not listed: {err}");
                    return None;
                }
            };
            Some((folder, b.name, b.finished))
        })
        .collect();
    v.sort_by_key(|t| t.1.to_lowercase());
    v
}

/// A folder name for a topic: letters, digits, - and _; unique under topics/.
fn topic_folder(name: &str) -> String {
    let base: String = name
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '-'
            }
        })
        .collect();
    let base = if base.trim_matches('-').is_empty() {
        "topic".to_owned()
    } else {
        base
    };
    (1..)
        .map(|n| {
            if n == 1 {
                base.clone()
            } else {
                format!("{base}-{n}")
            }
        })
        .find(|f| !topics_dir().join(f).exists())
        .unwrap_or(base)
}

/// Sorted by date (undated last), left to right in rows.
fn lay_out_by_date(items: &mut [Item]) {
    const ROW: f32 = 2000.0;
    const GAP: f32 = 30.0;
    let mut order: Vec<usize> = (0..items.len()).collect();
    order.sort_by(|&a, &b| {
        let k = |i: usize| (items[i].date.is_empty(), &items[i].date, &items[i].id);
        k(a).cmp(&k(b))
    });
    let (mut x, mut y, mut row_h) = (0.0_f32, 0.0_f32, 0.0_f32);
    for i in order {
        let it = &mut items[i];
        if x > 0.0 && x + it.size[0] > ROW {
            x = 0.0;
            y += row_h + GAP;
            row_h = 0.0;
        }
        it.pos = [x, y];
        x += it.size[0] + GAP;
        row_h = row_h.max(it.size[1]);
    }
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Write board `b` (its files in `dir`) by date to `out`: `<name>.html` and its
/// pictures and files in `out/files/`. The html path.
fn export_html(dir: &Path, b: &Board, out: &Path) -> std::io::Result<PathBuf> {
    let files = out.join("files");
    std::fs::create_dir_all(&files)?;
    let mut items: Vec<&Item> = b.items.iter().collect();
    items.sort_by(|a, b| (a.date.is_empty(), &a.date).cmp(&(b.date.is_empty(), &b.date)));
    let name = if b.name.is_empty() { "Board" } else { &b.name };
    let dates: Vec<&str> = items
        .iter()
        .map(|i| i.date.as_str())
        .filter(|d| !d.is_empty())
        .collect();
    let span = match (dates.first(), dates.last()) {
        (Some(a), Some(z)) => format!(
            " · {} – {}",
            a.get(..10).unwrap_or(a),
            z.get(..10).unwrap_or(z)
        ),
        _ => String::new(),
    };
    let mut h = format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><title>{t}</title>\n<style>{CSS}</style></head><body>\n<h1>{t}</h1>\n<div class=\"sub\">{n} items{span} · finished {now}</div>\n",
        t = esc(name),
        n = items.len(),
        now = dated::now(),
    );
    for (k, it) in items.iter().enumerate() {
        let when = if it.date.is_empty() {
            "no date".to_owned()
        } else {
            it.date.clone()
        };
        h += &format!(
            "<h3>{} <span class=\"from\">({})</span></h3>\n",
            esc(&when),
            esc(&it.date_from)
        );
        match &it.what {
            What::Text { text, .. } => {
                let lines: Vec<String> = text.lines().map(esc).collect();
                h += &format!("<p>{}</p>\n", lines.join("<br>"));
            }
            What::Link { url } => h += &format!("<p><a href=\"{0}\">{0}</a></p>\n", esc(url)),
            What::Image => {
                let f = format!("{:03}.png", k + 1);
                let png = store::read_file(&picture_path(dir, &it.id))?;
                std::fs::write(files.join(&f), &png)?;
                // a tall picture narrower, so it fits on one A4 page (180 x 267 mm, less its title)
                let px = |at: usize| {
                    png.get(at..at + 4).map_or(1.0, |b| {
                        u32::from_be_bytes([b[0], b[1], b[2], b[3]]).max(1) as f32
                    })
                };
                let width = (100.0 * 1.35 * px(16) / px(20)).min(100.0).round();
                h += &format!("<img src=\"files/{f}\" style=\"width:{width}%\">\n");
            }
            What::File { name } => {
                let f = format!("{:03}-{}", k + 1, name.replace('/', "_"));
                std::fs::write(files.join(&f), store::read_file(&file_path(dir, &it.id))?)?;
                h += &format!(
                    "<p>File: {} <code>files/{}</code></p>\n",
                    esc(name),
                    esc(&f)
                );
            }
        }
    }
    h += "</body></html>\n";
    let path = out.join(format!("{}.html", name.replace('/', "_")));
    std::fs::write(&path, h)?;
    Ok(path)
}

/// The house dark A4 page (mkpdf keeps it dark either way).
const CSS: &str = "html { color: #f2f2f2; } @page { background: #000; size: A4; margin: 15mm 15mm; } \
body { font-family: \"Ubuntu\", \"DejaVu Sans\", sans-serif; font-size: 10pt; color: #f1f1f2; line-height: 1.4; } \
h1 { font-size: 19pt; margin: 0 0 2pt; color: #e95420; } .sub { color: #d1d1d1; margin-bottom: 12pt; } \
h3 { font-size: 10.5pt; margin: 12pt 0 2pt; color: #e95420; border-bottom: 1px solid #963c16; break-after: avoid; } \
.from { color: #a0a0a0; font-weight: normal; font-size: 8.5pt; } p { margin: 5pt 0; } \
code { font-family: \"Ubuntu Mono\", monospace; background: #232323; padding: 0 3px; } a { color: #8ab4f8; }";

fn fingerprint(bytes: &[u8]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    h.finish()
}

fn settings_time() -> Option<std::time::SystemTime> {
    std::fs::metadata(store::settings_file())
        .and_then(|m| m.modified())
        // lint-allow(swallowed-error): no settings file is the defaults
        .ok()
}

impl BoardApp {
    fn new(
        board: Board,
        lock: File,
        settings: store::BoardSettings,
        hide_seen: Option<std::time::SystemTime>,
    ) -> Self {
        // back on the topic that was open, if it is still there
        let topic = board
            .topic
            .clone()
            .filter(|f| topics_dir().join(f).join("board.json").exists())
            .map(load_topic);
        Self {
            saved: board.clone(),
            board,
            lock: Some(lock),
            dirty_since: None,
            frames: 0,
            shown: false,
            textures: HashMap::new(),
            hide_seen,
            settings,
            settings_seen: settings_time(),
            info: None,
            focus: None,
            drop_at: Pos2::ZERO,
            closing: false,
            clipboard: None,
            clicked_last: None,
            click_at: None,
            pressed_typing: false,
            topic,
            topics: list_topics(),
            naming: None,
            export: None,
        }
    }

    /// The board on screen: the open topic, else the main board.
    fn cur(&mut self) -> &mut Board {
        match &mut self.topic {
            Some(t) => &mut t.board,
            None => &mut self.board,
        }
    }

    fn cur_ref(&self) -> &Board {
        self.topic.as_ref().map_or(&self.board, |t| &t.board)
    }

    /// The folder of the board on screen.
    fn dir(&self) -> PathBuf {
        self.topic
            .as_ref()
            .map_or_else(store::data_dir, |t| topics_dir().join(&t.folder))
    }

    fn dirty(&self) -> bool {
        self.board != self.saved || self.topic.as_ref().is_some_and(|t| t.board != t.saved)
    }

    /// Open topic `folder` (None: the main board).
    fn switch(&mut self, folder: Option<String>) {
        // a failed save keeps this board open: switching would drop its unsaved edits
        if !self.save_now() {
            return;
        }
        self.topic = folder.map(load_topic);
        self.board.topic = self.topic.as_ref().map(|t| t.folder.clone());
        self.textures.clear();
        self.save_now();
    }

    fn new_topic(&mut self, name: &str) {
        let folder = topic_folder(name);
        let dir = topics_dir().join(&folder);
        let b = Board {
            name: name.trim().to_owned(),
            ..Default::default()
        };
        if let Err(e) = std::fs::create_dir_all(dir.join("board"))
            .and_then(|()| store::save_json(&dir.join("board.json"), &b))
        {
            self.info = Some((format!("Topic not made: {e}"), Instant::now()));
            return;
        }
        self.topics = list_topics();
        self.switch(Some(folder));
    }

    fn toggle_sorted(&mut self) {
        let b = self.cur();
        b.sorted = !b.sorted;
        for it in &mut b.items {
            if b.sorted {
                it.free = Some(it.pos);
            } else if let Some(p) = it.free.take() {
                it.pos = p;
            }
        }
        if b.sorted {
            lay_out_by_date(&mut b.items);
        }
        b.view = None;
    }

    /// Finish: the board by date as HTML, then the PDF from it in the background.
    fn finish(&mut self, ctx: &egui::Context) {
        let dir = self.dir();
        let b = self.cur_ref().clone();
        let name = if b.name.is_empty() {
            "Board".to_owned()
        } else {
            b.name.replace('/', "_")
        };
        let stamp = chrono::Local::now().format("%Y-%m-%d %H%M");
        let out = dirs::document_dir()
            .unwrap_or_else(|| dirs::home_dir().unwrap_or_default())
            .join("Nero topics")
            .join(format!("{name} {stamp}"));
        let html = match export_html(&dir, &b, &out) {
            Ok(h) => h,
            Err(e) => {
                self.info = Some((format!("Finish failed: {e}"), Instant::now()));
                return;
            }
        };
        self.cur().finished = true;
        self.save_now();
        self.topics = list_topics();
        let (tx, rx) = std::sync::mpsc::channel();
        self.export = Some(rx);
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let pdf = html.with_extension("pdf");
            // shortcut: the PDF comes from mkpdf (the house renderer); without it the HTML is left to print from a browser
            let msg = match std::process::Command::new("mkpdf")
                .arg(&html)
                .arg(&pdf)
                .output()
            {
                Ok(o) if o.status.success() => format!("✓ PDF: {}", pdf.display()),
                Ok(o) => format!(
                    "PDF failed ({}): {} · HTML: {}",
                    o.status,
                    String::from_utf8_lossy(&o.stderr)
                        .lines()
                        .last()
                        .unwrap_or(""),
                    html.display()
                ),
                Err(e) => format!("No mkpdf ({e}); HTML to print: {}", html.display()),
            };
            // a closed board no longer wants the result
            let _ = tx.send(msg);
            ctx.request_repaint();
        });
        self.info = Some(("✓ Writing the PDF…".to_owned(), Instant::now()));
    }

    /// A left click on empty canvas: what is on the clipboard goes there, unless that
    /// click already put the same thing on the board.
    fn paste_clipboard(&mut self, at: Pos2) {
        let cb = match &mut self.clipboard {
            Some(c) => c,
            None => match arboard::Clipboard::new() {
                Ok(c) => self.clipboard.insert(c),
                Err(e) => {
                    self.info = Some((format!("Clipboard: {e}"), Instant::now()));
                    return;
                }
            },
        };
        // text first, as Ctrl+V does: a copied file comes as its address
        let text = cb.get_text().ok().filter(|t| !t.trim().is_empty());
        let img = text.is_none().then(|| cb.get_image().ok()).flatten();
        let key = match (&text, &img) {
            (Some(t), _) => fingerprint(t.as_bytes()),
            (None, Some(i)) => fingerprint(&i.bytes),
            (None, None) => return,
        };
        if self.clicked_last == Some(key) {
            return;
        }
        self.clicked_last = Some(key);
        self.drop_at = at;
        if let Some(t) = text {
            self.paste_text(&t);
        } else if let Some(i) = img
            && let Some(rgba) =
                image::RgbaImage::from_raw(i.width as u32, i.height as u32, i.bytes.into_owned())
        {
            self.add_picture(rgba, None);
        }
    }

    fn save_now(&mut self) -> bool {
        if self.lock.is_none() {
            return true;
        }
        let topic = match &self.topic {
            Some(t) => store::save_json(&topics_dir().join(&t.folder).join("board.json"), &t.board),
            None => Ok(()),
        };
        match topic.and_then(|()| store::save_json(&board_path(), &self.board)) {
            Ok(()) => {
                self.saved = self.board.clone();
                if let Some(t) = &mut self.topic {
                    t.saved = t.board.clone();
                }
                self.dirty_since = None;
                true
            }
            Err(e) => {
                eprintln!("nero-notes: saving the board failed: {e}");
                self.info = Some((format!("Not saved: {e}"), Instant::now()));
                self.dirty_since = Some(Instant::now() + Duration::from_secs(5));
                false
            }
        }
    }

    fn close(&mut self, ctx: &egui::Context, hidden: bool) {
        if self.closing {
            return;
        }
        self.board.hidden = hidden;
        if self.save_now() {
            self.closing = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        } else {
            self.board.hidden = false;
        }
    }

    /// The eye hid the board, or the settings changed (off, another screen).
    fn follow_outside(&mut self, ctx: &egui::Context) {
        let now = marker_time(BOARD_HIDE_MARKER);
        if now != self.hide_seen {
            self.hide_seen = now;
            if now.is_some() {
                self.close(ctx, /* hidden = */ true);
                return;
            }
        }
        let t = settings_time();
        if t == self.settings_seen {
            return;
        }
        self.settings_seen = t;
        let Some(s) = store::read_board_settings() else {
            return;
        };
        let moved = (&s.board_monitor, s.board_workspace)
            != (&self.settings.board_monitor, self.settings.board_workspace);
        self.settings = s;
        if !self.settings.board {
            self.close(ctx, /* hidden = */ false);
        } else if moved {
            // GNOME takes a workspace only when a window appears: a new window, which
            // waits for this one's lock
            self.close(ctx, /* hidden = */ false);
            if self.closing {
                self.lock = None;
                if let Err(e) =
                    self_cmd(&["board-window"]).and_then(|mut c| store::spawn_reaped(&mut c))
                {
                    eprintln!("nero-notes: cannot reopen the board: {e}");
                }
            }
        }
    }

    fn track_window(&mut self, ctx: &egui::Context) {
        if self.frames <= 3 {
            return;
        }
        let (outer, inner, max) = ctx.input(|i| {
            let v = i.viewport();
            (v.outer_rect, v.inner_rect, v.maximized)
        });
        let z = ctx.zoom_factor();
        if let Some(m) = max {
            self.board.maximized = m;
        }
        // the spot to come back to when it is not maximized
        if self.board.maximized {
            return;
        }
        if let Some(o) = outer {
            self.board.pos = Some([(o.min.x * z).round(), (o.min.y * z).round()]);
        }
        if let Some(r) = inner {
            self.board.size = Some([(r.width() * z).round(), (r.height() * z).round()]);
        }
    }

    /// Put `what` on the board, dated `date` (None: now, "pasted").
    fn add(
        &mut self,
        what: What,
        size: [f32; 2],
        id: Option<String>,
        date: Option<(String, &str)>,
    ) {
        let id = id.unwrap_or_else(new_id);
        if matches!(what, What::Text { .. }) {
            self.focus = Some(id.clone());
        }
        let pos = [self.drop_at.x - size[0] / 2.0, self.drop_at.y - 12.0];
        let (date, from) = date.unwrap_or_else(|| (dated::now(), "pasted"));
        let b = self.cur();
        b.items.push(Item {
            id,
            pos,
            size,
            what,
            date,
            date_from: from.to_owned(),
            // added while sorted: back where it was dropped when the sort is turned off
            free: b.sorted.then_some(pos),
        });
        if b.sorted {
            lay_out_by_date(&mut b.items);
        }
        self.drop_at += Vec2::splat(24.0);
        // every addition on disk at once, not after the 0.4 s typing pause
        self.save_now();
    }

    fn add_picture(&mut self, img: image::RgbaImage, date: Option<(String, &str)>) {
        let id = new_id();
        match save_picture(&self.dir(), &id, img) {
            Ok(size) => self.add(What::Image, size, Some(id), date),
            Err(e) => self.info = Some((format!("Picture not saved: {e}"), Instant::now())),
        }
    }

    fn add_pasted(&mut self, p: Pasted) {
        let headers = self.settings.date_headers.clone();
        match p {
            Pasted::Picture(path) => {
                let read = std::fs::read(&path).and_then(|b| {
                    let img = image::load_from_memory(&b).map_err(std::io::Error::other)?;
                    Ok((img, dated::of_file(&path, &b, &headers)))
                });
                match read {
                    Ok((img, date)) => self.add_picture(img.to_rgba8(), date),
                    // a picture this build cannot decode (HEIC) is still kept, as a file
                    Err(_) => self.add_pasted(Pasted::File(path)),
                }
            }
            Pasted::File(path) => {
                let big = std::fs::metadata(&path).is_ok_and(|m| m.len() > MAX_FILE);
                if big {
                    self.info = Some((
                        format!("Over 200 MB, linked, not copied: {}", path.display()),
                        Instant::now(),
                    ));
                    let date = dated::file_time(&path).map(|d| (d, "file time"));
                    self.add(
                        What::Link {
                            url: format!("file://{}", path.display()),
                        },
                        [260.0, 70.0],
                        None,
                        date,
                    );
                    return;
                }
                let id = new_id();
                let dest = file_path(&self.dir(), &id);
                let copied = std::fs::read(&path).and_then(|b| {
                    store::write_atomic(
                        &dest,
                        &crate::crypt::seal_file(&store::label_of(&dest), &b)?,
                    )?;
                    Ok(dated::of_file(&path, &b, &headers))
                });
                match copied {
                    Ok(date) => {
                        let name = path
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned();
                        self.add(What::File { name }, [260.0, 70.0], Some(id), date);
                    }
                    Err(e) => {
                        self.info = Some((format!("{}: {e}", path.display()), Instant::now()))
                    }
                }
            }
            Pasted::Link(url) => self.add(What::Link { url }, [260.0, 70.0], None, None),
            Pasted::Text(text) => {
                let date = dated::header_date(&text, &headers).map(|d| (d, "header"));
                self.add(What::Text { text, color: 0 }, [240.0, 160.0], None, date);
            }
        }
    }

    /// Ctrl+V and dropped files. Text pasted into a card stays there.
    fn take_input(&mut self, ctx: &egui::Context) {
        let typing = ctx.memory(|m| m.focused().is_some());
        let (events, dropped, pressed) = ctx.input(|i| {
            (
                i.events.clone(),
                i.raw.dropped_files.clone(),
                i.pointer.primary_pressed(),
            )
        });
        if pressed {
            self.pressed_typing = typing;
        }
        for e in events {
            match e {
                egui::Event::PasteImage(img) => {
                    let raw: Vec<u8> = img
                        .pixels
                        .iter()
                        .flat_map(|c| c.to_srgba_unmultiplied())
                        .collect();
                    if let Some(rgba) =
                        image::RgbaImage::from_raw(img.width() as u32, img.height() as u32, raw)
                    {
                        self.add_picture(rgba, None);
                    }
                }
                egui::Event::Paste(text) if !typing => self.paste_text(&text),
                _ => {}
            }
        }
        for f in dropped {
            let p = f.path();
            if !p.as_os_str().is_empty() {
                // the path as it is: through file:// a "%20" in a file name would be decoded
                self.add_pasted(of_path(p.to_path_buf()));
            } else if let Ok(bytes) = f.bytes()
                && let Ok(img) = image::load_from_memory(&bytes)
            {
                self.add_picture(img.to_rgba8(), None);
            }
        }
    }

    fn paste_text(&mut self, text: &str) {
        // several files at once: one line each
        if text.lines().all(|l| l.starts_with("file://")) {
            for l in text.lines() {
                self.add_pasted_text(l);
            }
        } else {
            self.add_pasted_text(text);
        }
    }

    fn add_pasted_text(&mut self, text: &str) {
        if let Some(p) = classify(text) {
            self.add_pasted(p);
        }
    }

    /// The topic list, and the name field of a new topic.
    fn topic_picker(&mut self, ui: &mut egui::Ui) {
        if let Some(name) = &mut self.naming {
            let t = ui.add(
                egui::TextEdit::singleline(name)
                    .hint_text("Topic name")
                    .desired_width(160.0),
            );
            // the field keeps the keyboard until the topic is made or cancelled
            t.request_focus();
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let name = name.clone();
            if (enter || icon(ui, "✔", "Make the topic").clicked()) && !name.trim().is_empty() {
                self.naming = None;
                self.new_topic(&name);
            } else if icon(ui, "✖", "Cancel").clicked()
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.naming = None;
            }
            return;
        }
        let shown = match &self.topic {
            Some(t) => format!(
                "{}{}",
                t.board.name,
                if t.board.finished { " ✓" } else { "" }
            ),
            None => "Board".to_owned(),
        };
        let mut pick: Option<Option<String>> = None;
        egui::ComboBox::from_id_salt("board-topic")
            .selected_text(RichText::new(shown).strong())
            .width(170.0)
            .show_ui(ui, |ui| {
                if ui.selectable_label(self.topic.is_none(), "Board").clicked() {
                    pick = Some(None);
                }
                for (folder, name, done) in &self.topics {
                    let on = self.topic.as_ref().is_some_and(|t| &t.folder == folder);
                    let label = format!("{name}{}", if *done { " ✓" } else { "" });
                    if ui.selectable_label(on, label).clicked() {
                        pick = Some(Some(folder.clone()));
                    }
                }
                ui.separator();
                if ui.button("+ New topic…").clicked() {
                    self.naming = Some(String::new());
                }
            });
        if let Some(p) = pick {
            self.switch(p);
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("board-header")
            .exact_size(30.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_gray(40))
                    .inner_margin(egui::Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| {
                ui.horizontal_centered(|ui| {
                    self.topic_picker(ui);
                    if icon(ui, "+", "New text card").clicked() {
                        let now = Some((dated::now(), "made"));
                        self.add(What::Text { text: String::new(), color: 0 }, [240.0, 160.0], None, now);
                    }
                    if icon(ui, "🏠", "Show everything").clicked() {
                        self.cur().view = None;
                    }
                    let sorted = self.cur_ref().sorted;
                    if ui
                        .selectable_label(sorted, RichText::new("📅 By date").size(13.0))
                        .on_hover_text(if sorted { "Back to your own layout" } else { "Lay everything out by date (your own layout is kept)" })
                        .clicked()
                    {
                        self.toggle_sorted();
                    }
                    let busy = self.export.is_some();
                    if ui
                        .add_enabled(!busy, egui::Button::new(RichText::new("📄 Finish: PDF").size(13.0)).frame(false))
                        .on_hover_text("Everything by date into a PDF, in Documents/Nero topics")
                        .clicked()
                    {
                        self.finish(ui.ctx());
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon(ui, "—", "Hide (the eye in the top bar brings it back)").clicked() {
                            self.close(ui.ctx(), /* hidden = */ true);
                        }
                        let rest = ui.available_rect_before_wrap();
                        let drag = ui.allocate_rect(rest, Sense::click_and_drag());
                        ui.put(
                            rest,
                            egui::Label::new(
                                RichText::new("click: paste there · Ctrl+V or drop: pictures, files, links, text · double-click: text card · drag: pan · Ctrl+wheel: zoom")
                                    .small()
                                    .color(Color32::from_gray(150)),
                            )
                            .selectable(false),
                        );
                        if drag.drag_started() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                        if drag.double_clicked() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!self.board.maximized));
                        }
                    });
                });
            });
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_gray(24)))
            .show(ui, |ui| {
                let outer = ui.available_rect_before_wrap();
                let mut view = match self.cur_ref().view {
                    Some(v) => Rect::from_min_max(Pos2::new(v[0], v[1]), Pos2::new(v[2], v[3])),
                    None => self.fit_all(outer.size()),
                };
                let mut deleted = None;
                let mut to_front = None;
                // shortcut: "infinite" is 1/50x to 50x; floats lose detail far beyond that anyway
                let scene = egui::Scene::new()
                    .zoom_range(0.02..=50.0)
                    .max_inner_size(Vec2::splat(1.0e7));
                let resp = scene.show(ui, &mut view, |ui| {
                    let from_global = ui.ctx().layer_transform_from_global(ui.layer_id());
                    let to_scene = |p: Pos2| from_global.map_or(p, |t| t * p);
                    self.drop_at = ui
                        .ctx()
                        .pointer_hover_pos()
                        .filter(|p| outer.contains(*p))
                        .map_or_else(|| to_scene(outer.center()), to_scene);
                    grid(ui, to_scene(outer.min), to_scene(outer.max));
                    let mut redated = false;
                    for i in 0..self.cur_ref().items.len() {
                        match self.item_ui(ui, i) {
                            ItemAct::None => {}
                            ItemAct::Delete => deleted = Some(i),
                            ItemAct::Front => to_front = Some(i),
                            ItemAct::Redated => redated = true,
                        }
                    }
                    if redated && self.cur_ref().sorted {
                        lay_out_by_date(&mut self.cur().items);
                    }
                });
                let on_item = |p: Pos2| {
                    self.cur_ref().items.iter().any(|it| {
                        Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size)).contains(p)
                    })
                };
                if resp.response.clicked() && !self.pressed_typing && !on_item(self.drop_at) {
                    self.click_at = Some((Instant::now(), self.drop_at));
                }
                if resp.response.double_clicked() {
                    self.click_at = None;
                    self.add(
                        What::Text {
                            text: String::new(),
                            color: 0,
                        },
                        [240.0, 160.0],
                        None,
                        Some((dated::now(), "made")),
                    );
                }
                if let Some(i) = to_front {
                    let it = self.cur().items.remove(i);
                    self.cur().items.push(it);
                }
                if let Some(i) = deleted {
                    let dir = self.dir();
                    let it = self.cur().items.remove(i);
                    // the board without it is on disk before its file goes, so a crash in
                    // between never leaves a "picture missing" card; not saved: it stays
                    if !self.save_now() {
                        self.cur().items.insert(i, it);
                    } else {
                        // (removes any file; one that is gone already is fine)
                        match it.what {
                            What::Image => {
                                remove_lock(&picture_path(&dir, &it.id));
                                self.textures.remove(&it.id);
                            }
                            What::File { .. } => remove_lock(&file_path(&dir, &it.id)),
                            _ => {}
                        }
                    }
                }
                self.cur().view = Some([view.min.x, view.min.y, view.max.x, view.max.y]);
            });
    }

    /// The view that shows every item (or the start of the canvas when there are none).
    fn fit_all(&self, window: Vec2) -> Rect {
        let r = self
            .cur_ref()
            .items
            .iter()
            .map(|it| Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size)))
            .reduce(|a, b| a.union(b));
        match r {
            Some(r) => r.expand(60.0),
            None => Rect::from_min_size(Pos2::ZERO, window),
        }
    }

    fn item_ui(&mut self, ui: &mut egui::Ui, i: usize) -> ItemAct {
        const BAR: f32 = 18.0;
        let mut act = ItemAct::None;
        let dir = self.dir();
        let item_id = self.cur_ref().items[i].id.clone();
        let tex = match &self.cur_ref().items[i].what {
            What::Image => Some(self.texture(ui.ctx(), &item_id)),
            _ => None,
        };
        let focus = self.focus.take_if(|f| *f == item_id).is_some();
        let it = &mut self.cur().items[i];
        let id = egui::Id::unique(("board-item", &it.id));
        let rect = Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
        let (paper, header) = match &it.what {
            What::Text { color, .. } => theme::NOTE_COLORS[color % theme::NOTE_COLORS.len()],
            What::Link { .. } | What::File { .. } => (
                Color32::from_rgb(222, 232, 246),
                Color32::from_rgb(170, 196, 232),
            ),
            What::Image => (Color32::from_gray(50), Color32::from_gray(70)),
        };
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(4), paper);
        let bar = Rect::from_min_size(rect.min, Vec2::new(rect.width(), BAR));
        painter.rect_filled(
            bar,
            CornerRadius {
                nw: 4,
                ne: 4,
                sw: 0,
                se: 0,
            },
            header,
        );
        painter.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0, Color32::from_black_alpha(90)),
            egui::StrokeKind::Inside,
        );

        let drag = ui.interact(bar, id.with("bar"), Sense::click_and_drag());
        if drag.drag_started() || drag.clicked() {
            act = ItemAct::Front;
        }
        if drag.dragged() {
            let d = drag.drag_delta();
            it.pos = [it.pos[0] + d.x, it.pos[1] + d.y];
        }
        drag.on_hover_cursor(egui::CursorIcon::Grab);
        let x = Rect::from_min_size(Pos2::new(bar.max.x - BAR, bar.min.y), Vec2::splat(BAR));
        if ui
            .put(
                x,
                egui::Button::new(RichText::new("×").color(Color32::from_black_alpha(200)))
                    .frame(false),
            )
            .on_hover_text("Remove from the board")
            .clicked()
        {
            return ItemAct::Delete;
        }
        // the date, left on the bar: click to put it right
        let room = (bar.width() - 3.0 * BAR).min(120.0);
        if room > 40.0 {
            let d = ui.put(
                Rect::from_min_size(bar.min + Vec2::new(4.0, 1.0), Vec2::new(room, BAR - 2.0)),
                egui::TextEdit::singleline(&mut it.date)
                    .id(id.with("date"))
                    .frame(egui::Frame::NONE)
                    .font(egui::FontId::proportional(11.0))
                    .text_color(if matches!(it.what, What::Image) {
                        Color32::from_gray(210)
                    } else {
                        Color32::from_black_alpha(190)
                    })
                    .hint_text("no date"),
            );
            let from = if it.date_from.is_empty() {
                "unknown"
            } else {
                it.date_from.as_str()
            };
            let d = d.on_hover_text(format!(
                "Date from: {from} · click to change (YYYY-MM-DD HH:MM)"
            ));
            let was = id.with("date-was");
            if d.gained_focus() {
                let old = (it.date.clone(), it.date_from.clone());
                ui.data_mut(|m| m.insert_temp(was, old));
            }
            if d.changed() {
                it.date_from = "edited".to_owned();
            }
            if d.lost_focus() {
                // a typo would sort wrong: written the one way, or back to what it was
                let t = it.date.trim();
                if t.is_empty() {
                    it.date.clear();
                } else if let Some(p) = dated::parse_date(t) {
                    it.date = dated::fmt(p);
                } else if let Some((date, from)) = ui.data(|m| m.get_temp::<(String, String)>(was))
                {
                    it.date = date;
                    it.date_from = from;
                }
                act = ItemAct::Redated;
            }
        }
        let body = Rect::from_min_max(Pos2::new(rect.min.x, bar.max.y), rect.max);
        match &mut it.what {
            What::Text { text, color } => {
                let c = Rect::from_min_size(
                    Pos2::new(bar.max.x - 2.0 * BAR, bar.min.y),
                    Vec2::splat(BAR),
                );
                if ui
                    .put(
                        c,
                        egui::Button::new(RichText::new("🎨").color(theme::NOTE_INK)).frame(false),
                    )
                    .on_hover_text("Next colour")
                    .clicked()
                {
                    *color = (*color % theme::NOTE_COLORS.len() + 1) % theme::NOTE_COLORS.len();
                }
                let t = ui.put(
                    body.shrink(6.0),
                    egui::TextEdit::multiline(text)
                        .id(id.with("text"))
                        .frame(egui::Frame::NONE)
                        .font(egui::FontId::proportional(16.0))
                        .text_color(theme::NOTE_INK)
                        .hint_text(
                            RichText::new("Write here…").color(theme::NOTE_INK.gamma_multiply(0.5)),
                        )
                        .desired_width(body.width() - 12.0),
                );
                if focus {
                    t.request_focus();
                }
            }
            What::Link { url } => {
                // top-left, as text on a card (`put` centres)
                let l = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(body.shrink(6.0)), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("🔗 {url}"))
                                    .color(Color32::from_rgb(20, 60, 140))
                                    .underline(),
                            )
                            .sense(Sense::click())
                            .wrap(),
                        )
                    })
                    .inner;
                if l.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Open")
                    .clicked()
                {
                    open(url);
                }
            }
            What::File { name } => {
                let l = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(body.shrink(6.0)), |ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(format!("📎 {name}"))
                                    .color(Color32::from_rgb(20, 60, 140)),
                            )
                            .sense(Sense::click())
                            .wrap(),
                        )
                    })
                    .inner;
                if l.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Open the copy")
                    .clicked()
                {
                    open_copy(&file_path(&dir, &it.id), name);
                }
            }
            What::Image => match tex.flatten() {
                Some(t) => {
                    ui.put(body, egui::Image::new(&t).fit_to_exact_size(body.size()));
                }
                None => {
                    ui.put(body, egui::Label::new("⚠ picture missing"));
                }
            },
        }

        // resize grip; a picture keeps its shape
        let grip = Rect::from_min_max(rect.max - Vec2::splat(14.0), rect.max);
        let g = ui.interact(grip, id.with("grip"), Sense::drag());
        if g.dragged() {
            let d = g.drag_delta();
            let mut w = (it.size[0] + d.x).max(80.0);
            let mut h = (it.size[1] + d.y).max(50.0);
            if matches!(it.what, What::Image) && it.size[0] > 0.0 {
                let ratio = (it.size[1] - BAR) / it.size[0];
                h = w * ratio + BAR;
                w = w.max(80.0);
            }
            it.size = [w, h];
        }
        let c = if g.hovered() {
            Color32::WHITE
        } else {
            Color32::from_gray(140)
        };
        for k in 0..3 {
            let o = 3.0 + k as f32 * 4.0;
            ui.painter().line_segment(
                [
                    Pos2::new(grip.max.x - o, grip.max.y - 2.0),
                    Pos2::new(grip.max.x - 2.0, grip.max.y - o),
                ],
                Stroke::new(1.2, c),
            );
        }
        g.on_hover_cursor(egui::CursorIcon::ResizeNwSe);
        act
    }

    /// The picture of item `id` (loaded once; None when it cannot be read).
    fn texture(&mut self, ctx: &egui::Context, id: &str) -> Option<egui::TextureHandle> {
        // shortcut: every picture is decoded at the first frame; load only the ones in view if a big board opens slowly
        let dir = self.dir();
        self.textures
            .entry(id.to_owned())
            .or_insert_with(|| match load_picture(&dir, id) {
                Ok(img) => Some(ctx.load_texture(id, img, egui::TextureOptions::LINEAR)),
                Err(e) => {
                    eprintln!("nero-notes: board picture {id}: {e}");
                    None
                }
            })
            .clone()
    }
}

enum ItemAct {
    None,
    Delete,
    Front,
    /// Its date was changed.
    Redated,
}

/// Where opened files are decrypted to (the runtime folder is in memory, /tmp may not be).
fn open_dir() -> PathBuf {
    dirs::runtime_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("nero-board-open")
}

/// Open the stored copy of a file: decrypted into the runtime folder, then xdg-open.
fn open_copy(stored: &Path, name: &str) {
    // one folder per stored file: two items with the same name never share a copy
    let dir = open_dir().join(stored.file_stem().unwrap_or_default());
    let out = dir.join(name.replace('/', "_"));
    let done = std::fs::create_dir_all(&dir)
        .and_then(|()| store::read_file(stored))
        .and_then(|b| store::write_atomic(&out, &b));
    match done {
        Ok(()) => open(&format!("file://{}", out.display())),
        Err(e) => eprintln!("nero-notes: cannot open {name}: {e}"),
    }
}

/// Dots every 50 canvas points, or 250, 1250, ... when zoomed out, so they stay apart.
fn grid(ui: &egui::Ui, min: Pos2, max: Pos2) {
    let span = (max.x - min.x).max(1.0);
    let mut step = 50.0_f32;
    while span / step > 80.0 {
        step *= 5.0;
    }
    while span / step < 16.0 && step > 1.0 {
        step /= 5.0;
    }
    let r = span / 1200.0;
    let c = Color32::from_gray(60);
    let mut x = (min.x / step).floor() * step;
    while x <= max.x {
        let mut y = (min.y / step).floor() * step;
        while y <= max.y {
            ui.painter().circle_filled(Pos2::new(x, y), r, c);
            y += step;
        }
        x += step;
    }
}

fn open(url: &str) {
    // only what the board itself makes (see `classify`)
    if !["http://", "https://", "file://"]
        .iter()
        .any(|p| url.starts_with(p))
    {
        return;
    }
    if let Err(e) = store::spawn_reaped(std::process::Command::new("xdg-open").arg(url)) {
        eprintln!("nero-notes: cannot open {url}: {e}");
    }
}

impl eframe::App for BoardApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if crate::quit::requested() && !self.closing {
            self.track_window(ctx);
            self.save_now();
            self.closing = true;
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }
        if self.shown {
            return;
        }
        self.shown = true;
        if let Some(win) = x11::window_id(frame) {
            // 0: the last workspace. With Nero Workspaces that is the last one of the
            // board's screen too: real workspace 0 is the one on screen, real n + 1 holds
            // each screen's workspace n.
            let ws = match self.settings.board_workspace {
                0 => x11::desktop_count().map(|n| n.saturating_sub(1)),
                n => Some(n - 1),
            };
            if let Err(e) = x11::prepare_unmapped(
                win,
                /* utility = */ false,
                /* above = */ false,
                // from the start: a maximize sent once it was up took extra frames, which
                // on another workspace Xwayland holds about a second each
                self.board.maximized,
                /* all_workspaces = */ false,
                ws,
            ) {
                eprintln!("nero-notes: window setup failed: {e}");
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty() {
            self.save_now();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        self.frames += 1;
        let ctx = ui.ctx().clone();
        if self.closing {
            return;
        }
        self.follow_outside(&ctx);
        // on another workspace Xwayland lets it paint about once a second, and a close
        // takes two painted passes (seconds); saved, so it ends here
        if self.closing
            && !self.dirty()
            && x11::window_id(frame).and_then(x11::iconic) == Some(true)
        {
            std::process::exit(0);
        }
        self.track_window(&ctx);
        self.take_input(&ctx);
        if let Some(rx) = &self.export {
            let msg = match rx.try_recv() {
                Ok(msg) => Some(msg),
                Err(std::sync::mpsc::TryRecvError::Empty) => None,
                // the PDF thread died: Finish must not stay greyed out
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    Some("PDF step stopped without a result".to_owned())
                }
            };
            if let Some(msg) = msg {
                self.export = None;
                self.info = Some((msg, Instant::now()));
            }
        }
        self.header(ui);
        if let Some((m, at)) = &self.info {
            // the PDF path stays up longer: it is the thing to read
            if at.elapsed() > Duration::from_secs(if m.starts_with('✓') { 30 } else { 8 }) {
                self.info = None;
            } else {
                egui::Panel::bottom("board-info").show(ui, |ui| {
                    let t = if m.starts_with('✓') {
                        RichText::new(m.trim_start_matches('✓').trim_start())
                            .color(Color32::from_gray(220))
                    } else {
                        RichText::new(format!("⚠ {m}")).color(theme::OVERDUE)
                    };
                    ui.add(egui::Label::new(t).selectable(true));
                });
                ctx.request_repaint_after(Duration::from_secs(1));
            }
        }
        self.canvas(ui);
        if let Some((t, at)) = self.click_at {
            let wait = ctx.options(|o| o.input_options.max_double_click_delay) as f32 + 0.05;
            if t.elapsed().as_secs_f32() >= wait {
                self.click_at = None;
                self.paste_clipboard(at);
            } else {
                ctx.request_repaint_after(Duration::from_millis(50));
            }
        }

        // window resize grip, bottom-right
        let screen = ctx.content_rect();
        let grip = Rect::from_min_max(screen.max - Vec2::splat(18.0), screen.max);
        let g = ui.interact(grip, egui::Id::unique("board-window-grip"), Sense::drag());
        if g.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(
                egui::ResizeDirection::SouthEast,
            ));
        }
        g.on_hover_cursor(egui::CursorIcon::ResizeNwSe);

        if ctx.input(|i| i.viewport().close_requested()) {
            if !self.closing && !self.save_now() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            }
            return;
        }
        if self.dirty() {
            let since = *self.dirty_since.get_or_insert_with(Instant::now);
            if since.elapsed() >= Duration::from_millis(400) {
                self.save_now();
            } else {
                ctx.request_repaint_after(Duration::from_millis(450));
            }
        }
        ctx.request_repaint_after(Duration::from_secs(2));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pasted_text_becomes_the_right_item() {
        assert_eq!(classify("  "), None);
        assert_eq!(
            classify("https://x.org/a"),
            Some(Pasted::Link("https://x.org/a".into()))
        );
        assert_eq!(
            classify("www.x.org"),
            Some(Pasted::Link("https://www.x.org".into()))
        );
        assert_eq!(
            classify("hello\nworld"),
            Some(Pasted::Text("hello\nworld".into()))
        );
        assert_eq!(classify("buy milk"), Some(Pasted::Text("buy milk".into())));
        // a file that is not a picture (or not there): a link to it
        assert_eq!(
            classify("file:///tmp/a%20b.txt"),
            Some(Pasted::Link("file:///tmp/a b.txt".into()))
        );
        let pic = std::env::temp_dir().join(format!("nero-board-{}.png", uuid::Uuid::new_v4()));
        std::fs::write(&pic, b"x").unwrap();
        assert_eq!(
            classify(&format!("file://{}", pic.display())),
            Some(Pasted::Picture(pic.clone()))
        );
        std::fs::remove_file(&pic).unwrap();
        assert_eq!(percent_decode("%zz%41"), "%zzA");
        // a dropped file keeps its name as it is, "%41" and all
        let odd =
            std::env::temp_dir().join(format!("nero-board-{}-100%41.txt", uuid::Uuid::new_v4()));
        std::fs::write(&odd, b"x").unwrap();
        assert_eq!(of_path(odd.clone()), Pasted::File(odd.clone()));
        std::fs::remove_file(&odd).unwrap();
    }

    #[test]
    fn a_board_reads_back_the_same() {
        let b = Board {
            items: vec![
                Item {
                    id: "a".into(),
                    pos: [1.0, 2.0],
                    size: [3.0, 4.0],
                    what: What::Text {
                        text: "t".into(),
                        color: 2,
                    },
                    date: "2026-12-17 14:05".into(),
                    date_from: "header".into(),
                    free: Some([7.0, 8.0]),
                },
                Item {
                    id: "b".into(),
                    pos: [0.0, 0.0],
                    size: [9.0, 9.0],
                    what: What::Image,
                    date: String::new(),
                    date_from: String::new(),
                    free: None,
                },
                Item {
                    id: "c".into(),
                    pos: [5.0, 5.0],
                    size: [9.0, 9.0],
                    what: What::Link {
                        url: "https://x".into(),
                    },
                    date: "2025-01-01 00:00".into(),
                    date_from: "pasted".into(),
                    free: None,
                },
                Item {
                    id: "d".into(),
                    pos: [5.0, 5.0],
                    size: [9.0, 9.0],
                    what: What::File {
                        name: "a.pdf".into(),
                    },
                    date: String::new(),
                    date_from: String::new(),
                    free: None,
                },
            ],
            view: Some([0.0, 0.0, 10.0, 10.0]),
            placed_for: Some(("DP-3".into(), 4)),
            name: "Trip".into(),
            topic: Some("Trip".into()),
            sorted: true,
            ..Default::default()
        };
        let back: Board = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(back, b);
        // a board from before topics and dates still reads
        let old: Board = serde_json::from_str(
            r#"{"items":[{"id":"a","pos":[0,0],"size":[1,1],"kind":"link","url":"https://x"}]}"#,
        )
        .unwrap();
        assert_eq!(old.items[0].date, "");
        assert!(old.topic.is_none() && !old.sorted);
    }

    fn item(id: &str, date: &str, w: f32) -> Item {
        Item {
            id: id.into(),
            pos: [0.0, 0.0],
            size: [w, 100.0],
            what: What::Text {
                text: format!("<{id}> & more\nline 2"),
                color: 0,
            },
            date: date.into(),
            date_from: "header".into(),
            free: None,
        }
    }

    #[test]
    fn sorting_goes_by_date_with_undated_last() {
        let mut v = vec![
            item("late", "2026-12-17 10:00", 900.0),
            item("none", "", 900.0),
            item("early", "2024-01-01 09:00", 900.0),
            item("mid", "2025-06-01 12:00", 900.0),
        ];
        lay_out_by_date(&mut v);
        let at = |id: &str| v.iter().find(|i| i.id == id).unwrap().pos;
        assert_eq!(at("early"), [0.0, 0.0]);
        assert_eq!(at("mid"), [930.0, 0.0]);
        assert_eq!(at("late"), [0.0, 130.0]); // the row is full: next row
        assert_eq!(at("none"), [930.0, 130.0]);
    }

    #[test]
    fn finish_writes_the_items_by_date() {
        let out = std::env::temp_dir().join(format!("nero-board-export-{}", uuid::Uuid::new_v4()));
        let b = Board {
            name: "Trip".into(),
            items: vec![
                item("b", "2026-12-17 10:00", 100.0),
                Item {
                    what: What::Link {
                        url: "https://x.org/?a=1&b=2".into(),
                    },
                    ..item("c", "", 100.0)
                },
                item("a", "2024-01-01 09:00", 100.0),
            ],
            ..Default::default()
        };
        let html = export_html(Path::new("/nonexistent"), &b, &out).unwrap();
        let h = std::fs::read_to_string(&html).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
        assert!(html.ends_with("Trip.html"));
        let (a, bb, c) = (
            h.find("&lt;a&gt;").unwrap(),
            h.find("&lt;b&gt;").unwrap(),
            h.find("x.org").unwrap(),
        );
        assert!(a < bb && bb < c, "by date, undated last");
        assert!(h.contains("&amp; more<br>line 2"));
        assert!(h.contains("2024-01-01 – 2026-12-17"));
        assert!(h.contains("https://x.org/?a=1&amp;b=2"));
    }
}
