//! The tray icon outside GNOME (KDE Plasma and other StatusNotifierItem trays):
//! what the GNOME eye extension does, run inside `nero-notes serve`.
//!   click  show the notes, or hide them all while one is open (the board stays)
//!   menu   Notes and Board switches, New note, restart or stop the service
//! The icon is the open eye while a note is open, the shut eye while none is.
use crate::notes;
use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, StandardItem};
use std::time::Duration;

/// What the tray shows: open notes (the board not counted) and whether the board is open.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct State {
    pub notes: usize,
    pub board: bool,
}

pub fn state() -> State {
    // the notes counted apart: open_count() less a board that closed in between went below 0
    State {
        notes: notes::open_notes(),
        board: notes::is_open(&crate::board::lock_path()),
    }
}

/// The menu's first line.
pub fn summary(s: State) -> String {
    let n = s.notes;
    format!("{n} note{} open", if n == 1 { "" } else { "s" })
}

/// Off GNOME, where the eye extension is the tray.
pub fn wanted(current_desktop: &str) -> bool {
    !current_desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("GNOME"))
}

struct Tray(State);

/// Show or hide notes and/or the board, off the tray's thread (showing waits for windows).
fn show_hide(hide: bool, n: bool, b: bool) {
    std::thread::spawn(move || {
        if hide {
            if let Err(e) = notes::hide_all(n, b) {
                elog!("nero-notes: tray: cannot hide: {e}");
            }
        } else {
            notes::open_all(/* all = */ true, n, b);
        }
    });
}

fn run(what: &str, args: &[&str]) {
    let r = if what == "self" {
        notes::spawn_self(args)
    } else {
        std::process::Command::new(what)
            .args(args)
            .spawn()
            .map(|_| ())
    };
    if let Err(e) = r {
        elog!("nero-notes: tray: {what} {args:?}: {e}");
    }
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "nero-notes".into()
    }
    fn title(&self) -> String {
        "Nero Notes".into()
    }
    fn icon_name(&self) -> String {
        if self.0.notes > 0 {
            "view-visible"
        } else {
            "view-hidden"
        }
        .into()
    }
    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip {
            title: "Nero Notes".into(),
            description: summary(self.0),
            ..Default::default()
        }
    }
    fn activate(&mut self, _x: i32, _y: i32) {
        show_hide(self.0.notes > 0, /* n = */ true, /* b = */ false);
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        vec![
            StandardItem {
                label: summary(self.0),
                enabled: false,
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Notes".into(),
                checked: self.0.notes > 0,
                activate: Box::new(|t: &mut Self| {
                    show_hide(t.0.notes > 0, /* n = */ true, /* b = */ false)
                }),
                ..Default::default()
            }
            .into(),
            CheckmarkItem {
                label: "Board".into(),
                checked: self.0.board,
                activate: Box::new(|t: &mut Self| {
                    // off GNOME no settings page turns the board on, so opening it here does
                    if !t.0.board
                        && !crate::store::read_board_settings().is_some_and(|s| s.board)
                        && let Err(e) = crate::store::write_setting("board", true.into())
                    {
                        elog!("nero-notes: tray: cannot turn the board on: {e}");
                    }
                    show_hide(t.0.board, /* n = */ false, /* b = */ true)
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "New note".into(),
                icon_name: "list-add".into(),
                activate: Box::new(|_: &mut Self| run("self", &["note", "--new"])),
                ..Default::default()
            }
            .into(),
            ksni::MenuItem::Separator,
            StandardItem {
                label: "Restart the notes service".into(),
                activate: Box::new(|_: &mut Self| {
                    run("systemctl", &["--user", "restart", "nero-notes.service"])
                }),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Stop the notes service".into(),
                activate: Box::new(|_: &mut Self| {
                    run("systemctl", &["--user", "stop", "nero-notes.service"])
                }),
                ..Default::default()
            }
            .into(),
        ]
    }
}

/// Start the tray icon and keep it in step with the notes (a cheap lock check each
/// second). A desktop without a tray only gets a line in the log.
pub fn start() {
    std::thread::spawn(|| {
        // a tray watcher that starts after us (login order) still gets the icon
        let handle = match Tray(state()).assume_sni_available(true).spawn() {
            Ok(h) => h,
            Err(e) => return elog!("nero-notes: no tray icon: {e}"),
        };
        let mut last = state();
        while !crate::quit::requested() {
            std::thread::sleep(Duration::from_secs(1));
            let now = state();
            if now != last {
                last = now;
                if handle.update(|t| t.0 = now).is_none() {
                    return; // the tray service is gone
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tray_only_off_gnome() {
        assert!(!wanted("GNOME"));
        assert!(!wanted("ubuntu:GNOME"));
        assert!(!wanted("gnome"));
        assert!(wanted("KDE"));
        assert!(wanted(""));
        assert!(wanted("X-Cinnamon"));
    }

    #[test]
    fn summary_counts() {
        assert_eq!(
            summary(State {
                notes: 1,
                board: true
            }),
            "1 note open"
        );
        assert_eq!(
            summary(State {
                notes: 0,
                board: false
            }),
            "0 notes open"
        );
        assert_eq!(
            summary(State {
                notes: 3,
                board: false
            }),
            "3 notes open"
        );
    }
}
