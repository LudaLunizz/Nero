//! `nero-mcp`: an MCP server on stdio for Nero's window API. The AI client starts
//! it; it calls `io.github.LudaLunizz.Nero.Windows` on the session bus, served by
//! nero-layout in GNOME Shell or, on KDE Plasma, by nero-session. Every check on a request is the core's (core/src/api.rs), so this file
//! only maps tools to D-Bus methods.
//!
//! ```text
//! nero-mcp                  list_windows, list_monitors, place_window, window_action
//!                           (focus, maximize, unmaximize, minimize)
//! nero-mcp --allow-close    also the close_window tool
//! ```

use rmcp::{
    ErrorData, ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::*,
    tool, tool_handler, tool_router,
};
use schemars::JsonSchema;
use serde::Deserialize;

#[zbus::proxy(
    interface = "io.github.LudaLunizz.Nero.Windows",
    default_service = "org.gnome.Shell",
    default_path = "/io/github/LudaLunizz/Nero/Windows"
)]
trait Windows {
    fn list_windows(&self) -> zbus::Result<String>;
    fn list_monitors(&self) -> zbus::Result<String>;
    fn place(
        &self,
        id: u64,
        connector: &str,
        x: f64,
        y: f64,
        width: f64,
        height: f64,
    ) -> zbus::Result<()>;
    fn act(&self, id: u64, action: &str) -> zbus::Result<()>;
}

#[derive(Deserialize, JsonSchema)]
struct Id {
    /// Window id from list_windows.
    id: u64,
}

#[derive(Deserialize, JsonSchema)]
struct Place {
    /// Window id from list_windows.
    id: u64,
    /// Monitor connector from list_monitors, for example "DP-1".
    connector: String,
    /// Left edge as a share (0..1) of the monitor's work area.
    x: f64,
    /// Top edge as a share (0..1) of the monitor's work area.
    y: f64,
    /// Width as a share (0.05..1) of the work area; x + width at most 1.
    width: f64,
    /// Height as a share (0.05..1) of the work area; y + height at most 1.
    height: f64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Action {
    Focus,
    Maximize,
    Unmaximize,
    Minimize,
}

#[derive(Deserialize, JsonSchema)]
struct DoAction {
    /// Window id from list_windows.
    id: u64,
    action: Action,
}

#[derive(Clone)]
struct Nero {
    bus: WindowsProxy<'static>,
    tool_router: ToolRouter<Self>,
}

/// A D-Bus answer as a tool result; a refusal goes back to the model as a tool error.
fn reply(r: zbus::Result<String>) -> Result<CallToolResult, ErrorData> {
    Ok(match r {
        Ok(text) => CallToolResult::success(vec![ContentBlock::text(text)]),
        Err(e) => CallToolResult::error(vec![ContentBlock::text(error_text(e))]),
    })
}

/// The refusal's own reason, or the error with a hint at what may not be running.
fn error_text(e: zbus::Error) -> String {
    use zbus::fdo::Error as Fdo;
    let hint = |e: &dyn std::fmt::Display| {
        format!(
            "{e} (is Nero running? On GNOME: the Nero Layout extension enabled; on KDE Plasma: nero-session)"
        )
    };
    match e {
        zbus::Error::MethodError(_, Some(msg), _) => msg,
        // nero-session refuses with org.freedesktop.DBus.Error.Failed or InvalidArgs,
        // which zbus hands over as these
        zbus::Error::FDO(f) => match *f {
            Fdo::Failed(msg) | Fdo::InvalidArgs(msg) => msg,
            f => hint(&f),
        },
        e => hint(&e),
    }
}

#[tool_router]
impl Nero {
    fn new(bus: WindowsProxy<'static>, allow_close: bool) -> Self {
        Nero {
            bus,
            tool_router: Self::router(allow_close),
        }
    }

    /// The tools; close_window only when the user started us with --allow-close.
    fn router(allow_close: bool) -> ToolRouter<Self> {
        let mut r = Self::tool_router();
        if !allow_close {
            r.remove_route("close_window");
        }
        r
    }

    #[tool(
        description = "The app windows, bottom of the stack first: id, title, app, monitor connector, workspace, \
                       position and size as shares (0..1) of the monitor's work area, maximized/fullscreen/minimized/focused.",
        annotations(read_only_hint = true)
    )]
    async fn list_windows(&self) -> Result<CallToolResult, ErrorData> {
        reply(self.bus.list_windows().await)
    }

    #[tool(
        description = "The monitors: index, connector, work area in pixels, primary.",
        annotations(read_only_hint = true)
    )]
    async fn list_monitors(&self) -> Result<CallToolResult, ErrorData> {
        reply(self.bus.list_monitors().await)
    }

    #[tool(
        description = "Move and resize a window to a spot on a monitor, given as shares (0..1) of that monitor's work area. \
                       Unmaximizes, unminimizes and leaves full screen first.",
        annotations(destructive_hint = false, idempotent_hint = true)
    )]
    async fn place_window(
        &self,
        Parameters(p): Parameters<Place>,
    ) -> Result<CallToolResult, ErrorData> {
        let r = self
            .bus
            .place(p.id, &p.connector, p.x, p.y, p.width, p.height)
            .await;
        reply(r.map(|()| "placed".into()))
    }

    #[tool(
        description = "Focus (also switches to its workspace), maximize, unmaximize or minimize a window.",
        annotations(destructive_hint = false)
    )]
    async fn window_action(
        &self,
        Parameters(p): Parameters<DoAction>,
    ) -> Result<CallToolResult, ErrorData> {
        let name = match p.action {
            Action::Focus => "focus",
            Action::Maximize => "maximize",
            Action::Unmaximize => "unmaximize",
            Action::Minimize => "minimize",
        };
        reply(self.bus.act(p.id, name).await.map(|()| "done".into()))
    }

    #[tool(
        description = "Ask a window to close, as its close button does (the app may ask to save first).",
        annotations(destructive_hint = true)
    )]
    async fn close_window(
        &self,
        Parameters(p): Parameters<Id>,
    ) -> Result<CallToolResult, ErrorData> {
        reply(
            self.bus
                .act(p.id, "close")
                .await
                .map(|()| "close asked".into()),
        )
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for Nero {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build()).with_instructions(
            "Nero's windows (GNOME or KDE Plasma). Call list_monitors and list_windows first; ids and connectors come from them.",
        )
    }
}

const HELP: &str = "nero-mcp: MCP server (stdio) for Nero's window API

  nero-mcp                 tools: list_windows, list_monitors, place_window, window_action
  nero-mcp --allow-close   also close_window

Needs the Nero Layout extension enabled on GNOME, or nero-session running on KDE Plasma. Add to Claude Code with:
  claude mcp add nero -- nero-mcp";

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut allow_close = false;
    for a in std::env::args().skip(1) {
        match a.as_str() {
            "--allow-close" => allow_close = true,
            "--version" => {
                println!("nero-mcp {}", env!("CARGO_PKG_VERSION"));
                return Ok(());
            }
            "--help" | "-h" => {
                println!("{HELP}");
                return Ok(());
            }
            other => {
                eprintln!("nero-mcp: unknown argument {other}\n\n{HELP}");
                std::process::exit(2);
            }
        }
    }
    let conn = zbus::Connection::session().await?;
    let desktop = match std::env::var("XDG_CURRENT_DESKTOP") {
        Ok(d) if !d.is_empty() => d,
        // started without the desktop's environment (by a service, say): the bus knows
        _ if gnome_runs(&conn).await? => "GNOME".into(),
        _ => "KDE".into(),
    };
    let bus = WindowsProxy::builder(&conn)
        .destination(service(&desktop))
        .build()
        .await?;
    let server = Nero::new(bus, allow_close)
        .serve(rmcp::transport::stdio())
        .await?;
    server.waiting().await?;
    Ok(())
}

async fn gnome_runs(conn: &zbus::Connection) -> zbus::Result<bool> {
    let bus = zbus::fdo::DBusProxy::new(conn).await?;
    Ok(bus.name_has_owner("org.gnome.Shell".try_into()?).await?)
}

/// Who serves the window API: nero-session on KDE Plasma, else GNOME Shell (nero-layout).
fn service(current_desktop: &str) -> &'static str {
    if current_desktop
        .split(':')
        .any(|d| d.eq_ignore_ascii_case("KDE"))
    {
        "io.github.LudaLunizz.Nero"
    } else {
        "org.gnome.Shell"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn refusals_pass_their_reason_on() {
        use zbus::fdo::Error as Fdo;
        let fdo = |e: Fdo| error_text(zbus::Error::FDO(Box::new(e)));
        assert_eq!(fdo(Fdo::Failed("no window 7".into())), "no window 7");
        assert_eq!(fdo(Fdo::InvalidArgs("no id".into())), "no id");
        let other = fdo(Fdo::ServiceUnknown("gone".into()));
        assert!(
            other.contains("nero-session") && other.contains("Nero Layout"),
            "{other}"
        );
    }

    #[test]
    fn kde_asks_nero_session() {
        assert_eq!(service("KDE"), "io.github.LudaLunizz.Nero");
        assert_eq!(service("ubuntu:GNOME"), "org.gnome.Shell");
        assert_eq!(service(""), "org.gnome.Shell");
    }

    fn names(allow_close: bool) -> Vec<String> {
        let mut n: Vec<_> = Nero::router(allow_close)
            .list_all()
            .into_iter()
            .map(|t| t.name.to_string())
            .collect();
        n.sort();
        n
    }

    #[test]
    fn close_only_when_allowed() {
        let base = [
            "list_monitors",
            "list_windows",
            "place_window",
            "window_action",
        ];
        assert_eq!(names(false), base);
        assert!(names(true).contains(&"close_window".to_string()));
        assert_eq!(names(true).len(), 5);
    }

    #[test]
    fn read_tools_are_marked_read_only() {
        for t in Nero::router(true).list_all() {
            let ro = t.annotations.as_ref().and_then(|a| a.read_only_hint) == Some(true);
            assert_eq!(ro, t.name.starts_with("list_"), "{}", t.name);
        }
    }
}
