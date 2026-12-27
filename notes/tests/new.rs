//! `nero-notes new` reports a note that cannot open. Its data folder sits under a plain
//! file, so the note stops before the keyring, and the bus points nowhere, so the real
//! keyring is never reached (by default it is found through /run/user/<uid>/bus).

use std::process::Command;

#[test]
fn new_fails_when_the_note_cannot_open() {
    // lint-allow(fixed-temp-path): the name ends in the pid and the folder is removed at the end
    let dir = std::env::temp_dir().join(format!("nero-notes-new-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("file"), "").unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nero-notes"))
        .arg("new")
        .env_clear()
        .env("HOME", &dir)
        .env("NERO_NOTES_DATA_DIR", dir.join("file/data"))
        .env("XDG_RUNTIME_DIR", &dir)
        .env(
            "DBUS_SESSION_BUS_ADDRESS",
            format!("unix:path={}", dir.join("no-bus").display()),
        )
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("the new note did not open"), "{err}");
}
