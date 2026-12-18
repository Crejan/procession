//! `preserve adopt site [--retire]`: on a Mac, preserve takes over a repository another program (Atticus) made, by adding
//! its own key (the record `on-a-mac-preserve-takes-over-an-existing-repository-by-adding-its-own-key`, option B).
//!
//! The old password is given once, to this verb, and goes nowhere else: it is read from the terminal without echo, or as
//! one line of standard input, never from an argument or the environment, and it is in no log, event, job or record. The
//! verb opens the repository with it, adds a key for preserve's own password (the one `target-from-site` made), proves
//! that preserve's password alone opens the repository, and only with `--retire` deletes the key the old password opened.
//! It never initialises a repository, never writes `repository-password`, and never deletes another key than that one.
//!
//! Exit codes as the other verbs: 0 done, 3 failed (the outcome is named), 4 usage. Only on a Mac: elsewhere the
//! targets are the configuration's, and the verb is a usage error. The tests give the system as a parameter. A build
//! without the engine has no such verb (`main.rs`).

use std::io::{BufRead, Read, Write};
use std::path::PathBuf;

use p_reserve_core::Outcome;
use serde_json::{Value, json};

use crate::config::{Config, default_config, read_secret};
use crate::health::{EXIT_FAILED, EXIT_USAGE};
use crate::owner::Reading;
use crate::repo::{self, ErrorBody, Failure, plain};
use crate::site::{NAME, Targets};

const USAGE: &str = "usage: preserve adopt site [--retire] [--config FILE] [--format text|json]\n";
/// The longest old password that is read, in bytes.
const OLD_PASSWORD_BYTES: usize = 1024;
const SCHEMA_VERSION: u32 = 1;

/// Where the old password comes from.
pub(crate) trait OldPassword {
    /// The password, once. The words of an error never hold it.
    fn read(&self) -> Result<String, String>;
}

/// The terminal without echo, or one line of standard input where that is no terminal.
pub(crate) struct Terminal;

impl OldPassword for Terminal {
    fn read(&self) -> Result<String, String> {
        // SAFETY: `isatty` has no preconditions.
        let tty = unsafe { libc::isatty(0) } == 1;
        let _quiet = if tty { Some(NoEcho::start()?) } else { None };
        if tty {
            eprint!("The old program's repository password (it is not shown and not kept): ");
        }
        let mut line = Vec::new();
        let read = std::io::stdin().lock().take(OLD_PASSWORD_BYTES as u64 + 2).read_until(b'\n', &mut line);
        if tty {
            eprintln!();
        }
        read.map_err(|e| format!("cannot read the old password: {e}"))?;
        password_of(&line)
    }
}

/// The password a line of input holds: without its line end, not empty, not longer than 1 KiB, UTF-8.
fn password_of(line: &[u8]) -> Result<String, String> {
    let text = line.strip_suffix(b"\n").unwrap_or(line);
    let text = text.strip_suffix(b"\r").unwrap_or(text);
    if text.len() > OLD_PASSWORD_BYTES {
        return Err(format!("the old password is longer than {OLD_PASSWORD_BYTES} bytes"));
    }
    if text.is_empty() {
        return Err("no old password was given".to_owned());
    }
    String::from_utf8(text.to_vec()).map_err(|_| "the old password is not UTF-8".to_owned())
}

/// The terminal's echo turned off for as long as this lives.
struct NoEcho(libc::termios);

impl NoEcho {
    fn start() -> Result<NoEcho, String> {
        // SAFETY: `termios` is plain data; it is read only after `tcgetattr` filled it.
        let mut now: libc::termios = unsafe { std::mem::zeroed() };
        // SAFETY: `now` is valid for the call.
        if unsafe { libc::tcgetattr(0, &raw mut now) } != 0 {
            return Err("cannot turn the terminal's echo off, so no password is read from it".to_owned());
        }
        let mut quiet = now;
        quiet.c_lflag &= !libc::ECHO;
        // SAFETY: `quiet` is valid for the call.
        if unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &raw const quiet) } != 0 {
            return Err("cannot turn the terminal's echo off, so no password is read from it".to_owned());
        }
        Ok(NoEcho(now))
    }
}

impl Drop for NoEcho {
    fn drop(&mut self) {
        // SAFETY: `self.0` is what `tcgetattr` gave.
        unsafe { libc::tcsetattr(0, libc::TCSAFLUSH, &raw const self.0) };
    }
}

struct Options {
    retire: bool,
    json: bool,
    config: PathBuf,
}

/// The arguments. A word that is not understood is not echoed: an argument is the one place the old password must never
/// be, and what a person typed there may be it.
fn parse(args: &[&str]) -> Result<Options, String> {
    let mut options = Options { retire: false, json: false, config: default_config() };
    let mut args = args.iter();
    let mut target = false;
    while let Some(&arg) = args.next() {
        match arg {
            "--retire" => options.retire = true,
            "--config" => options.config = args.next().ok_or("--config needs a file")?.into(),
            "--format" => {
                options.json = match args.next().copied() {
                    Some("json") => true,
                    Some("text") => false,
                    _ => return Err("--format needs text or json".to_owned()),
                }
            }
            NAME if !target => target = true,
            _ => return Err("an argument that adopt does not take (the old password is never an argument)".to_owned()),
        }
    }
    if !target {
        return Err("the target is `site`".to_owned());
    }
    Ok(options)
}

/// Run the verb on this system; returns the process exit code.
pub(crate) fn run(args: &[&str], out: &mut impl Write, err: &mut impl Write) -> u8 {
    run_on(args, &Targets::of_this_system(), &Reading::of_this_system(), &Terminal, out, err)
}

/// [`run`] on a system whose targets come from `from`, where `reading` is what changing who can open the backups takes
/// and the old password comes from `old`.
pub(crate) fn run_on(
    args: &[&str],
    from: &Targets,
    reading: &Reading,
    old: &dyn OldPassword,
    out: &mut impl Write,
    err: &mut impl Write,
) -> u8 {
    let options = match parse(args) {
        Ok(options) => options,
        Err(message) => {
            let _ = write!(err, "preserve adopt: {message}\n{USAGE}");
            return EXIT_USAGE;
        }
    };
    if !matches!(from, Targets::Site(_)) {
        let _ = writeln!(err, "preserve adopt: unsupported here: only on a Mac does a target come from the site");
        return EXIT_USAGE;
    }
    match execute(&options, from, reading, old) {
        Ok(done) => {
            let shown = if options.json { writeln!(out, "{}", done.json()) } else { done.text(out) };
            match shown.and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(e) => {
                    let _ = writeln!(err, "preserve adopt: cannot write the result: {e}");
                    EXIT_FAILED
                }
            }
        }
        Err(failure) => {
            if options.json {
                let mut record = json!({"schema_version": SCHEMA_VERSION, "type": "error"});
                if let Ok(Value::Object(body)) = serde_json::to_value(ErrorBody::of(&failure)) {
                    record.as_object_mut().expect("an object").extend(body);
                }
                let _ = writeln!(out, "{record}");
            }
            let _ = writeln!(err, "preserve adopt: {}: {}", failure.outcome.name(), failure.detail);
            failure.exit_code()
        }
    }
}

/// What the takeover did and found, ready to be shown.
struct Done {
    adopted: p_reserve_core::rustic::Adopted,
    retire: bool,
    /// The path of the next backup of `home`, where the configuration has the source.
    home: Option<PathBuf>,
}

fn execute(options: &Options, from: &Targets, reading: &Reading, old: &dyn OldPassword) -> Result<Done, Failure> {
    let Targets::Site(site) = from else { return Err(plain("only on a Mac does a target come from the site")) };
    // Before anything else: this changes who can open the person's backups.
    repo::consent("adopt an existing repository", &[NAME], reading)?;
    let own = read_secret(&site.password_file()).map_err(|_| {
        plain("preserve has no repository password of its own yet: `preserve target-from-site` makes it, and shows it once")
    })?;
    let link = site.link()?;
    let old = old.read().map_err(plain)?;
    let home = Config::load_or_empty(&options.config, from)
        .ok()
        .flatten()
        .and_then(|config| config.source(crate::config::HOME_SOURCE).map(|source| source.root().to_owned()));
    let adopted =
        p_reserve_core::rustic::adopt_sftp(&repo::link_options(&link), &old, &own, options.retire, home.as_deref())
            .map_err(|e| match e.outcome {
                // rustic's own words for this are a page with a backtrace
                Outcome::WrongPassword => Failure {
                    outcome: Outcome::WrongPassword,
                    detail: "the old password opens no key of the repository; nothing was changed".to_owned(),
                    cause: None,
                },
                _ => Failure::from(e),
            })?;
    Ok(Done { adopted, retire: options.retire, home })
}

impl Done {
    fn json(&self) -> Value {
        let a = &self.adopted;
        let others = a.keys_after.iter().filter(|id| **id != a.own_key && **id != a.old_key).count();
        let newest = a.newest.as_ref().map(|s| {
            let host = repo::show(&s.host, repo::HOST_CHARS);
            let paths: Vec<String> = s.paths.iter().map(|p| repo::show(p, repo::PATH_CHARS).text).collect();
            let tags: Vec<String> = s.tags.iter().map(|t| repo::show(t, repo::TAG_CHARS).text).collect();
            json!({
                "id": s.id,
                "time": repo::unix(s.time),
                "host": host.text,
                "paths": paths,
                "tags": tags,
                "program_version": repo::show(&s.program_version, repo::HOST_CHARS).text,
            })
        });
        json!({
            "schema_version": SCHEMA_VERSION,
            "type": "adopt",
            "target": NAME,
            "repository": a.repository,
            "version": a.version,
            "retire": self.retire,
            "keys": {
                "before": a.keys_before,
                "after": a.keys_after,
                "own": a.own_key,
                "old": a.old_key,
                "added": a.added,
                "deleted": a.deleted,
                "others": others,
            },
            "snapshots": a.snapshots,
            "newest": newest,
            "parent": {"asked": self.home.is_some(), "snapshot": a.parent},
        })
    }

    fn text(&self, out: &mut impl Write) -> std::io::Result<()> {
        let a = &self.adopted;
        let short = |id: &str| id[..id.len().min(8)].to_owned();
        writeln!(
            out,
            "Repository {} (format version {}), {} snapshots.",
            short(&a.repository),
            a.version,
            a.snapshots
        )?;
        match &a.added {
            Some(id) => writeln!(
                out,
                "preserve's key {} was added; preserve's password alone opens the repository.",
                short(id)
            )?,
            None => writeln!(out, "preserve's key {} was there already; nothing was added.", short(&a.own_key))?,
        }
        match (&a.deleted, self.retire) {
            (Some(id), _) => writeln!(
                out,
                "The old key {} was deleted: the old password opens nothing now, and the old program can neither back up nor prune.",
                short(id)
            )?,
            (None, true) => {
                writeln!(out, "The old password opened preserve's own key: there was no other key to delete.")?
            }
            (None, false) => writeln!(
                out,
                "The old key {} stays (no --retire): the old program still opens the repository and can still write to it.",
                short(&a.old_key)
            )?,
        }
        let others = a.keys_after.iter().filter(|id| **id != a.own_key && **id != a.old_key).count();
        writeln!(
            out,
            "Keys: {} before, {} after; {others} other than preserve's and the old one, left as they are.",
            a.keys_before.len(),
            a.keys_after.len()
        )?;
        match &a.newest {
            None => writeln!(out, "The repository holds no snapshot.")?,
            Some(s) => {
                let paths: Vec<String> = s.paths.iter().map(|p| repo::show(p, repo::PATH_CHARS).line()).collect();
                let tags: Vec<String> = s.tags.iter().map(|t| repo::show(t, repo::TAG_CHARS).line()).collect();
                let version = if s.program_version.is_empty() {
                    "not recorded (an older restic, or another program)".to_owned()
                } else {
                    repo::show(&s.program_version, repo::HOST_CHARS).line()
                };
                writeln!(
                    out,
                    "Newest snapshot {} of {} on host {}, paths {}, tags {}, written by {version}.",
                    short(&s.id),
                    repo::rfc3339(s.time),
                    repo::show(&s.host, repo::HOST_CHARS).line(),
                    paths.join(","),
                    if tags.is_empty() { "none".to_owned() } else { tags.join(",") },
                )?;
            }
        }
        match (&self.home, &a.parent) {
            (None, _) => {
                writeln!(out, "The next backup's parent is not known: the configuration has no source `home`.")?
            }
            (Some(path), Some(id)) => writeln!(
                out,
                "The next backup of {} finds the parent {}: it reads only what changed.",
                repo::show(&path.to_string_lossy(), repo::PATH_CHARS).line(),
                short(id)
            )?,
            (Some(path), None) => writeln!(
                out,
                "The next backup of {} finds no parent (no snapshot has this host and this path): it reads every file once and stores no data the repository holds.",
                repo::show(&path.to_string_lossy(), repo::PATH_CHARS).line()
            )?,
        }
        Ok(())
    }
}
