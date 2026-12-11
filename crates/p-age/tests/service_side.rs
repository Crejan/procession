//! The service's side of the broker transport (`p_act::service` with `Approver::Broker`, feature `service-broker`) against
//! **the real broker**: `p-age`'s own code over real TLS 1.3 (rustls on both ends) on a Unix socket, a person's pledge
//! played by the tests' in-memory client as in the other tests of this crate.
//!
//! The p-act side of the transport is tested in `p-act` against a scripted broker (silence, a cut, a stale clearance, an
//! unknown code); what a real broker does is tested here, because `p-act` cannot depend on `p-age` (a cycle). The sandbox
//! cannot bind TCP, so the TCP connector is not what runs here: the service opens the Unix socket instead, through the
//! transport's own test seam, and everything above the wire is the production code.

mod common;

use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use common::*;
use p_act::exchange::ClearancePolicy;
use p_act::exchange::Message;
use p_act::rating::Rating;
use p_act::service::outcome::Outcome;
use p_act::service::{
    Actions, Approved, BrokerLink, BrokerParts, Caller, Handled, Rejected, Service, Settings, Timing, ToolCall,
    ToolSpec,
};
use p_act::sign::{Signer, sign_approval, signature_to_base64};
use p_act::{Document, Timestamp};
use p_age::net::serve_tls;
use p_age::testing::TestPki;

/// The service: `probe`, one action that takes `pid=<n>`.
struct Probe {
    tools: Vec<ToolSpec>,
    performed: Mutex<Vec<String>>,
}

impl Probe {
    fn new() -> Probe {
        Probe {
            tools: vec![ToolSpec {
                action: "rt procs".into(),
                title: "rt procs".into(),
                description: "Rated (worst case): exposure secret, damage lasting, disruption outage. rt procs.".into(),
                rating: Rating::WORST,
                host_text: false,
                max_params: 1,
                param_max_len: 64,
                param_pattern: Some("^pid=[0-9]+$".into()),
                positions: Vec::new(),
                min_params: 0,
            }],
            performed: Mutex::new(Vec::new()),
        }
    }
}

impl Actions for Probe {
    fn name(&self) -> &str {
        "probe"
    }
    fn catalogue(&self) -> &[ToolSpec] {
        &self.tools
    }
    fn instructions(&self) -> &str {
        "probe, for the cross test"
    }
    fn arguments_ok(&self, _action: &str, params: &[String]) -> bool {
        params.len() <= 1 && params.iter().all(|p| p.starts_with("pid="))
    }
    fn rate(&self, _caller: &Caller, _action: &str, _params: &[String]) -> Result<Rating, Rejected> {
        Ok(Rating::HARMLESS)
    }
    fn perform(
        &self,
        caller: &Caller,
        _approved: Approved,
        call_id: &str,
        _until: i64,
        action: &str,
        _params: &[String],
    ) -> (p_act::service::outcome::Outcome, String) {
        self.performed.lock().unwrap().push(format!("{call_id} {action} for {}", caller.person()));
        (Outcome::Done { rc: 0, answer: "ok\n".into() }, "ran".into())
    }
}

/// The real broker over TLS on a Unix socket, and the way to cut its connections.
struct Site {
    socket: PathBuf,
    root_pem: String,
    tasks: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>>,
}

impl Site {
    fn start(w: &World) -> Site {
        let pki = TestPki::new(&["broker.test"]);
        let acceptor = pki.acceptor();
        // In the world's own directory (made new, removed with the world, also when the test fails): a socket file left in
        // the shared socket directory by an earlier run would be a name this test could start in.
        let socket = w.keys.path("service.sock");
        let listener = tokio::net::UnixListener::bind(&socket).expect("a socket can be bound here");
        let tasks: Arc<Mutex<Vec<tokio::task::JoinHandle<()>>>> = Arc::default();
        let (broker, held) = (Arc::clone(&w.broker), Arc::clone(&tasks));
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // Taken before the connection is served: whoever has seen anything of it finds its task here to cut.
                let mut tasks = held.lock().unwrap();
                tasks.push(tokio::spawn(serve_tls(stream, acceptor.clone(), Arc::clone(&broker))));
            }
        });
        Site { socket, root_pem: pki.root_pem.clone(), tasks }
    }

    /// The broker closes every connection it holds; they are gone when this returns.
    async fn cut(&self) {
        let tasks: Vec<_> = self.tasks.lock().unwrap().drain(..).collect();
        for task in tasks {
            task.abort();
            let _ = guarded("a cut connection to be gone", task).await;
        }
    }
}

/// A service for the broker, whose connections to it are counted and can be held back.
struct Door {
    allowed: Arc<AtomicBool>,
    opened: Arc<AtomicUsize>,
    /// The service's log: one line per call, with the exact code.
    log: Arc<Mutex<Vec<String>>>,
}

fn service(w: &World, site: &Site, service_key: &std::path::Path, door: &Door) -> Arc<Service<Probe>> {
    let settings = Settings::broker(BrokerParts {
        host: "a.example".into(),
        service_key: service_key.to_path_buf(),
        used_dir: w.keys.path("used"),
        max_waiting: 4,
        address: "broker.test:8443".into(),
        server_name: Some("broker.test".into()),
        tls_root: site.root_pem.clone(),
        site_ca: w.ca().to_string(),
    })
    .expect("settings");
    let p_act::service::Approver::Broker(broker) = settings.approver() else { panic!("broker") };
    let (socket, allowed, opened) = (site.socket.clone(), Arc::clone(&door.allowed), Arc::clone(&door.opened));
    let connector = Box::new(move || {
        if !allowed.load(Ordering::SeqCst) {
            return Err(std::io::ErrorKind::ConnectionRefused.into());
        }
        opened.fetch_add(1, Ordering::SeqCst);
        UnixStream::connect(&socket).map(|s| Box::new(s) as Box<dyn p_act::broker_tls::Wire>)
    });
    // No limit of the exchange is a subject here: the three that end an attempt are the hang guard's.
    let timing = Timing {
        ping: Duration::from_millis(200),
        silence: HANG_GUARD,
        tick: Duration::from_millis(10),
        io: HANG_GUARD,
        pause: Duration::from_millis(50),
        window: HANG_GUARD,
    };
    let log = Arc::clone(&door.log);
    let link = BrokerLink::with_connector(broker, connector, timing).expect("link");
    // The service reads the same clock as the broker, which the test moves.
    let clock = Arc::clone(&w.clock);
    Arc::new(
        Service::open(&settings, Probe::new(), Box::new(move |line| log.lock().unwrap().push(line.to_owned())))
            .expect("service")
            .with_broker_link(link)
            .with_clock(Box::new(move || Timestamp::from_unix(clock.unix()).expect("a time"))),
    )
}

fn door() -> Door {
    Door { allowed: Arc::new(AtomicBool::new(true)), opened: Arc::new(AtomicUsize::new(0)), log: Arc::default() }
}

/// A call under the registered delegation, due `due` seconds from the world's clock.
fn tool_call(w: &World, n: u32, due: i64) -> (String, Vec<String>, String, String) {
    let (call, sig) = w.call(n, due, &w.agent);
    (
        "rt_procs".into(),
        vec![format!("pid={n}")],
        base64::engine::general_purpose::STANDARD.encode(call.as_bytes()),
        signature_to_base64(&sig),
    )
}

async fn register(w: &World, pledge: &mut Client) {
    pledge
        .send_json(serde_json::json!({"schema_version":1,"type":"delegation","cert":w.keys.cert_line(&w.agent)}))
        .await;
    assert_eq!(pledge.recv().await["type"], "registered");
}

/// The service's thread, handling the call to its end.
fn handle(
    service: Arc<Service<Probe>>,
    call: (String, Vec<String>, String, String),
) -> std::thread::JoinHandle<Handled> {
    std::thread::spawn(move || {
        let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
        service.handle(&tool, &AtomicBool::new(false))
    })
}

/// pledge takes the request the broker delivers, and answers it with the confirmed key's approval.
async fn approve(w: &World, pledge: &mut Client) {
    let line = pledge.recv_raw().await.expect("the broker delivers the request");
    let Message::Submit(got) = Message::parse(&line, ClearancePolicy::Refused).expect("a submit") else {
        panic!("a submit")
    };
    let approval = sign_approval(&Signer::certified(&w.jan_confirmed).unwrap(), got.request()).unwrap();
    pledge.send(&approval_line(got.hash(), &approval)).await;
}

async fn joined(thread: std::thread::JoinHandle<Handled>) -> Handled {
    on_thread("the call to end", move || thread.join().expect("the call's thread")).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_service_set_up_for_the_broker_performs_what_the_real_broker_and_the_persons_pledge_approved() {
    let w = World::new();
    let mut pledge = open_pledge(&w).await;
    pledge.connect_as("jan", &w.jan_connection).await;
    register(&w, &mut pledge).await;
    let site = Site::start(&w);
    let door = door();
    let service = service(&w, &site, &w.service, &door);

    let call = handle(Arc::clone(&service), tool_call(&w, 1, 120));
    approve(&w, &mut pledge).await;
    let Handled::Outcome { outcome, .. } = joined(call).await else { panic!("an outcome") };
    assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() });
    // Performed for the person the call's certificate names, once, over one connection.
    assert_eq!(service.actions.performed.lock().unwrap().len(), 1);
    assert!(service.actions.performed.lock().unwrap()[0].ends_with("rt procs for jan"));
    assert_eq!(door.opened.load(Ordering::SeqCst), 1);
    // The broker let go of it: the service acknowledged.
    wait_held(&w, 0).await;
}

/// An approval that comes back while the service has no connection is fetched by the resubmission, and what the service
/// verifies is a clearance **issued for the delivery** (`at` = now), not the one made when the approval came back: here the
/// broker's clock has moved on by 100 s in between, which is past the sixty seconds a clearance is good for.
///
/// The broker, when it delivers a HELD `approved` on a resubmission, re-runs its checks and issues a new clearance; if it
/// handed on the one made when the approval came back, the service would end the call `approval-invalid:clearance-stale`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approval_that_arrives_after_a_cut_is_fetched_by_the_resubmission_with_a_clearance_made_for_it() {
    let w = World::new();
    let mut pledge = open_pledge(&w).await;
    pledge.connect_as("jan", &w.jan_connection).await;
    register(&w, &mut pledge).await;
    let site = Site::start(&w);
    let door = door();
    let service = service(&w, &site, &w.service, &door);

    let call = handle(Arc::clone(&service), tool_call(&w, 2, 400));
    // pledge has the request, so the broker holds it; then the service's connection is cut and the service cannot reconnect.
    let line = pledge.recv_raw().await.expect("the broker delivers the request");
    let Message::Submit(got) = Message::parse(&line, ClearancePolicy::Refused).expect("a submit") else {
        panic!("a submit")
    };
    door.allowed.store(false, Ordering::SeqCst);
    site.cut().await;
    // The approval comes back with nobody to give it to, and time passes.
    let approval = sign_approval(&Signer::certified(&w.jan_confirmed).unwrap(), got.request()).unwrap();
    pledge.send(&approval_line(got.hash(), &approval)).await;
    // Wait for the thing itself: the broker has the answer in its hands (it logs the approval), with nobody to give it to.
    wait_logged(&w, 1).await;
    assert_eq!(w.broker.held_count(), 1, "held, with its answer");
    w.clock.advance(100);
    // The service may connect again: the same bytes, and the answer it missed.
    door.allowed.store(true, Ordering::SeqCst);
    let Handled::Outcome { outcome, .. } = joined(call).await else { panic!("an outcome") };
    assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() }, "{:?}", door.log.lock().unwrap());
    assert!(door.opened.load(Ordering::SeqCst) >= 2, "it connected again");
    assert_eq!(service.actions.performed.lock().unwrap().len(), 1, "performed once");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_request_the_broker_refuses_is_told_to_the_agent_by_the_brokers_reason() {
    let w = World::new();
    // A service key that no host of the site certified: check 1, `bad-request`.
    let rogue_host = w.keys.key("rogue-host");
    let rogue = w.keys.certified("rogue-service", &rogue_host, "probe@a.example", &w.recent(), &[]);
    let site = Site::start(&w);
    let door = door();
    let service = service(&w, &site, &rogue, &door);
    let call = handle(service, tool_call(&w, 3, 120));
    let Handled::Outcome { outcome, .. } = joined(call).await else { panic!("an outcome") };
    // `bad-request` is refused/invalid for an agent; the exact code is the log's.
    assert_eq!((outcome.word(), outcome.reason()), ("refused", Some("invalid")), "{outcome:?}");
}

/// The whole way: the sender of the shared service layer, as a service runs it, the real broker over real TLS, and what
/// a pledge is sent.
#[tokio::test]
async fn a_service_enters_itself_at_the_real_broker_which_carries_the_entry_to_a_pledge() {
    use p_act::service::{Approver, Entrant, EntrySender, EntrySettings, EntryState};
    use std::os::unix::fs::PermissionsExt;
    let w = World::new();
    let site = Site::start(&w);
    let mut pledge = open_pledge(&w).await;
    pledge.connect_as("jan", &w.jan_connection).await;

    // The host's SSH host certificate, as the site's converge leaves it.
    let ssh_ca = w.keys.key("ssh-ca");
    let host_pub = format!("{}.pub", w.host_key.display());
    w.keys.keygen(&[
        "-q",
        "-h",
        "-s",
        ssh_ca.to_str().unwrap(),
        "-I",
        "h",
        "-n",
        "a.example",
        "-V",
        &w.recent(),
        &host_pub,
    ]);
    let host_cert = PathBuf::from(format!("{}-cert.pub", w.host_key.display()));
    std::fs::set_permissions(&host_cert, std::fs::Permissions::from_mode(0o644)).unwrap();

    let used = w.keys.path("used");
    std::fs::create_dir(&used).unwrap();
    let settings = Settings::broker(BrokerParts {
        host: "a.example".into(),
        service_key: w.service.clone(),
        used_dir: used.clone(),
        max_waiting: 4,
        address: "broker.test:8443".into(),
        server_name: Some("broker.test".into()),
        tls_root: site.root_pem.clone(),
        site_ca: w.ca().to_string(),
    })
    .expect("settings");
    let Approver::Broker(broker) = settings.approver() else { panic!("broker") };
    let socket = site.socket.clone();
    let connector =
        Box::new(move || UnixStream::connect(&socket).map(|s| Box::new(s) as Box<dyn p_act::broker_tls::Wire>));
    let timing = Timing { io: HANG_GUARD, ..Timing::default() };
    let link = BrokerLink::with_connector(broker, connector, timing).expect("link");
    let entry = EntrySettings::configured(Some("https://a.home.example:8444/mcp"), Some(&host_cert)).unwrap().unwrap();
    let mut sender =
        EntrySender::new(Entrant::new(entry, &settings, "probe", &[]), link, &used, Box::new(|_: &str| ()));
    let now = Timestamp::from_unix(w.clock.unix()).unwrap();
    on_thread("the entry to be sent and answered", move || sender.step(now)).await;

    assert_eq!(EntryState::read(&used), Some(EntryState::Entered { at: now }));
    let carried = pledge.recv().await;
    let text = |m: &str| carried[m].as_str().unwrap().to_owned();
    let doc = base64::engine::general_purpose::STANDARD.decode(text("doc")).unwrap();
    let sig = p_act::sign::signature_from_base64(&text("doc_sig")).unwrap();
    let got = p_act::ServiceEntry::from_parts(doc, sig, text("host_cert")).unwrap();
    got.verify(p_act::HostTrust::SshCa(&w.keys.public(&ssh_ca)), None, now).unwrap();
    assert_eq!((got.service.principal().as_str(), got.at), ("probe@a.example", now));
    assert_eq!(w.log.entries().last().map(|l| l.result.clone()).as_deref(), Some("entry-kept"));
}
