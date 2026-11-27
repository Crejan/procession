//! Stage 2, the real parts against each other over TCP and TLS: the real `page` (a site file, `directory.json`, a
//! throwaway site CA, the broker's certificate, the approval keys' certificates), the real `pledge serve` signed in to it
//! with the person scripted on its standard input, the real `pact` binary as the agent's client, and between them the
//! service `probe serve` builds from a settings file with `tls_cert`, `tls_key` and the `broker` block (`Form::load`,
//! `BrokerFile::settings`, `Service::open`, the shared TLS listener `serve_async`).
//!
//! What is not the program `probe serve`: the service runs in this process, the verb is run by the dispatcher in process
//! (`InProcess`) instead of `sudo` (`serve::build` names `/usr/bin/sudo`), and the service's log goes to memory instead of
//! syslog. Everything between pact and the dispatcher is the code `probe serve` runs.
//!
//! Every link is TCP: `page` listens on `host:port` only, `pledge` and the service reach the broker by `host:port` only,
//! and the service's listener is an IP address and a port. Where no TCP port can be bound this prints SKIPPED and passes;
//! under `PACT_REQUIRE_TCP=1` it fails instead. Needs `ssh-keygen`; builds `pledge`, `page` and `pact` (with `pact-tls`).

mod common;
mod scratch;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use common::*;
use p_age::testing::{PersonSpec, SiteBuilder, TestPki, write_certificate};
use p_robe::config::Form;
use p_robe::runner::InProcess;
use p_robe::service::{ProbeActions, Service};
use serde_json::{Value, json};

const BROKER_NAME: &str = "broker.test";
const WAIT: Duration = Duration::from_secs(30);

fn write_mode(path: &Path, text: &str, mode: u32) -> PathBuf {
    fs::write(path, text).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    path.to_path_buf()
}

/// Certifies `<key>.pub` with the site CA as the site's signing step does: its certificate line.
fn certify(ca: &Path, key: &Path, identity: &str, principal: &str) -> String {
    let public = format!("{}.pub", key.display());
    let ca = ca.to_str().unwrap();
    keygen(&["-q", "-s", ca, "-I", identity, "-n", principal, "-V", "20200101Z:20990101Z", "-O", "clear", &public]);
    fs::read_to_string(format!("{}-cert.pub", key.display())).unwrap().trim().to_owned()
}

/// `page serve`, started after `page init`, ready once it says so.
struct Page {
    child: Child,
    _lines: Receiver<String>,
}

impl Page {
    fn start(config: &Path) -> Page {
        let binary = page_binary();
        let init = Command::new(&binary).args(["init", "--config"]).arg(config).output().unwrap();
        assert!(init.status.success(), "page init: {}\n{}", init.status, String::from_utf8_lossy(&init.stderr));
        let (mut child, lines) = spawn_reading(Command::new(&binary).args(["serve", "--config"]).arg(config), &binary);
        wait_for_line(&mut child, &lines, "page: ready", "page serve did not start");
        Page { child, _lines: lines }
    }
}

impl Drop for Page {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// The value of `name=` in a log line of the service.
fn field<'a>(line: &'a str, name: &str) -> &'a str {
    line.split(' ').find_map(|word| word.strip_prefix(&format!("{name}="))).unwrap_or("")
}

/// The broker's log entry for `hash`, waited for: it is written when the request ends at the broker.
fn broker_entry(log: &Path, hash: &str) -> Value {
    let deadline = Instant::now() + WAIT;
    loop {
        let text = fs::read_to_string(log).unwrap_or_default();
        if let Some(entry) =
            text.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()).find(|e| e["request"] == hash)
        {
            return entry;
        }
        assert!(Instant::now() < deadline, "the broker logged nothing for {hash}:\n{text}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn through_the_real_broker_an_approved_call_is_performed_once_as_approved_and_a_declined_one_not_at_all() {
    check_build();
    let Some([broker_port, probe_port]) = free_ports() else { return };
    let dir = dir_for("broker");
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
    let _page = Page::start(&path("page.json"));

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
    pledge.wait_for_event("standing-accepted", WAIT);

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
    if bound_rx.recv_timeout(WAIT).is_err() {
        panic!("the service's listener did not start: {:?}", runtime.block_on(server));
    }

    let (bundle, _) = pledge.start_agent(&dir, "bundle");
    let service_line = |id: &str| {
        let lines = log.lock().unwrap();
        lines
            .iter()
            .find(|l| l.starts_with(&format!("call id={id} ")) && l.contains(" outcome="))
            .cloned()
            .unwrap_or_else(|| panic!("the service logged no end for {id}:\n{}", lines.join("\n")))
    };
    let ran = |id: &str| -> Vec<String> {
        let text = fs::read_to_string(&audit).unwrap_or_default();
        text.lines().filter(|l| l.contains(&format!("call={id}"))).map(str::to_owned).collect()
    };
    let recorded = |pledge: &Pledge, hash: &str| {
        let deadline = Instant::now() + WAIT;
        loop {
            let history = pledge.history();
            if let Some(entry) = history.iter().find(|e| e["type"] == "request" && e["request_hash"] == hash) {
                return entry.clone();
            }
            assert!(Instant::now() < deadline, "pledge recorded no answer for {hash}: {history:#?}");
            std::thread::sleep(Duration::from_millis(100));
        }
    };

    // Approved: the person says yes (and yes to the presence check); the verb runs once, with what was approved.
    pledge.answer("y\ny\n");
    let approved = told(&pact_call(&bundle, "test_peak", &json!({"host": HOST, "params": ["via=broker"]})));
    assert!(is(&approved, "done", None), "{approved:?}\n{}", log.lock().unwrap().join("\n"));
    assert!(approved.rest.concat().contains("via=broker"), "{approved:?}");
    let id = approved.id.clone().expect("pact names the call");
    let line = service_line(&id);
    assert!(line.contains(" outcome=done ") && line.contains("approval=confirmed"), "{line}");
    let hash = field(&line, "hash").to_owned();
    let runs = ran(&id);
    let started: Vec<&String> = runs.iter().filter(|l| l.starts_with("event=start ")).collect();
    assert_eq!(started.len(), 1, "performed once: {runs:#?}");
    assert!(started[0].contains("verb=peak") && started[0].contains("via=broker"), "{runs:#?}");
    assert!(runs.iter().any(|l| l.starts_with("event=done ")), "{runs:#?}");
    let entry = broker_entry(&page_log, &hash);
    assert_eq!(
        (&entry["result"], &entry["person"], &entry["host"], &entry["service"]),
        (&json!("approval-returned"), &json!("jan"), &json!(HOST), &json!("probe")),
        "{entry}"
    );
    assert_eq!(recorded(&pledge, &hash)["result"], "approved", "pledge's record for {hash}");

    // Declined: nothing is performed, and each part says so under the same request.
    pledge.answer("n\n");
    let declined = told(&pact_call(&bundle, "test_peak", &json!({"host": HOST, "params": ["via=broker-declined"]})));
    assert!(is(&declined, "declined", None), "{declined:?}");
    let declined_id = declined.id.clone().expect("pact names the call");
    let line = service_line(&declined_id);
    assert!(line.contains(" outcome=declined "), "{line}");
    let declined_hash = field(&line, "hash").to_owned();
    assert!(ran(&declined_id).is_empty(), "nothing ran: {:#?}", ran(&declined_id));
    assert_eq!(broker_entry(&page_log, &declined_hash)["result"], "declined");
    assert_eq!(recorded(&pledge, &declined_hash)["result"], "declined", "pledge's record for {declined_hash}");

    server.abort();
    runtime.shutdown_timeout(Duration::from_secs(3));
    eprintln!("PASSED: pact, probe's service, page and pledge over TCP and TLS\n{}", log.lock().unwrap().join("\n"));
}
