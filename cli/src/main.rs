//! The `nero` command. Everything it decides is in the core crate
//! (`core/src/sysmon.rs`, `core/src/taskbar.rs`, both tested without a desktop);
//! this crate reads files, runs programs and prints.
//!
//! ```text
//! nero sysmon                                the Argos system monitor (what Argos runs every second)
//! nero taskbar setup [--monitor CONNECTOR]   Windows-like taskbar, system monitor, Argos buttons
//! nero taskbar undo                          put back what the setup changed
//! ```

// In place of std's, which panic when the reader is gone (`nero taskbar setup | head -1`):
// a setup would stop halfway.
macro_rules! println {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}
macro_rules! eprintln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}

mod sysmon;
mod taskbar;

const HELP: &str = "nero: Nero's command line tool

  nero sysmon                                Argos panel text: network, RAM, CPU, GPU
  nero taskbar setup [--monitor CONNECTOR]   Dash to Panel at the bottom of every monitor, the
                                             system monitor in Argos, and (with --monitor, e.g.
                                             DP-1) the Argos buttons on that monitor's taskbar
  nero taskbar undo                          put back what setup changed (Dash to Panel settings,
                                             Ubuntu Dock, the Argos script, the split extension)
  nero --version

Exit status: 0 done, 1 failed (also: nothing to undo), 2 wrong arguments.

Needs Dash to Panel (and Argos for the system monitor) from extensions.gnome.org.";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let code = match args.first().map(String::as_str) {
        Some("sysmon") => sysmon::run(&args[1..]),
        Some("taskbar") => taskbar::run_args(&args[1..]),
        Some("--version" | "version") => {
            println!("nero {}", env!("CARGO_PKG_VERSION"));
            0
        }
        Some("--help" | "-h" | "help") | None => {
            println!("{HELP}");
            0
        }
        Some(other) => {
            eprintln!("nero: unknown command {other}\n\n{HELP}");
            2
        }
    };
    std::process::exit(code);
}
