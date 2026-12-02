//! SPEC 5: identity from proxy headers by the TCP peer, from the Unix socket, with real credentials where the system
//! gives them.

use std::net::IpAddr;
use std::os::unix::net::UnixStream;

use p_lace::config::ServerConfig;
use p_lace::identity::{
    LocalAccounts, ProxyError, ProxyTrust, SocketError, SystemAccounts, socket_actor, socket_identity,
};
use p_lace::model::Surface;

fn trust() -> ProxyTrust {
    ProxyTrust::new(&ServerConfig::default()).unwrap()
}

fn ip(s: &str) -> IpAddr {
    s.parse().unwrap()
}

const ALICE: &[(&str, &str)] = &[
    ("Remote-User", "alice"),
    ("Remote-Groups", "users, ws-users,,users"),
    ("Remote-Name", "Alice A"),
    ("Remote-Email", "alice@example.org"),
];

#[test]
fn a_trusted_peer_asserts_a_person() {
    for peer in ["127.0.0.1", "::1", "::ffff:127.0.0.1"] {
        let id = trust().identify(ip(peer), ALICE).unwrap().unwrap();
        assert_eq!(
            (id.login.as_str(), id.name.as_str(), id.mail.as_str()),
            ("alice", "Alice A", "alice@example.org"),
            "{peer}"
        );
        assert_eq!(id.groups, vec!["users", "ws-users"], "split, trimmed, empty dropped, once each");
    }
    let a = trust().identify(ip("127.0.0.1"), ALICE).unwrap().unwrap().actor(Surface::Web);
    assert_eq!((a.login.as_str(), a.surface, a.is_root, a.can_administer()), ("alice", Surface::Web, false, true));
}

#[test]
fn header_names_are_case_insensitive_and_configurable() {
    let h = [("remote-user", "bob"), ("REMOTE-GROUPS", "g")];
    assert_eq!(trust().identify(ip("127.0.0.1"), &h).unwrap().unwrap().groups, vec!["g"]);
    let cfg = ServerConfig {
        user_header: "X-Auth-User".into(),
        groups_header: "X-Auth-Groups".into(),
        ..ServerConfig::default()
    };
    let t = ProxyTrust::new(&cfg).unwrap();
    let id = t.identify(ip("127.0.0.1"), &[("x-auth-user", "carol"), ("X-AUTH-GROUPS", "a,b")]).unwrap().unwrap();
    assert_eq!((id.login.as_str(), id.groups.len()), ("carol", 2));
    // the default names mean nothing to it now, and are refused from an untrusted peer? no: they are not identity headers
    assert_eq!(t.identify(ip("10.9.9.9"), &ALICE[..2]).unwrap(), None);
}

#[test]
fn identity_headers_from_any_other_peer_are_refused_not_anonymous() {
    for peer in ["10.0.0.1", "192.168.1.1", "::2", "2001:db8::1", "::ffff:10.0.0.1"] {
        for one in ALICE {
            assert_eq!(trust().identify(ip(peer), &[*one]), Err(ProxyError::UntrustedPeer), "{peer} {one:?}");
        }
        assert_eq!(trust().identify(ip(peer), ALICE), Err(ProxyError::UntrustedPeer));
    }
}

#[test]
fn x_forwarded_for_is_never_read() {
    let t = trust();
    // an untrusted peer claiming to be behind a trusted address gains nothing
    assert_eq!(
        t.identify(ip("10.0.0.1"), &[("X-Forwarded-For", "127.0.0.1"), ("Remote-User", "root")]),
        Err(ProxyError::UntrustedPeer)
    );
    // and forwarded-for alone is not an identity header
    assert_eq!(
        t.identify(ip("10.0.0.1"), &[("X-Forwarded-For", "127.0.0.1"), ("Forwarded", "for=127.0.0.1")]),
        Ok(None)
    );
    // a trusted peer with a foreign forwarded address is still trusted by its own address
    assert!(t.identify(ip("127.0.0.1"), &[("X-Forwarded-For", "10.0.0.1"), ("Remote-User", "a")]).unwrap().is_some());
}

#[test]
fn no_identity_is_none_from_anyone() {
    for peer in ["127.0.0.1", "10.0.0.1"] {
        assert_eq!(trust().identify(ip(peer), &[("Accept", "x")]), Ok(None));
        assert_eq!(trust().identify(ip(peer), &[]), Ok(None));
    }
    // a trusted peer without a login, or with an empty one: the entrance answers 401
    assert_eq!(trust().identify(ip("127.0.0.1"), &[("Remote-Groups", "users")]), Ok(None));
    assert_eq!(trust().identify(ip("127.0.0.1"), &[("Remote-User", "  ")]), Ok(None));
}

#[test]
fn trusted_proxies_are_addresses_or_prefixes() {
    let cfg = ServerConfig {
        trusted_proxies: vec!["10.1.0.0/16".into(), "192.0.2.7".into(), "2001:db8::/32".into()],
        ..ServerConfig::default()
    };
    let t = ProxyTrust::new(&cfg).unwrap();
    for (peer, yes) in [
        ("10.1.200.3", true),
        ("10.2.0.1", false),
        ("192.0.2.7", true),
        ("192.0.2.8", false),
        ("2001:db8::5", true),
        ("127.0.0.1", false),
    ] {
        assert_eq!(t.is_trusted(ip(peer)), yes, "{peer}");
    }
    let bad = ServerConfig { trusted_proxies: vec!["nonsense".into()], ..ServerConfig::default() };
    assert!(ProxyTrust::new(&bad).is_err());
}

#[test]
fn malformed_values_are_refused_whole() {
    let t = trust();
    let from = ip("127.0.0.1");
    let cases: Vec<Vec<(&str, &str)>> = vec![
        vec![("Remote-User", "a"), ("Remote-User", "b")],
        vec![("Remote-User", "a"), ("Remote-Groups", "x"), ("Remote-Groups", "y")],
        vec![("Remote-User", "a"), ("Remote-Name", "n"), ("Remote-Name", "m")],
        vec![("Remote-User", "a b")],
        vec![("Remote-User", "a\u{7}")],
        vec![("Remote-User", "a\u{202e}")],
        vec![("Remote-User", "a"), ("Remote-Name", "x\u{85}y")],
        vec![("Remote-User", "a"), ("Remote-Name", "\u{202e}")],
        vec![("Remote-User", "a"), ("Remote-Email", "m\ny")],
        vec![("Remote-User", "\u{85}a")],
        vec![("Remote-User", "a\u{85}")],
    ];
    for h in cases {
        assert!(matches!(t.identify(from, &h), Err(ProxyError::Malformed(_))), "{h:?}");
    }
    let many: String = (0..300).map(|i| format!("g{i}")).collect::<Vec<_>>().join(",");
    assert_eq!(
        t.identify(from, &[("Remote-User", "a"), ("Remote-Groups", &many)]),
        Err(ProxyError::Malformed("groups"))
    );
}

#[test]
fn a_group_that_does_not_fit_is_left_out_on_the_proxy_path() {
    let h = [("Remote-User", "alice"), ("Remote-Groups", "users,bad group,a:b,staff\u{85},\u{202e}x,wheel")];
    let id = trust().identify(ip("127.0.0.1"), &h).unwrap().unwrap();
    assert_eq!(
        (id.login.as_str(), id.groups),
        ("alice", vec!["users".to_owned(), "wheel".to_owned()]),
        "left out, never trimmed into a fit"
    );
}

#[test]
fn a_login_with_no_groups_is_a_person_in_no_group() {
    let id = trust().identify(ip("127.0.0.1"), &[("Remote-User", "nobody")]).unwrap().unwrap();
    assert!(id.groups.is_empty() && id.name.is_empty() && id.mail.is_empty());
}

// --- the Unix socket ---------------------------------------------------------------------------------------

struct Fake;
impl LocalAccounts for Fake {
    fn login(&self, uid: u32) -> Option<String> {
        match uid {
            0 => Some("root".into()),
            1000 => Some("alice".into()),
            2000 => Some("bad login".into()),
            3000 => Some("carol".into()),
            _ => None,
        }
    }
    fn groups(&self, login: &str, _gid: u32) -> Result<Vec<String>, std::io::Error> {
        match login {
            "alice" => Ok(vec!["users".into(), "bad group".into(), "wheel".into()]),
            "carol" => Err(std::io::Error::other("directory down")),
            _ => Ok(vec![]),
        }
    }
}

#[test]
fn a_local_account_is_its_passwd_name_with_its_groups_and_root_administers() {
    let (id, root) = socket_identity(1000, 100, &Fake).unwrap();
    assert_eq!((id.login.as_str(), root), ("alice", false));
    assert_eq!(id.groups, vec!["users", "wheel"], "a group name the register cannot carry is dropped");
    let a = socket_actor(0, 0, &Fake).unwrap();
    assert!(a.is_root && a.login == "root" && a.surface == Surface::Cli);
    assert_eq!(socket_actor(4242, 0, &Fake).unwrap_err(), SocketError::NoAccount);
    assert_eq!(socket_actor(2000, 0, &Fake).unwrap_err(), SocketError::BadLogin);
    // a database that cannot answer is not "no groups": the request is refused as unavailable
    assert_eq!(socket_actor(3000, 0, &Fake).unwrap_err(), SocketError::GroupsUnavailable);
    // but root with a failing group lookup is not special-cased either
    struct Down;
    impl LocalAccounts for Down {
        fn login(&self, _: u32) -> Option<String> {
            Some("root".into())
        }
        fn groups(&self, _: &str, _: u32) -> Result<Vec<String>, std::io::Error> {
            Err(std::io::Error::other("x"))
        }
    }
    assert_eq!(socket_actor(0, 0, &Down).unwrap_err(), SocketError::GroupsUnavailable);
}

#[test]
fn the_identity_of_a_real_unix_peer_is_the_kernels() {
    let (a, _b) = UnixStream::pair().unwrap();
    let peer = match p_ermit::peer::Peer::read(&a) {
        Ok(p) => p,
        Err(e) if e.is_unsupported() => {
            eprintln!("SKIPPED: peer credentials are not supported here");
            assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
            return;
        }
        Err(e) => panic!("{e}"),
    };
    assert_eq!(peer.uid(), p_ermit::peer::own_uid());
    let Some(login) = p_ermit::peer::account_of(peer.uid()) else {
        eprintln!("SKIPPED: this uid has no account");
        assert!(std::env::var_os("PLACE_TESTS_STRICT").is_none(), "strict mode: a skipped test is a failure");
        return;
    };
    let actor = socket_actor(peer.uid(), peer.gid(), &SystemAccounts).unwrap();
    assert_eq!(actor.login, login);
    assert_eq!(actor.is_root, peer.uid() == 0);
    // the groups are those p-ermit reads for the account, and the account is in at least its primary group's list
    assert_eq!(
        actor.groups,
        p_ermit::peer::account_groups(&login, peer.gid())
            .unwrap_or_default()
            .into_iter()
            .filter(|g| !g.contains(char::is_whitespace))
            .collect::<Vec<_>>()
    );
}
