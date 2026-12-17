# nero-mcp

An MCP server for Nero's windows. An AI client (Claude Code, or any MCP client) starts it over stdio. It calls the window API that the **Nero Layout** extension exports on the session bus. It opens no network port.

```sh
cargo build --release --locked      # target/release/nero-mcp
claude mcp add nero -- /path/to/nero-mcp
```

| Tool | What it does |
|---|---|
| `list_monitors` | index, connector (`DP-1`, …), work area in pixels, primary |
| `list_windows` | app windows, bottom of the stack first: id, title, app, connector, workspace, position and size as shares (0..1) of the work area, maximized / fullscreen / minimized / focused |
| `place_window` | move and resize a window to a spot on a monitor, in shares of its work area (unmaximizes, unminimizes and leaves full screen first) |
| `window_action` | `focus`, `maximize`, `unmaximize`, `minimize` |
| `close_window` | only with `nero-mcp --allow-close`: asks the window to close, as its close button does |

## The D-Bus interface

`io.github.LudaLunizz.Nero.Windows` at `/io/github/LudaLunizz/Nero/Windows` on `org.gnome.Shell`:

```text
ListWindows() -> s json        ListMonitors() -> s json
Place(t id, s connector, d x, d y, d width, d height)
Act(t id, s action)            focus | maximize | unmaximize | minimize | close
```

The core (`core/src/api.rs`) checks every request. A refused request comes back as a D-Bus error with the reason, and nero-mcp passes that reason to the model as a tool error.

Any program running as you can call this interface, just as it can already call the rest of GNOME Shell's session-bus API. That is why `close_window` is off unless you start nero-mcp with `--allow-close`. Your MCP client still asks before each tool call unless you have allowed the tool.
