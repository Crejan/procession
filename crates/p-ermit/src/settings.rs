//! Reading a program's settings file, one way for every program that has one: **a file that nobody but its owner
//! (and root) can write**, of **one object** with **no unknown key** and **no key twice**, within a size limit, and
//! errors that never hold a value from the file.
//!
//! Two classes of file, one strictness:
//!
//! - **JSON**, for programs that speak the approval system's formats, is read by `p-act` (`p_act::settings::read`,
//!   `read_optional`, `parse`), on top of [`read_checked`]: one JSON object and nothing else, no member twice at the top.
//! - **TOML** (`read_toml`, `read_toml_optional`, `parse_toml`; feature `toml`, off by default, which brings `toml` 0.9
//!   and `serde`) for the tools a person configures by hand.
//!
//! [`keys`] (with `toml` or `json`) lists the keys a settings type accepts, taken from its serde derive, so that a
//! program can say which keys it takes.
//!
//! What every reader does, in [`read_checked`]:
//!
//! - *Who can write it*: the file is opened first and the checks are on the open file (no gap between the check and
//!   the read). It must be a regular file, owned by root or by the user running the program, with no group or other
//!   write permission. A file somebody else can replace or edit is a way to change what a program that runs with
//!   more rights does. (The directory it is in matters as much; this does not look at it. Access control lists are
//!   not looked at either.)
//! - *No unknown key*: the readers cannot know the keys, so the caller's type must say so:
//!   `#[serde(deny_unknown_fields)]` on it and on every struct inside it (a type that does not would let an unknown
//!   key through, and nothing here can tell). The error then is [`SettingsError::Invalid`], which names the key.
//! - *Values stay out of errors*: `serde` and the parsers write the offending value into some messages
//!   (`invalid type: string "..."`), and a settings file may hold a secret. Errors say what kind of thing is wrong and
//!   where (line and column), and keep the names of keys (the caller's own, or what tells a person which one to remove).

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

/// A settings file is at most this long unless the caller says otherwise.
pub const DEFAULT_MAX_BYTES: u64 = 1024 * 1024;

/// Why a settings file was refused. Never holds the file's content.
#[derive(Debug)]
pub enum SettingsError {
    /// There is no such file (or a directory on the way is missing): for the caller to decide what that means
    /// (an empty configuration, "none", or an error), without looking at an I/O error's kind.
    NotFound(String),
    Io {
        path: String,
        source: std::io::Error,
    },
    NotARegularFile(String),
    WritableByOthers {
        path: String,
        mode: u32,
    },
    /// A secret file that its group or others can read or write at all (any bit in `0o077`).
    ReadableByOthers {
        path: String,
        mode: u32,
    },
    WrongOwner {
        path: String,
        uid: u32,
    },
    TooLarge(String),
    /// The JSON file is not one object (what is wrong, without a value).
    NotAnObject(String),
    ByteOrderMark,
    NotUtf8,
    /// A key or value the caller's type does not accept, or syntax that is wrong (what and where, without a value).
    Invalid(String),
}

impl fmt::Display for SettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingsError::NotFound(path) => write!(f, "{} does not exist", shown_path(path)),
            SettingsError::Io { path, source } => write!(f, "cannot read {}: {source}", shown_path(path)),
            SettingsError::NotARegularFile(path) => write!(f, "{} is not a regular file", shown_path(path)),
            SettingsError::WritableByOthers { path, mode } => write!(
                f,
                "{} can be written by someone other than its owner (mode {mode:04o}); a settings file must not be writable by its group or by others: run `chmod 600 {}`",
                shown_path(path),
                shown_path(&shell_quote(path))
            ),
            SettingsError::ReadableByOthers { path, mode } => write!(
                f,
                "{} can be read or written by someone other than its owner (mode {mode:04o}); a secret file must not have any permission for its group or for others: run `chmod 600 {}`",
                shown_path(path),
                shown_path(&shell_quote(path))
            ),
            SettingsError::WrongOwner { path, uid } => write!(
                f,
                "{} is owned by user {uid}, who is neither root nor the user running this program; a settings file must be owned by root or by the user that runs the program: as root, run `chown <that user> {}`",
                shown_path(path),
                shown_path(&shell_quote(path))
            ),
            SettingsError::TooLarge(path) => write!(f, "{} is larger than the limit", shown_path(path)),
            SettingsError::NotAnObject(why) => write!(f, "not one JSON object: {}", shown(why)),
            SettingsError::ByteOrderMark => f.write_str("the file has a byte order mark"),
            SettingsError::NotUtf8 => f.write_str("the file is not UTF-8"),
            SettingsError::Invalid(why) => f.write_str(&shown(why)),
        }
    }
}

impl std::error::Error for SettingsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            SettingsError::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// A path or a message that may hold text from outside, escaped and bounded for a message. (The escape doubles a
/// backslash, which a path rarely has.)
fn shown(s: &str) -> String {
    crate::text::escape_clipped(s, 512).text
}

/// A path for a message or for a command to type: **as it is** if it has nothing the rule refuses (so that a remedy such
/// as `chmod 600 '/tmp/it'\\''s'` stays exact), else escaped and bounded.
fn shown_path(s: &str) -> String {
    if crate::text::check(s).is_ok() { s.to_owned() } else { crate::text::escape_clipped(s, 512).text }
}

/// `path` as one word for a shell, for the remedy in a message: left alone if it has only safe characters, else in
/// single quotes. It is the caller's own argument, never a value from the file.
fn shell_quote(path: &str) -> String {
    if !path.is_empty()
        && path.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'/' | b'.' | b'_' | b'-' | b'+' | b',' | b':' | b'@' | b'%' | b'=')
        })
    {
        path.to_owned()
    } else {
        format!("'{}'", path.replace('\'', "'\\''"))
    }
}

/// Whether a file with this owner and mode may be trusted by a program running as `euid`: owned by root
/// or by `euid`, and not writable by its group or by others.
pub fn check_owner_and_mode(path: &str, uid: u32, mode: u32, euid: u32) -> Result<(), SettingsError> {
    if mode & 0o022 != 0 {
        return Err(SettingsError::WritableByOthers { path: path.to_owned(), mode: mode & 0o7777 });
    }
    if uid != 0 && uid != euid {
        return Err(SettingsError::WrongOwner { path: path.to_owned(), uid });
    }
    Ok(())
}

/// As [`check_owner_and_mode`], for a **secret** (a password file, a key): no permission bit at all for the group or
/// for others, since reading is as bad as writing.
pub fn check_secret_owner_and_mode(path: &str, uid: u32, mode: u32, euid: u32) -> Result<(), SettingsError> {
    if mode & 0o077 != 0 {
        return Err(SettingsError::ReadableByOthers { path: path.to_owned(), mode: mode & 0o7777 });
    }
    if uid != 0 && uid != euid {
        return Err(SettingsError::WrongOwner { path: path.to_owned(), uid });
    }
    Ok(())
}

fn effective_uid() -> u32 {
    // SAFETY: `geteuid` has no arguments and cannot fail.
    unsafe { libc::geteuid() }
}

/// Open `path`, check the open file (a regular file, owned by root or the running user, no group or other write
/// bit) and read at most `max_bytes` of it; more is [`SettingsError::TooLarge`]. A file that does not exist is
/// [`SettingsError::NotFound`]. The content is read only after the checks, and is not looked at here.
pub fn read_checked(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SettingsError> {
    read_with(path, max_bytes, check_owner_and_mode)
}

type Rule = fn(&str, u32, u32, u32) -> Result<(), SettingsError>;

fn read_with(path: &Path, max_bytes: u64, rule: Rule) -> Result<Vec<u8>, SettingsError> {
    let shown = path.display().to_string();
    let io = |source| SettingsError::Io { path: shown.clone(), source };
    let file = File::open(path).map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound { SettingsError::NotFound(shown.clone()) } else { io(e) }
    })?;
    let meta = file.metadata().map_err(io)?;
    if !meta.is_file() {
        return Err(SettingsError::NotARegularFile(shown));
    }
    rule(&shown, meta.uid(), meta.permissions().mode(), effective_uid())?;
    let mut bytes = Vec::new();
    file.take(max_bytes + 1).read_to_end(&mut bytes).map_err(io)?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > max_bytes {
        return Err(SettingsError::TooLarge(shown));
    }
    Ok(bytes)
}

/// The checks of [`read_secret_checked`] on a file that is **already open** (standard input redirected from a file, a
/// descriptor passed in): a regular file, no permission bit for group or others, owned by root or the running user, or by the running user alone
/// if `only_running_user`.
///
/// `label` names the file in the refusal; the remedy names it as well, so it should be a path when there is one.
/// Not a regular file (a pipe, a terminal) is [`SettingsError::NotARegularFile`]: the caller decides whether that is
/// fine, since nothing about a pipe can be checked.
pub fn check_open_secret(file: &File, label: &str, only_running_user: bool) -> Result<(), SettingsError> {
    let meta = file.metadata().map_err(|source| SettingsError::Io { path: label.to_owned(), source })?;
    if !meta.is_file() {
        return Err(SettingsError::NotARegularFile(label.to_owned()));
    }
    let euid = effective_uid();
    check_secret_owner_and_mode(label, meta.uid(), meta.permissions().mode(), euid)?;
    if only_running_user && meta.uid() != euid {
        return Err(SettingsError::WrongOwner { path: label.to_owned(), uid: meta.uid() });
    }
    Ok(())
}

/// Open `path` as a secret: [`check_secret_owner_and_mode`] on the open file (a regular file, owned by root or the
/// running user, no permission bit for group or others), then at most `max_bytes` of it. The remedy in the refusal
/// names `path` as given. The content is never in an error. A file that does not exist is
/// [`SettingsError::NotFound`].
///
/// The bytes come back in a plain `Vec`: a caller that must not leave a secret in freed memory wipes it itself.
pub fn read_secret_checked(path: &Path, max_bytes: u64) -> Result<Vec<u8>, SettingsError> {
    read_with(path, max_bytes, check_secret_owner_and_mode)
}

/// As [`read_secret_checked`], but a file that does not exist is `Ok(None)`; every other problem is an error.
pub fn read_secret_optional(path: &Path, max_bytes: u64) -> Result<Option<Vec<u8>>, SettingsError> {
    match read_secret_checked(path, max_bytes) {
        Ok(v) => Ok(Some(v)),
        Err(SettingsError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The text of a settings file: no byte order mark, UTF-8.
#[cfg(feature = "toml")]
fn text_of(bytes: &[u8]) -> Result<&str, SettingsError> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Err(SettingsError::ByteOrderMark);
    }
    std::str::from_utf8(bytes).map_err(|_| SettingsError::NotUtf8)
}

/// `line L column C` of byte offset `at` in `text` (1-based, columns in characters).
#[cfg(feature = "toml")]
fn position(text: &str, at: usize) -> (usize, usize) {
    let at = at.min(text.len());
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let column = before.rsplit('\n').next().map_or(0, |l| l.chars().count()) + 1;
    (line, column)
}

// --- TOML ------------------------------------------------------------------------------------

/// Read the TOML settings file at `path` into `T`: the same checks on the file as for JSON, then `toml` 0.9 with the
/// caller's type (which refuses unknown keys with `#[serde(deny_unknown_fields)]`; `toml` itself refuses a key given
/// twice and text after the document).
#[cfg(feature = "toml")]
pub fn read_toml_limited<T: serde::de::DeserializeOwned>(path: &Path, max_bytes: u64) -> Result<T, SettingsError> {
    parse_toml(&read_checked(path, max_bytes)?)
}

/// [`read_toml_limited`] with [`DEFAULT_MAX_BYTES`].
#[cfg(feature = "toml")]
pub fn read_toml<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, SettingsError> {
    read_toml_limited(path, DEFAULT_MAX_BYTES)
}

/// As [`read_toml`], but a file that does not exist is `Ok(None)`; every other problem is an error.
#[cfg(feature = "toml")]
pub fn read_toml_optional<T: serde::de::DeserializeOwned>(path: &Path) -> Result<Option<T>, SettingsError> {
    match read_toml(path) {
        Ok(v) => Ok(Some(v)),
        Err(SettingsError::NotFound(_)) => Ok(None),
        Err(e) => Err(e),
    }
}

/// The same reading of a TOML document that is already in memory.
#[cfg(feature = "toml")]
pub fn parse_toml<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, SettingsError> {
    let text = text_of(bytes)?;
    toml::from_str(text).map_err(|e| SettingsError::Invalid(describe_toml(&e, text)))
}

/// What is wrong with a TOML document, without any value from it. `toml`'s own `Display` shows the offending line of
/// the file, so it is never used; its message is kept only where it names keys and not values.
#[cfg(feature = "toml")]
fn describe_toml(e: &toml::de::Error, text: &str) -> String {
    let (line, column) = e.span().map_or((0, 0), |span| position(text, span.start));
    let at = if line == 0 { String::new() } else { format!(" at line {line} column {column}") };
    let message = e.message();
    let names_only = ["unknown field `", "missing field `", "duplicate key `", "duplicate field `", "duplicate key"]
        .iter()
        .any(|p| message.starts_with(p));
    if names_only {
        // The name of a key is the file's own text: escaped and bounded, like everything else from outside.
        let first = crate::text::escape_clipped(message.lines().next().unwrap_or(""), 256).text;
        format!("{first}{at}")
    } else {
        format!("a value of the wrong kind or out of range, or syntax that is wrong{at}")
    }
}

// --- Keys ------------------------------------------------------------------------------------

/// Why [`keys`] cannot list a type's keys.
#[cfg(any(feature = "toml", feature = "json"))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotAStruct {
    /// The type, as [`std::any::type_name`] names it.
    pub type_name: &'static str,
}

#[cfg(any(feature = "toml", feature = "json"))]
impl fmt::Display for NotAStruct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} does not deserialize as a struct with named fields (a `#[serde(flatten)]` field reads it through a map), so its keys cannot be listed",
            self.type_name
        )
    }
}

#[cfg(any(feature = "toml", feature = "json"))]
impl std::error::Error for NotAStruct {}

/// The keys a settings type accepts at its top level, in the order it declares them: the names serde's derive hands to
/// `deserialize_struct`, the list its unknown-field error is made from and that its field matcher accepts. A rename is
/// applied; an alias is one more name of its field, listed with it; a field skipped in deserializing is not there. The
/// keys of a nested struct are its own type's. Nothing is read: the type is asked and stopped at its first step.
///
/// Whether an unknown key is refused is the type's own `#[serde(deny_unknown_fields)]`, which this cannot see.
///
/// # Errors
/// [`NotAStruct`] for a type that does not deserialize as a struct with named fields: one with a flattened field (serde
/// reads it as a map, whose keys cannot be known), an enum, a map, a newtype or tuple struct, a scalar.
#[cfg(any(feature = "toml", feature = "json"))]
pub fn keys<T: serde::de::DeserializeOwned>() -> Result<&'static [&'static str], NotAStruct> {
    let mut found = None;
    // The capture always stops with an error; only what it saw counts.
    let _ = T::deserialize(capture::Fields(&mut found));
    found.ok_or(NotAStruct { type_name: std::any::type_name::<T>() })
}

#[cfg(any(feature = "toml", feature = "json"))]
mod capture {
    use serde::de::Visitor;
    use std::fmt;

    /// A deserializer that keeps the field names handed to `deserialize_struct` and fails every request.
    pub(super) struct Fields<'a>(pub(super) &'a mut Option<&'static [&'static str]>);

    #[derive(Debug)]
    pub(super) struct Stop;

    impl fmt::Display for Stop {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("stopped")
        }
    }

    impl std::error::Error for Stop {}

    impl serde::de::Error for Stop {
        fn custom<T: fmt::Display>(_: T) -> Self {
            Stop
        }
    }

    impl<'de> serde::Deserializer<'de> for Fields<'_> {
        type Error = Stop;

        fn deserialize_any<V: Visitor<'de>>(self, _: V) -> Result<V::Value, Stop> {
            Err(Stop)
        }

        fn deserialize_struct<V: Visitor<'de>>(
            self,
            _: &'static str,
            fields: &'static [&'static str],
            _: V,
        ) -> Result<V::Value, Stop> {
            *self.0 = Some(fields);
            Err(Stop)
        }

        serde::forward_to_deserialize_any! {
            bool i8 i16 i32 i64 i128 u8 u16 u32 u64 u128 f32 f64 char str string bytes byte_buf option unit
            unit_struct newtype_struct seq tuple tuple_struct map enum identifier ignored_any
        }
    }
}

#[cfg(all(test, feature = "toml"))]
mod toml_tests {
    use super::*;
    use serde::Deserialize;
    use std::io::Write;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Strict {
        listen: String,
        #[serde(default)]
        limit: u32,
        #[serde(default)]
        inner: Option<Inner>,
    }

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(deny_unknown_fields)]
    struct Inner {
        a: u8,
    }

    fn write(dir: &Path, name: &str, text: &[u8], mode: u32) -> std::path::PathBuf {
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        File::create(&path).unwrap().write_all(text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn what_toml_does_with_the_cases_that_matter() {
        // Found, not assumed: each of these is refused by `toml` 0.9 itself or by the caller's type.
        for (label, text) in [
            ("a key twice", "listen = \"x\"\nlisten = \"y\"\n"),
            ("a key twice, once dotted", "inner.a = 1\n[inner]\na = 2\n"),
            ("a table twice", "listen = \"x\"\n[inner]\na = 1\n[inner]\na = 2\n"),
            ("trailing garbage", "listen = \"x\"\nthis is not toml\n"),
            ("trailing garbage on the line", "listen = \"x\" oops\n"),
            ("a second document", "listen = \"x\"\n---\nlisten = \"y\"\n"),
            ("an unknown key", "listen = \"x\"\nextra = 1\n"),
            ("an unknown key in a table", "listen = \"x\"\n[inner]\na = 1\nb = 2\n"),
            ("a missing key", "limit = 1\n"),
            ("a wrong type", "listen = 5\n"),
            ("out of range", "listen = \"x\"\nlimit = -1\n"),
            ("an unterminated string", "listen = \"x\n"),
        ] {
            let r = parse_toml::<Strict>(text.as_bytes());
            assert!(matches!(r, Err(SettingsError::Invalid(_))), "{label}: {r:?}");
        }
        // And what it accepts.
        assert_eq!(
            parse_toml::<Strict>(b"listen = \"x\"\nlimit = 5\n[inner]\na = 1\n").unwrap(),
            Strict { listen: "x".into(), limit: 5, inner: Some(Inner { a: 1 }) }
        );
        assert_eq!(parse_toml::<Strict>(b"# a comment\nlisten = 'single'  # another\n").unwrap().listen, "single");
        assert!(parse_toml::<Strict>(b"listen = \"x\"").is_ok(), "no final newline");
    }

    #[test]
    fn a_good_file_is_read_and_the_file_checks_are_the_same_as_for_json() {
        let dir = tempfile::tempdir().unwrap();
        for mode in [0o600, 0o644, 0o640, 0o400] {
            let p = write(dir.path(), "s.toml", b"listen = \"127.0.0.1:1\"\nlimit = 5\n", mode);
            assert_eq!(read_toml::<Strict>(&p).unwrap().limit, 5, "{mode:o}");
        }
        for mode in [0o660, 0o620, 0o666, 0o602, 0o664, 0o646] {
            let p = write(dir.path(), "w.toml", b"listen = \"x\"\n", mode);
            match read_toml::<Strict>(&p) {
                Err(SettingsError::WritableByOthers { mode: m, .. }) => assert_eq!(m, mode),
                other => panic!("{mode:o}: {other:?}"),
            }
        }
        // The check comes before the content is looked at.
        let junk = write(dir.path(), "junk.toml", b"not toml at all", 0o666);
        assert!(matches!(read_toml::<Strict>(&junk), Err(SettingsError::WritableByOthers { .. })));
        assert!(matches!(read_toml::<Strict>(dir.path()), Err(SettingsError::NotARegularFile(_))));
        assert!(matches!(read_toml::<Strict>(Path::new("/dev/null")), Err(SettingsError::NotARegularFile(_))));
        // A root-owned file of the system passes the owner check and fails on content.
        assert!(matches!(read_toml::<Strict>(Path::new("/etc/hosts")), Err(SettingsError::Invalid(_))));
        // The remedy is in the text.
        let text =
            read_toml::<Strict>(&write(dir.path(), "m.toml", b"listen = \"x\"\n", 0o664)).unwrap_err().to_string();
        assert!(
            text.contains("run `chmod 600 ") && text.contains("must not be writable by its group or by others"),
            "{text}"
        );
    }

    #[test]
    fn absence_is_told_apart_and_only_absence() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join("nothing.toml");
        assert!(matches!(read_toml::<Strict>(&missing), Err(SettingsError::NotFound(_))));
        assert!(matches!(read_toml_optional::<Strict>(&missing), Ok(None)));
        let good = write(dir.path(), "good.toml", b"listen = \"x\"\n", 0o600);
        assert_eq!(read_toml_optional::<Strict>(&good).unwrap().unwrap().listen, "x");
        let bad = write(dir.path(), "bad.toml", b"listen = 5\n", 0o600);
        assert!(matches!(read_toml_optional::<Strict>(&bad), Err(SettingsError::Invalid(_))));
        let open = write(dir.path(), "open.toml", b"listen = \"x\"\n", 0o666);
        assert!(matches!(read_toml_optional::<Strict>(&open), Err(SettingsError::WritableByOthers { .. })));
    }

    #[test]
    fn the_size_limit_bom_and_encoding() {
        let dir = tempfile::tempdir().unwrap();
        let body = format!("listen = \"{}\"\n", "a".repeat(100));
        let p = write(dir.path(), "big.toml", body.as_bytes(), 0o600);
        assert!(read_toml_limited::<Strict>(&p, body.len() as u64).is_ok());
        assert!(matches!(read_toml_limited::<Strict>(&p, body.len() as u64 - 1), Err(SettingsError::TooLarge(_))));
        assert!(matches!(
            parse_toml::<Strict>(&[&[0xEF, 0xBB, 0xBF][..], b"listen = \"x\"\n"].concat()),
            Err(SettingsError::ByteOrderMark)
        ));
        assert!(matches!(parse_toml::<Strict>(&[0xff, 0xfe]), Err(SettingsError::NotUtf8)));
    }

    #[test]
    fn errors_keep_the_names_of_keys_and_never_a_value() {
        let secret = "hunter2-secret";
        let cases = [
            format!("listen = \"x\"\nlimit = \"{secret}\"\n"),
            format!("listen = \"x\"\nextra_key = \"{secret}\"\n"),
            format!("listen = \"x\"\nlisten = \"{secret}\"\n"),
            format!("listen = \"x\"\n[inner]\na = \"{secret}\"\n"),
            format!("listen = \"{secret}\nlimit = 1\n"),
            format!("listen = \"x\" {secret}\n"),
            format!("{secret}\n"),
            format!("[inner]\nb = \"{secret}\"\n"),
        ];
        for text in &cases {
            let shown = parse_toml::<Strict>(text.as_bytes()).unwrap_err().to_string();
            assert!(!shown.contains("hunter2"), "{text:?} -> {shown}");
            assert!(!shown.contains('\n'), "one line: {shown}");
        }
        // The names are kept, with where.
        let unknown = parse_toml::<Strict>(format!("listen = \"x\"\nextra_key = \"{secret}\"\n").as_bytes())
            .unwrap_err()
            .to_string();
        assert!(unknown.contains("extra_key") && unknown.contains("line 2"), "{unknown}");
        let missing = parse_toml::<Strict>(b"limit = 1\n").unwrap_err().to_string();
        assert!(missing.contains("listen"), "{missing}");
        let twice = parse_toml::<Strict>(format!("listen = \"x\"\nlisten = \"{secret}\"\n").as_bytes())
            .unwrap_err()
            .to_string();
        assert!(twice.contains("line 2"), "{twice}");
        let wrong =
            parse_toml::<Strict>(format!("listen = \"x\"\nlimit = \"{secret}\"\n").as_bytes()).unwrap_err().to_string();
        assert!(wrong.contains("line 2") && wrong.contains("wrong kind"), "{wrong}");
        // From a file, too: the error is the same and the path is the caller's own.
        let dir = tempfile::tempdir().unwrap();
        let p = write(dir.path(), "s.toml", format!("listen = \"x\"\nlimit = \"{secret}\"\n").as_bytes(), 0o600);
        assert!(!read_toml::<Strict>(&p).unwrap_err().to_string().contains("hunter2"));
    }
}

#[cfg(test)]
mod core_tests {
    use super::*;
    use std::io::Write;

    fn write(dir: &Path, name: &str, text: &[u8], mode: u32) -> std::path::PathBuf {
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        File::create(&path).unwrap().write_all(text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    // The tests of the checks, on bytes: no parsing. Each of the programs' readers sits on `read_checked`.

    #[test]
    fn a_good_file_is_read_as_bytes() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        for mode in [0o600, 0o644, 0o640, 0o400, 0o444] {
            let p = write(&dir, "s", b"content", mode);
            assert_eq!(read_checked(&p, DEFAULT_MAX_BYTES).unwrap(), b"content", "{mode:o}");
        }
        assert_eq!(read_checked(&write(&dir, "empty", b"", 0o600), 10).unwrap(), b"");
    }

    #[test]
    fn a_file_others_can_write_is_refused_before_it_is_read() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        for mode in [0o660, 0o620, 0o666, 0o602, 0o662, 0o777, 0o664, 0o646] {
            let p = write(&dir, "w", b"content", mode);
            match read_checked(&p, 100) {
                Err(SettingsError::WritableByOthers { mode: m, .. }) => assert_eq!(m, mode, "{mode:o}"),
                other => panic!("{mode:o}: {other:?}"),
            }
        }
    }

    #[test]
    fn the_owner_rule() {
        assert!(check_owner_and_mode("f", 0, 0o644, 1000).is_ok());
        assert!(check_owner_and_mode("f", 1000, 0o600, 1000).is_ok());
        assert!(check_owner_and_mode("f", 0, 0o600, 0).is_ok());
        assert!(matches!(
            check_owner_and_mode("f", 1001, 0o600, 1000),
            Err(SettingsError::WrongOwner { uid: 1001, .. })
        ));
        assert!(matches!(check_owner_and_mode("f", 1000, 0o600, 0), Err(SettingsError::WrongOwner { uid: 1000, .. })));
        assert!(matches!(check_owner_and_mode("f", 1001, 0o666, 1000), Err(SettingsError::WritableByOthers { .. })));
        assert!(check_owner_and_mode("f", 0, 0o4755, 1000).is_ok());
        assert!(check_owner_and_mode("f", 0, 0o1644, 1000).is_ok());
    }

    #[test]
    fn what_is_not_a_regular_file_or_not_there_is_refused_and_absence_is_told_apart() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        assert!(matches!(read_checked(&dir, 10), Err(SettingsError::NotARegularFile(_))));
        assert!(matches!(read_checked(Path::new("/dev/null"), 10), Err(SettingsError::NotARegularFile(_))));
        assert!(
            matches!(read_checked(&dir.join("nothing"), 10), Err(SettingsError::NotFound(p)) if p.ends_with("nothing"))
        );
        assert!(matches!(read_checked(&dir.join("no-dir").join("x"), 10), Err(SettingsError::NotFound(_))));
        // A root-owned system file passes the owner check.
        assert!(read_checked(Path::new("/etc/hosts"), DEFAULT_MAX_BYTES).is_ok());
    }

    #[test]
    fn the_size_limit_is_counted_over_what_is_read() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let body = vec![b'a'; 100];
        let p = write(&dir, "big", &body, 0o600);
        assert_eq!(read_checked(&p, 100).unwrap().len(), 100);
        assert!(matches!(read_checked(&p, 99), Err(SettingsError::TooLarge(_))));
        assert!(matches!(
            read_checked(&write(&dir, "junk", &[b' '; 3000], 0o600), 1000),
            Err(SettingsError::TooLarge(_))
        ));
    }

    #[test]
    fn the_refusals_say_what_to_do() {
        let guard = tempfile::tempdir().unwrap();
        let dir = guard.path().to_path_buf();
        let p = write(&dir, "s", b"hunter2-secret", 0o664);
        let text = read_checked(&p, 100).unwrap_err().to_string();
        let path = p.display().to_string();
        assert!(text.contains("can be written by someone other than its owner"), "{text}");
        assert!(text.contains("must not be writable by its group or by others"), "{text}");
        assert!(text.contains(&format!("run `chmod 600 {path}`")), "{text}");
        assert!(text.contains("0664") && !text.contains("hunter2"), "{text}");
        let text = check_owner_and_mode("/etc/prog/s", 1001, 0o600, 1000).unwrap_err().to_string();
        assert!(
            text.contains("is owned by user 1001, who is neither root nor the user running this program"),
            "{text}"
        );
        assert!(
            text.contains("must be owned by root or by the user that runs the program")
                && text.contains("chown <that user> /etc/prog/s"),
            "{text}"
        );
        let text = check_owner_and_mode("/tmp/it's here/s", 0, 0o666, 1000).unwrap_err().to_string();
        assert!(text.contains(r#"chmod 600 '/tmp/it'\''s here/s'"#), "{text}");
        assert_eq!(shell_quote("/etc/a-b_c.d/s"), "/etc/a-b_c.d/s");
        assert_eq!(shell_quote(""), "''");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("$(x)"), "'$(x)'");
    }

    #[test]
    fn errors_are_errors_with_a_source_where_there_is_one() {
        let e: Box<dyn std::error::Error> = Box::new(SettingsError::TooLarge("f".into()));
        assert_eq!(e.to_string(), "f is larger than the limit");
        let io = SettingsError::Io { path: "f".into(), source: std::io::Error::other("boom") };
        assert!(std::error::Error::source(&io).is_some());
        assert!(std::error::Error::source(&SettingsError::NotFound("f".into())).is_none());
    }
}

#[cfg(test)]
mod secret_tests {
    use super::*;
    use std::io::Write;

    fn write(dir: &Path, name: &str, text: &[u8], mode: u32) -> std::path::PathBuf {
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        File::create(&path).unwrap().write_all(text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        path
    }

    #[test]
    fn a_secret_with_no_permission_for_group_or_others_is_read() {
        let guard = tempfile::tempdir().unwrap();
        for mode in [0o600, 0o400, 0o700, 0o500] {
            let p = write(guard.path(), "pw", b"hunter2", mode);
            assert_eq!(read_secret_checked(&p, 100).unwrap(), b"hunter2");
        }
        let p = write(guard.path(), "pw", b"hunter2", 0o400);
        assert_eq!(read_secret_checked(&p, 100).unwrap(), b"hunter2");
        assert_eq!(read_secret_optional(&p, 100).unwrap().unwrap(), b"hunter2");
    }

    #[test]
    fn any_bit_for_group_or_others_refuses_and_the_message_gives_the_remedy_without_the_content() {
        let guard = tempfile::tempdir().unwrap();
        for mode in [0o640, 0o604, 0o644, 0o660, 0o606, 0o602, 0o610, 0o601, 0o666, 0o744, 0o750] {
            let p = write(guard.path(), "it's pw", b"hunter2", mode);
            let text = match read_secret_checked(&p, 100) {
                Err(e @ SettingsError::ReadableByOthers { mode: m, .. }) => {
                    assert_eq!(m, mode);
                    e.to_string()
                }
                other => panic!("{mode:o}: {other:?}"),
            };
            let path = p.display().to_string();
            assert!(text.contains(&format!("run `chmod 600 {}`", shell_quote(&path))), "{text}");
            assert!(text.contains(&format!("{mode:04o}")) && !text.contains("hunter2"), "{text}");
            assert!(read_secret_optional(&p, 100).is_err());
        }
    }

    #[test]
    fn the_owner_not_a_regular_file_missing_and_too_large() {
        assert!(check_secret_owner_and_mode("f", 0, 0o600, 1000).is_ok());
        assert!(check_secret_owner_and_mode("f", 1000, 0o600, 1000).is_ok());
        let e = check_secret_owner_and_mode("/etc/x", 1001, 0o600, 1000).unwrap_err().to_string();
        assert!(e.contains("chown <that user> /etc/x"), "{e}");
        // The mode is judged first: a file both wrong in owner and readable is told to be made private.
        assert!(matches!(
            check_secret_owner_and_mode("f", 1001, 0o644, 1000),
            Err(SettingsError::ReadableByOthers { .. })
        ));
        let guard = tempfile::tempdir().unwrap();
        assert!(matches!(read_secret_checked(guard.path(), 10), Err(SettingsError::NotARegularFile(_))));
        let missing = guard.path().join("nothing");
        assert!(matches!(read_secret_checked(&missing, 10), Err(SettingsError::NotFound(_))));
        assert!(read_secret_optional(&missing, 10).unwrap().is_none());
        let p = write(guard.path(), "big", &[b'a'; 11], 0o600);
        let e = read_secret_checked(&p, 10).unwrap_err();
        assert!(matches!(e, SettingsError::TooLarge(_)));
        assert!(!e.to_string().contains("aaaa"));
    }

    #[test]
    fn an_open_file_is_checked_through_its_descriptor() {
        let guard = tempfile::tempdir().unwrap();
        let p = write(guard.path(), "bundle", b"x", 0o600);
        let f = File::open(&p).unwrap();
        assert!(check_open_secret(&f, "standard input", true).is_ok());
        // The mode changes after it was opened: what is judged is the open file now, not a path.
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert!(matches!(
            check_open_secret(&f, "standard input", true),
            Err(SettingsError::ReadableByOthers { mode: 0o644, .. })
        ));
        assert!(matches!(
            check_open_secret(&File::open(guard.path()).unwrap(), "dir", true),
            Err(SettingsError::NotARegularFile(_))
        ));
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o600)).unwrap();
        assert!(check_open_secret(&f, "standard input", false).is_ok());
    }

    #[test]
    fn an_error_with_text_from_outside_never_shows_it_raw() {
        let dirty = "a\u{85}b\u{9b}c\u{202e}d\u{1b}e";
        for e in [
            SettingsError::NotFound(dirty.into()),
            SettingsError::Io { path: dirty.into(), source: std::io::Error::other("x") },
            SettingsError::NotARegularFile(dirty.into()),
            SettingsError::WritableByOthers { path: dirty.into(), mode: 0o666 },
            SettingsError::ReadableByOthers { path: dirty.into(), mode: 0o644 },
            SettingsError::WrongOwner { path: dirty.into(), uid: 7 },
            SettingsError::TooLarge(dirty.into()),
            SettingsError::NotAnObject(dirty.into()),
            SettingsError::Invalid(dirty.into()),
        ] {
            assert!(crate::text::check(&e.to_string()).is_ok(), "{e}");
            assert!(crate::text::check(&format!("{e:?}")).is_ok(), "{e:?}");
        }
    }
}
