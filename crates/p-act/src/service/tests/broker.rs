//! The service's side of the broker transport against a **scripted broker**: a TLS 1.3 server (rustls, a test CA) on a Unix
//! socket that says what each test tells it to, so that what a real broker does not produce on demand can be produced: silence,
//! a cut connection, a `pong` and nothing else, a wrong, stale or misdirected clearance, a code nobody knows.
//!
//! Everything here runs in the sandbox: TLS over Unix sockets under `/tmp/claude` (or the system's temporary directory),
//! `ssh-keygen` for the approvals CA, the approval keys and the broker's key. The one thing that cannot: the TCP path (name
//! resolution, `connect_timeout`, a real listener), which is the last test, **skipped unless a port can be bound**, and
//! failing instead under `PACT_REQUIRE_TCP=1`. The real broker, `p-age`, is exercised in `p-age`'s tests.

use super::*;
use crate::DocumentHash;
use crate::broker::FromService;
use crate::exchange::{LineBuffer, Message};
use crate::service::broker_testkit::{
    Conn, DECLINED, Got, Offer, ScriptedBroker, Site, TestTls, error_line as error, raw_answer as raw,
};
use crate::service::{Approver, BrokerLink, BrokerParts, Timing};
use crate::testing::{HANG_GUARD, recv};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;

/// The times of every test that is not about one of them: none of the limits can pass while a test runs.
const TIMING: Timing = Timing {
    ping: Duration::from_millis(100),
    silence: HANG_GUARD,
    tick: Duration::from_millis(10),
    io: HANG_GUARD,
    pause: Duration::from_millis(50),
    // Counted only while nothing has been submitted: the tests in which nothing can be.
    window: Duration::from_millis(400),
};

/// The monotonic clock of a [`BrokerLink`], standing still until the test moves it.
#[derive(Clone)]
struct Ticks {
    from: Instant,
    moved: Arc<std::sync::atomic::AtomicU64>,
}

impl Ticks {
    fn new() -> Ticks {
        Ticks { from: Instant::now(), moved: Arc::default() }
    }

    fn advance(&self, by: Duration) {
        self.moved.fetch_add(u64::try_from(by.as_millis()).unwrap(), Ordering::SeqCst);
    }

    fn reader(&self) -> impl Fn() -> Instant + Send + Sync + 'static {
        let Ticks { from, moved } = self.clone();
        move || from + Duration::from_millis(moved.load(Ordering::SeqCst))
    }
}

/// The document's ping, silence and window, for the tests that move [`Ticks`] through them.
fn documented() -> Timing {
    let times = Timing::default();
    Timing { ping: times.ping, silence: times.silence, window: times.window, ..TIMING }
}

// ---------------------------------------------------------------------------
// The rig: the service for the broker, over a Unix socket
// ---------------------------------------------------------------------------

struct BrokerRig {
    settings: Settings,
    keys: Site,
    pki: Pki,
    broker: ScriptedBroker,
    service: Service<Demo>,
    log: Arc<Mutex<Vec<String>>>,
}

impl BrokerRig {
    fn new<S>(script: impl FnOnce(&Site) -> S) -> BrokerRig
    where
        S: Fn(&mut Conn) + Send + Sync + 'static,
    {
        let tls = TestTls::new("broker.test");
        BrokerRig::with(script, tls.root_pem(), tls.server(), TIMING, "broker.test", None)
    }

    /// The document's times on `ticks`.
    fn on<S>(ticks: &Ticks, script: impl FnOnce(&Site) -> S) -> BrokerRig
    where
        S: Fn(&mut Conn) + Send + Sync + 'static,
    {
        let tls = TestTls::new("broker.test");
        BrokerRig::with(script, tls.root_pem(), tls.server(), documented(), "broker.test", Some(ticks))
    }

    /// `root` is what the service trusts, `server` what the broker presents, `name` what the service checks it for.
    fn with<S>(
        script: impl FnOnce(&Site) -> S,
        root: &str,
        server: Arc<rustls::ServerConfig>,
        timing: Timing,
        name: &str,
        ticks: Option<&Ticks>,
    ) -> BrokerRig
    where
        S: Fn(&mut Conn) + Send + Sync + 'static,
    {
        let pki = Pki::new();
        let keys = Site::new("jan");
        let broker = ScriptedBroker::start_with(server, root.to_owned(), script(&keys));
        let log = Arc::new(Mutex::new(Vec::new()));
        let sink = log.clone();
        let settings = Settings::broker(BrokerParts {
            host: HOST.into(),
            service_key: pki.service.clone(),
            used_dir: pki.dir.path().join("used"),
            max_waiting: 4,
            address: "broker.test:8443".into(),
            server_name: Some(name.into()),
            tls_root: root.into(),
            site_ca: keys.site_ca_line().to_owned(),
        })
        .unwrap();
        let Approver::Broker(settled) = settings.approver() else { panic!("broker") };
        let socket = broker.socket().to_path_buf();
        let connector =
            Box::new(move || UnixStream::connect(&socket).map(|s| Box::new(s) as Box<dyn crate::broker_tls::Wire>));
        let mut link = BrokerLink::with_connector(settled, connector, timing).unwrap();
        if let Some(ticks) = ticks {
            link = link.with_monotonic(ticks.reader());
        }
        let service =
            Service::open(&settings, Demo::new(), Box::new(move |line| sink.lock().unwrap().push(line.to_string())))
                .unwrap()
                .with_broker_link(link)
                .with_clock(keys.service_clock());
        BrokerRig { settings, keys, pki, broker, service, log }
    }

    /// One `do it` call with `seconds` to its deadline: what the agent is told, and the service's log line.
    fn run(&self, seconds: i64) -> (Outcome, String) {
        let call = signed_call_at(&self.pki, "do it", &[], "demo", self.keys.now(), seconds);
        let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
        match self.service.handle(&tool, &AtomicBool::new(false)) {
            Handled::Outcome { outcome, id } => {
                assert_eq!(id, call.4);
                (outcome, self.log.lock().unwrap().last().cloned().unwrap_or_default())
            }
            other => panic!("not an outcome: {other:?}"),
        }
    }
}

/// Whether the log line's `exact` is `want`.
fn exact_is(line: &str, want: &str) -> bool {
    let quoted = crate::service::audit::quote(want);
    line.split_once(" exact=").is_some_and(|(_, rest)| {
        rest.strip_prefix(&quoted).is_some_and(|after| after.is_empty() || after.starts_with(' '))
    })
}

/// Whether the log line's `exact` starts with `prefix` (quoted or not).
fn exact_starts(line: &str, prefix: &str) -> bool {
    line.split_once(" exact=").is_some_and(|(_, rest)| rest.trim_start_matches('\'').starts_with(prefix))
}

fn say(conn: &mut Conn, bytes: &[u8]) {
    conn.send(bytes);
}

// ---------------------------------------------------------------------------
// What an approval and a clearance have to be
// ---------------------------------------------------------------------------

#[test]
fn a_good_approval_and_a_fresh_clearance_are_performed_and_acknowledged_after_one_submit_on_one_connection() {
    let rig = BrokerRig::new(|keys| {
        let keys = keys.clone();
        move |conn: &mut Conn| {
            let submit = conn.submit();
            say(conn, &Offer::new(&keys, &submit).line(&submit));
            conn.wait_for("\"type\":\"ack\"");
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() }, "{line}");
    assert!(exact_is(&line, "ran approval=confirmed"), "{line}");
    assert_eq!((rig.broker.connections(), rig.broker.count("submit"), rig.broker.count_soon("ack", 1)), (1, 1, 1));
    // The ack names the request and nothing else.
    let ack = rig.broker.lines(0).into_iter().find(|l| l.contains("\"type\":\"ack\"")).unwrap();
    assert!(ack.starts_with("{\"schema_version\":1,\"type\":\"ack\",\"request\":\"sha256:"), "{ack}");
}

#[test]
fn what_is_wrong_with_the_approval_or_the_clearance_ends_the_call_unavailable_with_the_exact_reason_and_no_retry() {
    type Change = fn(&Site, &mut Offer);
    let cases: [(&str, i64, Change, &str); 4] = [
        (
            "signed by the person's key, not the broker's",
            0,
            |keys, o| o.clearer = Signer::certified(&keys.confirmed).unwrap(),
            "approval-invalid:clearance:",
        ),
        (
            "signed by a key nobody certified",
            0,
            |keys, o| o.clearer = Signer::plain(&keys.uncertified),
            "approval-invalid:clearance:",
        ),
        ("for another approval", 0, |_, o| o.names = "another approval".into(), "approval-invalid:clearance:"),
        (
            "for another request",
            0,
            |_, o| o.request = DocumentHash::of(b"another request"),
            "approval-invalid:clearance-for-another-request",
        ),
    ];
    for (what, at, change, exact) in &cases {
        let rig = BrokerRig::new(|keys| {
            let keys = keys.clone();
            let (at, change) = (*at, *change);
            move |conn: &mut Conn| {
                let submit = conn.submit();
                let mut offer = Offer::new(&keys, &submit);
                offer.at = at;
                change(&keys, &mut offer);
                say(conn, &offer.line(&submit));
                conn.wait_for("\"type\":\"ack\"");
            }
        });
        let (outcome, line) = rig.run(30);
        assert_eq!(outcome, Outcome::Unavailable, "{what}: {line}");
        assert!(exact_starts(&line, exact), "{what}: wanted {exact}: {line}");
        assert_eq!(
            (rig.broker.connections(), rig.broker.count("submit")),
            (1, 1),
            "{what}: no retry: {line} {:?}",
            rig.broker.seen().iter().map(|(i, l)| format!("{i}:{}", &l[..l.len().min(60)])).collect::<Vec<_>>()
        );
        assert_eq!(rig.broker.count_soon("ack", 1), 1, "{what}: acknowledged before it was verified");
        assert!(rig.service.actions.performed.lock().unwrap().is_empty(), "{what}: nothing was performed");
    }
}

/// The boundaries, **exact**: the scripted broker and the service read one frozen clock (`Site::now`), so nothing depends on
/// how fast the machine is. A clearance is good while -60 <= now - at <= 60; 60 s ahead is the tolerated clock difference.
#[test]
fn a_clearance_is_good_from_sixty_seconds_behind_to_sixty_ahead_and_not_a_second_beyond() {
    for (at, accepted) in [
        (-3600, "clearance-stale"),
        (-61, "clearance-stale"),
        (-60, ""),
        (-59, ""),
        (-1, ""),
        (0, ""),
        (1, ""),
        (59, ""),
        (60, ""),
        (61, "clearance-ahead"),
        (3600, "clearance-ahead"),
    ] {
        let rig = BrokerRig::new(|keys| {
            let keys = keys.clone();
            move |conn: &mut Conn| {
                let submit = conn.submit();
                let mut offer = Offer::new(&keys, &submit);
                offer.at = at;
                say(conn, &offer.line(&submit));
                conn.wait_for("\"type\":\"ack\"");
            }
        });
        let (outcome, line) = rig.run(30);
        if accepted.is_empty() {
            assert_eq!(outcome, Outcome::Done { rc: 0, answer: "ok\n".into() }, "at {at}: {line}");
        } else {
            assert_eq!(outcome, Outcome::Unavailable, "at {at}: {line}");
            assert!(exact_is(&line, &format!("approval-invalid:{accepted}")), "at {at}: {line}");
        }
    }
}

#[test]
fn an_approval_by_a_key_the_site_did_not_certify_or_certified_for_the_automatic_name_at_the_top_is_not_accepted() {
    // An approval by a key nobody certified, with a clearance that is good for it.
    let rig = BrokerRig::new(|keys| {
        let keys = keys.clone();
        move |conn: &mut Conn| {
            let submit = conn.submit();
            let mut offer = Offer::new(&keys, &submit);
            offer.approval = sign_approval(&Signer::plain(&keys.uncertified), submit.request()).unwrap();
            offer.names = offer.approval.clone();
            say(conn, &offer.line(&submit));
            conn.wait_for("\"type\":\"ack\"");
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_starts(&line, "approval-invalid:"), "{line}");
    assert!(rig.service.actions.performed.lock().unwrap().is_empty());
}

#[test]
fn an_approved_answer_without_both_clearance_members_is_unavailable_and_acknowledged() {
    let rig = BrokerRig::new(|keys| {
        let keys = keys.clone();
        move |conn: &mut Conn| {
            let submit = conn.submit();
            let approval = Offer::new(&keys, &submit).approval;
            let encoded = base64::engine::general_purpose::STANDARD.encode(approval);
            say(conn, &raw(&submit, &format!("\"result\":\"approved\",\"approval\":\"{encoded}\"")));
            conn.wait_for("\"type\":\"ack\"");
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_is(&line, "approval-invalid:clearance-missing"), "{line}");
    assert_eq!((rig.broker.connections(), rig.broker.count_soon("ack", 1)), (1, 1));
}

// ---------------------------------------------------------------------------
// What else the broker answers
// ---------------------------------------------------------------------------

#[test]
fn the_brokers_own_answers_map_to_what_an_agent_is_told_and_the_exact_reason_is_the_logs() {
    for (tail, class, exact) in [
        (DECLINED, "declined", "declined"),
        ("\"result\":\"expired\",\"by\":\"broker\"", "expired", "expired-by-broker"),
        (
            "\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"not-entitled\"",
            "refused/not-allowed",
            "broker:not-entitled",
        ),
        ("\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"not-ready\"", "unavailable", "broker:not-ready"),
        (
            "\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"directory-stale\"",
            "unavailable",
            "broker:directory-stale",
        ),
        (
            "\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"too-many-waiting\"",
            "refused/try-later",
            "broker:too-many-waiting",
        ),
        ("\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"never-heard-of-it\"", "", "broker:unknown"),
        ("\"result\":\"refused\",\"by\":\"pledge\",\"reason\":\"ceiling\"", "refused/not-allowed", "pledge:ceiling"),
    ] {
        let rig = BrokerRig::new(|_| {
            move |conn: &mut Conn| {
                let submit = conn.submit();
                say(conn, &raw(&submit, tail));
                conn.wait_for("\"type\":\"ack\"");
            }
        });
        let (outcome, line) = rig.run(30);
        assert!(exact_is(&line, exact), "{tail}: {line}");
        if !class.is_empty() {
            let told =
                outcome.reason().map_or_else(|| outcome.word().to_string(), |r| format!("{}/{r}", outcome.word()));
            assert_eq!(told, class, "{tail}");
        }
        assert_eq!(
            (rig.broker.connections(), rig.broker.count_soon("ack", 1)),
            (1, 1),
            "{tail}: acknowledged, no retry"
        );
    }
}

#[test]
fn an_answer_with_a_result_nobody_knows_is_no_answer_and_an_answer_for_another_request_is_ignored() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            say(conn, &raw(&submit, "\"result\":\"maybe\""));
            say(
                conn,
                b"{\"schema_version\":1,\"type\":\"answer\",\"request\":\"sha256:0000000000000000000000000000000000000000000000000000000000000000\",\"result\":\"declined\"}\n",
            );
            // Still waiting after both: the service pings.
            assert!(conn.wait_for("\"type\":\"ping\""));
            say(conn, &raw(&submit, DECLINED));
            conn.wait_for("\"type\":\"ack\"");
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.count_soon("ack", 1), 1, "acknowledged once, for the answer that was one");
    assert!(line.contains("exact=declined"), "{line}");
}

// ---------------------------------------------------------------------------
// The broker's errors
// ---------------------------------------------------------------------------

#[test]
fn the_brokers_error_codes_end_the_call_as_the_designer_settled_and_an_unknown_one_is_never_echoed() {
    for code in [
        "malformed-line",
        "line-too-long",
        "unsupported-version",
        "unknown-type",
        "too-many-open",
        "signin",
        "blocked",
        "superseded",
    ] {
        let rig = BrokerRig::new(|_| {
            move |conn: &mut Conn| {
                let _ = conn.submit();
                say(conn, &error(code));
                conn.until_closed();
            }
        });
        let (outcome, line) = rig.run(30);
        assert_eq!(outcome, Outcome::Unavailable, "{code}");
        assert!(exact_is(&line, &format!("no-route:broker-error-{code}")), "{code}: {line}");
        assert_eq!(rig.broker.connections(), 1, "{code}: no retry");
    }
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            say(conn, &error("something-new-and-<script>"));
            conn.until_closed();
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable);
    // The line is not valid (a code is lower-case words): that is the line's fault, said as one; nothing is echoed.
    assert!(!line.contains("script"), "{line}");
    assert!(exact_is(&line, "no-route:broker-line") || exact_is(&line, "no-route:broker-error-unknown"), "{line}");
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            say(conn, &error("something-new"));
            conn.until_closed();
        }
    });
    let (_, line) = rig.run(30);
    assert!(exact_is(&line, "no-route:broker-error-unknown"), "{line}");
}

#[test]
fn busy_on_the_first_attempt_is_try_later_at_once_and_on_a_later_one_a_pause_and_another_attempt() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            say(conn, &error("busy"));
            conn.until_closed();
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!((outcome.word(), outcome.reason()), ("refused", Some("try-later")), "{line}");
    assert!(exact_is(&line, "broker-busy"), "{line}");
    assert_eq!(rig.broker.connections(), 1);

    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            match conn.index {
                0 => say(conn, &error("timeout")),
                1 => say(conn, &error("busy")),
                _ => say(conn, &raw(&submit, DECLINED)),
            }
            conn.until_closed();
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.connections(), 3);
}

#[test]
fn a_line_that_does_not_parse_is_answered_with_an_error_and_ends_the_call_with_no_retry() {
    for garbage in [
        "not json at all\n",
        "{\"schema_version\":1,\"type\":\"hello\"}\n",
        "{\"schema_version\":1,\"type\":\"pong\",\"extra\":1}\n",
    ] {
        let rig = BrokerRig::new(|_| {
            move |conn: &mut Conn| {
                let _ = conn.submit();
                say(conn, garbage.as_bytes());
                conn.wait_for("\"type\":\"error\"");
            }
        });
        let (outcome, line) = rig.run(30);
        assert_eq!(outcome, Outcome::Unavailable, "{garbage}");
        assert!(exact_is(&line, "no-route:broker-line"), "{garbage}: {line}");
        assert_eq!(rig.broker.count_soon("error", 1), 1, "{garbage}: the service said malformed-line");
        assert!(rig.broker.lines(0).iter().any(|l| l.contains("malformed-line")), "{garbage}");
        assert_eq!(rig.broker.connections(), 1, "{garbage}");
    }
}

// ---------------------------------------------------------------------------
// Keeping the connection, and losing it
// ---------------------------------------------------------------------------

#[test]
fn a_cut_connection_submits_the_same_bytes_again_and_the_answer_to_the_second_is_the_calls() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            if conn.index == 0 {
                return; // closed with no word, the request unanswered
            }
            say(conn, &raw(&submit, DECLINED));
            conn.wait_for("\"type\":\"ack\"");
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.connections(), 2);
    let first = rig.broker.lines(0);
    let second = rig.broker.lines(1);
    assert_eq!(first[0], second[0], "the very same submit line, byte for byte");
    assert_eq!(rig.broker.count("cancel"), 0, "a broken connection is not a cancel");
}

#[test]
fn the_service_pings_while_it_waits_and_a_broker_that_pongs_is_never_cut() {
    let ticks = Ticks::new();
    let moved = ticks.clone();
    let rig = BrokerRig::on(&ticks, |_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            // Longer than the silence altogether: only the pongs keep the first connection. A service that gave it up
            // all the same is answered on its second, and the count of connections says so.
            if conn.index == 0 {
                for _ in 0..4 {
                    moved.advance(documented().ping);
                    if !conn.wait_for("\"type\":\"ping\"") {
                        return;
                    }
                    conn.pong();
                }
            }
            say(conn, &raw(&submit, DECLINED));
            conn.wait_for("\"type\":\"ack\"");
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert_eq!(rig.broker.connections(), 1, "pongs counted as hearing from the broker");
    assert_eq!(rig.broker.count("ping"), 4);
}

#[test]
fn silence_closes_the_connection_and_the_same_bytes_are_submitted_again() {
    let ticks = Ticks::new();
    let moved = ticks.clone();
    let (gave_up, given_up) = std::sync::mpsc::channel();
    let rig = BrokerRig::on(&ticks, |_| {
        move |conn: &mut Conn| {
            let submit = conn.submit();
            if conn.index == 0 {
                // Says nothing at all. A second before the silence the service still holds the connection (it pings
                // after it has looked at the silence); at the silence it gives it up.
                moved.advance(documented().silence - Duration::from_secs(1));
                let held = conn.wait_for("\"type\":\"ping\"");
                moved.advance(Duration::from_secs(1));
                conn.until_closed();
                let _ = gave_up.send(held);
                return;
            }
            say(conn, &raw(&submit, DECLINED));
            conn.wait_for("\"type\":\"ack\"");
        }
    });
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Declined, "{line}");
    assert!(recv("the service closes the silent connection", &given_up), "not before the silence");
    assert_eq!(rig.broker.connections(), 2);
    assert_eq!(rig.broker.lines(0)[0], rig.broker.lines(1)[0], "the same bytes");
}

#[test]
fn a_broker_that_only_pongs_until_the_deadline_ends_the_call_expired_at_it() {
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            conn.pong_until_closed();
        }
    });
    // The site's clock is frozen, so the deadline (2 s after it) passes only when the test moves the clock past it.
    let (outcome, line) = std::thread::scope(|scope| {
        scope.spawn(|| {
            // The service waits and is ponged.
            let _ = rig.broker.count_soon("ping", 2);
            rig.keys.advance(10);
        });
        rig.run(2)
    });
    assert_eq!(outcome.word(), "expired", "{line}");
    assert!(exact_is(&line, "deadline"), "{line}");
    assert_eq!(rig.broker.connections(), 1);
}

#[test]
fn cancel_on_a_live_connection_is_sent_and_the_connection_closed() {
    let cancel = AtomicBool::new(false);
    let rig = BrokerRig::new(|_| {
        move |conn: &mut Conn| {
            let _ = conn.submit();
            conn.wait_for("\"type\":\"cancel\"");
        }
    });
    let call = signed_call_at(&rig.pki, "do it", &[], "demo", rig.keys.now(), 30);
    let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
    let handled = std::thread::scope(|scope| {
        let waiting = scope.spawn(|| rig.service.handle(&tool, &cancel));
        let _ = rig.broker.count_soon("submit", 1);
        cancel.store(true, Ordering::SeqCst);
        waiting.join().unwrap()
    });
    assert!(matches!(handled, Handled::Cancelled), "{handled:?}");
    assert_eq!(rig.broker.count_soon("cancel", 1), 1);
}

/// A wire whose writes fail from the moment the broker has closed, and that counts those: the proof that a test reached
/// the state it is about. The failure is set up here and not left to the socket: whether a write to a peer that has just
/// closed fails at once, or only after the peer's descriptor is gone, is the platform's (Linux fails it at once, a Mac
/// takes the write), so a test that waited for the kernel's refusal passed on Linux and not on a Mac.
///
/// A write of the link begins with setting the write timeout, and that is a step the platform may refuse for a closed
/// peer (a Mac answers `EINVAL`; the link's read says as much), after which the write itself is never reached. So the
/// refusal is set up there too, and every refusal is counted wherever it comes from: the count then says that the link
/// tried to write after the close, which is the state the test is about, and not through which call the failure came.
struct Counted(UnixStream, Arc<std::sync::atomic::AtomicUsize>, Arc<std::sync::atomic::AtomicBool>);

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl Write for Counted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let result =
            if self.2.load(Ordering::SeqCst) { Err(std::io::ErrorKind::BrokenPipe.into()) } else { self.0.write(buf) };
        result.inspect_err(|_| {
            self.1.fetch_add(1, Ordering::SeqCst);
        })
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.0.flush()
    }
}

impl crate::broker_tls::Wire for Counted {
    fn set_read_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        self.0.set_read_timeout(timeout)
    }

    fn set_write_timeout(&self, timeout: Option<Duration>) -> std::io::Result<()> {
        let result = if self.2.load(Ordering::SeqCst) {
            Err(std::io::ErrorKind::BrokenPipe.into())
        } else {
            self.0.set_write_timeout(timeout)
        };
        result.inspect_err(|_| {
            self.1.fetch_add(1, Ordering::SeqCst);
        })
    }
}

#[test]
fn a_line_the_broker_sent_before_it_closed_is_acted_on_whatever_the_link_was_about_to_write() {
    const REFUSAL: &str = "\"result\":\"refused\",\"by\":\"broker\",\"reason\":\"too-many-waiting\"";
    // The link reads its clock just before the submit goes out (reading 1) and again before it decides on a ping
    // (reading 2). One of the two is held until the broker has said its line and closed, so the write after it fails.
    // `code` is the `error` the broker says; with none it refuses the request, which it can only after the submit.
    for (reading, code, told, exact) in [
        (1, Some("busy"), "refused/try-later", "broker-busy"),
        (2, None, "refused/try-later", "broker:too-many-waiting"),
        (2, Some("busy"), "refused/try-later", "broker-busy"),
        (2, Some("superseded"), "unavailable", "no-route:broker-error-superseded"),
    ] {
        let (closed, wait) = std::sync::mpsc::channel();
        // Set by the broker's script once it has said its line and closed: from then on a write of the link fails.
        let gone = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let said_and_closed = gone.clone();
        let rig = BrokerRig::new(|_| {
            move |conn: &mut Conn| {
                // A second submit of the same bytes would find a broker that now says something else.
                if conn.index > 0 {
                    let submit = conn.submit();
                    say(conn, &raw(&submit, DECLINED));
                    conn.until_closed();
                    return;
                }
                let submit = (reading == 2).then(|| conn.submit());
                match code {
                    Some(code) => say(conn, &error(code)),
                    None => say(conn, &raw(&submit.expect("a submit to refuse"), REFUSAL)),
                }
                conn.close();
                said_and_closed.store(true, Ordering::SeqCst);
                closed.send(()).unwrap();
            }
        });
        let (from, times, wait) = (Ticks::new().from, documented(), Mutex::new(wait));
        let readings = std::sync::atomic::AtomicUsize::new(0);
        let clock = move || {
            let n = readings.fetch_add(1, Ordering::SeqCst);
            if n == reading {
                recv("the broker has closed", &wait.lock().unwrap());
            }
            if n >= 2 { from + times.ping } else { from }
        };
        let failed = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (socket, count) = (rig.broker.socket().to_path_buf(), failed.clone());
        let connector = Box::new(move || {
            UnixStream::connect(&socket)
                .map(|s| Box::new(Counted(s, count.clone(), gone.clone())) as Box<dyn crate::broker_tls::Wire>)
        });
        let Approver::Broker(settled) = rig.settings.approver() else { panic!("broker") };
        let link = BrokerLink::with_connector(settled, connector, times).unwrap().with_monotonic(clock);
        let BrokerRig { keys, pki, broker, service, log, settings } = rig;
        let service = service.with_broker_link(link);
        let rig = BrokerRig { keys, pki, broker, service, log, settings };
        let (outcome, line) = rig.run(30);
        let case = format!("reading {reading}, {code:?}");
        let said = outcome.reason().map_or_else(|| outcome.word().to_string(), |r| format!("{}/{r}", outcome.word()));
        assert_eq!((said.as_str(), rig.broker.connections()), (told, 1), "{case}: {line}");
        assert!(exact_is(&line, exact), "{case}: {line}");
        assert!(failed.load(Ordering::SeqCst) > 0, "{case}: no write failed, so nothing was shown");
    }
}

#[test]
fn a_broker_that_cannot_be_reached_is_tried_for_the_window_and_then_unavailable_with_the_reason() {
    // Every attempt to connect takes four seconds of the link's clock and fails: the third ends past the ten of the
    // window.
    let ticks = Ticks::new();
    let tried = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (moved, count) = (ticks.clone(), tried.clone());
    let connector = Box::new(move || {
        count.fetch_add(1, Ordering::SeqCst);
        moved.advance(Duration::from_secs(4));
        Err::<Box<dyn crate::broker_tls::Wire>, _>(std::io::Error::from(std::io::ErrorKind::NotFound))
    });
    let rig = BrokerRig::new(|_| |_: &mut Conn| {});
    let Approver::Broker(settled) = rig.settings.approver() else { panic!("broker") };
    let link = BrokerLink::with_connector(settled, connector, documented()).unwrap().with_monotonic(ticks.reader());
    let BrokerRig { keys, pki, broker, service, log, settings } = rig;
    let service = service.with_broker_link(link);
    let rig = BrokerRig { keys, pki, broker, service, log, settings };
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_starts(&line, "no-route:broker-connect:connect:"), "{line}");
    assert_eq!(tried.load(Ordering::SeqCst), 3, "tried for the whole window and no longer");
}

#[test]
fn a_certificate_that_is_not_the_roots_or_not_for_the_name_is_refused_and_nothing_is_submitted() {
    // The broker presents a certificate of another CA.
    let (ours, theirs) = (TestTls::new("broker.test"), TestTls::new("broker.test"));
    let rig = BrokerRig::with(
        |_| |c: &mut Conn| c.until_closed(),
        ours.root_pem(),
        theirs.server(),
        TIMING,
        "broker.test",
        None,
    );
    let (outcome, line) = rig.run(30);
    assert_eq!(outcome, Outcome::Unavailable, "{line}");
    assert!(exact_starts(&line, "no-route:broker-connect:tls:certificate"), "{line}");
    assert_eq!(rig.broker.count("submit"), 0, "nothing of the request went to a broker that could not prove itself");
    // The right CA, a certificate for another name.
    let other = TestTls::new("someone-else.test");
    let rig = BrokerRig::with(
        |_| |c: &mut Conn| c.until_closed(),
        other.root_pem(),
        other.server(),
        TIMING,
        "broker.test",
        None,
    );
    let (_, line) = rig.run(30);
    assert!(exact_starts(&line, "no-route:broker-connect:tls:certificate"), "{line}");
    assert_eq!(rig.broker.count("submit"), 0);
}

// ---------------------------------------------------------------------------
// TCP: only where a port can be bound
// ---------------------------------------------------------------------------

#[test]
fn the_real_tcp_path_resolves_connects_and_verifies_the_name() {
    let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
        Ok(listener) => listener,
        Err(e) => {
            assert!(
                std::env::var_os("PACT_REQUIRE_TCP").is_none_or(|v| v.is_empty() || v == "0"),
                "PACT_REQUIRE_TCP is set and this environment does not allow binding a TCP port: {e}"
            );
            eprintln!("SKIPPED: no TCP port can be bound here ({e})");
            return;
        }
    };
    let port = listener.local_addr().unwrap().port();
    let tls = TestTls::new("broker.test");
    let pki = Pki::new();
    let site = Site::new("jan");
    let server = tls.server();
    std::thread::spawn(move || {
        let Ok((stream, _)) = listener.accept() else { return };
        let Ok(conn) = rustls::ServerConnection::new(server) else { return };
        let mut tls = rustls::StreamOwned::new(conn, stream);
        let mut lines = LineBuffer::new();
        let mut chunk = [0_u8; 4096];
        let submit = loop {
            if let Ok(Some(line)) = lines.next_line() {
                break line;
            }
            match tls.read(&mut chunk) {
                Ok(n) if n > 0 => lines.push(&chunk[..n]),
                _ => return,
            }
        };
        let Ok(FromService::Exchange(message)) = FromService::parse(&submit) else { return };
        let Message::Submit(submit) = *message else { return };
        let _ = tls.write_all(&raw(&submit, DECLINED));
        let _ = tls.flush();
        let _ = tls.read(&mut chunk);
    });
    let settings = Settings::broker(BrokerParts {
        host: HOST.into(),
        service_key: pki.service.clone(),
        used_dir: pki.dir.path().join("used"),
        max_waiting: 4,
        address: format!("localhost:{port}"),
        server_name: Some("broker.test".into()),
        tls_root: tls.root_pem().to_owned(),
        site_ca: site.site_ca_line().to_owned(),
    })
    .unwrap();
    let log = Arc::new(Mutex::new(Vec::new()));
    let sink = log.clone();
    // The production connector and times: the TCP path is what this test is about.
    let service =
        Service::open(&settings, Demo::new(), Box::new(move |line| sink.lock().unwrap().push(line.to_string())))
            .unwrap()
            .with_clock(site.service_clock());
    let call = signed_call_at(&pki, "do it", &[], "demo", site.now(), 30);
    let tool = ToolCall { name: &call.0, params: &call.1, claim: None, call: &call.2, call_sig: &call.3 };
    match service.handle(&tool, &AtomicBool::new(false)) {
        Handled::Outcome { outcome, .. } => assert_eq!(outcome, Outcome::Declined, "{:?}", log.lock().unwrap()),
        other => panic!("{other:?}"),
    }
}

// ---------------------------------------------------------------------------
// What pledge needs of the same TLS client: the binding for its sign-in
// ---------------------------------------------------------------------------

#[test]
fn both_ends_of_one_connection_export_the_same_32_bytes_and_two_connections_export_different_ones() {
    use crate::broker_tls::{TlsLines, Wire, client_config};
    let tls = TestTls::new("broker.test");
    let (sink, exported) = std::sync::mpsc::channel();
    let broker = ScriptedBroker::start_with(tls.server(), tls.root_pem().to_owned(), move |conn: &mut Conn| {
        // Reading drives the handshake; the client sends a line once it is through.
        if matches!(conn.read(), Got::Line(_)) {
            let _ = sink.send(conn.binding());
        }
    });
    let config = client_config(tls.root_pem()).unwrap();
    let mut client_side = Vec::new();
    let mut server_side = Vec::new();
    for _ in 0..2 {
        let wire: Box<dyn Wire> = Box::new(UnixStream::connect(broker.socket()).unwrap());
        let mut lines = TlsLines::connect(config.clone(), "broker.test", wire, HANG_GUARD).unwrap();
        client_side.push(lines.export_binding().unwrap());
        lines.write_line(b"x\n", HANG_GUARD).unwrap();
        server_side.push(recv("the broker's side of the connection exports", &exported));
    }
    assert_eq!(client_side, server_side, "one connection, one value at both ends");
    assert_ne!(client_side[0], client_side[1], "two connections, two values");
    assert_ne!(client_side[0], [0_u8; 32], "and it is not nothing");
}

// ---------------------------------------------------------------------------
// The kit's own promises
// ---------------------------------------------------------------------------

#[test]
fn the_kit_makes_new_directories_and_removes_them_when_what_made_them_is_dropped() {
    let broker = ScriptedBroker::start(|_: &mut Conn| {});
    let socket_dir = broker.socket().parent().unwrap().to_path_buf();
    assert!(socket_dir.is_dir());
    let other = ScriptedBroker::start(|_: &mut Conn| {});
    assert_ne!(other.socket(), broker.socket(), "each broker has a directory of its own");
    drop(broker);
    assert!(!socket_dir.exists(), "the broker's directory is gone with it");
    let site = Site::new("jan");
    let clone = site.clone();
    let key_dir = site.confirmed.parent().unwrap().to_path_buf();
    assert!(key_dir.is_dir() && clone.confirmed.is_file());
    drop(site);
    assert!(key_dir.is_dir(), "a clone keeps it");
    drop(clone);
    assert!(!key_dir.exists(), "the site's directory is gone with the last clone");
    // The clock is one: frozen until it is moved, and every clone and the service's reader see the same.
    let site = Site::new("jan");
    let (clone, read) = (site.clone(), site.service_clock());
    let before = site.now();
    assert_eq!((clone.now(), read().unix()), (before, before));
    clone.advance(90);
    assert_eq!((site.now(), read().unix()), (before + 90, before + 90));
}
