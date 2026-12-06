//! The key holder for a Mac (`mac/`) as a process, built with its fake, spoken to by this crate's client. The fake's
//! step at a prompt is the last word of the prompt, in brackets. Nothing here starts the holder with the real signer.

use std::fs;
use std::io::Read as _;
use std::net::Shutdown;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use p_act::sign::Namespace;
use p_act::sshsig::{armour_signature, signing_input};

use super::{
    Ask, ChildHolder, Closed, Ending, FailReason, Failure, KeyPurpose, KeyType, MAX_WORDS_CHARS, Protection, Request,
    STOP_GRACE, VERSION, private_socket,
};
use crate::dialog::Wait;
use crate::testing::TestDir;

const AUTHENTICATION: &str = "com.apple.LocalAuthentication";

/// The newest change of a file that goes into the program.
fn newest_source(mac: &Path) -> SystemTime {
    let mut newest = SystemTime::UNIX_EPOCH;
    let mut dirs = vec![mac.join("src")];
    let mut files = vec![mac.join("Makefile")];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).expect("sources") {
            let path = entry.expect("entry").path();
            if path.is_dir() { dirs.push(path) } else { files.push(path) }
        }
    }
    for file in files {
        newest = newest.max(fs::metadata(file).and_then(|m| m.modified()).expect("modified"));
    }
    newest
}

/// The program with the fake, if it is built and not older than its sources. Otherwise the test says SKIPPED, and
/// fails instead under `PLEDGE_REQUIRE_SWIFT_HOLDER` (set, not empty, not `0`).
pub(crate) fn program() -> Option<PathBuf> {
    let mac = Path::new(env!("CARGO_MANIFEST_DIR")).join("mac");
    let program = mac.join("build/pledge-key-holder-fake");
    let why = match fs::metadata(&program).and_then(|m| m.modified()) {
        Err(_) => "is not built",
        Ok(built) if built < newest_source(&mac) => "is older than its sources",
        Ok(_) => return Some(program),
    };
    let why = format!("{} {why}: make -C {} fake", program.display(), mac.display());
    assert!(
        std::env::var_os("PLEDGE_REQUIRE_SWIFT_HOLDER").is_none_or(|v| v.is_empty() || v == "0"),
        "PLEDGE_REQUIRE_SWIFT_HOLDER is set and {why}"
    );
    eprintln!("SKIPPED: {why}");
    None
}

/// A client of a new holder, the version not agreed yet.
fn unagreed(program: &Path) -> ChildHolder {
    let sockets = TestDir::new("swift-socket");
    let mut command = Command::new(program);
    command.stderr(Stdio::null());
    ChildHolder::launch(command, program, sockets.path()).expect("the holder starts")
}

/// A client of a new holder, which says that it asks.
fn holder() -> Option<ChildHolder> {
    let mut client = unagreed(&program()?);
    client.agree(true, None).expect("the version and that it asks");
    Some(client)
}

fn create(client: &mut ChildHolder, purpose: KeyPurpose) -> Vec<u8> {
    client.create(KeyType::EcdsaP256, b"{}", purpose.fitting(), purpose).expect("create")
}

fn system(domain: &str, code: i64, text: &str) -> Failure {
    Failure { reason: FailReason::System, domain: domain.into(), code, text: text.into() }
}

#[test]
fn a_holder_that_asks_is_used_only_where_one_is_expected() {
    let Some(program) = program() else { return };
    assert!(unagreed(&program).agree(false, None).is_err(), "asks, and none that asks was expected");
    let mut client = unagreed(&program);
    assert!(client.list().is_err(), "before the version is agreed");
    client.agree(true, None).expect("agreed");
    for purpose in KeyPurpose::ALL.into_iter().filter(|p| *p != KeyPurpose::NotKept) {
        let other = if purpose.fitting() == Protection::None { Protection::Presence } else { Protection::None };
        assert!(client.create(KeyType::EcdsaP256, b"", other, purpose).is_err(), "{purpose:?} with {other:?}");
        assert!(client.create(KeyType::Ed25519, b"", purpose.fitting(), purpose).is_err(), "Ed25519");
    }
    assert!(client.list().expect("list").is_empty(), "a refused create made nothing");
}

/// Twenty signatures of each kind of key: hand check 7c of the encoding, with a software key.
#[test]
fn what_the_swift_holder_signs_verifies_with_ssh_keygen() {
    let Some(mut client) = holder() else { return };
    let dir = TestDir::new("swift-holder");
    let wait = Wait::up_to(Duration::from_secs(60));
    for purpose in [KeyPurpose::Confirmed, KeyPurpose::Automatic] {
        let blob = create(&mut client, purpose);
        let key = crate::agent::host_key::HostKey::parse(&blob).expect("a P-256 key");
        let line = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, &blob);
        let allowed = dir.path().join("allowed");
        fs::write(&allowed, format!("jan ecdsa-sha2-nistp256 {line}\n")).expect("write");
        let mut seen = Vec::new();
        for n in 0..20 {
            let message = format!("message {n}");
            let input = signing_input(Namespace::Approval, message.as_bytes());
            let signature =
                client.sign(&blob, &input, &Ask { words: "approve", wait: &wait }).done().expect("a signature");
            assert!(key.verify(&signature, &input), "by the code that verifies a host's");
            assert!(!seen.contains(&signature), "another signature each time");
            let file = dir.path().join("sig");
            fs::write(&file, armour_signature(Namespace::Approval, &blob, &signature).expect("armour")).expect("write");
            fs::write(dir.path().join("message"), &message).expect("write");
            let verified = Command::new("ssh-keygen")
                .args(["-Y", "verify", "-I", "jan", "-n", Namespace::Approval.as_str(), "-f"])
                .arg(&allowed)
                .arg("-s")
                .arg(&file)
                .stdin(fs::File::open(dir.path().join("message")).expect("open"))
                .output()
                .expect("ssh-keygen");
            assert!(verified.status.success(), "{n}: {}", String::from_utf8_lossy(&verified.stderr));
            seen.push(signature);
        }
    }
}

#[test]
fn each_ending_of_the_swift_holder_is_the_one_the_client_reads() {
    let Some(mut client) = holder() else { return };
    let key = create(&mut client, KeyPurpose::Shared);
    let wait = Wait::up_to(Duration::from_secs(60));
    let unrecognised = Failure {
        reason: FailReason::NotRecognised,
        domain: AUTHENTICATION.into(),
        code: -1,
        text: "Application retry limit exceeded.".into(),
    };
    let wanted = [
        ("cancel", Ending::Declined),
        ("locked", Ending::CannotAskNow),
        ("wrong-fingers", Ending::Failed(unrecognised)),
        ("invalidated", Ending::Failed(system(AUTHENTICATION, -9, "Invalidated by client."))),
        ("unknown", Ending::Failed(system(AUTHENTICATION, -1004, "User interaction is required."))),
        ("foreign-cancel", Ending::Failed(system("CryptoTokenKit", -2, "not the person's cancel"))),
    ];
    for (step, ending) in wanted {
        let words = format!("log in [{step}]");
        let ask = Ask { words: &words, wait: &wait };
        assert_eq!(client.sign(&key, b"d", &ask), ending.clone().map(|()| Vec::new()), "sign, {step}");
        assert_eq!(client.check(&ask), ending, "check, {step}");
        assert_eq!(client.retire(&key, &ask), ending, "retire, {step}");
    }
    assert_eq!(client.check(&Ask { words: "log in [slow]", wait: &wait }), Ending::Done(()));
    let too_long = "é".repeat(MAX_WORDS_CHARS + 1);
    for words in [too_long.as_str(), "", "two\nlines"] {
        let failed = client.sign(&key, b"d", &Ask { words, wait: &wait });
        assert!(matches!(failed, Ending::Failed(Failure { reason: FailReason::Words, .. })), "{words:?}");
    }
    let longest = "é".repeat(MAX_WORDS_CHARS);
    assert!(matches!(client.sign(&key, b"d", &Ask { words: &longest, wait: &wait }), Ending::Done(_)), "what fits");
    let unknown = client.sign(b"no such key", b"d", &Ask { words: "w", wait: &wait });
    assert!(matches!(unknown, Ending::Failed(Failure { reason: FailReason::Holder, .. })), "{unknown:?}");

    assert_eq!(client.sign(&key, b"d", &Ask { words: "log in [key-ended]", wait: &wait }), Ending::KeyEnded);
    let listed = client.list().expect("list");
    assert_eq!(
        listed.iter().map(|k| (k.blob.as_slice(), k.protection, k.purpose, k.ended)).collect::<Vec<_>>(),
        [(key.as_slice(), Protection::Presence, KeyPurpose::Shared, true)]
    );
    let retired = client.retire(&key, &Ask { words: "[cancel]", wait: &wait });
    assert_eq!(retired, Ending::Done(()), "one that ended goes without a prompt");
    assert!(client.list().expect("list").is_empty());
}

#[test]
fn the_swift_holder_ends_its_prompt_at_the_timeout_and_on_stop() {
    let Some(mut client) = holder() else { return };
    let key = create(&mut client, KeyPurpose::Delegation);
    for step in ["hold", "late"] {
        let words = format!("sign [{step}]");
        // The holder's own timeout, long before the client's.
        let request = Request::Sign { blob: &key, data: b"d", words: &words, timeout_ms: 200 }.frame();
        let begun = Instant::now();
        let ending = client
            .call_asking(&request, &Wait::up_to(Duration::from_secs(60)), |reader| reader.string().map(<[u8]>::to_vec));
        assert_eq!(ending, Ending::Closed(Closed::Deadline), "{step}");
        assert!(begun.elapsed() >= Duration::from_millis(200), "{step}: before its time");
        assert!(begun.elapsed() < STOP_GRACE, "{step}: long after its time");

        let begun = Instant::now();
        let cancelled = move || begun.elapsed() > Duration::from_millis(100);
        let wait = Wait { timeout: Duration::from_secs(600), cancelled: &cancelled };
        let ending = client.sign(&key, b"d", &Ask { words: &words, wait: &wait });
        assert_eq!(ending, Ending::Closed(Closed::Stopped), "{step}");
        assert!(begun.elapsed() < STOP_GRACE, "{step}: the prompt stayed after stop");
    }
    assert_eq!(client.list().expect("the holder answers again").len(), 1);
}

#[test]
fn a_swift_holder_that_dies_ends_the_call_as_failed_not_as_signed() {
    let Some(mut client) = holder() else { return };
    let key = create(&mut client, KeyPurpose::Confirmed);
    let wait = Wait::up_to(Duration::from_secs(60));
    let ending = client.sign(&key, b"d", &Ask { words: "[die]", wait: &wait });
    assert!(matches!(&ending, Ending::Failed(f) if f.reason == FailReason::Holder), "{ending:?}");
    assert!(client.list().is_err(), "a holder that died is not used again");
}

#[test]
fn a_swift_holder_whose_pledge_has_gone_writes_nothing_and_exits_with_0() {
    let Some(program) = program() else { return };
    let sockets = TestDir::new("swift-gone");
    let (listener, mut connection) = private_socket(sockets.path()).expect("socket");
    let mut command = Command::new(&program);
    command.stdin(Stdio::from(OwnedFd::from(listener))).stderr(Stdio::null());
    let mut child = command.spawn().expect("the holder starts");
    drop(command);
    let frames = [Request::Version(VERSION).frame(), Request::Check { words: "[hold]", timeout_ms: 600_000 }.frame()];
    std::io::Write::write_all(&mut connection, &frames.concat()).expect("write");
    std::thread::sleep(Duration::from_millis(200));
    // The holder reads the end of its input; what it wrote can still be read here.
    connection.shutdown(Shutdown::Write).expect("shutdown");
    let deadline = Instant::now() + Duration::from_secs(10);
    let status = loop {
        if let Some(status) = child.try_wait().expect("wait") {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("the holder still runs 10 s after its input ended");
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(status.code(), Some(0));
    let mut written = Vec::new();
    connection.read_to_end(&mut written).expect("read");
    assert_eq!(written, [0, 0, 0, 6, 0, 0, 0, 0, 1, 1], "the version reply and nothing else");
}
