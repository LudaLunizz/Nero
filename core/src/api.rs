//! Nero's window API (the `io.github.LudaLunizz.Nero.Windows` D-Bus interface that
//! nero-layout exports, and that the `nero-mcp` helper calls). The JS reports
//! GNOME's windows and monitors; this file decides what is listed, checks every
//! request and answers with the steps to carry out. Positions are shares (0..1)
//! of a monitor's work area, the same unit nero-layout saves.

use crate::Rect;
use crate::layout_model::{Action, Monitor};
use serde::{Deserialize, Serialize};

/// A window as GNOME shows it now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Win {
    pub id: u64,
    pub title: String,
    pub app: Option<String>,
    pub normal: bool,
    pub skip_taskbar: bool,
    pub transient: bool,
    pub monitor: i64,
    pub frame: Rect,
    pub workspace: Option<i64>,
    pub maximized: bool,
    pub fullscreen: bool,
    pub minimized: bool,
    pub focused: bool,
}

/// A window as the API lists it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Listed {
    pub id: u64,
    pub title: String,
    pub app: Option<String>,
    pub connector: Option<String>,
    pub workspace: Option<i64>,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub maximized: bool,
    pub fullscreen: bool,
    pub minimized: bool,
    pub focused: bool,
}

fn share(v: f64, total: f64) -> f64 {
    if total <= 0.0 {
        return 0.0;
    }
    round3(v / total)
}

fn round3(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

/// Start and size as shares. The end is rounded, not the size: rounded apart they can
/// add up to 1.001, and `place` would refuse the spot `list` just gave.
fn shares(from: f64, size: f64, total: f64) -> (f64, f64) {
    let a = share(from, total);
    (a, round3(share(from + size, total) - a))
}

/// The app windows (what a taskbar shows), in the order given (JS sends
/// stacking order, bottom first), with their place as shares of the work area.
pub fn list(wins: &[Win], monitors: &[Monitor]) -> Vec<Listed> {
    wins.iter()
        .filter(|w| w.normal && !w.skip_taskbar && !w.transient)
        .map(|w| {
            let m = usize::try_from(w.monitor)
                .ok()
                .and_then(|i| monitors.get(i));
            let wa = m.map_or(w.frame, |m| m.work_area);
            let (x, width) = shares(w.frame.x - wa.x, w.frame.width, wa.width);
            let (y, height) = shares(w.frame.y - wa.y, w.frame.height, wa.height);
            Listed {
                id: w.id,
                title: w.title.clone(),
                app: w.app.clone(),
                connector: m.and_then(|m| m.connector.clone()),
                workspace: w.workspace,
                x,
                y,
                width,
                height,
                maximized: w.maximized,
                fullscreen: w.fullscreen,
                minimized: w.minimized,
                focused: w.focused,
            }
        })
        .collect()
}

/// The monitors as the API lists them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListedMonitor {
    pub index: usize,
    pub connector: Option<String>,
    pub work_area: Rect,
    pub primary: bool,
}

pub fn monitors(monitors: &[Monitor], primary: i64) -> Vec<ListedMonitor> {
    monitors
        .iter()
        .enumerate()
        .map(|(i, m)| ListedMonitor {
            index: i,
            connector: m.connector.clone(),
            work_area: m.work_area,
            primary: i64::try_from(i).is_ok_and(|i| i == primary),
        })
        .collect()
}

/// The window being placed, as it is now.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaceWin {
    pub normal: bool,
    pub monitor: i64,
    pub maximized: bool,
    pub any_maximized: bool,
    pub fullscreen: bool,
    pub minimized: bool,
}

/// What `Place` asks for: a spot on a monitor, as shares of its work area.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Spot {
    pub connector: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Smallest window side, as a share of the work area.
const MIN_SHARE: f64 = 0.05;
/// Rounding room for "x + width <= 1".
const EPS: f64 = 1e-6;

/// The steps that put `w` on `spot`, or why not.
pub fn place(w: &PlaceWin, spot: &Spot, monitors: &[Monitor]) -> Result<Vec<Action>, String> {
    if !w.normal {
        return Err("only app windows can be placed".into());
    }
    let s = [spot.x, spot.y, spot.width, spot.height];
    if s.iter().any(|v| !v.is_finite()) {
        return Err("x, y, width and height must be numbers".into());
    }
    if spot.x < 0.0 || spot.y < 0.0 {
        return Err("x and y must be 0 or more".into());
    }
    if spot.width < MIN_SHARE || spot.height < MIN_SHARE {
        return Err(format!("width and height must be at least {MIN_SHARE}"));
    }
    if spot.x + spot.width > 1.0 + EPS || spot.y + spot.height > 1.0 + EPS {
        return Err("the spot must fit on the monitor (x + width and y + height at most 1)".into());
    }
    let (index, m) = monitors
        .iter()
        .enumerate()
        .find(|(_, m)| m.connector.as_deref() == Some(spot.connector.as_str()))
        .ok_or_else(|| format!("no monitor {:?}", spot.connector))?;
    // lint-allow(flattened-error): the error is the text shown to the JS caller, there is no source to keep
    let index = i64::try_from(index).map_err(|e| e.to_string())?;
    let wa = m.work_area;
    // edges rounded, not sizes: rounding x and width apart can end 1 px past the work area
    let (left, top) = (
        (wa.x + spot.x * wa.width).round(),
        (wa.y + spot.y * wa.height).round(),
    );
    let rect = Rect::new(
        left,
        top,
        (wa.x + (spot.x + spot.width) * wa.width).round() - left,
        (wa.y + (spot.y + spot.height) * wa.height).round() - top,
    );
    let mut steps = vec![];
    if w.fullscreen {
        steps.push(Action::Unfullscreen);
    }
    if w.maximized || w.any_maximized {
        steps.push(Action::Unmaximize);
    }
    if w.minimized {
        steps.push(Action::Unminimize);
    }
    if w.monitor != index {
        steps.push(Action::ToMonitor { monitor: index });
    }
    steps.push(Action::MoveResize { rect });
    Ok(steps)
}

/// What `Act` can do to a window.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Act {
    Focus,
    Maximize,
    Unmaximize,
    Minimize,
    Close,
    /// Window standby (nero-layout `standby` setting): stop drawing until woken.
    Standby,
    Wake,
}

/// `name` checked against the actions `Act` knows.
pub fn act(name: &str) -> Result<Act, String> {
    serde_json::from_value(serde_json::Value::String(name.into())).map_err(|_| {
        format!(
            "unknown action {name:?} (focus, maximize, unmaximize, minimize, close, standby, wake)"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mons() -> Vec<Monitor> {
        vec![
            Monitor {
                connector: Some("DP-1".into()),
                work_area: Rect::new(0.0, 32.0, 2560.0, 1408.0),
            },
            Monitor {
                connector: Some("HDMI-1".into()),
                work_area: Rect::new(2560.0, 0.0, 1440.0, 2560.0),
            },
        ]
    }

    fn pw() -> PlaceWin {
        PlaceWin {
            normal: true,
            monitor: 0,
            maximized: false,
            any_maximized: false,
            fullscreen: false,
            minimized: false,
        }
    }

    fn spot(c: &str, x: f64, y: f64, w: f64, h: f64) -> Spot {
        Spot {
            connector: c.into(),
            x,
            y,
            width: w,
            height: h,
        }
    }

    #[test]
    fn place_takes_every_spot_list_gives() {
        for (x, width) in [(800.0, 1760.0), (32.0, 2528.0), (853.0, 1707.0)] {
            let mut w = win(1, true);
            w.monitor = 0;
            w.frame = Rect::new(x, 32.0, width, 1408.0);
            let l = &list(&[w], &mons())[0];
            let s = spot("DP-1", l.x, l.y, l.width, l.height);
            assert!(place(&pw(), &s, &mons()).is_ok(), "{x} + {width}");
        }
    }

    fn win(id: u64, normal: bool) -> Win {
        Win {
            id,
            title: format!("w{id}"),
            app: None,
            normal,
            skip_taskbar: false,
            transient: false,
            monitor: 1,
            frame: Rect::new(2560.0, 1280.0, 720.0, 1280.0),
            workspace: Some(0),
            maximized: false,
            fullscreen: false,
            minimized: false,
            focused: true,
        }
    }

    #[test]
    fn list_keeps_app_windows_as_shares() {
        let l = list(&[win(1, true), win(2, false)], &mons());
        assert_eq!(l.len(), 1);
        let w = &l[0];
        assert_eq!(w.connector.as_deref(), Some("HDMI-1"));
        assert_eq!((w.x, w.y, w.width, w.height), (0.0, 0.5, 0.5, 0.5));
    }

    #[test]
    fn list_survives_a_window_without_monitor() {
        let mut w = win(1, true);
        w.monitor = -1;
        let l = list(&[w], &mons());
        assert_eq!(l[0].connector, None);
        assert_eq!((l[0].x, l[0].width), (0.0, 1.0));
    }

    #[test]
    fn monitors_mark_the_primary() {
        let m = monitors(&mons(), 1);
        assert!(!m[0].primary && m[1].primary);
    }

    #[test]
    fn place_on_the_same_monitor_is_one_move() {
        let s = place(&pw(), &spot("DP-1", 0.5, 0.0, 0.5, 1.0), &mons()).unwrap();
        assert_eq!(
            s,
            vec![Action::MoveResize {
                rect: Rect::new(1280.0, 32.0, 1280.0, 1408.0)
            }]
        );
    }

    #[test]
    fn place_stays_inside_an_odd_work_area() {
        let mut m = mons();
        m[0].work_area = Rect::new(0.0, 0.0, 1001.0, 1001.0);
        let s = place(&pw(), &spot("DP-1", 0.5, 0.5, 0.5, 0.5), &m).unwrap();
        // 500.5 rounds up for x; the far edge still ends on the work area's
        assert_eq!(
            s,
            vec![Action::MoveResize {
                rect: Rect::new(501.0, 501.0, 500.0, 500.0)
            }]
        );
    }

    #[test]
    fn place_unmaximizes_and_changes_monitor_first() {
        let mut w = pw();
        w.maximized = true;
        w.minimized = true;
        let s = place(&w, &spot("HDMI-1", 0.0, 0.0, 1.0, 0.5), &mons()).unwrap();
        assert_eq!(
            s,
            vec![
                Action::Unmaximize,
                Action::Unminimize,
                Action::ToMonitor { monitor: 1 },
                Action::MoveResize {
                    rect: Rect::new(2560.0, 0.0, 1440.0, 1280.0)
                },
            ]
        );
    }

    #[test]
    fn place_refuses_bad_spots() {
        let m = mons();
        for s in [
            spot("DP-9", 0.0, 0.0, 0.5, 0.5),
            spot("DP-1", -0.1, 0.0, 0.5, 0.5),
            spot("DP-1", 0.6, 0.0, 0.5, 0.5),
            spot("DP-1", 0.0, 0.0, 0.01, 0.5),
            spot("DP-1", f64::NAN, 0.0, 0.5, 0.5),
        ] {
            assert!(place(&pw(), &s, &m).is_err(), "{s:?}");
        }
        let mut w = pw();
        w.normal = false;
        assert!(place(&w, &spot("DP-1", 0.0, 0.0, 1.0, 1.0), &m).is_err());
    }

    #[test]
    fn act_knows_its_names_only() {
        assert_eq!(act("close"), Ok(Act::Close));
        assert_eq!(act("focus"), Ok(Act::Focus));
        assert_eq!(act("standby"), Ok(Act::Standby));
        assert_eq!(act("wake"), Ok(Act::Wake));
        assert!(act("kill").is_err());
        assert!(act("").is_err());
    }
}
