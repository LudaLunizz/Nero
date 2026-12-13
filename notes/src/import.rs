//! `nero-notes import-planner`: a one-time copy of Planner's sticky notes.
//!
//! Each `notes/<id>.json` in Planner's data folder is opened with Planner's key (from
//! the keyring entry Planner keeps) and sealed again with the nero-notes key. Planner's
//! folder is only read: nothing is written into it or deleted from it.

#![forbid(unsafe_code)]

use crate::{crypt, store};
use std::fs::{self, File, TryLockError};

/// What an import did.
#[derive(Default)]
pub struct Report {
    pub copied: usize,
    /// Ids that were here already (left as they are).
    pub skipped: Vec<String>,
    /// Notes that could not be read or written (said on stderr).
    pub failed: usize,
}

/// Planner's note ids split into (to copy, already here): a note that exists here is
/// never written over.
pub(crate) fn split_existing(
    ids: Vec<String>,
    exists: impl Fn(&str) -> bool,
) -> (Vec<String>, Vec<String>) {
    ids.into_iter().partition(|id| !exists(id))
}

pub fn import_planner() -> Result<Report, String> {
    let src = store::planner_data_dir();
    let src_notes = src.join("notes");
    let ids = store::note_ids_in(&src_notes);
    if ids.is_empty() {
        return Err(format!("no Planner notes in {}", src_notes.display()));
    }
    // every Planner note's lock, held until the end: an open note could save an edit
    // after it was copied (lost here), and none can open meanwhile. Opened read-only and
    // never made: Planner's folder is not written to.
    let mut held = Vec::new();
    for id in &ids {
        let lock = src_notes.join(format!("{id}.lock"));
        let f = match File::open(&lock) {
            Ok(f) => f,
            // never opened, so not open now
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("cannot check {} ({e})", lock.display())),
        };
        match f.try_lock() {
            Ok(()) => held.push(f),
            Err(TryLockError::WouldBlock) => {
                return Err(format!(
                    "Planner note {id} is open; close Planner's notes first (`planner quit`)"
                ));
            }
            Err(TryLockError::Error(e)) => {
                return Err(format!("cannot lock {} ({e})", lock.display()));
            }
        }
    }
    // lint-allow(flattened-error): the command prints this text and exits, nothing reads a cause chain
    let planner_key = crypt::planner_key(&src).map_err(|e| format!("Planner's key: {e}"))?;
    // lint-allow(flattened-error): the command prints this text and exits, nothing reads a cause chain
    crypt::init().map_err(|e| e.to_string())?;
    fs::create_dir_all(store::notes_dir())
        // lint-allow(flattened-error): the command prints this text and exits, nothing reads a cause chain
        .map_err(|e| format!("cannot create {} ({e})", store::notes_dir().display()))?;

    let (todo, skipped) =
        split_existing(ids, |id| fs::symlink_metadata(store::note_path(id)).is_ok());
    let mut report = Report {
        skipped,
        ..Default::default()
    };
    for id in todo {
        let from = src_notes.join(format!("{id}.json"));
        let to = store::note_path(&id);
        let copied = fs::read(&from)
            // Planner seals a note under "notes/<id>.json"; its old unbound format is read too
            .and_then(|b| {
                crypt::open_any(
                    &planner_key,
                    &format!("notes/{id}.json"),
                    &b,
                    /* allow_v1 = */ true,
                )
            })
            .and_then(|plain| {
                // only a real note comes over (a damaged one would be set aside here anyway)
                serde_json::from_slice::<store::Note>(&plain).map_err(std::io::Error::other)?;
                crypt::seal_file(&store::label_of(&to), &plain)
            })
            .and_then(|sealed| store::write_atomic(&to, &sealed));
        match copied {
            Ok(()) => report.copied += 1,
            Err(e) => {
                eprintln!("nero-notes: note {id} not imported ({e})");
                report.failed += 1;
            }
        }
    }
    drop(held);
    Ok(report)
}

#[cfg(test)]
mod tests {
    #[test]
    fn notes_that_are_here_already_are_skipped() {
        let ids = ["a", "b", "c"].map(String::from).to_vec();
        let (todo, skip) = super::split_existing(ids, |id| id == "b");
        assert_eq!(todo, ["a", "c"]);
        assert_eq!(skip, ["b"]);
    }
}
