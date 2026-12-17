//! The board: one window with an endless canvas to pan (drag the background) and zoom
//! (Ctrl + wheel, pinch), with text cards, links and pictures on it. Paste (Ctrl+V) or
//! drop anything on it. Its own process (`nero-notes board-window`), saved like the
//! notes: `board.json` and `board/<id>.png` in the data folder, encrypted.
//!
//! It shows and hides with the notes (the eye), and opens on the screen and workspace
//! of the settings (`board`, `board_monitor`, `board_workspace` in settings.json).

#![forbid(unsafe_code)]

use crate::notes::{HIDE_MARKER, hide_marker_time, is_open, lock_note, remove_lock, self_cmd};
use crate::{store, theme, x11};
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
}

pub fn board_path() -> PathBuf {
    store::data_dir().join("board.json")
}

pub fn lock_path() -> PathBuf {
    store::data_dir().join("board.lock")
}

fn picture_path(id: &str) -> PathBuf {
    store::data_dir().join("board").join(format!("{id}.png"))
}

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
        if is_picture(&p) && p.is_file() {
            return Some(Pasted::Picture(p));
        }
        return Some(Pasted::Link(format!("file://{}", p.display())));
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
fn save_picture(id: &str, img: image::RgbaImage) -> std::io::Result<[f32; 2]> {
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
    let path = picture_path(id);
    store::write_atomic(
        &path,
        &crate::crypt::seal_file(&store::label_of(&path), &png)?,
    )?;
    let (w, h) = (img.width() as f32, img.height() as f32);
    let k = (400.0 / w.max(h)).min(1.0);
    Ok([w * k, h * k])
}

fn load_picture(id: &str) -> std::io::Result<egui::ColorImage> {
    let png = store::read_file(&picture_path(id))?;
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
        .with_title("Nero board")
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
            crate::quit::watch_file(&cc.egui_ctx, &store::notes_dir(), HIDE_MARKER);
            let sf = store::settings_file();
            if let Some(dir) = sf.parent() {
                crate::quit::watch_file(&cc.egui_ctx, dir, "settings.json");
            }
            Ok(Box::new(BoardApp::new(board, lock, settings)))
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
}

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
    fn new(board: Board, lock: File, settings: store::BoardSettings) -> Self {
        Self {
            saved: board.clone(),
            board,
            lock: Some(lock),
            dirty_since: None,
            frames: 0,
            shown: false,
            textures: HashMap::new(),
            hide_seen: hide_marker_time(),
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
        }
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
        // lint-allow(swallowed-error): no text on the clipboard means try a picture
        let text = cb.get_text().ok().filter(|t| !t.trim().is_empty());
        // lint-allow(swallowed-error): an empty clipboard pastes nothing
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
            self.add_picture(rgba);
        }
    }

    fn save_now(&mut self) -> bool {
        if self.lock.is_none() {
            return true;
        }
        match store::save_json(&board_path(), &self.board) {
            Ok(()) => {
                self.saved = self.board.clone();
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

    /// The eye hid everything, or the settings changed (off, another screen).
    fn follow_outside(&mut self, ctx: &egui::Context) {
        let now = hide_marker_time();
        if now != self.hide_seen {
            self.hide_seen = now;
            if now.is_some() {
                self.close(ctx, true);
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
            self.close(ctx, false);
        } else if moved {
            // GNOME takes a workspace only when a window appears: a new window, which
            // waits for this one's lock
            self.close(ctx, false);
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

    fn add(&mut self, what: What, size: [f32; 2], id: Option<String>) {
        let id = id.unwrap_or_else(new_id);
        if matches!(what, What::Text { .. }) {
            self.focus = Some(id.clone());
        }
        let pos = [self.drop_at.x - size[0] / 2.0, self.drop_at.y - 12.0];
        self.board.items.push(Item {
            id,
            pos,
            size,
            what,
        });
        self.drop_at += Vec2::splat(24.0);
        // every addition on disk at once, not after the 0.4 s typing pause
        self.save_now();
    }

    fn add_picture(&mut self, img: image::RgbaImage) {
        let id = new_id();
        match save_picture(&id, img) {
            Ok(size) => self.add(What::Image, size, Some(id)),
            Err(e) => self.info = Some((format!("Picture not saved: {e}"), Instant::now())),
        }
    }

    fn add_pasted(&mut self, p: Pasted) {
        match p {
            Pasted::Picture(path) => match image::open(&path) {
                Ok(img) => self.add_picture(img.to_rgba8()),
                Err(e) => self.info = Some((format!("{}: {e}", path.display()), Instant::now())),
            },
            Pasted::Link(url) => self.add(What::Link { url }, [260.0, 70.0], None),
            Pasted::Text(text) => self.add(What::Text { text, color: 0 }, [240.0, 160.0], None),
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
                        self.add_picture(rgba);
                    }
                }
                egui::Event::Paste(text) if !typing => self.paste_text(&text),
                _ => {}
            }
        }
        for f in dropped {
            let p = f.path();
            if !p.as_os_str().is_empty() {
                self.add_pasted_text(&format!("file://{}", p.display()));
            } else if let Ok(bytes) = f.bytes()
                && let Ok(img) = image::load_from_memory(&bytes)
            {
                self.add_picture(img.to_rgba8());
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
                    ui.label(RichText::new("Board").strong());
                    if icon(ui, "+", "New text card").clicked() {
                        self.add(What::Text { text: String::new(), color: 0 }, [240.0, 160.0], None);
                    }
                    if icon(ui, "🏠", "Show everything").clicked() {
                        self.board.view = None;
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if icon(ui, "—", "Hide (the eye in the top bar brings it back)").clicked() {
                            self.close(ui.ctx(), true);
                        }
                        let rest = ui.available_rect_before_wrap();
                        let drag = ui.allocate_rect(rest, Sense::click_and_drag());
                        ui.put(
                            rest,
                            egui::Label::new(
                                RichText::new("click: paste the clipboard there · Ctrl+V or drop: pictures, links, text · double-click: text card · drag: pan · Ctrl+wheel: zoom")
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
                let mut view = match self.board.view {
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
                    for i in 0..self.board.items.len() {
                        match self.item_ui(ui, i) {
                            ItemAct::None => {}
                            ItemAct::Delete => deleted = Some(i),
                            ItemAct::Front => to_front = Some(i),
                        }
                    }
                });
                let on_item = |p: Pos2| {
                    self.board.items.iter().any(|it| {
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
                    );
                }
                if let Some(i) = to_front {
                    let it = self.board.items.remove(i);
                    self.board.items.push(it);
                }
                if let Some(i) = deleted {
                    let it = self.board.items.remove(i);
                    if matches!(it.what, What::Image) {
                        // (removes any file; one that is gone already is fine)
                        remove_lock(&picture_path(&it.id));
                        self.textures.remove(&it.id);
                    }
                }
                self.board.view = Some([view.min.x, view.min.y, view.max.x, view.max.y]);
            });
    }

    /// The view that shows every item (or the start of the canvas when there are none).
    fn fit_all(&self, window: Vec2) -> Rect {
        let r = self
            .board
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
        let tex = match &self.board.items[i].what {
            What::Image => Some(self.texture(ui.ctx(), &self.board.items[i].id.clone())),
            _ => None,
        };
        let focus = self
            .focus
            .take_if(|f| *f == self.board.items[i].id)
            .is_some();
        let it = &mut self.board.items[i];
        let id = egui::Id::unique(("board-item", &it.id));
        let rect = Rect::from_min_size(Pos2::from(it.pos), Vec2::from(it.size));
        let (paper, header) = match &it.what {
            What::Text { color, .. } => theme::NOTE_COLORS[color % theme::NOTE_COLORS.len()],
            What::Link { .. } => (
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
        self.textures
            .entry(id.to_owned())
            .or_insert_with(|| match load_picture(id) {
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

fn icon(ui: &mut egui::Ui, s: &str, tip: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(s).size(15.0))
            .frame(false)
            .min_size(Vec2::new(22.0, 22.0)),
    )
    .on_hover_text(tip)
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
            let ws = self.settings.board_workspace;
            if let Err(e) = x11::prepare_unmapped(win, false, false, ws == 0, ws.checked_sub(1)) {
                eprintln!("nero-notes: window setup failed: {e}");
            }
        }
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.board != self.saved {
            self.save_now();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.frames += 1;
        let ctx = ui.ctx().clone();
        if self.closing {
            return;
        }
        self.follow_outside(&ctx);
        // maximized once it is up (a state set before it shows is replaced in `logic`)
        if matches!(self.frames, 4 | 20) && self.board.maximized {
            ctx.send_viewport_cmd(ViewportCommand::Maximized(true));
        }
        if self.frames < 25 {
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        self.track_window(&ctx);
        self.take_input(&ctx);
        self.header(ui);
        if let Some((m, at)) = &self.info {
            if at.elapsed() > Duration::from_secs(8) {
                self.info = None;
            } else {
                egui::Panel::bottom("board-info").show(ui, |ui| {
                    ui.label(RichText::new(format!("⚠ {m}")).color(theme::OVERDUE));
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
        if self.board != self.saved {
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
        let pic = std::env::temp_dir().join(format!("nero-board-{}.png", std::process::id()));
        std::fs::write(&pic, b"x").unwrap();
        assert_eq!(
            classify(&format!("file://{}", pic.display())),
            Some(Pasted::Picture(pic.clone()))
        );
        std::fs::remove_file(&pic).unwrap();
        assert_eq!(percent_decode("%zz%41"), "%zzA");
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
                },
                Item {
                    id: "b".into(),
                    pos: [0.0, 0.0],
                    size: [9.0, 9.0],
                    what: What::Image,
                },
                Item {
                    id: "c".into(),
                    pos: [5.0, 5.0],
                    size: [9.0, 9.0],
                    what: What::Link {
                        url: "https://x".into(),
                    },
                },
            ],
            view: Some([0.0, 0.0, 10.0, 10.0]),
            placed_for: Some(("DP-3".into(), 4)),
            ..Default::default()
        };
        let back: Board = serde_json::from_str(&serde_json::to_string(&b).unwrap()).unwrap();
        assert_eq!(back, b);
    }
}
