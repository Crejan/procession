//! Workspaces: directories of `.service` files that a user registers in `~/.config/p-layer/workspaces.toml`.
//!
//! ```toml
//! workspaces = ["/home/kim/rt-stack", "/srv/shared/units"]
//! ```
//!
//! A workspace's name is the last component of its directory; two registered directories never share one. The units
//! of a workspace are the `*.service` files of `<dir>/<hostname>/` where that directory exists, else of `<dir>/`.
//! Everything here is done as the user the file belongs to: the CLI's `ws add` and `ws remove` run as that user and
//! write the file themselves, and the daemon reads it in the short-lived child it dropped to the user's uid in
//! (`crate::units`).

use std::ffi::{CStr, CString, OsStr};
use std::io::Write as _;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

/// The file, below the home directory.
pub const FILE: &str = ".config/p-layer/workspaces.toml";

/// The most workspaces one person registers.
pub const MAX_WORKSPACES: usize = 64;

/// The most units listed of one workspace.
pub const MAX_UNITS: usize = 256;

/// The longest path accepted.
const MAX_PATH_BYTES: usize = 4096;

/// A refusal or a failure: the check that names it, and why.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    pub check: &'static str,
    pub message: String,
}

impl Problem {
    pub(crate) fn new(check: &'static str, message: impl Into<String>) -> Self {
        Self { check, message: message.into() }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.check, self.message)
    }
}

/// A registered directory and the name it goes by.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Workspace {
    pub name: String,
    pub dir: PathBuf,
}

/// The account behind a uid, as the user database has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    pub login: String,
    pub uid: u32,
    pub gid: u32,
    pub dir: PathBuf,
}

/// The account with `uid`: its login, primary gid and home directory (`getpwuid_r`).
///
/// # Errors
/// `account`: no such account, no usable home directory, or the database did not answer.
pub fn home_of(uid: u32) -> Result<Home, Problem> {
    let mut buffer = vec![0_u8; 1024];
    loop {
        // SAFETY: `passwd` is plain data for which all-zero is valid; it is read only after `getpwuid_r` filled it.
        let mut entry: libc::passwd = unsafe { std::mem::zeroed() };
        let mut found: *mut libc::passwd = std::ptr::null_mut();
        // SAFETY: `entry`, `buffer` and `found` are valid for the call, `buffer.len()` is the buffer's size, and
        // `getpwuid_r` writes only inside them.
        let status =
            unsafe { libc::getpwuid_r(uid, &raw mut entry, buffer.as_mut_ptr().cast(), buffer.len(), &raw mut found) };
        if status == libc::ERANGE && buffer.len() < 1 << 20 {
            buffer.resize(buffer.len() * 2, 0);
            continue;
        }
        if status != 0 || found.is_null() {
            return Err(Problem::new("account", format!("no account with uid {uid} in the user database")));
        }
        // SAFETY: `getpwuid_r` filled `entry` with NUL-terminated strings that live in `buffer`.
        let (name, dir) = unsafe { (CStr::from_ptr(entry.pw_name), CStr::from_ptr(entry.pw_dir)) };
        let (Ok(login), dir) = (name.to_str(), PathBuf::from(OsStr::from_bytes(dir.to_bytes()))) else {
            return Err(Problem::new("account", "the account's name is not text"));
        };
        if !dir.is_absolute() || dir.as_os_str().as_bytes().len() > MAX_PATH_BYTES {
            return Err(Problem::new("account", format!("the home directory of uid {uid} is not an absolute path")));
        }
        return Ok(Home { login: login.to_owned(), uid, gid: entry.pw_gid, dir });
    }
}

/// This host's name.
#[must_use]
pub fn hostname() -> String {
    let mut buffer = [0_u8; 256];
    // SAFETY: `gethostname` writes at most `buffer.len()` bytes into `buffer`.
    let status = unsafe { libc::gethostname(buffer.as_mut_ptr().cast(), buffer.len()) };
    if status != 0 {
        return String::new();
    }
    buffer[buffer.len() - 1] = 0;
    CStr::from_bytes_until_nul(&buffer).ok().and_then(|c| c.to_str().ok()).unwrap_or_default().to_owned()
}

/// A workspace's name: letters, digits, `_`, `.` and `-`, not starting with `.` or `-`, at most 64 characters.
#[must_use]
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with(['.', '-'])
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
}

/// A unit file's name: `<stem>.service`, with letters, digits, `_`, `.`, `:` and `-` in the stem, not starting with `.`
/// or `-`. A template (`@`) is no unit of its own and is not one.
#[must_use]
pub fn valid_unit(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".service") else { return false };
    !stem.is_empty()
        && name.len() <= 255
        && !name.starts_with(['.', '-'])
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

fn file_of(home: &Path) -> PathBuf {
    home.join(FILE)
}

#[derive(serde::Deserialize, Default)]
#[serde(default, deny_unknown_fields)]
struct Stored {
    workspaces: Vec<String>,
}

fn named(dir: &Path) -> Result<Workspace, Problem> {
    let name = dir.file_name().and_then(OsStr::to_str).unwrap_or_default();
    if !valid_name(name) {
        return Err(Problem::new(
            "workspace_name",
            "a workspace is named by the last component of its directory: letters, digits, _, . and -, not starting \
             with . or -, 64 characters at most",
        ));
    }
    Ok(Workspace { name: name.to_owned(), dir: dir.to_owned() })
}

/// The workspaces `home` has registered, in the order of the file; none where there is no file.
///
/// # Errors
/// `workspaces_file`: the file cannot be read, is not what this build writes, or holds a directory that is not an
/// absolute path, a name used twice, or more than [`MAX_WORKSPACES`].
pub fn registered(home: &Path) -> Result<Vec<Workspace>, Problem> {
    let path = file_of(home);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(Problem::new("workspaces_file", format!("{}: {}", path.display(), e.kind()))),
    };
    let bad = |why: String| Problem::new("workspaces_file", format!("{}: {why}", path.display()));
    let stored: Stored = p_ermit::settings::parse_toml(&bytes).map_err(|e| bad(e.to_string()))?;
    if stored.workspaces.len() > MAX_WORKSPACES {
        return Err(bad(format!("more than {MAX_WORKSPACES} workspaces")));
    }
    let mut found: Vec<Workspace> = Vec::new();
    for dir in &stored.workspaces {
        let dir = PathBuf::from(dir);
        if !dir.is_absolute() || dir.as_os_str().as_bytes().len() > MAX_PATH_BYTES {
            return Err(bad("a workspace is an absolute path".into()));
        }
        let workspace = named(&dir).map_err(|p| bad(p.message))?;
        if found.iter().any(|w| w.name == workspace.name) {
            return Err(bad(format!("the name {} is used by two workspaces", workspace.name)));
        }
        found.push(workspace);
    }
    Ok(found)
}

/// `workspaces` written to `home`'s file: a temporary file in the same directory, then a rename, so a reader sees the
/// old file or the new one.
fn store(home: &Path, workspaces: &[Workspace]) -> Result<(), Problem> {
    let path = file_of(home);
    let failed = |e: std::io::Error| Problem::new("workspaces_file", format!("{}: {}", path.display(), e.kind()));
    let dir = path.parent().unwrap_or(home);
    std::fs::create_dir_all(dir).map_err(failed)?;
    let mut text = String::from("# Written by `player ws add` and `player ws remove`.\nworkspaces = [\n");
    for w in workspaces {
        let quoted = serde_json::to_string(&w.dir.display().to_string()).unwrap_or_default();
        text.push_str(&format!("  {quoted},\n"));
    }
    text.push_str("]\n");
    // What is written is what `registered` reads back.
    p_ermit::settings::parse_toml::<Stored>(text.as_bytes())
        .map_err(|e| Problem::new("workspaces_file", format!("not written: {e}")))?;
    let temporary = dir.join(format!(".workspaces.toml.{}.tmp", std::process::id()));
    let written = (|| {
        let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&temporary)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        std::fs::rename(&temporary, &path)
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&temporary);
        return Err(failed(e));
    }
    Ok(())
}

/// Registers `dir` for the account whose home is `home`.
///
/// # Errors
/// `workspace_dir` (not a directory, or a path that cannot be kept), `workspace_name`, `workspace_known` (the
/// directory or its name is registered), `workspace_limit`, or `workspaces_file`.
pub fn add(home: &Path, dir: &Path) -> Result<Workspace, Problem> {
    let dir = std::fs::canonicalize(dir)
        .map_err(|e| Problem::new("workspace_dir", format!("{}: {}", dir.display(), e.kind())))?;
    if !dir.is_dir() {
        return Err(Problem::new("workspace_dir", format!("{} is not a directory", dir.display())));
    }
    let shown = dir.display().to_string();
    if dir.as_os_str().as_bytes().len() > MAX_PATH_BYTES
        || shown.chars().any(char::is_control)
        || dir.to_str().is_none()
    {
        return Err(Problem::new("workspace_dir", "the path has a character that cannot be kept in the file"));
    }
    let workspace = named(&dir)?;
    let mut all = registered(home)?;
    if let Some(known) = all.iter().find(|w| w.name == workspace.name) {
        let why =
            if known.dir == workspace.dir { "is registered already" } else { "names another registered directory" };
        return Err(Problem::new(
            "workspace_known",
            format!("{}: the name {} {why}: {}", shown, workspace.name, known.dir.display()),
        ));
    }
    if all.len() >= MAX_WORKSPACES {
        return Err(Problem::new("workspace_limit", format!("{MAX_WORKSPACES} workspaces are registered")));
    }
    all.push(workspace.clone());
    store(home, &all)?;
    Ok(workspace)
}

/// Removes the workspace `which` names, a registered name or a registered directory; the directory itself is not
/// touched.
///
/// # Errors
/// `workspace_unknown`, or `workspaces_file`.
pub fn remove(home: &Path, which: &str) -> Result<Workspace, Problem> {
    let mut all = registered(home)?;
    let by_path = std::fs::canonicalize(which).ok();
    let at = all
        .iter()
        .position(|w| w.name == which || w.dir.as_os_str() == OsStr::new(which) || Some(&w.dir) == by_path.as_ref())
        .ok_or_else(|| Problem::new("workspace_unknown", format!("no registered workspace {which}")))?;
    let gone = all.remove(at);
    store(home, &all)?;
    Ok(gone)
}

/// Where a workspace's unit files are: `<dir>/<hostname>/` where that directory exists, else `<dir>/`.
#[must_use]
pub fn units_dir(workspace: &Workspace, hostname: &str) -> PathBuf {
    let own = workspace.dir.join(hostname);
    if valid_name(hostname) && own.is_dir() { own } else { workspace.dir.clone() }
}

/// The unit files of `dir`, by name: regular files (a link to one counts) whose name is a unit's.
///
/// # Errors
/// `workspace_dir`: the directory cannot be read.
pub fn unit_files(dir: &Path) -> Result<Vec<(String, PathBuf)>, Problem> {
    let read = std::fs::read_dir(dir)
        .map_err(|e| Problem::new("workspace_dir", format!("{}: {}", dir.display(), e.kind())))?;
    let mut files: Vec<(String, PathBuf)> = read
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            (valid_unit(&name) && entry.path().is_file()).then(|| (name, entry.path()))
        })
        .collect();
    files.sort();
    files.truncate(MAX_UNITS);
    Ok(files)
}

/// A C string for the system calls of `crate::units`; `None` where the text holds a NUL.
#[must_use]
pub(crate) fn c_string(text: &str) -> Option<CString> {
    CString::new(text).ok()
}
