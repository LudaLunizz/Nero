//! The system monitor for the Argos panel, as pure logic: parsing what /proc and
//! /sys give, the numbers, and the text Argos shows. The `nero`
//! command (cli/) reads the files and runs the programs; everything it decides
//! is here, so `cargo test` checks it without a desktop.
//!
//! Panel line: `DOWN UP RAM CPU°C CPU% GPU°C GPU%`
//! with a dropdown below it. It is a port of the bash script it replaced
//! (`taskbar/argos/sysmon.1s.sh`); the text is the same, down to the spaces.

const RED: &str = "#ff3b3b";
const GREEN: &str = "#3bd13b";
const BLUE: &str = "#4a9bff";

fn span(color: &str, text: &str) -> String {
    format!("<span color='{color}'>{text}</span>")
}

// ---- the numbers from /proc and /sys ---------------------------------------------

/// Total bytes received and sent by the real network interfaces. Virtual and VPN
/// interfaces are skipped: VPN traffic also passes through the real one. So are
/// bridges, bonds, teams and VLANs (`enp3s0.10`): their bytes are the bytes of
/// the member interfaces, counted once already.
pub fn parse_net_dev(text: &str) -> (i64, i64) {
    const SKIP: [&str; 31] = [
        "lo",
        // bridges by other names (Proxmox, LXD/LXC, Incus, Podman, CNI,
        // VMware, VirtualBox host-only), macvlan/macvtap, VLANs named vlanN
        "vmbr",
        "lxdbr",
        "lxcbr",
        "incusbr",
        "podman",
        "cni",
        "flannel",
        "vmnet",
        "vboxnet",
        "macvtap",
        "macvlan",
        "vlan",
        "kube",
        "docker",
        "veth",
        "br",
        "bond",
        "team",
        "virbr",
        "vnet",
        "tun",
        "tap",
        "wg",
        "ppp",
        "ipsec",
        "pvpn",
        "proton",
        "nordlynx",
        "tailscale",
        "zt",
    ];
    let (mut rx, mut tx) = (0, 0);
    for line in text.lines().skip(2) {
        let line = line.trim_start();
        let Some((name, rest)) = line.split_once(':') else {
            continue;
        };
        if SKIP.iter().any(|p| name.starts_with(p)) || name.contains('.') {
            continue;
        }
        let f: Vec<&str> = rest.split_whitespace().collect();
        rx += f.first().and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
        tx += f.get(8).and_then(|v| v.parse::<i64>().ok()).unwrap_or(0);
    }
    (rx, tx)
}

/// A speed in MB/s as the panel shows it: one decimal below 10 ("0.0" when idle), so the width stays put.
fn fmt_rate(x: f64) -> String {
    if x < 0.05 {
        "0.0".into()
    } else if x < 9.95 {
        // (from there on one decimal would round to "10.0", a character wider)
        format!("{x:.1}")
    } else {
        format!("{x:.0}")
    }
}

/// Download and upload in MB/s from two readings, `dt_ns` apart.
pub fn net_rates(dt_ns: i64, drx: i64, dtx: i64) -> (String, String) {
    // the clock stepped back: no time to divide by
    if dt_ns <= 0 {
        return ("0.0".into(), "0.0".into());
    }
    let mb = |d: i64| d as f64 * 1e9 / dt_ns as f64 / 1_048_576.0;
    (fmt_rate(mb(drx)), fmt_rate(mb(dtx)))
}

/// The CPU's total and idle ticks from the first line of /proc/stat.
pub fn parse_cpu_stat(text: &str) -> Option<(i64, i64)> {
    let line = text.lines().next()?;
    let mut f = line.split_whitespace();
    if f.next()? != "cpu" {
        return None;
    }
    let v: Vec<i64> = f.take(8).map(|x| x.parse().ok()).collect::<Option<_>>()?;
    if v.len() < 8 {
        return None;
    }
    let total: i64 = v.iter().sum();
    Some((total, v[3] + v[4]))
}

/// CPU use in % between two readings (0 when time has not moved on). Always
/// 0..=100: the kernel's iowait counter may step back, so idle can drop.
pub fn cpu_use(prev: (i64, i64), now: (i64, i64)) -> i64 {
    let dt = now.0 - prev.0;
    if dt > 0 {
        let idle = (now.1 - prev.1).clamp(0, dt);
        (100 * (dt - idle) + dt / 2) / dt
    } else {
        0
    }
}

/// RAM use in % from /proc/meminfo.
pub fn ram_pct(meminfo: &str) -> i64 {
    let field = |name: &str| {
        meminfo
            .lines()
            .find_map(|l| {
                l.strip_prefix(name)?
                    .trim_start_matches(':')
                    .split_whitespace()
                    .next()?
                    .parse::<i64>()
                    .ok()
            })
            .unwrap_or(0)
    };
    let (t, a) = (field("MemTotal"), field("MemAvailable"));
    if t > 0 { (t - a) * 100 / t } else { 0 }
}

/// A vertical bar for the RAM use.
pub fn ram_bar(pct: i64) -> &'static str {
    const BARS: [&str; 8] = ["▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    BARS[(((pct.clamp(0, 100) * 7 + 50) / 100) as usize).min(7)]
}

/// A "temp, use" pair from `nvidia-smi --format=csv,noheader,nounits`.
/// Only the first GPU is shown. A field that is not a number (`[N/A]` or
/// `[Not Supported]` for the use on some cards) shows as "-", the other one
/// still shows; neither a number (an error text when the driver is not
/// loaded) gives None.
pub fn parse_nvidia(text: &str) -> Option<(String, String)> {
    let mut f = text.lines().next()?.split(',');
    let t = f.next().and_then(number);
    let u = f.next().and_then(number);
    if t.is_none() && u.is_none() {
        return None;
    }
    let dash = || "-".to_string();
    Some((t.unwrap_or_else(dash), u.unwrap_or_else(dash)))
}

/// A whole number as text (it goes into Pango markup), or None.
pub fn number(s: &str) -> Option<String> {
    let s = s.trim();
    (!s.is_empty() && s.len() <= 6 && s.bytes().all(|b| b.is_ascii_digit())).then(|| s.to_string())
}

/// How good a hardware monitor is for the CPU temperature: 0 = the CPU's own
/// sensor, 1 = `acpitz` (a board / ACPI zone, often near a fixed value; on
/// most Intel laptops it is hwmon0, before `coretemp`), None = not the CPU.
pub fn cpu_hwmon_rank(name: &str) -> Option<u8> {
    match name.trim() {
        "coretemp" | "k10temp" | "zenpower" | "cpu_thermal" => Some(0),
        "acpitz" => Some(1),
        _ => None,
    }
}

/// Millidegrees from a sysfs file to whole degrees.
pub fn milli_to_deg(text: &str) -> Option<i64> {
    text.trim().parse::<i64>().ok().map(|m| m / 1000)
}

// ---- the text Argos shows ------------------------------------------------------------

/// Everything the panel line and the dropdown show.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub down: String,
    pub up: String,
    pub ram_pct: i64,
    pub cpu_temp: String,
    pub cpu_use: i64,
    pub gpu_temp: String,
    pub gpu_use: String,
}

/// The whole Argos output: panel line, then the dropdown.
pub fn render(s: &Snapshot) -> String {
    let mut out = String::new();
    out.push_str(&format!(
        "<tt>{}  {}  {} {} {} {} {}</tt> | useMarkup=true\n",
        span(RED, &format!("{:>3}", s.down)),
        span(RED, &format!("{:>3}", s.up)),
        span(GREEN, ram_bar(s.ram_pct)),
        span(BLUE, &format!("{:>3}", s.cpu_temp)),
        span(BLUE, &format!("{:>3}", s.cpu_use)),
        span(BLUE, &format!("{:>3}", s.gpu_temp)),
        span(BLUE, &format!("{:>3}", s.gpu_use)),
    ));
    out.push_str("---\n");
    out.push_str(&format!(
        "Download: {} MB/s   Upload: {} MB/s\n",
        s.down, s.up
    ));
    out.push_str(&format!("RAM used: {}%\n", s.ram_pct));
    out.push_str(&format!("CPU: {}%   {}°C\n", s.cpu_use, s.cpu_temp));
    out.push_str(&format!("GPU: {}%   {}°C\n", s.gpu_use, s.gpu_temp));
    out.push_str("---\n");
    out.push_str("System Monitor | bash=gnome-system-monitor terminal=false\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_counters() {
        let t = "Inter-|   Receive                                                |  Transmit\n face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n    lo: 1000 1 0 0 0 0 0 0 1000 1 0 0 0 0 0 0\n  eth0: 5000 10 0 0 0 0 0 0 7000 9 0 0 0 0 0 0\ndocker0: 9 9 0 0 0 0 0 0 9 9 0 0 0 0 0 0\nenp3s0:300 1 0 0 0 0 0 0 400 1 0 0 0 0 0 0\n   wg0: 1 1 0 0 0 0 0 0 1 1 0 0 0 0 0 0\n";
        assert_eq!(parse_net_dev(t), (5300, 7400));
        assert_eq!(parse_net_dev(""), (0, 0));
        // a bridge, a bond and a VLAN carry the bytes of their members: once only
        let t = "h1\nh2\n  eth0: 5000 1 0 0 0 0 0 0 7000 1 0 0 0 0 0 0\n   br0: 5000 1 0 0 0 0 0 0 7000 1 0 0 0 0 0 0\n bond0: 5000 1 0 0 0 0 0 0 7000 1 0 0 0 0 0 0\neth0.10: 50 1 0 0 0 0 0 0 70 1 0 0 0 0 0 0\n";
        assert_eq!(parse_net_dev(t), (5000, 7000));
        // bridges and VLANs by other names too
        let t = "h1\nh2\n  eth0: 5000 1 0 0 0 0 0 0 7000 1 0 0 0 0 0 0\n vmbr0: 5000 1 0 0 0 0 0 0 7000 1 0 0 0 0 0 0\nlxdbr0: 5 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\npodman0: 5 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\n vlan10: 5 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\nvboxnet0: 5 1 0 0 0 0 0 0 7 1 0 0 0 0 0 0\n";
        assert_eq!(parse_net_dev(t), (5000, 7000));
    }

    #[test]
    fn speeds() {
        let mb = 1_048_576;
        assert_eq!(net_rates(1_000_000_000, 0, 0), ("0.0".into(), "0.0".into()));
        assert_eq!(
            net_rates(1_000_000_000, mb * 3 / 2, mb * 25),
            ("1.5".into(), "25".into())
        );
        assert_eq!(
            net_rates(1_000_000_000, -5000, 10),
            ("0.0".into(), "0.0".into())
        );
        // no time passed, or the clock stepped back: idle, not an absurd speed
        assert_eq!(net_rates(0, 1, 0).1, "0.0");
        assert_eq!(net_rates(-1, mb, mb), ("0.0".into(), "0.0".into()));
        assert_eq!(net_rates(2_000_000_000, mb * 8, 0).0, "4.0");
    }

    #[test]
    fn cpu_and_ram() {
        assert_eq!(
            parse_cpu_stat("cpu  100 0 50 800 50 0 0 0 0 0\ncpu0 1 1 1 1 1 1 1 1\n"),
            Some((1000, 850))
        );
        assert_eq!(parse_cpu_stat("intr 1"), None);
        assert_eq!(parse_cpu_stat("cpu 1 2"), None);
        // 200 ticks later, 150 of them idle: 25 %
        assert_eq!(cpu_use((1000, 850), (1200, 1000)), 25);
        assert_eq!(cpu_use((1000, 850), (1000, 850)), 0);
        // idle stepping back (iowait) or running ahead stays within 0..=100
        assert_eq!(cpu_use((1000, 850), (1010, 845)), 100);
        assert_eq!(cpu_use((1000, 850), (1010, 900)), 0);
        let m = "MemTotal:       32000000 kB\nMemFree: 1 kB\nMemAvailable:   24000000 kB\n";
        assert_eq!(ram_pct(m), 25);
        assert_eq!(ram_pct(""), 0);
        assert_eq!((ram_bar(0), ram_bar(50), ram_bar(100)), ("▁", "▅", "█"));
    }

    #[test]
    fn gpu_and_temps() {
        assert_eq!(parse_nvidia("45, 12\n"), Some(("45".into(), "12".into())));
        assert_eq!(parse_nvidia(""), None);
        // a card that does not report its use: the temperature still shows
        assert_eq!(parse_nvidia("45, [N/A]\n"), Some(("45".into(), "-".into())));
        assert_eq!(
            parse_nvidia("45, [Not Supported]\n"),
            Some(("45".into(), "-".into()))
        );
        assert_eq!(parse_nvidia("[N/A], [N/A]\n"), None);
        // driver not loaded: the error text is not a temperature
        assert_eq!(
            parse_nvidia("NVIDIA-SMI has failed because it couldn't communicate\n"),
            None
        );
        // two GPUs: the first
        assert_eq!(
            parse_nvidia("45, 12\n60, 99\n"),
            Some(("45".into(), "12".into()))
        );
        assert_eq!(number(" 7\n"), Some("7".into()));
        assert_eq!(number("<b>"), None);
        assert_eq!(cpu_hwmon_rank("k10temp\n"), Some(0));
        assert_eq!(cpu_hwmon_rank("nvme"), None);
        assert_eq!(
            (fmt_rate(9.94), fmt_rate(9.96)),
            ("9.9".into(), "10".into())
        );
        assert!(cpu_hwmon_rank("coretemp") < cpu_hwmon_rank("acpitz"));
        assert_eq!(cpu_hwmon_rank("acpitz\n"), Some(1));
        assert_eq!(
            (milli_to_deg("45500\n"), milli_to_deg("x")),
            (Some(45), None)
        );
    }

    fn snap() -> Snapshot {
        Snapshot {
            down: "1.5".into(),
            up: "0.0".into(),
            ram_pct: 25,
            cpu_temp: "45".into(),
            cpu_use: 7,
            gpu_temp: "-".into(),
            gpu_use: "-".into(),
        }
    }

    #[test]
    fn the_panel_line() {
        let out = render(&snap());
        let first = out.lines().next().unwrap();
        // as the bash printf makes it: DOWN UP RAM CPU°C CPU% GPU°C GPU%, no usage bars
        assert_eq!(
            first,
            "<tt><span color='#ff3b3b'>1.5</span>  <span color='#ff3b3b'>0.0</span>  <span color='#3bd13b'>▃</span> \
             <span color='#4a9bff'> 45</span> <span color='#4a9bff'>  7</span> <span color='#4a9bff'>  -</span> \
             <span color='#4a9bff'>  -</span></tt> | useMarkup=true"
        );
    }

    #[test]
    fn the_dropdown() {
        let out = render(&snap());
        // as the bash echo lines make it, with no Claude usage part
        assert_eq!(
            out.lines().skip(1).collect::<Vec<_>>(),
            [
                "---",
                "Download: 1.5 MB/s   Upload: 0.0 MB/s",
                "RAM used: 25%",
                "CPU: 7%   45°C",
                "GPU: -%   -°C",
                "---",
                "System Monitor | bash=gnome-system-monitor terminal=false",
            ]
        );
    }
}
