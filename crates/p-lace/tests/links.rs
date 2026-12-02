//! SPEC 3.4: link templates. Values are percent-encoded whatever the template does, the result must be an http(s) URL,
//! a template that does not parse is refused, one that does not render or gives something else is dropped.

use std::collections::BTreeMap;

use p_lace::links::{KindLinks, check_syntax, render_links};
use p_lace::model::{Actor, ResourceDef, Surface};
use p_lace::{Code, Core, MemStore, Policy};
use serde_json::json;

fn def(links: &[(&str, &str)]) -> ResourceDef {
    let links: Vec<_> = links.iter().map(|(t, u)| json!({"title": t, "url": u})).collect();
    serde_json::from_value(json!({
        "id": "ws01", "kind": "workstation", "name": "Workstation 01", "labels": {"room": "r101", "team": "rt"},
        "attributes": {"cpu": "16 cores", "memory_gib": 128, "gpus": ["GPU A", "GPU B"]}, "links": links
    }))
    .unwrap()
}

fn shown(links: &[(&str, &str)]) -> Vec<String> {
    render_links(&def(links), &KindLinks::new()).shown.into_iter().map(|l| l.url).collect()
}

#[test]
fn the_example_of_the_spec_renders() {
    assert_eq!(
        shown(&[("Dashboard", "https://grafana.example.org/d/node?var-instance={{ id }}.example.org")]),
        vec!["https://grafana.example.org/d/node?var-instance=ws01.example.org"]
    );
    assert_eq!(shown(&[("a", "https://x/{{ kind }}/{{ name }}")]), vec!["https://x/workstation/Workstation%2001"]);
    assert_eq!(shown(&[("a", "http://x/{{ labels.room }}/{{ attributes.memory_gib }}")]), vec!["http://x/r101/128"]);
    assert_eq!(shown(&[("a", "HTTPS://x/")]), vec!["HTTPS://x/"], "the scheme is not case sensitive");
}

#[test]
fn a_value_cannot_break_out_of_its_parameter() {
    let nasty = "a&b=c#d\"e' f/%ü\n<>\\?";
    let mut d = def(&[("a", "https://x/d?room={{ labels.room }}&team=1")]);
    d.labels.insert("room".into(), nasty.into());
    let url = &render_links(&d, &KindLinks::new()).shown[0].url;
    assert_eq!(url, "https://x/d?room=a%26b%3Dc%23d%22e%27%20f%2F%25%C3%BC%0A%3C%3E%5C%3F&team=1");
    assert_eq!(url.matches('&').count(), 1, "the one separator the template wrote");
    assert!(!url.contains('#') && !url.contains(' ') && !url.contains('"') && !url.contains('\n'));
    // unreserved characters are kept
    d.labels.insert("room".into(), "Az09-._~".into());
    assert_eq!(render_links(&d, &KindLinks::new()).shown[0].url, "https://x/d?room=Az09-._~&team=1");
}

#[test]
fn no_filter_lifts_the_encoding() {
    for template in [
        "https://x/{{ labels.room|safe }}",
        "https://x/{{ labels.room|e }}",
        "https://x/{{ labels.room|upper|safe }}",
        "https://x/{{ '&#/'|safe }}",
        "https://x/{{ '&#/' ~ labels.room }}",
    ] {
        let mut d = def(&[("a", template)]);
        d.labels.insert("room".into(), "&#/".into());
        let set = render_links(&d, &KindLinks::new());
        let url = &set.shown.first().unwrap_or_else(|| panic!("{template}: {:?}", set.dropped)).url;
        let path = url.strip_prefix("https://x/").unwrap();
        assert!(!path.contains(['&', '#', '/']), "{template}: {url}");
    }
}

#[test]
fn structured_attributes_are_text_and_encoded() {
    let urls = shown(&[("a", "https://x/{{ attributes.cpu }}"), ("b", "https://x/{{ attributes.gpus }}")]);
    assert_eq!(urls[0], "https://x/16%20cores");
    assert!(!urls[1].contains(['[', ']', ' ', '"']), "{}", urls[1]);
}

#[test]
fn a_result_that_is_not_an_http_url_is_dropped_not_refused() {
    let bad = [
        ("js", "javascript:alert({{ id }})"),
        ("ftp", "ftp://x/{{ id }}"),
        ("rel", "/d/{{ id }}"),
        ("proto", "//evil/{{ id }}"),
        ("nohost", "https:///{{ id }}"),
        ("empty host", "https://?x={{ id }}"),
        ("scheme from a value", "{{ labels.room }}://x"),
        ("space", "https://x/a b"),
        ("newline", "https://x/a\nb"),
        ("bidi", "https://x/\u{202e}"),
        ("unknown name", "https://x/{{ nope }}"),
        ("unknown label", "https://x/{{ labels.missing }}"),
        ("include", "https://x/{% include 'f' %}"),
        ("unknown filter", "https://x/{{ id|nofilter }}"),
        ("too long", &format!("https://x/{}", "a".repeat(2000))),
    ];
    let good = ("ok", "https://x/{{ id }}");
    let links: Vec<(&str, &str)> = bad.iter().copied().chain([good]).collect();
    let set = render_links(&def(&links), &KindLinks::new());
    assert_eq!(set.shown.iter().map(|l| l.title.as_str()).collect::<Vec<_>>(), vec!["ok"]);
    let dropped: Vec<&str> = set.dropped.iter().map(|d| d.title.as_str()).collect();
    assert_eq!(dropped, bad.iter().map(|(t, _)| *t).collect::<Vec<_>>());
    for d in &set.dropped {
        assert!(!d.why.is_empty() && !d.why.contains("alert") && !d.why.contains("evil"), "{d:?}");
    }
}

#[test]
fn a_dropped_links_title_is_escaped_in_the_report() {
    let set = render_links(&def(&[("t\u{202e}\u{85}itle", "ftp://x")]), &KindLinks::new());
    assert!(set.dropped[0].title.contains("\\u{202e}") && !set.dropped[0].title.contains('\u{202e}'));
}

#[test]
fn a_template_that_works_too_hard_is_stopped() {
    let set = render_links(
        &def(&[(
            "loop",
            "https://x/{% for i in range(100000) %}{% for j in range(100000) %}a{% endfor %}{% endfor %}",
        )]),
        &KindLinks::new(),
    );
    assert!(set.shown.is_empty());
    assert_eq!(set.dropped[0].why, "the template is too complex");
}

#[test]
fn syntax() {
    for ok in ["https://x/{{ id }}", "https://x/{% if labels.room %}a{% endif %}", "plain text"] {
        assert!(check_syntax(ok).is_ok(), "{ok}");
    }
    for bad in ["", "https://x/{{ id ", "https://x/{% if %}", "https://x/{% for %}", "{{ 1 + }}", &"a".repeat(2001)] {
        assert!(check_syntax(bad).is_err(), "{bad}");
    }
}

fn boss() -> Actor {
    Actor::new("boss", &["site-admins"], Surface::Cli)
}

fn core(kind_links: KindLinks) -> Core<MemStore> {
    Core::new(MemStore::new(), Policy { admin_groups: vec!["site-admins".into()], kind_links, ..Policy::default() })
}

fn at(secs: i64) -> jiff::Timestamp {
    jiff::Timestamp::from_second(1_800_000_000 + secs).unwrap()
}

#[test]
fn a_template_that_does_not_parse_is_refused_when_the_resource_is_defined_and_the_text_is_not_echoed() {
    let core = core(KindLinks::new());
    let mut d = def(&[("a", "https://x/SECRET{{ id ")]);
    d.id = "n1".into();
    let e = core.create_resource(&boss(), d, at(0)).unwrap_err();
    assert_eq!(e.code(), Some(Code::Invalid));
    assert!(e.to_string().contains("links") && !e.to_string().contains("SECRET"), "{e}");
    // a status query is a template too
    let d: ResourceDef =
        serde_json::from_value(json!({"id": "n2", "kind": "k", "status": {"query": "up{instance=\"{{ id\"}"}}))
            .unwrap();
    assert_eq!(core.create_resource(&boss(), d, at(0)).unwrap_err().code(), Some(Code::Invalid));
    let d: ResourceDef = serde_json::from_value(json!({"id": "n3", "kind": "k", "status": {"query": "up{instance=\"{{ id }}.example.org:9100\"}", "facts": {"cpu": "node_cpu{host=\"{{ id }}\"}"}}})).unwrap();
    assert!(core.create_resource(&boss(), d, at(0)).is_ok(), "PromQL braces are not template syntax");
}

#[test]
fn server_wide_templates_apply_to_every_resource_of_their_kind() {
    let mut kl = KindLinks::new();
    kl.insert(
        "workstation".into(),
        BTreeMap::from([
            ("dashboard".to_owned(), "https://grafana.example.org/d/node?var-host={{ id }}".to_owned()),
            ("bad".to_owned(), "ftp://x".to_owned()),
        ]),
    );
    let core = core(kl);
    let mut a = def(&[("own", "https://own/{{ id }}")]);
    a.id = "ws01".into();
    let mut b = def(&[]);
    b.id = "ws02".into();
    let mut other = def(&[]);
    other.id = "rt03".into();
    other.kind = "realtime-host".into();
    for d in [a, b, other] {
        core.create_resource(&boss(), d, at(0)).unwrap();
    }
    let set = core.links("ws01").unwrap();
    assert_eq!(
        set.shown.iter().map(|l| (l.title.as_str(), l.url.as_str())).collect::<Vec<_>>(),
        vec![("own", "https://own/ws01"), ("dashboard", "https://grafana.example.org/d/node?var-host=ws01")]
    );
    assert_eq!(set.dropped.len(), 1);
    assert_eq!(core.links("ws02").unwrap().shown[0].url, "https://grafana.example.org/d/node?var-host=ws02");
    assert!(core.links("rt03").unwrap().shown.is_empty());
    assert_eq!(core.links("nope").unwrap_err().code(), Some(Code::UnknownResource));
}

#[test]
fn the_configuration_carries_and_checks_the_server_wide_templates() {
    let c = p_lace::config::Config::parse(
        b"[links.workstation]\ndashboard = \"https://grafana.example.org/d/node?var-host={{ id }}\"\n",
    )
    .unwrap();
    assert_eq!(
        c.policy().kind_links["workstation"]["dashboard"],
        "https://grafana.example.org/d/node?var-host={{ id }}"
    );
    let e = p_lace::config::Config::parse(b"[links.workstation]\ndashboard = \"https://x/SECRET{{ id\"\n")
        .unwrap_err()
        .to_string();
    assert!(e.contains("links.workstation.dashboard") && !e.contains("SECRET"), "{e}");
}
