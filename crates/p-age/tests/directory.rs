//! `directory.json` under a running broker: a changed file is taken without a restart, and a file past
//! `directory_max_age_seconds` vouches for nobody. The broker here is built from files by its configuration, as
//! `page serve` builds it, on a clock the test moves. That broker has the connections' own limits, so the tests run on a
//! paused tokio clock: no limit runs out while anything is at work.

mod common;

use std::path::PathBuf;
use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use p_act::exchange::{BrokerReason, ClearancePolicy, Message, Outcome, Refused};
use p_act::sign::{Signer, sign_approval};
use p_age::admin::{Command, EXIT_DEGRADED, EXIT_DONE, Reply, execute, render};
use p_age::config::Config;
use p_age::core::Core;
use p_age::net::Broker;
use p_age::testing::{PersonSpec, SiteBuilder};

struct Live {
    w: World,
    dir: PathBuf,
    broker: Arc<Broker>,
}

/// Who `directory.json` says is active, and jan's groups. eva is always in `ops`.
#[derive(Clone, Copy)]
struct Who {
    eva: bool,
    jan_groups: &'static [&'static str],
}

const BOTH: Who = Who { eva: true, jan_groups: &["ops"] };

fn builder(w: &World, who: Who) -> SiteBuilder {
    let line = |k: &std::path::Path| w.keys.public(k).to_string();
    let jan = PersonSpec::new("jan")
        .keys(&line(&w.jan_confirmed), &line(&w.jan_automatic), &line(&w.jan_delegation), &line(&w.jan_connection))
        .groups(who.jan_groups);
    let eva = PersonSpec::new("eva")
        .keys(&line(&w.eva_confirmed), &line(&w.eva_automatic), &line(&w.eva_delegation), &line(&w.eva_connection))
        .groups(&["ops"]);
    let eva = if who.eva { eva } else { eva.disabled() };
    SiteBuilder::new().person(jan).person(eva).host("a.example", &line(&w.host_key))
}

fn now_text(w: &World) -> String {
    p_act::Timestamp::from_unix(w.clock.unix()).unwrap().to_string()
}

fn write_0644(path: &std::path::Path, text: &str) {
    std::fs::write(path, text).unwrap();
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
}

/// A broker built from a configuration, with `directory.json` made now. `max_age` is the setting, if any.
fn start(max_age: Option<u64>) -> Live {
    let w = World::new();
    let dir = w.keys.path("live");
    std::fs::create_dir(&dir).unwrap();
    std::fs::set_permissions(&dir, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
    builder(&w, BOTH).write(&dir.join("site.json")).unwrap();
    write_0644(&dir.join("directory.json"), &builder(&w, BOTH).directory_json(&now_text(&w)));
    Core::init_state(&dir.join("state/register.json")).unwrap();
    let mut config = serde_json::json!({
        "site": dir.join("site.json"), "listen": ["127.0.0.1:0"], "tls_cert": "unused", "tls_key": "unused",
        "broker_key": w.broker_key, "site_ca": format!("{}.pub", w.site_ca.display()),
        "certificates": w.certs_dir, "state_dir": dir.join("state"), "log": dir.join("log.jsonl"),
    });
    if let Some(max) = max_age {
        config["directory_max_age_seconds"] = max.into();
    }
    write_0644(&dir.join("page.json"), &config.to_string());
    let broker = Config::read(&dir.join("page.json")).unwrap().build_on(w.clock.clone()).unwrap();
    Live { w, dir, broker }
}

impl Live {
    /// Replace `directory.json` as its writer does, by rename.
    fn replace(&self, text: &str) {
        let new = self.dir.join("directory.json.new");
        write_0644(&new, text);
        std::fs::rename(new, self.dir.join("directory.json")).unwrap();
    }

    /// A minute passes and the sweep runs.
    async fn a_minute(&self) {
        self.w.clock.advance(60);
        self.broker.sweep().await;
    }

    async fn status(&self) -> (String, u8) {
        let reply = execute(&self.broker, Command::Status).await;
        assert!(matches!(reply, Reply::Status(_)));
        // as the verb gets it: through the line on `admin.sock`
        render(&Command::Status, &Reply::parse(&reply.encode()).unwrap())
    }

    async fn pledge(&self, person: &str, key: &std::path::Path) -> Client {
        let mut c = open_pledge_on(&self.broker, BINDING).await;
        c.connect_as(person, key).await;
        c
    }

    async fn register(&self, pledge: &mut Client) {
        let cert = self.w.keys.cert_line(&self.w.agent);
        pledge.send_json(serde_json::json!({"schema_version":1,"type":"delegation","cert":cert})).await;
        assert_eq!(pledge.recv_type().await, "registered");
    }

    fn service(&self) -> Client {
        open_service_on(&self.broker)
    }
}

fn standing(notice: &serde_json::Value) -> serde_json::Value {
    assert_eq!(notice["type"], "notice", "{notice}");
    serde_json::from_slice(&STANDARD.decode(notice["doc"].as_str().unwrap()).unwrap()).unwrap()
}

async fn outcome(service: &mut Client) -> Outcome {
    let line = service.recv_raw().await.expect("an answer");
    match Message::parse(&line, ClearancePolicy::Required).unwrap() {
        Message::Answer(a) => a.outcome,
        other => panic!("not an answer: {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_running_broker_takes_a_changed_directory_within_a_minute_and_keeps_what_waits() {
    let live = start(None);
    let w = &live.w;
    let mut jan = live.pledge("jan", &w.jan_connection).await;
    let mut eva = live.pledge("eva", &w.eva_connection).await;
    live.register(&mut jan).await;
    let submit = w.submit(1, 300);
    let mut service = live.service();
    service.send(&submit_line(&submit)).await;
    assert_eq!(jan.recv_type().await, "submit");

    // eva leaves and jan leaves `ops`
    live.replace(&builder(w, Who { eva: false, jan_groups: &[] }).directory_json(&now_text(w)));
    let as_of = now_text(w);
    live.a_minute().await;

    assert_eq!(standing(&jan.recv().await)["groups"], serde_json::json!([]));
    assert_eq!(eva.recv().await["error"], "signin");
    eva.expect_closed().await;
    let mut again = open_pledge_on(&live.broker, BINDING).await;
    again.sign_in("eva", &w.eva_connection).await;
    assert_eq!(again.recv().await["error"], "signin");
    let (text, code) = live.status().await;
    assert!(text.contains(&format!("directory: source model, as of {as_of}")), "{text}");
    assert!(text.contains("directory age seconds: 60 (directory_max_age_seconds: not set)"), "{text}");
    assert_ne!(code, EXIT_DEGRADED, "{text}");
    let log = std::fs::read_to_string(live.dir.join("log.jsonl")).unwrap();
    assert!(log.contains(&format!("directory-loaded:as_of={as_of}")), "{log}");

    // the request that waited across the change is still held; jan has left the group its delegation names, so the
    // approval that comes back is refused (R10 is read at that moment)
    let approval = sign_approval(&Signer::certified(&w.jan_confirmed).unwrap(), submit.request()).unwrap();
    jan.send(&approval_line(submit.hash(), &approval)).await;
    assert_eq!(outcome(&mut service).await, Outcome::Refused(Refused::Broker(BrokerReason::NotEntitled)));
}

#[tokio::test(start_paused = true)]
async fn a_refused_or_missing_directory_leaves_the_held_one_standing() {
    let live = start(None);
    let as_of = now_text(&live.w);
    let held = format!("directory: source model, as of {as_of}");
    live.replace(r#"{"v":1,"source":"model"}"#);
    live.a_minute().await;
    let (text, code) = live.status().await;
    assert!(text.contains(&held), "{text}");
    assert_eq!(code, EXIT_DONE, "{text}");
    std::fs::remove_file(live.dir.join("directory.json")).unwrap();
    live.a_minute().await;
    let (text, code) = live.status().await;
    assert!(text.contains(&held), "{text}");
    assert_eq!(code, EXIT_DONE, "{text}");
    // and the broker still vouches from it
    live.pledge("jan", &live.w.jan_connection).await;
}

#[tokio::test(start_paused = true)]
async fn a_directory_past_its_age_vouches_for_nobody_until_a_newer_one_is_taken() {
    let live = start(Some(120));
    let w = &live.w;
    // eva is not active in the file that will age
    live.replace(&builder(w, Who { eva: false, ..BOTH }).directory_json(&now_text(w)));
    live.a_minute().await;
    let mut jan = live.pledge("jan", &w.jan_connection).await;
    live.register(&mut jan).await;

    live.a_minute().await;
    assert_eq!(live.status().await.1, EXIT_DONE, "at the setting the file is still good");
    w.clock.advance(1);
    // toward services, on the second
    let mut service = live.service();
    service.send(&submit_line(&w.submit(1, 300))).await;
    assert_eq!(outcome(&mut service).await, Outcome::Refused(Refused::Broker(BrokerReason::DirectoryStale)));
    // toward pledges: the connected one is told, and a sign-in is let in without a standing, as with no file
    live.broker.sweep().await;
    let told = jan.recv().await;
    assert_eq!((told["type"].as_str(), told["reason"].as_str()), (Some("not-ready"), Some("directory")), "{told}");
    let mut eva = open_pledge_on(&live.broker, BINDING).await;
    eva.sign_in("eva", &w.eva_connection).await;
    assert_eq!(eva.recv_type().await, "ready");
    assert_eq!(eva.recv_type().await, "not-ready");
    let (text, code) = live.status().await;
    assert_eq!(code, EXIT_DEGRADED, "{text}");
    assert!(text.contains("5  directory.json is too old"), "{text}");
    assert!(text.contains("directory age seconds: 121 (directory_max_age_seconds: 120)"), "{text}");

    // a newer file ends it: the standing without a new sign-in, and no link for a person it does not have
    live.replace(&builder(w, Who { eva: false, ..BOTH }).directory_json(&now_text(w)));
    live.a_minute().await;
    assert_eq!(standing(&jan.recv().await)["to"], "jan");
    assert_eq!(eva.recv().await["error"], "signin");
    assert_eq!(live.status().await.1, EXIT_DONE);
}
