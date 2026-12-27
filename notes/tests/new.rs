//! `nero-notes new` reports a note that cannot open. No display variables are passed,
//! so no window can open and the real data and keyring are never reached.

use std::process::Command;

#[test]
fn new_fails_when_the_note_cannot_open() {
    // lint-allow(fixed-temp-path): the name ends in the pid and the folder is removed at the end
    let dir = std::env::temp_dir().join(format!("nero-notes-new-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_nero-notes"))
        .arg("new")
        .env_clear()
        .env("HOME", &dir)
        .env("NERO_NOTES_DATA_DIR", dir.join("data"))
        .env("PATH", "/usr/bin:/bin")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(out.status.code(), Some(1), "{err}");
    assert!(err.contains("the new note did not open"), "{err}");
}
