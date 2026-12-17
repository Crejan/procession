//! The site CA's revocation list the broker carries to pledge (`tls_crl`): handed on after the standing, again when the file
//! changed, judged in form only.

mod common;

use common::*;
use p_act::crl_testkit::{Life, SiteCa};
use p_act::tls_crl::TlsCrl;
use p_age::admin::{Command, Reply, execute};
use p_age::core::TlsCrlStatus;

fn pem_of(text: &str) -> String {
    TlsCrl::parse(text).unwrap().to_pem()
}

#[tokio::test]
async fn a_connected_pledge_gets_the_list_after_the_standing_and_once_on_change_and_a_file_that_is_no_list_is_not_taken()
 {
    let ca = SiteCa::new();
    let (first, second) = (ca.crl(1, Life::Current, &[7]), ca.crl(2, Life::Current, &[7, 8]));
    let w = World::with_tls_crl(Some(&first));
    let mut jan = open_pledge(&w).await;
    jan.connect_as("jan", &w.jan_connection).await;
    // After the standing: the list as the file has it, unjudged, in a message of its own.
    let v = jan.recv().await;
    assert_eq!((v["type"].as_str(), v["schema_version"].as_u64()), (Some("tls-crl"), Some(1)));
    assert_eq!(v["crl"], pem_of(&first));
    // The file is read again once a minute and when it is another file: nothing changed, nothing is sent.
    w.clock.advance(61);
    w.broker.sweep().await;
    expect_nothing(&mut jan).await;
    w.put_tls_crl(&second);
    w.clock.advance(30);
    w.broker.sweep().await;
    expect_nothing(&mut jan).await;
    w.clock.advance(31);
    w.broker.sweep().await;
    assert_eq!(jan.recv().await["crl"], pem_of(&second));
    // A file that fails the form is not taken: nothing is sent and the list held stays (the broker does not verify it:
    // a list of another root passes here, and pledge is the one that refuses it).
    for bad in ["", "not a list", &ca.crl(3, Life::Current, &[]).replace("X509 CRL", "CERTIFICATE")] {
        w.put_tls_crl(bad);
        w.clock.advance(61);
        w.broker.sweep().await;
        expect_nothing(&mut jan).await;
    }
    let Reply::Status(s) = execute(&w.broker, Command::Status).await else { panic!("status") };
    let held = TlsCrl::parse(&second).unwrap();
    assert_eq!(
        s.tls_crl,
        Some(TlsCrlStatus { number: Some(2), next_update: held.next_update().map(|t| t.to_string()) })
    );
    // A pledge that signs in later is sent the list that is held.
    let mut eva = open_pledge(&w).await;
    eva.connect_as("eva", &w.eva_connection).await;
    assert_eq!(eva.recv().await["crl"], pem_of(&second));
}
