//! The calls into libxpc and Security.framework, for macOS only. Every `unsafe` of the XPC modules is here.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use block2::{Block, RcBlock};

use super::{Accept, ClientCalls, Connection, End, Event, Handler, OwnTeam, Peer, SignatureCalls, TeamMember};

/// `xpc_object_t`, `xpc_connection_t`, `dispatch_queue_t` and every CoreFoundation reference.
type Object = *mut c_void;

/// An object libxpc exports, of which only the address is used.
#[repr(C)]
struct Exported {
    _opaque: [u8; 0],
}

/// The one member of a message.
const FRAME: &CStr = c"frame";
/// `XPC_CONNECTION_MACH_SERVICE_LISTENER`.
const LISTENER: u64 = 1;

unsafe extern "C" {
    static _xpc_type_dictionary: Exported;
    static _xpc_type_data: Exported;
    static _xpc_type_error: Exported;
    static _xpc_type_connection: Exported;
    static _xpc_error_connection_interrupted: Exported;
    static _xpc_error_connection_invalid: Exported;
    static _xpc_error_peer_code_signing_requirement: Exported;

    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Object;
    fn dispatch_release(object: Object);
    fn dispatch_main() -> !;

    fn xpc_connection_create_mach_service(name: *const c_char, queue: Object, flags: u64) -> Object;
    fn xpc_connection_set_event_handler(connection: Object, handler: &Block<dyn Fn(Object)>);
    fn xpc_connection_set_target_queue(connection: Object, queue: Object);
    fn xpc_connection_set_peer_code_signing_requirement(connection: Object, requirement: *const c_char) -> c_int;
    fn xpc_connection_get_euid(connection: Object) -> u32;
    fn xpc_connection_get_pid(connection: Object) -> i32;
    fn xpc_connection_resume(connection: Object);
    fn xpc_connection_send_message(connection: Object, message: Object);
    fn xpc_connection_cancel(connection: Object);
    fn xpc_retain(object: Object) -> Object;
    fn xpc_release(object: Object);
    fn xpc_get_type(object: Object) -> *const Exported;
    fn xpc_dictionary_create(keys: *const *const c_char, values: *const Object, count: usize) -> Object;
    fn xpc_dictionary_set_data(dictionary: Object, key: *const c_char, bytes: *const c_void, length: usize);
    fn xpc_dictionary_get_count(dictionary: Object) -> usize;
    fn xpc_dictionary_get_value(dictionary: Object, key: *const c_char) -> Object;
    fn xpc_data_get_bytes_ptr(data: Object) -> *const c_void;
    fn xpc_data_get_length(data: Object) -> usize;
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecCodeInfoTeamIdentifier: Object;

    fn SecCodeCopySelf(flags: u32, code: *mut Object) -> i32;
    fn SecCodeCopySigningInformation(code: Object, flags: u32, information: *mut Object) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFDictionaryGetValue(dictionary: Object, key: *const c_void) -> Object;
    fn CFGetTypeID(object: Object) -> usize;
    fn CFStringGetTypeID() -> usize;
    fn CFStringGetCString(string: Object, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFRelease(object: Object);
}

/// `errSecSuccess`.
const SUCCESS: i32 = 0;
/// `kSecCSSigningInformation`.
const SIGNING_INFORMATION: u32 = 1 << 1;
/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;

/// The team identifier of this program's own signature, or that it names none, or that it could not be read.
#[must_use]
pub fn own_team() -> OwnTeam {
    super::read_own_team(&Security)
}

/// The calls of the read of this program's own signature.
struct Security;

impl SignatureCalls for Security {
    fn signing_information(&self) -> Result<TeamMember, (&'static str, i32)> {
        let mut code: Object = ptr::null_mut();
        // SAFETY: `code` is a place for the reference the call gives, which is released below.
        let status = unsafe { SecCodeCopySelf(0, &raw mut code) };
        if status != SUCCESS || code.is_null() {
            return Err(("SecCodeCopySelf", status));
        }
        let mut information: Object = ptr::null_mut();
        // SAFETY: `code` is a live code object, which this call takes as it takes a static one; `information` is a
        // place for the dictionary the call gives.
        let status = unsafe { SecCodeCopySigningInformation(code, SIGNING_INFORMATION, &raw mut information) };
        // SAFETY: `code` is a reference this function owns, used no more.
        unsafe { CFRelease(code) };
        if status != SUCCESS || information.is_null() {
            return Err(("SecCodeCopySigningInformation", status));
        }
        // SAFETY: `information` is a live dictionary and the key a constant of the framework.
        let team = unsafe { CFDictionaryGetValue(information, kSecCodeInfoTeamIdentifier.cast_const()) };
        let mut text = [0_u8; 64];
        // SAFETY: `team` is looked at only if it is there, and read as a string only if it is one; the buffer is as
        // long as the call is told. It is borrowed from `information`, which still lives.
        let read = !team.is_null()
            && unsafe {
                CFGetTypeID(team) == CFStringGetTypeID()
                    && CFStringGetCString(team, text.as_mut_ptr().cast(), 64, UTF8) != 0
            };
        let absent = team.is_null();
        // SAFETY: `information` is a reference this function owns, used no more; `team` is not used after it.
        unsafe { CFRelease(information) };
        if absent {
            return Ok(TeamMember::Absent);
        }
        let text = read.then(|| CStr::from_bytes_until_nul(&text).ok()?.to_str().ok().map(str::to_owned)).flatten();
        Ok(text.map_or(TeamMember::Unreadable, TeamMember::Text))
    }
}

/// A connection to the Mach service `name`, on which `requirement` is set before anything can be sent, and whose
/// events go to `handler`. Dropping it cancels it and releases it and the queue made for it.
///
/// # Errors
///
/// Why there is none: a name or requirement with a zero byte, libdispatch giving no queue, libxpc giving no
/// connection, or not taking the requirement.
pub fn connect(name: &str, requirement: &str, handler: Handler) -> Result<Arc<dyn Connection>, String> {
    super::open(LibXpc, name, requirement, handler)
}

/// The calls of a client's connection.
struct LibXpc;

/// A connection or queue of a client.
#[derive(Clone, Copy)]
struct Handle(NonNull<c_void>);

// SAFETY: libxpc's connections and libdispatch's queues may be used from any thread.
unsafe impl Send for Handle {}
// SAFETY: as above.
unsafe impl Sync for Handle {}

// Every `Handle` is a live object of the kind the method names: `super::open` and `super::Client` make each with
// `queue` or `connection`, hand it to the methods of its own kind only, and use it no more after its release.
impl ClientCalls for LibXpc {
    type Object = Handle;

    fn queue(&self) -> Option<Handle> {
        // SAFETY: the label is a C string; no attributes make a serial queue.
        NonNull::new(unsafe { dispatch_queue_create(c"procession.xpc-client".as_ptr(), ptr::null()) }).map(Handle)
    }

    fn release_queue(&self, queue: Handle) {
        // SAFETY: the one reference `queue` made, used no more.
        unsafe { dispatch_release(queue.0.as_ptr()) };
    }

    fn connection(&self, name: &CStr, queue: Handle) -> Option<Handle> {
        // SAFETY: `name` is a C string and `queue` a live queue; flags 0 make a client's connection.
        NonNull::new(unsafe { xpc_connection_create_mach_service(name.as_ptr(), queue.0.as_ptr(), 0) }).map(Handle)
    }

    fn set_handler(&self, connection: Handle, handler: Handler) {
        let target = connection.0.as_ptr();
        // The handler runs on the serial queue, one event at a time.
        let block = RcBlock::new(move |event: Object| {
            // SAFETY: libxpc hands the handler a live object, valid for this call.
            if unsafe { take(&handler, event) } {
                // SAFETY: the connection lives while its handler is called.
                unsafe { xpc_connection_cancel(target) };
            }
        });
        // SAFETY: the connection is new and not resumed; libxpc copies the block.
        unsafe { xpc_connection_set_event_handler(target, &block) };
    }

    fn require(&self, connection: Handle, requirement: &CStr) -> c_int {
        // SAFETY: the connection is new and not resumed, and `requirement` is a C string.
        unsafe { xpc_connection_set_peer_code_signing_requirement(connection.0.as_ptr(), requirement.as_ptr()) }
    }

    fn resume(&self, connection: Handle) {
        // SAFETY: the connection has its handler and is resumed this once.
        unsafe { xpc_connection_resume(connection.0.as_ptr()) };
    }

    fn send(&self, connection: Handle, frame: &[u8]) {
        send_frame(connection.0, frame);
    }

    fn cancel(&self, connection: Handle) {
        // SAFETY: the connection is live; a second cancel does nothing.
        unsafe { xpc_connection_cancel(connection.0.as_ptr()) };
    }

    fn release(&self, connection: Handle) {
        // SAFETY: the one reference `connection` made; libxpc keeps its own until the handler had its last event.
        unsafe { xpc_release(connection.0.as_ptr()) };
    }
}

/// Serves the Mach service `name` for ever, as [`listen`] does, and gives this thread to the main queue. A listener
/// that libxpc does not give, or ends, ends the process with status 2.
pub fn serve(name: &str, requirement: &str, accept: Accept) -> ! {
    let served = name.to_owned();
    let ended = move || {
        eprintln!("cannot serve {served}: libxpc ended the listener");
        std::process::exit(2);
    };
    if let Err(why) = listen(name, requirement, accept, Box::new(ended)) {
        eprintln!("cannot serve {name}: {why}");
        std::process::exit(2);
    }
    // SAFETY: gives this thread to the main queue for good, as a launch daemon's main does.
    unsafe { dispatch_main() }
}

/// Serves the Mach service `name` from now on and returns: every connection gets `requirement` on its peer before
/// anything of it is delivered, its user and process are read from the connection, and `accept` makes the handler of
/// its events. Every event of every connection comes on one serial queue of libxpc's, one after the other, so a handler
/// does not wait there. `ended` is called, on that queue, if libxpc ends the listener: `launchd` serves a name only to
/// the job whose property list names it, and any other process learns that here, after this returned.
///
/// # Errors
///
/// A name or requirement with a zero byte, or libxpc giving no listener.
pub fn listen(name: &str, requirement: &str, accept: Accept, ended: Box<dyn Fn() + Send + Sync>) -> Result<(), String> {
    let name = CString::new(name).map_err(|_| "the name holds a zero byte".to_owned())?;
    let requirement = CString::new(requirement).map_err(|_| "the requirement holds a zero byte".to_owned())?;
    // SAFETY: the label is a C string; no attributes make a serial queue, which lives as long as the process.
    let queue = unsafe { dispatch_queue_create(c"procession.xpc-listener".as_ptr(), ptr::null()) };
    // SAFETY: `name` is a C string and `queue` a live queue; the flag makes a listener.
    let listener = unsafe { xpc_connection_create_mach_service(name.as_ptr(), queue, LISTENER) };
    if listener.is_null() {
        return Err("libxpc makes no listener".to_owned());
    }
    let block = RcBlock::new(move |event: Object| {
        // SAFETY: libxpc hands the handler a live object, valid for this call.
        if unsafe { !ptr::eq(xpc_get_type(event), &raw const _xpc_type_connection) } {
            ended();
            return;
        }
        // SAFETY: `event` is a new connection, which this call configures and resumes.
        unsafe { accepted(event, queue, &requirement, &accept) };
    });
    // SAFETY: the listener is new and not resumed; libxpc copies the block.
    unsafe { xpc_connection_set_event_handler(listener, &block) };
    // SAFETY: a listener with a handler is resumed once. It is never released: it serves as long as the process runs.
    unsafe { xpc_connection_resume(listener) };
    Ok(())
}

/// Configures one connection the listener accepted: its queue, its requirement, its handler. A connection that XPC
/// would not check is cancelled with a handler that reads nothing.
///
/// # Safety
///
/// `connection` is a live connection object that a listener's handler was given, not yet resumed.
unsafe fn accepted(connection: Object, queue: Object, requirement: &CStr, accept: &Accept) {
    // SAFETY: `connection` is live, as the caller says; `queue` is a live queue and `requirement` a C string.
    let status = unsafe {
        xpc_connection_set_target_queue(connection, queue);
        xpc_connection_set_peer_code_signing_requirement(connection, requirement.as_ptr())
    };
    if status != 0 {
        eprintln!("a connection is cancelled: libxpc does not take the requirement on it: {status}");
        let nothing = RcBlock::new(|_: Object| {});
        // SAFETY: as above; libxpc copies the block.
        unsafe {
            xpc_connection_set_event_handler(connection, &nothing);
            xpc_connection_resume(connection);
            xpc_connection_cancel(connection);
        }
        return;
    }
    // SAFETY: the reference taken here is the one `Remote` owns and releases; libxpc's own stays its own.
    let held = unsafe { xpc_retain(connection) };
    let Some(held) = NonNull::new(held) else { return };
    let peer = Arc::new(Remote(held));
    let handler = accept(Arc::clone(&peer) as Arc<dyn Peer>);
    let block = RcBlock::new(move |event: Object| {
        // SAFETY: libxpc hands the handler a live object, valid for this call.
        if unsafe { take(&handler, event) } {
            peer.cancel_connection();
        }
    });
    // SAFETY: the connection is not resumed; libxpc copies the block.
    unsafe {
        xpc_connection_set_event_handler(connection, &block);
        xpc_connection_resume(connection);
    }
}

/// Hands `handler` what `event` is; `true`: the connection is to be cancelled.
///
/// # Safety
///
/// `event` is a live object of libxpc.
unsafe fn take(handler: &Handler, event: Object) -> bool {
    // SAFETY: `event` is live, as the caller says; what is exported is only compared by address. A dictionary's
    // value lives as long as the dictionary, and a data's bytes as long as the data: both only during this call.
    unsafe {
        let kind = xpc_get_type(event);
        if ptr::eq(kind, &raw const _xpc_type_error) {
            let is = |error: *const Exported| ptr::eq(event.cast_const().cast(), error);
            return handler(Event::End(if is(&raw const _xpc_error_connection_invalid) {
                End::Invalid
            } else if is(&raw const _xpc_error_connection_interrupted) {
                End::Interrupted
            } else if is(&raw const _xpc_error_peer_code_signing_requirement) {
                End::Requirement
            } else {
                End::Other
            }));
        }
        if ptr::eq(kind, &raw const _xpc_type_dictionary) && xpc_dictionary_get_count(event) == 1 {
            let data = xpc_dictionary_get_value(event, FRAME.as_ptr());
            if !data.is_null() && ptr::eq(xpc_get_type(data), &raw const _xpc_type_data) {
                let (bytes, length) = (xpc_data_get_bytes_ptr(data), xpc_data_get_length(data));
                if !bytes.is_null() {
                    return handler(Event::Data(std::slice::from_raw_parts(bytes.cast(), length)));
                }
            }
        }
    }
    handler(Event::End(End::NotAFrame))
}

/// Sends `frame` as one message on the live connection `connection`.
fn send_frame(connection: NonNull<c_void>, frame: &[u8]) {
    // SAFETY: no keys and no values make an empty dictionary; the key is a C string and `frame` is `length` bytes,
    // which libxpc copies. The connection is live, and the dictionary is released once libxpc has it.
    unsafe {
        let message = xpc_dictionary_create(ptr::null(), ptr::null(), 0);
        if message.is_null() {
            // Nothing can be sent: the connection is let go, and the caller reads the end.
            xpc_connection_cancel(connection.as_ptr());
            return;
        }
        xpc_dictionary_set_data(message, FRAME.as_ptr(), frame.as_ptr().cast(), frame.len());
        xpc_connection_send_message(connection.as_ptr(), message);
        xpc_release(message);
    }
}

/// A reference to a connection a listener accepted, owned.
struct Remote(NonNull<c_void>);

// SAFETY: libxpc's connections may be used from any thread; this type only sends, cancels, reads the user and
// releases.
unsafe impl Send for Remote {}
// SAFETY: as above.
unsafe impl Sync for Remote {}

impl Remote {
    fn cancel_connection(&self) {
        // SAFETY: the connection is live; a second cancel does nothing.
        unsafe { xpc_connection_cancel(self.0.as_ptr()) };
    }
}

impl Peer for Remote {
    fn user(&self) -> u32 {
        // SAFETY: the connection is live.
        unsafe { xpc_connection_get_euid(self.0.as_ptr()) }
    }

    fn process(&self) -> i32 {
        // SAFETY: the connection is live.
        unsafe { xpc_connection_get_pid(self.0.as_ptr()) }
    }

    fn send(&self, frame: &[u8]) {
        send_frame(self.0, frame);
    }

    fn cancel(&self) {
        self.cancel_connection();
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.cancel_connection();
        // SAFETY: the one reference this type owns; libxpc keeps its own until the handler had its last event.
        unsafe { xpc_release(self.0.as_ptr()) };
    }
}
