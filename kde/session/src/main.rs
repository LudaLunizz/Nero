//! nero-session: Nero's helper on KDE Plasma. A KWin script cannot own a D-Bus name,
//! read or write files or start programs, so this user service does those for
//! kde/nero-kwin:
//!   - it owns io.github.LudaLunizz.Nero and serves the window API there (the
//!     Nero.Windows interface GNOME Shell serves for nero-mcp) by handing each call
//!     to the script, which long-polls `Next` and answers with `Reply`;
//!   - it reads and writes $XDG_STATE_HOME/nero/layout.json (default
//!     ~/.local/state/nero/layout.json) for the script;
//!   - it tells the script whether this is a login, and starts apps for it.
//!
//! ```text
//! nero-session            run the service (D-Bus activation starts it, see nero-session.service)
//! nero-session save       save the window layout now
//! nero-session restore    put the saved window layout back now
//! ```
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::{mpsc, oneshot, watch};
use zbus::fdo;

const NAME: &str = "io.github.LudaLunizz.Nero";
const WINDOWS_PATH: &str = "/io/github/LudaLunizz/Nero/Windows";
const SESSION_PATH: &str = "/io/github/LudaLunizz/Nero/Session";
const SESSION_IFACE: &str = "io.github.LudaLunizz.Nero.Session";
/// Under Qt's 25 s D-Bus timeout, so the script's waiting `Next` never fails.
const POLL: Duration = Duration::from_secs(20);
/// How long a window API call waits for the script.
const ANSWER: Duration = Duration::from_secs(5);
const NO_SCRIPT: &str = "Nero's KWin script did not answer: is \"Nero\" on in System Settings > \
                         Window Management > KWin Scripts?";
const NO_ANSWER: &str =
    "Nero's KWin script took the call but did not answer in 5 s; it may still happen.";

const HELP: &str = "nero-session: Nero's helper on KDE Plasma

  nero-session            run the service (D-Bus activation starts it)
  nero-session save       save the window layout now
  nero-session restore    put the saved window layout back now
  nero-session --version";

type Answer = Result<String, String>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // a panic while holding it leaves plain data, still fine to use
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Calls for the script, and the callers waiting for its answers.
struct Hub {
    next_id: AtomicU64,
    tx: mpsc::UnboundedSender<(u64, String)>,
    rx: tokio::sync::Mutex<mpsc::UnboundedReceiver<(u64, String)>>,
    /// Each waiting call's answer channel, and whether the script took it yet.
    pending: Mutex<HashMap<u64, (oneshot::Sender<Answer>, bool)>>,
    /// Counts `Next` calls: a new one ends the one before (its script may be gone).
    polls: watch::Sender<u64>,
}

impl Hub {
    fn new() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        Hub {
            next_id: AtomicU64::new(1),
            tx,
            rx: tokio::sync::Mutex::new(rx),
            pending: Mutex::new(HashMap::new()),
            polls: watch::Sender::new(0),
        }
    }

    /// Hand a call to the script and wait for its answer.
    async fn ask(&self, method: &str, args: Value) -> fdo::Result<String> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        lock(&self.pending).insert(id, (tx, false));
        let call = json!({"id": id, "method": method, "args": args}).to_string();
        // cannot fail: the hub holds the receiver
        let _ = self.tx.send((id, call));
        match tokio::time::timeout(ANSWER, rx).await {
            Ok(Ok(Ok(v))) => Ok(v),
            Ok(Ok(Err(e))) => Err(fdo::Error::Failed(e)),
            _ => {
                // a call the script took may still be done: do not send the caller to the settings
                let taken = lock(&self.pending)
                    .remove(&id)
                    .is_some_and(|(_, taken)| taken);
                Err(fdo::Error::Failed(
                    if taken { NO_ANSWER } else { NO_SCRIPT }.into(),
                ))
            }
        }
    }

    /// The next call for the script, or `{}` after `POLL` without one or when a newer
    /// `Next` came. A call its caller gave up on is dropped: a late Place would move a
    /// window long after it was asked.
    async fn next(&self) -> String {
        let until = tokio::time::Instant::now() + POLL;
        self.polls.send_modify(|n| *n += 1);
        let mut newer = self.polls.subscribe();
        let wait = async {
            let mut rx = self.rx.lock().await;
            // recv is None only once every sender is gone, and the hub holds one
            while let Some((id, call)) = rx.recv().await {
                if let Some((_, taken)) = lock(&self.pending).get_mut(&id) {
                    *taken = true;
                    return call;
                }
            }
            "{}".into()
        };
        tokio::select! {
            biased;
            _ = newer.changed() => "{}".into(),
            call = wait => call,
            () = tokio::time::sleep_until(until) => "{}".into(),
        }
    }

    /// The script's answer: `{"id": n, "ok": "text"}` or `{"id": n, "err": "why"}`.
    fn reply(&self, text: &str) -> fdo::Result<()> {
        let v: Value =
            // lint-allow(flattened-error): a D-Bus error reply carries only a text message
            serde_json::from_str(text).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        let id = v["id"]
            .as_u64()
            .ok_or_else(|| fdo::Error::InvalidArgs("no id".into()))?;
        let answer = match v["err"].as_str() {
            Some(e) => Err(e.to_owned()),
            None => Ok(v["ok"].as_str().unwrap_or_default().to_owned()),
        };
        if let Some((tx, _)) = lock(&self.pending).remove(&id) {
            // the caller may have given up meanwhile: nothing to tell then
            let _ = tx.send(answer);
        }
        Ok(())
    }
}

/// The window API, as GNOME Shell serves it for nero-mcp (nero-layout's WindowApi).
struct Windows(Arc<Hub>);

#[zbus::interface(name = "io.github.LudaLunizz.Nero.Windows")]
impl Windows {
    async fn list_windows(&self) -> fdo::Result<String> {
        self.0.ask("list", Value::Null).await
    }

    async fn list_monitors(&self) -> fdo::Result<String> {
        self.0.ask("monitors", Value::Null).await
    }

    async fn place(
        &self,
        id: u64,
        connector: String,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> fdo::Result<()> {
        let args = json!({"id": id, "connector": connector, "x": x, "y": y, "width": width, "height": height});
        self.0.ask("place", args).await.map(drop)
    }

    async fn act(&self, id: u64, action: String) -> fdo::Result<()> {
        self.0
            .ask("act", json!({"id": id, "action": action}))
            .await
            .map(drop)
    }
}

/// What only the KWin script calls (and `save` / `restore` from the command line).
struct Session {
    hub: Arc<Hub>,
    /// KWin processes whose script got its hello answer (it polls `Next` after it): a
    /// later hello (the script turned off and on) is not a login, a retried one is.
    greeted: Mutex<HashSet<u32>>,
}

/// The process id of a call's sender.
async fn sender_pid(hdr: &zbus::message::Header<'_>, conn: &zbus::Connection) -> Option<u32> {
    // a failure means "not a login" (no restore), so it is logged, never guessed
    let Some(s) = hdr.sender() else {
        eprintln!("nero-session: a hello without a sender");
        return None;
    };
    let bus = fdo::DBusProxy::new(conn)
        .await
        .map_err(|e| eprintln!("nero-session: cannot reach the bus: {e}"))
        .ok()?;
    bus.get_connection_unix_process_id(s.to_owned().into())
        .await
        .map_err(|e| eprintln!("nero-session: cannot get the script's pid: {e}"))
        .ok()
}

/// A small file's text; None if it is missing, and logged if it cannot be read.
fn read_or_log(path: &Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(t) => Some(t),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => {
            eprintln!("nero-session: cannot read {}: {e}", path.display());
            None
        }
    }
}

/// Hello's file work, off the async runtime: the saved layout, and whether this is a
/// login (then the layout is also kept as layout.prev.json).
fn hello_facts(pid: Option<u32>, first: bool) -> (Option<String>, bool) {
    let stat = pid.and_then(|p| read_or_log(Path::new(&format!("/proc/{p}/stat"))));
    let uptime = read_or_log(Path::new("/proc/uptime"));
    let at_login =
        nero_core::layout_model::at_login(!first, false, stat.as_deref(), uptime.as_deref());
    let file = read_layout();
    if at_login && file.is_some() {
        // keep the layout of the last session apart, in case the new one is not wanted
        let f = layout_file();
        if let Err(e) = std::fs::copy(&f, f.with_file_name("layout.prev.json")) {
            eprintln!("nero-session: no copy of the last layout: {e}");
        }
    }
    (file, at_login)
}

#[zbus::interface(name = "io.github.LudaLunizz.Nero.Session")]
impl Session {
    /// The script's start: `{"file": saved layout or null, "atLogin": bool}`. A login is
    /// this KWin's first hello while KWin is younger than two minutes (the core's rule).
    async fn hello(
        &self,
        #[zbus(header)] hdr: zbus::message::Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> fdo::Result<String> {
        let pid = sender_pid(&hdr, conn).await;
        let first = pid.is_some_and(|p| !lock(&self.greeted).contains(&p));
        let (file, at_login) = tokio::task::spawn_blocking(move || hello_facts(pid, first))
            .await
            // lint-allow(flattened-error): a D-Bus error reply carries only a text message
            .map_err(|e| fdo::Error::Failed(format!("hello failed: {e}")))?;
        Ok(json!({"file": file, "atLogin": at_login}).to_string())
    }

    /// `{"file": saved layout or null}` (restore now).
    fn load(&self) -> String {
        json!({"file": read_layout()}).to_string()
    }

    fn save(&self, text: String) -> fdo::Result<()> {
        write_private(&layout_file(), text.as_bytes())
            // lint-allow(flattened-error): a D-Bus error reply carries only a text message
            .map_err(|e| fdo::Error::Failed(format!("cannot save the layout: {e}")))
    }

    async fn next(
        &self,
        #[zbus(header)] hdr: zbus::message::Header<'_>,
        #[zbus(connection)] conn: &zbus::Connection,
    ) -> String {
        // the script got its hello answer: from now on its KWin is greeted
        if let Some(p) = sender_pid(&hdr, conn).await {
            lock(&self.greeted).insert(p);
        }
        self.hub.next().await
    }

    fn reply(&self, text: String) -> fdo::Result<()> {
        self.hub.reply(&text)
    }

    /// For the core's launch plan: `ids` a JSON list of desktop file ids; gives
    /// `{"apps": [{"id", "executable"}], "autostart": [{"name", "hidden", "enabled", "exec"}]}`
    /// (apps without a desktop file left out, as GNOME does).
    fn apps(&self, ids: String) -> fdo::Result<String> {
        let ids: Vec<String> =
            // lint-allow(flattened-error): a D-Bus error reply carries only a text message
            serde_json::from_str(&ids).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        let apps: Vec<Value> = ids
            .iter()
            .filter_map(|id| {
                let entry = desktop_entry(&find_app(id)?)?;
                Some(json!({"id": id, "executable": entry.get("Exec").and_then(|e| first_word(e))}))
            })
            .collect();
        Ok(json!({"apps": apps, "autostart": autostart_entries()}).to_string())
    }

    /// Start these apps (desktop file ids) the way Plasma's launcher does.
    fn launch(&self, ids: String) -> fdo::Result<()> {
        let ids: Vec<String> =
            // lint-allow(flattened-error): a D-Bus error reply carries only a text message
            serde_json::from_str(&ids).map_err(|e| fdo::Error::InvalidArgs(e.to_string()))?;
        for id in ids {
            let name = id.strip_suffix(".desktop").unwrap_or(&id);
            match std::process::Command::new("kstart")
                .args(["--application", name])
                .spawn()
            {
                Ok(mut child) => {
                    std::thread::spawn(move || child.wait());
                    eprintln!("nero-session: started {id}");
                }
                Err(e) => eprintln!("nero-session: could not start {id}: {e}"),
            }
        }
        Ok(())
    }

    async fn save_now(&self) -> fdo::Result<()> {
        self.hub.ask("saveNow", Value::Null).await.map(drop)
    }

    async fn restore_now(&self) -> fdo::Result<()> {
        self.hub.ask("restoreNow", Value::Null).await.map(drop)
    }
}

// ---- files ----

fn env_dir(var: &str, home_rel: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(home_rel)
        })
}

fn env_dirs(var: &str, default: &str) -> Vec<PathBuf> {
    let v = std::env::var(var).ok().filter(|v| !v.is_empty());
    v.as_deref()
        .unwrap_or(default)
        .split(':')
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .collect()
}

fn layout_file() -> PathBuf {
    env_dir("XDG_STATE_HOME", ".local/state")
        .join("nero")
        .join("layout.json")
}

fn read_layout() -> Option<String> {
    read_or_log(&layout_file())
}

/// Replace `path` as a whole (a crash leaves the old file or the new one, never half),
/// readable by the user only.
fn write_private(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)?;
    let tmp = path.with_extension("json.tmp");
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    f.write_all(bytes)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

/// The desktop file of an app id, in the XDG data dirs.
/// shortcut: ids of files in subfolders (kde-foo.desktop = kde/foo.desktop) are not
/// found; look there too if a saved app is ever such a one.
fn find_app(id: &str) -> Option<PathBuf> {
    let file = if id.ends_with(".desktop") {
        id.to_owned()
    } else {
        format!("{id}.desktop")
    };
    if file.contains('/') {
        return None;
    }
    std::iter::once(env_dir("XDG_DATA_HOME", ".local/share"))
        .chain(env_dirs("XDG_DATA_DIRS", "/usr/local/share:/usr/share"))
        .map(|d| d.join("applications").join(&file))
        .find(|p| p.is_file())
}

/// The keys of a desktop file's [Desktop Entry] group (no localized ones).
fn desktop_entry(path: &Path) -> Option<HashMap<String, String>> {
    Some(parse_entry(&read_or_log(path)?))
}

fn parse_entry(text: &str) -> HashMap<String, String> {
    let mut keys = HashMap::new();
    let mut inside = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            inside = line == "[Desktop Entry]";
        } else if inside
            && let Some((k, v)) = line.split_once('=')
            && !k.contains('[')
        {
            keys.entry(k.trim().to_owned())
                .or_insert_with(|| v.trim().to_owned());
        }
    }
    keys
}

/// The program of an Exec line: its first word, quotes and backslashes taken off (as
/// GLib's shell_parse_argv, which GNOME uses); None for an open quote.
fn first_word(exec: &str) -> Option<String> {
    let mut out = String::new();
    let mut quote = None;
    let mut chars = exec.trim_start().chars();
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None, c) if c.is_whitespace() => break,
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), c) if c == q => quote = None,
            (q, '\\') if q != Some('\'') => out.push(chars.next()?),
            (_, c) => out.push(c),
        }
    }
    (quote.is_none() && !out.is_empty()).then_some(out)
}

/// Whether a desktop file is meant for the desktop `current` (XDG_CURRENT_DESKTOP, a
/// `:` list) by its OnlyShowIn / NotShowIn (`;` lists).
fn shown_in(keys: &HashMap<String, String>, current: &str) -> bool {
    let mine = |list: &String| {
        list.split(';')
            .any(|d| !d.is_empty() && current.split(':').any(|c| c.eq_ignore_ascii_case(d)))
    };
    keys.get("OnlyShowIn").is_none_or(mine) && !keys.get("NotShowIn").is_some_and(mine)
}

/// The session's autostart entries, as nero-layout reads them on GNOME; one for another
/// desktop counts as not enabled, since Plasma does not start it.
fn autostart_entries() -> Vec<Value> {
    let current = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let dirs = std::iter::once(env_dir("XDG_CONFIG_HOME", ".config"))
        .chain(env_dirs("XDG_CONFIG_DIRS", "/etc/xdg"))
        .map(|d| d.join("autostart"));
    let mut out = Vec::new();
    for dir in dirs {
        let list = match std::fs::read_dir(&dir) {
            Ok(list) => list,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => {
                eprintln!("nero-session: cannot read {}: {e}", dir.display());
                continue;
            }
        };
        for e in list.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.ends_with(".desktop") {
                continue;
            }
            // unreadable: desktop_entry logged why
            let Some(keys) = desktop_entry(&e.path()) else {
                continue;
            };
            let get = |k: &str| keys.get(k).map(String::as_str);
            out.push(json!({
                "name": name,
                "hidden": get("Hidden") == Some("true"),
                "enabled": get("X-GNOME-Autostart-enabled") != Some("false")
                    && shown_in(&keys, &current),
                "exec": get("Exec").and_then(first_word),
            }));
        }
    }
    out
}

// ---- main ----

async fn serve() -> zbus::Result<()> {
    let hub = Arc::new(Hub::new());
    let session = Session {
        hub: hub.clone(),
        greeted: Mutex::new(HashSet::new()),
    };
    let _conn = zbus::connection::Builder::session()
        .serve_at(WINDOWS_PATH, Windows(hub))
        .serve_at(SESSION_PATH, session)
        .name(NAME)
        .build()
        .await?;
    std::future::pending::<()>().await;
    Ok(())
}

async fn command(method: &str) -> zbus::Result<()> {
    zbus::Connection::session()
        .await?
        .call_method(Some(NAME), SESSION_PATH, Some(SESSION_IFACE), method, &())
        .await
        .map(drop)
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        None => serve().await,
        Some("save") => command("SaveNow").await,
        Some("restore") => command("RestoreNow").await,
        Some("--version" | "version") => {
            println!("nero-session {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        Some("--help" | "-h" | "help") => {
            println!("{HELP}");
            Ok(())
        }
        Some(other) => {
            eprintln!("nero-session: unknown command {other}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    if let Err(e) = r {
        // zbus 6 gives a refusal (org.freedesktop.DBus.Error.Failed) as FDO(Failed)
        let msg = match e {
            zbus::Error::MethodError(_, Some(m), _) => m,
            zbus::Error::FDO(e) => match *e {
                fdo::Error::Failed(m) => m,
                e => e.to_string(),
            },
            e => e.to_string(),
        };
        eprintln!("nero-session: {msg}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exec_first_word() {
        assert_eq!(first_word("kwrite %U").as_deref(), Some("kwrite"));
        assert_eq!(
            first_word("  \"/opt/My App/run\" --x").as_deref(),
            Some("/opt/My App/run")
        );
        assert_eq!(first_word("'a b' c").as_deref(), Some("a b"));
        assert_eq!(first_word(r"a\ b c").as_deref(), Some("a b"));
        assert_eq!(first_word("\"open"), None);
        assert_eq!(first_word("   "), None);
    }

    #[test]
    fn entry_keys() {
        let k = parse_entry(
            "# c\n[Desktop Entry]\nName=A\nName[nl]=B\nExec = app --x\nHidden=true\n\
             [Desktop Action new]\nExec=other\n",
        );
        assert_eq!(k.get("Name").map(String::as_str), Some("A"));
        assert_eq!(k.get("Exec").map(String::as_str), Some("app --x"));
        assert_eq!(k.get("Hidden").map(String::as_str), Some("true"));
        assert_eq!(k.len(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn hub_round_trip_and_late_calls_dropped() {
        let hub = Arc::new(Hub::new());
        // a call nobody answers fails after ANSWER, and is then not handed out
        assert!(hub.ask("list", Value::Null).await.is_err());
        let h = hub.clone();
        let asked = tokio::spawn(async move { h.ask("monitors", Value::Null).await });
        let call: Value = serde_json::from_str(&hub.next().await).unwrap();
        assert_eq!(call["method"], "monitors");
        hub.reply(&json!({"id": call["id"], "ok": "[1]"}).to_string())
            .unwrap();
        assert_eq!(asked.await.unwrap().unwrap(), "[1]");
        let h = hub.clone();
        let asked = tokio::spawn(async move { h.ask("act", Value::Null).await });
        let call: Value = serde_json::from_str(&hub.next().await).unwrap();
        hub.reply(&json!({"id": call["id"], "err": "no window 9"}).to_string())
            .unwrap();
        assert!(asked.await.unwrap().is_err());
        // idle: an empty call after POLL
        assert_eq!(hub.next().await, "{}");
    }

    #[tokio::test(start_paused = true)]
    async fn a_taken_call_without_answer_may_still_happen() {
        let hub = Arc::new(Hub::new());
        let err = |r: fdo::Result<String>| match r {
            Err(fdo::Error::Failed(m)) => m,
            other => panic!("{other:?}"),
        };
        // nobody took it: the script is off
        assert_eq!(err(hub.ask("list", Value::Null).await), NO_SCRIPT);
        // taken, then no reply: not "turn the script on"
        let h = hub.clone();
        let asked = tokio::spawn(async move { h.ask("place", Value::Null).await });
        let call: Value = serde_json::from_str(&hub.next().await).unwrap();
        assert_eq!(call["method"], "place");
        assert_eq!(err(asked.await.unwrap()), NO_ANSWER);
    }

    #[tokio::test(start_paused = true)]
    async fn newer_next_ends_the_old_one() {
        let hub = Arc::new(Hub::new());
        let h = hub.clone();
        let old = tokio::spawn(async move { h.next().await });
        tokio::task::yield_now().await;
        let h = hub.clone();
        let new = tokio::spawn(async move { h.next().await });
        // the old one ends at once, without waiting for POLL
        let t = tokio::time::Instant::now();
        assert_eq!(old.await.unwrap(), "{}");
        assert_eq!(t.elapsed(), Duration::ZERO);
        // and the next call goes to the new one
        let h = hub.clone();
        let asked = tokio::spawn(async move { h.ask("list", Value::Null).await });
        let call: Value = serde_json::from_str(&new.await.unwrap()).unwrap();
        assert_eq!(call["method"], "list");
        hub.reply(&json!({"id": call["id"], "ok": "[]"}).to_string())
            .unwrap();
        assert_eq!(asked.await.unwrap().unwrap(), "[]");
    }

    #[test]
    fn only_and_not_show_in() {
        let keys = |text: &str| parse_entry(&format!("[Desktop Entry]\n{text}"));
        assert!(shown_in(&keys(""), "KDE"));
        assert!(shown_in(&keys("OnlyShowIn=GNOME;KDE;"), "KDE"));
        assert!(!shown_in(&keys("OnlyShowIn=GNOME;"), "KDE"));
        assert!(!shown_in(&keys("NotShowIn=KDE;"), "KDE"));
        assert!(shown_in(&keys("NotShowIn=GNOME;"), "KDE"));
        // XDG_CURRENT_DESKTOP may name several, case aside
        assert!(shown_in(&keys("OnlyShowIn=Unity;"), "ubuntu:unity"));
        assert!(!shown_in(&keys("OnlyShowIn=X;"), ""));
    }
}
