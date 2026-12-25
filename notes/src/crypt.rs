//! Encryption at rest for the sticky notes.
//!
//! One random 256-bit data key per data folder. It lives in the GNOME keyring (Secret
//! Service, opened by your login), so the notes start without a password, while the
//! files themselves, and every backup copy of them, are unreadable without the key.
//! The first start with no key and no data makes the key.
//!
//! File format (the same as Planner's): `PLNENC2\n` + 24-byte nonce + XChaCha20-Poly1305
//! ciphertext (with tag); the associated data names the file ("notes/<id>.json"), so one
//! sealed file cannot be swapped for another. `keycheck.bin` is a sealed known text: a key
//! that cannot open it is the wrong key, so a different key never writes over the data.
//!
//! The recovery code (`nero-notes recovery-code`) is the same key written out; with it
//! the data can be opened again if the keyring entry is ever lost (`restore-key`).

use chacha20poly1305::aead::{Aead, AeadInOut, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use std::collections::HashMap;
use std::io;
use std::path::PathBuf;
use std::sync::OnceLock;
use zeroize::Zeroizing;

/// Planner's old unbound format: only read, by `import-planner` and for the check file.
const MAGIC: &[u8; 8] = b"PLNENC1\n";
const MAGIC2: &[u8; 8] = b"PLNENC2\n";
const AAD: &[u8] = b"planner-file-v1";
const CHECK_TEXT: &[u8] = b"planner key check v2";

static KEY: OnceLock<Zeroizing<[u8; 32]>> = OnceLock::new();

#[derive(Debug)]
pub enum KeyError {
    /// The keyring could not be opened.
    Keyring(String),
    /// The connection to the keyring service broke or was refused (tried a few times).
    Bus(String),
    /// The data is encrypted but the keyring has no key for it: the recovery code is needed.
    Missing,
    /// The keyring's key does not open this data.
    WrongKey,
    /// The check file proves the key right, yet no data file opens (the first one, and
    /// how many): damaged, or from a backup made with another key.
    Unopened(PathBuf, usize),
    /// The keyring's unlock prompt was cancelled.
    Dismissed,
    /// What was typed is no recovery code (a typo), said apart from a code that is
    /// simply for other data: both read "the key does not open this data".
    BadCode(String),
    Io(io::Error),
}

impl std::fmt::Display for KeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            KeyError::Keyring(e) => write!(f, "the GNOME keyring cannot be used ({e})"),
            KeyError::Bus(e) => write!(f, "the GNOME keyring service cannot be reached ({e})"),
            KeyError::Missing => write!(f, "the keyring has no key for these notes"),
            KeyError::WrongKey => write!(f, "the key in the keyring does not open these notes"),
            KeyError::Unopened(p, n) => write!(
                f,
                "{} does not open{}, although the key is right (keycheck.bin opens): it is damaged, or from a backup made with another key (then use that backup's recovery code with `nero-notes restore-key`); else move it out of the data folder",
                p.display(),
                match n {
                    1 => String::new(),
                    n => format!(", nor do the {} other encrypted files", n - 1),
                }
            ),
            KeyError::Dismissed => write!(f, "the keyring prompt was cancelled"),
            KeyError::BadCode(why) => write!(f, "that is not a recovery code: {why}"),
            KeyError::Io(e) => write!(f, "{e}"),
        }
    }
}

pub fn is_encrypted(bytes: &[u8]) -> bool {
    bytes.starts_with(MAGIC) || bytes.starts_with(MAGIC2)
}

fn aad_for(label: &str) -> Vec<u8> {
    format!("planner-file-v2|{label}").into_bytes()
}

/// Seal a data file in the v2 format, bound to its name (`label`).
fn seal_v2(key: &[u8; 32], label: &str, plain: &[u8]) -> io::Result<Vec<u8>> {
    let nonce = random::<24>()?;
    let aad = aad_for(label);
    // encrypted in place in the output: one buffer the file's size, not two (big board files)
    let head = MAGIC2.len() + 24;
    let mut out = Vec::with_capacity(head + plain.len() + 16);
    out.extend_from_slice(MAGIC2);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(plain);
    let tag = XChaCha20Poly1305::new(key.into())
        .encrypt_inout_detached((&nonce).into(), &aad, (&mut out[head..]).into())
        .map_err(|_| io::Error::other("encryption failed"))?;
    out.extend_from_slice(&tag);
    Ok(out)
}

/// Open a data file: v2 bound to `label`, or v1 while `allow_v1`.
pub(crate) fn open_any(
    key: &[u8; 32],
    label: &str,
    bytes: &[u8],
    allow_v1: bool,
) -> io::Result<Zeroizing<Vec<u8>>> {
    if bytes.starts_with(MAGIC2) {
        if bytes.len() < MAGIC2.len() + 24 + 16 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "not an encrypted notes file",
            ));
        }
        let (nonce, ct) = bytes[MAGIC2.len()..].split_at(24);
        let aad = aad_for(label);
        return XChaCha20Poly1305::new(key.into())
            .decrypt(
                nonce.try_into().expect("24-byte nonce"),
                Payload { msg: ct, aad: &aad },
            )
            .map(Zeroizing::new)
            .map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidData,
                    "cannot be decrypted (damaged, another key, or another file's)",
                )
            });
    }
    if bytes.starts_with(MAGIC) && !allow_v1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "old file format, not accepted",
        ));
    }
    open_with(key, bytes)
}

/// Encrypt a data file (named `label`) with the data key. Fails when [`init`] has not
/// succeeded: notes are never written in plain text.
pub fn seal_file(label: &str, plain: &[u8]) -> io::Result<Vec<u8>> {
    let key = KEY
        .get()
        .ok_or_else(|| io::Error::other("the data key is not loaded"))?;
    seal_v2(key, label, plain)
}

/// Decrypt a data file named `label`, in place in `bytes` (v2 only).
pub fn open_file(label: &str, bytes: Vec<u8>) -> io::Result<Zeroizing<Vec<u8>>> {
    let key = KEY
        .get()
        .ok_or_else(|| io::Error::other("the data key is not loaded"))?;
    open_in_place(key, label, bytes)
}

/// [`open_any`] for v2 without a second buffer the file's size; the tag is checked
/// before anything is decrypted.
fn open_in_place(key: &[u8; 32], label: &str, bytes: Vec<u8>) -> io::Result<Zeroizing<Vec<u8>>> {
    let head = MAGIC2.len() + 24;
    if !bytes.starts_with(MAGIC2) || bytes.len() < head + 16 {
        return open_any(key, label, &bytes, /* allow_v1 = */ false);
    }
    let mut buf = Zeroizing::new(bytes);
    let end = buf.len() - 16;
    let nonce = XNonce::try_from(&buf[MAGIC2.len()..head]).expect("24-byte nonce");
    let tag = chacha20poly1305::Tag::try_from(&buf[end..]).expect("16-byte tag");
    XChaCha20Poly1305::new(key.into())
        .decrypt_inout_detached(&nonce, &aad_for(label), (&mut buf[head..end]).into(), &tag)
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "cannot be decrypted (damaged, another key, or another file's)",
            )
        })?;
    buf.truncate(end);
    buf.drain(..head);
    Ok(buf)
}

pub fn ready() -> bool {
    KEY.get().is_some()
}

fn check_file() -> PathBuf {
    crate::store::data_dir().join("keycheck.bin")
}

fn random<const N: usize>() -> io::Result<[u8; N]> {
    let mut b = [0u8; N];
    // lint-allow(flattened-error): getrandom errors carry no source chain to keep
    getrandom::fill(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
    Ok(b)
}

fn seal_with(key: &[u8; 32], plain: &[u8]) -> io::Result<Vec<u8>> {
    let nonce = random::<24>()?;
    let ct = XChaCha20Poly1305::new(key.into())
        .encrypt(
            (&nonce).into(),
            Payload {
                msg: plain,
                aad: AAD,
            },
        )
        .map_err(|_| io::Error::other("encryption failed"))?;
    let mut out = Vec::with_capacity(MAGIC.len() + 24 + ct.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

fn open_with(key: &[u8; 32], bytes: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    if !is_encrypted(bytes) || bytes.len() < MAGIC.len() + 24 + 16 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not an encrypted notes file",
        ));
    }
    let (nonce, ct) = bytes[MAGIC.len()..].split_at(24);
    XChaCha20Poly1305::new(key.into())
        .decrypt(
            nonce.try_into().expect("24-byte nonce"),
            Payload { msg: ct, aad: AAD },
        )
        .map(Zeroizing::new)
        .map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "cannot be decrypted (damaged or another key)",
            )
        })
}

// ------------------------------------------------------------------ keyring

/// The data folder as the keyring entry names it: made first (canonicalize fails on a
/// missing folder, and the unresolved path, a symlink in it, would not match the name
/// later starts look under).
fn data_dir_attr() -> String {
    let d = crate::store::data_dir();
    if let Err(e) = std::fs::create_dir_all(&d) {
        elog!("nero-notes: cannot create {}: {e}", d.display());
    }
    // lint-allow(swallowed-error): the unresolved path is the name such an entry had before
    std::fs::canonicalize(&d).unwrap_or(d).display().to_string()
}

/// The keyring entry of nero-notes' key for data folder `dir`.
fn attributes(dir: &str) -> HashMap<&'static str, String> {
    HashMap::from([
        ("application", "nero-notes".to_owned()),
        ("purpose", "data-key".to_owned()),
        ("data-dir", dir.to_owned()),
    ])
}

/// Planner's entry for its data folder `dir` (as Planner's crypt.rs writes it); read only.
fn planner_attributes(dir: &str) -> HashMap<&'static str, String> {
    HashMap::from([
        ("application", "planner".to_owned()),
        ("purpose", "data-key".to_owned()),
        ("data-dir", dir.to_owned()),
    ])
}

fn block_on<F: std::future::Future>(f: F) -> Result<F::Output, KeyError> {
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        // lint-allow(flattened-error): KeyError holds the text shown to the user
        .map_err(|e| KeyError::Keyring(e.to_string()))?;
    Ok(rt.block_on(f))
}

/// An oo7 error as a [`KeyError`]. A broken or refused bus connection becomes
/// [`KeyError::Bus`] with the real OS reason: oo7 itself only says "i/o error".
fn kr_err(e: oo7::Error) -> KeyError {
    use oo7::dbus::{Error as D, ServiceError as S};
    use oo7::zbus::Error as Z;
    let io = match &e {
        oo7::Error::DBus(D::IO(io)) => Some(io.to_string()),
        oo7::Error::DBus(D::ZBus(Z::InputOutput(io)) | D::Service(S::ZBus(Z::InputOutput(io)))) => {
            Some(io.to_string())
        }
        _ => None,
    };
    match io {
        Some(why) => KeyError::Bus(why),
        None if matches!(e, oo7::Error::DBus(D::Dismissed)) => KeyError::Dismissed,
        None => KeyError::Keyring(e.to_string()),
    }
}

/// Runs a keyring step again, on a fresh connection, while the bus connection fails
/// (a busy or just-restarted session bus); other errors and success return at once.
fn with_retry<T>(mut step: impl FnMut() -> Result<T, KeyError>) -> Result<T, KeyError> {
    let mut wait = std::time::Duration::from_millis(250);
    for _ in 0..3 {
        match step() {
            Err(KeyError::Bus(why)) => {
                elog!("nero-notes: keyring connection failed ({why}), trying again");
                std::thread::sleep(wait);
                wait *= 2;
            }
            done => return done,
        }
    }
    step()
}

/// The key stored in the keyring under `attrs`, if any.
fn keyring_get(
    attrs: &HashMap<&'static str, String>,
) -> Result<Option<Zeroizing<[u8; 32]>>, KeyError> {
    with_retry(|| keyring_get_once(attrs))
}

fn keyring_get_once(
    attrs: &HashMap<&'static str, String>,
) -> Result<Option<Zeroizing<[u8; 32]>>, KeyError> {
    block_on(async {
        let kr = oo7::Keyring::new().await.map_err(kr_err)?;
        // the login keyring is normally open already; this asks only when it is locked
        if kr.is_locked().await.map_err(kr_err)? {
            kr.unlock().await.map_err(kr_err)?;
        }
        let items = kr.search_items(attrs).await.map_err(kr_err)?;
        let Some(item) = items.first() else {
            return Ok(None);
        };
        if item.is_locked().await.map_err(kr_err)? {
            item.unlock().await.map_err(kr_err)?;
        }
        let secret = item.secret().await.map_err(kr_err)?;
        let bytes: &[u8] = secret.as_ref();
        let key: [u8; 32] = bytes
            .try_into()
            .map_err(|_| KeyError::Keyring("the stored key has the wrong length".into()))?;
        Ok(Some(Zeroizing::new(key)))
    })?
}

fn keyring_put(dir: &str, key: &[u8; 32]) -> Result<(), KeyError> {
    // safe to repeat: create_item replaces an item with the same attributes
    with_retry(|| keyring_put_once(dir, key))
}

fn keyring_put_once(dir: &str, key: &[u8; 32]) -> Result<(), KeyError> {
    block_on(async {
        let kr = oo7::Keyring::new().await.map_err(kr_err)?;
        if kr.is_locked().await.map_err(kr_err)? {
            kr.unlock().await.map_err(kr_err)?;
        }
        let label = format!("nero-notes data key ({dir})");
        kr.create_item(&label, &attributes(dir), oo7::Secret::blob(key), true)
            .await
            .map_err(kr_err)
    })?
}

/// Planner's data key, for `import-planner`: the keyring entry Planner keeps for its
/// data folder `dir` (which must exist; it is never made here).
pub fn planner_key(dir: &std::path::Path) -> Result<Zeroizing<[u8; 32]>, KeyError> {
    let dir = std::fs::canonicalize(dir).map_err(KeyError::Io)?;
    keyring_get(&planner_attributes(&dir.display().to_string()))?.ok_or(KeyError::Missing)
}

/// Test hook: a fixed key from `NERO_NOTES_KEY_HEX`, only together with
/// `NERO_NOTES_DATA_DIR` (never for the real data folder).
fn test_key() -> Option<Zeroizing<[u8; 32]>> {
    // only with a real test folder (an empty NERO_NOTES_DATA_DIR is the normal one)
    crate::store::data_dir_override()?;
    let hex = std::env::var("NERO_NOTES_KEY_HEX").ok()?;
    let b = hex.as_bytes();
    if b.len() != 64 {
        return None;
    }
    let mut k = Zeroizing::new([0u8; 32]);
    for i in 0..32 {
        k[i] = u8::from_str_radix(std::str::from_utf8(&b[2 * i..2 * i + 2]).ok()?, 16).ok()?;
    }
    Some(k)
}

/// Does `key` open the data `files`? Yes when there are none, or one of them opens. A
/// check file alone is not enough: data copied back from a backup can belong to another
/// key, and would otherwise all be set aside as damaged. `check_ok`: the check file opens
/// with `key`, so a failure names the files rather than blaming the key.
fn data_opens(key: &[u8; 32], files: &[PathBuf], check_ok: bool) -> Result<(), KeyError> {
    match files.first() {
        None => Ok(()),
        Some(_) if files.iter().any(|p| file_opens(key, p)) => Ok(()),
        Some(first) if check_ok => Err(KeyError::Unopened(first.clone(), files.len())),
        Some(_) => Err(KeyError::WrongKey),
    }
}

fn file_opens(key: &[u8; 32], p: &std::path::Path) -> bool {
    std::fs::read(p).is_ok_and(|b| {
        open_any(
            key,
            &crate::store::label_of(p),
            &b,
            /* allow_v1 = */ false,
        )
        .is_ok()
    })
}

/// The check file does not open: is it the damaged one, not the key? Only when there is
/// data and `key` opens all of it (with files of two keys, "one opens" proves nothing).
fn only_check_damaged(key: &[u8; 32], files: &[PathBuf]) -> bool {
    !files.is_empty() && files.iter().all(|p| file_opens(key, p))
}

fn check_opens(key: &[u8; 32], b: &[u8]) -> bool {
    open_with(key, b).is_ok_and(|p| p.as_slice() == CHECK_TEXT)
}

fn write_check(key: &[u8; 32]) -> Result<(), KeyError> {
    crate::store::write_atomic(
        &check_file(),
        &seal_with(key, CHECK_TEXT).map_err(KeyError::Io)?,
    )
    .map_err(KeyError::Io)
}

fn verify(key: &[u8; 32]) -> Result<(), KeyError> {
    match std::fs::read(check_file()) {
        Ok(b) => {
            if check_opens(key, &b) {
                data_opens(key, &sealed_files(), /* check_ok = */ true)
            } else if only_check_damaged(key, &sealed_files()) {
                write_check(key)
            } else {
                Err(KeyError::WrongKey)
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            data_opens(key, &sealed_files(), /* check_ok = */ false)?;
            write_check(key)
        }
        Err(e) => Err(KeyError::Io(e)),
    }
}

/// The sealed data files: the notes (`notes/<id>.json`) and the boards (`board.json`,
/// `topics/*/board.json`) that start like an encrypted file. Kept-aside `.damaged-*`
/// copies and cut-off temp files are left out: they never open under their own name,
/// so one of them alone would lock every start out.
fn sealed_files() -> Vec<PathBuf> {
    sealed_files_in(&crate::store::data_dir())
}

fn sealed_files_in(data: &std::path::Path) -> Vec<PathBuf> {
    use std::io::Read as _;
    let notes = data.join("notes");
    let mut candidates: Vec<PathBuf> = crate::store::note_ids_in(&notes)
        .iter()
        .map(|id| notes.join(format!("{id}.json")))
        .collect();
    candidates.push(data.join("board.json"));
    if let Ok(rd) = std::fs::read_dir(data.join("topics")) {
        candidates.extend(rd.flatten().map(|e| e.path().join("board.json")));
    }
    let mut out = Vec::new();
    for p in candidates {
        // symlink_metadata: a link is not followed out of the data folder
        if !std::fs::symlink_metadata(&p).is_ok_and(|m| m.is_file()) {
            continue;
        }
        let mut head = [0u8; 8];
        if std::fs::File::open(&p)
            .and_then(|mut f| f.read_exact(&mut head))
            .is_ok()
            && is_encrypted(&head)
        {
            out.push(p);
        }
    }
    out
}

/// An exclusive lock on `keyinit.lock` in the data folder, released on drop.
fn init_lock() -> Result<std::fs::File, KeyError> {
    use std::os::fd::AsRawFd;
    let p = crate::store::data_dir().join("keyinit.lock");
    let f = {
        use std::os::unix::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(&p)
    }
    .map_err(KeyError::Io)?;
    // Waits for the other process, but in short steps: a blocking flock restarts after a
    // signal, so a note waiting here would never see a stop request.
    loop {
        // SAFETY: flock on a descriptor we own; LOCK_NB returns at once.
        if unsafe { libc::flock(f.as_raw_fd(), libc::LOCK_EX | libc::LOCK_NB) } == 0 {
            return Ok(f);
        }
        let e = io::Error::last_os_error();
        if e.kind() != io::ErrorKind::WouldBlock {
            return Err(KeyError::Io(e));
        }
        if crate::quit::requested() {
            return Err(KeyError::Io(io::Error::new(
                io::ErrorKind::Interrupted,
                "asked to quit while waiting for the key",
            )));
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Load the data key, or make one when there is neither a key nor data. Call once per
/// process before any note is read or written.
pub fn init() -> Result<(), KeyError> {
    if ready() {
        return Ok(());
    }
    let dir = data_dir_attr();
    let attrs = attributes(&dir);
    let key = match test_key() {
        Some(k) => k,
        None => match keyring_get(&attrs)? {
            Some(k) => k,
            None => {
                // `serve`, `show` and note processes may start together: one at a time
                // here, or two make a key and one writes with a key nobody keeps.
                let lock = init_lock()?;
                if let Some(k) = keyring_get(&attrs)? {
                    verify(&k)?;
                    drop(lock);
                    let _ = KEY.set(k);
                    return Ok(());
                }
                // encrypted data here already (even with `keycheck.bin` lost): a new key
                // would set all of it aside as damaged; ask for the recovery code instead
                if check_file().exists() || !sealed_files().is_empty() {
                    return Err(KeyError::Missing);
                }
                let k = Zeroizing::new(random::<32>().map_err(KeyError::Io)?);
                keyring_put(&dir, &k)?;
                // only use a key the keyring really gives back
                let k = match keyring_get(&attrs)? {
                    Some(back) if *back == *k => k,
                    _ => {
                        return Err(KeyError::Keyring(
                            "the new key did not come back from the keyring".into(),
                        ));
                    }
                };
                verify(&k)?; // writes the check file while the lock is held
                let _ = KEY.set(k);
                drop(lock);
                return Ok(());
            }
        },
    };
    verify(&key)?;
    let _ = KEY.set(key);
    Ok(())
}

/// Use a recovery code: it must open this data; then it is stored in the keyring again.
pub fn restore(code: &str) -> Result<(), KeyError> {
    let key = decode_code(code).ok_or_else(|| KeyError::BadCode(code_problem(code)))?;
    if sealed_files().is_empty() && !check_file().exists() {
        return Err(KeyError::Io(io::Error::other(
            "there are no encrypted notes here",
        )));
    }
    let check_ok = std::fs::read(check_file()).is_ok_and(|b| check_opens(&key, &b));
    // the code must open the data itself; a check file from another key (data copied back
    // from a backup without it) is replaced
    data_opens(&key, &sealed_files(), check_ok)?;
    // no sealed data to test the code on: the check file is the only proof, so a code
    // it does not take (a typo still decodes to some key) must not replace it
    if !check_ok && sealed_files().is_empty() {
        return Err(KeyError::WrongKey);
    }
    if !check_ok {
        write_check(&key)?;
    }
    verify(&key)?;
    keyring_put(&data_dir_attr(), &key)?;
    let _ = KEY.set(key);
    Ok(())
}

// ------------------------------------------------------------------ recovery code

const B32: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

/// The data key as 52 characters in groups of four (no I, O, 0, 1: easy to copy by hand).
pub fn recovery_code() -> Option<Zeroizing<String>> {
    KEY.get().map(|k| encode_code(k))
}

fn encode_code(key: &[u8; 32]) -> Zeroizing<String> {
    // room for all of it up front: a String that grows frees its smaller buffer, with
    // part of the code in it, unwiped
    let mut chars = Zeroizing::new(String::with_capacity(56));
    let (mut acc, mut bits) = (0u32, 0u32);
    for &b in key.iter() {
        acc = (acc << 8) | u32::from(b);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            chars.push(B32[((acc >> bits) & 31) as usize] as char);
        }
        acc &= (1 << bits) - 1;
    }
    if bits > 0 {
        chars.push(B32[((acc << (5 - bits)) & 31) as usize] as char);
    }
    let mut out = Zeroizing::new(String::with_capacity(72));
    for (i, c) in chars.chars().enumerate() {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(c);
    }
    out
}

/// What is wrong with a typed code, in words (it is 52 letters and digits without the
/// letters I and O and the digits 0 and 1, which are left out so they cannot be mixed up).
fn code_problem(code: &str) -> String {
    let chars: Vec<char> = code
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\n' | '\t'))
        .collect();
    if let Some(bad) = chars
        .iter()
        .find(|c| !c.is_ascii() || !B32.contains(&(c.to_ascii_uppercase() as u8)))
    {
        return match bad {
            'I' | 'i' | 'O' | 'o' | '0' | '1' => {
                format!(
                    "\"{bad}\" is not used in it (the letters I and O and the digits 0 and 1 are left out: check for a mix-up)"
                )
            }
            c => format!("\"{c}\" does not belong in it (letters and digits only)"),
        };
    }
    format!("it has {} characters, it should have 52", chars.len())
}

fn decode_code(code: &str) -> Option<Zeroizing<[u8; 32]>> {
    let mut key = Zeroizing::new([0u8; 32]);
    let (mut acc, mut bits, mut n) = (0u32, 0u32, 0usize);
    for c in code
        .chars()
        .filter(|c| !matches!(c, '-' | ' ' | '\n' | '\t'))
    {
        if !c.is_ascii() {
            return None; // `as u8` would turn U+0141 into 'A'
        }
        let c = c.to_ascii_uppercase() as u8;
        let v = B32.iter().position(|&x| x == c)? as u32;
        acc = (acc << 5) | v;
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            if n == 32 {
                return None;
            }
            key[n] = (acc >> bits) as u8;
            n += 1;
            acc &= (1 << bits) - 1;
        }
    }
    (n == 32 && acc == 0).then_some(key)
}

/// Tests: a fixed key for this test process.
#[cfg(test)]
pub fn set_test_key() {
    let _ = KEY.set(Zeroizing::new([42u8; 32]));
}

#[cfg(test)]
mod tests {
    #[test]
    fn sealed_files_are_notes_and_boards_only() {
        use std::fs;
        let k = [5u8; 32];
        let dir = std::env::temp_dir().join(format!("nero-notes-sealed-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(dir.join("notes")).unwrap();
        fs::create_dir_all(dir.join("topics/trip/board")).unwrap();
        let sealed = seal_with(&k, b"{}").unwrap();
        // a board-only data folder still has something to test a code on
        fs::write(dir.join("board.json"), &sealed).unwrap();
        fs::write(dir.join("topics/trip/board.json"), &sealed).unwrap();
        fs::write(dir.join("notes/a.json"), &sealed).unwrap();
        // never opens under its own name: must not count, or it locks every start out
        fs::write(dir.join("notes/b.json.damaged-20261219"), &sealed).unwrap();
        fs::write(dir.join("notes/.a.json.tmp"), &sealed).unwrap();
        fs::write(dir.join("topics/trip/board/x.png"), &sealed).unwrap();
        let mut got: Vec<_> = sealed_files_in(&dir)
            .iter()
            .map(|p| p.strip_prefix(&dir).unwrap().to_string_lossy().into_owned())
            .collect();
        got.sort();
        assert_eq!(
            got,
            ["board.json", "notes/a.json", "topics/trip/board.json"]
        );
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_only_file_is_named_not_blamed_on_the_key() {
        let k = [5u8; 32];
        let dir = std::env::temp_dir().join(format!("nero-notes-opens-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let bad = dir.join("board.json");
        let mut sealed = seal_v2(&k, "board.json", b"{}").unwrap();
        *sealed.last_mut().unwrap() ^= 1;
        std::fs::write(&bad, &sealed).unwrap();
        let files = vec![bad.clone()];
        assert!(matches!(data_opens(&k, &files, true), Err(KeyError::Unopened(p, 1)) if p == bad));
        // no check file to prove the key: still the key's fault (a backup of another key)
        assert!(matches!(
            data_opens(&k, &files, false),
            Err(KeyError::WrongKey)
        ));
        assert!(data_opens(&k, &[], false).is_ok());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_damaged_check_file_does_not_lock_the_right_key_out() {
        let k = [5u8; 32];
        let dir = std::env::temp_dir().join(format!("nero-notes-check-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.json"), dir.join("b.json"));
        for p in [&a, &b] {
            let sealed = seal_v2(&k, &crate::store::label_of(p), b"{}").unwrap();
            std::fs::write(p, sealed).unwrap();
        }
        let files = vec![a, b.clone()];
        assert!(only_check_damaged(&k, &files));
        assert!(!only_check_damaged(&[6u8; 32], &files));
        // no data: nothing proves the key
        assert!(!only_check_damaged(&k, &[]));
        // one file of another key: the check file may belong to that one
        let other = seal_v2(&[6u8; 32], &crate::store::label_of(&b), b"{}").unwrap();
        std::fs::write(&b, other).unwrap();
        assert!(!only_check_damaged(&k, &files));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_mistyped_recovery_code_is_said_apart() {
        let key = [9u8; 32];
        let code = encode_code(&key);
        assert!(decode_code(&code).is_some());
        // an O typed for the 0 that is not in the alphabet, a letter too many or few
        let typo = code.replacen(
            code.chars().find(|c| c.is_ascii_alphabetic()).unwrap(),
            "O",
            1,
        );
        assert!(
            code_problem(&typo).contains("not used"),
            "{}",
            code_problem(&typo)
        );
        assert!(
            code_problem(&code[..code.len() - 3]).contains("characters"),
            "{}",
            code_problem(&code[..code.len() - 3])
        );
        assert!(code_problem("ABC-é").contains("does not belong"));
    }

    use super::*;

    #[test]
    fn bus_io_errors_keep_their_reason_and_are_retried() {
        use oo7::dbus::{Error as D, ServiceError as S};
        use oo7::zbus::Error as Z;
        let io = || {
            std::sync::Arc::new(io::Error::new(
                io::ErrorKind::ConnectionReset,
                "connection reset by peer",
            ))
        };
        let wrapped = oo7::Error::DBus(D::Service(S::ZBus(Z::InputOutput(io()))));
        assert!(matches!(kr_err(wrapped), KeyError::Bus(w) if w.contains("connection reset")));
        assert!(matches!(
            kr_err(oo7::Error::DBus(D::ZBus(Z::InputOutput(io())))),
            KeyError::Bus(_)
        ));
        // a dismissed unlock prompt is not retried (that would ask again and again)
        assert!(matches!(
            kr_err(oo7::Error::DBus(D::Dismissed)),
            KeyError::Dismissed
        ));

        let mut tries = 0;
        let r: Result<(), KeyError> = with_retry(|| {
            tries += 1;
            if tries < 3 {
                Err(KeyError::Bus("x".into()))
            } else {
                Ok(())
            }
        });
        assert!(r.is_ok() && tries == 3);
        let mut tries = 0;
        let r: Result<(), KeyError> = with_retry(|| {
            tries += 1;
            Err(KeyError::Keyring("locked".into()))
        });
        assert!(r.is_err() && tries == 1);
    }

    #[test]
    fn seal_open_roundtrip() {
        let k = [7u8; 32];
        let s = seal_with(&k, b"hello agenda").unwrap();
        assert!(is_encrypted(&s));
        assert!(!s.windows(5).any(|w| w == b"hello"));
        assert_eq!(open_with(&k, &s).unwrap().as_slice(), b"hello agenda");
        assert!(open_with(&[8u8; 32], &s).is_err());
        let mut bad = s.clone();
        *bad.last_mut().unwrap() ^= 1;
        assert!(open_with(&k, &bad).is_err());
        assert!(open_with(&k, b"{\"plain\":1}").is_err());
        assert_ne!(seal_with(&k, b"x").unwrap(), seal_with(&k, b"x").unwrap());
    }

    #[test]
    fn files_are_bound_to_their_name() {
        let k = [9u8; 32];
        let s = seal_v2(&k, "notes/a.json", b"note a").unwrap();
        assert!(is_encrypted(&s));
        assert_eq!(
            open_any(&k, "notes/a.json", &s, false).unwrap().as_slice(),
            b"note a"
        );
        assert!(
            open_any(&k, "notes/b.json", &s, true).is_err(),
            "swapped file must not open"
        );
        let old = seal_with(&k, b"old").unwrap();
        assert_eq!(
            open_any(&k, "x.json", &old, true).unwrap().as_slice(),
            b"old"
        );
        assert!(
            open_any(&k, "x.json", &old, false).is_err(),
            "v1 refused for our own notes"
        );
    }

    #[test]
    fn in_place_open_matches_the_copying_one() {
        let k = [7u8; 32];
        let plain: Vec<u8> = (0..100_000u32).map(|i| i as u8).collect();
        let s = seal_v2(&k, "board/x.file", &plain).unwrap();
        assert_eq!(s.len(), 8 + 24 + plain.len() + 16);
        assert_eq!(
            open_any(&k, "board/x.file", &s, false).unwrap().as_slice(),
            &plain[..]
        );
        assert_eq!(
            open_in_place(&k, "board/x.file", s.clone())
                .unwrap()
                .as_slice(),
            &plain[..]
        );
        assert!(
            open_in_place(&k, "board/y.file", s.clone()).is_err(),
            "swapped file must not open"
        );
        let mut bad = s.clone();
        bad[100] ^= 1;
        assert!(
            open_in_place(&k, "board/x.file", bad).is_err(),
            "damaged file must not open"
        );
        assert!(
            open_in_place(&k, "x", seal_with(&k, b"old").unwrap()).is_err(),
            "v1 refused"
        );
        assert!(open_in_place(&k, "x", b"PLNENC2\nshort".to_vec()).is_err());
    }

    #[test]
    fn files_sealed_by_0_2_42_still_open() {
        // sealed by the v0.2.42 build (chacha20poly1305 0.10): a crate bump must not lock notes out
        let hex = |s: &str| -> Vec<u8> {
            (0..s.len())
                .step_by(2)
                .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
                .collect()
        };
        let k = [3u8; 32];
        let v2 = hex(
            "504c4e454e43320a494c7fe060cc51bbd86d4e15488a1e29e95db9ba8c575409c30132b9fec1e727c525bf71ad98466ced647875a08afcb74cc39cec68c595cd",
        );
        let v1 = hex(
            "504c4e454e43310a1f52c9b4e79a160965345cf5ac1f354e4a037f75b18d4b6f32663a5c5c0c8f4fa952f95c7705bab02d33e25b9c09278b2a23c0c8b0061910",
        );
        let want: &[u8] = b"sealed by 0.2.42";
        assert_eq!(
            open_any(&k, "notes/kat.json", &v2, false)
                .unwrap()
                .as_slice(),
            want
        );
        assert_eq!(
            open_in_place(&k, "notes/kat.json", v2).unwrap().as_slice(),
            want
        );
        assert_eq!(open_with(&k, &v1).unwrap().as_slice(), want);
    }

    #[test]
    fn recovery_code_roundtrip() {
        let mut k = [0u8; 32];
        for (i, b) in k.iter_mut().enumerate() {
            *b = (i * 37 + 11) as u8;
        }
        let code = encode_code(&k);
        assert_eq!(code.chars().filter(|c| *c != '-').count(), 52);
        assert_eq!(*decode_code(&code).unwrap(), k);
        assert_eq!(
            *decode_code(&code.to_lowercase().replace('-', " ")).unwrap(),
            k
        );
        assert!(decode_code(&code[..code.len() - 2]).is_none());
        assert!(decode_code("I0").is_none());
    }
}
