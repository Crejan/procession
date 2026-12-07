//! The hand script's tool (`mac/hand-test/bound-run.sh`): sends pledge's bound key service one request, from whatever
//! signature the copy of this program has, and says what came back. Never installed or packaged.
//!
//!   bound-drive TEAM ask NAMESPACE                        sends it and waits for the reply
//!   bound-drive TEAM send-then-exec NAMESPACE PROGRAM     sends it, waits until it is with the kernel, then becomes
//!                                                         PROGRAM by exec in the same process, left suspended
//!
//! The request is always the same: sign, with a key nobody holds, an SSHSIG in NAMESPACE. There is no way to give it
//! another, so a copy signed as preserve gets no signature from anyone. A pledge that serves it refuses it and enters
//! it in its record with the namespace, which is how the script sees whether it was served.
//! TEAM is the team pledge is signed by. Exit code: 0 answered, 3 not answered, 2 usage or it could not send.

/// The request as one SSH agent message with its length: `SSH_AGENTC_SIGN_REQUEST` for an ed25519 key of zeros.
#[cfg(target_os = "macos")]
fn request(namespace: &str) -> Vec<u8> {
    fn string(into: &mut Vec<u8>, bytes: &[u8]) {
        into.extend_from_slice(&u32::try_from(bytes.len()).unwrap_or(u32::MAX).to_be_bytes());
        into.extend_from_slice(bytes);
    }
    let mut key = Vec::new();
    string(&mut key, b"ssh-ed25519");
    string(&mut key, &[0; 32]);
    let mut data = b"SSHSIG".to_vec();
    string(&mut data, namespace.as_bytes());
    string(&mut data, b"");
    string(&mut data, b"sha512");
    string(&mut data, &[0; 64]);
    let mut body = vec![13];
    string(&mut body, &key);
    string(&mut body, &data);
    body.extend_from_slice(&0_u32.to_be_bytes());
    let mut message = Vec::new();
    string(&mut message, &body);
    message
}

#[cfg(target_os = "macos")]
const SERVICE: &str = "de.c-it-work.procession.pledge.bound";

#[cfg(target_os = "macos")]
fn main() -> std::process::ExitCode {
    use std::process::ExitCode;

    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args.as_slice() {
        [team, "ask", namespace] => mac::ask(team, &request(namespace)),
        [_, "send-then-exec", namespace, program] => mac::send_then_exec(&request(namespace), program),
        _ => {
            eprintln!("usage: bound-drive TEAM ask NAMESPACE | send-then-exec NAMESPACE PROGRAM");
            ExitCode::from(2)
        }
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{CString, c_char, c_void};
    use std::io::Write;
    use std::process::ExitCode;
    use std::ptr;
    use std::sync::mpsc;
    use std::time::Duration;

    use block2::{Block, RcBlock};
    use p_ermit::xpc::{Event, connect, developer_id_requirement};

    use super::SERVICE;

    /// As preserve does it: the requirement on pledge is on the connection before anything is sent.
    pub(super) fn ask(team: &str, message: &[u8]) -> ExitCode {
        let Some(requirement) = developer_id_requirement(team, "de.c-it-work.procession.pledge") else {
            eprintln!("not a team identifier");
            return ExitCode::from(2);
        };
        let (events, came) = mpsc::channel();
        let handler = Box::new(move |event: Event<'_>| {
            let _ = events.send(match event {
                Event::Data(bytes) => Ok(bytes.to_vec()),
                Event::End(end) => Err(format!("{end:?}")),
            });
            false
        });
        let connection = match connect(SERVICE, &requirement, handler) {
            Ok(connection) => connection,
            Err(why) => {
                println!("not sent: {why}");
                return ExitCode::from(2);
            }
        };
        connection.send(message);
        match came.recv_timeout(Duration::from_secs(30)) {
            Ok(Ok(reply)) => {
                println!("answered, message type {}", reply.get(4).copied().unwrap_or(0));
                ExitCode::SUCCESS
            }
            Ok(Err(end)) => {
                println!("not answered: the connection ended: {end}");
                ExitCode::from(3)
            }
            Err(_) => {
                println!("not answered within 30 s");
                ExitCode::from(3)
            }
        }
    }

    // libxpc as `p_ermit::xpc` declares it, and the barrier, which that module has no use for.
    unsafe extern "C" {
        fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> *mut c_void;
        fn xpc_connection_create_mach_service(name: *const c_char, queue: *mut c_void, flags: u64) -> *mut c_void;
        fn xpc_connection_set_event_handler(connection: *mut c_void, handler: &Block<dyn Fn(*mut c_void)>);
        fn xpc_connection_resume(connection: *mut c_void);
        fn xpc_connection_send_message(connection: *mut c_void, message: *mut c_void);
        fn xpc_connection_send_barrier(connection: *mut c_void, barrier: &Block<dyn Fn()>);
        fn xpc_dictionary_create(keys: *const *const c_char, values: *const *mut c_void, count: usize) -> *mut c_void;
        fn xpc_dictionary_set_data(dictionary: *mut c_void, key: *const c_char, bytes: *const c_void, length: usize);
    }

    /// Hands the message to the kernel and returns; nothing is released, since the process becomes another.
    fn hand_over(message: &[u8]) -> Result<(), &'static str> {
        let name = CString::new(SERVICE).map_err(|_| "the name holds a zero byte")?;
        // SAFETY: the label and the name are C strings; the queue and the connection live to the process's end. The
        // connection gets its handler before it is resumed, once. The dictionary is new, its key a C string and its
        // data `message`, which libxpc copies. libxpc copies both blocks.
        unsafe {
            let queue = dispatch_queue_create(c"procession.bound-drive".as_ptr(), ptr::null());
            let connection = xpc_connection_create_mach_service(name.as_ptr(), queue, 0);
            if connection.is_null() {
                return Err("libxpc makes no connection");
            }
            let nothing = RcBlock::new(|_: *mut c_void| {});
            xpc_connection_set_event_handler(connection, &nothing);
            xpc_connection_resume(connection);
            let dictionary = xpc_dictionary_create(ptr::null(), ptr::null(), 0);
            if dictionary.is_null() {
                return Err("libxpc makes no message");
            }
            xpc_dictionary_set_data(dictionary, c"frame".as_ptr(), message.as_ptr().cast(), message.len());
            xpc_connection_send_message(connection, dictionary);
            let (sent, handed) = mpsc::channel();
            let barrier = RcBlock::new(move || {
                let _ = sent.send(());
            });
            xpc_connection_send_barrier(connection, &barrier);
            handed.recv_timeout(Duration::from_secs(10)).map_err(|_| "not handed to the kernel within 10 s")
        }
    }

    /// Becomes `program catalog` in this process, suspended before its first instruction, so that the process under
    /// this id is `program` for as long as whoever reads it by the id needs.
    pub(super) fn send_then_exec(message: &[u8], program: &str) -> ExitCode {
        if let Err(why) = hand_over(message) {
            println!("not sent: {why}");
            return ExitCode::from(2);
        }
        println!("sent; process {} becomes {program}, suspended", std::process::id());
        let _ = std::io::stdout().flush();
        let (Ok(path), Ok(verb)) = (CString::new(program), CString::new("catalog")) else {
            return ExitCode::from(2);
        };
        let argv = [path.as_ptr().cast_mut(), verb.as_ptr().cast_mut(), ptr::null_mut()];
        let environment = [ptr::null_mut::<c_char>()];
        // SAFETY: `attributes` is initialised before it is used; `argv` and `environment` end with a null and point at
        // C strings that live until the call, which with SETEXEC returns only where it failed.
        let failed = unsafe {
            let mut attributes: libc::posix_spawnattr_t = ptr::null_mut();
            let flags = libc::POSIX_SPAWN_SETEXEC | libc::POSIX_SPAWN_START_SUSPENDED;
            let mut failed = libc::posix_spawnattr_init(&raw mut attributes);
            if failed == 0 {
                failed = libc::posix_spawnattr_setflags(&raw mut attributes, flags as libc::c_short);
            }
            if failed == 0 {
                failed = libc::posix_spawn(
                    ptr::null_mut(),
                    path.as_ptr(),
                    ptr::null(),
                    &raw const attributes,
                    argv.as_ptr(),
                    environment.as_ptr(),
                );
            }
            failed
        };
        println!("not become {program}: error {failed}");
        ExitCode::from(2)
    }
}

#[cfg(not(target_os = "macos"))]
fn main() -> std::process::ExitCode {
    eprintln!("bound-drive is for macOS");
    std::process::ExitCode::from(2)
}
