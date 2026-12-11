//! The same lines inside real TLS 1.3 (rustls, the `ring` provider), over in-memory streams: the
//! sandbox cannot bind TCP ports, so the TCP listener (`net::listen`) was never run here.

mod common;

use std::sync::Arc;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use common::*;
use p_act::Document;
use p_act::broker::{
    TLS_CRYPTO_PROVIDER, TLS_EXPORTER_CONTEXT, TLS_EXPORTER_LABEL, TLS_EXPORTER_LENGTH, TLS_PROTOCOL_VERSION,
};
use p_act::exchange::{ClearancePolicy, Message};
use p_age::net::{Lines, serve_tls};
use p_age::testing::TestPki;
use p_age::tls::client_config;
use rustls_pki_types::ServerName;
use rustls_pki_types::pem::PemObject;
use tokio::io::{AsyncWriteExt, duplex};
use tokio_rustls::TlsConnector;

fn pki() -> TestPki {
    TestPki::new(&["broker.test"])
}

fn acceptor(p: &TestPki) -> tokio_rustls::TlsAcceptor {
    p.acceptor()
}

/// The next line from the broker, inside TLS.
async fn next_line<R: tokio::io::AsyncRead + Unpin>(lines: &mut Lines<R>) -> Vec<u8> {
    guarded("a line over TLS", lines.read(None)).await.unwrap().unwrap()
}

#[tokio::test]
async fn a_pledge_signs_in_over_tls_with_the_binding_both_ends_export() {
    let w = World::new();
    let p = pki();
    let (client_end, server_end) = duplex(1 << 20);
    tokio::spawn(serve_tls(server_end, acceptor(&p), Arc::clone(&w.broker)));
    let connector = TlsConnector::from(client_config(p.root_pem.as_bytes()).unwrap());
    let tls = connector.connect(ServerName::try_from("broker.test").unwrap(), client_end).await.unwrap();
    // what p-act says both ends agree on: the protocol version, and the crypto provider this crate is built with
    // (rustls spells the version `TLSv1_3`, the constant `TLSv1.3`)
    let negotiated = tls.get_ref().1.protocol_version().and_then(|v| v.as_str()).map(|s| s.replace('_', "."));
    assert_eq!(negotiated.as_deref(), Some(TLS_PROTOCOL_VERSION));
    assert_eq!(TLS_CRYPTO_PROVIDER, "ring", "tls.rs builds its configurations on rustls' ring provider");
    let mut binding = [0u8; TLS_EXPORTER_LENGTH];
    tls.get_ref().1.export_keying_material(&mut binding, TLS_EXPORTER_LABEL, TLS_EXPORTER_CONTEXT).unwrap();
    let (rd, wr) = tokio::io::split(tls);
    let mut lines = Lines::new(rd, HANG_GUARD);
    let mut wr = wr;

    wr.write_all(b"{\"schema_version\":1,\"type\":\"hello\"}\n").await.unwrap();
    let challenge: serde_json::Value = serde_json::from_slice(&next_line(&mut lines).await).unwrap();
    let nonce = challenge["nonce"].as_str().unwrap();
    // the signature is over the binding of this connection: it is accepted here
    let line = signin_message("jan", &w.jan_connection, nonce, binding);
    wr.write_all(&[serde_json::to_vec(&line).unwrap(), b"\n".to_vec()].concat()).await.unwrap();
    let ready: serde_json::Value = serde_json::from_slice(&next_line(&mut lines).await).unwrap();
    assert_eq!(ready["type"], "ready");
}

#[tokio::test]
async fn a_sign_in_made_for_another_tls_connection_is_refused() {
    let w = World::new();
    let p = pki();
    let (client_end, server_end) = duplex(1 << 20);
    tokio::spawn(serve_tls(server_end, acceptor(&p), Arc::clone(&w.broker)));
    let connector = TlsConnector::from(client_config(p.root_pem.as_bytes()).unwrap());
    let tls = connector.connect(ServerName::try_from("broker.test").unwrap(), client_end).await.unwrap();
    let (rd, mut wr) = tokio::io::split(tls);
    let mut lines = Lines::new(rd, HANG_GUARD);
    wr.write_all(b"{\"schema_version\":1,\"type\":\"hello\"}\n").await.unwrap();
    let challenge: serde_json::Value = serde_json::from_slice(&next_line(&mut lines).await).unwrap();
    // a binding exported from some other connection (here: made up), correctly signed
    let doc = connection_doc("jan", challenge["nonce"].as_str().unwrap(), [9u8; 32]).as_bytes().to_vec();
    let sig = p_act::sign::sign_connection(&p_act::sign::Signer::plain(&w.jan_connection), &doc).unwrap();
    let line = serde_json::json!({"schema_version":1,"type":"signin","doc":STANDARD.encode(&doc),"doc_sig":p_act::sign::signature_to_base64(&sig)});
    wr.write_all(&[serde_json::to_vec(&line).unwrap(), b"\n".to_vec()].concat()).await.unwrap();
    let reply: serde_json::Value = serde_json::from_slice(&next_line(&mut lines).await).unwrap();
    assert_eq!(reply["error"], "signin");
}

#[tokio::test]
async fn a_service_talks_to_the_broker_over_tls_and_a_wrong_root_is_not_trusted() {
    let w = World::new();
    let p = pki();
    let (client_end, server_end) = duplex(1 << 20);
    tokio::spawn(serve_tls(server_end, acceptor(&p), Arc::clone(&w.broker)));
    let connector = TlsConnector::from(client_config(p.root_pem.as_bytes()).unwrap());
    let tls = connector.connect(ServerName::try_from("broker.test").unwrap(), client_end).await.unwrap();
    let (rd, mut wr) = tokio::io::split(tls);
    let mut lines = Lines::new(rd, HANG_GUARD);
    // the delegation is not registered here, so the answer is a refusal: the exchange works through TLS
    let submit = w.submit(1, 120);
    wr.write_all(&submit_line(&submit)).await.unwrap();
    let got = next_line(&mut lines).await;
    let Message::Answer(answer) = Message::parse(&got, ClearancePolicy::Required).unwrap() else { panic!("an answer") };
    assert_eq!(answer.request, hash_of(&submit));

    // a client that trusts another root refuses the broker
    let other = pki();
    let (client_end, server_end) = duplex(1 << 20);
    tokio::spawn(serve_tls(server_end, acceptor(&p), Arc::clone(&w.broker)));
    let wrong = TlsConnector::from(client_config(other.root_pem.as_bytes()).unwrap());
    assert!(wrong.connect(ServerName::try_from("broker.test").unwrap(), client_end).await.is_err());
    // and a client that asks for another name
    let (client_end, server_end) = duplex(1 << 20);
    tokio::spawn(serve_tls(server_end, acceptor(&p), Arc::clone(&w.broker)));
    assert!(connector.connect(ServerName::try_from("elsewhere.test").unwrap(), client_end).await.is_err());
}

#[tokio::test]
async fn a_tls_1_2_client_is_refused_whatever_features_the_build_has() {
    // The restriction is in code (`with_protocol_versions(&[&TLS13])` in `tls.rs`), not in the absence of rustls's
    // `tls12` feature, which another crate in a workspace can switch on: this test has the feature and a client that
    // offers only TLS 1.2.
    let w = World::new();
    let p = pki();
    let mut roots = rustls::RootCertStore::empty();
    for cert in rustls_pki_types::CertificateDer::pem_slice_iter(p.root_pem.as_bytes()) {
        roots.add(cert.unwrap()).unwrap();
    }
    let provider = std::sync::Arc::new(rustls::crypto::ring::default_provider());
    let tls12 = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS12])
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    let (client_end, server_end) = duplex(1 << 20);
    let served = tokio::spawn(serve_tls(server_end, acceptor(&p), Arc::clone(&w.broker)));
    let result =
        TlsConnector::from(Arc::new(tls12)).connect(ServerName::try_from("broker.test").unwrap(), client_end).await;
    assert!(result.is_err(), "a TLS 1.2 handshake must fail");
    served.await.unwrap();
    // and the same broker and root talk TLS 1.3 to a client that offers it
    let (client_end, server_end) = duplex(1 << 20);
    tokio::spawn(serve_tls(server_end, acceptor(&p), Arc::clone(&w.broker)));
    let tls = TlsConnector::from(client_config(p.root_pem.as_bytes()).unwrap())
        .connect(ServerName::try_from("broker.test").unwrap(), client_end)
        .await
        .unwrap();
    assert_eq!(tls.get_ref().1.protocol_version(), Some(rustls::ProtocolVersion::TLSv1_3));
}
