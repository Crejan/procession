//! `pledge setup`, the command line's side: reads the bundle's file and the code, writes the enrolment request beside
//! the bundle, registers the MCP server (a first time, not again). It decides nothing
//! (`adr/control-sock-client-holds-no-decision.md`): it opens the bundle only for the names of the file it writes and
//! for the release it compares.

use std::ffi::OsString;
use std::fs;
use std::io::{Read as _, Write as _};
use std::os::unix::fs::{OpenOptionsExt as _, PermissionsExt as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use p_ermit::spawn::StdioOnly as _;
use serde_json::json;

use crate::cli::{Done, Failure, client};
use crate::control::{Client, ClientError, Code, MAX_LINE};
use crate::outside;
use crate::paths::Paths;
use crate::setup::PURPOSES;
use crate::setup_code::SetupCode;
use crate::site_bundle::{MAX_FILE_BYTES, SiteBundle};
use crate::strict::FormatError;
use crate::terminal::{NoAnswer, Typed, ask_hidden};
use crate::version;

/// What a refusal means for the person, and what to do. `None` for a code `setup` is not answered with.
pub(crate) fn words(code: &str) -> Option<&'static str> {
    Some(match code {
        "bad-code" => {
            "that is not a one-time code: it has 16 characters, A to Z and 2 to 7. Nothing was made; run the command again"
        }
        "tag-mismatch" => {
            "the code and the bundle do not belong together: the code was mistyped or is of another invitation, or the bundle was changed. Nothing was made. If it stays so, ask the administrator for a new invitation"
        }
        "bad-bundle" => {
            "this is no site bundle that pledge can use. Nothing was made. Ask the administrator for a new one"
        }
        "expired" => "the bundle has expired. Nothing was made. Ask the administrator for a new invitation",
        "other-person" => {
            "config.json is another person's. Nothing was made, nothing was overwritten. Is that person still to be served? If not: stop pledge serve, move config.json away, start pledge serve, run the command again"
        }
        "other-site" => {
            "config.json is of another site. Nothing was made, nothing was overwritten. Is that site still in use? If not: stop pledge serve, move config.json away, start pledge serve, run the command again"
        }
        "other-broker" => {
            "config.json names another broker. Nothing was made, nothing was overwritten. Ask the administrator which is right; if the bundle's: stop pledge serve, take `broker` out of config.json, start again"
        }
        "other-anchor" => {
            "an anchor in config.json (TLS root, approvals CA or SSH CA) is another one than the bundle's. Nothing was made, nothing was overwritten. The anchors say whom pledge believes: ask the administrator"
        }
        "bad-vpn-key" => {
            "vpn/key.pk8 in pledge's state directory cannot be used; the terminal of pledge serve says why. Nothing was made, and pledge makes no new key over it. Put the file back as pledge wrote it, or move it away and run the command again"
        }
        "bad-config" => {
            "config.json cannot be used; the terminal of pledge serve says why. Nothing was made, nothing was overwritten"
        }
        "presence-denied" => "the person did not say yes in the terminal of pledge serve. Nothing was made",
        "unavailable" => {
            "pledge serve could not ask, sign or write; its terminal says why, if it has one. Nothing was made, or only a key for preserve's backup, which the next setup names"
        }
        "incomplete-config" => {
            "the four keys are there, but `broker` in config.json has no `site` or no `ssh_ca`. Nothing was made, nothing was written. Ask the administrator for both, stop pledge serve, put them into config.json, start pledge serve, run the command again"
        }
        "key-ended" => {
            "one of the four keys has ended or is blocked by the broker (`pledge status` shows which) and is not named again. Nothing was made. To begin anew, retire each of the four (`pledge keys retire FINGERPRINT`) and run the command again"
        }
        "changed" => {
            "the keys changed while the question was open: they are not those the person was asked about. Nothing was made. Look at them with `pledge status`, then run the command again"
        }
        "unfinished" => {
            "pledge serve began to make the keys and could not finish; its terminal says why. `pledge status` shows the keys there are: retire each (`pledge keys retire FINGERPRINT`), then run the command again"
        }
        _ => return None,
    })
}

fn refused(code: &str) -> Failure {
    Failure::Refused(words(code).map_or_else(|| code.to_owned(), str::to_owned))
}

/// Setup replaces no key: which there are, all of them, and what to do.
fn already_exists(control: &mut Client) -> Failure {
    let listed = control.call("keys.list", json!({})).ok();
    let there: Vec<String> = listed
        .as_ref()
        .and_then(|data| data["keys"].as_array().cloned())
        .into_iter()
        .flatten()
        .filter(|key| key["own"] != false && PURPOSES.iter().any(|purpose| key["purpose"] == *purpose))
        .filter_map(|key| Some(format!("{} {}", key["purpose"].as_str()?, key["fingerprint"].as_str()?)))
        .collect();
    for key in &there {
        eprintln!("pledge: there is a key already: {}", outside::bounded(key, 100));
    }
    // None of the four, and a VPN key: that is what a first setup is refused for.
    if there.is_empty() && listed.is_some_and(|data| data["vpn"].is_object()) {
        return Failure::Refused(
            "a VPN key is there already (vpn/key.pk8 in pledge's state directory), and a first setup takes none: it can be for another person or site. Nothing was made. If it is not the one to go on with, retire it with `pledge keys retire vpn` (it is deleted; the certificate for it stays good at the gateway until it expires or the site revokes it) and run the command again".into(),
        );
    }
    Failure::Refused(
        "there are keys already, and this pledge is not one that is set up (one key of each of the four purposes, and config.json with the person and the broker). setup replaces no key. Nothing was made. To begin anew, retire each of these keys (`pledge keys retire FINGERPRINT`) and run the command again".into(),
    )
}

fn failed(path: &Path, why: impl std::fmt::Display) -> Failure {
    Failure::Failed(format!("{}: {why}", path.display()))
}

fn read_bundle(path: &Path) -> Result<Vec<u8>, Failure> {
    let file = fs::File::open(path).map_err(|e| failed(path, e))?;
    if !file.metadata().map_err(|e| failed(path, e))?.is_file() {
        return Err(failed(path, "not a file"));
    }
    let mut bytes = Vec::new();
    let limit = u64::try_from(MAX_FILE_BYTES).unwrap_or(u64::MAX);
    file.take(limit + 1).read_to_end(&mut bytes).map_err(|e| failed(path, e))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(failed(path, "too large for a site bundle"));
    }
    Ok(bytes)
}

/// The file the enrolment request goes to: made before anything else is, so that a setup whose request has no place is
/// not begun; removed again unless it was written.
struct Reserved {
    path: PathBuf,
    file: fs::File,
    written: bool,
}

impl Reserved {
    fn new(path: PathBuf) -> Result<Self, Failure> {
        let file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                failed(&path, "is there already and is not replaced: move it away")
            } else {
                failed(&path, e)
            }
        })?;
        let reserved = Self { path, file, written: false };
        // Exactly 0600, whatever the umask.
        reserved.file.set_permissions(fs::Permissions::from_mode(0o600)).map_err(|e| failed(&reserved.path, e))?;
        Ok(reserved)
    }

    fn write(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        self.file.write_all(bytes)?;
        self.file.sync_all()?;
        self.written = true;
        Ok(())
    }
}

impl Drop for Reserved {
    fn drop(&mut self) {
        if !self.written {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// `pledge setup BUNDLE`.
pub(crate) fn run(paths: &Paths, bundle_file: &Path) -> Done {
    let file = read_bundle(bundle_file)?;
    let mut control = client(paths)?;
    let typed = ask_hidden("One-time code (it is not shown): ").map_err(|why| match why {
        NoAnswer::NoTerminal => Failure::Refused(
            "no terminal: the one-time code is typed on a terminal, never piped in, an argument or a variable".into(),
        ),
        NoAnswer::Stopped => Failure::Refused("stopped. Nothing was made".into()),
        NoAnswer::NotText => refused(Code::BadCode.as_str()),
    })?;
    let around = Surroundings { home: std::env::var_os("HOME"), path: std::env::var_os("PATH") };
    with_code(&mut control, bundle_file, &file, typed, &around, &mut std::io::stdout())
}

/// What of its environment the command looks at.
pub(crate) struct Surroundings {
    pub(crate) home: Option<OsString>,
    pub(crate) path: Option<OsString>,
}

/// The setup, once the code was typed.
pub(crate) fn with_code(
    control: &mut Client,
    bundle_file: &Path,
    file: &[u8],
    typed: Typed,
    around: &Surroundings,
    out: &mut dyn std::io::Write,
) -> Done {
    let text = typed.text().map_err(|_| refused(Code::BadCode.as_str()))?;
    let code = SetupCode::parse(text).map_err(|e| refused(crate::setup::code_of(&e).as_str()))?;
    let bundle = SiteBundle::open(file, &code).map_err(|e| match &e {
        FormatError::Unknown(member) => {
            unknown_member(member, SiteBundle::named_release(file, &code), version::release())
        }
        _ => refused(crate::setup::code_of(&e).as_str()),
    })?;
    let content = bundle.content();
    let encoded = STANDARD.encode(file);
    // What is around it in the line is far below a kilobyte.
    if encoded.len() + 1024 > MAX_LINE {
        return Err(failed(bundle_file, "too large to be sent to pledge serve"));
    }
    let mut enrolment =
        Reserved::new(bundle_file.with_file_name(format!("{}-{}.enrolment", content.person, content.site)))?;
    eprintln!("pledge: a question is asked in the terminal of pledge serve: answer it there, within 60 seconds");
    let args = json!({"bundle": encoded, "code": text});
    drop(typed);
    let data = match control.call("setup", args) {
        Ok(data) => data,
        Err(ClientError::Refused(code)) if code == Code::AlreadyExists.as_str() => {
            return Err(already_exists(control));
        }
        Err(ClientError::Refused(code)) => return Err(refused(&code)),
        Err(other) => return Err(other.into()),
    };
    let request = data["enrolment"]
        .as_str()
        .and_then(|b64| STANDARD.decode(b64).ok())
        .ok_or_else(|| Failure::Failed("the reply of pledge serve has no enrolment request".into()))?;
    if let Err(e) = enrolment.write(&request) {
        // Public keys and a tag, no secret.
        let _ = writeln!(out, "{}", outside::text(String::from_utf8_lossy(&request).trim_end()));
        return Err(failed(
            &enrolment.path,
            format!("{e}. pledge is set up; the line above is what belongs into that file"),
        ));
    }
    let again = data["again"] == true;
    let path = outside::text(&enrolment.path.display().to_string());
    // A closed standard output does not undo a setup.
    let mut say = |line: &str| drop(writeln!(out, "{line}").and_then(|()| out.flush()));
    if again {
        let what = match (data["vpn_key_made"] == true, data["backup_key_made"] == true) {
            (false, false) => "Nothing was made",
            (true, false) => "The VPN key was made, no other",
            (false, true) => "A key for preserve's backup was made, no other",
            (true, true) => "The VPN key and a key for preserve's backup were made, no other",
        };
        let beside = if content.backup.is_some() { " and the key of preserve's backup" } else { "" };
        say(&format!(
            "{what}: pledge is set up for {} at the site {} already, and the request names the four keys there are{beside}.",
            content.person, content.site
        ));
        say(&format!("Send this file to the administrator, who enrols you again: {path}"));
    } else {
        say(&format!("pledge is set up for {} at the site {}.", content.person, content.site));
        say(&format!("Send this file to the administrator: {path}"));
    }
    if let Some(notice) = pin_notice(&content.release.tag, version::release()) {
        say(&notice);
    }
    // Of the running pledge: what this command's own environment names may be another one.
    let status = control.call("status", json!({})).unwrap_or_default();
    if let Some(socket) = status["agent_socket"].as_str() {
        say(&identity_agent(socket));
    }
    if again {
        say(&format!("pact was not registered with Claude Code again. If it has to be, run: {MCP_LINE}"));
    } else {
        register_mcp(around, &mut say);
    }
    Ok(0)
}

/// The refusal of a bundle with a member this pledge does not know, as the person is told it: the member, and whether
/// the bundle is made for another release (`made_for`, read from a bundle whose tag verified) than this pledge's
/// (`own`). Exit status and strictness are those of every other refusal of a bundle.
fn unknown_member(member: &str, made_for: Option<String>, own: Option<&str>) -> Failure {
    let ending = "Nothing was made.";
    Failure::Refused(match made_for {
        Some(tag) if own != Some(tag.as_str()) => format!(
            "the bundle has a member `{member}` that this pledge does not know. It is made for the release {tag}; this pledge is {}. {ending} Install that release (ask the administrator), then run the command again",
            own.map_or_else(|| "no release".to_owned(), |own| format!("the release {own}")),
        ),
        Some(_) => format!(
            "the bundle has a member `{member}` that this pledge does not know, though it is made for this pledge's release. {ending} Ask the administrator for a new bundle"
        ),
        None => format!(
            "the bundle has a member `{member}` that this pledge does not know. {ending} Ask the administrator for a new bundle"
        ),
    })
}

/// What to say when the site has pinned another release than this one.
pub(crate) fn pin_notice(pinned: &str, own: Option<&str>) -> Option<String> {
    (own != Some(pinned)).then(|| {
        format!(
            "The site has pinned the release {pinned}; this is pledge {}. Ask the administrator which to install.",
            version::words(version::VERSION, own, version::COMMIT)
        )
    })
}

/// How the SSH client is pointed at the socket at `path`: the line, and where the person puts it.
pub(crate) fn identity_agent(path: &str) -> String {
    // As ssh_config reads it inside quotes: `\` before `"` and before `\` (the escape form has done that), `%%` for `%`.
    let quoted = outside::text(path).replace('"', "\\\"").replace('%', "%%");
    format!(
        "To have SSH ask pledge for its keys, put this line into ~/.ssh/config, under the hosts pledge is for (pledge writes nothing there): IdentityAgent \"{quoted}\""
    )
}

const MCP_ADD: [&str; 9] = ["mcp", "add", "--scope", "user", "approvals", "--", "pact", "stdio", "--socket"];
const MCP_LINE: &str = "claude mcp add --scope user approvals -- pact stdio --socket ~/.pact/work.sock";

/// Registers pact with Claude Code, or says how. Nothing here fails a setup.
fn register_mcp(around: &Surroundings, say: &mut dyn FnMut(&str)) {
    let home = around.home.as_ref().map(PathBuf::from).filter(|home| home.is_absolute());
    let claude = around.path.as_ref().and_then(|path| find_program("claude", path));
    let (Some(home), Some(claude)) = (home, claude) else {
        return say(&format!("To register pact with Claude Code, run: {MCP_LINE}"));
    };
    // No shell runs it, so nothing would expand a `~`.
    let args: Vec<OsString> =
        MCP_ADD.iter().map(OsString::from).chain([home.join(".pact/work.sock").into_os_string()]).collect();
    let line: Vec<String> = std::iter::once(claude.as_os_str())
        .chain(args.iter().map(OsString::as_os_str))
        .map(|word| outside::text(&word.to_string_lossy()))
        .collect();
    say(&format!("Registering pact with Claude Code, running: {}", line.join(" ")));
    let status = Command::new(&claude).args(&args).stdin(Stdio::null()).stdio_only().status();
    if !status.is_ok_and(|status| status.success()) {
        say(&format!("That did not succeed. pledge is set up all the same; to register pact later, run: {MCP_LINE}"));
    }
}

/// The program `name` on `path`. A relative entry is the directory pledge happens to run in: not looked at.
fn find_program(name: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    std::env::split_paths(path).filter(|dir| dir.is_absolute()).map(|dir| dir.join(name)).find(|program| {
        fs::metadata(program).is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    })
}

#[cfg(test)]
mod tests {
    use p_ermit::spawn::leak::{Leak, assert_free};

    use super::*;

    #[test]
    fn a_started_program_holds_no_descriptor_of_its_parent_beyond_0_to_2() {
        let dir = crate::testing::TestDir::new("fd-claude");
        let report = dir.path().join("report");
        let leak = Leak::new();
        let claude = dir.path().join("claude");
        p_ermit::spawn::stand_in::write(&claude, &format!("#!/bin/sh\n{}", leak.script(&report)), 0o700);
        let around = Surroundings { home: Some(dir.path().into()), path: Some(dir.path().into()) };
        register_mcp(&around, &mut |_| ());
        assert_free(&report, "claude");
    }
}
