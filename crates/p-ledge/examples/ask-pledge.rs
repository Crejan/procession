//! A stand-in for a service and its agent, for a check by hand (`doc/first-approval-on-a-mac.md`). It signs one
//! call with the agent's key of a bundle that `pledge agents start` wrote, wraps it into a request signed by a
//! service key, submits that on `service.sock`, and says what pledge answered. An approval is verified with
//! `ssh-keygen`, against the person's two approval keys as `pledge keys list --format json` printed them.
//!
//! It holds no key of the person and decides nothing: it is what a service on the same machine does.

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Duration, Instant};

use p_act::exchange::{ClearancePolicy, LineReader, Message, Outcome, Refused, Submit, write_message};
use p_act::rating::{Damage, Disruption, Exposure, Rating};
use p_act::sign::{ApprovalKind, ApprovalTrust, PublicKey, Signer, sign_call, sign_request, verify_approval};
use p_act::{Call, CallContent, CallId, Request, ServiceId, Timestamp};
use serde_json::Value;

const USAGE: &str = "usage: ask-pledge --socket SERVICE_SOCK --bundle FILE --service-key FILE --keys FILE --person NAME
                  [--rating harmless|internal] [--action TEXT] [--param TEXT]... [--deadline SECONDS]

  --socket       pledge's service.sock
  --bundle       what `pledge agents start --output FILE` wrote
  --service-key  a service's private key, with its certificate FILE-cert.pub by a host key that config.json has
  --keys         what `pledge keys list --format json` printed
  --person       the `person` of config.json
  --rating       harmless (the default: approved without asking) or internal (asked)";

/// The agent's key and certificate out of the bundle, in a directory of their own, removed when this ends.
struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn why<E: std::fmt::Debug>(what: &str) -> impl Fn(E) -> String + '_ {
    move |error| format!("{what}: {error:?}")
}

/// Removes `--name value` from `args`.
fn take(args: &mut Vec<String>, name: &str) -> Option<String> {
    let at = args.iter().position(|arg| arg == name)?;
    (at + 1 < args.len()).then(|| {
        args.remove(at);
        args.remove(at)
    })
}

fn need(args: &mut Vec<String>, name: &str) -> Result<String, String> {
    take(args, name).ok_or_else(|| format!("{name} is needed\n\n{USAGE}"))
}

/// A random identifier for a call, in the form a call's has.
fn call_id() -> Result<String, String> {
    let mut bytes = [0_u8; 16];
    fs::File::open("/dev/urandom").and_then(|mut source| source.read_exact(&mut bytes)).map_err(why("random bytes"))?;
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]))
}

fn private_file(path: &Path, text: &str) -> Result<(), String> {
    use std::io::Write as _;
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path).map_err(why("a file"))?;
    file.write_all(text.as_bytes()).map_err(why("a file"))
}

/// The agent's signer and the first service of the bundle in `file`.
fn agent(file: &Path, scratch: &Scratch) -> Result<(Signer, ServiceId), String> {
    let bundle = fs::read_to_string(file).map_err(why("the bundle"))?;
    let (first, rest) = bundle.split_once('\n').ok_or("the bundle has no first line")?;
    let settings: Value = serde_json::from_str(first).map_err(why("the bundle's first line"))?;
    let service = &settings["services"][0];
    let (Some(host), Some(name)) = (service["host"].as_str(), service["name"].as_str()) else {
        return Err("the bundle names no service".into());
    };
    let end = "-----END OPENSSH PRIVATE KEY-----\n";
    let split = rest.find(end).ok_or("the bundle has no key")? + end.len();
    let (block, certificate) = rest.split_at(split);
    let key = scratch.0.join("agent");
    private_file(&key, block)?;
    private_file(&scratch.0.join("agent-cert.pub"), certificate)?;
    let signer = Signer::certified(&key).map_err(why("the agent's key"))?;
    Ok((signer, ServiceId { host: host.to_owned(), name: name.to_owned() }))
}

/// The person's key of `purpose` in what `pledge keys list --format json` printed.
fn approval_key(keys: &Value, purpose: &str) -> Result<PublicKey, String> {
    let listed = keys["keys"].as_array().ok_or("--keys is not what `pledge keys list --format json` prints")?;
    let key = listed
        .iter()
        .find(|key| key["purpose"] == purpose && key["own"] != false)
        .and_then(|key| key["public"].as_str())
        .ok_or_else(|| format!("--keys has no {purpose} key"))?;
    PublicKey::parse(key).map_err(why("a key of --keys"))
}

fn run() -> Result<ExitCode, String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let socket = need(&mut args, "--socket")?;
    let bundle = need(&mut args, "--bundle")?;
    let service_key = need(&mut args, "--service-key")?;
    let keys = need(&mut args, "--keys")?;
    let person = need(&mut args, "--person")?;
    let rating_word = take(&mut args, "--rating").unwrap_or_else(|| "harmless".into());
    let rating = match rating_word.as_str() {
        "harmless" => Rating::HARMLESS,
        "internal" => Rating { exposure: Exposure::Internal, damage: Damage::None, disruption: Disruption::None },
        _ => return Err(format!("--rating is harmless or internal\n\n{USAGE}")),
    };
    let action = take(&mut args, "--action").unwrap_or_else(|| "hand check".into());
    let seconds = take(&mut args, "--deadline").map_or(Ok(120), |text| text.parse::<u32>());
    let seconds = seconds.map_err(|_| "--deadline is a number of seconds".to_owned())?;
    let params: Vec<String> = std::iter::from_fn(|| take(&mut args, "--param")).collect();
    if let Some(extra) = args.first() {
        return Err(format!("unexpected '{extra}'\n\n{USAGE}"));
    }
    let keys: Value =
        serde_json::from_str(&fs::read_to_string(&keys).map_err(why("--keys"))?).map_err(why("--keys"))?;
    let (confirmed, automatic) = (approval_key(&keys, "confirmed")?, approval_key(&keys, "automatic")?);

    let scratch = Scratch(std::env::temp_dir().join(format!("ask-pledge-{}", std::process::id())));
    fs::DirBuilder::new().mode(0o700).create(&scratch.0).map_err(why("a directory for the agent's key"))?;
    let (agent, service) = agent(Path::new(&bundle), &scratch)?;
    let service_signer = Signer::certified(&service_key).map_err(why("--service-key"))?;
    let now = Timestamp::now().ok_or("the clock")?.unix();
    let content = CallContent {
        id: CallId::parse(&call_id()?).map_err(why("the call's identifier"))?,
        deadline: Timestamp::from_unix(now + i64::from(seconds)).ok_or("the deadline")?,
        service: service.clone(),
        action: action.clone(),
        params,
        claim: Some("a check by hand".into()),
    };
    let call = Call::compose(&content).map_err(why("the call"))?;
    let call_sig = sign_call(&agent, &call).map_err(why("the call's signature"))?;
    let request = Request::compose(&call, &call_sig, rating, false).map_err(why("the request"))?;
    let request_sig = sign_request(&service_signer, &request).map_err(why("the request's signature"))?;

    let mut stream = UnixStream::connect(&socket).map_err(why("service.sock"))?;
    let patience = Duration::from_secs(u64::from(seconds) + 30);
    stream.set_read_timeout(Some(patience)).map_err(why("service.sock"))?;
    let mut lines = LineReader::new(stream.try_clone().map_err(why("service.sock"))?);
    let submit = Submit::new(request.clone(), &request_sig).map_err(why("the request"))?;
    let begun = Instant::now();
    write_message(&mut stream, &Message::Submit(submit), ClearancePolicy::Refused).map_err(why("service.sock"))?;
    println!(
        "submitted: {action} of {} on {}, rated {rating_word}, deadline in {seconds} s",
        service.name, service.host
    );
    let answer = match lines.read_message(ClearancePolicy::Refused) {
        Ok(Some(Message::Answer(answer))) => answer,
        other => return Err(format!("no answer from pledge: {other:?}")),
    };
    let after = begun.elapsed().as_secs_f32();
    let code = match &answer.outcome {
        Outcome::Approved(approved) => {
            let trust = ApprovalTrust::PersonKeys { person: &person, confirmed: &confirmed, automatic: &automatic };
            let kind = verify_approval(&request, approved.approval(), trust)
                .map_err(|e| format!("after {after:.1} s: approved, and the approval does NOT verify: {e:?}"))?;
            let which = if kind == ApprovalKind::Confirmed { "a confirmed" } else { "an automatic" };
            println!("after {after:.1} s: approved: {which} approval, verified with ssh-keygen");
            0
        }
        Outcome::Declined => {
            println!("after {after:.1} s: declined");
            4
        }
        Outcome::Refused(Refused::Pledge(reason)) => {
            println!("after {after:.1} s: refused: {}", reason.wire());
            4
        }
        Outcome::Expired(_) => {
            println!("after {after:.1} s: expired");
            4
        }
        other => {
            println!("after {after:.1} s: {other:?}");
            4
        }
    };
    Ok(ExitCode::from(code))
}

fn main() -> ExitCode {
    run().unwrap_or_else(|why| {
        eprintln!("ask-pledge: {why}");
        ExitCode::from(2)
    })
}
