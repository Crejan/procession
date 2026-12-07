//! The command line: `pledge serve`, `setup`, `status`, `keys`, `programs`, `agents`, `history`, and the
//! hidden `key-holder`. Exit codes: 0 done, 2 usage, 3 failed, 4 refused (a
//! rule or the person said no).

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use serde_json::{Value, json};

use crate::config::Config;
use crate::control::{Client, ClientError};
use crate::dialog::Terminal;
use crate::error::{Error, Result};
use crate::holder::{KeyStore, accept_on_stdin, serve_holder};
use crate::narrowing::{Asked, Form, Narrowing};
use crate::outside;
use crate::paths::Paths;
use crate::record::read_and_verify;
use crate::serve::{self, Config as ServeConfig};
use crate::{setup_client, status, version};

/// One verb of the command line.
pub struct Verb {
    /// What is typed.
    pub name: &'static str,
    /// One line for the help.
    pub summary: &'static str,
}

/// The verbs, in the help's order. `key-holder` is not listed: `pledge serve`
/// starts it.
pub const VERBS: &[Verb] = &[
    Verb {
        name: "serve",
        summary: "run pledge: the SSH agent socket, the dialogs, the record (keys in files, or in the key holder config.json names)",
    },
    Verb {
        name: "setup",
        summary: "set pledge up from a site bundle and its one-time code: four keys, config.json, the enrolment request",
    },
    Verb { name: "status", summary: "who and what this pledge is set up for, and how it stands with the broker" },
    Verb {
        name: "vpn",
        summary: "take the .vpn file the administrator returned (pledge writes the profile), or open the VPN profile again (after a renewal it waits)",
    },
    Verb { name: "keys", summary: "list the keys with their protection and how each stands, make one, retire one" },
    Verb { name: "programs", summary: "list the local programs and admit, block or forget one" },
    Verb {
        name: "agents",
        summary: "start an agent with a delegation (writes its bundle), list the delegations, withdraw one",
    },
    Verb { name: "history", summary: "every signing request, with who asked; --verify checks the chain" },
];

/// What the record's words do and do not say.
pub const HISTORY_LEGEND: &str = "pledge: `approved` means this machine signed, not that the action was done: what ran is in the service's own log, joined to this record by the call's identifier (call=). `received` is a request pledge was holding; `lost` is one it was holding when it went down.";

/// The help text.
#[must_use]
pub fn usage() -> String {
    let mut text = String::from("usage: pledge <verb> [args]\n\nverbs:\n");
    for verb in VERBS {
        text.push_str(&format!("  {:<10} {}\n", verb.name, verb.summary));
    }
    text.push_str(
        "\nserve    [--state-dir D] [--socket-dir D] [--known-hosts FILE]...\n\
         setup    BUNDLE\n\
         status   [--format json]\n\
         vpn      take FILE | profile\n\
         keys     list | create shared|confirmed|automatic|delegation|connection [--type T] | create bound --program P --user U --host-key SHA256:... [--type T] | retire FINGERPRINT | retire vpn\n\
         programs list | admit PROGRAM | block PROGRAM | forget PROGRAM\n\
         agents   start [--groups A,B] [--automatic E,D,S] [--ask E,D,S] [--valid 8h] [--label L] [--service host/name=url | --service name@host]... [--narrow [name@host/]tool.position=value]... [--narrow-pattern [name@host/]tool.position=pattern]... [--tls-root FILE] [--deadline S] [--output FILE] | list | withdraw ID\n\
         history  [--type T] [--result R] [--format json] [--verify]\n\
         \nhistory: `approved` means this machine signed, not that the action was done; what ran is in the service's own log, joined by the call's identifier\n\
         \nall but serve take [--state-dir D] [--socket-dir D]; types: ed25519 (the default with keys in files), ecdsa-p256 (the only one of a key holder that asks)\n",
    );
    text
}

/// Removes `--name value` from `args`.
fn take_value(args: &mut Vec<String>, name: &str) -> Option<String> {
    let at = args.iter().position(|a| a == name)?;
    (at + 1 < args.len()).then(|| {
        args.remove(at);
        args.remove(at)
    })
}

/// Removes every `--name value`.
fn take_values(args: &mut Vec<String>, name: &str) -> Vec<String> {
    std::iter::from_fn(|| take_value(args, name)).collect()
}

fn take_switch(args: &mut Vec<String>, name: &str) -> bool {
    args.iter().position(|a| a == name).map(|at| args.remove(at)).is_some()
}

/// Runs the command line.
#[must_use]
pub fn main(mut args: Vec<String>) -> ExitCode {
    if args.is_empty() || matches!(args[0].as_str(), "help" | "--help" | "-h") {
        print!("{}", usage());
        return ExitCode::SUCCESS;
    }
    if matches!(args[0].as_str(), "--version" | "-V") {
        println!("pledge {}", version::words(version::VERSION, version::release(), version::COMMIT));
        return ExitCode::SUCCESS;
    }
    let verb = args.remove(0);
    let result = match verb.as_str() {
        "serve" => serve_verb(args),
        "key-holder" => holder_verb(args),
        "setup" => setup_verb(args),
        "status" => status_verb(args),
        "vpn" => vpn_verb(args),
        "keys" => keys_verb(args),
        "programs" => programs_verb(args),
        "history" => history_verb(args),
        "agents" => agents_verb(args),
        other => {
            eprintln!("pledge: unknown verb '{}'\n\n{}", outside::bounded(other, 64), usage());
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(code) => ExitCode::from(code),
        Err(Failure::Usage(message)) => {
            eprintln!("pledge {verb}: {}\n\n{}", outside::bounded(&message, 300), usage());
            ExitCode::from(2)
        }
        Err(Failure::Refused(message)) => {
            eprintln!("pledge {verb}: {}", outside::bounded(&message, 300));
            ExitCode::from(4)
        }
        Err(Failure::Failed(message)) => {
            eprintln!("pledge {verb}: {}", outside::bounded(&message, 300));
            ExitCode::from(3)
        }
    }
}

pub(crate) enum Failure {
    Usage(String),
    Refused(String),
    Failed(String),
}

impl From<Error> for Failure {
    fn from(error: Error) -> Self {
        Self::Failed(error.to_string())
    }
}

impl From<ClientError> for Failure {
    fn from(error: ClientError) -> Self {
        match error {
            ClientError::Refused(code) => Self::Refused(code),
            ClientError::Io(e) if is_no_answer(&e) => {
                Self::Failed("pledge serve is not running (no answer on its control socket)".into())
            }
            other => Self::Failed(other.to_string()),
        }
    }
}

pub(crate) type Done = std::result::Result<u8, Failure>;

fn paths(args: &mut Vec<String>) -> Result<Paths> {
    let state = take_value(args, "--state-dir").map(PathBuf::from);
    let sockets = take_value(args, "--socket-dir").map(PathBuf::from);
    Paths::resolve(state, sockets)
}

fn no_more(args: &[String]) -> std::result::Result<(), Failure> {
    args.first().map_or(Ok(()), |extra| Err(Failure::Usage(format!("unexpected '{extra}'"))))
}

/// The line `pledge serve` prints when a directory was given: the options every command needs then.
fn directories_line(paths: &Paths) -> String {
    format!(
        "pledge: use these directories with every command: --state-dir {} --socket-dir {}",
        paths.state.display(),
        paths.sockets.display()
    )
}

fn serve_verb(mut args: Vec<String>) -> Done {
    let given = args.iter().any(|a| a == "--state-dir" || a == "--socket-dir");
    let paths = paths(&mut args)?;
    if given {
        eprintln!("{}", directories_line(&paths));
    }
    let mut known_hosts: Vec<PathBuf> =
        take_values(&mut args, "--known-hosts").into_iter().map(PathBuf::from).collect();
    if known_hosts.is_empty() {
        known_hosts = serve::default_known_hosts();
    }
    no_more(&args)?;
    let holder_program = std::env::current_exe().map_err(Error::io("finding the pledge program"))?;
    // The programs config.json names are root's, and no option or variable says otherwise.
    let program_owner = serve::Owner::Root;
    serve::run(ServeConfig {
        paths,
        holder_program,
        known_hosts,
        dialogs: Arc::new(Terminal::stdio()),
        program_owner,
    })?;
    Ok(0)
}

fn holder_verb(mut args: Vec<String>) -> Done {
    let dir = take_value(&mut args, "--keys-dir").ok_or_else(|| Failure::Usage("--keys-dir is needed".into()))?;
    no_more(&args)?;
    // Before a key is touched (`doc/holder-protocol.md`, section 2).
    let connection =
        accept_on_stdin().map_err(|e| Failure::Usage(format!("standard input is no listening socket: {e}")))?;
    let replies = connection.try_clone().map_err(|e| Failure::Failed(format!("the connection: {e}")))?;
    let store = KeyStore::open(&PathBuf::from(dir))?;
    serve_holder(store, connection, replies)?;
    Ok(0)
}

fn setup_verb(mut args: Vec<String>) -> Done {
    let paths = paths(&mut args)?;
    match args.as_slice() {
        [bundle] if !bundle.starts_with('-') => setup_client::run(&paths, Path::new(bundle)),
        // Never echoed: what stands here may be the code, typed where it does not belong.
        _ => Err(Failure::Usage("setup BUNDLE; the one-time code is asked for, it is no argument".into())),
    }
}

fn status_verb(mut args: Vec<String>) -> Done {
    let paths = paths(&mut args)?;
    let json_out = take_value(&mut args, "--format").as_deref() == Some("json");
    no_more(&args)?;
    let mut control = client(&paths)?;
    let mut data = control.call("status", json!({}))?;
    data["services"] = known_services(&mut control)?.into();
    if json_out {
        println!("{}", outside::json(&data));
    } else {
        print!("{}", status::text(&data));
    }
    Ok(0)
}

/// The services pledge knows, page by page: all of them may not fit one line of the socket.
pub(crate) fn known_services(control: &mut Client) -> std::result::Result<Vec<Value>, ClientError> {
    let mut services = Vec::new();
    let mut after = Value::Null;
    loop {
        let page = control.call("services.list", json!({"after": after}))?;
        let found = page["services"].as_array().cloned().unwrap_or_default();
        let Some(last) = found.last() else { return Ok(services) };
        after = json!({"host": last["host"], "name": last["name"]});
        services.extend(found);
        if page["more"] != true {
            return Ok(services);
        }
    }
}

/// The delegations, page by page: all of them may not fit one line of the socket. The answer is one document.
fn known_agents(control: &mut Client) -> std::result::Result<Value, ClientError> {
    let mut delegations: Vec<Value> = Vec::new();
    let mut broker_as_of = Value::Null;
    let mut after = Value::Null;
    loop {
        let page = control.call("agents.list", json!({"after": after}))?;
        if delegations.is_empty() {
            broker_as_of = page["broker_as_of"].clone();
        }
        let found = page["delegations"].as_array().cloned().unwrap_or_default();
        let Some(last) = found.last() else { break };
        after = last["delegation"].clone();
        delegations.extend(found);
        if page["more"] != true {
            break;
        }
    }
    Ok(json!({"delegations": delegations, "broker_as_of": broker_as_of}))
}

pub(crate) fn client(paths: &Paths) -> std::result::Result<Client, Failure> {
    let socket = paths.control_socket();
    Client::connect(&socket).map_err(|error| match error {
        ClientError::Io(e) if is_no_answer(&e) => Failure::Failed(not_running(&socket)),
        other => other.into(),
    })
}

fn is_no_answer(e: &io::Error) -> bool {
    e.kind() == io::ErrorKind::NotFound || e.kind() == io::ErrorKind::ConnectionRefused
}

/// The refusal when nothing answers: it names the socket that was asked.
fn not_running(socket: &Path) -> String {
    format!("pledge serve is not running (no answer on {})", socket.display())
}

/// What `pledge keys list` says below a list with a key that is not pledge's own.
pub const NOT_OWN_LEGEND: &str = "pledge: `not-own` is a key the key holder lists and pledge did not make: it is never used and never named to a site. `pledge keys retire FINGERPRINT` deletes it.";

/// The lines of `pledge keys list`. For each key one line as before: its purpose, its fingerprint, its public line
/// (what reads the list by its columns goes on reading it). Under it, indented: whether the key asks the person at
/// every signature (`presence`) or not (`none`), and how it stands (`usable`, `ended`: the key holder no longer
/// signs with it, `not-own`: pledge did not make it).
#[must_use]
pub(crate) fn keys_text(data: &Value) -> String {
    let mut text = String::new();
    for key in data["keys"].as_array().into_iter().flatten() {
        let show = |name: &str| outside::text(key[name].as_str().unwrap_or(""));
        let stands = match (key["own"] == false, key["ended"] == true) {
            (true, _) => "not-own",
            (false, true) => "ended",
            (false, false) => "usable",
        };
        text.push_str(&format!("{:<7} {}  {}\n", show("purpose"), show("fingerprint"), show("public")));
        text.push_str(&format!("        {}, {stands}\n", show("protection")));
    }
    if data["vpn"].is_object() {
        text.push_str(&crate::vpn_retire::line(&data["vpn"]));
    }
    text
}

fn vpn_verb(mut args: Vec<String>) -> Done {
    let paths = paths(&mut args)?;
    let mut words = args.iter().map(String::as_str);
    match (words.next(), words.next(), words.next()) {
        (Some("profile"), None, None) => {
            let done = client(&paths)?.call("vpn.profile", json!({}))?;
            for line in done["told"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                eprintln!("pledge: {}", outside::text(line));
            }
            Ok(0)
        }
        (Some("take"), Some(file), None) if !file.starts_with('-') => {
            crate::vpn_take::run(&mut client(&paths)?, Path::new(file), &mut io::stdout(), &mut io::stderr())
        }
        _ => Err(Failure::Usage("vpn take FILE | profile".into())),
    }
}

fn keys_verb(mut args: Vec<String>) -> Done {
    let paths = paths(&mut args)?;
    let json_out = take_value(&mut args, "--format").as_deref() == Some("json");
    let key_type = take_value(&mut args, "--type");
    let (program, user, host_key) =
        (take_value(&mut args, "--program"), take_value(&mut args, "--user"), take_value(&mut args, "--host-key"));
    let mut words = args.iter().map(String::as_str);
    match (words.next(), words.next(), words.next()) {
        (Some("list"), None, None) => {
            let data = client(&paths)?.call("keys.list", json!({}))?;
            if json_out {
                println!("{}", outside::json(&data));
            } else {
                print!("{}", keys_text(&data));
                if data["keys"].as_array().into_iter().flatten().any(|key| key["own"] == false) {
                    eprintln!("{NOT_OWN_LEGEND}");
                }
            }
            Ok(0)
        }
        (
            Some("create"),
            Some(purpose @ ("shared" | "bound" | "confirmed" | "automatic" | "delegation" | "connection")),
            None,
        ) => {
            let mut create = json!({"purpose": purpose});
            for (name, value) in [("key_type", key_type), ("program", program), ("user", user), ("host_key", host_key)]
            {
                if let Some(value) = value {
                    create[name] = Value::String(value);
                }
            }
            let data = client(&paths)?.call("keys.create", create)?;
            println!("{}", data["public"].as_str().map(outside::text).unwrap_or_default());
            Ok(0)
        }
        (Some("retire"), Some("vpn"), None) => {
            let done = client(&paths)?.call("vpn.retire", json!({}))?;
            for line in crate::vpn_retire::told(&done) {
                eprintln!("pledge: {line}");
            }
            Ok(0)
        }
        (Some("retire"), Some(fingerprint), None) => {
            client(&paths)?.call("keys.retire", json!({"fingerprint": fingerprint}))?;
            Ok(0)
        }
        _ => Err(Failure::Usage("keys list | create shared|bound ... | retire FINGERPRINT|vpn".into())),
    }
}

fn programs_verb(mut args: Vec<String>) -> Done {
    let paths = paths(&mut args)?;
    let json_out = take_value(&mut args, "--format").as_deref() == Some("json");
    let mut words = args.iter().map(String::as_str);
    match (words.next(), words.next(), words.next()) {
        (Some("list"), None, None) => {
            let data = client(&paths)?.call("programs.list", json!({}))?;
            if json_out {
                println!("{}", outside::json(&data));
            } else {
                for entry in data["programs"].as_array().into_iter().flatten() {
                    println!(
                        "{:<8} {}",
                        entry["state"].as_str().unwrap_or("?"),
                        outside::text(entry["program"].as_str().unwrap_or(""))
                    );
                }
            }
            Ok(0)
        }
        // What widens is confirmed in the dialog of pledge serve; the command line asks nothing.
        (Some(command @ ("admit" | "block" | "forget")), Some(program), None) => {
            let mut args = json!({"program": program});
            if command == "admit" {
                args["scope"] = json!("generally");
            }
            client(&paths)?.call(&format!("programs.{command}"), args)?;
            Ok(0)
        }
        _ => Err(Failure::Usage("programs list | admit PROGRAM | block PROGRAM | forget PROGRAM".into())),
    }
}

/// The uid of the connecting account of `service.sock`, as the record holds it.
fn peer_uid(entry: &Value) -> Option<String> {
    entry["peer"]["uid"].as_u64().map(|uid| uid.to_string())
}

/// One line of `pledge history` for an entry.
#[must_use]
pub(crate) fn history_line(entry: &Value) -> String {
    let text = |name: &str| entry[name].as_str().map(outside::text);
    let mut line =
        format!("{} #{} {}", text("time").unwrap_or_default(), entry["seq"], text("type").unwrap_or_default());
    let mut add = |label: &str, value: Option<String>| {
        if let Some(value) = value {
            line.push_str(&format!(" {label}{value}"));
        }
    };
    match entry["type"].as_str() {
        Some("signing-request") => {
            add("", text("result"));
            add("(", text("reason").map(|r| format!("{r})")));
            add("program=", text("program").or_else(|| text("program_hash")));
            add("", text("use"));
            add("user=", text("user"));
            add("host=", text("host").or_else(|| text("host_fingerprint")));
            add("namespace=", text("namespace"));
            add("key=", text("key_fingerprint"));
        }
        Some("received") => {
            add("", Some("received".to_owned()));
            add("person=", text("person"));
            add("agent=", text("delegation"));
            add("call=", text("call"));
            add("action=", text("action"));
            add("peer-uid=", peer_uid(entry));
        }
        Some("request") => {
            add("", text("result"));
            add("(", text("reason").map(|r| format!("{r})")));
            add("why=", text("why"));
            add("mode=", text("mode"));
            add("peer-uid=", peer_uid(entry));
            add("person=", text("person"));
            add("agent=", text("delegation"));
            add("call=", text("call"));
            add("action=", text("action"));
            add("narrowed=", text("narrowed"));
            add("key=", text("key"));
            add("last-entry-before-start=", text("last_entry_before_start"));
        }
        Some("event") => {
            add("", text("event"));
            for name in [
                "site",
                "person",
                "program",
                "purpose",
                "key_fingerprint",
                "count",
                "delegation",
                "by",
                "broker",
                "host",
                "name",
                "url",
                "code",
                "tag",
                "why",
            ] {
                add(&format!("{name}="), text(name));
            }
        }
        _ => {}
    }
    line
}

/// `open,none,none`: exposure, damage, disruption.
fn ceiling_words(text: &str) -> std::result::Result<Value, Failure> {
    let parts: Vec<&str> = text.split(',').collect();
    match parts.as_slice() {
        [exposure, damage, disruption] => Ok(json!({"exposure": exposure, "damage": damage, "disruption": disruption})),
        _ => Err(Failure::Usage("a ceiling is three words: exposure,damage,disruption (open|internal|secret, none|recoverable|lasting, none|brief|outage)".into())),
    }
}

/// `8h`, `30m`, `90s` or a number of seconds.
fn seconds(text: &str) -> std::result::Result<u64, Failure> {
    let (number, unit) = match text.chars().last() {
        Some('h') => (&text[..text.len() - 1], 3600),
        Some('m') => (&text[..text.len() - 1], 60),
        Some('s') => (&text[..text.len() - 1], 1),
        _ => (text, 1),
    };
    number
        .parse::<u64>()
        .ok()
        .and_then(|n| n.checked_mul(unit))
        .ok_or_else(|| Failure::Usage(format!("'{text}' is not a duration (8h, 30m, 90s or seconds)")))
}

/// Where the bundle's services come from.
#[derive(Debug, PartialEq)]
enum Services {
    /// The person's own.
    Own(Vec<Value>),
    /// The site's, which pledge knows from their entries: those named, or with none named all that are good now.
    Site(Vec<String>),
}

/// The services of the bundle: `--service` (repeatable) if given, else those of the person's own `config.json`, else
/// the site's. `--service host/name=url` is the person's own, `--service name@host` one of the site's; not both, since
/// a bundle has one TLS root.
fn bundle_services(config: &Config, options: &[String]) -> std::result::Result<Services, Failure> {
    if options.is_empty() && config.services.is_empty() {
        return Ok(Services::Site(Vec::new()));
    }
    if options.is_empty() {
        let own = config.services.iter().map(|s| json!({"host": s.host, "name": s.name, "url": s.url}));
        return Ok(Services::Own(own.collect()));
    }
    let of_site = options.iter().filter(|text| !text.contains('=') && text.contains('@')).count();
    if of_site == options.len() {
        return Ok(Services::Site(options.to_vec()));
    }
    if of_site > 0 {
        return Err(Failure::Usage("--service: either host/name=url or name@host, not both in one bundle".into()));
    }
    options
        .iter()
        .map(|text| {
            let (service, url) =
                text.split_once('=').ok_or_else(|| Failure::Usage(format!("'{text}': --service host/name=url")))?;
            let (host, name) =
                service.split_once('/').ok_or_else(|| Failure::Usage(format!("'{text}': --service host/name=url")))?;
            // The same rule as the configuration's and `pact`'s: said before anything is issued, never echoing the URL.
            if let Err(rule) = p_act::pact::bundle::check_url(url) {
                return Err(Failure::Usage(format!(
                    "--service {}/{}: the url {rule}",
                    outside::bounded(host, 64),
                    outside::bounded(name, 64)
                )));
            }
            Ok(json!({"host": host, "name": name, "url": url}))
        })
        .collect::<std::result::Result<_, _>>()
        .map(Services::Own)
}

/// The narrowings of `--narrow` and `--narrow-pattern` (both repeatable).
fn narrowing_options(args: &mut Vec<String>) -> std::result::Result<Vec<Asked>, Failure> {
    let mut all = Vec::new();
    for (option, form) in [("--narrow", Form::Exact), ("--narrow-pattern", Form::Pattern)] {
        for text in take_values(args, option) {
            let usage = || Failure::Usage(format!("{option} [name@host/]tool.position=value"));
            all.push(Asked::parse(&text, form).ok_or_else(usage)?);
        }
    }
    Ok(all)
}

/// What a refusal of `agents.start` that is about the services or narrowings means for the person.
fn start_refused(error: ClientError) -> Failure {
    let ClientError::Refused(code) = error else { return error.into() };
    Failure::Refused(match code.as_str() {
        "no-services" => "no services: pledge knows none of the site that is good now (`pledge status`), and neither config.json nor --service host/name=url names one; an agent would have nowhere to send its calls".into(),
        "unknown-service" => "a service named with --service name@host is none that pledge knows from the site, or its entry is not good now: `pledge status` lists them. Nothing was issued".into(),
        "narrowing-service" => "a narrowing names its service as --narrow name@host/tool.position=value where the agent is for more than one, and only a service the agent is for. Nothing was issued".into(),
        "narrowing-not-offered" => "a narrowing is only for a position that the verified entry of a service of the site marks narrowable; a service named by URL (--service host/name=url, or config.json's services) takes none. After a start of pledge the entry has to have come from the broker again. Nothing was issued".into(),
        "bad-pattern" => "a pattern of --narrow-pattern does not compile under the engine's limits; `pledge serve` says which one and why. Nothing was issued".into(),
        "narrowings-too-large" => "the narrowings are too large for `pledge agents list` to show the delegation: narrow less, or with shorter values. Nothing was issued".into(),
        "too-many-services" => format!("more services than a bundle takes ({}, and its size): name those the agent is for with --service name@host. Nothing was issued", crate::known_services::MAX_OFFERED),
        _ => code,
    })
}

fn agents_verb(mut args: Vec<String>) -> Done {
    let paths = paths(&mut args)?;
    let json_out = take_value(&mut args, "--format").as_deref() == Some("json");
    let (groups, automatic, ask) =
        (take_value(&mut args, "--groups"), take_value(&mut args, "--automatic"), take_value(&mut args, "--ask"));
    let (valid, label, output) =
        (take_value(&mut args, "--valid"), take_value(&mut args, "--label"), take_value(&mut args, "--output"));
    let (tls_root, deadline) = (take_value(&mut args, "--tls-root"), take_value(&mut args, "--deadline"));
    let service_options = take_values(&mut args, "--service");
    let narrow = narrowing_options(&mut args)?;
    let mut words = args.iter().map(String::as_str);
    match (words.next(), words.next(), words.next()) {
        (Some("start"), None, None) => {
            let config = Config::load(&paths.state.join("config.json"))?;
            let services = bundle_services(&config, &service_options)?;
            // A bundle holds a private key: it is never written to a terminal.
            // SAFETY: isatty only reads the descriptor's type.
            if output.is_none() && unsafe { libc::isatty(1) } == 1 {
                return Err(Failure::Refused(
                    "the bundle holds a private key: it is not written to a terminal (use --output FILE, or a pipe)"
                        .into(),
                ));
            }
            let mut start = json!({
                "groups": groups.map_or_else(Vec::new, |g| g.split(',').filter(|g| !g.is_empty()).map(str::to_owned).collect()),
            });
            match services {
                Services::Own(own) => {
                    start["services"] = own.into();
                    if let Some(file) = tls_root {
                        start["tls_root"] =
                            json!(std::fs::read_to_string(&file).map_err(|e| Failure::Failed(format!("{file}: {e}")))?);
                    } else if let Some(root) = &config.tls_root {
                        start["tls_root"] = json!(root);
                    }
                }
                Services::Site(named) => {
                    if tls_root.is_some() {
                        return Err(Failure::Usage(
                            "--tls-root: the services are the site's, and their TLS root is the broker's".into(),
                        ));
                    }
                    start["entries"] = json!(named);
                }
            }
            if let Some(text) = deadline.or_else(|| config.deadline_seconds.map(|d| d.to_string())) {
                start["deadline_seconds"] =
                    json!(text.parse::<u32>().map_err(|_| Failure::Usage("--deadline is a number of seconds".into()))?);
            }
            if let Some(text) = automatic {
                start["automatic_ceiling"] = ceiling_words(&text)?;
            }
            if let Some(text) = ask {
                start["ask_ceiling"] = ceiling_words(&text)?;
            }
            if let Some(text) = valid {
                start["valid_seconds"] = json!(seconds(&text)?);
            }
            if let Some(label) = label {
                start["label"] = json!(label);
            }
            if !narrow.is_empty() {
                start["narrow"] = json!(narrow);
            }
            let mut control = client(&paths)?;
            let data = control.call("agents.start", start).map_err(start_refused)?;
            let id = data["delegation"].as_str().unwrap_or_default().to_owned();
            match deliver(&data, output.as_deref()) {
                Ok(()) => {
                    control.call("agents.delivered", json!({"delegation": id}))?;
                    eprintln!("pledge: delegation {id} valid until {}", data["valid_until"].as_str().unwrap_or("?"));
                    Ok(0)
                }
                Err(message) => {
                    let _ = control.call("agents.failed", json!({"delegation": id}));
                    Err(Failure::Failed(format!("{message}; the delegation {id} never existed")))
                }
            }
        }
        (Some("list"), None, None) => {
            let data = known_agents(&mut client(&paths)?)?;
            if json_out {
                println!("{}", outside::json(&data));
            } else {
                for d in data["delegations"].as_array().into_iter().flatten() {
                    let show = |name: &str| outside::text(d[name].as_str().unwrap_or("-"));
                    let services: Vec<crate::delegations::DelegatedService> =
                        serde_json::from_value(d["services"].clone()).unwrap_or_default();
                    let services = if services.is_empty() {
                        "none".to_owned()
                    } else {
                        outside::text(&crate::delegations::services_words(&services))
                    };
                    let mark = if d["changed_outside"] == true {
                        "  CHANGED outside pledge: requests under a changed entry are refused"
                    } else if d["issue_again"] == true {
                        "  issued by an earlier pledge, so its requests are refused: start the agent again"
                    } else {
                        ""
                    };
                    println!(
                        "{:<9} {}  until {}  groups {}  last asked {}  services {services}{mark}",
                        show("state"),
                        show("delegation"),
                        show("valid_until"),
                        d["groups"],
                        show("last_asked")
                    );
                    let narrowings: Vec<Narrowing> =
                        serde_json::from_value(d["narrowings"].clone()).unwrap_or_default();
                    for narrowing in narrowings {
                        println!("          narrowed: {}", narrowing.words());
                    }
                }
                // What pledge keeps of the broker's word (restrictions, groups) is as old as that standing; shown, never decided on.
                // The JSON form carries it as `broker_as_of`.
                if let Some(at) = data["broker_as_of"].as_str() {
                    println!("broker restrictions as of {}", outside::text(at));
                }
            }
            Ok(0)
        }
        (Some("withdraw"), Some(id), None) => {
            client(&paths)?.call("agents.withdraw", json!({"delegation": id}))?;
            Ok(0)
        }
        _ => Err(Failure::Usage("agents start ... | list | withdraw ID".into())),
    }
}

/// Writes the bundle, once, from one buffer: to a new file only the person can
/// read, or to standard output (never a terminal: checked before). Any error
/// means it did not (all) arrive.
fn deliver(data: &Value, output: Option<&str>) -> std::result::Result<(), String> {
    use base64::Engine as _;
    let mut bundle = base64::engine::general_purpose::STANDARD
        .decode(data["bundle"].as_str().unwrap_or(""))
        .map_err(|_| "the reply has no valid bundle".to_owned())?;
    let result = match output {
        Some(path) => {
            use std::os::unix::fs::OpenOptionsExt;
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(path)
                .map_err(|e| format!("{path}: {e}"))?;
            // Exactly 0600 whatever the umask (a umask of 0177 would leave 0400) and whatever a directory's
            // default ACL put in the group bits (on Linux the ACL mask is set by this chmod too).
            if let Err(e) = file.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(0o600)) {
                let _ = std::fs::remove_file(path);
                return Err(format!("{path}: {e}"));
            }
            file.write_all(&bundle).and_then(|()| file.sync_all()).map_err(|e| {
                let _ = std::fs::remove_file(path);
                format!("{path}: {e}")
            })
        }
        None => {
            let mut out = io::stdout().lock();
            out.write_all(&bundle).and_then(|()| out.flush()).map_err(|e| format!("writing the bundle: {e}"))
        }
    };
    bundle.fill(0);
    result
}

/// A number of seconds in words: `1h 2m 3s`.
pub(crate) fn duration_words(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (h, m, s) = (seconds / 3600, seconds % 3600 / 60, seconds % 60);
    let mut parts = Vec::new();
    if h > 0 {
        parts.push(format!("{h}h"));
    }
    if m > 0 {
        parts.push(format!("{m}m"));
    }
    if s > 0 || parts.is_empty() {
        parts.push(format!("{s}s"));
    }
    parts.join(" ")
}

fn record_line(record: &Path) -> String {
    format!("pledge: reading the record {}", record.display())
}

fn no_record_line(record: &Path) -> String {
    format!(
        "pledge: there is no record file {}: nothing was recorded here, so there is nothing to verify",
        record.display()
    )
}

fn verified_line(entries: usize) -> String {
    format!("pledge: the record verified: {entries} entries, the chain is unbroken")
}

pub(crate) fn history_verb(mut args: Vec<String>) -> Done {
    let paths = paths(&mut args)?;
    let json_out = take_value(&mut args, "--format").as_deref() == Some("json");
    let (entry_type, result) = (take_value(&mut args, "--type"), take_value(&mut args, "--result"));
    let verify = take_switch(&mut args, "--verify");
    no_more(&args)?;
    let record = paths.record();
    eprintln!("{}", record_line(&record));
    let missing = matches!(std::fs::metadata(&record), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    let report = read_and_verify(&record)?;
    if missing {
        eprintln!("{}", no_record_line(&record));
    }
    if let Some(seq) = report.starts_at {
        eprintln!("pledge: earlier entries were removed; the record starts at #{seq}");
    }
    for entry in &report.entries {
        let went_back = entry["seq"].as_u64().is_some_and(|seq| report.clock_back.iter().any(|c| c.seq == seq));
        if entry_type.as_deref().is_some_and(|t| entry["type"] != t)
            || result.as_deref().is_some_and(|r| entry["result"] != r)
        {
            continue;
        }
        if json_out {
            println!("{}", outside::json(entry));
        } else {
            // An entry written after the clock went back shows its time as written, with a mark.
            println!("{}{}", history_line(entry), if went_back { "  [clock went back]" } else { "" });
        }
    }
    if !json_out {
        eprintln!("{HISTORY_LEGEND}");
    }
    for broken in &report.breaks {
        eprintln!("pledge: the record breaks at line {}: {}", broken.line, outside::bounded(&broken.problem, 200));
    }
    // Notices do not fail the verification: the order of the record is `seq` and `prev`, not the time.
    if !report.clock_back.is_empty() {
        eprintln!("pledge: notices (they do not fail the verification):");
        for back in &report.clock_back {
            eprintln!("pledge: the clock went back by {} at entry {}", duration_words(back.seconds), back.seq);
        }
    }
    if verify && !missing && report.breaks.is_empty() {
        eprintln!("{}", verified_line(report.entries.len()));
    }
    Ok(if verify && !report.breaks.is_empty() { 3 } else { 0 })
}

#[cfg(test)]
mod tests {
    /// Run by the next test in a child process whose umask is 0177 (it would leave 0400 without the chmod).
    #[test]
    fn child_of_the_forced_umask_test() {
        let Some(path) = std::env::var_os("PLEDGE_DELIVER_CHILD") else { return };
        // SAFETY: umask has no preconditions; this child process only runs this test.
        unsafe { libc::umask(0o177) };
        deliver(&json!({"bundle": "AAEC"}), path.to_str()).expect("written");
    }

    #[test]
    fn a_bundle_is_0600_even_where_the_umask_would_leave_0400() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = crate::testing::TestDir::new("deliver-umask");
        let path = dir.path().join("bundle");
        let status = std::process::Command::new(std::env::current_exe().expect("exe"))
            .args(["--exact", "cli::tests::child_of_the_forced_umask_test", "--test-threads=1"])
            .env("PLEDGE_DELIVER_CHILD", &path)
            .status()
            .expect("child");
        assert!(status.success());
        assert_eq!(std::fs::metadata(&path).expect("written").mode() & 0o7777, 0o600);
    }

    #[test]
    fn a_bundle_file_is_exactly_0600_owned_by_the_person_and_never_replaces_a_file() {
        use std::os::unix::fs::MetadataExt as _;
        let dir = crate::testing::TestDir::new("deliver");
        let path = dir.path().join("bundle");
        let data = json!({"bundle": "AAEC"});
        deliver(&data, path.to_str()).expect("written");
        let meta = std::fs::metadata(&path).expect("meta");
        assert_eq!(meta.mode() & 0o7777, 0o600, "whatever the umask the test runs under");
        assert_eq!(meta.uid(), crate::approvals_tests::own_uid_for_tests());
        assert_eq!(std::fs::read(&path).expect("read"), [0, 1, 2]);
        // A file that is there is never written into, nor its mode changed.
        std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).expect("chmod");
        assert!(deliver(&data, path.to_str()).is_err());
        assert_eq!(std::fs::metadata(&path).expect("meta").mode() & 0o7777, 0o644);
    }

    use super::*;

    #[test]
    fn the_lines_name_the_directories_the_socket_and_the_record() {
        let dir = crate::testing::TestDir::new("cli-lines");
        let paths = Paths { state: dir.path().join("state"), sockets: dir.path().join("sock") };
        let line = directories_line(&paths);
        assert!(line.contains(&format!("--state-dir {}", paths.state.display())), "{line}");
        assert!(line.contains(&format!("--socket-dir {}", paths.sockets.display())), "{line}");
        let Err(Failure::Failed(refusal)) = client(&paths) else { panic!("no serve is running here") };
        assert!(refusal.contains(&paths.control_socket().display().to_string()), "{refusal}");
        assert!(record_line(&paths.record()).contains(&paths.record().display().to_string()));
        assert!(verified_line(3).contains("verified"));
        let none = no_record_line(&paths.record());
        assert!(none.contains(&paths.record().display().to_string()) && !none.contains("verified"), "{none}");
    }

    #[test]
    fn a_history_line_names_who_asked_and_what_without_raw_control_characters() {
        let entry = json!({"time":"2026-11-11T15:04:05Z","seq":7,"type":"signing-request","result":"refused","reason":"blocked",
            "program":"/usr/bin/curl\u{1B}[2J","use":"login","user":"jan","host":"a.example"});
        let line = history_line(&entry);
        assert!(line.contains("refused (blocked)"), "{line}");
        assert!(line.contains("program=/usr/bin/curl\\u{1b}[2J"), "{line}");
        assert!(!line.contains('\u{1B}'));
        assert!(line.contains("user=jan host=a.example"), "{line}");
    }

    #[test]
    fn history_says_what_approved_means_and_shows_received_and_lost() {
        assert!(usage().contains("`approved` means this machine signed, not that the action was done"));
        assert!(HISTORY_LEGEND.contains("call's identifier"));
        let received = history_line(
            &json!({"time":"2026-11-11T15:04:05Z","seq":3,"type":"received","call":"c-1","action":"rt procs"}),
        );
        assert!(received.contains("received") && received.contains("call=c-1"), "{received}");
        let lost = history_line(
            &json!({"time":"2026-11-11T15:04:05Z","seq":9,"type":"request","result":"lost","last_entry_before_start":"2026-11-11T15:00:00Z"}),
        );
        assert!(lost.contains("lost") && lost.contains("last-entry-before-start=2026-11-11T15:00:00Z"), "{lost}");
    }

    #[test]
    fn the_services_are_the_options_else_the_persons_file_else_the_sites() {
        let own = |host: &str| json!({"host": host, "name": "probe", "url": "http://127.0.0.1/mcp"});
        let empty = Config::default();
        let filled = Config { services: serde_json::from_value(json!([own("a")])).expect("service"), ..empty.clone() };
        let of = |config: &Config, options: &[&str]| {
            bundle_services(config, &options.iter().map(|o| (*o).to_owned()).collect::<Vec<_>>())
        };
        let site = |names: &[&str]| Services::Site(names.iter().map(|n| (*n).to_owned()).collect());
        for (config, options, expected) in [
            (&empty, &[][..], site(&[])),
            (&filled, &[][..], Services::Own(vec![own("a")])),
            (&filled, &["b/probe=http://127.0.0.1/mcp"][..], Services::Own(vec![own("b")])),
            (&filled, &["probe@b"][..], site(&["probe@b"])),
            (&empty, &["probe@b", "other@b"][..], site(&["probe@b", "other@b"])),
        ] {
            assert_eq!(of(config, options).ok(), Some(expected), "{options:?}");
        }
        for (wrong, words) in [
            (&["probe@b", "b/probe=http://127.0.0.1/mcp"][..], "not both in one bundle"),
            (&["b/probe"], "--service host/name=url"),
            (&["probe"], "--service host/name=url"),
            (&["b=x@y"], "--service host/name=url"),
        ] {
            let Err(Failure::Usage(text)) = of(&empty, wrong) else { panic!("{wrong:?}") };
            assert!(text.contains(words), "{wrong:?}: {text}");
        }
    }

    #[test]
    fn a_refusal_about_services_says_what_to_do() {
        for (code, words) in [
            ("no-services", "`pledge status`"),
            ("unknown-service", "`pledge status` lists them"),
            ("too-many-services", "--service name@host"),
            ("presence-denied", "presence-denied"),
        ] {
            let Failure::Refused(text) = start_refused(ClientError::Refused(code.into())) else { panic!("{code}") };
            assert!(text.contains(words) && text.len() < 300, "{text}");
        }
    }

    #[test]
    fn options_are_taken_out_of_the_arguments() {
        let mut args: Vec<String> = ["list", "--state-dir", "/s", "--x"].map(String::from).to_vec();
        assert_eq!(take_value(&mut args, "--state-dir").as_deref(), Some("/s"));
        assert!(take_switch(&mut args, "--x"));
        assert_eq!(args, ["list"]);
        let mut dangling: Vec<String> = vec!["--state-dir".into()];
        assert_eq!(take_value(&mut dangling, "--state-dir"), None);
    }
}
