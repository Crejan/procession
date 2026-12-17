//! `/etc/p-lace.toml`: defaults, strictness, errors that name the member and never the value.

use std::os::unix::fs::PermissionsExt;

use p_lace::config::{Config, Dur};

fn parse(s: &str) -> Result<Config, p_lace::config::ConfigError> {
    Config::parse(s.as_bytes())
}

#[test]
fn an_empty_file_is_the_defaults_of_the_spec() {
    let c = parse("").unwrap();
    assert_eq!(c, Config::default());
    let s = &c.server;
    assert_eq!(
        (s.listen.as_str(), s.socket.as_str(), s.database.as_str()),
        ("127.0.0.1:8470", "/run/p-lace/place.sock", "/var/lib/p-lace/place.db")
    );
    assert_eq!(s.trusted_proxies, vec!["127.0.0.1/32", "::1/128"]);
    assert_eq!(
        (s.user_header.as_str(), s.groups_header.as_str(), s.name_header.as_str(), s.email_header.as_str()),
        ("Remote-User", "Remote-Groups", "Remote-Name", "Remote-Email")
    );
    assert_eq!((s.adapter_retries, s.adapter_parallel), (5, 8));
    assert_eq!(c.host.token_file, "/etc/p-lace/host-token");
    assert_eq!(c.host.pam_services, vec!["sshd", "gdm-password", "gdm-fingerprint", "gdm-smartcard", "gdm-authd"]);
    let p = c.policy();
    assert_eq!(p.max_until.as_secs(), 90 * 86400);
    assert_eq!(p.groups_max_age.as_secs(), 7 * 86400);
    assert_eq!(c.server.status_cache.0.as_secs(), 15);
    assert_eq!(c.host.poll.0.as_secs(), 30);
    assert_eq!(c.host.stale_after.0.as_secs(), 900);
}

#[test]
fn the_example_of_the_spec_parses() {
    let c = parse(
        r#"
[server]
listen = "127.0.0.1:8470"
socket = "/run/p-lace/place.sock"
database = "/var/lib/p-lace/place.db"
trusted_proxies = ["127.0.0.1/32", "::1/128", "10.1.2.3"]
user_header = "Remote-User"
admin_groups = ["site-admins"]
max_until = "90d"
token_groups_max_age = "2d"
mcp_listen = ""
prometheus_url = ""

[links.workstation]
dashboard = "https://grafana.example.org/d/node?var-host={{ id }}"

[adapters.dcv]
command = ["/usr/bin/place", "adapter", "dcv"]
timeout = "60s"
ssh_user = "seatmgr"
token_ttl = "8h"

[host]
server = "https://place.example.org"
tls_root = "/etc/p-lace/root.pem"
resource = "ws01"
poll = "30s"
stale_after = "15m"
"#,
    )
    .unwrap();
    assert_eq!(c.server.admin_groups, vec!["site-admins"]);
    assert_eq!(c.policy().groups_max_age.as_secs(), 2 * 86400);
    assert!(c.policy().adapters.contains("dcv"));
    let dcv = &c.adapters["dcv"];
    assert_eq!((dcv.command.len(), dcv.timeout), (3, Dur(jiff::SignedDuration::from_secs(60))));
    assert_eq!(dcv.config["ssh_user"], "seatmgr", "the other keys are the adapter's own settings");
    assert_eq!(dcv.config["token_ttl"], "8h");
    assert!(!dcv.config.contains_key("command"));
    assert_eq!(c.links["workstation"]["dashboard"], "https://grafana.example.org/d/node?var-host={{ id }}");
}

#[test]
fn unknown_and_repeated_keys_are_refused() {
    for bad in [
        "bogus = 1",
        "[server]\nlistn = \"x\"",
        "[host]\nservr = \"x\"",
        "[server]\nlisten = \"127.0.0.1:1\"\nlisten = \"127.0.0.1:2\"",
        "[server]\n[server]",
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn wrong_values_are_refused_naming_the_member_and_never_the_value() {
    let cases = [
        ("[server]\nlisten = \"SECRET-VALUE\"", "server.listen"),
        ("[server]\nmcp_listen = \"SECRET-VALUE\"", "server.mcp_listen"),
        ("[server]\nsocket = \"SECRET-VALUE\"", "server.socket"),
        ("[server]\ntrusted_proxies = [\"SECRET-VALUE\"]", "server.trusted_proxies"),
        ("[server]\nuser_header = \"SECRET VALUE\"", "server.*_header"),
        ("[server]\nuser_header = \"Remote-User\"\ngroups_header = \"remote-user\"", "server.*_header"),
        ("[server]\nadmin_groups = [\"SECRET VALUE\"]", "server.admin_groups"),
        ("[server]\nprometheus_url = \"SECRET-VALUE\"", "server.prometheus_url"),
        ("[server]\nadapter_parallel = 0", "server.adapter_parallel"),
        ("[adapters.dcv]\ncommand = []", "adapters.dcv.command"),
        ("[adapters.dcv]\ncommand = [\"relative\"]", "adapters.dcv.command"),
        ("[adapters.notice]\ncommand = [\"/bin/x\"]", "adapters.notice"),
        ("[adapters.\"BAD NAME\"]\ncommand = [\"/bin/x\"]", "adapters.BAD NAME"),
        ("[links.\"Bad Kind\"]\na = \"b\"", "links"),
        ("[host]\npam_services = [\"SECRET VALUE\"]", "host.pam_services"),
        ("[host]\ntoken_file = \"SECRET-VALUE\"", "host.token_file"),
    ];
    for (doc, member) in cases {
        let e = parse(doc).unwrap_err().to_string();
        assert!(e.contains(member), "{doc}: {e}");
        assert!(!e.contains("SECRET"), "{doc}: {e}");
    }
}

#[test]
fn the_host_servers_url_and_root_follow_the_workspace_rule() {
    for ok in [
        "[host]\nserver = \"http://127.0.0.1:8470\"\n",
        "[host]\nserver = \"http://[::1]:8470\"\n",
        "[host]\nserver = \"https://place.example.org\"\ntls_root = \"/etc/p-lace/root.pem\"\n",
        "[host]\ntls_root = \"/etc/p-lace/root.pem\"\n",
        "",
    ] {
        assert!(parse(ok).is_ok(), "{ok}");
    }
    for (doc, member) in [
        ("[host]\nserver = \"http://localhost:8470\"\n", "host.server"),
        ("[host]\nserver = \"http://place.example.org\"\n", "host.server"),
        ("[host]\nserver = \"https://10.0.0.1\"\ntls_root = \"/r.pem\"\n", "host.server"),
        ("[host]\nserver = \"https://user:SECRET@place.example.org\"\ntls_root = \"/r.pem\"\n", "host.server"),
        ("[host]\nserver = \"https://place.example.org\"\n", "host.tls_root"),
        ("[host]\nserver = \"https://place.example.org\"\ntls_root = \"relative.pem\"\n", "host.tls_root"),
    ] {
        let e = parse(doc).unwrap_err().to_string();
        assert!(e.contains(member) && !e.contains("SECRET"), "{doc}: {e}");
    }
}

#[test]
fn prometheus_url_follows_the_workspace_rule_and_carries_no_credentials() {
    for ok in [
        "[server]\nprometheus_url = \"http://127.0.0.1:9090\"\n",
        "[server]\nprometheus_url = \"https://prom.example.org/prometheus\"\nprometheus_tls_root = \"/etc/p-lace/prom.pem\"\n",
    ] {
        assert!(parse(ok).is_ok(), "{ok}");
    }
    for (doc, member) in [
        (
            "[server]\nprometheus_url = \"https://user:SECRET@prom.example.org\"\nprometheus_tls_root = \"/r.pem\"\n",
            "server.prometheus_url",
        ),
        ("[server]\nprometheus_url = \"http://SECRET.example.org:9090\"\n", "server.prometheus_url"),
        ("[server]\nprometheus_url = \"http://127.0.0.1:9090/?SECRET=1\"\n", "server.prometheus_url"),
        ("[server]\nprometheus_url = \"https://prom.example.org\"\n", "server.prometheus_tls_root"),
    ] {
        let e = parse(doc).unwrap_err().to_string();
        assert!(e.contains(member) && !e.contains("SECRET"), "{doc}: {e}");
    }
}

#[test]
fn durations() {
    for (v, secs) in [("1s", 1), ("90s", 90), ("15m", 900), ("8h", 28_800), ("90d", 7_776_000)] {
        assert_eq!(parse(&format!("[server]\nmax_until = \"{v}\"")).unwrap().server.max_until.0.as_secs(), secs, "{v}");
    }
    for v in ["", "90", "0d", "d", "5x", "-5s", "1.5h", " 5s", "5 s", "9999999999s", "5S"] {
        let e = parse(&format!("[server]\nmax_until = \"{v}\"")).unwrap_err().to_string();
        assert!(e.contains("config") || e.contains("<memory>"), "{e}");
    }
    assert!(parse("[server]\nmax_until = 90").is_err(), "a number is not a duration");
}

#[test]
fn a_file_is_checked_like_every_settings_file() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
    let path = dir.path().join("p-lace.toml");
    // missing: the defaults
    assert_eq!(Config::load(&path).unwrap(), Config::default());
    std::fs::write(&path, "[server]\nadmin_groups = [\"a\"]\n").unwrap();
    for (mode, ok) in [(0o644, true), (0o600, true), (0o664, false), (0o666, false), (0o646, false)] {
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        let r = Config::load(&path);
        assert_eq!(r.is_ok(), ok, "{mode:o}: {r:?}");
        if let Err(e) = r {
            assert!(e.to_string().contains("p-lace.toml"), "names the file: {e}");
        }
    }
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    assert_eq!(Config::load(&path).unwrap().server.admin_groups, vec!["a"]);
    // a member that is wrong: named with the file
    std::fs::write(&path, "[server]\nlisten = \"SECRET-VALUE\"\n").unwrap();
    let e = Config::load(&path).unwrap_err().to_string();
    assert!(e.contains("p-lace.toml") && e.contains("server.listen") && !e.contains("SECRET"), "{e}");
    // too large
    std::fs::write(&path, vec![b'#'; 2 * 1024 * 1024]).unwrap();
    assert!(Config::load(&path).is_err());
    // a symlink or a directory is not a settings file
    let dirpath = dir.path().join("d.toml");
    std::fs::create_dir(&dirpath).unwrap();
    assert!(Config::load(&dirpath).is_err());
}
