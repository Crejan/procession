//! p-robe's dispatcher runs `p_ermit::json::check` over prover's whole object and fails the call on
//! a repeated key, so `prover` must never write one. Writers build structs and maps (keys cannot
//! repeat by construction); `sanitize` is the one place that rewrites keys (it escapes, injectively,
//! and cuts long ones), so it is tested with keys that would collide after the cut, and every golden
//! and the hostile outputs are checked.

mod common;

use std::fs;
use std::path::Path;

use p_rover::ethtool::{EthtoolData, Fixed};
use p_rover::observe::nic;

#[test]
fn every_golden_object_has_no_repeated_key() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden");
    let mut n = 0;
    for e in
        fs::read_dir(dir).unwrap().filter_map(Result::ok).filter(|e| e.path().extension().is_some_and(|x| x == "json"))
    {
        let text = fs::read_to_string(e.path()).unwrap();
        assert!(p_ermit::json::check(&text).is_ok(), "{}", e.path().display());
        n += 1;
    }
    assert!(n >= 10, "{n} goldens");
}

#[test]
fn a_report_with_long_host_keys_has_no_repeated_key() {
    // Driver counter names are host keys; two of them share a 200-character prefix.
    let host = common::Host::new("host3");
    let mut env = host.env(|_| {});
    let prefix = "c".repeat(200);
    let stats = [(format!("{prefix}_missed"), 1), (format!("{prefix}_dropped"), 2)].into_iter().collect();
    env.ethtool = Box::new(Fixed::with("lan0", EthtoolData { stats, ..EthtoolData::default() }));
    let r = nic::run(&env, &nic::Args { iface: "lan0".into(), delta: None, all_stats: true }).unwrap();
    let json = serde_json::to_string_pretty(&r).unwrap();
    assert!(p_ermit::json::check(&json).is_ok(), "a repeated key reached the output");
    assert!(json.contains(&format!("{prefix}_missed")) && json.contains(&format!("{prefix}_dropped")));
}
