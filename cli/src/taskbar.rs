//! `nero taskbar`: runs dconf, gsettings and gnome-extensions as the core's
//! `taskbar` module says (which settings, which names, in what order).

use nero_core::taskbar as tb;
use std::fs;
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

// The extension that moves the Argos buttons, shipped inside this program.
const SPLIT_JS: &str = include_str!("../../taskbar/nero-argos-split@LudaLunizz/extension.js");
const SPLIT_META: &str = include_str!("../../taskbar/nero-argos-split@LudaLunizz/metadata.json");
const SPLIT_XML: &str = include_str!(
    "../../taskbar/nero-argos-split@LudaLunizz/schemas/org.gnome.shell.extensions.nero-argos-split.gschema.xml"
);

type Res<T = ()> = Result<T, String>;

fn home() -> PathBuf {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .unwrap_or_default()
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var)
        .map(PathBuf::from)
        // the XDG spec: a relative value is invalid and is ignored
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home().join(fallback))
}

fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("nero")
}

fn run_out(program: &str, args: &[&str]) -> Res<Output> {
    Command::new(program)
        .args(args)
        // gnome-extensions info: the labels (Path:, Enabled:) are read, keep them English
        .env("LC_ALL", "C")
        .stderr(Stdio::inherit())
        .output()
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        .map_err(|e| format!("cannot run {program}: {e}"))
}

/// Run a program that has to succeed.
fn run(program: &str, args: &[&str]) -> Res<String> {
    let o = run_out(program, args)?;
    if o.status.success() {
        Ok(String::from_utf8_lossy(&o.stdout).into_owned())
    } else {
        Err(format!(
            "{program} {} failed ({})",
            args.join(" "),
            o.status
        ))
    }
}

/// Run a program whose failure does not matter.
fn run_quiet(program: &str, args: &[&str]) -> bool {
    Command::new(program)
        .args(args)
        .env("LC_ALL", "C")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

/// `gnome-extensions info`, or None when the extension is not installed.
fn extension_info(uuid: &str) -> Option<String> {
    Command::new("gnome-extensions")
        .args(["info", uuid])
        .env("LC_ALL", "C")
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
}

fn have_extension(uuid: &str) -> bool {
    extension_info(uuid).is_some()
}

fn is_enabled(uuid: &str) -> bool {
    extension_info(uuid).is_some_and(|i| tb::info_enabled(&i))
}

/// `YYYYMMDD-HHMMSS` in local time, from date(1); UTC if date can't be run.
fn stamp() -> String {
    run("date", &["+%Y%m%d-%H%M%S"])
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| {
            tb::utc_stamp(
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_secs(),
            )
        })
}

/// A new file in `dir` named `name`, or `name` with -2, -3, ... before the
/// extension when that is taken (two runs in the same second). Never overwrites.
fn write_new(dir: &Path, name: &str, text: &[u8]) -> Res<PathBuf> {
    let (base, ext) = name.rsplit_once('.').unwrap_or((name, ""));
    for n in 1..100 {
        let file = if n == 1 {
            name.to_string()
        } else {
            format!("{base}-{n}.{ext}")
        };
        let p = dir.join(&file);
        match fs::OpenOptions::new().write(true).create_new(true).open(&p) {
            Ok(mut f) => {
                if let Err(e) = f.write_all(text) {
                    // a cut-off backup must never be found and loaded by a later undo
                    // lint-allow(drop-call-result): best effort cleanup, the write error is the one reported
                    let _ = fs::remove_file(&p);
                    return Err(format!("cannot write {}: {e}", p.display()));
                }
                return Ok(p);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("cannot write {}: {e}", p.display())),
        }
    }
    Err(format!("too many files named {name} in {}", dir.display()))
}

/// Write `target` in one step: a temp file next to it, its mode set, then renamed
/// over it. Argos runs the script every second and never sees half of it; a
/// symlink at `target` is replaced, not written through.
fn write_atomic(target: &Path, text: &[u8], mode: u32) -> Res {
    let name = target
        .file_name()
        .map_or("file".into(), |n| n.to_string_lossy().into_owned());
    let tmp = target.with_file_name(format!(".{name}.nero-tmp"));
    // lint-allow(drop-call-result): best effort cleanup of the temp file, the first error is the one reported
    let _ = fs::remove_file(&tmp);
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    fs::write(&tmp, text).map_err(|e| format!("cannot write {}: {e}", tmp.display()))?;
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    fs::set_permissions(&tmp, fs::Permissions::from_mode(mode)).map_err(|e| e.to_string())?;
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    fs::rename(&tmp, target).map_err(|e| {
        // lint-allow(drop-call-result): best effort cleanup of the temp file, the first error is the one reported
        let _ = fs::remove_file(&tmp);
        format!("cannot write {}: {e}", target.display())
    })
}

pub fn run_args(args: &[String]) -> i32 {
    // every path here hangs off HOME; without it they would land in the current folder
    if home().as_os_str().is_empty() {
        eprintln!("nero taskbar: HOME is not set");
        return 1;
    }
    let result = match tb::parse_args(args) {
        Ok(tb::Task::Setup { monitor }) => setup(monitor.as_deref()),
        Ok(tb::Task::Undo) => undo(),
        Err(e) => {
            eprintln!("nero taskbar: {e}");
            return 2;
        }
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            eprintln!("{e}");
            1
        }
    }
}

fn read_record(state: &Path) -> Res<Option<tb::Record>> {
    let p = state.join(tb::RECORD);
    match fs::read_to_string(&p) {
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        Ok(t) => serde_json::from_str(&t).map(Some).map_err(|e| {
            format!(
                "{} is damaged ({e}); move it away to start over",
                p.display()
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", p.display())),
    }
}

fn write_record(state: &Path, r: &tb::Record) -> Res {
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    let text = serde_json::to_string_pretty(r).map_err(|e| e.to_string())?;
    write_atomic(&state.join(tb::RECORD), text.as_bytes(), 0o600)
}

fn sysmon_path() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("argos/sysmon.1s.sh")
}

fn split_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share")
        .join("gnome-shell/extensions")
        .join(tb::SPLIT)
}

/// Load a dconf dump into the Dash to Panel path. The settings there now are kept
/// aside first and put back if the load fails, so a failed undo changes nothing.
fn load_dconf(state: &Path, file: &Path) -> Res {
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    let saved = fs::read(file).map_err(|e| format!("cannot read {}: {e}", file.display()))?;
    let now = run("dconf", &["dump", tb::DCONF_PATH])?;
    // on disk before anything changes: a successful undo replaces them for good
    let back = write_new(
        state,
        &tb::backup_name(&format!("{}-before-undo", stamp())),
        now.as_bytes(),
    )?;
    println!(
        "your Dash to Panel settings of now are saved as {}",
        back.display()
    );
    let load = |text: &[u8]| -> Res {
        run("dconf", &["reset", "-f", tb::DCONF_PATH])?;
        let mut child = Command::new("dconf")
            .args(["load", tb::DCONF_PATH])
            .stdin(Stdio::piped())
            .spawn()
            // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
            .map_err(|e| format!("cannot run dconf: {e}"))?;
        child
            .stdin
            .take()
            .ok_or("cannot run dconf")?
            .write_all(text)
            // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
            .map_err(|e| format!("cannot run dconf: {e}"))?;
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        let status = child.wait().map_err(|e| format!("cannot run dconf: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("dconf load failed ({status})"))
        }
    };
    if let Err(e) = load(&saved) {
        return match load(now.as_bytes()) {
            Ok(()) => Err(format!(
                "{e}; the settings are as they were before the undo"
            )),
            Err(e2) => Err(format!(
                "{e}; putting the settings back failed too ({e2}), they are saved in {}",
                back.display()
            )),
        };
    }
    Ok(())
}

/// One undo step. A step that fails does not stop the others (see `undo`).
fn undo_step(state: &Path, step: tb::UndoStep) -> Res {
    match step {
        tb::UndoStep::LoadDconf(name) => {
            let file = state.join(&name);
            load_dconf(state, &file)?;
            println!("Dash to Panel settings put back from {}", file.display());
        }
        tb::UndoStep::RemoveSplit => {
            run_quiet("gnome-extensions", &["disable", tb::SPLIT]);
            let dir = split_dir();
            if dir.exists() {
                fs::remove_dir_all(&dir)
                    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
                    .map_err(|e| format!("cannot remove {}: {e}", dir.display()))?;
            }
            println!("removed {}", tb::SPLIT);
        }
        tb::UndoStep::RestoreSysmon(name, mode) => {
            let bak = state.join(&name);
            let old = match fs::read(&bak) {
                Ok(old) => old,
                // gone for good: retrying cannot help, so say so and let the undo finish
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    println!(
                        "cannot put your old sysmon.1s.sh back: {} is gone; the nero one stays",
                        bak.display()
                    );
                    return Ok(());
                }
                Err(e) => return Err(format!("cannot read {}: {e}", bak.display())),
            };
            let target = sysmon_path();
            keep_current_sysmon(state, &target)?;
            write_atomic(&target, &old, mode)?;
            println!("your old sysmon.1s.sh is back");
        }
        tb::UndoStep::RestoreSysmonLink(to) => {
            let target = sysmon_path();
            keep_current_sysmon(state, &target)?;
            // made next to it and renamed over, like write_atomic
            let tmp = target.with_file_name(".sysmon.1s.sh.nero-link");
            // lint-allow(drop-call-result): a leftover from a cut-off run may or may not be there
            let _ = fs::remove_file(&tmp);
            std::os::unix::fs::symlink(&to, &tmp)
                .and_then(|()| fs::rename(&tmp, &target))
                // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
                .map_err(|e| format!("cannot link {} to {to}: {e}", target.display()))?;
            println!("your sysmon.1s.sh link to {to} is back");
        }
        tb::UndoStep::RemoveSysmon => {
            let target = sysmon_path();
            // only a nero wrapper goes (from any nero binary), never a
            // script written since
            match fs::read_to_string(&target) {
                Ok(t) if tb::is_wrapper(&t) => {
                    fs::remove_file(&target)
                        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
                        .map_err(|e| format!("cannot remove {}: {e}", target.display()))?;
                    println!("removed sysmon.1s.sh");
                }
                Ok(_) => println!(
                    "left {} alone: it was changed after setup",
                    target.display()
                ),
                // no script there: nothing to remove
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("cannot read {}: {e}", target.display())),
            }
        }
        tb::UndoStep::Enable(uuid) => {
            if !run_quiet("gnome-extensions", &["enable", uuid]) {
                println!("could not enable {uuid}: gnome-extensions enable {uuid}");
            }
        }
        tb::UndoStep::Disable(uuid) => {
            if !run_quiet("gnome-extensions", &["disable", uuid]) {
                println!("could not disable {uuid}: gnome-extensions disable {uuid}");
            }
        }
        tb::UndoStep::RestoreSplitMonitor(value) => {
            let schemas = split_dir().join("schemas");
            let schemas = schemas.to_string_lossy();
            let args = [
                "--schemadir",
                &schemas,
                "set",
                tb::SPLIT_SCHEMA,
                "monitor",
                &value,
            ];
            if run_quiet("gsettings", &args) {
                println!("the Argos buttons go back to {value}");
            } else {
                println!("could not put the {} monitor back to {value}", tb::SPLIT);
            }
        }
    }
    Ok(())
}

/// A script written since setup is saved before undo replaces it, never lost.
fn keep_current_sysmon(state: &Path, target: &Path) -> Res {
    if let Ok(now) = fs::read(target)
        && !tb::is_wrapper(&String::from_utf8_lossy(&now))
    {
        let keep = write_new(
            state,
            &format!("sysmon.1s.sh.{}-before-undo.bak", stamp()),
            &now,
        )?;
        println!("your sysmon.1s.sh of now is saved as {}", keep.display());
    }
    Ok(())
}

fn undo() -> Res {
    let state = state_dir();
    let Some(record) = read_record(&state)? else {
        // a setup from before the record file: only its Dash to Panel backup
        let names: Vec<String> = fs::read_dir(&state)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        if tb::already_undone(&names) {
            return Err(format!(
                "nothing to undo: the last setup was undone already (see {})",
                state.display()
            ));
        }
        let last = tb::latest_backup(&names).ok_or(format!(
            "nothing to undo: no saved settings in {}",
            state.display()
        ))?;
        let file = state.join(last);
        load_dconf(&state, &file)?;
        println!("Dash to Panel settings put back from {}", file.display());
        return Ok(());
    };
    // every step runs, even after one failed; the record is kept only when something
    // failed, so a second `nero taskbar undo` tries again (the steps are repeatable)
    let mut failed = 0;
    for step in tb::undo_steps(&record) {
        if let Err(e) = undo_step(&state, step) {
            eprintln!("{e}");
            failed += 1;
        }
    }
    if failed > 0 {
        return Err(format!(
            "undo not finished: {failed} step(s) failed (see above); run `nero taskbar undo` again after fixing that"
        ));
    }
    // the next setup starts a new record; this one stays for reference
    let rec = state.join(tb::RECORD);
    let done = state.join(format!("taskbar-setup.{}.undone.json", stamp()));
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    fs::rename(&rec, &done).map_err(|e| format!("cannot move {}: {e}", rec.display()))?;
    println!("undo done (a change to the extensions shows after the next log in on Wayland)");
    Ok(())
}

fn setup(monitor: Option<&str>) -> Res {
    if !have_extension(tb::DTP) {
        return Err("Dash to Panel is not installed: https://extensions.gnome.org/extension/1160/dash-to-panel/".into());
    }
    let state = state_dir();
    let stamp = stamp();

    // 1. back up, then the taskbar at the bottom of every monitor
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&state)
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        .map_err(|e| format!("cannot make {}: {e}", state.display()))?;
    let old = read_record(&state)?;
    let argos = have_extension(tb::ARGOS);
    let found = tb::Found {
        dock_enabled: is_enabled(tb::UBUNTU_DOCK),
        dtp_enabled: is_enabled(tb::DTP),
        argos_enabled: argos.then(|| is_enabled(tb::ARGOS)),
    };
    // every run saves the settings it is about to change; a repeated setup's dump
    // gets a name latest_backup skips, so undo still goes back to the first one
    let dump = run("dconf", &["dump", tb::DCONF_PATH])?;
    let name = match old {
        Some(_) => tb::backup_name(&format!("{stamp}-before-setup")),
        None => tb::backup_name(&stamp),
    };
    let backup = write_new(&state, &name, dump.as_bytes())?;
    println!(
        "saved the current Dash to Panel settings to {}",
        backup.display()
    );
    let mut record = if old.is_some() {
        println!("setup ran before without an undo: keeping the settings saved by that first run");
        tb::merge_record(old, &found, "")
    } else {
        let name = backup.file_name().unwrap_or_default().to_string_lossy();
        tb::merge_record(None, &found, &name)
    };
    // on disk before anything changes, so a setup that stops halfway can be undone
    write_record(&state, &record)?;

    // a Dash to Panel from extensions.gnome.org keeps its schema in its own folder,
    // where plain gsettings does not look; a distro package installs it globally
    let schemas = tb::extension_path(&run("gnome-extensions", &["info", tb::DTP])?)
        .map(|d| format!("{d}/schemas"))
        .filter(|s| Path::new(s).is_dir());
    for (key, value) in tb::DTP_SETTINGS {
        let mut args = vec![];
        if let Some(s) = &schemas {
            args.extend(["--schemadir", s.as_str()]);
        }
        args.extend(["set", tb::DTP_SCHEMA, key, value]);
        run("gsettings", &args)?;
    }
    // Ubuntu's own dock would sit next to it
    run_quiet("gnome-extensions", &["disable", tb::UBUNTU_DOCK]);
    run("gnome-extensions", &["enable", tb::DTP])?;

    // 2. the system monitor in Argos
    if argos {
        install_sysmon(&state, &stamp, &mut record)?;
        run("gnome-extensions", &["enable", tb::ARGOS])?;
        println!("installed {}", sysmon_path().display());
    } else {
        println!(
            "Argos is not installed, skipped the sysmon script: https://extensions.gnome.org/extension/1176/argos/"
        );
    }

    // 3. optional: the Argos buttons on another monitor's taskbar
    if let Some(m) = monitor {
        let present = split_dir().exists();
        tb::note_split(&mut record, present, present.then(split_monitor).flatten());
        write_record(&state, &record)?;
        install_split(m)?;
    }
    println!("done (a new extension shows up after the next log in on Wayland)");
    Ok(())
}

/// The Argos script that hands over to this program. An older script of another
/// kind (the bash version, or your own) is saved first, and the record notes it
/// before the wrapper goes in, so a setup cut off here can still be undone.
fn install_sysmon(state: &Path, stamp: &str, record: &mut tb::Record) -> Res {
    let target = sysmon_path();
    if let Some(dir) = target.parent() {
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        fs::create_dir_all(dir).map_err(|e| format!("cannot make {}: {e}", dir.display()))?;
    }
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    let exe = std::env::current_exe().map_err(|e| format!("cannot find this program: {e}"))?;
    let wrapper = tb::argos_wrapper(&exe.to_string_lossy());
    let mode = fs::metadata(&target)
        // lint-allow(swallowed-error): no file yet has no mode; one that cannot be read stops the setup below
        .ok()
        .map(|m| m.permissions().mode() & 0o777);
    let before = match fs::read(&target) {
        // a link (to a dotfiles repo, say) goes back as the link, also when it dangles
        // or leads to a wrapper
        _ if let Ok(to) = fs::read_link(&target) => {
            println!(
                "your sysmon.1s.sh was a link to {}: undo puts it back",
                to.display()
            );
            tb::SysmonBefore::Link(to.to_string_lossy().into_owned())
        }
        // a wrapper of any nero binary: nothing of the user's to keep
        Ok(old) if tb::is_wrapper(&String::from_utf8_lossy(&old)) => tb::SysmonBefore::Wrapper,
        Ok(old) => {
            let bak = write_new(state, &format!("sysmon.1s.sh.{stamp}.bak"), &old)
                // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
                .map_err(|e| format!("cannot save the old script: {e}"))?;
            println!("your old sysmon.1s.sh is saved as {}", bak.display());
            tb::SysmonBefore::Saved(
                bak.file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
            )
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => tb::SysmonBefore::Absent,
        Err(e) => return Err(format!("cannot read {}: {e}", target.display())),
    };
    tb::note_sysmon(record, before, mode);
    write_record(state, record)?;
    write_atomic(&target, wrapper.as_bytes(), 0o755)
}

/// The monitor setting of the split extension that is there now, if it reads.
fn split_monitor() -> Option<String> {
    let schemas = split_dir().join("schemas");
    run(
        "gsettings",
        &[
            "--schemadir",
            &schemas.to_string_lossy(),
            "get",
            tb::SPLIT_SCHEMA,
            "monitor",
        ],
    )
    .ok()
    .map(|v| v.trim().to_string())
    .filter(|v| !v.is_empty())
}

fn install_split(monitor: &str) -> Res {
    let dir = split_dir();
    // built next to it first, so a failed write or schema compile leaves the old one whole
    let new = dir.with_file_name(format!(".{}.nero-new", tb::SPLIT));
    if new.exists() {
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        fs::remove_dir_all(&new).map_err(|e| format!("cannot clear {}: {e}", new.display()))?;
    }
    let schemas = new.join("schemas");
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    fs::create_dir_all(&schemas).map_err(|e| format!("cannot make {}: {e}", schemas.display()))?;
    let put = |p: PathBuf, text: &str| {
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        fs::write(&p, text).map_err(|e| format!("cannot write {}: {e}", p.display()))
    };
    put(new.join("extension.js"), SPLIT_JS)?;
    put(new.join("metadata.json"), SPLIT_META)?;
    put(
        schemas.join("org.gnome.shell.extensions.nero-argos-split.gschema.xml"),
        SPLIT_XML,
    )?;
    run("glib-compile-schemas", &[&schemas.to_string_lossy()])?;
    if dir.exists() {
        // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
        fs::remove_dir_all(&dir).map_err(|e| format!("cannot replace {}: {e}", dir.display()))?;
    }
    // lint-allow(flattened-error): the error is the text printed to the user, so no typed source is kept
    fs::rename(&new, &dir).map_err(|e| format!("cannot put {} in place: {e}", dir.display()))?;
    let schemas = dir.join("schemas").to_string_lossy().into_owned();
    run(
        "gsettings",
        &[
            "--schemadir",
            &schemas,
            "set",
            tb::SPLIT_SCHEMA,
            "monitor",
            monitor,
        ],
    )?;
    if !run_quiet("gnome-extensions", &["enable", tb::SPLIT]) {
        println!(
            "log out and back in once, then: gnome-extensions enable {}",
            tb::SPLIT
        );
    }
    println!("Argos buttons go to the taskbar on {monitor}");
    // lint-allow(drop-call-result): a closed pipe leaves nobody to tell
    let _ = std::io::stdout().flush();
    Ok(())
}
