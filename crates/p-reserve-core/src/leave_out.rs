//! What a backup of a Mac's home leaves out.
//!
//! Two lists, applied together (`crates/p-reserve/SPEC.md`, "A Mac without a settings file"):
//!
//! - **Always**: preserve's own state directory and pledge's, which hold the repository password and the VPN key. No
//!   file takes them back in, and none of them is ever stored.
//! - **The excludes**: the person's own file [`FILE_NAME`] in the root of the source, where there is one, **instead of**
//!   [`DEFAULT`], never beside it. A file that cannot be used is [`Refused`] and the backup stores nothing: falling back to
//!   the default list would send off the Mac what the person left out on purpose.
//!
//! A pattern means what restic's `--exclude` makes of it: `*` and `?` within a name, `**` across directories; a pattern
//! that does not start with `/` matches at any depth below the source's root, one that starts with `/` names a path from
//! that root. No `~`, no `$` and no environment is expanded, and no pattern takes something back in (a line that starts
//! with `!` is refused).

use std::fmt;
use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

/// The person's own list, in the root of the source.
pub const FILE_NAME: &str = ".backup_excludes";

/// The most bytes of that file.
pub const MAX_BYTES: u64 = 64 * 1024;

/// The list that is taken where the person has none: Atticus' `backup_excludes_macos.default`.
pub const DEFAULT: &[&str] = &[
    ".Trash",
    "Library/Caches",
    "Library/Logs",
    "Library/Containers/*/Data/Library/Caches",
    "Library/Developer/Xcode/DerivedData",
    "Library/Developer/CoreSimulator",
    "Library/CloudStorage",
    "Library/Mobile Documents",
    "Library/Group Containers",
    "Library/Application Support/FileProvider",
    "Library/Application Support/LogiOptionsPlus/sentry_db_*",
    "Library/HTTPStorages",
    "Library/Biome",
    "Library/Suggestions",
    "Library/PersonalizationPortrait",
    "Library/Trial",
    "Library/Finance",
    "Library/Stickers",
    "Library/StatusKit",
    "Library/HomeKit",
    "Library/LanguageModeling",
    "Downloads",
    ".cache",
    ".npm",
    ".cargo/registry",
    ".rustup/toolchains",
    "node_modules",
    ".venv",
    "target",
    ".build",
    "__pycache__",
    "*.vdi",
    "*.vmdk",
    "*.iso",
    "*.dmg",
    "*.sparseimage",
];

/// Why the person's file cannot be used. The words are fixed: nothing of the file is in them but a line's number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refused {
    /// The file as a whole: why.
    File(&'static str),
    /// The line (counted from 1) that is refused, and why.
    Line(usize, &'static str),
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Refused::File(why) => write!(f, "{FILE_NAME} cannot be used: {why}"),
            Refused::Line(line, why) => write!(f, "{FILE_NAME} cannot be used: line {line} {why}"),
        }
    }
}

impl std::error::Error for Refused {}

impl Refused {
    /// The reason as a word that is fixed, for a front end that words it itself; the number of a line is in
    /// [`Refused::line`].
    pub fn code(&self) -> &'static str {
        match self {
            Refused::File(why) | Refused::Line(_, why) => {
                const CODES: [(&str, &str); 11] = [
                    ("it is a link", "link"),
                    ("it cannot be read", "unreadable"),
                    ("it is not a regular file", "not-a-file"),
                    ("it is owned by another account", "other-owner"),
                    ("group or others can write it", "writable"),
                    ("it is larger than 64 KiB", "too-large"),
                    ("it is not UTF-8", "not-utf8"),
                    ("holds a control character", "control-character"),
                    ("ends in a backslash", "trailing-backslash"),
                    ("has a `[` that is never closed", "open-class"),
                    ("has a `{` that is never closed", "open-group"),
                ];
                if why.starts_with("starts with `!`") {
                    return "takes-back";
                }
                if why.starts_with("has `**` inside a name") {
                    return "double-star";
                }
                CODES.iter().find(|(text, _)| text == why).map_or("refused", |(_, code)| code)
            }
        }
    }

    /// The line (counted from 1) that is refused, where it is one.
    pub fn line(&self) -> Option<usize> {
        match self {
            Refused::File(_) => None,
            Refused::Line(number, _) => Some(*number),
        }
    }
}

/// The patterns of the text of the person's file: one per line; an empty line and a line that starts with `#` are
/// skipped, white space at both ends of a line is not part of the pattern.
pub fn parse(text: &str) -> Result<Vec<String>, Refused> {
    let mut patterns = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let number = index + 1;
        if line.starts_with('!') {
            return Err(Refused::Line(number, "starts with `!`: no pattern takes something back in"));
        }
        if line.chars().any(char::is_control) {
            return Err(Refused::Line(number, "holds a control character"));
        }
        if let Some(why) = unreadable(line) {
            return Err(Refused::Line(number, why));
        }
        patterns.push(line.to_owned());
    }
    Ok(patterns)
}

/// Why `pattern` is not a glob the engine reads, for the mistakes a person makes; `None` where it looks all right.
fn unreadable(pattern: &str) -> Option<&'static str> {
    let (mut class, mut group, mut escaped) = (false, 0_u32, false);
    for c in pattern.chars() {
        match (escaped, c) {
            (true, _) => escaped = false,
            (false, '\\') => escaped = true,
            (false, '[') if !class => class = true,
            (false, ']') if class => class = false,
            (false, '{') if !class => group += 1,
            (false, '}') if !class && group > 0 => group -= 1,
            _ => {}
        }
    }
    if escaped {
        return Some("ends in a backslash");
    }
    if class {
        return Some("has a `[` that is never closed");
    }
    if group > 0 {
        return Some("has a `{` that is never closed");
    }
    // `**` is a whole name: `a**b` is no pattern
    pattern
        .split('/')
        .any(|name| name.contains("**") && name != "**")
        .then_some("has `**` inside a name: it stands for whole directory names")
}

/// The text of the person's file at `path`, checked as the settings files are: a regular file (not a link), owned by
/// the running user, no group or other write bit, at most [`MAX_BYTES`], UTF-8. `Ok(None)` where there is none. The
/// lines are not looked at.
pub fn read_text(path: &Path) -> Result<Option<String>, Refused> {
    read_text_owned_by(path, false)
}

/// [`read_text`] where the file may be owned by root as well as by the running user (`root_too`): a host's file in the
/// root of a source, which root's backup trusts as it trusts the configuration.
fn read_text_owned_by(path: &Path, root_too: bool) -> Result<Option<String>, Refused> {
    let mut options = std::fs::OpenOptions::new();
    // a link is not followed, and a pipe in its place does not block
    options.read(true).custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    let file = match options.open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) if e.raw_os_error() == Some(libc::ELOOP) => return Err(Refused::File("it is a link")),
        Err(_) => return Err(Refused::File("it cannot be read")),
    };
    let meta = file.metadata().map_err(|_| Refused::File("it cannot be read"))?;
    if !meta.is_file() {
        return Err(Refused::File("it is not a regular file"));
    }
    // SAFETY: `geteuid` has no arguments and cannot fail.
    if meta.uid() != unsafe { libc::geteuid() } && !(root_too && meta.uid() == 0) {
        return Err(Refused::File("it is owned by another account"));
    }
    if meta.mode() & 0o022 != 0 {
        return Err(Refused::File("group or others can write it"));
    }
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| Refused::File("it cannot be read"))?;
    if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_BYTES {
        return Err(Refused::File("it is larger than 64 KiB"));
    }
    String::from_utf8(bytes).map(Some).map_err(|_| Refused::File("it is not UTF-8"))
}

/// The person's file at `path` as its patterns ([`read_text`], then [`parse`]). `Ok(None)` where there is none.
pub fn read(path: &Path) -> Result<Option<Vec<String>>, Refused> {
    read_text(path)?.map(|text| parse(&text)).transpose()
}

/// What a backup of the source at `root` leaves out on a host: the patterns of [`FILE_NAME`] in `root` itself, read
/// anew at each backup, and nothing else (no default list, no always list). No file leaves out nothing. The file is
/// checked as a Mac's is, except that root may own it as well as the running user; one that cannot be used is
/// [`Refused`], and nothing is stored.
pub fn host_list(root: &Path) -> Result<Vec<String>, Refused> {
    match read_text_owned_by(&root.join(FILE_NAME), true)? {
        Some(text) => parse(&text),
        None => Ok(Vec::new()),
    }
}

/// What a walk of a tree asks of the patterns of [`globs`]: whether a path of it is left out, as the engine decides it.
pub struct Matcher(ignore::overrides::Override);

impl Matcher {
    /// The matcher of `patterns` for `tree`; `Err` names the number of a pattern that cannot be read.
    pub fn new(tree: &Path, patterns: &[String]) -> Result<Matcher, usize> {
        let mut builder = ignore::overrides::OverrideBuilder::new("");
        for glob in globs(tree, patterns)? {
            builder.add(&glob).map_err(|_| 0_usize)?;
        }
        builder.build().map(Matcher).map_err(|_| 0_usize)
    }

    /// Whether `path` (absolute, below the tree) is left out. A walk does not enter a directory that is, so a file
    /// below one is never asked.
    pub fn leaves_out(&self, path: &Path, is_dir: bool) -> bool {
        self.0.matched(path, is_dir).is_ignore()
    }
}

/// The file's text for `lines` as the person's editor would hold them: one per line, a newline after each. A line that
/// holds a newline is two, so the one that does is [`Refused::Line`] with its number (from 1), as is any line [`parse`]
/// would refuse, and a text over [`MAX_BYTES`] is refused as a file: what is set is what a backup would read.
pub fn text_of(lines: &[String]) -> Result<String, Refused> {
    if let Some(index) = lines.iter().position(|line| line.contains(['\n', '\r'])) {
        return Err(Refused::Line(index + 1, "holds a control character"));
    }
    let mut text = String::new();
    for line in lines {
        text.push_str(line);
        text.push('\n');
    }
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_BYTES {
        return Err(Refused::File("it is larger than 64 KiB"));
    }
    parse(&text)?;
    Ok(text)
}

/// The pattern that names `path`, which lies below `root`, from `root`'s root: `/` and the names, with what a glob
/// reads specially escaped. `None` where `path` is not below `root`.
pub fn anchored(root: &Path, path: &Path) -> Option<String> {
    let below = path.strip_prefix(root).ok().filter(|below| !below.as_os_str().is_empty())?;
    let mut pattern = String::new();
    for name in below.components() {
        pattern.push('/');
        pattern.push_str(&escape(name.as_os_str().to_str()?));
    }
    Some(pattern)
}

/// `text` as a glob that matches exactly it.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '*' | '?' | '[' | ']' | '{' | '}' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// What a backup of the tree at `root` leaves out: the `always` paths that lie below it, and, where the person's own
/// file is named (`own`, a Mac's `~/.backup_excludes`), that file's patterns in place of [`DEFAULT`], never both. The
/// list is the same for every source of a Mac; a pattern that starts with `/` names a path from the root of the source
/// it is matched in. Without `own`, as on a host, nothing is left out but the `always` paths.
pub fn list(root: &Path, always: &[PathBuf], own: Option<&Path>) -> Result<Vec<String>, Refused> {
    let mut patterns: Vec<String> = always.iter().filter_map(|path| anchored(root, path)).collect();
    if let Some(own) = own {
        match read(own)? {
            Some(own) => patterns.extend(own),
            None => patterns.extend(DEFAULT.iter().map(|pattern| (*pattern).to_owned())),
        }
    }
    Ok(patterns)
}

/// `patterns` as the ignore globs of an engine that reads `tree`: each one an exclusion, written against the absolute
/// path the engine walks. `Err` names the pattern's number where one cannot be read.
pub fn globs(tree: &Path, patterns: &[String]) -> Result<Vec<String>, usize> {
    let base = escape(tree.to_str().ok_or(0_usize)?.trim_matches('/'));
    patterns
        .iter()
        .enumerate()
        .map(|(index, pattern)| {
            if pattern.is_empty() || pattern.starts_with('!') || unreadable(pattern).is_some() {
                return Err(index + 1);
            }
            Ok(match pattern.strip_prefix('/') {
                Some(from_root) => format!("!/{base}/{from_root}"),
                None => format!("!/{base}/**/{pattern}"),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn write(dir: &Path, text: &str, mode: u32) {
        let path = dir.join(FILE_NAME);
        std::fs::write(&path, text).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
    }

    fn own_file(home: &tempfile::TempDir) -> PathBuf {
        home.path().join(FILE_NAME)
    }

    fn has(list: &[String], pattern: &str) -> bool {
        list.iter().any(|own| own == pattern)
    }

    #[test]
    fn a_persons_own_excludes_replace_the_default_whole() {
        let home = tempfile::tempdir().unwrap();
        let always = [home.path().join("Library/Application Support/p-reserve")];
        let without = list(home.path(), &always, Some(&own_file(&home))).unwrap();
        assert!(has(&without, "Downloads") && has(&without, "*.iso"), "the default list where there is no file");

        write(home.path(), "# mine\n\n  Secrets  \nnotes/**/old\n", 0o600);
        let own = list(home.path(), &always, Some(&own_file(&home))).unwrap();
        assert!(has(&own, "Secrets") && has(&own, "notes/**/old"));
        assert!(!has(&own, "Downloads") && !has(&own, "node_modules"), "not one line of the default list is left");

        // an empty file leaves out nothing but what is always left out
        write(home.path(), "", 0o600);
        assert_eq!(
            list(home.path(), &always, Some(&own_file(&home))).unwrap(),
            ["/Library/Application Support/p-reserve"]
        );
    }

    #[test]
    fn an_excludes_file_that_cannot_be_used_is_refused_and_never_replaced_by_the_default_list() {
        let home = tempfile::tempdir().unwrap();
        for (text, mode) in
            [("!keep\n", 0o600), ("a\nb\n!c\n", 0o600), ("ok\n", 0o666), ("ok\n", 0o620), ("[a\n", 0o600)]
        {
            write(home.path(), text, mode);
            assert!(list(home.path(), &[], Some(&own_file(&home))).is_err(), "{text:?} {mode:o}");
        }
        write(home.path(), "a\nb\n!c\n", 0o600);
        assert_eq!(
            list(home.path(), &[], Some(&own_file(&home))).unwrap_err(),
            Refused::Line(3, "starts with `!`: no pattern takes something back in")
        );

        // a link, a directory, a file that is too large, and one that is not text
        let path = home.path().join(FILE_NAME);
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("/etc/hostname", &path).unwrap();
        assert_eq!(list(home.path(), &[], Some(&own_file(&home))).unwrap_err(), Refused::File("it is a link"));
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();
        assert_eq!(
            list(home.path(), &[], Some(&own_file(&home))).unwrap_err(),
            Refused::File("it is not a regular file")
        );
        std::fs::remove_dir(&path).unwrap();
        write(home.path(), &"x\n".repeat(40_000), 0o600);
        assert_eq!(
            list(home.path(), &[], Some(&own_file(&home))).unwrap_err(),
            Refused::File("it is larger than 64 KiB")
        );
        std::fs::write(&path, [0xff, 0xfe, b'\n']).unwrap();
        assert_eq!(list(home.path(), &[], Some(&own_file(&home))).unwrap_err(), Refused::File("it is not UTF-8"));
    }

    #[test]
    fn what_is_always_left_out_is_left_out_whatever_the_persons_file_says() {
        let home = tempfile::tempdir().unwrap();
        let state = home.path().join("Library/Application Support/p-reserve");
        let pledge = home.path().join("Library/Application Support/pledge");
        let elsewhere = Path::new("/var/db/pledge");
        for own in ["", "# nothing\n", "Downloads\n"] {
            write(home.path(), own, 0o600);
            let patterns =
                list(home.path(), &[state.clone(), pledge.clone(), elsewhere.to_owned()], Some(&own_file(&home)))
                    .unwrap();
            assert!(has(&patterns, "/Library/Application Support/p-reserve"), "{own:?}");
            assert!(has(&patterns, "/Library/Application Support/pledge"), "{own:?}");
            assert_eq!(
                patterns.iter().filter(|p| p.starts_with("/Library")).count(),
                2,
                "only what lies below the root"
            );
        }
        // every source of a Mac takes the person's list, matched from its own root, and leaves out what is always left out
        write(home.path(), "Documents\n/cache\n", 0o600);
        let other = home.path().join("Work");
        let patterns =
            list(&other, &[other.join("Library/Application Support/p-reserve")], Some(&own_file(&home))).unwrap();
        assert_eq!(patterns, ["/Library/Application Support/p-reserve", "Documents", "/cache"]);
        // and without the person's list, as on a host, nothing but what is always left out
        assert_eq!(list(home.path(), &[state], None).unwrap(), ["/Library/Application Support/p-reserve"]);
    }
}
