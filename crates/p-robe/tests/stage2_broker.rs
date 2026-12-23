//! Stage 2, the real parts against each other over TCP and TLS: the real `page` (a site file, `directory.json`, a
//! throwaway approvals CA, the broker's certificate, the approval keys' certificates), the real `pledge serve` signed in to it
//! with the person scripted on its standard input, the real `pact` binary as the agent's client, and between them the
//! service `probe serve` builds from a settings file with `tls_cert`, `tls_key` and the `broker` block (`Form::load`,
//! `BrokerFile::settings`, `Service::open`, the shared TLS listener `serve_async`).
//!
//! What is not the program `probe serve`: the service runs in this process, the verb is run by the dispatcher in process
//! (`InProcess`) instead of `sudo` (`serve::build` names `/usr/bin/sudo`), and the service's log goes to memory instead of
//! syslog. Everything between pact and the dispatcher is the code `probe serve` runs.
//!
//! Every link of the broker's route is TCP: `page` listens on `host:port` only, `pledge` and the service reach the broker
//! by `host:port` only, and the service's listener is an IP address and a port. The test of a withdrawal and a block also
//! has a second service, which asks pledge on `service.sock` and whose `pact` runs in this process. Where no TCP port can be bound this prints SKIPPED and passes;
//! under `PACT_REQUIRE_TCP=1` it fails instead. Needs `ssh-keygen`; builds `pledge`, `page` and `pact` (with `pact-tls`).

mod common;
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};

use common::testguard::{self, HANG_GUARD};
use common::*;
use p_act::Timestamp;
use p_act::pact::Settings;
use p_act::pact::mcp::call_once;
use p_act::sign::{PublicKey, Signer};
use p_age::testing::{PersonSpec, SiteBuilder, TestPki, write_certificate};
use p_ermit::testing::HeldPort;
use p_ledge::setup_code::{SetupCode, Tagged};
use p_robe::config::Form;
use p_robe::pledge::PledgeLink;
use p_robe::runner::InProcess;
use p_robe::service::{ProbeActions, Service, Settings as ServiceSettings};
use p_robe::store::UsedStore;
use serde_json::{Value, json};

const BROKER_NAME: &str = "broker.test";

fn write_mode(path: &Path, text: &str, mode: u32) -> PathBuf {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    path.to_path_buf()
}

/// Certifies `<key>.pub` with the approvals CA as the site's signing step does: its certificate line.
fn certify(ca: &Path, key: &Path, identity: &str, principal: &str) -> String {
    let public = format!("{}.pub", key.display());
    let ca = ca.to_str().unwrap();
    keygen(&["-q", "-s", ca, "-I", identity, "-n", principal, "-V", "20200101Z:20990101Z", "-O", "clear", &public]);
    fs::read_to_string(format!("{}-cert.pub", key.display())).unwrap().trim().to_owned()
}

/// `page serve`, started after `page init`, ready once it says so.
struct Page {
    _child: Reaped,
    _lines: Receiver<String>,
}

impl Page {
    fn start(config: &Path) -> Page {
        let binary = page_binary();
        let init = Command::new(&binary).args(["init", "--config"]).arg(config).output().unwrap();
        assert!(init.status.success(), "page init: {}\n{}", init.status, String::from_utf8_lossy(&init.stderr));
        let (mut child, lines) = spawn_reading(Command::new(&binary).args(["serve", "--config"]).arg(config), &binary);
        wait_for_line(&mut child, &lines, "page: ready", "page serve did not start");
        Page { _child: child, _lines: lines }
    }
}

/// The value of `name=` in a log line of the service.
fn field<'a>(line: &'a str, name: &str) -> &'a str {
    line.split(' ').find_map(|word| word.strip_prefix(&format!("{name}="))).unwrap_or("")
}

/// The broker's log entry for `hash`, waited for: it is written when the request ends at the broker.
fn broker_entry(log: &Path, hash: &str) -> Value {
    testguard::until(&format!("the broker's log entry for {hash} in {}", log.display()), || {
        let text = fs::read_to_string(log).unwrap_or_default();
        // Only lines that have their end: the last one may still be being written.
        let whole = text.split_inclusive('\n').filter(|l| l.ends_with('\n'));
        whole.filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|e| e["request"] == hash)
    })
}

/// The service's log line that ends the call `id`.
fn ended(log: &Mutex<Vec<String>>, id: &str) -> String {
    let lines = log.lock().unwrap();
    lines
        .iter()
        .find(|l| l.starts_with(&format!("call id={id} ")) && l.contains(" outcome="))
        .cloned()
        .unwrap_or_else(|| panic!("the service logged no end for {id}:\n{}", lines.join("\n")))
}

/// pledge's record of the answer to the request `hash`, waited for.
fn recorded(pledge: &Pledge, hash: &str) -> Value {
    testguard::until(&format!("pledge's record of the answer to {hash}"), || {
        pledge.history().into_iter().find(|e| e["type"] == "request" && e["request_hash"] == hash)
    })
}

/// The site of one run: `page`, `pledge serve` signed in to it and the service listening with TLS.
struct Site {
    // The programs and the service first: they are ended before their directory is removed.
    pledge: Pledge,
    _page: Page,
    runtime: Option<tokio::runtime::Runtime>,
    dir: scratch::Scratch,
    /// The broker's port and the service's: this run's until the programs are gone.
    _ports: [HeldPort; 2],
    /// The broker's log.
    page_log: PathBuf,
    /// The service's log.
    log: Arc<Mutex<Vec<String>>>,
    /// The dispatcher's audit log.
    audit: PathBuf,
}

impl Drop for Site {
    fn drop(&mut self) {
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(HANG_GUARD);
        }
    }
}

/// `None`, with SKIPPED said, where no TCP port can be bound.
fn site(name: &str) -> Option<Site> {
    check_build();
    let ports: [HeldPort; 2] = held_ports()?;
    let (broker_port, probe_port) = (ports[0].port(), ports[1].port());
    let dir = dir_for(name);
    let path = |name: &str| dir.join(name);
    let quiet_keygen =
        |name: &str| keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", path(name).to_str().unwrap()]);

    // The host, and the service's key certified by it.
    quiet_keygen("host");
    p_robe::setup::run(&path("host"), HOST, &path("probe")).expect("probe setup");
    let host_line = fs::read_to_string(path("host.pub")).unwrap().trim().to_owned();

    // pledge's four keys, made before a broker is configured (with one, pledge serve needs the connection key to start).
    let mut pledge = Pledge::start_with(&dir, &json!({"person": "jan", "hosts": [{"host": HOST, "key": host_line}]}));
    for purpose in ["delegation", "confirmed", "automatic", "connection"] {
        pledge.answer("y\n");
        pledge.ok(&["keys", "create", purpose]);
    }
    let keys: Value = serde_json::from_str(&pledge.ok(&["keys", "list", "--format", "json"])).unwrap();
    let public = |purpose: &str| {
        let entry = keys["keys"].as_array().unwrap().iter().find(|k| k["purpose"] == purpose).unwrap();
        entry["public"].as_str().unwrap().trim().to_owned()
    };

    // The site: its CA, the broker's key certified as `broker`, the approval keys' certificates in the directory the broker
    // carries them from, the site file and `directory.json`, and one TLS root for the broker and one for the service.
    quiet_keygen("site-ca");
    quiet_keygen("broker");
    certify(&path("site-ca"), &path("broker"), "broker", "broker");
    let certificates = path("certificates");
    for role in ["confirmed", "automatic"] {
        let key = path(&format!("jan-{role}"));
        write_mode(&PathBuf::from(format!("{}.pub", key.display())), &public(role), 0o644);
        write_certificate(
            &certificates,
            "jan",
            role,
            &certify(&path("site-ca"), &key, &format!("jan-{role}"), &format!("jan:{role}")),
        );
    }
    let site_ca_line = fs::read_to_string(path("site-ca.pub")).unwrap().trim().to_owned();
    let site = SiteBuilder::new()
        .person(
            PersonSpec::new("jan")
                .keys(&public("confirmed"), &public("automatic"), &public("delegation"), &public("connection"))
                .groups(&["admins"]),
        )
        .host(HOST, &host_line);
    site.write(&path("site.json")).unwrap();
    site.write_directory(&path("directory.json")).unwrap();
    let (broker_tls, probe_tls) = (TestPki::new(&[BROKER_NAME]), TestPki::new(&["127.0.0.1"]));
    let broker_root = write_mode(&path("broker-root.pem"), &broker_tls.root_pem, 0o644);
    let site_ca = write_mode(&path("site-ca.line"), &format!("{site_ca_line}\n"), 0o644);

    // The broker.
    let state = path("page-state");
    fs::create_dir(&state).unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    let page_log = path("page-log.jsonl");
    let page_config = json!({
        "site": path("site.json"), "listen": [format!("127.0.0.1:{broker_port}")],
        "tls_cert": write_mode(&path("broker-cert.pem"), &broker_tls.server_cert_pem, 0o644),
        "tls_key": write_mode(&path("broker-key.pem"), &broker_tls.server_key_pem, 0o600),
        "broker_key": path("broker"), "state_dir": state, "log": page_log,
        "site_ca": site_ca, "certificates": certificates,
    });
    write_private(&path("page.json"), page_config.to_string().as_bytes());
    let page = Page::start(&path("page.json"));

    // pledge, now with the broker, the service and the service's TLS root; it signs in and takes the standing.
    let probe_url = format!("https://127.0.0.1:{probe_port}/mcp");
    pledge.configure(&json!({
        "person": "jan",
        "hosts": [{"host": HOST, "key": host_line}],
        "services": [{"host": HOST, "name": "probe", "url": probe_url}],
        "tls_root": probe_tls.root_pem,
        "broker": {"address": format!("127.0.0.1:{broker_port}"), "server_name": BROKER_NAME,
                   "tls_root": broker_tls.root_pem, "site_ca": site_ca_line},
    }));
    pledge.restart(&dir);
    pledge.wait_for_event("standing-accepted");

    // The service, from its settings file in the broker form, listening with TLS.
    fs::create_dir(path("locks")).unwrap();
    let probe_config = json!({
        "host": HOST, "service_key": path("probe/service-key"), "used_dir": path("used"),
        "listen": format!("127.0.0.1:{probe_port}"),
        "tls_cert": write_mode(&path("probe-cert.pem"), &probe_tls.server_cert_pem, 0o644),
        "tls_key": write_mode(&path("probe-key.pem"), &probe_tls.server_key_pem, 0o600),
        "broker": {"address": format!("127.0.0.1:{broker_port}"), "server_name": BROKER_NAME,
                   "tls_root": broker_root, "site_ca": site_ca},
    });
    write_private(&path("probe.json"), probe_config.to_string().as_bytes());
    let Form::Broker(file) = Form::load(&path("probe.json")).expect("probe's settings") else {
        panic!("the broker form")
    };
    let settings = file.settings(HOST.into()).expect("the broker form's settings");
    let listener = file.http_settings().expect("the listener's settings");
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&log);
    let audit = path("dispatcher.log");
    let runner = InProcess { audit_file: audit.clone(), lock_dir: path("locks"), user: "probe".into(), before: None };
    let service = Service::open(
        &settings,
        ProbeActions::new(Box::new(runner)),
        Box::new(move |line| sink.lock().unwrap().push(line.to_string())),
    )
    .expect("the service");
    let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
    let (bound_tx, bound_rx) = std::sync::mpsc::channel();
    let server = runtime.spawn(async move {
        p_robe::http::serve_async(&listener, Arc::new(service), move |address| drop(bound_tx.send(address.to_owned())))
            .await
    });
    if bound_rx.recv_timeout(HANG_GUARD).is_err() {
        panic!("the service's listener did not start: {:?}", runtime.block_on(server));
    }

    Some(Site { pledge, _page: page, runtime: Some(runtime), dir, _ports: ports, page_log, log, audit })
}

#[test]
fn through_the_real_broker_an_approved_call_is_performed_once_as_approved_and_a_declined_one_not_at_all() {
    let Some(mut site) = site("broker") else { return };
    let Site { pledge, dir, log, audit, page_log, .. } = &mut site;

    let (bundle, _) = pledge.start_agent(dir, "bundle");
    let ran = |id: &str| -> Vec<String> {
        let text = fs::read_to_string(&*audit).unwrap_or_default();
        text.lines().filter(|l| l.contains(&format!("call={id}"))).map(str::to_owned).collect()
    };
    // Approved: the person says yes (and yes to the presence check); the verb runs once, with what was approved.
    pledge.answer("y\ny\n");
    let approved = told(&pact_call(&bundle, "test_peak", &json!({"host": HOST, "params": ["via=broker"]})));
    assert!(is(&approved, "done", None), "{approved:?}\n{}", log.lock().unwrap().join("\n"));
    assert!(approved.rest.concat().contains("via=broker"), "{approved:?}");
    let id = approved.id.clone().expect("pact names the call");
    let line = ended(log, &id);
    assert!(line.contains(" outcome=done ") && line.contains("approval=confirmed"), "{line}");
    let hash = field(&line, "hash").to_owned();
    let runs = ran(&id);
    let started: Vec<&String> = runs.iter().filter(|l| l.starts_with("event=start ")).collect();
    assert_eq!(started.len(), 1, "performed once: {runs:#?}");
    assert!(started[0].contains("verb=peak") && started[0].contains("via=broker"), "{runs:#?}");
    assert!(runs.iter().any(|l| l.starts_with("event=done ")), "{runs:#?}");
    let entry = broker_entry(page_log, &hash);
    assert_eq!(
        (&entry["result"], &entry["person"], &entry["host"], &entry["service"]),
        (&json!("approval-returned"), &json!("jan"), &json!(HOST), &json!("probe")),
        "{entry}"
    );
    assert_eq!(recorded(pledge, &hash)["result"], "approved", "pledge's record for {hash}");

    // Declined: nothing is performed, and each part says so under the same request.
    pledge.answer("n\n");
    let declined = told(&pact_call(&bundle, "test_peak", &json!({"host": HOST, "params": ["via=broker-declined"]})));
    assert!(is(&declined, "declined", None), "{declined:?}");
    let declined_id = declined.id.clone().expect("pact names the call");
    let line = ended(log, &declined_id);
    assert!(line.contains(" outcome=declined "), "{line}");
    let declined_hash = field(&line, "hash").to_owned();
    assert!(ran(&declined_id).is_empty(), "nothing ran: {:#?}", ran(&declined_id));
    assert_eq!(broker_entry(page_log, &declined_hash)["result"], "declined");
    assert_eq!(recorded(pledge, &declined_hash)["result"], "declined", "pledge's record for {declined_hash}");
    eprintln!("PASSED: pact, probe's service, page and pledge over TCP and TLS\n{}", log.lock().unwrap().join("\n"));
}

/// Whether pledge holds the key with this fingerprint as blocked, by what it keeps of the broker's word
/// (`broker-state.json`, replaced whole).
fn holds_blocked(pledge: &Pledge, key: &str) -> bool {
    let kept = fs::read(pledge.state.join("broker-state.json")).expect("pledge keeps the broker's word");
    let kept: Value = serde_json::from_slice(&kept).expect("one document");
    kept["blocked_keys"].as_array().is_some_and(|keys| keys.iter().any(|k| k == key))
}

/// `page block` or `page unblock` of one key, as an administrator types it, and pledge has taken that change from the
/// standing it is sent.
fn administrator(pledge: &Pledge, config: &Path, verb: &str, key: &str) {
    let out = Command::new(page_binary()).args([verb, "--key", key, "--config"]).arg(config).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && said.starts_with(&format!("{verb}ed and stored")),
        "page {verb}: {}\n{said}{}",
        out.status,
        String::from_utf8_lossy(&out.stderr)
    );
    let blocked = verb == "block";
    testguard::holds(&format!("pledge to take the change of page {verb}"), || holds_blocked(pledge, key) == blocked);
}

/// Makes a call, waits until its dialog is on screen, runs `restrict`, waits until pledge has closed the dialog without
/// anybody answering it, and returns what the agent was told.
fn restricted_while_it_waits(pledge: &Pledge, call: impl FnOnce() -> Told + Send, restrict: impl FnOnce()) -> Told {
    pledge.drain();
    std::thread::scope(|scope| {
        let asking = scope.spawn(call);
        pledge.wait_for("action:");
        restrict();
        pledge.wait_for("[closed]");
        testguard::holds("the answer to the agent", || asking.is_finished());
        asking.join().unwrap()
    })
}

/// A request reaches pledge two ways, and each is shown. Passed on by `page`, the broker refuses what it holds by its
/// own rules and pledge closes the dialog. On `service.sock` the broker never sees the request: the refusal is pledge's
/// own, also for a block that `page` sends it.
#[test]
fn a_withdrawal_or_a_block_while_a_request_waits_closes_the_dialog_and_nothing_is_signed() {
    let Some(mut site) = site("withdrawn") else { return };
    let Site { pledge, dir, log, audit, page_log, .. } = &mut site;
    let page_config = dir.join("page.json");
    let keys = pledge.document(&["keys", "list", "--format", "json"]);
    let key = |purpose: &str| {
        let entry = keys["keys"].as_array().unwrap().iter().find(|k| k["purpose"] == purpose).unwrap();
        PublicKey::parse(entry["public"].as_str().unwrap()).unwrap()
    };
    let delegation_key = key("delegation").fingerprint().to_string();

    // A second service, which asks pledge on `service.sock`, as probe's does where the site has no broker.
    let local_log = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&local_log);
    let local_audit = dir.join("local-dispatcher.log");
    let runner =
        InProcess { audit_file: local_audit.clone(), lock_dir: dir.join("locks"), user: "probe".into(), before: None };
    let used = dir.join("local-used");
    fs::create_dir(&used).unwrap();
    let local = Arc::new(Service::new(
        ServiceSettings {
            host: HOST.into(),
            person: "jan".into(),
            confirmed: key("confirmed"),
            automatic: key("automatic"),
            max_waiting: 16,
        },
        Signer::certified(dir.join("probe/service-key")).unwrap(),
        UsedStore::new(used),
        PledgeLink { socket: pledge.sockets.join("service.sock"), uid: unsafe { libc::geteuid() } },
        ProbeActions::new(Box::new(runner)),
        Box::new(move |line| sink.lock().unwrap().push(line.to_string())),
    ));
    let local = Arc::new(InProcessMcp { service: local, posted: Mutex::new(Vec::new()), hold_calls: false.into() });

    // `test peak` is at the top of a scale: pledge asks the person.
    let arguments = json!({"host": HOST, "params": []});
    let through_broker = |bundle: &[u8]| told(&pact_call(bundle, "test_peak", &arguments));
    let on_the_socket = |bundle: &[u8]| {
        let (agent, _) = pact(bundle, &local, Settings::new(120, None));
        told(&call_once(&agent, "test_peak", &arguments))
    };
    // Each is issued before anything is blocked.
    let agents: Vec<(Vec<u8>, String)> = (1..=4).map(|n| pledge.start_agent(dir, &format!("bundle{n}"))).collect();

    // What the service heard, what ran, and what pledge recorded of the request.
    let after = |pledge: &Pledge, told: &Told, log: &Mutex<Vec<String>>, audit: &Path, heard: &[&str]| -> Value {
        assert_eq!(told.outcome, "refused", "{told:?}");
        let id = told.id.as_deref().expect("pact names the call");
        let line = ended(log, id);
        assert!(field(&line, "outcome").starts_with("refused/"), "{line}");
        assert!(heard.contains(&field(&line, "exact")), "{heard:?}: {line}");
        eprintln!("the service heard: {line}");
        let ran = fs::read_to_string(audit).unwrap_or_default();
        assert!(!ran.contains(&format!("call={id}")), "the verb ran: {ran}");
        let entry = recorded(pledge, field(&line, "hash"));
        assert_ne!(entry["result"], "approved", "{entry}");
        eprintln!("pledge recorded: {} {}", entry["result"], entry["reason"]);
        entry
    };
    let refused_for = |entry: &Value, reason: &str| {
        assert_eq!((&entry["result"], &entry["reason"]), (&json!("refused"), &json!(reason)), "{entry}");
    };

    // 1. Passed on by the broker, and the person withdraws. The broker's refusal and pledge's race to the service.
    let (bundle, id) = &agents[0];
    let heard = restricted_while_it_waits(
        pledge,
        || through_broker(bundle),
        || {
            pledge.ok(&["agents", "withdraw", id]);
        },
    );
    let entry = after(pledge, &heard, log, audit, &["pledge:delegation-withdrawn", "broker:delegation"]);
    refused_for(&entry, "delegation-withdrawn");
    let hash = entry["request_hash"].as_str().unwrap();
    assert_ne!(broker_entry(page_log, hash)["result"], "approval-returned");

    // 2. On service.sock, and the person withdraws.
    let (bundle, id) = &agents[1];
    let heard = restricted_while_it_waits(
        pledge,
        || on_the_socket(bundle),
        || {
            pledge.ok(&["agents", "withdraw", id]);
        },
    );
    let entry = after(pledge, &heard, &local_log, &local_audit, &["pledge:delegation-withdrawn"]);
    refused_for(&entry, "delegation-withdrawn");

    // 3. On service.sock, and an administrator blocks the delegation key at the broker.
    let (bundle, _) = &agents[2];
    let heard = restricted_while_it_waits(
        pledge,
        || on_the_socket(bundle),
        || {
            administrator(pledge, &page_config, "block", &delegation_key);
        },
    );
    let entry = after(pledge, &heard, &local_log, &local_audit, &["pledge:blocked"]);
    refused_for(&entry, "blocked");
    administrator(pledge, &page_config, "unblock", &delegation_key);

    // 4. Passed on by the broker, and the block: the broker refuses first and takes the request back from pledge, which
    // records that, or the block if its standing was there before the dialog closed.
    let (bundle, _) = &agents[3];
    let heard = restricted_while_it_waits(
        pledge,
        || through_broker(bundle),
        || {
            administrator(pledge, &page_config, "block", &delegation_key);
        },
    );
    let entry = after(pledge, &heard, log, audit, &["broker:delegation"]);
    assert!(entry["result"] == "cancelled" || entry["reason"] == "blocked", "{entry}");
    let hash = entry["request_hash"].as_str().unwrap();
    assert_ne!(broker_entry(page_log, hash)["result"], "approval-returned");
}

/// The invitation a site sends: the example bundle with a VPN, with this run's anchors, sealed under `code`.
fn invitation(code: &SetupCode, broker: (&str, &str), tls_root: &str, approvals_ca: &str, ssh_ca: &str) -> Vec<u8> {
    use base64::Engine as _;
    use base64::engine::general_purpose::STANDARD;
    let envelope: Value = serde_json::from_slice(include_bytes!("../../p-ledge/contrib/eva-lab.pledge")).unwrap();
    let mut doc: Value = serde_json::from_slice(&STANDARD.decode(envelope["doc"].as_str().unwrap()).unwrap()).unwrap();
    doc["expires"] = "2099-01-01T00:00:00Z".into();
    doc["broker"] = json!({"address": broker.0, "server_name": broker.1});
    doc["tls_root"] = tls_root.into();
    doc["approvals_ca"] = approvals_ca.into();
    doc["ssh_ca"] = ssh_ca.into();
    let doc = doc.to_string();
    let mac = code.tag(Tagged::PledgeSetup, doc.as_bytes());
    json!({"doc": STANDARD.encode(&doc), "mac": STANDARD.encode(mac)}).to_string().into_bytes()
}

/// What the broker's own end of a run needs to be ended before its directory goes.
struct Runtime(Option<tokio::runtime::Runtime>);

impl Drop for Runtime {
    fn drop(&mut self) {
        if let Some(runtime) = self.0.take() {
            runtime.shutdown_timeout(HANG_GUARD);
        }
    }
}

/// The join of the person's onboarding and the broker: `pledge setup` from a site bundle with a VPN, keys in files, the
/// request it writes taken by the site as the site project takes it (the tag, then the keys into the site file and their
/// certificates into the broker's directory), the real `page` started on that, pledge signed in without a restart, the
/// service's entry carried to it, and one approval through the broker.
///
/// Stand-ins: the key holder (keys in files, dialogs on a terminal: the SPEC's form for Linux), `claude` (a script that
/// writes its arguments), the site's own program (this test: it reads the request with pledge's own reader, makes the
/// certificates with `ssh-keygen`, and writes the site file with `SiteBuilder`), and the service, which runs in this
/// process and sends its entry with the shared sender (`probe serve` sends none). Not shown: a bundle with `backup`, the
/// VPN certificate's issue and `pledge vpn take`, anything of a Mac.
#[test]
fn a_pledge_set_up_from_a_site_bundle_signs_in_to_its_broker_once_enrolled() {
    use p_act::service::{Approver, BrokerLink, Entrant, EntrySender, EntrySettings, EntryState};
    use p_ermit::pty::{Options, Session};
    use p_ledge::enrolment::Enrolment;

    const CODE: &str = "TEST-CODE-ONLY-2345";
    check_build();
    if !p_ermit::pty::available() {
        assert!(
            std::env::var_os("P_ERMIT_REQUIRE_PTY").is_none_or(|v| v.is_empty() || v == "0"),
            "P_ERMIT_REQUIRE_PTY is set and this environment does not allow opening a pty"
        );
        eprintln!("SKIPPED: this environment does not allow opening a pseudo-terminal");
        return;
    }
    let Some(ports) = held_ports::<2>() else { return };
    let (broker_port, probe_port) = (ports[0].port(), ports[1].port());
    let dir = dir_for("bundle");
    let path = |name: &str| dir.join(name);
    let quiet_keygen =
        |name: &str| keygen(&["-q", "-t", "ed25519", "-N", "", "-C", "", "-f", path(name).to_str().unwrap()]);
    let line = |name: &str| fs::read_to_string(path(&format!("{name}.pub"))).unwrap().trim().to_owned();

    // The site: three CAs of its own (SSH, approvals, TLS), the broker's key certified as `broker`, the host and the
    // service's key under it, the host's certificate by the SSH CA.
    for name in ["ssh-ca", "site-ca", "broker", "host"] {
        quiet_keygen(name);
    }
    certify(&path("site-ca"), &path("broker"), "broker", "broker");
    let host_line = line("host");
    keygen(&[
        "-q",
        "-h",
        "-s",
        path("ssh-ca").to_str().unwrap(),
        "-I",
        "host",
        "-n",
        HOST,
        "-V",
        "20200101Z:20990101Z",
        path("host.pub").to_str().unwrap(),
    ]);
    let host_cert = write_mode(&path("host-cert.pub"), &fs::read_to_string(path("host-cert.pub")).unwrap(), 0o644);
    p_robe::setup::run(&path("host"), HOST, &path("probe")).expect("probe setup");
    // One TLS root for the broker and the service: pledge's bundle has the one.
    let tls = TestPki::new(&[BROKER_NAME, "localhost"]);

    // The person's pledge: `pledge serve` with nothing yet, and `pledge setup` of the bundle on a terminal that does not
    // echo, with a home and a `claude` of the run's own.
    let (state, sockets) = (path("state"), path("run"));
    fs::create_dir_all(&state).unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    let binary = pledge_binary();
    let (child, stdin, lines) = Pledge::spawn(&binary, &dir, &state, &sockets);
    let mut pledge = Pledge { child, stdin, lines, state, sockets, binary };
    let bundle = path("eva-lab.pledge");
    let code = SetupCode::parse(CODE).unwrap();
    let broker_address = format!("127.0.0.1:{broker_port}");
    let site_ca_line = line("site-ca");
    fs::write(
        &bundle,
        invitation(&code, (&broker_address, BROKER_NAME), &tls.root_pem, &site_ca_line, &line("ssh-ca")),
    )
    .unwrap();
    for name in ["home", "bin"] {
        fs::create_dir(path(name)).unwrap();
    }
    p_ermit::spawn::stand_in::write(&path("bin/claude"), "#!/bin/sh\nexit 0\n", 0o700);
    let mut terminal = Session::spawn(
        Options::new(&pledge.binary)
            .args(["setup".as_ref(), bundle.as_os_str(), "--state-dir".as_ref(), pledge.state.as_os_str()])
            .args(["--socket-dir".as_ref(), pledge.sockets.as_os_str()])
            .clear_env()
            .env("PATH", path("bin"))
            .env("HOME", path("home"))
            .echo(true),
    )
    .expect("pty");
    terminal.read_until("One-time code (it is not shown): ", HANG_GUARD).expect("the prompt");
    terminal.type_line(CODE).expect("type");
    terminal.read_until("within 60 seconds", HANG_GUARD).expect("pledge serve asks");
    pledge.answer("y\n");
    let shown = terminal.read_until("work.sock", HANG_GUARD).expect("setup ends");
    assert!(shown.contains("pledge is set up for eva at the site lab."), "{shown}");
    assert_eq!(terminal.wait(HANG_GUARD).expect("ends").code(), Some(0));
    let status = pledge.document(&["status", "--format", "json"]);
    assert_eq!((status["person"].as_str(), status["site"].as_str()), (Some("eva"), Some("lab")));
    assert!(pledge.ok(&["status"]).contains("not connected"));

    // The site takes the request: the tag first, then the keys. Their certificates go to the broker's directory, the keys
    // and the host into the site file.
    let request = fs::read(path("eva-lab.enrolment")).expect("pledge wrote the request beside the bundle");
    let request = Enrolment::open(&request, &code).expect("the request opens under the code");
    assert_eq!((request.site.as_str(), request.person.as_str()), ("lab", "eva"));
    assert!(request.vpn_request.is_some() && request.backup_key.is_none(), "a bundle with a VPN and no backup");
    let keys = &request.keys;
    let certificates = path("certificates");
    for (role, key) in [("confirmed", &keys.confirmed), ("automatic", &keys.automatic)] {
        let file = path(&format!("eva-{role}"));
        write_mode(&PathBuf::from(format!("{}.pub", file.display())), &key.to_string(), 0o644);
        let certified = certify(&path("site-ca"), &file, &format!("eva-{role}"), &format!("eva:{role}"));
        write_certificate(&certificates, "eva", role, &certified);
    }
    let site = SiteBuilder::new()
        .person(
            PersonSpec::new("eva")
                .keys(
                    &keys.confirmed.to_string(),
                    &keys.automatic.to_string(),
                    &keys.delegation.to_string(),
                    &keys.connection.to_string(),
                )
                .groups(&["admins"]),
        )
        .host(HOST, &host_line);
    site.write(&path("site.json")).unwrap();
    site.write_directory(&path("directory.json")).unwrap();

    // The broker, from the bundle's names: the address, the TLS root, the approvals CA.
    let state = path("page-state");
    fs::create_dir(&state).unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o700)).unwrap();
    let page_log = path("page-log.jsonl");
    let page_config = json!({
        "site": path("site.json"), "listen": [broker_address],
        "tls_cert": write_mode(&path("broker-cert.pem"), &tls.server_cert_pem, 0o644),
        "tls_key": write_mode(&path("broker-key.pem"), &tls.server_key_pem, 0o600),
        "broker_key": path("broker"), "state_dir": state, "log": page_log,
        "site_ca": write_mode(&path("site-ca.line"), &format!("{site_ca_line}\n"), 0o644), "certificates": certificates,
    });
    write_private(&path("page.json"), page_config.to_string().as_bytes());
    let _page = Page::start(&path("page.json"));
    // pledge was set up before there was a broker to take it: it signs in now, with no restart.
    pledge.wait_for_event("standing-accepted");

    // The service, in this process, from its settings file in the broker form, with the bundle's names, entering itself.
    fs::create_dir(path("locks")).unwrap();
    let probe_url = format!("https://localhost:{probe_port}/mcp");
    let probe_config = json!({
        "host": HOST, "service_key": path("probe/service-key"), "used_dir": path("used"),
        "listen": format!("127.0.0.1:{probe_port}"),
        "tls_cert": write_mode(&path("probe-cert.pem"), &tls.server_cert_pem, 0o644),
        "tls_key": write_mode(&path("probe-key.pem"), &tls.server_key_pem, 0o600),
        "broker": {"address": broker_address, "server_name": BROKER_NAME,
                   "tls_root": write_mode(&path("broker-root.pem"), &tls.root_pem, 0o644),
                   "site_ca": path("site-ca.line")},
    });
    write_private(&path("probe.json"), probe_config.to_string().as_bytes());
    let Form::Broker(file) = Form::load(&path("probe.json")).expect("probe's settings") else {
        panic!("the broker form")
    };
    let settings = file.settings(HOST.into()).expect("the broker form's settings");
    let listener = file.http_settings().expect("the listener's settings");
    let log = Arc::new(Mutex::new(Vec::<String>::new()));
    let sink = Arc::clone(&log);
    let audit = path("dispatcher.log");
    let runner = InProcess { audit_file: audit.clone(), lock_dir: path("locks"), user: "probe".into(), before: None };
    let service = Service::open(
        &settings,
        ProbeActions::new(Box::new(runner)),
        Box::new(move |line| sink.lock().unwrap().push(line.to_string())),
    )
    .expect("the service");
    let runtime = Runtime(Some(tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap()));
    let (bound_tx, bound_rx) = std::sync::mpsc::channel();
    let server = runtime.0.as_ref().unwrap().spawn(async move {
        p_robe::http::serve_async(&listener, Arc::new(service), move |address| drop(bound_tx.send(address.to_owned())))
            .await
    });
    if bound_rx.recv_timeout(HANG_GUARD).is_err() {
        panic!("the service's listener did not start: {:?}", runtime.0.as_ref().unwrap().block_on(server));
    }
    let Approver::Broker(broker) = settings.approver() else { panic!("the broker form") };
    let entry = EntrySettings::configured(Some(&probe_url), Some(&host_cert)).unwrap().unwrap();
    let mut sender = EntrySender::new(
        Entrant::new(entry, &settings, "probe", &[]),
        BrokerLink::new(broker).expect("the link"),
        &path("used"),
        Box::new(|_: &str| ()),
    );
    testguard::until("the broker to keep the service's entry", || {
        sender.step(Timestamp::now().unwrap());
        matches!(EntryState::read(&path("used")), Some(EntryState::Entered { .. })).then_some(())
    });

    // One approval, through the broker, for an agent whose services are the ones the site's entries name.
    let (agent, _) = pledge.start_agent(&dir, "agent");
    pledge.answer("y\ny\n");
    let approved = told(&pact_call(&agent, "test_peak", &json!({"host": HOST, "params": ["via=bundle"]})));
    assert!(is(&approved, "done", None), "{approved:?}\n{}", log.lock().unwrap().join("\n"));
    let id = approved.id.clone().expect("pact names the call");
    let ended = ended(&log, &id);
    assert!(ended.contains(" outcome=done ") && ended.contains("approval=confirmed"), "{ended}");
    let hash = field(&ended, "hash").to_owned();
    let entry = broker_entry(&page_log, &hash);
    assert_eq!(
        (&entry["result"], &entry["person"], &entry["host"], &entry["service"]),
        (&json!("approval-returned"), &json!("eva"), &json!(HOST), &json!("probe")),
        "{entry}"
    );
    assert_eq!(recorded(&pledge, &hash)["result"], "approved", "pledge's record for {hash}");
    let audited = fs::read_to_string(&audit).unwrap_or_default();
    let started = audited.lines().filter(|l| l.contains(&format!("call={id}")) && l.starts_with("event=start "));
    assert_eq!(started.count(), 1, "performed once: {audited}");
}
