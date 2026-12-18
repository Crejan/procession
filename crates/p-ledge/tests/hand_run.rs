//! The operator's hand run on a Mac is one script, `mac/hand-test/run.sh`, and two pages say what each of its steps
//! runs and shows: the first signed run (`doc/holder-for-a-mac.md`) and the first approval
//! (`doc/first-approval-on-a-mac.md`). Nothing of the run is executed here: this holds the script and the pages to
//! the same steps, the same commands and the same expected words, so that neither changes without the other.

mod common;

use std::process::Command;

use common::{run, text};

#[test]
fn the_hand_run_script_and_its_pages_name_the_same_steps_and_words() {
    let out =
        run(Command::new("sh").args(["mac/hand-test/run.sh", "--check-pages"]).current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its pages differ:\n{}", text(&out));
}

#[test]
fn the_setup_hand_script_and_its_page_name_the_same_steps_and_words() {
    let out = run(Command::new("sh")
        .args(["mac/hand-test/setup-run.sh", "--check-pages"])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its page differ:\n{}", text(&out));
}

#[test]
fn the_vpn_hand_script_and_its_page_name_the_same_steps_and_words() {
    let out = run(Command::new("sh")
        .args(["mac/hand-test/vpn-run.sh", "--check-pages"])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "the script and its page differ:\n{}", text(&out));
}

#[test]
fn the_vpn_hand_scripts_pem_helper_prints_the_first_certificate_of_the_chain_as_pem_and_opens_no_socket() {
    use base64::Engine as _;
    let dir = common::Dir::new("chain-pem");
    let file = dir.join("certificate.json");
    let der = b"\x30\x03\x02\x01\x05 not a real certificate";
    let encoded = base64::engine::general_purpose::STANDARD.encode(der);
    std::fs::write(&file, serde_json::json!({"chain": [encoded, "AAAA"]}).to_string()).expect("a file");
    let out =
        run(Command::new("perl").arg("mac/hand-test/chain-pem.pl").arg(&file).current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "{}", text(&out));
    let wrapped: Vec<String> =
        encoded.as_bytes().chunks(76).map(|c| String::from_utf8(c.to_vec()).expect("ascii")).collect();
    let expected = format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", wrapped.join("\n"));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
}

/// The values are those `openssl x509 -fingerprint -sha256` and `ssh-keygen -lf` give for the bundle's anchors: the
/// scripts put them into the record for the person to compare with what the administrator published.
#[test]
fn the_setup_hand_scripts_bundle_reader_names_whom_a_bundle_is_for_and_its_anchors_fingerprints() {
    let out = run(Command::new("perl")
        .args(["mac/hand-test/bundle-facts.pl", "contrib/noa-lab.pledge"])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    assert!(out.status.success(), "{}", text(&out));
    let expected = "site lab
person noa
expires 2099-01-01T00:00:00Z
broker page.example:8443
server_name page.example
tls_root CC:D6:71:97:64:67:5F:AB:F9:13:8F:C6:46:95:F4:2C:07:21:FF:D6:B5:C4:5A:BC:C7:74:A3:29:8E:D0:96:5F
approvals_ca SHA256:9yZrV32hcySsDjcxxPflrjN+dSVFdX4OJY4BRi1xCXM
ssh_ca SHA256:y1054pQV/92oJHyxC0+CV/lY6ubjfeAiSN0ItuUgNtQ
vpn_domain vpn.lab.example
vpn_key_exchange classical
vpn_client_ca E6:F1:E1:24:04:73:0C:29:D2:00:54:28:21:6E:40:9A:9D:44:13:F3:75:04:03:47:B4:08:3B:65:AB:A3:53:78
backup_login mac-noa on backup.lab.example
backup_host_key SHA256:MSSpFYSXmXl/cyNplk8OGojGIpTO4M3K4Fqaih4OjDg
";
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected);
}
