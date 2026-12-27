//! The `nero` command, end to end, in a throwaway HOME. The real desktop is never
//! touched: the sysmon keeps its state in the throwaway HOME, and the
//! taskbar setup runs against fake dconf / gsettings / gnome-extensions programs
//! that only write down what they were asked.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

/// A new empty folder for one test, removed when it goes out of scope (also when the
/// test fails). The name holds the test name, the pid and a counter, so no two tests
/// or runs share a path.
struct Scratch(PathBuf);

impl std::ops::Deref for Scratch {
    type Target = Path;
    fn deref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if let Err(e) = fs::remove_dir_all(&self.0)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!("cannot remove {}: {e}", self.0.display());
        }
    }
}

fn tmp(name: &str) -> Scratch {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let d = std::env::temp_dir().join(format!("nero-cli-test-{name}-{}-{n}", std::process::id()));
    fs::create_dir_all(&d).unwrap();
    Scratch(d)
}

fn nero(home: &Path, extra_path: Option<&Path>, args: &[&str]) -> Output {
    let mut path = String::from("/usr/bin:/bin");
    if let Some(p) = extra_path {
        path = format!("{}:{path}", p.display());
    }
    Command::new(env!("CARGO_BIN_EXE_nero"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("XDG_RUNTIME_DIR", home.join("run"))
        .env("XDG_STATE_HOME", home.join("state"))
        .env("XDG_DATA_HOME", home.join("data"))
        .env("PATH", path)
        .output()
        .unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn sysmon_panel_and_dropdown() {
    let home = tmp("sysmon");
    fs::create_dir_all(home.join("run")).unwrap();
    let first = nero(&home, None, &["sysmon"]);
    assert!(first.status.success());
    std::thread::sleep(Duration::from_millis(1100));
    let out = stdout(&nero(&home, None, &["sysmon"]));
    // no Claude usage: nothing about it in the text, and no usage file
    assert!(!out.contains("Claude") && !out.contains("usage"), "{out}");
    assert!(!home.join("run/argos-sysmon/claude").exists());
    assert!(
        out.lines().next().unwrap().starts_with("<tt>")
            && out
                .lines()
                .next()
                .unwrap()
                .ends_with("</tt> | useMarkup=true"),
        "{out}"
    );
    assert!(out.lines().any(|l| l == "---"), "{out}");
    assert!(
        out.lines()
            .any(|l| l.starts_with("RAM used: ") && l.ends_with('%')),
        "{out}"
    );
    assert!(out.lines().any(|l| l.starts_with("CPU: ")), "{out}");
    let mode = fs::metadata(home.join("run/argos-sysmon"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);
    // state with something planted in it is not trusted
    fs::write(
        home.join("run/argos-sysmon/net"),
        "$(touch /tmp/nero-planted) 1 2\n",
    )
    .unwrap();
    let out = stdout(&nero(&home, None, &["sysmon"]));
    assert!(
        out.contains("Download: 0.0 MB/s   Upload: 0.0 MB/s"),
        "{out}"
    );
    assert!(!Path::new("/tmp/nero-planted").exists());
}

#[test]
fn unknown_commands_are_refused() {
    let home = tmp("unknown");
    assert_eq!(nero(&home, None, &["frobnicate"]).status.code(), Some(2));
    assert_eq!(nero(&home, None, &["sysmon", "x"]).status.code(), Some(2));
    assert_eq!(nero(&home, None, &["taskbar"]).status.code(), Some(2));
    assert_eq!(
        nero(&home, None, &["taskbar", "setup", "--monitor", "DP 1"])
            .status
            .code(),
        Some(2)
    );
    assert!(stdout(&nero(&home, None, &["--help"])).contains("nero taskbar setup"));
    assert!(stdout(&nero(&home, None, &["--version"])).starts_with("nero "));
}

/// A folder with fake programs that log their arguments to `calls.log`.
fn fake_tools(home: &Path, argos_installed: bool, dtp_installed: bool) -> PathBuf {
    let bin = home.join("fakebin");
    fs::create_dir_all(&bin).unwrap();
    let dtp = home.join("data/gnome-shell/extensions/dash-to-panel@jderose9.github.com");
    fs::create_dir_all(dtp.join("schemas")).unwrap();
    let script = |name: &str, body: &str| {
        let p = bin.join(name);
        fs::write(
            &p,
            format!(
                "#!/bin/sh\necho \"{name} $*\" >> \"{}/calls.log\"\n{body}\n",
                home.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    };
    script(
        "gnome-extensions",
        &format!(
            "case \"$1 $2\" in\n\
             'info dash-to-panel@jderose9.github.com') [ {dtp_installed} = true ] && echo \"  Path: {}\" || exit 1;;\n\
             'info argos@pew.worldwidemann.com') [ {argos_installed} = true ] && echo '  Enabled: No' || exit 1;;\n\
             'info ubuntu-dock@ubuntu.com') echo '  Enabled: Yes';;\n\
             'enable nero-argos-split@LudaLunizz') exit 1;;\n\
             'disable dash-to-panel@jderose9.github.com') [ -e \"{}/fail-disable\" ] && exit 1;;\n\
             esac\nexit 0",
            dtp.display(),
            home.display()
        ),
    );
    // a dconf that keeps the Dash to Panel settings in a file (TOP until changed)
    let db = home.join("dconf-db");
    fs::write(&db, "[/]\npanel-position='TOP'\n").unwrap();
    script(
        "dconf",
        &format!(
            "case \"$1\" in dump) cat \"{0}\";; reset) : > \"{0}\";; load) cat > \"{0}\";; esac",
            db.display()
        ),
    );
    // gsettings set panel-position writes into that file
    script(
        "gsettings",
        &format!(
            "case \"$*\" in *' get org.gnome.shell.extensions.nero-argos-split monitor') echo \"'HDMI-1'\";; *' panel-position BOTTOM') printf \"[/]\\npanel-position='BOTTOM'\\n\" > \"{}\";; esac; exit 0",
            db.display()
        ),
    );
    script("glib-compile-schemas", "exit 0");
    bin
}

fn calls(home: &Path) -> Vec<String> {
    fs::read_to_string(home.join("calls.log"))
        .unwrap_or_default()
        .lines()
        .map(String::from)
        .collect()
}

#[test]
fn taskbar_setup_and_undo() {
    let home = tmp("taskbar");
    let bin = fake_tools(&home, true, true);
    // an old bash script of the user's is saved before the wrapper replaces it
    fs::create_dir_all(home.join(".config/argos")).unwrap();
    fs::write(
        home.join(".config/argos/sysmon.1s.sh"),
        "#!/bin/bash\necho old\n",
    )
    .unwrap();

    let o = nero(
        &home,
        Some(&bin),
        &["taskbar", "setup", "--monitor", "DP-1"],
    );
    assert!(
        o.status.success(),
        "{} {}",
        stdout(&o),
        String::from_utf8_lossy(&o.stderr)
    );
    let c = calls(&home);

    // 9 Dash to Panel settings, each with the schema folder of the extension
    let sets: Vec<&String> = c
        .iter()
        .filter(|l| {
            l.starts_with("gsettings")
                && l.contains(" set org.gnome.shell.extensions.dash-to-panel ")
        })
        .collect();
    assert_eq!(sets.len(), 9, "{c:#?}");
    assert!(
        sets[0].contains("--schemadir") && sets[0].ends_with("panel-position BOTTOM"),
        "{}",
        sets[0]
    );
    assert!(c.contains(&"dconf dump /org/gnome/shell/extensions/dash-to-panel/".to_string()));
    // the dump is on disk before the first setting is changed
    let dump_at = c.iter().position(|l| l.starts_with("dconf dump")).unwrap();
    let first_set = c
        .iter()
        .position(|l| l.contains(" set org.gnome.shell.extensions.dash-to-panel "))
        .unwrap();
    assert!(dump_at < first_set);
    let backups: Vec<_> = fs::read_dir(home.join("state/nero"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(
        backups
            .iter()
            .any(|n| n.starts_with("dash-to-panel-") && n.ends_with(".dconf")),
        "{backups:?}"
    );
    assert!(
        backups
            .iter()
            .any(|n| n.starts_with("sysmon.1s.sh.") && n.ends_with(".bak")),
        "{backups:?}"
    );
    let mode = fs::metadata(home.join("state/nero"))
        .unwrap()
        .permissions()
        .mode()
        & 0o777;
    assert_eq!(mode, 0o700);
    assert!(c.contains(&"gnome-extensions disable ubuntu-dock@ubuntu.com".to_string()));
    assert!(c.contains(&"gnome-extensions enable dash-to-panel@jderose9.github.com".to_string()));

    // the Argos script hands over to this program, and is executable
    let wrapper = fs::read_to_string(home.join(".config/argos/sysmon.1s.sh")).unwrap();
    assert!(
        wrapper.starts_with("#!/bin/sh\n") && wrapper.contains(" sysmon \"$@\""),
        "{wrapper}"
    );
    assert!(wrapper.contains(env!("CARGO_BIN_EXE_nero")), "{wrapper}");
    assert_eq!(
        fs::metadata(home.join(".config/argos/sysmon.1s.sh"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o755
    );
    assert!(c.contains(&"gnome-extensions enable argos@pew.worldwidemann.com".to_string()));

    // the split extension is written out, its schema compiled, the monitor set
    let ext = home.join("data/gnome-shell/extensions/nero-argos-split@LudaLunizz");
    for f in [
        "extension.js",
        "metadata.json",
        "schemas/org.gnome.shell.extensions.nero-argos-split.gschema.xml",
    ] {
        assert!(ext.join(f).is_file(), "{f}");
    }
    assert!(
        // compiled in the staging folder, which is then renamed into place
        c.iter().any(|l| l.starts_with("glib-compile-schemas ")
            && l.ends_with(".nero-argos-split@LudaLunizz.nero-new/schemas")),
        "{c:#?}"
    );
    assert!(
        c.iter()
            .any(|l| l.contains(" set org.gnome.shell.extensions.nero-argos-split monitor DP-1")),
        "{c:#?}"
    );
    // enabling a brand new extension fails until the next login: say so
    assert!(
        stdout(&o).contains(
            "log out and back in once, then: gnome-extensions enable nero-argos-split@LudaLunizz"
        ),
        "{}",
        stdout(&o)
    );

    let db = home.join("dconf-db");
    assert!(fs::read_to_string(&db).unwrap().contains("BOTTOM"));

    // a second setup before an undo keeps the first backup and record, and saves
    // the settings it overwrites under a name undo does not pick
    let state = home.join("state/nero");
    let named = |end: &str| -> Vec<PathBuf> {
        fs::read_dir(&state)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(end))
            .collect()
    };
    fs::write(
        &db,
        "[/]\npanel-position='BOTTOM'\npanel-element-positions='mine'\n",
    )
    .unwrap();
    fs::write(home.join("calls.log"), "").unwrap();
    let o = nero(&home, Some(&bin), &["taskbar", "setup"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert!(stdout(&o).contains("keeping the settings saved by that first run"));
    assert!(calls(&home).iter().any(|l| l.starts_with("dconf dump")));
    let resetup = named("-before-setup.dconf");
    assert_eq!(resetup.len(), 1, "{:?}", named(""));
    assert!(fs::read_to_string(&resetup[0]).unwrap().contains("'mine'"));

    // a script the user writes after setup is saved by the undo, not lost
    fs::write(
        home.join(".config/argos/sysmon.1s.sh"),
        "#!/bin/bash\necho mine\n",
    )
    .unwrap();

    // undo puts back what was there before the first setup
    fs::write(home.join("calls.log"), "").unwrap();
    let o = nero(&home, Some(&bin), &["taskbar", "undo"]);
    assert!(
        o.status.success(),
        "{} {}",
        stdout(&o),
        String::from_utf8_lossy(&o.stderr)
    );
    let c = calls(&home);
    assert!(c.contains(&"dconf reset -f /org/gnome/shell/extensions/dash-to-panel/".to_string()));
    assert!(c.contains(&"dconf load /org/gnome/shell/extensions/dash-to-panel/".to_string()));
    assert!(
        fs::read_to_string(&db)
            .unwrap()
            .contains("panel-position='TOP'")
    );
    // the settings undo replaced are kept, and their file is named
    let before_undo = named("-before-undo.dconf");
    assert_eq!(before_undo.len(), 1, "{:?}", named(""));
    assert!(
        fs::read_to_string(&before_undo[0])
            .unwrap()
            .contains("BOTTOM")
    );
    assert!(stdout(&o).contains(&before_undo[0].display().to_string()));
    assert_eq!(
        fs::read_to_string(home.join(".config/argos/sysmon.1s.sh")).unwrap(),
        "#!/bin/bash\necho old\n"
    );
    assert!(!ext.exists());
    assert!(c.contains(&"gnome-extensions disable nero-argos-split@LudaLunizz".to_string()));
    assert!(c.contains(&"gnome-extensions enable ubuntu-dock@ubuntu.com".to_string()));
    assert!(c.contains(&"gnome-extensions disable argos@pew.worldwidemann.com".to_string()));
    // Dash to Panel was not enabled before (the fake says no Enabled line)
    assert!(c.contains(&"gnome-extensions disable dash-to-panel@jderose9.github.com".to_string()));
    assert!(!home.join("state/nero/taskbar-setup.json").exists());
    let kept: Vec<_> = fs::read_dir(home.join("state/nero"))
        .unwrap()
        .flatten()
        .filter(|e| {
            e.file_name()
                .to_string_lossy()
                .ends_with("-before-undo.bak")
        })
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(
        fs::read_to_string(kept[0].path()).unwrap(),
        "#!/bin/bash\necho mine\n"
    );
    // a second undo does not load the old backup again
    fs::write(home.join("calls.log"), "").unwrap();
    let o = nero(&home, Some(&bin), &["taskbar", "undo"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("undone already"));
    assert!(!calls(&home).iter().any(|l| l.starts_with("dconf load")));
}

#[test]
fn taskbar_without_argos_and_without_dash_to_panel() {
    let home = tmp("noargos");
    let bin = fake_tools(&home, false, true);
    let o = nero(&home, Some(&bin), &["taskbar", "setup"]);
    assert!(o.status.success());
    assert!(stdout(&o).contains("Argos is not installed, skipped the sysmon script"));
    assert!(!home.join(".config/argos/sysmon.1s.sh").exists());
    assert!(
        !home
            .join("data/gnome-shell/extensions/nero-argos-split@LudaLunizz")
            .exists()
    );

    let home = tmp("nodtp");
    let bin = fake_tools(&home, true, false);
    let o = nero(&home, Some(&bin), &["taskbar", "setup"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("Dash to Panel is not installed"));
    // nothing was changed or backed up
    assert!(
        !calls(&home)
            .iter()
            .any(|l| l.starts_with("dconf") || l.starts_with("gsettings"))
    );
    // undo with nothing saved says so
    let o = nero(&home, Some(&bin), &["taskbar", "undo"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&o.stderr).contains("nothing to undo"));
}

#[test]
fn taskbar_undo_goes_on_after_a_step_fails() {
    let home = tmp("undostuck");
    let bin = fake_tools(&home, true, true);
    fs::create_dir_all(home.join(".config/argos")).unwrap();
    fs::write(
        home.join(".config/argos/sysmon.1s.sh"),
        "#!/bin/bash\necho old\n",
    )
    .unwrap();
    let o = nero(&home, Some(&bin), &["taskbar", "setup"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let state = home.join("state/nero");
    let with = |ext: &str| -> Vec<PathBuf> {
        fs::read_dir(&state)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_string_lossy().ends_with(ext))
            .collect()
    };
    // the saved copy of the user's old script is gone: no retry can bring it back
    for p in with(".bak") {
        if fs::read_to_string(&p).is_ok_and(|t| t.contains("echo old")) {
            fs::remove_file(p).unwrap();
        }
    }
    // and so is the Dash to Panel backup: that step fails, the others still run
    let dconf = with(".dconf");
    assert_eq!(dconf.len(), 1);
    fs::remove_file(&dconf[0]).unwrap();
    fs::write(home.join("calls.log"), "").unwrap();
    let o = nero(&home, Some(&bin), &["taskbar", "undo"]);
    assert_eq!(o.status.code(), Some(1));
    let (out, err) = (stdout(&o), String::from_utf8_lossy(&o.stderr).into_owned());
    assert!(err.contains("cannot read"), "{err}");
    assert!(err.contains("undo not finished"), "{err}");
    assert!(
        out.contains("sysmon.1s.sh.") || out.contains("is gone"),
        "{out}"
    );
    // the steps after the failed one ran, and the record stays for a second try
    assert!(
        calls(&home)
            .iter()
            .any(|l| l == "gnome-extensions enable ubuntu-dock@ubuntu.com"),
        "{:?}",
        calls(&home)
    );
    assert!(state.join("taskbar-setup.json").exists());
}

#[test]
fn taskbar_undo_puts_back_a_split_that_was_there() {
    let home = tmp("splitbefore");
    let bin = fake_tools(&home, true, true);
    // the split extension is there already, its buttons on HDMI-1
    let ext = home.join("data/gnome-shell/extensions/nero-argos-split@LudaLunizz");
    fs::create_dir_all(ext.join("schemas")).unwrap();
    let o = nero(
        &home,
        Some(&bin),
        &["taskbar", "setup", "--monitor", "DP-1"],
    );
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    // a Dash to Panel that will not switch off is reported, not ignored
    fs::write(home.join("fail-disable"), "").unwrap();
    fs::write(home.join("calls.log"), "").unwrap();
    let o = nero(&home, Some(&bin), &["taskbar", "undo"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = stdout(&o);
    // not removed, but its monitor goes back to what it was
    assert!(ext.exists());
    assert!(
        calls(&home)
            .iter()
            .any(|l| l
                .ends_with(" set org.gnome.shell.extensions.nero-argos-split monitor 'HDMI-1'")),
        "{:?}",
        calls(&home)
    );
    assert!(
        out.contains("the Argos buttons go back to 'HDMI-1'"),
        "{out}"
    );
    assert!(
        out.contains("could not disable dash-to-panel@jderose9.github.com"),
        "{out}"
    );
}

#[test]
fn taskbar_undo_keeps_the_scripts_mode_and_link() {
    // a private script (0700) comes back with its own mode
    let home = tmp("sysmonmode");
    let bin = fake_tools(&home, true, true);
    let script = home.join(".config/argos/sysmon.1s.sh");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    fs::write(&script, "#!/bin/bash\necho old\n").unwrap();
    fs::set_permissions(&script, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(
        nero(&home, Some(&bin), &["taskbar", "setup"])
            .status
            .success()
    );
    let o = nero(&home, Some(&bin), &["taskbar", "undo"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(
        fs::read_to_string(&script).unwrap(),
        "#!/bin/bash\necho old\n"
    );
    assert_eq!(
        fs::metadata(&script).unwrap().permissions().mode() & 0o777,
        0o700
    );

    // a link into a dotfiles folder comes back as that link, its file untouched
    let home = tmp("sysmonlink");
    let bin = fake_tools(&home, true, true);
    let real = home.join("dotfiles/sysmon.sh");
    fs::create_dir_all(real.parent().unwrap()).unwrap();
    fs::write(&real, "#!/bin/bash\necho dotfile\n").unwrap();
    let script = home.join(".config/argos/sysmon.1s.sh");
    fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&real, &script).unwrap();
    assert!(
        nero(&home, Some(&bin), &["taskbar", "setup"])
            .status
            .success()
    );
    assert!(!script.is_symlink());
    let o = nero(&home, Some(&bin), &["taskbar", "undo"]);
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(fs::read_link(&script).unwrap(), real);
    assert_eq!(
        fs::read_to_string(&real).unwrap(),
        "#!/bin/bash\necho dotfile\n"
    );
}

#[test]
fn sysmon_asks_nvidia_smi_at_most_every_few_seconds() {
    let home = tmp("nvidia");
    fs::create_dir_all(home.join("run")).unwrap();
    let bin = home.join("fakebin");
    fs::create_dir_all(&bin).unwrap();
    let smi = bin.join("nvidia-smi");
    fs::write(
        &smi,
        format!(
            "#!/bin/sh\necho x >> \"{}/smi.log\"\necho '45, 12'\n",
            home.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&smi, fs::Permissions::from_mode(0o755)).unwrap();
    for _ in 0..3 {
        let o = nero(&home, Some(&bin), &["sysmon"]);
        assert!(o.status.success());
        assert!(stdout(&o).contains("45"), "{}", stdout(&o));
    }
    let asked = fs::read_to_string(home.join("smi.log")).unwrap();
    assert_eq!(asked.lines().count(), 1, "{asked}");
}

#[test]
fn relative_xdg_dirs_are_ignored() {
    let home = tmp("relxdg");
    let cwd = home.join("cwd");
    fs::create_dir_all(&cwd).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nero"))
        .arg("sysmon")
        .current_dir(&cwd)
        .env_clear()
        .env("HOME", &*home)
        .env("XDG_RUNTIME_DIR", "run")
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    // the spec says a relative XDG value is invalid: HOME's fallback, not the current folder
    assert!(home.join(".cache/argos-sysmon").is_dir());
    assert_eq!(fs::read_dir(&cwd).unwrap().count(), 0);
}
