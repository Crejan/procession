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
use p_act::pact::Settings;
use p_act::pact::mcp::call_once;
use p_act::sign::{PublicKey, Signer};
use p_age::testing::{PersonSpec, SiteBuilder, TestPki, write_certificate};
use p_ermit::testing::HeldPort;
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
