//! The VPN key where pledge keeps its keys in files (`SPEC.md`, section 2): an ECDSA P-256 key that pledge makes in its
//! own process and keeps as PKCS#8 in `vpn/key.pk8` in the state directory. It signs its own signing request and
//! nothing else. It is no purpose of `pledge keys`, no key holder and no `own-keys.json` has it, no socket offers it,
//! and nothing prints it or copies it.

use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _, PermissionsExt as _};
use std::path::Path;

use ring::rand::SystemRandom;
use ring::signature::{ECDSA_P256_SHA256_ASN1_SIGNING, EcdsaKeyPair, KeyPair as _};

use crate::error::{Error, Result};
use crate::paths::{check_private, ensure_private_dir};
use crate::setup_code::wipe;
use crate::strict::FormatError;
use crate::vpn::VpnRequest;
use crate::x509::POINT_BYTES;

/// The key's directory in the state directory.
pub const DIR_NAME: &str = "vpn";
/// The key's file in it.
pub const FILE_NAME: &str = "key.pk8";
/// A P-256 key in PKCS#8 is far below this.
const MAX_BYTES: usize = 1024;

/// The VPN key. Not `Debug`: it is the private key.
pub(crate) struct VpnKey {
    pair: EcdsaKeyPair,
    /// The PKCS#8 of a key that was made and is not written yet.
    unwritten: Option<ring::pkcs8::Document>,
}

impl VpnKey {
    /// The key pledge holds in the state directory `state`; `None` if there is no file.
    ///
    /// # Errors
    ///
    /// [`Error::Unsafe`], [`Error::Corrupt`] or [`Error::Io`], each naming what lies there: the file is a symlink or no
    /// file, has another mode than 0600 or another owner, or is no P-256 key in PKCS#8; or its directory is not the
    /// person's alone. Nothing is then made over it.
    pub(crate) fn held(state: &Path) -> Result<Option<Self>> {
        let dir = state.join(DIR_NAME);
        if !is_there(&dir)? {
            return Ok(None);
        }
        check_private(&dir, true)?;
        let path = dir.join(FILE_NAME);
        if !is_there(&path)? {
            return Ok(None);
        }
        let mut bytes = read(&path, MAX_BYTES)?;
        let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &bytes, &SystemRandom::new());
        wipe(&mut bytes);
        let pair = pair.map_err(|_| Error::Corrupt { path, problem: "is no ECDSA P-256 key in PKCS#8".into() })?;
        Ok(Some(Self { pair, unwritten: None }))
    }

    /// A new key, whose point is not one `taken` names; it is on no disk until [`write`](Self::write).
    ///
    /// # Errors
    ///
    /// [`Error::Refused`] if the system's random source gives none.
    pub(crate) fn make(taken: impl Fn(&[u8]) -> bool) -> Result<Self> {
        let rng = SystemRandom::new();
        // A second try is for a source that gave a key twice; a source that keeps doing it is no source.
        for _ in 0..2 {
            let failed = || Error::Refused("the system's random source made no VPN key".into());
            let document = EcdsaKeyPair::generate_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, &rng).map_err(|_| failed())?;
            let pair = EcdsaKeyPair::from_pkcs8(&ECDSA_P256_SHA256_ASN1_SIGNING, document.as_ref(), &rng)
                .map_err(|_| failed())?;
            if !taken(pair.public_key().as_ref()) {
                return Ok(Self { pair, unwritten: Some(document) });
            }
        }
        Err(Error::Refused("the system's random source made a key there is already".into()))
    }

    /// Its public half: an uncompressed point.
    pub(crate) fn point(&self) -> &[u8] {
        self.pair.public_key().as_ref()
    }

    /// The signing request for `person`'s certificate over this key: the one thing the key signs.
    ///
    /// # Errors
    ///
    /// [`FormatError`] if the key does not sign, or what came of it is not a request pledge reads.
    pub(crate) fn request(&self, person: &str) -> std::result::Result<VpnRequest, FormatError> {
        let point = <[u8; POINT_BYTES]>::try_from(self.point())
            .map_err(|_| crate::strict::wrong("vpn_request", "for a P-256 key"))?;
        VpnRequest::sign(person, &point, &self.pair)
    }

    /// Writes a key that was made into `state`, atomically and synced, 0600 in a directory of mode 0700. Returns
    /// whether there was one to write: a key that was read stays as it lies.
    ///
    /// # Errors
    ///
    /// [`Error::Io`] or [`Error::Unsafe`]: it is then not pledge's.
    pub(crate) fn write(&mut self, state: &Path) -> Result<bool> {
        let Some(document) = &self.unwritten else { return Ok(false) };
        let dir = state.join(DIR_NAME);
        ensure_private_dir(&dir)?;
        let path = dir.join(FILE_NAME);
        let temp = path.with_extension("pk8.new");
        put(&temp, &path, document.as_ref()).inspect_err(|_| drop(fs::remove_file(&temp)))?;
        // The names too, the directory's with the key's: a key a request went out for is there after a crash.
        for synced in [&dir, state] {
            fs::File::open(synced)
                .and_then(|dir| dir.sync_all())
                .map_err(Error::io(format!("writing {}", path.display())))?;
        }
        self.unwritten = None;
        Ok(true)
    }
}

pub(crate) fn is_there(path: &Path) -> Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(Error::io(format!("examining {}", path.display()))(e)),
    }
}

/// The bytes of a file in the VPN's directory, at most `max` of them, which is a plain file of this user with mode
/// 0600, exactly.
pub(crate) fn read(path: &Path, max: usize) -> Result<Vec<u8>> {
    let unsafe_ = |problem| Error::Unsafe { path: path.to_owned(), problem };
    let context = || format!("reading {}", path.display());
    let found = fs::symlink_metadata(path).map_err(Error::io(context()))?;
    if found.file_type().is_symlink() {
        return Err(unsafe_("is a symlink"));
    }
    if !found.is_file() {
        return Err(unsafe_("is not a file"));
    }
    // Neither a link put there since, nor a pipe that never ends the opening.
    let file = fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(path)
        .map_err(Error::io(context()))?;
    let opened = file.metadata().map_err(Error::io(context()))?;
    if !opened.is_file() {
        return Err(unsafe_("is not a file"));
    }
    // SAFETY: getuid has no preconditions.
    if opened.uid() != unsafe { libc::getuid() } {
        return Err(unsafe_("is not owned by this user"));
    }
    if opened.mode() & 0o7777 != 0o600 {
        return Err(unsafe_("does not have mode 0600"));
    }
    // Large enough from the start: no copy of the key is left behind by growing.
    let mut bytes = Vec::with_capacity(max + 1);
    file.take(max as u64 + 1).read_to_end(&mut bytes).map_err(Error::io(context()))?;
    if bytes.len() > max {
        wipe(&mut bytes);
        return Err(Error::Corrupt { path: path.to_owned(), problem: "is larger than pledge writes it".into() });
    }
    Ok(bytes)
}

/// `bytes` into `path`, by way of `temp`: 0600, synced.
pub(crate) fn put(temp: &Path, path: &Path, bytes: &[u8]) -> Result<()> {
    let context = || format!("writing {}", path.display());
    match fs::remove_file(temp) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(Error::io(context())(e)),
        _ => {}
    }
    let mut file =
        fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(temp).map_err(Error::io(context()))?;
    // Exactly 0600, whatever the umask.
    file.set_permissions(fs::Permissions::from_mode(0o600))
        .and_then(|()| file.write_all(bytes))
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(temp, path))
        .map_err(Error::io(context()))
}
