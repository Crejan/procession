//! `pledge status`: what this pledge is set up for and how it stands, over `control.sock`. No presence check, no secret.

use p_act::Timestamp;
use p_act::sign::PublicKey;
use serde_json::{Value, json};

use crate::setup::PURPOSES;
use crate::setup_client::pin_notice;
use crate::shared::Shared;
use crate::version;

/// The reply's data.
#[must_use]
pub fn of(shared: &Shared) -> Value {
    let config = shared.approvals.config();
    let now = shared.now().unix();
    let delegations = shared.approvals.delegations.all();
    let active = delegations.iter().filter(|d| d.withdrawn.is_none() && now < d.valid_until).count();
    // As of the last standing, also after a restart.
    let pinned = config.broker.as_ref().and_then(|_| shared.broker_state.get().client_release);
    let notice = pinned.as_deref().and_then(|tag| pin_notice(tag, version::release()));
    json!({
        "version": version::VERSION,
        "release": version::release(),
        "commit": version::COMMIT,
        "form": shared.form,
        "protects_nothing": (shared.form == "files")
            .then_some("keys are in files and the person is identified by the program's path"),
        "person": config.person,
        "site": config.broker.as_ref().and_then(|broker| broker.site.clone()),
        "broker": broker(shared),
        "broker_as_of": shared.broker_state.as_of(),
        "tls_crl": tls_crl(shared),
        "pinned_release": pinned,
        "pin_notice": notice,
        "agent_socket": shared.agent_socket.to_str(),
        "purposes": PURPOSES.map(|name| purpose(shared, name)),
        "delegations": {"active": active, "all": delegations.len()},
        "vpn": vpn(shared),
        "keys": shared.keys.read().map_or(0, |keys| keys.len()),
        "programs": shared.policy.lock().map_or(0, |policy| policy.programs().count()),
    })
}

/// The VPN of the bundle pledge was set up with, and the profile it wrote for it; `null` where it was set up with no
/// VPN. What cannot be read is `problem`.
pub(crate) fn vpn(shared: &Shared) -> Value {
    let state = shared.state_dir();
    let site = match crate::vpn_state::site_of(state) {
        Ok(Some(site)) => site,
        Ok(None) => return Value::Null,
        Err(e) => return json!({"code": "unavailable", "problem": e.to_string()}),
    };
    let profile = match crate::vpn_state::written(state) {
        Ok(Some(w)) => json!({
            "written": w.written.to_string(), "certificate_from": w.not_before.to_string(), "identities": w.identities,
            "waits": w.waits,
            "old_ends": w.old_ends.map(|end| end.to_string()),
        }),
        Ok(None) => Value::Null,
        Err(e) => json!({"code": "unavailable", "problem": e.to_string()}),
    };
    let certificate = crate::vpn_state::kept(state).ok().flatten().map(|held| held.not_before.to_string());
    json!({
        "site": site.site,
        "writes_profiles": shared.host.writes_profiles(),
        "certificate_from": certificate,
        "profile": profile,
        "renewal": crate::vpn_renew::status(shared),
    })
}

/// The revocation list pledge holds: its number, when it was made, when its next one is due and whether it is past that. `null`
/// where none is held. A list past its time is used and shown so.
fn tls_crl(shared: &Shared) -> Value {
    let config = shared.approvals.config();
    let Some(broker) = &config.broker else { return Value::Null };
    let Some(list) = shared.broker_state.tls_crl(&broker.tls_root) else { return Value::Null };
    json!({
        "number": list.number(),
        "this_update": list.this_update().to_string(),
        "next_update": list.next_update().map(|t| t.to_string()),
        "past": list.is_past(shared.now()),
    })
}

fn broker(shared: &Shared) -> Value {
    let config = shared.approvals.config();
    let Some(broker) = &config.broker else { return Value::Null };
    let time = |at: i64| Timestamp::from_unix(at).map(|t| t.to_string());
    let link = shared.link();
    let status = link.as_ref().map(|link| link.status());
    let failure = status.and_then(|s| s.last_failure);
    json!({
        "address": broker.address,
        "server_name": broker.name(),
        "connected": status.is_some_and(|s| s.connected),
        "since": status.and_then(|s| s.since).and_then(time),
        "standing": link.is_some_and(|link| link.can_issue()),
        "last_failure": failure.map(|(code, _)| code.as_str()),
        "last_failure_at": failure.and_then(|(_, at)| time(at)),
    })
}

/// One of the four purposes: its key, and whether a certificate the broker sent verifies for that key now. `null` for a
/// purpose the site certifies no key of.
fn purpose(shared: &Shared, purpose: &str) -> Value {
    let key = shared.key_with_purpose(purpose);
    let certified = matches!(purpose, "confirmed" | "automatic").then(|| key.is_some() && certified(shared, purpose));
    json!({
        "purpose": purpose,
        "fingerprint": key.as_ref().map(|key| key.fingerprint.clone()),
        "certificate": certified,
        "ended": key.as_ref().is_some_and(|key| key.ended),
        "blocked": key.is_some_and(|key| shared.broker_state.is_key_blocked(&key.fingerprint)),
    })
}

fn certified(shared: &Shared, purpose: &str) -> bool {
    let config = shared.approvals.config();
    let (Some(person), Some(broker)) = (&config.person, &config.broker) else { return false };
    let Ok(ca) = PublicKey::parse(&broker.site_ca) else { return false };
    shared
        .broker_state
        .certificate_for(purpose)
        .and_then(|line| crate::certs::check(shared, &line, person, &ca, shared.now().unix()).ok())
        .is_some_and(|good| good.role == purpose)
}

/// `data`, with the pages of `services.list` as its `services`, as `pledge status` prints it: what came from outside
/// escaped, one thing a line.
#[must_use]
pub fn text(data: &Value) -> String {
    let show = |value: &Value| value.as_str().map(crate::outside::text);
    let or = |value: &Value, none: &str| show(value).unwrap_or_else(|| none.to_owned());
    let version =
        version::words(&or(&data["version"], "?"), show(&data["release"]).as_deref(), &or(&data["commit"], "unknown"));
    let mut out = format!("pledge {version}\nperson: {}\n", or(&data["person"], "not set"));
    out.push_str(&format!("site: {}\n", or(&data["site"], "not known")));
    if let Some(notice) = show(&data["pin_notice"]) {
        out.push_str(&format!("{notice}\n"));
    }
    let broker = &data["broker"];
    if broker.is_null() {
        out.push_str("broker: not configured\n");
    } else {
        let connected = broker["connected"] == true;
        out.push_str(&format!(
            "broker: {} ({}), {} since {}{}\n",
            or(&broker["address"], "?"),
            or(&broker["server_name"], "?"),
            if connected { "connected" } else { "not connected" },
            or(&broker["since"], "the start"),
            if connected && broker["standing"] != true { ", no standing yet" } else { "" },
        ));
        if let Some(code) = show(&broker["last_failure"]) {
            out.push_str(&format!("  last failure: {code} at {}\n", or(&broker["last_failure_at"], "?")));
        }
    }
    if let Some(number) = data["tls_crl"]["number"].as_u64() {
        out.push_str(&format!(
            "tls revocation list: number {number}, made {}, next update {}{}\n",
            or(&data["tls_crl"]["this_update"], "?"),
            or(&data["tls_crl"]["next_update"], "none stated"),
            if data["tls_crl"]["past"] == true { " (past its time, used all the same)" } else { "" },
        ));
    }
    out.push_str(&format!("SSH agent socket: {}\n", or(&data["agent_socket"], "?")));
    out.push_str("keys:\n");
    for key in data["purposes"].as_array().into_iter().flatten() {
        let mut line = format!("  {:<10} {}", or(&key["purpose"], "?"), or(&key["fingerprint"], "none"));
        match key["certificate"].as_bool() {
            Some(true) => line.push_str("  certified"),
            Some(false) => line.push_str("  no certificate from the broker"),
            None => {}
        }
        for (member, word) in [("ended", "  ended"), ("blocked", "  blocked by the broker")] {
            if key[member] == true {
                line.push_str(word);
            }
        }
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str(&vpn_text(&data["vpn"], &or));
    let services = data["services"].as_array().map_or(&[][..], Vec::as_slice);
    out.push_str(if services.is_empty() { "services of the site: none known\n" } else { "services of the site:\n" });
    for service in services {
        let until = or(&service["until"], "any time");
        let host_certificate = match (service["lapsed"] == true, service["usable"] == true) {
            (true, _) => format!("the host's certificate lapsed at {until}: not used"),
            (false, true) => format!("the host's certificate is good until {until}"),
            (false, false) => "not good by this machine's clock: not used".to_owned(),
        };
        out.push_str(&format!(
            "  {}@{}  {}  entered {}  {host_certificate}\n",
            or(&service["name"], "?"),
            or(&service["host"], "?"),
            or(&service["url"], "?"),
            or(&service["at"], "?"),
        ));
        if service["own_key_differs"] == true {
            out.push_str("    `hosts` in config.json has another key for this host: its requests are refused\n");
        }
    }
    out.push_str(&format!("delegations: {} active of {}\n", data["delegations"]["active"], data["delegations"]["all"]));
    out
}

/// The line about the VPN, if the bundle had one.
fn vpn_text(vpn: &Value, or: &dyn Fn(&Value, &str) -> String) -> String {
    if vpn.is_null() {
        return String::new();
    }
    if !vpn["problem"].is_null() {
        return format!("vpn: cannot be read: {}\n", or(&vpn["problem"], "?"));
    }
    let site = or(&vpn["site"], "?");
    let profile = &vpn["profile"];
    if !profile["problem"].is_null() {
        return format!("vpn: the profile record cannot be read: {}\n", or(&profile["problem"], "?"));
    }
    if profile.is_null() {
        let why = if vpn["writes_profiles"] == true {
            match vpn["certificate_from"].as_str() {
                Some(_) => "none written for the certificate pledge holds",
                None => "no certificate taken yet",
            }
        } else {
            "profiles are written on a Mac only"
        };
        return format!("vpn: {site}: {why}\n{}", renewal_text(&vpn["renewal"], or));
    }
    let names: Vec<String> = profile["identities"].as_array().into_iter().flatten().map(|name| or(name, "?")).collect();
    let from = or(&profile["certificate_from"], "?");
    let stale = match vpn["certificate_from"].as_str() {
        Some(held) if held != from => "; a later certificate was taken since, with no profile for it",
        _ => "",
    };
    let waits = if profile["waits"] == true {
        "; renewed, and waits for you to install it: `pledge vpn profile` opens it"
    } else {
        ""
    };
    format!(
        "vpn: {site}: profile written {} for the certificate from {from}: {}{stale}{waits}\n{}",
        or(&profile["written"], "?"),
        names.join(", "),
        renewal_text(&vpn["renewal"], or),
    )
}

/// The line about the renewal of the certificate pledge holds.
fn renewal_text(renewal: &Value, or: &dyn Fn(&Value, &str) -> String) -> String {
    let (due, end) = (or(&renewal["due"], "?"), or(&renewal["not_after"], "?"));
    let why = or(&renewal["why"], "?");
    match renewal["state"].as_str() {
        None => String::new(),
        Some("scheduled") => format!("vpn: renewal at {due}; the certificate ends {end}\n"),
        Some("due") => format!("vpn: renewal was due {due}; the certificate ends {end}\n"),
        Some("retrying") => format!(
            "vpn: renewal at {due} did not work: {why}; pledge tries again every hour; the certificate ends {end}\n"
        ),
        Some("refused") => format!(
            "vpn: the signer refuses to renew the certificate ({why}): enrol again with a new bundle and one-time code (`pledge setup`); the profile stays until {end}; pledge does not try again\n"
        ),
        Some("unusable") => format!(
            "vpn: the signer's answer to the renewal is not a certificate pledge takes ({why}); tell an administrator; the certificate ends {end}\n"
        ),
        Some("expired") => format!(
            "vpn: the certificate ended {end} and is not renewed after its end: enrol again with a new bundle and one-time code (`pledge setup`)\n"
        ),
        Some(_) => String::new(),
    }
}
