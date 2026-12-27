//! nero-notes: sticky notes for the Nero desktop, one small window and process per note.
//! Taken out of Planner (0.21.11); the notes look and work the same.

/// `eprintln!` that never panics: it does when stderr is gone (the terminal or Settings that
/// started a note closed), and that panic would come before a failed save is shown.
macro_rules! elog {
    ($($t:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($t)*);
    }};
}

mod board;
mod crypt;
mod dated;
mod history;
mod import;
mod notes;
mod quit;
mod store;
mod theme;
mod tray;
mod x11;

const HELP: &str = "\
nero-notes - sticky notes

USAGE:
    nero-notes serve            open the saved notes and stay until stopped (systemd);
                                on SIGTERM/SIGINT every note saves and closes
    nero-notes show [notes|board]   open every note and the board, hidden ones too
                                (only the notes, or only the board)
    nero-notes hide [notes|board]   hide every open note and the board (kept, shown
                                again by `show`)
    nero-notes new [--at X,Y]   a new empty note (at X,Y, else at the pointer)
    nero-notes board            open the board (an endless canvas for pictures, links, text);
                                on when \"board\": true in settings.json
    nero-notes status           the number of open notes (the board counts as one)
    nero-notes import-planner   copy Planner's notes here (once; Planner's are left alone)
    nero-notes recovery-code    print the data key as a recovery code (keep it safe)
    nero-notes restore-key      put the key back in the keyring (asks for the code, or reads
                                it from stdin)
    nero-notes note --new [--at X,Y]   new note (internal)
    nero-notes note <id>        open one note (internal)
    nero-notes board-window     the board's window (internal)

OPTIONS:
    --wayland      run as a native Wayland client (window positions are then not restored)
    -h, --help     this help
    -V, --version  version

Data: $NERO_NOTES_DATA_DIR, else $XDG_DATA_HOME/nero-notes (default ~/.local/share/nero-notes),
encrypted with a key kept in the GNOME keyring. Opacity: ~/.config/nero-notes/settings.json
{\"opacity\": 0.3-1.0}.
";

/// The flags nero-notes knows (`--at` takes a value: `--at X,Y` or `--at=X,Y`).
const FLAGS: [&str; 7] = [
    "-h",
    "--help",
    "-V",
    "--version",
    "--wayland",
    "--new",
    "--at",
];

fn main() {
    // `--at=X,Y` is `--at X,Y`
    let args: Vec<String> = std::env::args()
        .skip(1)
        .flat_map(|a| match a.strip_prefix("--at=") {
            Some(v) => vec!["--at".to_owned(), v.to_owned()],
            None => vec![a],
        })
        .collect();
    // a typo must not do something else without a word
    // (the value after --at may start with '-': a position left of the main screen)
    if let Some(bad) = args.iter().enumerate().find(|(i, a)| {
        a.starts_with("--") && !FLAGS.contains(&a.as_str()) && (*i == 0 || args[i - 1] != "--at")
    }) {
        elog!("nero-notes: unknown option {:?}\n\n{HELP}", bad.1);
        std::process::exit(2);
    }
    let has = |f: &str| args.iter().any(|a| a == f);
    if has("-h") || has("--help") {
        print!("{HELP}");
        return;
    }
    if has("-V") || has("--version") {
        println!("nero-notes {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if has("--wayland") {
        // SAFETY: single-threaded at this point.
        unsafe { std::env::set_var("NERO_NOTES_WAYLAND", "1") };
    } else if std::env::var_os("DISPLAY").is_some() {
        // Use X11/XWayland: on native Wayland an app cannot place its own windows,
        // so notes could not come back where you left them.
        // SAFETY: single-threaded at this point, before any library reads the environment.
        unsafe { std::env::remove_var("WAYLAND_DISPLAY") };
    }

    // the value after `--at` is not a positional argument: `note --at X,Y <id>` would
    // otherwise take "X,Y" as the id
    let positional: Vec<&str> = args
        .iter()
        .enumerate()
        .filter(|(i, a)| !a.starts_with("--") && (*i == 0 || args[i - 1] != "--at"))
        .map(|(_, a)| a.as_str())
        .collect();
    let cmd = positional.first().copied();
    no_core_dumps();
    // owner-only data folder (not for `status`, polled often and read-only); a failure
    // is only reported (the files are encrypted anyway)
    if cmd != Some("status")
        && let Err(e) = store::make_data_private()
    {
        elog!(
            "nero-notes: cannot make {} owner-only: {e}",
            store::data_dir().display()
        );
    }
    // the processes that save or start notes: a stop signal from here on ends them the
    // normal way (a note saves first; `serve` and `show` stop before the next launch)
    if matches!(cmd, Some("note" | "board-window" | "serve" | "show")) {
        quit::catch_early();
    }
    // a bad `--at` ("10x20", "NaN,0", nothing after it) is said, not dropped
    let at = match args.iter().position(|a| a == "--at") {
        Some(i) => match args.get(i + 1).and_then(|s| parse_xy(s)) {
            Some(xy) => Some(xy),
            None => {
                elog!("nero-notes: --at needs X,Y (two numbers)\n\n{HELP}");
                std::process::exit(2);
            }
        },
        None => None,
    };
    // `show notes`, `hide board`: only those; nothing after it: both
    let part = || match positional.get(1).copied() {
        None => (true, true),
        Some("notes") => (true, false),
        Some("board") => (false, true),
        Some(w) => {
            elog!("nero-notes: show and hide take notes or board, not {w:?}\n\n{HELP}");
            std::process::exit(2);
        }
    };
    let result = match cmd {
        Some("serve") => {
            serve();
            Ok(())
        }
        Some("show") => {
            let (n, b) = part();
            notes::wait_for_key();
            let n = notes::open_all(/* all = */ true, n, b);
            println!("nero-notes: opened {n} note(s)");
            Ok(())
        }
        Some("hide") => {
            let (n, b) = part();
            match notes::hide_all(n, b) {
                Ok(n) => {
                    println!("nero-notes: hid {n} note(s)");
                    Ok(())
                }
                Err(e) => fail(&format!("cannot hide the notes: {e}")),
            }
        }
        Some("new") => {
            // the eye passes the pointer: XWayland only knows where it was over an X window
            let xy = at.map(|[x, y]| format!("{x},{y}"));
            let mut a = vec!["note", "--new"];
            if let Some(xy) = xy.as_deref() {
                a.extend(["--at", xy]);
            }
            let mut child = match notes::self_cmd(&a).and_then(|mut c| c.spawn()) {
                Ok(c) => c,
                Err(e) => fail(&format!("cannot open a new note: {e}")),
            };
            // the note says why on the shared stderr; a quick failure (no key, no display)
            // also has to show in the exit status, the eye only warns on that.
            // shortcut: a failure after the wait (a key prompt dismissed later) still exits 0
            let until = std::time::Instant::now() + std::time::Duration::from_millis(1500);
            while std::time::Instant::now() < until {
                match child.try_wait() {
                    Ok(Some(st)) if !st.success() => fail("the new note did not open"),
                    Ok(Some(_)) | Err(_) => break,
                    Ok(None) => std::thread::sleep(std::time::Duration::from_millis(50)),
                }
            }
            Ok(())
        }
        Some("board") => match notes::spawn_self(&["board-window"]) {
            Ok(()) => Ok(()),
            Err(e) => fail(&format!("cannot open the board: {e}")),
        },
        Some("board-window") => board::run_board(),
        Some("status") => {
            println!("{}", notes::open_count());
            Ok(())
        }
        Some("import-planner") => match import::import_planner() {
            Ok(r) => {
                for id in &r.skipped {
                    println!("nero-notes: note {id} is here already, skipped");
                }
                println!(
                    "nero-notes: imported {} note(s), {} skipped, {} failed",
                    r.copied,
                    r.skipped.len(),
                    r.failed
                );
                if r.failed > 0 {
                    std::process::exit(1);
                }
                Ok(())
            }
            Err(e) => fail(&format!("import-planner: {e}")),
        },
        Some("recovery-code") => {
            if let Err(e) = crypt::init() {
                fail(&e.to_string());
            }
            match crypt::recovery_code() {
                Some(code) => {
                    println!("{}", code.as_str());
                    Ok(())
                }
                None => fail("the data key is not loaded"),
            }
        }
        Some("restore-key") => {
            let code = match positional.get(1) {
                Some(c) => zeroize::Zeroizing::new((*c).to_owned()),
                None => {
                    if std::io::IsTerminal::is_terminal(&std::io::stdin()) {
                        elog!("Recovery code:");
                    }
                    let mut line = zeroize::Zeroizing::new(String::with_capacity(128));
                    if let Err(e) = std::io::stdin().read_line(&mut line) {
                        fail(&format!("cannot read the code: {e}"));
                    }
                    line
                }
            };
            match crypt::restore(code.trim()) {
                Ok(()) => {
                    println!("nero-notes: key restored to the keyring");
                    Ok(())
                }
                Err(e) => fail(&e.to_string()),
            }
        }
        Some("note") => {
            if has("--new") {
                // no spot given: at the pointer, a little up and left, so it opens under
                // the hand; XWayland put it at (0,0), which no monitor covers on some layouts
                let at = at.or_else(|| {
                    x11::pointer_points().map(|[x, y]| {
                        let [dx, dy] = notes::UNDER_HAND;
                        [(x - dx).max(0.0), (y - dy).max(0.0)]
                    })
                });
                notes::run_note(None, at)
            } else {
                match positional.get(1).filter(|s| parse_xy(s).is_none()) {
                    Some(id) => notes::run_note(Some((*id).to_owned()), None),
                    None => {
                        elog!("nero-notes: `note` needs an id or --new\n\n{HELP}");
                        std::process::exit(2);
                    }
                }
            }
        }
        Some(other) => {
            elog!("nero-notes: unknown command {other:?}\n\n{HELP}");
            std::process::exit(2);
        }
        None => {
            eprint!("{HELP}");
            std::process::exit(2);
        }
    };
    if let Err(e) = result {
        fail(&e.to_string());
    }
}

fn fail(msg: &str) -> ! {
    elog!("nero-notes: {msg}");
    std::process::exit(1);
}

/// `serve`: open the notes that are not hidden, then wait for a stop signal; on it, ask
/// every note window (also ones `show` or `new` opened later, wherever they were started)
/// to save and close, then exit 0. Under systemd the notes started here get the stop
/// signal from systemd as well; a second TERM to a closing note does no harm.
fn serve() {
    notes::wait_for_key();
    let n = store::sweep_stale_tmp();
    if n > 0 {
        elog!("nero-notes: removed {n} temp file(s) of saves that were cut off");
    }
    let n = notes::open_all(
        /* all = */ false, /* notes = */ true, /* board = */ true,
    );
    println!("nero-notes: opened {n} note(s)");
    // off GNOME the tray icon stands in for the eye extension
    if tray::wanted(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default()) {
        tray::start();
    }
    while !quit::requested() {
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let (closed, killed) = quit::quit_all();
    if killed > 0 {
        // their unsaved edits are lost: say so where the count is read
        println!("nero-notes: closed {closed} note(s), killed {killed} that did not close in time");
    } else {
        println!("nero-notes: closed {closed} note(s)");
    }
}

fn parse_xy(s: &str) -> Option<[f32; 2]> {
    let (x, y) = s.split_once(',')?;
    // "NaN" and "inf" parse as f32: a NaN spot is saved as null and the note file then
    // cannot be read back
    let n = |t: &str| t.trim().parse::<f32>().ok().filter(|v| v.is_finite());
    Some([n(x)?, n(y)?])
}

/// No core dumps: a crash would otherwise leave a copy of memory, with the unlocked data
/// key and the notes, in systemd-coredump's store on disk.
fn no_core_dumps() {
    let zero = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    // SAFETY: setrlimit only reads the struct we pass.
    if unsafe { libc::setrlimit(libc::RLIMIT_CORE, &zero) } != 0 {
        elog!(
            "nero-notes: cannot turn core dumps off: {}",
            std::io::Error::last_os_error()
        );
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn xy() {
        assert_eq!(super::parse_xy("10,20.5"), Some([10.0, 20.5]));
        assert_eq!(super::parse_xy("abc"), None);
        // a NaN spot would be saved as null and the note could not be read back
        assert_eq!(super::parse_xy("NaN,0"), None);
        assert_eq!(super::parse_xy("0,inf"), None);
    }
}
