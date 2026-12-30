//! The board: one window with an endless canvas to pan (drag the background) and zoom
//! (Ctrl + wheel, pinch), with text cards, links and pictures on it. Paste (Ctrl+V) or
//! drop anything on it. Its own process (`nero-notes board-window`), saved like the
//! notes: `board.json` and `board/<id>.png` in the data folder, encrypted.
//!
//! It stays open when the eye hides the notes (its own switch is in the eye's menu), and
//! opens on the screen and workspace of the settings (`board`, `board_monitor`,
//! `board_workspace` in settings.json). It is not in the taskbar.
//!
//! Columns: the window splits into equal parts (side by side or stacked), each showing
//! a board of its own choice with its own view; the wheel scrolls the one under the mouse.
//!
//! Topics: besides the main board, named boards in `topics/<folder>/` (same files).
//! Every item has a date (see `dated`); Sort lays a board out by date, Finish writes
//! it, by date, as HTML + PDF (mkpdf) to `~/Documents/Nero topics/`.

#![forbid(unsafe_code)]

use crate::history::{self, History};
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
    /// Main board only: the topic open in the first column (what older builds open).
    pub topic: Option<String>,
    /// Main board only: the columns, all the same size, each showing a board.
    pub panes: Vec<Pane>,
    /// Main board only: the columns stacked as rows.
    pub stacked: bool,
    /// Laid out by date; each item's own spot waits in `free`.
    pub sorted: bool,
    /// By date top to bottom in one column, not left to right in rows.
    pub sort_down: bool,
    /// Made into a PDF with Finish.
    pub finished: bool,
    /// A topic a new column made, not named since: it goes with its column while empty.
    pub auto: bool,
    /// Keys a newer build wrote, kept.
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

/// One column of the board window.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
#[serde(default)]
pub struct Pane {
    /// The topic's folder; None: the main board.
    pub topic: Option<String>,
    /// The part of that board in view here (None: where the board was last seen).
    pub view: Option<[f32; 4]>,
}

/// At most this many columns: narrower ones have no room for their bar.
const MAX_PANES: usize = 6;

/// A board from before columns: one column, on the topic that was open.
fn ensure_panes(b: &mut Board) {
    if b.panes.is_empty() {
        b.panes.push(Pane {
            topic: b.topic.clone(),
            view: None,
        });
    }
}

/// `n` parts of `r` of the same size, `gap` apart: side by side, or stacked.
fn split(r: Rect, n: usize, stacked: bool, gap: f32) -> Vec<Rect> {
    let n = n.max(1);
    let whole = if stacked { r.height() } else { r.width() };
    let len = (whole - gap * (n - 1) as f32) / n as f32;
    (0..n)
        .map(|k| {
            let at = k as f32 * (len + gap);
            if stacked {
                Rect::from_min_size(r.min + Vec2::new(0.0, at), Vec2::new(r.width(), len))
            } else {
                Rect::from_min_size(r.min + Vec2::new(at, 0.0), Vec2::new(len, r.height()))
            }
        })
        .collect()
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
    /// The group it is in (Ctrl+click): Ctrl+drag moves the group, Sort and Finish keep
    /// it together. The number picks its colour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<usize>,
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
    /// A diagram shape from the drawing panel: text in a coloured shape.
    Shape {
        text: String,
        look: Look,
        /// Its colour (the line of an outline), sRGB.
        color: [u8; 3],
        /// A system font family; empty: the board's own.
        font: String,
        /// Its text size (`size` is the item's own).
        text_size: f32,
    },
}

/// How a diagram shape is drawn.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Rounded,
    Pill,
    Square,
    Outline,
    Ellipse,
}

/// The drawing panel's shapes: what each makes, and its name.
const LOOKS: [(Look, &str); 5] = [
    (Look::Rounded, "Rounded box"),
    (Look::Pill, "Pill"),
    (Look::Square, "Box"),
    (Look::Outline, "Outline"),
    (Look::Ellipse, "Ellipse"),
];

/// The drawing panel's colours.
const PALETTE: [[u8; 3]; 12] = [
    [66, 133, 244],
    [52, 168, 83],
    [251, 188, 5],
    [233, 84, 32],
    [234, 67, 53],
    [236, 64, 122],
    [155, 89, 182],
    [26, 188, 156],
    [120, 144, 156],
    [240, 240, 240],
    [90, 90, 90],
    [30, 30, 30],
];

/// The groups' colours, in the order new groups get them: no blue (the selection's).
// shortcut: group 9 on repeats group 1's colour; add colours if boards get more groups
const GROUP_COLORS: [[u8; 3]; 8] = [
    [255, 152, 0],
    [76, 217, 100],
    [255, 64, 160],
    [255, 221, 0],
    [0, 209, 209],
    [179, 102, 255],
    [255, 69, 58],
    [235, 235, 235],
];

fn group_color(g: usize) -> [u8; 3] {
    GROUP_COLORS[g % GROUP_COLORS.len()]
}

/// The number a new group gets: the lowest one no item has (so colours come back).
fn free_group(items: &[Item]) -> usize {
    (0..=items.len())
        .find(|g| !items.iter().any(|it| it.group == Some(*g)))
        .unwrap_or_default()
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
        && (all || !was_hidden())
}

/// Hidden when it was last open. Only read: a damaged file stays for the board's own
/// process, which moves it aside and says so on screen.
fn was_hidden() -> bool {
    store::read_file(&board_path())
        // lint-allow(swallowed-error): no or an unreadable board is not a hidden one
        .ok()
        .and_then(|b| serde_json::from_slice::<Board>(&b).ok())
        .is_some_and(|b| b.hidden)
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
        Pasted::Link(file_url(&p))
    }
}

/// A file:// address for `p`: `%`, `#` and `?` encoded, or xdg-open reads them as an
/// escape, a fragment or a query and opens nothing.
fn file_url(p: &Path) -> String {
    let mut url = String::from("file://");
    for c in p.display().to_string().chars() {
        match c {
            '%' => url.push_str("%25"),
            '#' => url.push_str("%23"),
            '?' => url.push_str("%3F"),
            c => url.push(c),
        }
    }
    url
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

/// The height of a card's top bar (date, buttons; a picture sits below it).
const BAR: f32 = 18.0;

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
    Ok(picture_card(img.width() as f32, img.height() as f32))
}

/// A picture file decoded and turned upright: phone photos are stored sideways with an
/// EXIF orientation, and only the turned pixels are kept.
fn decode_picture(b: &[u8]) -> image::ImageResult<image::DynamicImage> {
    use image::ImageDecoder as _;
    let mut dec = image::ImageReader::new(std::io::Cursor::new(b))
        .with_guessed_format()?
        .into_decoder()?;
    // a broken EXIF block leaves the picture as stored, it does not refuse it
    let orientation = dec
        .orientation()
        .unwrap_or(image::metadata::Orientation::NoTransforms);
    let mut img = image::DynamicImage::from_decoder(dec)?;
    img.apply_orientation(orientation);
    Ok(img)
}

/// The card size for a `w` x `h` picture: at most 400 across, small ones grown to 80
/// wide (the grip's minimum) where that keeps them within 400, plus the bar above the
/// picture so none of it is cut off.
fn picture_card(w: f32, h: f32) -> [f32; 2] {
    let k = (400.0 / w.max(h)).min(1.0).max((80.0 / w).min(400.0 / h));
    [w * k, h * k + BAR]
}

fn read_picture(dir: &Path, id: &str) -> std::io::Result<image::RgbaImage> {
    let png = store::read_file(&picture_path(dir, id))?;
    Ok(
        image::load_from_memory_with_format(&png, image::ImageFormat::Png)
            .map_err(std::io::Error::other)?
            .to_rgba8(),
    )
}

fn load_picture(dir: &Path, id: &str) -> std::io::Result<egui::ColorImage> {
    let img = read_picture(dir, id)?;
    let size = [img.width() as usize, img.height() as usize];
    Ok(egui::ColorImage::from_rgba_unmultiplied(size, img.as_raw()))
}

/// Pictures as they lie on the board (`rect` on the canvas), as one: at the scale of
/// the sharpest, at most `MAX_PICTURE` across; the space between them stays clear.
fn compose(pics: &[(Rect, image::RgbaImage)]) -> image::RgbaImage {
    let all = pics
        .iter()
        .map(|p| p.0)
        .reduce(|a, b| a.union(b))
        .unwrap_or(Rect::ZERO);
    let sharpest = pics
        .iter()
        .map(|(r, img)| img.width() as f32 / r.width().max(1.0))
        .fold(0.0, f32::max);
    let k = sharpest.min(MAX_PICTURE as f32 / all.width().max(all.height()).max(1.0));
    let px = |v: f32| ((v * k).round() as u32).max(1);
    let mut out = image::RgbaImage::new(px(all.width()), px(all.height()));
    for (r, img) in pics {
        let pic = image::imageops::resize(
            img,
            px(r.width()),
            px(r.height()),
            image::imageops::FilterType::Triangle,
        );
        let at = (r.min - all.min) * k;
        image::imageops::overlay(&mut out, &pic, at.x.round() as i64, at.y.round() as i64);
    }
    out
}

/// `text` with its chars `from..to` replaced by `with`; the char index just after it.
fn replace_chars(text: &mut String, from: usize, to: usize, with: &str) -> usize {
    let byte = |c: usize| text.char_indices().nth(c).map_or(text.len(), |(b, _)| b);
    let (a, b) = (byte(from), byte(to));
    text.replace_range(a..b, with);
    from + with.chars().count()
}

/// The selection of text card `id` (egui keeps it in the card's state).
fn text_range(ctx: &egui::Context, id: egui::Id) -> Option<egui::text::CCursorRange> {
    egui::TextEdit::load_state(ctx, id).and_then(|s| s.cursor.char_range())
}

fn set_text_range(ctx: &egui::Context, id: egui::Id, r: egui::text::CCursorRange) {
    if let Some(mut s) = egui::TextEdit::load_state(ctx, id) {
        s.cursor.set_char_range(Some(r));
        s.store(ctx, id);
    }
}

/// What a copy puts on the clipboard: it holds one kind at a time.
enum Clip {
    Text(String),
    Picture(image::RgbaImage),
}

/// The selection a text card's menu acts on, chars `start..end` (within `len`): as it
/// was at the right click, since egui drops it once the menu takes the focus.
fn menu_sel(ctx: &egui::Context, id: egui::Id, len: usize) -> Option<std::ops::Range<usize>> {
    ctx.data(|d| d.get_temp::<egui::text::CCursorRange>(id.with("menu")))
        .or_else(|| text_range(ctx, id))
        .map(|r| {
            let s = r.as_sorted_char_range();
            s.start.0.min(len)..s.end.0.min(len)
        })
}

/// A text card's right-click menu. What to copy goes to `copy`; Paste needs the
/// clipboard, which the caller has: `paste`.
fn text_menu(
    ui: &mut egui::Ui,
    id: egui::Id,
    text: &mut String,
    copy: &mut Option<String>,
    paste: &mut bool,
) {
    let sel = menu_sel(ui.ctx(), id, text.chars().count()).filter(|s| !s.is_empty());
    let cut = ui
        .add_enabled(sel.is_some(), egui::Button::new("Cut"))
        .clicked();
    let copied = ui
        .add_enabled(sel.is_some(), egui::Button::new("Copy"))
        .clicked();
    if let Some(s) = sel
        && (cut || copied)
    {
        *copy = Some(text.chars().skip(s.start).take(s.len()).collect());
        if cut {
            let at = replace_chars(text, s.start, s.end, "");
            set_text_range(
                ui.ctx(),
                id,
                egui::text::CCursorRange::one(egui::text::CCursor::new(at)),
            );
            ui.memory_mut(|m| m.request_focus(id));
        }
    }
    *paste = ui.button("Paste").clicked();
    ui.separator();
    if ui.button("Select all").clicked() {
        set_text_range(ui.ctx(), id, egui::text::CCursorRange::select_all_str(text));
        ui.memory_mut(|m| m.request_focus(id));
    }
}

/// A picture on screen: being decoded, ready, or unreadable.
#[derive(Clone)]
enum Pic {
    Loading,
    Ready(egui::TextureHandle),
    Missing,
}

/// Pictures are decrypted and decoded on a thread of their own, only once they come
/// into view: a board full of photos opens and scrolls without stalls.
struct Loader {
    ask: std::sync::mpsc::Sender<(PathBuf, String)>,
    got: std::sync::mpsc::Receiver<(String, std::io::Result<egui::ColorImage>)>,
}

impl Loader {
    fn start(ctx: &egui::Context) -> Self {
        let (ask, todo) = std::sync::mpsc::channel::<(PathBuf, String)>();
        let (done, got) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            for (dir, id) in todo {
                let img = load_picture(&dir, &id);
                if done.send((id, img)).is_err() {
                    return; // the board is closing
                }
                ctx.request_repaint();
            }
        });
        Self { ask, got }
    }
}

fn new_id() -> String {
    uuid::Uuid::new_v4().simple().to_string()[..12].to_owned()
}

pub fn run_board() -> eframe::Result {
    // a Hide from now on counts, also one while the board still starts
    let hide_seen = marker_time(BOARD_HIDE_MARKER);
    // the notes folder too: the hide marker is watched there
    if let Err(e) = std::fs::create_dir_all(store::notes_dir()) {
        elog!(
            "nero-notes: cannot create {}: {e}",
            store::notes_dir().display()
        );
        std::process::exit(1);
    }
    crate::notes::wait_for_key();
    // the file time before the read: a change made while the board starts is seen later
    let settings_seen = settings_time();
    let settings = store::read_board_settings().unwrap_or_default();
    if !settings.board {
        elog!("nero-notes: the board is off in the settings");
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
            elog!("nero-notes: cannot clear {}: {e}", open_dir().display());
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
        elog!("nero-notes: cannot save the board: {e}");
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
            Ok(Box::new(BoardApp::new(
                &cc.egui_ctx,
                board,
                lock,
                settings,
                settings_seen,
                hide_seen,
            )))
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
    textures: HashMap<String, Pic>,
    /// The pictures drawn since `swept`: the others leave the graphics memory then.
    drawn: std::collections::HashSet<String>,
    swept: Instant,
    loader: Loader,
    hide_seen: Option<std::time::SystemTime>,
    settings: store::BoardSettings,
    settings_seen: Option<std::time::SystemTime>,
    info: Option<(String, Instant)>,
    /// A text card made just now (column, id): its text takes the keyboard.
    focus: Option<(usize, String)>,
    /// Where new things go: the pointer on the canvas, else the middle of the view.
    drop_at: Pos2,
    /// Closing for a hide, a stop or a reopen: saved, nothing more to do.
    closing: bool,
    clipboard: Option<arboard::Clipboard>,
    /// What the last click pasted: a stray click does not paste it twice.
    clicked_last: Option<u64>,
    /// A click on empty canvas (and its column), pasted once it is clearly not a double-click.
    click_at: Option<(Instant, Pos2, usize)>,
    /// The mouse went down while a card had the keyboard: that click only ends typing.
    pressed_typing: bool,
    /// The topics some column shows, by folder (the main board is `board` itself).
    open: HashMap<String, Topic>,
    /// The column being drawn or acted on: `cur()` is its board.
    at: usize,
    /// The column under the mouse last: pastes and drops go there.
    active: usize,
    /// Every topic: folder, name, finished.
    topics: Vec<(String, String, bool)>,
    /// The name being typed for a new topic (or, `true`, a new name for the column's
    /// topic), and the column it is for.
    naming: Option<(usize, String, bool)>,
    /// A Finish under way: its result.
    export: Option<std::sync::mpsc::Receiver<String>>,
    /// A Shift + drag selection square: its column and where it began, on screen.
    band: Option<(usize, Pos2)>,
    /// What the last square caught (column, item ids), outlined until the next click.
    picked: Option<(usize, Vec<String>)>,
    /// The group Ctrl+clicks put cards in (column, group, made by Ctrl+clicks): one made
    /// by Ctrl+clicks is done when Ctrl is let go; one picked by a click on its card stays.
    grouping: Option<(usize, usize, bool)>,
    /// Where the canvas menu was opened.
    menu_at: Pos2,
    /// The text selection last put on the clipboard (card, chars): copied once.
    selected: Option<(egui::Id, usize, usize)>,
    /// The card removed last, for the Undo bar, which shows a while.
    deleted: Option<Deleted>,
    /// Steps back and forward per board in memory (topic folder, None: main).
    history: HashMap<Option<String>, History<Vec<Item>>>,
    /// Removed cards with a picture or file (board, folder, card): the file goes once no
    /// step holds the card.
    orphans: Vec<(Option<String>, PathBuf, Item)>,
    /// The drawing panel.
    draw: Draw,
    /// A Finish waiting for the picture of its drawing.
    shot: Option<Shot>,
}

/// A removed card: its board (topic folder, None: main), its place in the items, when.
struct Deleted {
    key: Option<String>,
    at: usize,
    it: Item,
    when: Instant,
}

/// The drawing panel: open or not, what the next shape gets, the shape it restyles,
/// and the system fonts.
#[derive(Default)]
struct Draw {
    open: bool,
    pen: Pen,
    /// The shape clicked last (column, id): the panel's picks go to it.
    picked: Option<(usize, String)>,
    /// The column clicked in last: new shapes go there when none is picked.
    col: usize,
    /// System font families (read when the panel first opens), and the list's filter.
    names: Vec<String>,
    filter: String,
    /// System fonts handed to egui, with the pass they were added in; None: unreadable.
    fonts: HashMap<String, Option<(u64, egui::FontData)>>,
}

#[derive(Clone, PartialEq)]
struct Pen {
    color: [u8; 3],
    /// A system font family; empty: the board's own.
    font: String,
    size: f32,
}

impl Default for Pen {
    fn default() -> Self {
        Self {
            color: PALETTE[0],
            font: String::new(),
            size: 18.0,
        }
    }
}

/// A Finish of column `col` that waits for a picture of its drawing: the column is
/// shown fitted to its shapes, taken from the screen, then put back on `view`.
struct Shot {
    col: usize,
    view: Option<[f32; 4]>,
    /// The pass it started in, and when.
    pass: u64,
    since: Instant,
    /// The shapes on screen, once drawn fitted.
    rect: Option<Rect>,
    got: Option<std::sync::mpsc::Receiver<std::sync::Arc<egui::ColorImage>>>,
}

/// How long the board offers Undo after a card is removed.
const UNDO_FOR: Duration = Duration::from_secs(8);

/// A topic board, and what of it is on disk.
struct Topic {
    board: Board,
    saved: Board,
}

/// Whether the board is sorted goes with its items: sorted, each has its own spot kept in
/// `free`. An undo puts back items of before (or after) the sort, and a flag that says
/// otherwise would lay the user's own layout out by date, with nothing kept.
fn sync_sorted(b: &mut Board) {
    if !b.items.is_empty() {
        b.sorted = b.items.iter().any(|it| it.free.is_some());
    }
}

/// Removes the pictures and files in `dir` that no item of its board `b` has: a removed
/// card's file waits for the last step that holds the card, and a crash or power cut
/// before that left it. Not when the board may not be the whole one (empty, or a damaged
/// copy is kept beside it), and no file newer than the board file.
fn sweep_leftovers(dir: &Path, b: &Board) -> std::io::Result<()> {
    if b.items.is_empty() {
        return Ok(());
    }
    for e in std::fs::read_dir(dir)? {
        if e?.file_name().to_string_lossy().contains(".damaged-") {
            return Ok(());
        }
    }
    let written = std::fs::metadata(dir.join("board.json"))?.modified()?;
    for e in std::fs::read_dir(dir.join("board"))? {
        let e = e?;
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((id, "png" | "file")) = name.split_once('.') else {
            continue;
        };
        let ours = id.len() == 12 && id.chars().all(|c| c.is_ascii_hexdigit());
        if ours && !b.items.iter().any(|it| it.id == id) && e.metadata()?.modified()? < written {
            std::fs::remove_file(e.path())?;
        }
    }
    Ok(())
}

/// A board just read from `dir`: see [`sync_sorted`] and [`sweep_leftovers`].
fn tidy(dir: &Path, b: &mut Board) {
    sync_sorted(b);
    match sweep_leftovers(dir, b) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            elog!("nero-notes: leftover files in {}: {e}", dir.display());
        }
        _ => {}
    }
}

/// A removed card on its board again, sorted in when the board is sorted now.
fn put_back(b: &mut Board, at: usize, mut it: Item) {
    if b.items.iter().any(|x| x.id == it.id) {
        return;
    }
    let own = it.free.take().unwrap_or(it.pos);
    it.pos = own;
    it.free = b.sorted.then_some(own);
    b.items.insert(at.min(b.items.len()), it);
    if b.sorted {
        lay_out_by_date(&mut b.items, b.sort_down);
    }
}

fn load_topic(folder: &str) -> Topic {
    let dir = topics_dir().join(folder);
    let mut board: Board = store::load_json(&dir.join("board.json"));
    tidy(&dir, &mut board);
    Topic {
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
                    elog!("nero-notes: topic {folder} not listed: {err}");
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

/// A new, empty topic on disk (`auto`: made by a new column): its folder.
fn make_topic(name: &str, auto: bool) -> std::io::Result<String> {
    let folder = topic_folder(name);
    let dir = topics_dir().join(&folder);
    let b = Board {
        name: name.trim().to_owned(),
        auto,
        ..Default::default()
    };
    std::fs::create_dir_all(dir.join("board"))?;
    store::save_json(&dir.join("board.json"), &b)?;
    Ok(folder)
}

/// The name of new column `n`'s topic: "Column n", or "Column n (2)", ... when taken.
fn column_name(topics: &[(String, String, bool)], n: usize) -> String {
    let base = format!("Column {n}");
    (1..)
        .map(|k| {
            if k == 1 {
                base.clone()
            } else {
                format!("{base} ({k})")
            }
        })
        .find(|s| !topics.iter().any(|t| &t.1 == s))
        .unwrap_or(base)
}

/// Sorted by date (undated last): left to right in rows, or (`down`) top to bottom in
/// one column. A group comes whole where its first card falls, its cards by date.
/// Shapes keep their spot: they belong to their drawing.
fn lay_out_by_date(items: &mut [Item], down: bool) {
    const ROW: f32 = 2000.0;
    const GAP: f32 = 30.0;
    let mut order: Vec<usize> = (0..items.len())
        .filter(|&i| !matches!(items[i].what, What::Shape { .. }))
        .collect();
    let key = |i: usize| (items[i].date.is_empty(), &items[i].date, &items[i].id);
    let first = |g| {
        (0..items.len())
            .filter(|&j| items[j].group == Some(g))
            .map(key)
            .min()
    };
    order.sort_by_cached_key(|&i| {
        let k = key(i);
        (
            items[i].group.and_then(first).unwrap_or(k),
            items[i].group,
            k,
        )
    });
    let (mut x, mut y, mut row_h) = (0.0_f32, 0.0_f32, 0.0_f32);
    for i in order {
        let it = &mut items[i];
        if down {
            it.pos = [0.0, y];
            y += it.size[1] + GAP;
            continue;
        }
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
/// The board's shapes go in as `drawing`, one picture where the first of them falls by
/// date; without it, their text. A group comes whole, in a box of its colour, where its
/// first item falls.
fn export_html(
    dir: &Path,
    b: &Board,
    out: &Path,
    drawing: Option<&image::RgbaImage>,
) -> std::io::Result<PathBuf> {
    let files = out.join("files");
    std::fs::create_dir_all(&files)?;
    let mut items: Vec<&Item> = b.items.iter().collect();
    let key = |it: &Item| (it.date.is_empty(), it.date.clone());
    let first = |g: usize| {
        b.items
            .iter()
            .filter(|it| it.group == Some(g))
            .map(key)
            .min()
    };
    items.sort_by_cached_key(|it| {
        (
            it.group.and_then(first).unwrap_or_else(|| key(it)),
            it.group,
            key(it),
        )
    });
    let name = if b.name.is_empty() { "Board" } else { &b.name };
    let dates: Vec<&str> = items
        .iter()
        .map(|i| i.date.as_str())
        .filter(|d| !d.is_empty())
        .collect();
    // (by group, so the last one listed need not be the latest)
    let span = match (dates.iter().min(), dates.iter().max()) {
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
    let mut drawn = false;
    let mut in_group = None;
    for (k, it) in items.iter().enumerate() {
        if it.group != in_group {
            if in_group.is_some() {
                h += "</div>\n";
            }
            if let Some(g) = it.group {
                let [r, gr, bl] = group_color(g);
                h += &format!(
                    "<div class=\"box\" style=\"border-left: 3pt solid #{r:02x}{gr:02x}{bl:02x}; padding-left: 8pt\">\n"
                );
            }
            in_group = it.group;
        }
        if matches!(it.what, What::Shape { .. }) && drawing.is_some() && drawn {
            continue;
        }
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
            What::Shape { .. } if let Some(img) = drawing => {
                drawn = true;
                img.save(files.join("drawing.png"))
                    .map_err(std::io::Error::other)?;
                // a tall one narrower (as a picture); a small one not blown up past its size
                let (w, ht) = (img.width() as f32, img.height().max(1) as f32);
                let width = (100.0 * 1.35 * w / ht).min(w / 6.8).min(100.0).round();
                h += &format!("<img src=\"files/drawing.png\" style=\"width:{width}%\">\n");
            }
            What::Text { text, .. } | What::Shape { text, .. } => {
                let lines: Vec<String> = text.lines().map(esc).collect();
                h += &format!("<p>{}</p>\n", lines.join("<br>"));
            }
            What::Link { url } => h += &format!("<p><a href=\"{0}\">{0}</a></p>\n", esc(url)),
            What::Image => {
                let f = format!("{:03}.png", k + 1);
                // one unreadable picture must not block the whole export
                let png = match store::read_file(&picture_path(dir, &it.id)) {
                    Ok(png) => png,
                    Err(e) => {
                        h += &format!("<p>Picture missing ({})</p>\n", esc(&e.to_string()));
                        continue;
                    }
                };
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
                match store::read_file(&file_path(dir, &it.id)) {
                    Ok(b) => std::fs::write(files.join(&f), b)?,
                    Err(e) => {
                        h += &format!(
                            "<p>File missing: {} ({})</p>\n",
                            esc(name),
                            esc(&e.to_string())
                        );
                        continue;
                    }
                }
                h += &format!(
                    "<p>File: {} <code>files/{}</code></p>\n",
                    esc(name),
                    esc(&f)
                );
            }
        }
    }
    if in_group.is_some() {
        h += "</div>\n";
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
        ctx: &egui::Context,
        mut board: Board,
        lock: File,
        settings: store::BoardSettings,
        settings_seen: Option<std::time::SystemTime>,
        hide_seen: Option<std::time::SystemTime>,
    ) -> Self {
        ensure_panes(&mut board);
        tidy(&store::data_dir(), &mut board);
        // each column back on its topic, if that is still there
        let mut open = HashMap::new();
        for p in &mut board.panes {
            match &p.topic {
                Some(f) if topics_dir().join(f).join("board.json").exists() => {
                    open.entry(f.clone()).or_insert_with(|| load_topic(f));
                }
                Some(_) => *p = Pane::default(),
                None => {}
            }
        }
        Self {
            saved: board.clone(),
            board,
            lock: Some(lock),
            dirty_since: None,
            frames: 0,
            shown: false,
            textures: HashMap::new(),
            drawn: Default::default(),
            swept: Instant::now(),
            loader: Loader::start(ctx),
            hide_seen,
            settings,
            settings_seen,
            info: None,
            focus: None,
            drop_at: Pos2::ZERO,
            closing: false,
            clipboard: None,
            clicked_last: None,
            click_at: None,
            pressed_typing: false,
            open,
            at: 0,
            active: 0,
            topics: list_topics(),
            naming: None,
            export: None,
            band: None,
            picked: None,
            grouping: None,
            menu_at: Pos2::ZERO,
            selected: None,
            deleted: None,
            history: HashMap::new(),
            orphans: Vec::new(),
            draw: Draw::default(),
            shot: None,
        }
    }

    /// Steps are kept only while the board is open: removed cards' files go now.
    fn forget_history(&mut self) {
        self.history.clear();
        self.sweep_orphans();
    }

    /// The files of removed cards no step holds any more; a card back on its board is
    /// no orphan. Only with the boards on disk: a crash never leaves a card without file.
    fn sweep_orphans(&mut self) {
        if self.dirty() {
            return;
        }
        let orphans = std::mem::take(&mut self.orphans);
        for (key, dir, it) in orphans {
            let has = |items: &Vec<Item>| items.iter().any(|x| x.id == it.id);
            let board = match &key {
                None => Some(&self.board),
                Some(f) => self.open.get(f).map(|t| &t.board),
            };
            if board.is_some_and(|b| has(&b.items)) {
                continue;
            }
            let undo_bar = self.deleted.as_ref().is_some_and(|d| d.it.id == it.id);
            if undo_bar || self.history.get(&key).is_some_and(|h| h.states().any(has)) {
                self.orphans.push((key, dir, it));
                continue;
            }
            // (one that is gone already is fine)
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

    /// A card with a file left board `key`: its file waits for `sweep_orphans`.
    fn orphan(&mut self, key: &Option<String>, it: Item) {
        if matches!(it.what, What::Image | What::File { .. })
            && !self
                .orphans
                .iter()
                .any(|(k, _, o)| k == key && o.id == it.id)
        {
            let dir = key
                .as_ref()
                .map_or_else(store::data_dir, |f| topics_dir().join(f));
            self.orphans.push((key.clone(), dir, it));
        }
    }

    /// Note a step on every board in memory once it has been still a moment.
    fn track_steps(&mut self, ctx: &egui::Context) {
        let hold = ctx.input(|i| i.pointer.any_down());
        let open = &self.open;
        self.history
            .retain(|k, _| k.as_ref().is_none_or(|f| open.contains_key(f)));
        let boards = std::iter::once((None, &self.board))
            .chain(self.open.iter().map(|(f, t)| (Some(f.clone()), &t.board)));
        let mut pending = false;
        for (key, b) in boards {
            pending |= self
                .history
                .entry(key)
                .or_insert_with(|| History::new(&b.items))
                .track(&b.items, hold);
        }
        if pending {
            ctx.request_repaint_after(Duration::from_millis(1100));
        }
    }

    /// A new action begins: every board's change so far is a step of its own.
    fn commit_steps(&mut self) {
        for (key, h) in &mut self.history {
            let b = match key {
                None => &self.board,
                Some(f) => match self.open.get(f) {
                    Some(t) => &t.board,
                    None => continue,
                },
            };
            h.commit(&b.items);
        }
    }

    /// Board `key` one step back (or forward), saved.
    fn step(&mut self, ctx: &egui::Context, key: Option<String>, forward: bool) {
        let Some(h) = self.history.get_mut(&key) else {
            return;
        };
        let board = match &key {
            None => &mut self.board,
            Some(f) => match self.open.get_mut(f) {
                Some(t) => &mut t.board,
                None => return,
            },
        };
        let to = if forward {
            h.redo(&board.items)
        } else {
            h.undo(&board.items)
        };
        let Some(to) = to else {
            self.info = Some((
                format!("Nothing to {}", if forward { "redo" } else { "undo" }),
                Instant::now(),
            ));
            return;
        };
        let gone: Vec<Item> = board
            .items
            .iter()
            .filter(|it| !to.iter().any(|x| x.id == it.id))
            .cloned()
            .collect();
        // a text put back is not among its field's own steps: Ctrl+Z in the card would
        // bring the undone text back
        for it in to.iter().filter(|it| !board.items.contains(it)) {
            for at in 0..MAX_PANES {
                let tid = card_id(at, &it.id).with("text");
                if let Some(mut s) = egui::TextEdit::load_state(ctx, tid) {
                    s.clear_undoer();
                    s.store(ctx, tid);
                }
            }
        }
        board.items = to;
        sync_sorted(board);
        for it in gone {
            self.orphan(&key, it);
        }
        self.unorphan(&key);
        // their group numbers and picks may name cards no longer there
        self.grouping = None;
        self.picked = None;
        self.deleted = None;
        // the panel's picks are the undone ones; the same click may paste again
        self.draw.picked = None;
        self.clicked_last = None;
        self.save_now();
        self.sweep_orphans();
    }

    /// The Undo bar: the removed card back where it was, whatever was done since.
    fn undo_delete(&mut self) {
        let Some(d) = self.deleted.take() else {
            return;
        };
        let board = match &d.key {
            None => &mut self.board,
            Some(f) => match self.open.get_mut(f) {
                Some(t) => &mut t.board,
                None => return, // (`forget_unshown` takes the bar away with the topic)
            },
        };
        put_back(board, d.at, d.it);
        self.unorphan(&d.key);
        self.save_now();
    }

    /// Cards back on board `key` need their files, also when the board is closed before
    /// the next sweep.
    fn unorphan(&mut self, key: &Option<String>) {
        let board = match key {
            None => &self.board,
            Some(f) => match self.open.get(f) {
                Some(t) => &t.board,
                None => return,
            },
        };
        self.orphans
            .retain(|(k, _, o)| k != key || !board.items.iter().any(|x| x.id == o.id));
    }

    /// The board in column `at`: its topic, else the main board.
    fn cur(&mut self) -> &mut Board {
        match &self.board.panes[self.at].topic {
            Some(f) => {
                &mut self
                    .open
                    .get_mut(f)
                    .expect("a column's topic is loaded")
                    .board
            }
            None => &mut self.board,
        }
    }

    fn cur_ref(&self) -> &Board {
        match &self.board.panes[self.at].topic {
            Some(f) => &self.open[f].board,
            None => &self.board,
        }
    }

    /// The folder of the board in column `at`.
    fn dir(&self) -> PathBuf {
        self.board.panes[self.at]
            .topic
            .as_ref()
            .map_or_else(store::data_dir, |f| topics_dir().join(f))
    }

    fn dirty(&self) -> bool {
        self.board != self.saved || self.open.values().any(|t| t.board != t.saved)
    }

    /// Show topic `folder` (None: the main board) in column `at`.
    fn switch(&mut self, folder: Option<String>) {
        // a failed save keeps the boards open: switching would drop their unsaved edits
        if !self.save_now() {
            return;
        }
        if let Some(f) = &folder {
            self.open.entry(f.clone()).or_insert_with(|| load_topic(f));
        }
        // the view the board was last seen with
        self.board.panes[self.at] = Pane {
            topic: folder,
            view: None,
        };
        // its group numbers were the other board's
        self.grouping = None;
        self.forget_unshown();
        self.save_now();
    }

    /// Split the window into `n` columns (or rows); each new one starts on an empty
    /// topic of its own, so what goes there is saved (and made into a PDF) apart.
    fn set_panes(&mut self, n: usize, stacked: bool) {
        if !self.save_now() {
            return;
        }
        let n = n.clamp(1, MAX_PANES);
        while self.board.panes.len() < n {
            let name = column_name(&self.topics, self.board.panes.len() + 1);
            match make_topic(&name, /* auto = */ true) {
                Ok(f) => {
                    self.open.insert(f.clone(), load_topic(&f));
                    self.topics = list_topics();
                    self.board.panes.push(Pane {
                        topic: Some(f),
                        view: None,
                    });
                }
                Err(e) => {
                    self.info = Some((format!("Column not added: {e}"), Instant::now()));
                    break;
                }
            }
        }
        self.board.panes.truncate(n);
        self.board.stacked = stacked;
        self.forget_unshown();
        self.save_now();
    }

    /// Topics no column shows any more are let go (saved already), and their pictures;
    /// a column's own topic that never got anything is removed.
    fn forget_unshown(&mut self) {
        let n = self.board.panes.len();
        self.active = self.active.min(n - 1);
        self.at = self.at.min(n - 1);
        self.board.topic = self.board.panes[0].topic.clone();
        let shown: Vec<String> = self
            .board
            .panes
            .iter()
            .filter_map(|p| p.topic.clone())
            .collect();
        let mut gone = false;
        for (f, t) in &self.open {
            if !shown.contains(f) && t.board.auto && t.board.items.is_empty() {
                // a failure only leaves an empty topic in the list
                match std::fs::remove_dir_all(topics_dir().join(f)) {
                    Ok(()) => gone = true,
                    Err(e) => elog!("nero-notes: empty topic {f} not removed: {e}"),
                }
            }
        }
        self.open.retain(|f, _| shown.contains(f));
        // its steps go with the topic, and so does the Undo bar
        self.deleted
            .take_if(|d| d.key.as_ref().is_some_and(|f| !shown.contains(f)));
        if gone {
            self.topics = list_topics();
        }
        self.textures.clear();
    }

    fn new_topic(&mut self, name: &str) {
        match make_topic(name, /* auto = */ false) {
            Ok(folder) => {
                self.topics = list_topics();
                self.switch(Some(folder));
            }
            Err(e) => self.info = Some((format!("Topic not made: {e}"), Instant::now())),
        }
    }

    /// The topic in column `at` gets the name `name` (and is kept from now on).
    fn rename_topic(&mut self, name: &str) {
        let b = self.cur();
        b.name = name.trim().to_owned();
        b.auto = false;
        self.save_now();
        self.topics = list_topics();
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
            lay_out_by_date(&mut b.items, b.sort_down);
        }
        self.show_all();
    }

    /// By date in rows, or top to bottom.
    fn set_sort_down(&mut self, down: bool) {
        let b = self.cur();
        b.sort_down = down;
        lay_out_by_date(&mut b.items, down);
        self.show_all();
    }

    /// Column `at` shows the whole of its board.
    fn show_all(&mut self) {
        self.cur().view = None;
        self.board.panes[self.at].view = None;
    }

    /// A click on card `i`. With Ctrl: a card in a group leaves it; another joins the
    /// group being made, or starts a new one (a colour of its own). Without: its group
    /// is the one Ctrl+clicks add to next (none: the next Ctrl+click starts a new one).
    fn group_click(&mut self, i: usize, ctrl: bool) {
        let at = self.at;
        let making = self.grouping.filter(|g| g.0 == at).map(|g| g.1);
        let b = self.cur();
        if !ctrl {
            self.grouping = b.items[i].group.map(|g| (at, g, false));
            return;
        }
        if b.items[i].group.take().is_none() {
            let g = making.unwrap_or_else(|| free_group(&b.items));
            b.items[i].group = Some(g);
            self.grouping = Some((at, g, true));
        }
        // laid out by date: the group comes together at once
        let b = self.cur();
        if b.sorted {
            lay_out_by_date(&mut b.items, b.sort_down);
        }
    }

    /// Finish: the board by date as HTML, then the PDF from it in the background. A
    /// board with shapes first has its drawing taken as a picture (see `Shot`).
    fn finish(&mut self, ctx: &egui::Context) {
        let Some(r) = self
            .cur_ref()
            .items
            .iter()
            .filter(|it| matches!(it.what, What::Shape { .. }))
            .map(|it| Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size)))
            .reduce(|a, b| a.union(b))
        else {
            return self.export(ctx, None);
        };
        let view = self.board.panes[self.at].view;
        let r = r.expand(24.0);
        self.board.panes[self.at].view = Some([r.min.x, r.min.y, r.max.x, r.max.y]);
        self.shot = Some(Shot {
            col: self.at,
            view,
            pass: self.frames,
            since: Instant::now(),
            rect: None,
            got: None,
        });
        self.info = Some(("✓ Taking the drawing…".to_owned(), Instant::now()));
    }

    /// The export of Finish, with the picture of the board's drawing if there is one.
    fn export(&mut self, ctx: &egui::Context, drawing: Option<image::RgbaImage>) {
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
        let html = match export_html(&dir, &b, &out, drawing.as_ref()) {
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
        let Some(cb) = self.clip() else {
            return;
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

    /// The board's own clipboard handle (made on first use).
    fn clip(&mut self) -> Option<&mut arboard::Clipboard> {
        if self.clipboard.is_none() {
            match arboard::Clipboard::new() {
                Ok(c) => self.clipboard = Some(c),
                Err(e) => {
                    self.info = Some((format!("Clipboard: {e}"), Instant::now()));
                    return None;
                }
            }
        }
        self.clipboard.as_mut()
    }

    /// Onto the clipboard. A click on empty canvas then does not paste it back.
    fn copy_out(&mut self, what: Clip) {
        let Some(cb) = self.clip() else {
            return;
        };
        let (done, key) = match what {
            Clip::Text(t) => {
                let key = fingerprint(t.as_bytes());
                (cb.set_text(t), key)
            }
            Clip::Picture(img) => {
                let key = fingerprint(img.as_raw());
                let (width, height) = (img.width() as usize, img.height() as usize);
                let bytes = img.into_raw().into();
                (
                    cb.set_image(arboard::ImageData {
                        width,
                        height,
                        bytes,
                    }),
                    key,
                )
            }
        };
        match done {
            Ok(()) => self.clicked_last = Some(key),
            Err(e) => self.info = Some((format!("Not copied: {e}"), Instant::now())),
        }
    }

    /// Items `ids` of this column's board onto the clipboard: their pictures as one
    /// picture, laid out as on the board; without pictures, their text in reading order.
    fn copy_items(&mut self, ids: &[String]) {
        let dir = self.dir();
        let (mut pics, mut texts) = (Vec::new(), Vec::new());
        for it in self
            .cur_ref()
            .items
            .iter()
            .filter(|it| ids.contains(&it.id))
        {
            let r = Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
            match &it.what {
                What::Image => pics.push((
                    Rect::from_min_max(r.min + Vec2::Y * BAR, r.max),
                    it.id.clone(),
                )),
                What::Text { text, .. } | What::Shape { text, .. } => {
                    texts.push((r.min, text.clone()))
                }
                What::Link { url } => texts.push((r.min, url.clone())),
                What::File { name } => texts.push((r.min, name.clone())),
            }
        }
        if pics.is_empty() {
            texts.sort_by(|a, b| a.0.y.total_cmp(&b.0.y).then(a.0.x.total_cmp(&b.0.x)));
            let all: Vec<String> = texts
                .into_iter()
                .map(|t| t.1)
                .filter(|t| !t.trim().is_empty())
                .collect();
            if !all.is_empty() {
                self.copy_out(Clip::Text(all.join("\n\n")));
            }
            return;
        }
        let mut read = Vec::new();
        for (r, id) in pics {
            match read_picture(&dir, &id) {
                Ok(img) => read.push((r, img)),
                Err(e) => {
                    self.info = Some((format!("Picture not copied: {e}"), Instant::now()));
                    return;
                }
            }
        }
        let img = match read.len() {
            1 => read.remove(0).1,
            _ => compose(&read),
        };
        self.copy_out(Clip::Picture(img));
        if !texts.is_empty() {
            self.info = Some((
                "Copied the pictures only: the clipboard holds a picture or text, not both"
                    .to_owned(),
                Instant::now(),
            ));
        }
    }

    /// Every board that changed, on disk.
    fn save_now(&mut self) -> bool {
        if self.lock.is_none() {
            return true;
        }
        let mut done = Ok(());
        for (f, t) in &mut self.open {
            if t.board != t.saved {
                match store::save_json(&topics_dir().join(f).join("board.json"), &t.board) {
                    Ok(()) => t.saved = t.board.clone(),
                    Err(e) => done = Err(e),
                }
            }
        }
        if self.board != self.saved {
            match store::save_json(&board_path(), &self.board) {
                Ok(()) => self.saved = self.board.clone(),
                Err(e) => done = Err(e),
            }
        }
        match done {
            Ok(()) => {
                self.dirty_since = None;
                true
            }
            Err(e) => {
                elog!("nero-notes: saving the board failed: {e}");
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
            self.forget_history();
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
                    elog!("nero-notes: cannot reopen the board: {e}");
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
        if matches!(what, What::Text { .. } | What::Shape { .. }) {
            self.focus = Some((self.at, id.clone()));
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
            group: None,
        });
        if b.sorted {
            lay_out_by_date(&mut b.items, b.sort_down);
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
                    let img = decode_picture(&b).map_err(std::io::Error::other)?;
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
                            url: file_url(&path),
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

    /// Ctrl+V and dropped files, into the column under the mouse. Text pasted into a
    /// card stays there.
    fn take_input(&mut self, ctx: &egui::Context) {
        self.at = self.active;
        if history::new_action(ctx) {
            self.commit_steps();
        }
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
            // a click ends a square's selection, not one on its menu (Copy is there)
            if !egui::Popup::is_any_open(ctx) {
                self.picked = None;
            }
        }
        for e in events {
            match e {
                egui::Event::Copy if !typing => {
                    if let Some((col, ids)) = self.picked.clone()
                        && col < self.board.panes.len()
                    {
                        self.at = col;
                        self.copy_items(&ids);
                        self.at = self.active;
                    }
                }
                egui::Event::PasteImage(img) => {
                    let raw: Vec<u8> = img
                        .pixels()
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
                && let Ok(img) = decode_picture(&bytes)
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

    /// The topic list of column `at`, and the name field of a new topic.
    fn topic_picker(&mut self, ui: &mut egui::Ui, width: f32) {
        if let Some((k, name, rename)) = &mut self.naming
            && *k == self.at
        {
            let rename = *rename;
            let t = ui.add(
                egui::TextEdit::singleline(name)
                    .hint_text("Topic name")
                    .desired_width(width - 10.0),
            );
            // the field keeps the keyboard until the topic is made or cancelled
            t.request_focus();
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            let name = name.clone();
            let tip = if rename { "Rename" } else { "Make the topic" };
            if (enter || icon(ui, "✔", tip).clicked()) && !name.trim().is_empty() {
                self.naming = None;
                if rename {
                    self.rename_topic(&name);
                } else {
                    self.new_topic(&name);
                }
            } else if icon(ui, "✖", "Cancel").clicked()
                || ui.input(|i| i.key_pressed(egui::Key::Escape))
            {
                self.naming = None;
            }
            return;
        }
        let here = self.board.panes[self.at].topic.clone();
        let b = self.cur_ref();
        let shown = match &here {
            Some(_) => format!("{}{}", b.name, if b.finished { " ✔" } else { "" }),
            None => "Board".to_owned(),
        };
        let mut pick: Option<Option<String>> = None;
        let (mut naming, mut renaming) = (false, false);
        egui::ComboBox::from_id_salt("board-topic")
            .selected_text(RichText::new(shown).strong())
            .width(width)
            .show_ui(ui, |ui| {
                if ui.selectable_label(here.is_none(), "Board").clicked() {
                    pick = Some(None);
                }
                for (folder, name, done) in &self.topics {
                    let on = here.as_ref() == Some(folder);
                    let label = format!("{name}{}", if *done { " ✔" } else { "" });
                    if ui.selectable_label(on, label).clicked() {
                        pick = Some(Some(folder.clone()));
                    }
                }
                ui.separator();
                naming = ui.button("+ New topic…").clicked();
                renaming = here.is_some() && ui.button("✏ Rename…").clicked();
            });
        if naming {
            self.naming = Some((self.at, String::new(), false));
        }
        if renaming {
            self.naming = Some((self.at, self.cur_ref().name.clone(), true));
        }
        if let Some(p) = pick {
            self.switch(p);
        }
    }

    /// The bar of column `at`; `corner`: the one at the top right, which also has the
    /// window's own buttons. A new split picked there.
    fn header(&mut self, ui: &mut egui::Ui, corner: bool) -> Option<(usize, bool)> {
        let mut resize = None;
        egui::Panel::top("board-header")
            .exact_size(30.0)
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_gray(40))
                    .inner_margin(egui::Margin::symmetric(6, 2)),
            )
            .show(ui, |ui| {
                // a narrow column: icons only; a very narrow one: its actions in a menu
                let w = ui.available_width();
                let (narrow, tight) = (w < 640.0, w < 420.0);
                ui.horizontal_centered(|ui| {
                    self.topic_picker(ui, if tight { 80.0 } else if narrow { 110.0 } else { 170.0 });
                    if tight {
                        ui.menu_button(RichText::new("…").size(15.0), |ui| self.actions(ui, /* short = */ false, /* menu = */ true))
                            .response
                            .on_hover_text("New card, show everything, by date, PDF");
                    } else {
                        self.actions(ui, narrow, /* menu = */ false);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if corner {
                            if icon(ui, "—", "Hide (the Board switch in the eye's menu brings it back)").clicked() {
                                self.close(ui.ctx(), /* hidden = */ true);
                            }
                            resize = self.split_picker(ui, narrow);
                        }
                        let rest = ui.available_rect_before_wrap();
                        let drag = ui.allocate_rect(rest, Sense::click_and_drag());
                        if corner && !narrow {
                            ui.put(
                                rest,
                                egui::Label::new(
                                    RichText::new("click: paste there · Ctrl+V or drop: pictures, files, links, text · double-click: text card · select text or Shift+drag: copy · Ctrl+click cards: a group, Ctrl+drag moves it · right-click: menu · drag: pan · wheel: scroll · Ctrl+wheel: zoom")
                                        .small()
                                        .color(Color32::from_gray(150)),
                                )
                                .truncate()
                                .selectable(false),
                            );
                        }
                        if drag.drag_started() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
                        }
                        if drag.double_clicked() {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!self.board.maximized));
                        }
                    });
                });
            });
        resize
    }

    /// New card, show everything, by date (and which way), Finish: as icons (`short`),
    /// with words, or as the items of a menu (`menu`), which closes after a pick.
    fn actions(&mut self, ui: &mut egui::Ui, short: bool, menu: bool) {
        let words = |icon: &str, text: &str| {
            if menu {
                format!("{icon} {text}")
            } else {
                icon.to_owned()
            }
        };
        let mut picked = false;
        if icon(ui, &words("+", "New text card"), "New text card").clicked() {
            let now = Some((dated::now(), "made"));
            self.add(
                What::Text {
                    text: String::new(),
                    color: 0,
                },
                [240.0, 160.0],
                None,
                now,
            );
            picked = true;
        }
        if icon(ui, &words("🏠", "Show everything"), "Show everything").clicked() {
            self.show_all();
            picked = true;
        }
        let (sorted, down) = (self.cur_ref().sorted, self.cur_ref().sort_down);
        if ui
            .selectable_label(
                sorted,
                RichText::new(if short { "📅" } else { "📅 By date" }).size(13.0),
            )
            .on_hover_text(if sorted {
                "Back to your own layout"
            } else {
                "Lay everything out by date (your own layout is kept)"
            })
            .clicked()
        {
            self.toggle_sorted();
            picked = true;
        }
        let (way, tip) = if down {
            (
                words("⬇", "Top to bottom"),
                "By date top to bottom; click: in rows",
            )
        } else {
            (
                words("➡", "In rows"),
                "By date in rows; click: top to bottom",
            )
        };
        if sorted && icon(ui, &way, tip).clicked() {
            self.set_sort_down(!down);
            picked = true;
        }
        if ui
            .selectable_label(
                self.draw.open,
                RichText::new(if short { "✏" } else { "✏ Draw" }).size(13.0),
            )
            .on_hover_text("Drawing panel: diagram shapes, colours, fonts")
            .clicked()
        {
            self.draw.open = !self.draw.open;
            if self.draw.open && self.draw.names.is_empty() {
                self.draw.names = system_fonts();
            }
            picked = true;
        }
        let busy = self.export.is_some() || self.shot.is_some();
        if ui
            .add_enabled(
                !busy,
                egui::Button::new(
                    RichText::new(if short { "📄" } else { "📄 Finish: PDF" }).size(13.0),
                )
                .frame(false),
            )
            .on_hover_text("Everything by date into a PDF, in Documents/Nero topics")
            .clicked()
        {
            self.finish(ui.ctx());
            picked = true;
        }
        if menu && picked {
            ui.close();
        }
    }

    /// How many columns, and side by side or stacked: the one picked.
    fn split_picker(&mut self, ui: &mut egui::Ui, short: bool) -> Option<(usize, bool)> {
        let (n, stacked) = (self.board.panes.len(), self.board.stacked);
        let what = |k: usize, stacked: bool| match (k, stacked) {
            (1, _) => "1 board".to_owned(),
            (k, false) => format!("{k} columns"),
            (k, true) => format!("{k} rows"),
        };
        let mut pick = None;
        egui::ComboBox::from_id_salt("board-split")
            .selected_text(if short { n.to_string() } else { what(n, stacked) })
            .width(if short { 30.0 } else { 90.0 })
            .show_ui(ui, |ui| {
                for k in 1..=MAX_PANES {
                    if ui.selectable_label(k == n, what(k, stacked)).clicked() {
                        pick = Some((k, stacked));
                    }
                }
                ui.separator();
                if ui.selectable_label(!stacked, "Side by side").clicked() {
                    pick = Some((n, false));
                }
                if ui.selectable_label(stacked, "Stacked").clicked() {
                    pick = Some((n, true));
                }
            })
            .response
            .on_hover_text("Split the board: each part shows its own topic; the wheel scrolls the one under the mouse");
        pick
    }

    /// Every column: its bar and its canvas, all the same size, a line between them.
    fn panes(&mut self, ui: &mut egui::Ui) {
        let all = ui.available_rect_before_wrap();
        let n = self.board.panes.len();
        let rects = split(all, n, self.board.stacked, 2.0);
        if let Some(k) = ui
            .ctx()
            .pointer_hover_pos()
            .and_then(|p| rects.iter().position(|r| r.contains(p)))
        {
            self.active = k;
            if ui.input(|i| i.pointer.primary_pressed()) {
                self.draw.col = k;
            }
        }
        // shows in the gaps: the line between the columns
        ui.painter()
            .rect_filled(all, CornerRadius::ZERO, Color32::from_gray(70));
        // the top right one has the window's buttons
        let corner = if self.board.stacked { 0 } else { n - 1 };
        // the columns change once all of them are drawn
        let mut resize = None;
        for (k, r) in rects.into_iter().enumerate() {
            self.at = k;
            ui.scope_builder(
                egui::UiBuilder::new()
                    .id_salt(("board-pane", k))
                    .max_rect(r),
                |ui| {
                    resize = resize.or(self.header(ui, k == corner));
                    self.canvas(ui);
                },
            );
        }
        if let Some((k, s)) = resize {
            self.set_panes(k, s);
        }
        self.at = self.active;
    }

    fn canvas(&mut self, ui: &mut egui::Ui) {
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(Color32::from_gray(24)))
            .show(ui, |ui| {
                let outer = ui.available_rect_before_wrap();
                let here = self.at == self.active;
                let mut view = match self.board.panes[self.at].view.or(self.cur_ref().view) {
                    Some(v) => Rect::from_min_max(Pos2::new(v[0], v[1]), Pos2::new(v[2], v[3])),
                    None => self.fit_all(outer.size()),
                };
                let mut deleted = None;
                let mut to_front = None;
                let shift = ui.input(|i| i.modifiers.shift);
                let banding = self.band.is_some_and(|b| b.0 == self.at);
                let mut band = None;
                // shortcut: "infinite" is 1/50x to 50x; floats lose detail far beyond that anyway
                let scene = egui::Scene::new()
                    .zoom_range(0.02..=50.0)
                    .max_inner_size(Vec2::splat(1.0e7))
                    // Shift + drag draws a selection square: no pan then
                    .drag_pan_buttons(if shift || banding {
                        egui::DragPanButtons::empty()
                    } else {
                        egui::DragPanButtons::all()
                    });
                let resp = scene.show(ui, &mut view, |ui| {
                    let from_global = ui.ctx().layer_transform_from_global(ui.layer_id());
                    let to_scene = |p: Pos2| from_global.map_or(p, |t| t * p);
                    if here {
                        self.drop_at = ui
                            .ctx()
                            .pointer_hover_pos()
                            .filter(|p| outer.contains(*p))
                            .map_or_else(|| to_scene(outer.center()), to_scene);
                    }
                    // marks as wide on screen at every zoom
                    let px = from_global.map_or(1.0, |t| t.scaling);
                    // being taken for a PDF: no dots, no selection marks
                    let bare = self.shot.as_ref().is_some_and(|s| s.col == self.at);
                    if !bare {
                        grid(ui, to_scene(outer.min), to_scene(outer.max), px);
                    }
                    // only the cards in view (and one held by the mouse) are laid out and drawn
                    let seen = ui.clip_rect().expand(40.0);
                    let mut redated = false;
                    for i in 0..self.cur_ref().items.len() {
                        let it = &self.cur_ref().items[i];
                        let r = Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
                        let id = card_id(self.at, &it.id);
                        if !seen.intersects(r)
                            && !ui.ctx().is_being_dragged(id.with("bar"))
                            && !ui.ctx().is_being_dragged(id.with("grip"))
                            // a half-typed date is put right when its field is left
                            && !ui.memory(|m| m.has_focus(id.with("date")))
                        {
                            continue;
                        }
                        // its group's colour around it; the group Ctrl+clicks add to: thicker
                        if let Some(g) = it.group
                            && !bare
                        {
                            let [cr, cg, cb] = group_color(g);
                            let next = self.grouping.is_some_and(|x| x.0 == self.at && x.1 == g);
                            ui.painter().rect_stroke(
                                r,
                                CornerRadius::same(4),
                                Stroke::new(
                                    if next { 5.0 } else { 3.0 } * px,
                                    Color32::from_rgb(cr, cg, cb),
                                ),
                                egui::StrokeKind::Outside,
                            );
                        }
                        match self.item_ui(ui, i) {
                            ItemAct::None => {}
                            ItemAct::Delete => deleted = Some(i),
                            ItemAct::Front => to_front = Some(i),
                            ItemAct::Redated => redated = true,
                        }
                    }
                    if redated && self.cur_ref().sorted {
                        let b = self.cur();
                        lay_out_by_date(&mut b.items, b.sort_down);
                    }
                    // the square and what it caught
                    let blue = Color32::from_rgb(90, 160, 255);
                    if let Some((col, ids)) = &self.picked
                        && *col == self.at
                        && !bare
                    {
                        for it in self
                            .cur_ref()
                            .items
                            .iter()
                            .filter(|it| ids.contains(&it.id))
                        {
                            ui.painter().rect_stroke(
                                Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size)),
                                CornerRadius::same(4),
                                Stroke::new(2.5 * px, blue),
                                egui::StrokeKind::Outside,
                            );
                        }
                    }
                    if banding
                        && let Some((_, start)) = self.band
                        && let Some(now) = ui.ctx().pointer_latest_pos()
                    {
                        let r = Rect::from_two_pos(to_scene(start), to_scene(now));
                        ui.painter().rect(
                            r,
                            CornerRadius::ZERO,
                            blue.gamma_multiply(0.15),
                            Stroke::new(px, blue),
                            egui::StrokeKind::Inside,
                        );
                        band = Some(r);
                    }
                    if bare {
                        let shapes = self
                            .cur_ref()
                            .items
                            .iter()
                            .filter(|it| matches!(it.what, What::Shape { .. }))
                            .map(|it| Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size)))
                            .reduce(|a, b| a.union(b));
                        if let (Some(s), Some(r)) = (&mut self.shot, shapes) {
                            let r = from_global.map_or(r, |t| t.inverse().mul_rect(r));
                            s.rect = Some(r.expand(8.0).intersect(outer));
                        }
                    }
                });
                if resp.response.drag_started_by(egui::PointerButton::Primary) && shift {
                    self.band = ui.input(|i| i.pointer.press_origin()).map(|p| (self.at, p));
                }
                // let go: what the square touches is selected, and on the clipboard
                if banding && !ui.input(|i| i.pointer.primary_down()) {
                    self.band = None;
                    if let Some(r) = band {
                        let ids: Vec<String> = self
                            .cur_ref()
                            .items
                            .iter()
                            .filter(|it| {
                                r.intersects(Rect::from_min_size(
                                    Pos2::from(it.pos),
                                    Vec2::from(it.size),
                                ))
                            })
                            .map(|it| it.id.clone())
                            .collect();
                        if !ids.is_empty() {
                            self.copy_items(&ids);
                            self.picked = Some((self.at, ids));
                        }
                    }
                }
                if resp.response.secondary_clicked() {
                    self.menu_at = self.drop_at;
                }
                resp.response.context_menu(|ui| self.canvas_menu(ui));
                let on_item = |p: Pos2| {
                    self.cur_ref().items.iter().any(|it| {
                        Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size)).contains(p)
                    })
                };
                // Ctrl: a click meant for a card (a group) never pastes
                let ctrl = ui.input(|i| i.modifiers.command);
                if resp.response.clicked()
                    && !ctrl
                    && !self.pressed_typing
                    && !on_item(self.drop_at)
                {
                    self.click_at = Some((Instant::now(), self.drop_at, self.at));
                }
                if resp.response.clicked() {
                    self.draw.picked = None;
                    // a card body that takes no clicks (a picture) groups as its bar does
                    let p = self.drop_at;
                    let hit = self.cur_ref().items.iter().rposition(|it| {
                        !matches!(it.what, What::Shape { .. })
                            && Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size))
                                .contains(p)
                    });
                    match hit {
                        Some(i) => self.group_click(i, ctrl),
                        None => self.grouping = None,
                    }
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
                    // the change just before (a word typed in the shape) is its own step
                    self.commit_steps();
                    let it = self.cur().items.remove(i);
                    // the board without it is on disk before its file goes, so a crash in
                    // between never leaves a "picture missing" card; not saved: it stays
                    if !self.save_now() {
                        self.cur().items.insert(i, it);
                    } else {
                        let key = self.board.panes[self.at].topic.clone();
                        self.orphan(&key, it.clone());
                        self.deleted = Some(Deleted {
                            key,
                            at: i,
                            it,
                            when: Instant::now(),
                        });
                    }
                }
                // this column's view; the board keeps it too, to open there next time
                let v = Some([view.min.x, view.min.y, view.max.x, view.max.y]);
                self.board.panes[self.at].view = v;
                self.cur().view = v;
            });
    }

    /// The right-click menu of empty canvas, and of pictures (they take no clicks).
    fn canvas_menu(&mut self, ui: &mut egui::Ui) {
        let at = self.menu_at;
        let pic = self.cur_ref().items.iter().rev().find(|it| {
            matches!(it.what, What::Image)
                && Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size)).contains(at)
        });
        if let Some(id) = pic.map(|it| it.id.clone())
            && ui.button("Copy picture").clicked()
        {
            self.copy_items(&[id]);
        }
        if let Some((col, ids)) = self.picked.clone()
            && col == self.at
            && ui.button("Copy selection").clicked()
        {
            self.copy_items(&ids);
        }
        if ui.button("Paste here").clicked() {
            // asked for: also what a click pasted already
            self.clicked_last = None;
            self.paste_clipboard(at);
        }
        if ui.button("New text card").clicked() {
            self.drop_at = at;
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
        if matches!(self.cur_ref().items[i].what, What::Shape { .. }) {
            return self.shape_ui(ui, i);
        }
        let mut act = ItemAct::None;
        let dir = self.dir();
        let at = self.at;
        let item_id = self.cur_ref().items[i].id.clone();
        let tex = match &self.cur_ref().items[i].what {
            What::Image => Some(self.texture(&item_id)),
            _ => None,
        };
        let focus = self
            .focus
            .take_if(|(k, f)| *k == at && *f == item_id)
            .is_some();
        let selected = self.selected;
        // the clipboard side, once the card is let go: what to copy, Paste asked
        let (mut copy, mut paste, mut new_sel) = (None, false, None);
        let mut failed: Option<String> = None;
        let it = &mut self.cur().items[i];
        let id = card_id(at, &it.id);
        let rect = Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
        let (paper, header) = match &it.what {
            What::Text { color, .. } => theme::NOTE_COLORS[color % theme::NOTE_COLORS.len()],
            What::Link { .. } | What::File { .. } | What::Shape { .. } => (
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
        let ctrl = ui.input(|i| i.modifiers.command);
        // Ctrl held as the drag starts: the card's whole group goes along
        let whole = id.with("whole");
        if drag.drag_started() {
            ui.data_mut(|m| m.insert_temp(whole, ctrl && it.group.is_some()));
        }
        if drag.drag_started() || drag.clicked() {
            act = ItemAct::Front;
        }
        let mut moved = None;
        if drag.dragged() {
            let d = drag.drag_delta();
            if ui.data(|m| m.get_temp::<bool>(whole)).unwrap_or(false) {
                moved = it.group.map(|g| (g, d));
            } else {
                it.pos = [it.pos[0] + d.x, it.pos[1] + d.y];
            }
        }
        // a click on the bar, with Ctrl or not; a Ctrl+click on its date, text or link
        // too: Ctrl+click anywhere on the card groups it
        let mut group_hit = drag.clicked().then_some(ctrl);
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
            if d.clicked() && ctrl {
                d.surrender_focus();
                group_hit = Some(true);
            }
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
                let tid = id.with("text");
                // egui moves the cursor on any press: a right click keeps the selection
                // its menu is for
                let kept = ui
                    .input(|i| i.pointer.secondary_pressed())
                    .then(|| text_range(ui.ctx(), tid))
                    .flatten();
                let t = ui.put(
                    body.shrink(6.0),
                    egui::TextEdit::multiline(text)
                        .id(tid)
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
                if t.clicked() && ctrl {
                    t.surrender_focus();
                    group_hit = Some(true);
                }
                if let Some(r) = kept
                    && t.hovered()
                {
                    set_text_range(ui.ctx(), tid, r);
                    ui.data_mut(|d| d.insert_temp(tid.with("menu"), r));
                } else if t.has_focus() && !ui.input(|i| i.pointer.primary_down()) {
                    // selected (mouse or keys): on the clipboard at once, as in a terminal
                    match text_range(ui.ctx(), tid).filter(|r| !r.is_empty()) {
                        Some(r) => {
                            let s = r.as_sorted_char_range();
                            let key = Some((tid, s.start.0, s.end.0));
                            if selected != key {
                                new_sel = Some(key);
                                copy = Some(r.slice_str(text).to_owned());
                            }
                        }
                        None => new_sel = Some(None),
                    }
                } else if t.hovered() && ui.input(|i| i.pointer.primary_pressed()) {
                    // a new press: the same text selected again goes on the clipboard again
                    new_sel = Some(None);
                }
                t.context_menu(|ui| text_menu(ui, tid, text, &mut copy, &mut paste));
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
                l.context_menu(|ui| {
                    if ui.button("Copy link").clicked() {
                        copy = Some(url.clone());
                    }
                });
                if l.on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text("Open")
                    .clicked()
                {
                    if ctrl {
                        group_hit = Some(true);
                    } else {
                        failed = open(url).err();
                    }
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
                    if ctrl {
                        group_hit = Some(true);
                    } else {
                        failed = open_copy(&file_path(&dir, &it.id), name).err();
                    }
                }
            }
            What::Image => match tex {
                Some(Pic::Ready(t)) => {
                    ui.put(body, egui::Image::new(&t).fit_to_exact_size(body.size()));
                }
                Some(Pic::Loading) => {}
                _ => {
                    ui.put(body, egui::Label::new("⚠ picture missing"));
                }
            },
            What::Shape { .. } => {}
        }

        grip(ui, it, id);
        if let Some((g, d)) = moved {
            for x in self.cur().items.iter_mut().filter(|x| x.group == Some(g)) {
                x.pos = [x.pos[0] + d.x, x.pos[1] + d.y];
            }
        }
        if let Some(ctrl) = group_hit {
            self.group_click(i, ctrl);
        }
        if let Some(k) = new_sel {
            self.selected = k;
        }
        if let Some(c) = copy {
            self.copy_out(Clip::Text(c));
        }
        if paste {
            self.paste_into(ui.ctx(), i, id.with("text"));
        }
        if let Some(e) = failed {
            elog!("nero-notes: {e}");
            self.info = Some((e, Instant::now()));
        }
        act
    }

    /// Diagram shape `i`: drag it to move it, click it to give it the drawing panel's
    /// picks, double-click it to write in it; its × or Delete removes it.
    fn shape_ui(&mut self, ui: &mut egui::Ui, i: usize) -> ItemAct {
        let at = self.at;
        let (item_id, font) = match &self.cur_ref().items[i] {
            Item {
                id,
                what: What::Shape { font, .. },
                ..
            } => (id.clone(), font.clone()),
            _ => return ItemAct::None,
        };
        let family = self.family(ui.ctx(), &font);
        let focus = self
            .focus
            .take_if(|(k, f)| *k == at && *f == item_id)
            .is_some();
        let picked = self
            .draw
            .picked
            .as_ref()
            .is_some_and(|(k, f)| *k == at && *f == item_id);
        // being taken for a PDF: the shapes alone, no marks or hints
        let bare = self.shot.as_ref().is_some_and(|s| s.col == at);
        let id = card_id(at, &item_id);
        let tid = id.with("text");
        let px = ui
            .ctx()
            .layer_transform_from_global(ui.layer_id())
            .map_or(1.0, |t| t.scaling);
        let mut act = ItemAct::None;
        // an outline round some cards leaves them their clicks
        let over_card = ui
            .ctx()
            .pointer_hover_pos()
            .map(|p| {
                ui.ctx()
                    .layer_transform_from_global(ui.layer_id())
                    .map_or(p, |t| t * p)
            })
            .is_some_and(|p| card_inside(&self.cur_ref().items, i, p));
        let sense = if over_card && !ui.ctx().is_being_dragged(id.with("bar")) {
            Sense::hover()
        } else {
            Sense::click_and_drag()
        };
        let it = &mut self.cur().items[i];
        let rect = Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
        let body = ui.interact(rect, id.with("bar"), sense);
        if body.drag_started() || body.clicked() {
            act = ItemAct::Front;
        }
        if body.dragged() {
            let d = body.drag_delta();
            it.pos = [it.pos[0] + d.x, it.pos[1] + d.y];
            // a sort leaves shapes where they are: this is its own spot, sorted or not
            if it.free.is_some() {
                it.free = Some(it.pos);
            }
        }
        let start = focus || body.double_clicked();
        let editing = start || ui.memory(|m| m.has_focus(tid));
        let What::Shape {
            text,
            look,
            color,
            text_size,
            ..
        } = &mut it.what
        else {
            return act;
        };
        let c = Color32::from_rgb(color[0], color[1], color[2]);
        paint_shape(ui.painter(), rect, *look, c, 2.0);
        let ink = ink_on(*look, c);
        let inner = shape_text_rect(rect, *look);
        let font_id = egui::FontId::new(*text_size, family);
        if editing {
            let t = ui.put(
                inner,
                egui::TextEdit::multiline(text)
                    .id(tid)
                    .frame(egui::Frame::NONE)
                    .font(font_id)
                    .text_color(ink)
                    .align(egui::Align2::CENTER_CENTER)
                    .desired_width(inner.width()),
            );
            if start {
                t.request_focus();
            }
        } else {
            let (shown, ink) = match (text.is_empty(), bare) {
                (false, _) => (text.as_str(), ink),
                (true, false) => ("double-click to write", ink.gamma_multiply(0.45)),
                (true, true) => ("", ink),
            };
            let mut job =
                egui::text::LayoutJob::simple(shown.to_owned(), font_id, ink, inner.width());
            job.halign = egui::Align::Center;
            let g = ui.painter().layout_job(job);
            let to = inner.center() - g.rect.center().to_vec2();
            ui.painter()
                .with_clip_rect(rect.intersect(ui.clip_rect()))
                .galley(to, g, ink);
        }
        if !bare {
            if picked {
                ui.painter().rect_stroke(
                    rect.expand(4.0 * px),
                    CornerRadius::same(6),
                    Stroke::new(1.5 * px, Color32::from_rgb(90, 160, 255)),
                    egui::StrokeKind::Outside,
                );
            }
            if picked || ui.rect_contains_pointer(rect.expand(14.0)) {
                let x = Rect::from_center_size(rect.right_top(), Vec2::splat(18.0));
                if ui
                    .put(x, egui::Button::new("×").corner_radius(9))
                    .on_hover_text("Remove from the board")
                    .clicked()
                {
                    return ItemAct::Delete;
                }
                grip(ui, it, id);
            }
        }
        if picked
            && !editing
            && ui.input(|i| i.key_pressed(egui::Key::Delete))
            && ui.memory(|m| m.focused().is_none())
        {
            act = ItemAct::Delete;
        }
        // clicked: the panel shows its colour, font and size, and its picks go to it
        if body.clicked() || body.drag_started() || start {
            if let What::Shape {
                color,
                font,
                text_size,
                ..
            } = &self.cur_ref().items[i].what
            {
                self.draw.pen = Pen {
                    color: *color,
                    font: font.clone(),
                    size: *text_size,
                };
            }
            self.draw.picked = Some((at, item_id));
        }
        act
    }

    /// The egui family of system font `name` (empty: the board's own). A font is read
    /// and handed to egui on first use, and drawn with from the next pass on; until
    /// then, and when it cannot be read, the board's own stands in.
    fn family(&mut self, ctx: &egui::Context, name: &str) -> egui::FontFamily {
        let key = format!("system:{name}");
        match self.draw.fonts.get(name) {
            _ if name.is_empty() => return egui::FontFamily::Proportional,
            Some(Some((pass, _))) if *pass < self.frames => {
                return egui::FontFamily::Name(key.into());
            }
            Some(_) => return egui::FontFamily::Proportional,
            None => {}
        }
        let font = match load_system_font(name) {
            Ok(f) => Some((self.frames, f)),
            Err(e) => {
                elog!("nero-notes: font {name}: {e}");
                None
            }
        };
        self.draw.fonts.insert(name.to_owned(), font);
        let mut defs = egui::FontDefinitions::default();
        let base = defs
            .families
            .get(&egui::FontFamily::Proportional)
            .cloned()
            .unwrap_or_default();
        for (n, (_, f)) in self
            .draw
            .fonts
            .iter()
            .filter_map(|(n, f)| Some((format!("system:{n}"), f.as_ref()?)))
        {
            defs.font_data
                .insert(n.clone(), std::sync::Arc::new(f.clone()));
            // its glyphs first, then the board's own for what it lacks
            let chain = std::iter::once(n.clone())
                .chain(base.iter().cloned())
                .collect();
            defs.families
                .insert(egui::FontFamily::Name(n.into()), chain);
        }
        ctx.set_fonts(defs);
        ctx.request_repaint();
        egui::FontFamily::Proportional
    }

    /// A new shape `look` in the middle of the column's view, with the panel's picks,
    /// ready to write in.
    fn add_shape(&mut self, look: Look) {
        let size = match look {
            Look::Pill => [170.0, 54.0],
            Look::Ellipse => [170.0, 110.0],
            _ => [180.0, 84.0],
        };
        let pen = self.draw.pen.clone();
        // in the column of the shape picked last, under it, as a flow goes; else in the
        // middle of the column clicked in last (the way to the panel crosses others)
        let below = self.draw.picked.clone().and_then(|(col, id)| {
            self.at = col.min(self.board.panes.len() - 1);
            let last = self.cur_ref().items.iter().find(|it| it.id == id)?;
            let x = last.pos[0] + last.size[0] / 2.0;
            Some(Pos2::new(x, last.pos[1] + last.size[1] + 40.0 + 12.0))
        });
        if below.is_none() {
            self.at = self.draw.col.min(self.board.panes.len() - 1);
        }
        let view = self.board.panes[self.at].view.or(self.cur_ref().view);
        self.drop_at = below.unwrap_or_else(|| {
            view.map_or(self.drop_at, |v| {
                Pos2::new((v[0] + v[2]) / 2.0, (v[1] + v[3]) / 2.0)
            })
        });
        // under the last one can be below the edge: a shape not in view is not drawn, and
        // would never get the keyboard
        if let Some(v) = &mut self.board.panes[self.at].view {
            let at = Pos2::new(self.drop_at.x - size[0] / 2.0, self.drop_at.y - 12.0);
            let r = Rect::from_min_size(at, Vec2::from(size)).expand(20.0);
            let to = scrolled_to(
                Rect::from_min_max(Pos2::new(v[0], v[1]), Pos2::new(v[2], v[3])),
                r,
            );
            *v = [to.min.x, to.min.y, to.max.x, to.max.y];
        }
        self.add(
            What::Shape {
                text: String::new(),
                look,
                color: pen.color,
                font: pen.font,
                text_size: pen.size,
            },
            size,
            None,
            Some((dated::now(), "made")),
        );
    }

    /// The drawing panel, at the left: shapes to add, colours, a system font and a text
    /// size. Its picks go to the next shape and to the shape clicked last.
    fn draw_panel(&mut self, ui: &mut egui::Ui) {
        let before = self.draw.pen.clone();
        let (mut add, mut close) = (None, false);
        let label = |t: &str| RichText::new(t).small().color(Color32::from_gray(170));
        egui::Panel::left("board-draw")
            .exact_size(196.0)
            .resizable(false)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_gray(34))
                    .inner_margin(egui::Margin::same(8)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Draw").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        close = icon(ui, "✖", "Close the drawing panel").clicked();
                    });
                });
                ui.add_space(4.0);
                ui.label(label("Shapes: click to add"));
                let [r, g, b] = self.draw.pen.color;
                let c = Color32::from_rgb(r, g, b);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (look, name) in LOOKS {
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::new(28.0, 20.0), Sense::click());
                        if resp.hovered() {
                            ui.painter().rect_filled(
                                r.expand(2.0),
                                CornerRadius::same(4),
                                Color32::from_gray(70),
                            );
                        }
                        paint_shape(ui.painter(), r.shrink(1.0), look, c, 1.5);
                        if resp.on_hover_text(name).clicked() {
                            add = Some(look);
                        }
                    }
                });
                ui.add_space(6.0);
                ui.label(label("Colour"));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
                    for p in PALETTE {
                        let (r, resp) = ui.allocate_exact_size(Vec2::splat(20.0), Sense::click());
                        // a line round each: the dark ones stand out from the panel
                        ui.painter().rect(
                            r,
                            CornerRadius::same(4),
                            Color32::from_rgb(p[0], p[1], p[2]),
                            Stroke::new(1.0, Color32::from_gray(90)),
                            egui::StrokeKind::Inside,
                        );
                        if self.draw.pen.color == p {
                            ui.painter().rect_stroke(
                                r.expand(2.0),
                                CornerRadius::same(5),
                                Stroke::new(1.5, Color32::WHITE),
                                egui::StrokeKind::Outside,
                            );
                        }
                        if resp.clicked() {
                            self.draw.pen.color = p;
                        }
                    }
                    egui::color_picker::color_edit_button_srgb(ui, &mut self.draw.pen.color)
                        .on_hover_text("Any colour");
                });
                ui.add_space(6.0);
                ui.label(label("Text"));
                ui.add(
                    egui::TextEdit::singleline(&mut self.draw.filter)
                        .hint_text("Search fonts")
                        .desired_width(f32::INFINITY),
                );
                egui::ScrollArea::vertical()
                    .max_height(180.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        let pen = &mut self.draw.pen;
                        if ui
                            .selectable_label(pen.font.is_empty(), "Board font")
                            .clicked()
                        {
                            pen.font.clear();
                        }
                        let f = self.draw.filter.to_lowercase();
                        for name in self
                            .draw
                            .names
                            .iter()
                            .filter(|n| n.to_lowercase().contains(&f))
                        {
                            if ui.selectable_label(*name == pen.font, name).clicked() {
                                pen.font = name.clone();
                            }
                        }
                        if self.draw.names.is_empty() {
                            ui.label(label("No system fonts found (fc-list)"));
                        }
                    });
                ui.horizontal(|ui| {
                    ui.label("Size");
                    ui.add(
                        egui::DragValue::new(&mut self.draw.pen.size)
                            .range(8.0..=96.0)
                            .speed(0.5),
                    );
                });
                let font = self.draw.pen.font.clone();
                let family = self.family(ui.ctx(), &font);
                ui.label(RichText::new("Aa Bb Cc 123").font(egui::FontId::new(20.0, family)));
                ui.add_space(8.0);
                ui.label(label(
                    "Click a shape: it takes these · double-click: write in it · Delete: remove it",
                ));
            });
        if close {
            self.draw.open = false;
        }
        // a pick restyles the shape clicked last
        if self.draw.pen != before
            && let Some((col, id)) = self.draw.picked.clone()
            && col < self.board.panes.len()
        {
            let pen = self.draw.pen.clone();
            let at = std::mem::replace(&mut self.at, col);
            if let Some(What::Shape {
                color,
                font,
                text_size,
                ..
            }) = self
                .cur()
                .items
                .iter_mut()
                .find(|it| it.id == id)
                .map(|it| &mut it.what)
            {
                *color = pen.color;
                *font = pen.font;
                *text_size = pen.size;
            }
            self.at = at;
        }
        if let Some(look) = add {
            let at = self.at;
            self.add_shape(look);
            self.at = at;
        }
    }

    /// The steps of a Finish with a drawing (see `Shot`): once the column was drawn
    /// fitted, the screen is taken, the drawing cut out, the view put back, then the
    /// export; with no picture after 3 s, the export goes on without it.
    fn take_shot(&mut self, ctx: &egui::Context) {
        let frames = self.frames;
        let Some(s) = &mut self.shot else {
            return;
        };
        let mut img = None;
        let done = match &s.got {
            // the info line shows up a pass after Finish: taken once the layout is still
            None if s.rect.is_some() && frames > s.pass + 2 => {
                let (tx, rx) = std::sync::mpsc::channel();
                let c = ctx.clone();
                ctx.request_screenshot(move |i| {
                    // a closed board no longer wants it
                    let _ = tx.send(i);
                    c.request_repaint();
                });
                s.got = Some(rx);
                false
            }
            None => false,
            Some(rx) => match rx.try_recv() {
                Ok(i) => {
                    img = Some(i);
                    true
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => false,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => true,
            },
        } || s.since.elapsed() > Duration::from_secs(3);
        if !done {
            ctx.request_repaint_after(Duration::from_millis(30));
            return;
        }
        let Some(s) = self.shot.take() else {
            return;
        };
        let ppp = ctx.pixels_per_point();
        let pic = img.zip(s.rect).and_then(|(i, r)| crop(&i, r * ppp));
        if s.col >= self.board.panes.len() {
            return;
        }
        self.board.panes[s.col].view = s.view;
        let at = std::mem::replace(&mut self.at, s.col);
        self.export(ctx, pic);
        self.at = at;
    }

    /// Right-click Paste in text card `i` (egui id `tid`): over its selection, or at
    /// its cursor.
    fn paste_into(&mut self, ctx: &egui::Context, i: usize, tid: egui::Id) {
        let Some(clip) = self.clip().and_then(|c| c.get_text().ok()) else {
            return;
        };
        if let What::Text { text, .. } = &mut self.cur().items[i].what {
            let end = text.chars().count();
            let s = menu_sel(ctx, tid, end).unwrap_or(end..end);
            let at = replace_chars(text, s.start, s.end, &clip);
            set_text_range(
                ctx,
                tid,
                egui::text::CCursorRange::one(egui::text::CCursor::new(at)),
            );
            ctx.memory_mut(|m| m.request_focus(tid));
        }
    }

    /// The picture of item `id`: asked of the loader the first time it is in view.
    fn texture(&mut self, id: &str) -> Pic {
        if !self.drawn.contains(id) {
            self.drawn.insert(id.to_owned());
        }
        let dir = self.dir();
        self.textures
            .entry(id.to_owned())
            // lint-allow(result-to-default): a send only fails when the loader thread is gone, and "picture missing" says so
            .or_insert_with(|| match self.loader.ask.send((dir, id.to_owned())) {
                Ok(()) => Pic::Loading,
                Err(_) => Pic::Missing,
            })
            .clone()
    }

    /// Pictures the loader has decoded, onto the graphics card.
    fn take_pictures(&mut self, ctx: &egui::Context) {
        while let Ok((id, img)) = self.loader.got.try_recv() {
            let pic = match img {
                Ok(img) => Pic::Ready(ctx.load_texture(&id, img, egui::TextureOptions::LINEAR)),
                Err(e) => {
                    elog!("nero-notes: board picture {id}: {e}");
                    Pic::Missing
                }
            };
            self.textures.insert(id, pic);
        }
    }
}

/// The egui id of a card in column `at`: the same card can be in two columns.
/// The families in `fc-list --format='%{fontformat}\t%{family[0]}\n'` output that egui
/// can draw (TrueType and OpenType/CFF, not Type 1 or bitmaps), sorted, once each.
fn font_families(out: &str) -> Vec<String> {
    let mut v: Vec<String> = out
        .lines()
        .filter_map(|l| {
            let (format, family) = l.split_once('\t')?;
            (matches!(format, "TrueType" | "CFF") && !family.is_empty()).then(|| family.to_owned())
        })
        .collect();
    v.sort_by_key(|f| f.to_lowercase());
    v.dedup();
    v
}

fn system_fonts() -> Vec<String> {
    match std::process::Command::new("fc-list")
        .arg("--format=%{fontformat}\t%{family[0]}\n")
        .output()
    {
        Ok(o) => font_families(&String::from_utf8_lossy(&o.stdout)),
        Err(e) => {
            elog!("nero-notes: no font list (fc-list): {e}");
            Vec::new()
        }
    }
}

/// `family` in a fontconfig pattern: `\`, `-`, `:` and `,` are its syntax.
fn fc_escape(family: &str) -> String {
    family
        .chars()
        .flat_map(|c| {
            matches!(c, '\\' | '-' | ':' | ',')
                .then_some('\\')
                .into_iter()
                .chain([c])
        })
        .collect()
}

/// System font `family`, its regular face (through fontconfig), checked the way egui
/// reads it: egui stops the program on a font it cannot read.
fn load_system_font(family: &str) -> Result<egui::FontData, String> {
    let out = std::process::Command::new("fc-match")
        .arg("--format=%{file}\n%{index}\n%{family}")
        .arg(format!("{}:style=Regular", fc_escape(family)))
        .output()
        // lint-allow(flattened-error): the error is the text shown or logged, so no typed source is kept
        .map_err(|e| format!("fc-match: {e}"))?;
    let out = String::from_utf8_lossy(&out.stdout);
    let mut l = out.lines();
    let (file, index, names) = (
        l.next().unwrap_or(""),
        l.next().unwrap_or(""),
        l.next().unwrap_or(""),
    );
    // for a family it does not have, fontconfig answers with another one
    if !names.split(',').any(|n| n == family) {
        return Err("not installed".to_owned());
    }
    let index: u32 = index
        .parse()
        .map_err(|_| format!("odd face index {index:?}"))?;
    // lint-allow(flattened-error): the error is the text shown or logged, so no typed source is kept
    let bytes = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
    // lint-allow(flattened-error): the error is the text shown or logged, so no typed source is kept
    skrifa::FontRef::from_index(&bytes, index).map_err(|e| format!("{file}: {e}"))?;
    Ok(egui::FontData::from_blob(std::sync::Arc::new(bytes), index))
}

/// A diagram shape's outline (`r`) in colour `c`; `line`: an outline's width.
fn paint_shape(p: &egui::Painter, r: Rect, look: Look, c: Color32, line: f32) {
    let round = |k: f32| CornerRadius::same(k.min(r.height() / 2.0).min(255.0) as u8);
    // small (the panel's buttons) less round, so a box is not a pill
    let corner = (r.height() * 0.2).min(14.0);
    match look {
        Look::Rounded => {
            p.rect_filled(r, round(corner), c);
        }
        Look::Pill => {
            p.rect_filled(r, round(r.height() / 2.0), c);
        }
        Look::Square => {
            p.rect_filled(r, CornerRadius::same(2), c);
        }
        Look::Outline => {
            p.rect_stroke(
                r,
                round(corner),
                Stroke::new(line, c),
                egui::StrokeKind::Inside,
            );
        }
        Look::Ellipse => {
            p.add(egui::Shape::ellipse_filled(r.center(), r.size() / 2.0, c));
        }
    }
}

/// The text colour on a shape: dark on a light fill, light on a dark one or on the
/// board itself (an outline).
fn ink_on(look: Look, c: Color32) -> Color32 {
    let light = 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32 > 150.0;
    if look != Look::Outline && light {
        Color32::from_gray(25)
    } else {
        Color32::from_gray(240)
    }
}

/// Where a shape's text goes: inside its line, and inside an ellipse's curve.
fn shape_text_rect(r: Rect, look: Look) -> Rect {
    match look {
        // the largest box in an ellipse is 1/√2 of it
        Look::Ellipse => Rect::from_center_size(r.center(), r.size() * 0.707),
        Look::Pill => r.shrink2(Vec2::new(r.height() / 3.0, 6.0)),
        _ => r.shrink(10.0),
    }
}

/// The part `r` (in pixels) of screenshot `img`, as a picture; None when nothing of it
/// is on the screenshot.
fn crop(img: &egui::ColorImage, r: Rect) -> Option<image::RgbaImage> {
    let [w, h] = img.resolution();
    let (x0, y0) = (r.min.x.max(0.0) as usize, r.min.y.max(0.0) as usize);
    let (x1, y1) = (
        (r.max.x.ceil() as usize).min(w),
        (r.max.y.ceil() as usize).min(h),
    );
    if x1 <= x0 || y1 <= y0 {
        return None;
    }
    let mut out = image::RgbaImage::new((x1 - x0) as u32, (y1 - y0) as u32);
    for (x, y, p) in out.enumerate_pixels_mut() {
        let c = img.pixels()[(y0 + y as usize) * w + x0 + x as usize];
        *p = image::Rgba(c.to_srgba_unmultiplied());
    }
    Some(out)
}

/// Is `p` on an item that lies whole inside item `i`, an outline, under it?
fn card_inside(items: &[Item], i: usize, p: Pos2) -> bool {
    let rect = |it: &Item| Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
    let outline = matches!(
        items[i].what,
        What::Shape {
            look: Look::Outline,
            ..
        }
    );
    outline
        && items[..i]
            .iter()
            .map(rect)
            .any(|r| r.contains(p) && rect(&items[i]).contains_rect(r))
}

/// `view` moved just enough to show `r` (its top left corner when it is the bigger one).
fn scrolled_to(view: Rect, r: Rect) -> Rect {
    let by = |lo: f32, hi: f32, a: f32, b: f32| {
        if b > hi {
            (b - hi).min(a - lo)
        } else {
            (a - lo).min(0.0)
        }
    };
    view.translate(Vec2::new(
        by(view.min.x, view.max.x, r.min.x, r.max.x),
        by(view.min.y, view.max.y, r.min.y, r.max.y),
    ))
}

/// The resize grip at the bottom right of item `it`; a picture keeps its shape.
fn grip(ui: &mut egui::Ui, it: &mut Item, id: egui::Id) {
    let rect = Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
    let grip = Rect::from_min_max(rect.max - Vec2::splat(14.0), rect.max);
    let g = ui.interact(grip, id.with("grip"), Sense::drag());
    if g.dragged() {
        let d = g.drag_delta();
        // (a very tall picture's card is narrower than 80 from the start)
        let w = (it.size[0] + d.x).max(80.0_f32.min(it.size[0]));
        let mut h = (it.size[1] + d.y).max(if matches!(it.what, What::Shape { .. }) {
            30.0
        } else {
            50.0
        });
        if matches!(it.what, What::Image) && it.size[0] > 0.0 {
            let ratio = (it.size[1] - BAR) / it.size[0];
            h = w * ratio + BAR;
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
}

fn card_id(at: usize, id: &str) -> egui::Id {
    egui::Id::unique(("board-item", at, id))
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
fn open_copy(stored: &Path, name: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt as _;
    // one folder per stored file: two items with the same name never share a copy
    let dir = open_dir().join(stored.file_stem().unwrap_or_default());
    let out = dir.join(name.replace('/', "_"));
    let done = std::fs::create_dir_all(&dir)
        .and_then(|()| store::read_file(stored))
        .and_then(|b| store::write_atomic(&out, &b))
        // read-only: the copy is never read back and is removed on the next open, so an
        // editor must ask for "Save as" rather than save edits that would be lost
        .and_then(|()| std::fs::set_permissions(&out, std::fs::Permissions::from_mode(0o400)))
        // the plain path: a `#` or `%` in the name breaks a file:// address
        .and_then(|()| store::spawn_reaped(std::process::Command::new("xdg-open").arg(&out)));
    // lint-allow(flattened-error): the error is the text shown or logged, so no typed source is kept
    done.map_err(|e| format!("cannot open {name}: {e}"))
}

/// Dots every 50 canvas points, or 250, 1250, ... when zoomed out, so they stay apart.
/// One mesh of small squares: thousands of circle shapes cost a frame dearly.
/// `px`: a screen point in canvas points (a dot under one pixel is not drawn).
fn grid(ui: &egui::Ui, min: Pos2, max: Pos2, px: f32) {
    // the longer side: a tall narrow column gets no more dots than a wide one
    let span = (max.x - min.x).max(max.y - min.y).max(1.0);
    let mut step = 50.0_f32;
    while span / step > 80.0 {
        step *= 5.0;
    }
    while span / step < 16.0 && step > 1.0 {
        step /= 5.0;
    }
    let dot = Vec2::splat((span / 700.0).max(1.2 * px));
    let c = Color32::from_gray(60);
    let mut mesh = egui::Mesh::default();
    let mut x = (min.x / step).floor() * step;
    while x <= max.x {
        let mut y = (min.y / step).floor() * step;
        while y <= max.y {
            mesh.add_colored_rect(Rect::from_center_size(Pos2::new(x, y), dot), c);
            y += step;
        }
        x += step;
    }
    ui.painter().add(egui::Shape::mesh(mesh));
}

fn open(url: &str) -> Result<(), String> {
    // only what the board itself makes (see `classify`)
    if !["http://", "https://", "file://"]
        .iter()
        .any(|p| url.starts_with(p))
    {
        return Ok(());
    }
    store::spawn_reaped(std::process::Command::new("xdg-open").arg(url))
        // lint-allow(flattened-error): the error is the text shown or logged, so no typed source is kept
        .map_err(|e| format!("cannot open {url}: {e}"))
}

impl eframe::App for BoardApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if crate::quit::requested() && !self.closing {
            self.track_window(ctx);
            self.save_now();
            // a close can end in exit() without on_exit: no step left with a file behind
            self.forget_history();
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
                elog!("nero-notes: window setup failed: {e}");
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.dirty() {
            self.save_now();
        }
        self.forget_history();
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
        // a group made by Ctrl+clicks is done once Ctrl is let go: the next is a new one
        if self.grouping.is_some_and(|g| g.2) && !ctx.input(|i| i.modifiers.command) {
            self.grouping = None;
        }
        self.take_input(&ctx);
        // a card's text field takes Ctrl+Z itself (its own text steps)
        if ctx.memory(|m| m.focused().is_none())
            && let Some(forward) = history::take_key(&ctx)
        {
            let key = self.board.panes[self.active].topic.clone();
            self.step(&ctx, key, forward);
        }
        self.take_pictures(&ctx);
        // a board or topic file found damaged (at start or on opening a topic)
        if let Some(m) = store::take_set_aside() {
            self.info = Some((m, Instant::now()));
        }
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
        // up to 16 MB per picture: those out of view for a while are dropped, and read
        // again (on the loader thread) when they come back
        if self.swept.elapsed() > Duration::from_secs(10) {
            let drawn = std::mem::take(&mut self.drawn);
            self.textures.retain(|id, _| drawn.contains(id));
            self.swept = Instant::now();
            self.sweep_orphans();
        }
        if self
            .deleted
            .as_ref()
            .is_some_and(|d| d.when.elapsed() > UNDO_FOR)
        {
            self.deleted = None;
        }
        if self.deleted.is_some() {
            let mut undo = false;
            egui::Panel::bottom("board-undo").show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Deleted ·").color(Color32::from_gray(220)));
                    undo = ui
                        .link("Undo")
                        .on_hover_text("Puts the card back")
                        .clicked();
                });
            });
            ctx.request_repaint_after(Duration::from_secs(1));
            if undo {
                self.undo_delete();
            }
        }
        if self.draw.open {
            self.draw_panel(ui);
        }
        self.panes(ui);
        self.take_shot(&ctx);
        self.track_steps(&ctx);
        if let Some((t, at, pane)) = self.click_at {
            let wait = ctx.options(|o| o.input_options.max_double_click_delay) as f32 + 0.05;
            if t.elapsed().as_secs_f32() >= wait {
                self.click_at = None;
                // into the column clicked, if it is still there
                if pane < self.board.panes.len() {
                    self.at = pane;
                    self.paste_clipboard(at);
                    self.at = self.active;
                    // the columns are drawn already: show it now, not at the next event
                    ctx.request_repaint();
                }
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
            let since = self.dirty_since.get_or_insert_with(Instant::now).elapsed();
            // not while a mouse button is held or the wheel turns: a save waits on the
            // disk (10-25 ms), which there drops frames; at most 5 s late
            let busy = ctx.input(|i| i.pointer.any_down() || i.time_since_last_scroll() < 0.4);
            if since >= Duration::from_millis(400) && (!busy || since >= Duration::from_secs(5)) {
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
    fn replacing_counts_chars_not_bytes() {
        let mut t = "héllo wörld".to_owned();
        assert_eq!(replace_chars(&mut t, 6, 11, "€"), 7);
        assert_eq!(t, "héllo €");
        // past the end: at the end
        assert_eq!(replace_chars(&mut t, 7, 9, "!"), 8);
        assert_eq!(t, "héllo €!");
        assert_eq!(replace_chars(&mut t, 0, 1, ""), 0);
        assert_eq!(t, "éllo €!");
    }

    #[test]
    fn pictures_are_copied_as_they_lie() {
        let red = image::RgbaImage::from_pixel(20, 10, image::Rgba([255, 0, 0, 255]));
        let blue = image::RgbaImage::from_pixel(10, 10, image::Rgba([0, 0, 255, 255]));
        // red shown at half its size, blue at full size, 10 apart
        let r = Rect::from_min_size(Pos2::new(100.0, 50.0), Vec2::new(10.0, 5.0));
        let b = Rect::from_min_size(Pos2::new(120.0, 50.0), Vec2::new(10.0, 10.0));
        let out = compose(&[(r, red), (b, blue)]);
        // at the sharpest scale (red: 2 pixels a point)
        assert_eq!(out.dimensions(), (60, 20));
        assert_eq!(out.get_pixel(5, 5).0, [255, 0, 0, 255]);
        assert_eq!(out.get_pixel(30, 5).0[3], 0, "between them: clear");
        assert_eq!(out.get_pixel(50, 15).0, [0, 0, 255, 255]);
        // never larger than a stored picture
        let wide = Rect::from_min_size(Pos2::ZERO, Vec2::new(5000.0, 10.0));
        let big = compose(&[
            (wide, image::RgbaImage::new(4000, 8)),
            (b, image::RgbaImage::new(10, 10)),
        ]);
        assert!(big.width() <= MAX_PICTURE && big.height() >= 1);
    }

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
                    group: Some(3),
                },
                Item {
                    id: "b".into(),
                    pos: [0.0, 0.0],
                    size: [9.0, 9.0],
                    what: What::Image,
                    date: String::new(),
                    date_from: String::new(),
                    free: None,
                    group: None,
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
                    group: None,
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
                    group: None,
                },
                Item {
                    what: shape("start", Look::Pill),
                    ..item("e", "", 100.0)
                },
            ],
            view: Some([0.0, 0.0, 10.0, 10.0]),
            auto: true,
            placed_for: Some(("DP-3".into(), 4)),
            name: "Trip".into(),
            topic: Some("Trip".into()),
            sorted: true,
            sort_down: true,
            panes: vec![
                Pane {
                    topic: Some("Trip".into()),
                    view: Some([0.0, 0.0, 5.0, 5.0]),
                },
                Pane::default(),
            ],
            stacked: true,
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
        // one from before columns: one column, on the topic that was open
        let mut old: Board = serde_json::from_str(r#"{"items":[],"topic":"trip"}"#).unwrap();
        assert!(old.panes.is_empty() && !old.stacked && !old.sort_down);
        ensure_panes(&mut old);
        assert_eq!(
            old.panes,
            vec![Pane {
                topic: Some("trip".into()),
                view: None
            }]
        );
        ensure_panes(&mut old);
        assert_eq!(old.panes.len(), 1, "set up once");
    }

    #[test]
    fn columns_and_rows_are_the_same_size() {
        let r = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(1000.0, 600.0));
        for n in 1..=MAX_PANES {
            for stacked in [false, true] {
                let parts = split(r, n, stacked, 2.0);
                assert_eq!(parts.len(), n);
                for p in &parts {
                    assert!(
                        (p.size() - parts[0].size()).length() < 0.01,
                        "{n} {stacked}"
                    );
                }
                // they fill the whole rect, 2 apart
                assert_eq!(parts[0].min, r.min);
                assert!((parts[n - 1].max - r.max).length() < 0.01);
                if stacked {
                    assert_eq!(parts[0].width(), r.width());
                } else {
                    assert_eq!(parts[0].height(), r.height());
                }
                for w in parts.windows(2) {
                    let gap = if stacked {
                        w[1].min.y - w[0].max.y
                    } else {
                        w[1].min.x - w[0].max.x
                    };
                    assert!((gap - 2.0).abs() < 0.01);
                }
            }
        }
    }

    fn shape(text: &str, look: Look) -> What {
        What::Shape {
            text: text.into(),
            look,
            color: PALETTE[1],
            font: "DejaVu Serif".into(),
            text_size: 18.0,
        }
    }

    #[test]
    fn a_new_column_gets_a_name_no_topic_has() {
        let t = |names: &[&str]| -> Vec<(String, String, bool)> {
            names
                .iter()
                .map(|n| (n.to_string(), n.to_string(), false))
                .collect()
        };
        assert_eq!(column_name(&t(&[]), 2), "Column 2");
        assert_eq!(column_name(&t(&["Trip", "Column 3"]), 2), "Column 2");
        assert_eq!(
            column_name(&t(&["Column 2", "Column 2 (2)"]), 2),
            "Column 2 (3)"
        );
    }

    #[test]
    fn undo_across_a_sort_keeps_the_own_layout() {
        let mut b = Board {
            items: vec![item("a", "2026-01-01 00:00", 100.0)],
            ..Default::default()
        };
        b.items[0].pos = [7.0, 9.0];
        let before = b.items.clone();
        // By date
        b.items[0].free = Some(b.items[0].pos);
        b.items[0].pos = [0.0, 0.0];
        b.sorted = true;
        let sorted = b.items.clone();
        // undone: not sorted, or the next card would lay it out by date with nothing kept
        b.items = before;
        sync_sorted(&mut b);
        assert!(!b.sorted);
        // and forward again
        b.items = sorted;
        sync_sorted(&mut b);
        assert!(b.sorted);
        // nothing on it: the flag is the user's
        b.items.clear();
        sync_sorted(&mut b);
        assert!(b.sorted);
    }

    #[test]
    fn a_removed_card_goes_back_where_it_was() {
        let mut b = Board {
            items: vec![
                item("a", "", 10.0),
                item("b", "", 10.0),
                item("c", "", 10.0),
            ],
            ..Default::default()
        };
        b.items[1].pos = [50.0, 60.0];
        let gone = b.items.remove(1);
        put_back(&mut b, 1, gone.clone());
        put_back(&mut b, 1, gone.clone()); // back already: not twice
        let ids: Vec<&str> = b.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, ["a", "b", "c"]);
        // sorted meanwhile: laid out with the rest, its own spot kept
        let gone = b.items.remove(1);
        b.sorted = true;
        put_back(&mut b, 9, gone);
        assert_eq!(b.items[2].free, Some([50.0, 60.0]));
        // removed while sorted, unsorted since: at its own spot
        let gone = b.items.remove(2);
        b.sorted = false;
        put_back(&mut b, 0, gone);
        assert_eq!((b.items[0].pos, b.items[0].free), ([50.0, 60.0], None));
    }

    #[test]
    fn only_files_no_card_has_are_swept() {
        let dir = std::env::temp_dir().join(format!("nero-board-sweep-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(dir.join("board")).unwrap();
        let put = |n: &str| std::fs::write(dir.join("board").join(n), b"x").unwrap();
        let left = || {
            let mut v: Vec<String> = std::fs::read_dir(dir.join("board"))
                .unwrap()
                .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            v.sort();
            v
        };
        let all = ["0123456789ab.png", "aaaaaaaaaaaa.file", "notes.png"];
        all.iter().for_each(|n| put(n));
        std::thread::sleep(Duration::from_millis(20));
        std::fs::write(dir.join("board.json"), b"x").unwrap();
        // no item: it may not be the real board
        sweep_leftovers(&dir, &Board::default()).unwrap();
        assert_eq!(left(), all);
        let b = Board {
            items: vec![item("0123456789ab", "", 10.0)],
            ..Default::default()
        };
        // a damaged copy beside it can hold cards with these files
        let bad = dir.join("board.json.damaged-20261225-000000");
        std::fs::write(&bad, b"x").unwrap();
        sweep_leftovers(&dir, &b).unwrap();
        assert_eq!(left(), all);
        std::fs::remove_file(&bad).unwrap();
        // written after the board file: its card may not be saved yet
        std::thread::sleep(Duration::from_millis(20));
        put("bbbbbbbbbbbb.png");
        sweep_leftovers(&dir, &b).unwrap();
        assert_eq!(
            left(),
            ["0123456789ab.png", "bbbbbbbbbbbb.png", "notes.png"]
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_outline_leaves_the_cards_in_it_their_clicks() {
        let mut card = item("a", "", 100.0);
        (card.pos, card.size) = ([50.0, 50.0], [100.0, 50.0]);
        let mut line = item("b", "", 0.0);
        (line.pos, line.size) = ([0.0, 0.0], [300.0, 200.0]);
        line.what = shape("", Look::Outline);
        let mut items = vec![card, line];
        let (on, off) = (Pos2::new(60.0, 60.0), Pos2::new(10.0, 10.0));
        assert!(card_inside(&items, 1, on));
        assert!(!card_inside(&items, 1, off));
        // drawn on a picture bigger than it: the outline is the one to take
        items[0].size = [400.0, 400.0];
        assert!(!card_inside(&items, 1, on));
        // a filled box covers what is under it
        items[0].size = [100.0, 50.0];
        items[1].what = shape("", Look::Square);
        assert!(!card_inside(&items, 1, on));
    }

    #[test]
    fn the_view_follows_a_new_shape() {
        let r =
            |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(Pos2::new(x, y), Vec2::new(w, h));
        let view = r(0.0, 0.0, 100.0, 100.0);
        assert_eq!(scrolled_to(view, r(10.0, 10.0, 20.0, 20.0)), view);
        assert_eq!(
            scrolled_to(view, r(10.0, 95.0, 20.0, 20.0)),
            r(0.0, 15.0, 100.0, 100.0)
        );
        assert_eq!(
            scrolled_to(view, r(-30.0, 10.0, 20.0, 20.0)),
            r(-30.0, 0.0, 100.0, 100.0)
        );
        // bigger than the view: its top left
        assert_eq!(
            scrolled_to(view, r(50.0, 50.0, 400.0, 400.0)),
            r(50.0, 50.0, 100.0, 100.0)
        );
    }

    #[test]
    fn sorting_leaves_the_drawing_where_it_is() {
        let mut items = vec![
            Item {
                pos: [500.0, 600.0],
                what: shape("a", Look::Rounded),
                ..item("s", "2020-01-01 00:00", 100.0)
            },
            item("t", "2026-01-01 00:00", 100.0),
        ];
        lay_out_by_date(&mut items, false);
        assert_eq!(items[0].pos, [500.0, 600.0]);
        assert_eq!(items[1].pos, [0.0, 0.0], "the card is first by date");
    }

    #[test]
    fn the_font_list_has_what_egui_can_draw_once() {
        let out = "TrueType\tUbuntu\nCFF\tCantarell\nType 1\tNimbus Roman\nTrueType\tUbuntu\nPCF\tFixed\nTrueType\tabyssinica\n";
        assert_eq!(font_families(out), ["abyssinica", "Cantarell", "Ubuntu"]);
        assert_eq!(
            fc_escape("Noto Sans-Mono: a,b\\"),
            "Noto Sans\\-Mono\\: a\\,b\\\\"
        );
    }

    #[test]
    fn an_unreadable_font_is_refused_before_egui_sees_it() {
        assert!(load_system_font("No Such Family Nero Test").is_err());
        // the board's own font through fontconfig, when this machine has it
        if let Ok(f) = load_system_font("DejaVu Sans") {
            assert!(skrifa::FontRef::from_index(f.font.as_ref().as_ref(), f.index).is_ok());
        }
    }

    #[test]
    fn shape_text_is_readable_on_its_colour() {
        assert_eq!(
            ink_on(Look::Rounded, Color32::from_rgb(251, 188, 5)),
            Color32::from_gray(25)
        );
        assert_eq!(
            ink_on(Look::Rounded, Color32::from_rgb(30, 30, 30)),
            Color32::from_gray(240)
        );
        // an outline's text stands on the dark board
        assert_eq!(
            ink_on(Look::Outline, Color32::from_rgb(240, 240, 240)),
            Color32::from_gray(240)
        );
    }

    #[test]
    fn the_drawing_is_cut_out_of_the_screenshot() {
        let mut img = egui::ColorImage::filled([4, 3], Color32::BLACK);
        img.pixels_mut()[4 + 2] = Color32::RED; // x 2, y 1
        let c = crop(
            &img,
            Rect::from_min_max(Pos2::new(1.0, 1.0), Pos2::new(3.0, 9.0)),
        )
        .unwrap();
        assert_eq!(
            (c.width(), c.height()),
            (2, 2),
            "kept inside the screenshot"
        );
        assert_eq!(c.get_pixel(1, 0).0, [255, 0, 0, 255]);
        assert!(
            crop(
                &img,
                Rect::from_min_max(Pos2::new(5.0, 0.0), Pos2::new(9.0, 2.0))
            )
            .is_none()
        );
    }

    #[test]
    fn the_drawing_goes_into_the_pdf_once_or_as_text() {
        let out = std::env::temp_dir().join(format!("nero-board-draw-{}", uuid::Uuid::new_v4()));
        let b = Board {
            name: "Plan".into(),
            items: vec![
                Item {
                    what: shape("<start>", Look::Pill),
                    ..item("s1", "2026-12-01 10:00", 100.0)
                },
                item("t", "2026-12-02 10:00", 100.0),
                Item {
                    what: shape("end", Look::Rounded),
                    ..item("s2", "2026-12-03 10:00", 100.0)
                },
            ],
            ..Default::default()
        };
        let pic = image::RgbaImage::from_pixel(340, 100, image::Rgba([1, 2, 3, 255]));
        let html = export_html(Path::new("/nonexistent"), &b, &out, Some(&pic)).unwrap();
        let h = std::fs::read_to_string(&html).unwrap();
        let png = image::open(out.join("files/drawing.png")).unwrap();
        assert_eq!((png.width(), png.height()), (340, 100));
        assert_eq!(h.matches("files/drawing.png").count(), 1, "one picture");
        assert!(h.contains("width:50%"), "no wider than it is: {h}");
        assert!(!h.contains("&lt;start&gt;") && h.contains("&lt;t&gt;"));
        assert!(h.find("drawing.png").unwrap() < h.find("&lt;t&gt;").unwrap());
        // no picture (the screen could not be taken): the shapes' text
        let html = export_html(Path::new("/nonexistent"), &b, &out, None).unwrap();
        let h = std::fs::read_to_string(&html).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
        assert!(h.contains("&lt;start&gt;") && h.contains("<p>end</p>"));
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
            group: None,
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
        lay_out_by_date(&mut v, false);
        let at = |v: &[Item], id: &str| v.iter().find(|i| i.id == id).unwrap().pos;
        assert_eq!(at(&v, "early"), [0.0, 0.0]);
        assert_eq!(at(&v, "mid"), [930.0, 0.0]);
        assert_eq!(at(&v, "late"), [0.0, 130.0]); // the row is full: next row
        assert_eq!(at(&v, "none"), [930.0, 130.0]);
        // top to bottom: one column, each card under the one before
        lay_out_by_date(&mut v, true);
        assert_eq!(at(&v, "early"), [0.0, 0.0]);
        assert_eq!(at(&v, "mid"), [0.0, 130.0]);
        assert_eq!(at(&v, "late"), [0.0, 260.0]);
        assert_eq!(at(&v, "none"), [0.0, 390.0]);
    }

    fn grouped(id: &str, date: &str, g: usize) -> Item {
        Item {
            group: Some(g),
            ..item(id, date, 100.0)
        }
    }

    #[test]
    fn a_group_is_sorted_whole_where_its_first_card_falls() {
        let mut v = vec![
            item("lone", "2025-01-01 00:00", 100.0),
            grouped("g-late", "2026-01-01 00:00", 1),
            grouped("g-first", "2020-01-01 00:00", 1),
            item("last", "2027-01-01 00:00", 100.0),
        ];
        lay_out_by_date(&mut v, false);
        let at = |v: &[Item], id: &str| v.iter().find(|i| i.id == id).unwrap().pos;
        // the whole group first (its first card is the oldest), its cards by date
        assert_eq!(at(&v, "g-first"), [0.0, 0.0]);
        assert_eq!(at(&v, "g-late"), [130.0, 0.0]);
        assert_eq!(at(&v, "lone"), [260.0, 0.0]);
        assert_eq!(at(&v, "last"), [390.0, 0.0]);
        lay_out_by_date(&mut v, true);
        assert_eq!(at(&v, "g-late"), [0.0, 130.0]);
        assert_eq!(at(&v, "lone"), [0.0, 260.0]);
    }

    #[test]
    fn a_new_group_gets_the_lowest_free_number_and_its_own_colour() {
        let g = |n: Option<usize>| Item {
            group: n,
            ..item("x", "", 10.0)
        };
        assert_eq!(free_group(&[]), 0);
        assert_eq!(free_group(&[g(Some(0)), g(Some(2)), g(None)]), 1);
        let mut colours: Vec<_> = (0..GROUP_COLORS.len()).map(group_color).collect();
        colours.sort();
        colours.dedup();
        assert_eq!(colours.len(), GROUP_COLORS.len());
    }

    #[test]
    fn finish_keeps_a_group_together_in_its_colour() {
        let out = std::env::temp_dir().join(format!("nero-board-group-{}", uuid::Uuid::new_v4()));
        let b = Board {
            name: "Groups".into(),
            items: vec![
                item("a", "2024-01-01 09:00", 100.0),
                grouped("g2", "2028-01-01 00:00", 2),
                item("b", "2025-01-01 09:00", 100.0),
                grouped("g1", "2024-06-01 00:00", 2),
                item("c", "2027-01-01 09:00", 100.0),
            ],
            ..Default::default()
        };
        let html = export_html(Path::new("/nonexistent"), &b, &out, None).unwrap();
        let h = std::fs::read_to_string(&html).unwrap();
        std::fs::remove_dir_all(&out).unwrap();
        let at = |id: &str| h.find(&format!("&lt;{id}&gt;")).unwrap();
        // the whole group where its first card falls by date, its cards by date
        assert!(
            at("a") < at("g1") && at("g1") < at("g2") && at("g2") < at("b") && at("b") < at("c")
        );
        let [r, g, bl] = group_color(2);
        let open = h
            .find(&format!("border-left: 3pt solid #{r:02x}{g:02x}{bl:02x}"))
            .unwrap();
        assert!(at("a") < open && open < at("g1"));
        assert_eq!(h.matches("<div class=\"box\"").count(), 1, "one box: {h}");
        // the dates of all cards, also with the latest one inside a group
        assert!(h.contains("2024-01-01 – 2028-01-01"), "{h}");
        assert!(
            h[at("g2")..at("b")].contains("</div>"),
            "the box ends with the group"
        );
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
                // unreadable: said in the page, the rest is still written
                Item {
                    what: What::Image,
                    ..item("p", "", 100.0)
                },
                Item {
                    what: What::File {
                        name: "gone.pdf".into(),
                    },
                    ..item("f", "", 100.0)
                },
            ],
            ..Default::default()
        };
        let html = export_html(Path::new("/nonexistent"), &b, &out, None).unwrap();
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
        assert!(h.contains("Picture missing") && h.contains("File missing: gone.pdf"));
    }

    #[test]
    fn picture_cards_hold_the_bar_and_a_visible_picture() {
        assert_eq!(picture_card(800.0, 400.0), [400.0, 200.0 + BAR]);
        assert_eq!(picture_card(16.0, 16.0), [80.0, 80.0 + BAR]);
        // tall and narrow: not grown past 400 high
        assert_eq!(picture_card(10.0, 4000.0), [1.0, 400.0 + BAR]);
    }

    #[test]
    fn file_links_keep_hash_and_percent() {
        let url = file_url(Path::new("/tmp/a #1 100%?.txt"));
        assert_eq!(url, "file:///tmp/a %231 100%25%3F.txt");
        assert_eq!(
            percent_decode(&url["file://".len()..]),
            "/tmp/a #1 100%?.txt"
        );
    }

    #[test]
    fn plain_pictures_decode_as_before() {
        let mut png = Vec::new();
        image::RgbaImage::new(3, 2)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        let img = decode_picture(&png).unwrap();
        assert_eq!((img.width(), img.height()), (3, 2));
    }
}
