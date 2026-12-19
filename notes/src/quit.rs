//! Closing every note window at once (`nero-notes serve` when it is stopped).
//!
//! Each note process catches SIGTERM, SIGINT and SIGHUP and then closes its window the
//! normal way, so it saves first. [`quit_all`] sends SIGTERM to the other note processes
//! that use the same binary and data folder and waits for them.

use eframe::egui;
use std::io::Read as _;
use std::os::fd::FromRawFd as _;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::time::{Duration, Instant};

static QUIT: AtomicBool = AtomicBool::new(false);
static PIPE_W: AtomicI32 = AtomicI32::new(-1);
static CTX: OnceLock<egui::Context> = OnceLock::new();

/// How long [`quit_all`] waits for the windows to save and close before it kills them.
const GRACE: Duration = Duration::from_secs(8);

extern "C" fn on_signal(_: libc::c_int) {
    // only async-signal-safe work here: a flag and one byte into the pipe
    QUIT.store(true, Ordering::SeqCst);
    let fd = PIPE_W.load(Ordering::SeqCst);
    if fd >= 0 {
        // SAFETY: write(2) is async-signal-safe; the fd stays open for the process' life.
        unsafe {
            libc::write(fd, b"q".as_ptr().cast(), 1);
        }
    }
}

/// Catch the stop signals and wake the window when one comes. Call once per process,
/// with the window's context.
pub fn install(ctx: &egui::Context) {
    if CTX.set(ctx.clone()).is_err() {
        return;
    }
    let mut fds = [0; 2];
    // SAFETY: pipe2 fills the two fds; the read end is owned by the thread below.
    if unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_CLOEXEC) } != 0 {
        eprintln!("nero-notes: no quit signal handling (pipe failed)");
        return;
    }
    PIPE_W.store(fds[1], Ordering::SeqCst);
    // SAFETY: fds[0] is a fresh fd nobody else owns.
    let mut rd = unsafe { std::fs::File::from_raw_fd(fds[0]) };
    std::thread::spawn(move || {
        let mut b = [0u8; 1];
        while rd.read(&mut b).is_ok_and(|n| n > 0) {
            if let Some(ctx) = CTX.get() {
                ctx.request_repaint();
            }
        }
    });
    catch_early();
    // a signal that came before the window (waiting for the keyring): close at once
    if requested() {
        ctx.request_repaint();
    }
}

/// Catch the stop signals from the very start of a note or `serve` process, before any
/// window exists: a stop or logout while it waits for the keyring then only sets the flag (the window closes, saving, on its first frame),
/// instead of ending the process halfway. [`install`] adds the wake-up pipe later.
/// Programs started later get the default actions back (handlers do not survive exec).
pub fn catch_early() {
    let handler = on_signal as extern "C" fn(libc::c_int) as libc::sighandler_t;
    for sig in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // SAFETY: the handler only touches atomics and calls write(2) on a valid or -1
        // (skipped) descriptor.
        unsafe {
            libc::signal(sig, handler);
        }
    }
}

/// Repaint the moment file `name` in `dir` is written (inotify), e.g. the "Hide notes"
/// marker, so every note fades out together instead of at its next 1-2 s wake-up.
/// Without it (inotify failed) the regular wake-ups still find the file, only later.
pub fn watch_file(ctx: &egui::Context, dir: &Path, name: &str) {
    let dir = match std::ffi::CString::new(dir.as_os_str().as_encoded_bytes()) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("nero-notes: not watching {name} ({e})");
            return;
        }
    };
    // SAFETY: a plain syscall with no pointers.
    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        eprintln!("nero-notes: not watching {name} (inotify failed)");
        return;
    }
    // SAFETY: fd is a fresh inotify fd nobody else owns (the File closes it).
    let mut f = unsafe { std::fs::File::from_raw_fd(fd) };
    // SAFETY: fd is open (owned by `f`), `dir` is a valid NUL-terminated path.
    if unsafe {
        libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO)
    } < 0
    {
        eprintln!("nero-notes: not watching {name} (inotify failed)");
        return;
    }
    let ctx = ctx.clone();
    let name = name.to_owned();
    std::thread::spawn(move || {
        let mut buf = [0u8; 4096];
        while let Ok(n) = f.read(&mut buf) {
            if n == 0 {
                break;
            }
            // events: wd i32, mask u32, cookie u32, len u32, then a NUL-padded name
            let mut i = 0;
            while i + 16 <= n {
                let len =
                    u32::from_ne_bytes(buf[i + 12..i + 16].try_into().unwrap_or_default()) as usize;
                let got = &buf[i + 16..(i + 16 + len).min(n)];
                if got.split(|b| *b == 0).next() == Some(name.as_bytes()) {
                    ctx.request_repaint();
                }
                i += 16 + len;
            }
        }
    });
}

/// A stop signal came in: the window should close (and save) now.
pub fn requested() -> bool {
    QUIT.load(Ordering::SeqCst)
}

/// The running binary as `/proc/<pid>/exe` shows it, without the " (deleted)" mark that
/// appears once the file was replaced by a new install.
pub fn exe_of(pid: &str) -> Option<PathBuf> {
    // lint-allow(swallowed-error): another user's or a gone process is simply not ours
    let p = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
    let s = p.to_string_lossy();
    Some(PathBuf::from(s.strip_suffix(" (deleted)").unwrap_or(&s)))
}

/// The data folder of process `pid`, resolved the way that process resolves it
/// (`NERO_NOTES_DATA_DIR`, else `XDG_DATA_HOME`, else `HOME`; relative to its own working
/// folder), with symlinks and a trailing `/` gone. `XDG_DATA_HOME=/tmp/t nero-notes` is
/// another set of notes than the user's; `NERO_NOTES_DATA_DIR=~/.local/share/nero-notes`
/// the same.
fn data_dir_of(pid: &str) -> Option<PathBuf> {
    // lint-allow(swallowed-error): another user's or a gone process is simply not ours
    let env = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
    let get = |name: &str| {
        let key = format!("{name}=");
        env.split(|&b| b == 0)
            .find_map(|kv| kv.strip_prefix(key.as_bytes()))
            // the raw bytes, as my_data_dir has them: a lossy copy of a non-UTF-8 path never matches
            .map(|v| <std::ffi::OsString as std::os::unix::ffi::OsStringExt>::from_vec(v.to_vec()))
    };
    let dir = crate::store::data_dir_in(get);
    let dir = if dir.is_absolute() {
        dir
    } else {
        std::fs::read_link(format!("/proc/{pid}/cwd"))
            // lint-allow(swallowed-error): another user's or a gone process is simply not ours
            .ok()?
            .join(dir)
    };
    Some(resolved(dir))
}

fn resolved(dir: PathBuf) -> PathBuf {
    // lint-allow(swallowed-error): a folder not made yet compares by its plain path
    std::fs::canonicalize(&dir).unwrap_or(dir)
}

/// This process' own data folder, resolved like [`data_dir_of`].
fn my_data_dir() -> PathBuf {
    let dir = crate::store::data_dir();
    resolved(if dir.is_absolute() {
        dir
    } else {
        std::env::current_dir().unwrap_or_default().join(dir)
    })
}

/// Whether a process is a note window (`nero-notes note ...`), judged by its command
/// line: the only ones with something to save. `serve`, `show` and the rest are left
/// alone (another `serve` stops on its own; a TERM from here would kill a `status`).
fn handles_stop(pid: &str) -> bool {
    let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    let args: Vec<&[u8]> = raw
        .split(|b| *b == 0)
        .skip(1)
        .filter(|a| !a.is_empty())
        .collect();
    matches!(command_word(&args), Some(b"note" | b"board-window"))
}

/// The first word that is not a flag, as `main` reads it: the value after `--at` is
/// no command (`nero-notes --at 10,20 note --new` is a note, not "10,20").
fn command_word<'a>(args: &[&'a [u8]]) -> Option<&'a [u8]> {
    args.iter()
        .enumerate()
        .find(|(i, a)| !a.starts_with(b"-") && (*i == 0 || args[i - 1] != b"--at"))
        .map(|(_, a)| *a)
}

/// Other note processes of this user, with the same binary and the same data folder.
fn others(exe: &Path) -> Vec<i32> {
    let me = std::process::id().to_string();
    let my_data = my_data_dir();
    let Ok(rd) = std::fs::read_dir("/proc") else {
        return Vec::new();
    };
    rd.flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|pid| pid.bytes().all(|b| b.is_ascii_digit()) && *pid != me)
        .filter(|pid| exe_of(pid).as_deref() == Some(exe))
        .filter(|pid| data_dir_of(pid).as_deref() == Some(my_data.as_path()))
        .filter(|pid| handles_stop(pid))
        .filter_map(|pid| pid.parse().ok())
        .collect()
}

/// A pidfd for `pid`; Err(true) when the process is already gone (ESRCH), Err(false)
/// when pidfds do not work here (old kernel, seccomp).
fn pidfd_open(pid: i32) -> Result<i32, bool> {
    // SAFETY: plain syscall; returns a new descriptor or -1.
    let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
    if fd >= 0 {
        Ok(fd as i32)
    } else {
        Err(std::io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
    }
}

fn alive(pid: i32) -> bool {
    // zombies (and dead ones, state X) count as gone: they have already closed and saved
    std::fs::read_to_string(format!("/proc/{pid}/stat"))
        .ok()
        .and_then(|s| s.rsplit_once(") ").map(|(_, r)| !r.starts_with(['Z', 'X'])))
        // lint-allow(result-to-default): no stat file means the process has exited
        .unwrap_or(false)
}

/// Whether the process is still running. With a pidfd: it turns readable once that very
/// process has exited (zombie or reaped), so a reused pid cannot look alive; `/proc`
/// would wait out the whole grace period and then report a "kill".
fn alive_fd(pid: i32, fd: Option<i32>) -> bool {
    match fd {
        Some(fd) => {
            let mut p = libc::pollfd {
                fd,
                events: libc::POLLIN,
                revents: 0,
            };
            // SAFETY: one pollfd on a descriptor we own, no wait.
            let n = unsafe { libc::poll(&mut p, 1, 0) };
            if n < 0 {
                alive(pid)
            } else {
                p.revents & libc::POLLIN == 0
            }
        }
        None => alive(pid),
    }
}

/// Ask every note window to save and close; kill whatever is
/// still there after the grace period. Returns how many closed by themselves (their
/// edits saved) and how many had to be killed (unsaved edits lost).
pub fn quit_all() -> (usize, usize) {
    let exe = std::env::current_exe().unwrap_or_default();
    let exe = PathBuf::from(
        exe.to_string_lossy()
            .strip_suffix(" (deleted)")
            .unwrap_or(&exe.to_string_lossy())
            .to_owned(),
    );
    let pids = others(&exe);
    // A pidfd names this very process: if it exits during the grace period and the pid
    // is handed out again, a signal through it cannot hit the newcomer.
    // Checked again after opening it: the pid may have been reused between the scan
    // and the open; then the pidfd names a stranger and is dropped.
    let my_data = my_data_dir();
    let still_ours = |p: i32| {
        let pid = p.to_string();
        exe_of(&pid).as_deref() == Some(exe.as_path())
            && data_dir_of(&pid).as_deref() == Some(my_data.as_path())
    };
    let fds: Vec<(i32, Option<i32>)> = pids
        .iter()
        .filter_map(|&p| match pidfd_open(p) {
            Ok(fd) if still_ours(p) => Some((p, Some(fd))),
            Ok(fd) => {
                // SAFETY: closing a descriptor we just opened.
                unsafe {
                    libc::close(fd);
                }
                None
            }
            // exited between the scan and the open: its pid may already be someone else's
            Err(true) => None,
            Err(false) => still_ours(p).then_some((p, None)),
        })
        .collect();
    let count = fds.len();
    let signal = |p: i32, fd: Option<i32>, sig: i32| match fd {
        // SAFETY: plain syscall on a pidfd we own.
        Some(fd) => unsafe {
            libc::syscall(
                libc::SYS_pidfd_send_signal,
                fd,
                sig,
                std::ptr::null::<libc::siginfo_t>(),
                0,
            );
        },
        // no pidfd (old kernel): check it is still ours (binary AND data folder) right
        // before the signal; a reused pid of a test nero-notes on other data must be spared
        None => {
            if still_ours(p) {
                // SAFETY: plain syscall on a pid we just checked.
                unsafe {
                    libc::kill(p, sig);
                }
            }
        }
    };
    for &(p, fd) in &fds {
        signal(p, fd, libc::SIGTERM);
    }
    let start = Instant::now();
    while start.elapsed() < GRACE && fds.iter().any(|&(p, fd)| alive_fd(p, fd)) {
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut killed = 0;
    for &(p, fd) in fds.iter().filter(|&&(p, fd)| alive_fd(p, fd)) {
        eprintln!("nero-notes: process {p} did not close in time; killing it");
        signal(p, fd, libc::SIGKILL);
        killed += 1;
    }
    for (_, fd) in fds {
        if let Some(fd) = fd {
            // SAFETY: closing a descriptor we opened.
            unsafe {
                libc::close(fd);
            }
        }
    }
    (count - killed, killed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn the_value_after_at_is_no_command() {
        let w = |a: &[&str]| {
            command_word(&a.iter().map(|s| s.as_bytes()).collect::<Vec<_>>())
                .map(|b| String::from_utf8_lossy(b).into_owned())
        };
        assert_eq!(
            w(&["--at", "10,20", "note", "--new"]).as_deref(),
            Some("note")
        );
        assert_eq!(w(&["--at", "10,20"]), None);
        assert_eq!(w(&["serve"]).as_deref(), Some("serve"));
        assert_eq!(w(&["--wayland"]), None);
    }

    fn env<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
        move |k| {
            vars.iter()
                .find(|(n, _)| *n == k)
                .map(|(_, v)| OsString::from(*v))
        }
    }

    #[test]
    fn data_dir_follows_the_same_rules() {
        let d = crate::store::data_dir_in;
        assert_eq!(
            d(env(&[("HOME", "/home/u")])),
            PathBuf::from("/home/u/.local/share/nero-notes")
        );
        assert_eq!(
            d(env(&[("HOME", "/home/u"), ("XDG_DATA_HOME", "/tmp/t")])),
            PathBuf::from("/tmp/t/nero-notes")
        );
        // a relative XDG_DATA_HOME is ignored, as the dirs crate does
        assert_eq!(
            d(env(&[("HOME", "/home/u"), ("XDG_DATA_HOME", "rel")])),
            PathBuf::from("/home/u/.local/share/nero-notes")
        );
        assert_eq!(
            d(env(&[("HOME", "/home/u"), ("NERO_NOTES_DATA_DIR", "/d/")])),
            PathBuf::from("/d/")
        );
        // a trailing / is the same folder
        assert_eq!(PathBuf::from("/d/"), PathBuf::from("/d"));
    }

    #[test]
    fn own_process_matches_itself() {
        let me = std::process::id().to_string();
        assert_eq!(data_dir_of(&me), Some(my_data_dir()));
    }
}
