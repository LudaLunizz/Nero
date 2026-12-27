//! Data model and on-disk storage.
//!
//! Everything lives in `$NERO_NOTES_DATA_DIR` or `$XDG_DATA_HOME/nero-notes`
//! (usually `~/.local/share/nero-notes`):
//!
//! * `notes/<id>.json` one file per sticky note (written by that note's own process)
//! * `keycheck.bin`    proves the keyring's key is the one this data was sealed with
//!
//! Writes are atomic (temp file + rename), so a crash or power cut never leaves half a file.
//! Every note is encrypted with the data key from the keyring (see `crypt`).
//!
//! The note opacity is a plain setting in `$XDG_CONFIG_HOME/nero-notes/settings.json`
//! (`{"opacity": 0.0-1.0}`), written by whatever sets it (the GNOME extension).

#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// `NERO_NOTES_DATA_DIR`, when set to something: an empty one (`=$UNSET_VAR`) would be
/// the current folder, where a new key and empty data would be made.
pub fn data_dir_override() -> Option<std::ffi::OsString> {
    std::env::var_os("NERO_NOTES_DATA_DIR").filter(|d| !d.is_empty())
}

pub fn data_dir() -> PathBuf {
    if let Some(dir) = data_dir_override() {
        return PathBuf::from(dir);
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from(".local/share"))
        .join("nero-notes")
}

/// The data folder another process uses, from its environment (`env` looks a name up
/// there): the same rules as [`data_dir`] and the `dirs` crate (`XDG_DATA_HOME` only
/// when absolute, else `$HOME/.local/share`).
pub fn data_dir_in(env: impl Fn(&str) -> Option<std::ffi::OsString>) -> PathBuf {
    if let Some(dir) = env("NERO_NOTES_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    env("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| {
            env("HOME")
                .filter(|h| !h.is_empty())
                .map(|h| PathBuf::from(h).join(".local/share"))
        })
        .or_else(dirs::data_dir)
        .unwrap_or_else(|| PathBuf::from(".local/share"))
        .join("nero-notes")
}

pub fn notes_dir() -> PathBuf {
    data_dir().join("notes")
}

/// Planner's data folder (`$PLANNER_DATA_DIR`, else `$XDG_DATA_HOME/planner`), the
/// source of `import-planner`. Only ever read.
pub fn planner_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("PLANNER_DATA_DIR").filter(|d| !d.is_empty()) {
        return PathBuf::from(dir);
    }
    dirs::data_dir()
        .unwrap_or_else(|| PathBuf::from(".local/share"))
        .join("planner")
}

/// Make the data folder owner-only: the folder (and the ones in it) 0700, every file
/// without group/other bits (the owner's own bits stay). Run at every start, so files
/// made with a looser umask get closed too. Not via umask: that would also reach the
/// processes this one starts.
pub fn make_data_private() -> io::Result<()> {
    let dir = data_dir();
    fs::create_dir_all(&dir)?;
    if foreign_folder(&dir) {
        elog!(
            "nero-notes: {} is not a nero-notes data folder (no keycheck.bin or notes in it): permissions left alone",
            dir.display()
        );
        return Ok(());
    }
    make_private(&dir);
    Ok(())
}

/// A `NERO_NOTES_DATA_DIR` that points at somebody else's folder (`$HOME`, `/tmp`,
/// Documents): it has files in it but none of ours. Closing its permissions or sweeping
/// it for temp files would reach far beyond our own data. The default folder and an
/// empty or new one are never foreign.
fn foreign_folder(dir: &Path) -> bool {
    data_dir_override().is_some() && has_foreign_content(dir)
}

fn has_foreign_content(dir: &Path) -> bool {
    let Ok(mut rd) = fs::read_dir(dir) else {
        return false;
    };
    if rd.next().is_none() {
        return false;
    }
    !["keycheck.bin", "notes"]
        .iter()
        .any(|n| dir.join(n).exists())
}

/// [`make_data_private`] for `dir`. A file that cannot be changed is reported and the
/// rest still done. Links are never followed.
fn make_private(dir: &Path) {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};
    let report =
        |p: &Path, e: io::Error| elog!("nero-notes: cannot make {} owner-only: {e}", p.display());
    if let Err(e) = fs::set_permissions(dir, fs::Permissions::from_mode(0o700)) {
        report(dir, e);
    }
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => return report(dir, e),
    };
    for entry in rd {
        let entry = match entry {
            Ok(x) => x,
            Err(e) => {
                report(dir, e);
                continue;
            }
        };
        let path = entry.path();
        // DirEntry::metadata does not follow links: never touch anything outside
        let meta = match entry.metadata() {
            Ok(m) => m,
            Err(e) => {
                report(&path, e);
                continue;
            }
        };
        let ft = meta.file_type();
        let mode = meta.permissions().mode();
        if ft.is_dir() {
            make_private(&path);
        } else if (ft.is_file() || ft.is_socket())
            && mode & 0o077 != 0
            && let Err(e) = fs::set_permissions(&path, fs::Permissions::from_mode(mode & 0o700))
        {
            report(&path, e);
        }
    }
}

/// A number that is different on every call in this process, for temp file names.
pub fn tmp_serial() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

/// Remove the temp files of saves that were cut off (`<name>.<pid>[.<n>].tmp`, left when a
/// process was killed between creating the file and renaming it). Only those of a process
/// that is gone and older than ten minutes, in the data folder and the folders under it.
pub fn sweep_stale_tmp() -> usize {
    let dir = data_dir();
    if foreign_folder(&dir) {
        return 0;
    }
    sweep_stale_tmp_in(&dir)
}

fn sweep_stale_tmp_in(root: &Path) -> usize {
    fn sweep(dir: &Path, depth: u8) -> usize {
        let Ok(rd) = fs::read_dir(dir) else { return 0 };
        let mut n = 0;
        for e in rd.flatten() {
            let path = e.path();
            // lint-allow(swallowed-error): a file removed meanwhile has nothing to sweep
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.is_dir() {
                if depth > 0 {
                    n += sweep(&path, depth - 1);
                }
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(pid) = tmp_pid_of(&name) else {
                continue;
            };
            let old = meta
                .modified()
                .ok()
                .and_then(|m| m.elapsed().ok())
                .is_some_and(|a| a > std::time::Duration::from_secs(600));
            if meta.is_file()
                && old
                && pid != std::process::id()
                && !Path::new(&format!("/proc/{pid}")).exists()
                && fs::remove_file(&path).is_ok()
            {
                n += 1;
            }
        }
        n
    }
    // deepest: topics/<folder>/board/<file>.tmp
    sweep(root, 3)
}

/// The pid in a temp file name of [`write_atomic`]: `.<pid>.<n>.tmp` (or `.<pid>.tmp`).
fn tmp_pid_of(name: &str) -> Option<u32> {
    let stem = name.strip_suffix(".tmp")?;
    let mut parts = stem.rsplit('.');
    let last = parts.next()?;
    let before = parts.next()?;
    match before.parse::<u32>() {
        Ok(pid) if last.parse::<u64>().is_ok() => Some(pid),
        _ => last.parse::<u32>().ok(),
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut tmp_name = path.file_name().unwrap_or_default().to_os_string();
    // per process and per write: an old and a new note process, or two threads of this
    // one, may save the same file at once
    tmp_name.push(format!(".{}.{}.tmp", std::process::id(), tmp_serial()));
    let tmp = path.with_file_name(tmp_name);
    let written = (|| {
        let mut f = {
            use std::os::unix::fs::OpenOptionsExt;
            fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?
        };
        f.write_all(bytes)?;
        f.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if written.is_err() {
        // a full disk must not leave one more temp file behind per failed save
        if let Err(e) = fs::remove_file(&tmp)
            && e.kind() != io::ErrorKind::NotFound
        {
            elog!("nero-notes: cannot remove {}: {e}", tmp.display());
        }
        return written;
    }
    // make the rename itself last over a power cut
    if let Some(parent) = path.parent()
        && let Ok(d) = fs::File::open(parent)
    {
        // lint-allow(drop-call-result): the rename is done, some filesystems cannot sync folders
        let _ = d.sync_all();
    }
    Ok(())
}

/// Start a helper process and wait for it on a small thread, so it does not stay
/// behind as a zombie of this (maybe long-running) process.
pub fn spawn_reaped(cmd: &mut std::process::Command) -> io::Result<()> {
    spawn_watched(cmd).map(|_| ())
}

/// Like [`spawn_reaped`]: the child's pid, and a flag that turns true once it exited.
pub fn spawn_watched(
    cmd: &mut std::process::Command,
) -> io::Result<(u32, std::sync::Arc<std::sync::atomic::AtomicBool>)> {
    let mut child = cmd.spawn()?;
    let pid = child.id();
    let gone = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flag = gone.clone();
    std::thread::spawn(move || {
        let _ = child.wait();
        flag.store(true, std::sync::atomic::Ordering::SeqCst);
    });
    Ok((pid, gone))
}

pub fn save_json<T: Serialize>(path: &Path, value: &T) -> io::Result<()> {
    let bytes = to_json_private(value)?;
    write_atomic(path, &crate::crypt::seal_file(&label_of(path), &bytes)?)
}

/// `value` as JSON, in a buffer that is wiped when dropped. Its size is counted first,
/// so the buffer never has to grow: a growing Vec frees its old (unwiped) copy.
pub fn to_json_private<T: Serialize + ?Sized>(
    value: &T,
) -> io::Result<zeroize::Zeroizing<Vec<u8>>> {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, b: &[u8]) -> io::Result<usize> {
            self.0 += b.len();
            Ok(b.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut n = Count(0);
    serde_json::to_writer(&mut n, value).map_err(io::Error::other)?;
    let mut buf = zeroize::Zeroizing::new(Vec::with_capacity(n.0 + 64));
    serde_json::to_writer(&mut *buf, value).map_err(io::Error::other)?;
    Ok(buf)
}

/// The name a data file's encryption is bound to: its path inside the data folder
/// ("notes/ab12.json"), else its file name.
pub fn label_of(path: &Path) -> String {
    match path.strip_prefix(data_dir()) {
        Ok(rel) => rel.to_string_lossy().into_owned(),
        Err(_) => path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
    }
}

/// Read a data file, decrypting it. A file that cannot be decrypted, or one in plain
/// text (never written by nero-notes), gives `InvalidData`.
pub fn read_file(path: &Path) -> io::Result<zeroize::Zeroizing<Vec<u8>>> {
    let bytes = fs::read(path)?;
    if crate::crypt::is_encrypted(&bytes) {
        crate::crypt::open_file(&label_of(path), bytes)
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a plain-text file, not written by nero-notes",
        ))
    }
}

/// Move a file that cannot be used to `<name>.damaged-<timestamp>` (never deleted),
/// so the default that replaces it does not destroy it.
/// An error when the file could not be moved: then the caller must not go on with a
/// default, which would be saved over the damaged file.
pub fn keep_aside(path: &Path, why: &str) -> io::Result<()> {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    // never over an older damaged copy (two in the same second)
    let aside = (0..100)
        .map(|n| {
            let mut name = path.file_name().unwrap_or_default().to_os_string();
            name.push(format!(".damaged-{stamp}"));
            if n > 0 {
                name.push(format!("-{n}"));
            }
            path.with_file_name(name)
        })
        .find(|p| fs::symlink_metadata(p).is_err())
        .ok_or_else(|| io::Error::other("no free name for the damaged copy"))?;
    elog!(
        "nero-notes: {} could not be used ({why}); kept as {}",
        path.display(),
        aside.display()
    );
    fs::rename(path, &aside).inspect_err(|e| {
        elog!("nero-notes: cannot move {} aside ({e})", path.display());
    })?;
    if let Ok(mut m) = SET_ASIDE.lock() {
        *m = Some(format!(
            "{} was damaged and starts empty; the old file is kept as {}",
            path.display(),
            aside.display()
        ));
    }
    Ok(())
}

/// What [`keep_aside`] last did in this process, for the window to say on screen: on
/// stderr alone nobody sees it.
static SET_ASIDE: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn take_set_aside() -> Option<String> {
    SET_ASIDE.lock().ok()?.take()
}

/// Load a JSON file. A missing file gives the default; a damaged file is kept aside
/// as `<name>.damaged-<timestamp>` (never deleted) and the default is used.
/// A file that exists but cannot be read (permissions, I/O error) stops the program:
/// carrying on with the default would save it over the real data.
pub fn load_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    try_load_json(path).unwrap_or_else(|e| {
        elog!(
            "nero-notes: cannot read {} ({e}); stopping so it is not overwritten",
            path.display()
        );
        std::process::exit(1);
    })
}

/// Like [`load_json`], but an unreadable file is an error instead of the end of the program.
pub fn try_load_json<T: DeserializeOwned + Default>(path: &Path) -> io::Result<T> {
    if !crate::crypt::ready() {
        // never read and then save over data without the key
        return Err(io::Error::other("the data key is not loaded"));
    }
    Ok(match read_file(path) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(v) => v,
            Err(e) => {
                keep_aside(path, &e.to_string())?;
                T::default()
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => T::default(),
        // the key is checked at start, so this file itself is damaged
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            keep_aside(path, &e.to_string())?;
            T::default()
        }
        Err(e) => return Err(e),
    })
}

// ---------------------------------------------------------------- settings

/// `~/.config/nero-notes/settings.json`: plain JSON, not encrypted (nothing secret in it).
pub fn settings_file() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from(".config"))
        .join("nero-notes")
        .join("settings.json")
}

/// Lowest note opacity: below this a note gets hard to find on a busy desktop.
pub const NOTE_OPACITY_MIN: f32 = 0.3;

pub fn clamp_note_opacity(v: f32) -> f32 {
    if v.is_finite() {
        v.clamp(NOTE_OPACITY_MIN, 1.0)
    } else {
        1.0
    }
}

/// Note opacity from the settings file. Read-only and quiet: None when the file cannot
/// be read or parsed (the caller keeps what it had; a missing file is 1.0, see the caller).
pub fn read_note_opacity() -> Option<f32> {
    // lint-allow(swallowed-error): quiet by design, the caller keeps the opacity it had
    parse_opacity(&fs::read(settings_file()).ok()?)
}

/// Set the note opacity for every note (Alt + wheel on a note), as the extension does.
/// The other keys (the board's) are kept.
pub fn write_note_opacity(o: f32) -> io::Result<()> {
    write_setting("opacity", clamp_note_opacity(o).into())
}

/// Set one key of settings.json; the other keys are kept.
pub fn write_setting(key: &str, value: serde_json::Value) -> io::Result<()> {
    write_setting_in(&settings_file(), key, value)
}

fn write_setting_in(path: &Path, key: &str, value: serde_json::Value) -> io::Result<()> {
    let old = match fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let mut map = match serde_json::from_slice::<serde_json::Map<String, serde_json::Value>>(&old) {
        Ok(m) => m,
        Err(e) => {
            // a typo made by hand: kept as settings.json.bad, with the keys only set there
            if !old.trim_ascii().is_empty() {
                elog!(
                    "nero-notes: {} is not valid ({e}); kept as settings.json.bad",
                    path.display()
                );
                fs::rename(path, path.with_extension("json.bad"))?;
            }
            serde_json::Map::new()
        }
    };
    map.insert(key.into(), value);
    let mut bytes = serde_json::to_vec(&map).map_err(io::Error::other)?;
    bytes.push(b'\n');
    write_atomic(path, &bytes)
}

/// The board keys of settings.json, written by the extension's settings.
#[derive(Deserialize, Default, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct BoardSettings {
    /// The board is on at all.
    pub board: bool,
    /// Connector of its screen (DP-3); empty: the primary one.
    pub board_monitor: String,
    /// Its workspace, 1 = the first; 0 = the last one.
    pub board_workspace: u32,
    /// Header labels whose line dates a pasted text (`Date`, `Verzonden`); empty:
    /// `dated::DEFAULT_HEADERS`.
    pub date_headers: Vec<String>,
}

/// None when the file cannot be read (half written: the caller keeps what it had);
/// no file is the defaults (board off).
pub fn read_board_settings() -> Option<BoardSettings> {
    match fs::read(settings_file()) {
        Ok(b) => serde_json::from_slice(&b).ok(),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Some(BoardSettings::default()),
        // quiet by design, as read_note_opacity
        Err(_) => None,
    }
}

/// `{"opacity": x}`; other keys are ignored, no `opacity` key is fully opaque.
fn parse_opacity(bytes: &[u8]) -> Option<f32> {
    #[derive(Deserialize)]
    struct Settings {
        #[serde(default = "one")]
        opacity: f32,
    }
    fn one() -> f32 {
        1.0
    }
    let s: Settings = serde_json::from_slice(bytes).ok()?;
    Some(clamp_note_opacity(s.opacity))
}

// ---------------------------------------------------------------- sticky notes

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct Note {
    pub id: String,
    pub text: String,
    pub color: usize,
    /// Outer window position in desktop coordinates (X11 / XWayland).
    pub pos: Option<[f32; 2]>,
    pub size: [f32; 2],
    pub on_top: bool,
    pub all_workspaces: bool,
    /// The workspace of a note that is not on all of them (_NET_WM_DESKTOP), so it
    /// comes back there: it opened on the current workspace after every login.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workspace: Option<u32>,
    /// Hidden notes are kept on disk but not opened by `nero-notes serve`.
    pub hidden: bool,
    /// In the group (Ctrl+click): Ctrl+drag on one grouped note moves them all.
    pub grouped: bool,
    /// Keys a newer build wrote: kept and written back (each note process rewrites
    /// its file, so an older build would drop them).
    #[serde(flatten)]
    pub extra: serde_json::Map<String, serde_json::Value>,
}

impl Default for Note {
    fn default() -> Self {
        Self {
            id: String::new(),
            text: String::new(),
            color: 0,
            pos: None,
            size: [260.0, 240.0],
            on_top: true,
            all_workspaces: true,
            workspace: None,
            hidden: false,
            grouped: false,
            extra: Default::default(),
        }
    }
}

pub fn note_path(id: &str) -> PathBuf {
    notes_dir().join(format!("{id}.json"))
}

/// The file a note's process holds a lock on while the note is open.
pub fn note_lock_path(id: &str) -> PathBuf {
    notes_dir().join(format!("{id}.lock"))
}

/// A note id must be a plain file stem (no path tricks from the command line).
pub fn valid_note_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// The ids of the notes in `dir` (`<id>.json` with a valid id), sorted; nothing read.
pub fn note_ids_in(dir: &Path) -> Vec<String> {
    let Ok(rd) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "json").then_some(())?;
            let id = p.file_stem()?.to_str()?.to_owned();
            valid_note_id(&id).then_some(id)
        })
        .collect();
    out.sort();
    out
}

/// The saved notes. A damaged one is listed too, empty: its own process then moves the
/// file aside and says so on the note (`load_json`). One that cannot be read (permissions,
/// I/O error) is left out, and left where it is.
pub fn list_notes() -> Vec<Note> {
    list_notes_in(&notes_dir())
}

fn list_notes_in(dir: &Path) -> Vec<Note> {
    note_ids_in(dir)
        .into_iter()
        .filter_map(|id| {
            let p = dir.join(format!("{id}.json"));
            let read = read_file(&p)
                .and_then(|b| serde_json::from_slice::<Note>(&b).map_err(io::Error::from));
            let mut n = match read {
                Ok(n) => n,
                Err(e) => {
                    elog!("nero-notes: cannot read {} ({e})", p.display());
                    let damaged = matches!(
                        e.kind(),
                        io::ErrorKind::InvalidData | io::ErrorKind::UnexpectedEof
                    );
                    damaged.then(Note::default)?
                }
            };
            n.id = id;
            Some(n)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_note_is_still_listed() {
        crate::crypt::set_test_key();
        let dir = std::env::temp_dir().join(format!("nero-notes-list-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("bad.json"), b"PLNENC2\nnot a sealed file").unwrap();
        fs::create_dir(dir.join("folder.json")).unwrap(); // cannot be read: left out
        let ids: Vec<String> = list_notes_in(&dir).into_iter().map(|n| n.id).collect();
        assert_eq!(ids, ["bad"]);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_broken_settings_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("nero-notes-set-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");
        write_setting_in(&p, "board", true.into()).unwrap();
        assert!(!dir.join("settings.json.bad").exists());
        let typo = b"{\"date_headers\":[\"Sent\"],}";
        fs::write(&p, typo).unwrap();
        write_setting_in(&p, "opacity", 0.5.into()).unwrap();
        assert_eq!(fs::read(dir.join("settings.json.bad")).unwrap(), typo);
        assert_eq!(fs::read(&p).unwrap(), b"{\"opacity\":0.5}\n");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn damaged_copies_are_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("nero-notes-aside-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("x.json");
        for body in [b"one".as_slice(), b"two"] {
            std::fs::write(&p, body).unwrap();
            keep_aside(&p, "test").unwrap();
        }
        let mut kept: Vec<Vec<u8>> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| std::fs::read(e.unwrap().path()).unwrap())
            .collect();
        kept.sort();
        assert_eq!(kept, [b"one".to_vec(), b"two".to_vec()]);
        // nothing to move: an error, so the caller does not go on with a default
        assert!(keep_aside(&p, "gone").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn stale_temp_files_are_recognised() {
        assert_eq!(tmp_pid_of("a1.json.4242.7.tmp"), Some(4242));
        assert_eq!(tmp_pid_of("a1.json.4242.tmp"), Some(4242));
        assert_eq!(tmp_pid_of("a1.json"), None);
        assert_eq!(tmp_pid_of("report.tmp"), None);
    }

    #[test]
    fn newer_keys_of_notes_survive() {
        let n: Note = serde_json::from_str(r#"{"id":"a","future":{"x":1}}"#).unwrap();
        assert!(serde_json::to_string(&n).unwrap().contains("future"));
    }

    #[test]
    fn note_ids() {
        assert!(valid_note_id("a1b2-c3"));
        assert!(!valid_note_id("../x"));
        assert!(!valid_note_id(""));
    }

    #[test]
    fn opacity_settings_parse() {
        assert_eq!(parse_opacity(br#"{"opacity":0.5}"#), Some(0.5));
        // unknown keys are ignored; no opacity key is fully opaque
        assert_eq!(parse_opacity(br#"{"theme":"x","opacity":0.8}"#), Some(0.8));
        assert_eq!(parse_opacity(br#"{"theme":"x"}"#), Some(1.0));
        // kept in range
        assert_eq!(parse_opacity(br#"{"opacity":0.0}"#), Some(NOTE_OPACITY_MIN));
        assert_eq!(parse_opacity(br#"{"opacity":7}"#), Some(1.0));
        // not JSON or a wrong type: None (the note keeps what it had)
        assert_eq!(parse_opacity(b"{ half"), None);
        assert_eq!(parse_opacity(br#"{"opacity":"high"}"#), None);
    }

    #[test]
    fn atomic_roundtrip_and_damaged_file() {
        let dir = std::env::temp_dir().join(format!("nero-notes-test-{}", uuid::Uuid::new_v4()));
        let p = dir.join("x.json");
        let note = Note {
            text: "plain-title-marker".into(),
            ..Default::default()
        };
        crate::crypt::set_test_key();
        save_json(&p, &note).unwrap();
        let raw = fs::read(&p).unwrap();
        assert!(
            crate::crypt::is_encrypted(&raw)
                && !raw.windows(18).any(|w| w == b"plain-title-marker")
        );
        let back: Note = load_json(&p);
        assert_eq!(back.text, "plain-title-marker");
        // the set-aside copies, counted and cleared after every step: one left over from
        // an earlier step made the later "kept aside" checks true without proving anything
        let damaged = |dir: &Path| {
            fs::read_dir(dir)
                .unwrap()
                .flatten()
                .filter(|e| e.file_name().to_string_lossy().contains(".damaged-"))
                .count()
        };
        let clear = |dir: &Path| {
            for e in fs::read_dir(dir).unwrap().flatten() {
                if e.file_name().to_string_lossy().contains(".damaged-") {
                    fs::remove_file(e.path()).unwrap();
                }
            }
        };
        assert_eq!(damaged(&dir), 0);
        // a plain file (not written by nero-notes) is refused and kept aside
        fs::write(&p, serde_json::to_vec(&note).unwrap()).unwrap();
        let plain: Note = load_json(&p);
        assert!(plain.text.is_empty());
        assert_eq!(damaged(&dir), 1, "the plain file must be kept aside");
        clear(&dir);
        // another file's sealed copy (swapped in) does not open under this name
        save_json(&dir.join("other.json"), &note).unwrap();
        fs::copy(dir.join("other.json"), &p).unwrap();
        let swapped: Note = load_json(&p);
        assert!(
            swapped.text.is_empty(),
            "a file bound to another name must not open"
        );
        assert_eq!(damaged(&dir), 1, "the swapped file must be kept aside");
        clear(&dir);
        // a sealed file that does not open is kept aside, like bad JSON
        let mut bad = crate::crypt::seal_file(&label_of(&p), b"{}").unwrap();
        *bad.last_mut().unwrap() ^= 1;
        fs::write(&p, &bad).unwrap();
        let _: Note = load_json(&p);
        assert_eq!(damaged(&dir), 1, "the tampered file must be kept aside");
        clear(&dir);
        save_json(&p, &note).unwrap();
        fs::write(&p, b"{ not json").unwrap();
        let fresh: Note = load_json(&p);
        assert!(fresh.text.is_empty());
        assert_eq!(damaged(&dir), 1, "damaged file must be kept aside");
        // the only test that takes it: the others only set it
        assert!(take_set_aside().is_some_and(|m| m.contains(".damaged-")));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn private_keeps_owner_bits() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| fs::symlink_metadata(p).unwrap().permissions().mode() & 0o7777;
        let set = |p: &Path, m: u32| fs::set_permissions(p, fs::Permissions::from_mode(m)).unwrap();
        let dir = std::env::temp_dir().join(format!("nero-notes-private-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("notes")).unwrap();
        let data = dir.join("keycheck.bin");
        let script = dir.join("notes/run.sh");
        for p in [&data, &script] {
            fs::write(p, b"x").unwrap();
        }
        set(&data, 0o664);
        set(&script, 0o775);
        set(&dir.join("notes"), 0o775);
        // an outside file reached by a link must stay as it is
        let outside =
            std::env::temp_dir().join(format!("nero-notes-outside-{}", uuid::Uuid::new_v4()));
        fs::write(&outside, b"x").unwrap();
        set(&outside, 0o644);
        std::os::unix::fs::symlink(&outside, dir.join("link")).unwrap();
        make_private(&dir);
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&data), 0o600);
        assert_eq!(mode(&script), 0o700, "the owner keeps the execute bit");
        assert_eq!(mode(&dir.join("notes")), 0o700);
        assert_eq!(mode(&outside), 0o644);
        fs::remove_dir_all(&dir).unwrap();
        fs::remove_file(&outside).unwrap();
    }

    #[test]
    fn private_json_needs_no_growing() {
        let data = vec!["some text \"quoted\" é".to_owned(); 500];
        let buf = to_json_private(&data).unwrap();
        assert_eq!(
            buf.as_slice(),
            serde_json::to_vec(&data).unwrap().as_slice()
        );
        assert_eq!(
            buf.capacity(),
            buf.len() + 64,
            "sized up front, never grown"
        );
    }
}
