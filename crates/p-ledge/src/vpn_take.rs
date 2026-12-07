//! `pledge vpn take FILE`: the command line of `vpn.certificate`. A person hands pledge the `<person>-<site>.vpn` file
//! the administrator returned; pledge serve judges it and, on a Mac, writes the profile (`SPEC.md`, section 7). This
//! side reads the file, sends it as the command reads it, and says what came back: what was taken on standard output,
//! `key: value` as `pledge status` does, and the lines the person is told, as `pledge vpn profile` says them, on
//! standard error. Exit codes as everywhere: 0 taken, 3 failed, 4 refused.

use std::fs::File;
use std::io::{Read, Write};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use crate::cli::{Done, Failure};
use crate::control::Client;
use crate::outside;
use crate::vpn_certificate::MAX_FILE_BYTES;

/// What `vpn.certificate` refuses with, in words. A code not here is shown as it came.
fn refusal(code: &str) -> Option<&'static str> {
    Some(match code {
        "no-vpn" => {
            "pledge was not set up from a bundle with a VPN, or holds no VPN key. Nothing was changed. `pledge setup` from the site's bundle makes the VPN key"
        }
        "bad-vpn-key" => {
            "the VPN key pledge holds cannot be used; the terminal of pledge serve says why. Nothing was changed"
        }
        "other-site" => "the certificate is for another site than the one pledge is set up for. Nothing was changed",
        "other-person" => {
            "the certificate is for another person than the one pledge is set up for. Nothing was changed"
        }
        "not-newer" => {
            "the certificate does not start later than the one pledge holds (it is that one, or an older one). Nothing was changed"
        }
        "bad-vpn-certificate" => {
            "the file is no certificate for the VPN key pledge holds: the terminal of pledge serve names the check it fails. Nothing was changed"
        }
        "unavailable" => {
            "pledge could not write what it keeps or the profile; the terminal of pledge serve says why. Nothing was changed, and the same file can be taken again"
        }
        "bad-arguments" => "pledge serve did not read the file as a certificate document. Nothing was changed",
        _ => return None,
    })
}

/// The file's bytes: a regular file of at most the size the command takes.
fn read(file: &Path) -> std::result::Result<Vec<u8>, Failure> {
    let shown = outside::bounded(&file.display().to_string(), 200);
    let failed = |why: &str| Failure::Failed(format!("{shown}: {why}"));
    let mut open = File::open(file).map_err(|e| failed(&e.to_string()))?;
    if !open.metadata().map_err(|e| failed(&e.to_string()))?.is_file() {
        return Err(failed("is no file"));
    }
    let mut bytes = Vec::new();
    // One byte past the limit tells a file that is too long from one that is exactly as long.
    Read::take(&mut open, MAX_FILE_BYTES as u64 + 1).read_to_end(&mut bytes).map_err(|e| failed(&e.to_string()))?;
    if bytes.len() > MAX_FILE_BYTES {
        return Err(failed(&format!("is longer than the {} KiB a certificate file is", MAX_FILE_BYTES / 1024)));
    }
    Ok(bytes)
}

/// Takes `file` through `control`: what was taken goes to `out`, what the person is told to `err`.
pub(crate) fn run(control: &mut Client, file: &Path, out: &mut impl Write, err: &mut impl Write) -> Done {
    let bytes = read(file)?;
    let done = control.call("vpn.certificate", json!({"file": STANDARD.encode(&bytes)})).map_err(|e| match e {
        crate::control::ClientError::Refused(code) => {
            Failure::Refused(refusal(&code).map_or_else(|| outside::text(&code), str::to_owned))
        }
        other => Failure::from(other),
    })?;
    let show = |name: &str| outside::text(done[name].as_str().unwrap_or("?"));
    let mut lines = vec![
        format!("site: {}", show("site")),
        format!("person: {}", show("person")),
        format!("valid: from {} until {}", show("not_before"), show("not_after")),
    ];
    lines.extend(
        done["identities"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|name| format!("identity: {}", outside::text(name))),
    );
    let told: Vec<&str> = done["told"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    if done["profiles"] == "written" {
        lines.push("profile: written".into());
        lines.push(format!("opened: {}", yes(&done["opened"])));
        lines.push(format!("trusted: {}", yes(&done["trusted"])));
    } else {
        lines.push("profile: not written".into());
    }
    let io = |e: std::io::Error| Failure::Failed(format!("writing the answer: {e}"));
    for line in &lines {
        writeln!(out, "{line}").map_err(io)?;
    }
    if told.is_empty() {
        writeln!(err, "pledge: the certificate is kept; profiles are written on a Mac only").map_err(io)?;
    }
    for line in told {
        writeln!(err, "pledge: {}", outside::text(line)).map_err(io)?;
    }
    Ok(0)
}

fn yes(value: &Value) -> &'static str {
    if *value == true { "yes" } else { "no" }
}
