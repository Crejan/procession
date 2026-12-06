//! libxpc and Security.framework, for the Mac key holder's service (`holder_service.rs`): bindings of pledge's own
//! to the functions it needs, a connection to a Mach service with a code signing requirement on its peer, and
//! pledge's own team. It builds for macOS only, and every `unsafe` of the service is here.
//!
//! The declarations are those of `xpc/xpc.h`, `xpc/connection.h`, `dispatch/queue.h`, `Security/SecCode.h` and
//! `CoreFoundation` as they are known, not read from an SDK: a Linux guest can type-check this file and cannot link
//! or run it.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::ptr::{self, NonNull};
use std::sync::Arc;

use block2::{Block, RcBlock};

use crate::holder_service::{Connection, End, Event, Inbox, System};

/// `xpc_object_t`, `xpc_connection_t`, `dispatch_queue_t` and every CoreFoundation reference.
type Object = *mut c_void;

/// An object libxpc exports, of which only the address is used.
#[repr(C)]
struct Exported {
    _opaque: [u8; 0],
}

/// The one member of a message (`doc/holder-protocol.md`, section 2).
const FRAME: &CStr = c"frame";

unsafe extern "C" {
    static _xpc_type_dictionary: Exported;
    static _xpc_type_data: Exported;
    static _xpc_type_error: Exported;
    static _xpc_error_connection_interrupted: Exported;
    static _xpc_error_connection_invalid: Exported;
    static _xpc_error_peer_code_signing_requirement: Exported;

    fn dispatch_queue_create(label: *const c_char, attributes: *const c_void) -> Object;

    fn xpc_connection_create_mach_service(name: *const c_char, queue: Object, flags: u64) -> Object;
    fn xpc_connection_set_event_handler(connection: Object, handler: &Block<dyn Fn(Object)>);
    fn xpc_connection_set_peer_code_signing_requirement(connection: Object, requirement: *const c_char) -> c_int;
    fn xpc_connection_resume(connection: Object);
    fn xpc_connection_send_message(connection: Object, message: Object);
    fn xpc_connection_cancel(connection: Object);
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

/// The Mac pledge runs on.
pub(crate) struct Mac;

impl System for Mac {
    fn own_team(&self) -> Option<String> {
        let mut code: Object = ptr::null_mut();
        // SAFETY: `code` is a place for the reference the call gives, which is released below.
        if unsafe { SecCodeCopySelf(0, &raw mut code) } != SUCCESS || code.is_null() {
            return None;
        }
        let mut information: Object = ptr::null_mut();
        // SAFETY: `code` is a live code object, which this call takes as it takes a static one; `information` is a
        // place for the dictionary the call gives.
        let status = unsafe { SecCodeCopySigningInformation(code, SIGNING_INFORMATION, &raw mut information) };
        // SAFETY: `code` is a reference this function owns, used no more.
        unsafe { CFRelease(code) };
        if status != SUCCESS || information.is_null() {
            return None;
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
        // SAFETY: `information` is a reference this function owns, used no more.
        unsafe { CFRelease(information) };
        if !read {
            return None;
        }
        CStr::from_bytes_until_nul(&text).ok()?.to_str().ok().map(str::to_owned)
    }

    fn connect(&self, name: &str, requirement: &str, inbox: Inbox) -> std::result::Result<Arc<dyn Connection>, String> {
        let name = CString::new(name).map_err(|_| "the name holds a zero byte".to_owned())?;
        let requirement = CString::new(requirement).map_err(|_| "the requirement holds a zero byte".to_owned())?;
        // SAFETY: the label is a C string; no attributes make a serial queue. The queue is never released: pledge
        // makes one for each of its two connections, which last as long as it does.
        let queue = unsafe { dispatch_queue_create(c"pledge.key-holder".as_ptr(), ptr::null()) };
        // SAFETY: `name` is a C string and `queue` a live queue; flags 0 make a client's connection.
        let connection = unsafe { xpc_connection_create_mach_service(name.as_ptr(), queue, 0) };
        let connection = NonNull::new(connection).ok_or_else(|| "libxpc makes no connection".to_owned())?;
        let target = connection.as_ptr();
        // The handler runs on the serial queue, one event at a time.
        let handler = RcBlock::new(move |event: Object| {
            // SAFETY: libxpc hands the handler a live object, valid for this call.
            if unsafe { take(&inbox, event) } {
                // SAFETY: the connection lives while its handler is called.
                unsafe { xpc_connection_cancel(target) };
            }
        });
        // SAFETY: the connection is new and not resumed; libxpc copies the block.
        unsafe { xpc_connection_set_event_handler(target, &handler) };
        // SAFETY: as above, and `requirement` is a C string. The requirement stands before anything can be sent.
        let set = unsafe { xpc_connection_set_peer_code_signing_requirement(target, requirement.as_ptr()) };
        // SAFETY: a connection with a handler is resumed once; also one that is given up must be, to be released.
        unsafe { xpc_connection_resume(target) };
        let service = Arc::new(Service(connection));
        if set != 0 {
            return Err(format!("libxpc does not take the requirement on the holder: {set}"));
        }
        Ok(service)
    }
}

/// Hands `inbox` what `event` is; `true`: the connection is to be cancelled.
///
/// # Safety
///
/// `event` is a live object of libxpc.
unsafe fn take(inbox: &Inbox, event: Object) -> bool {
    // SAFETY: `event` is live, as the caller says; what is exported is only compared by address. A dictionary's
    // value lives as long as the dictionary, and a data's bytes as long as the data: both only during this call.
    unsafe {
        let kind = xpc_get_type(event);
        if ptr::eq(kind, &raw const _xpc_type_error) {
            let is = |error: *const Exported| ptr::eq(event.cast_const().cast(), error);
            return inbox.take(Event::End(if is(&raw const _xpc_error_connection_invalid) {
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
                    return inbox.take(Event::Data(std::slice::from_raw_parts(bytes.cast(), length)));
                }
            }
        }
    }
    inbox.take(Event::End(End::NotAFrame))
}

/// A resumed connection, owned.
struct Service(NonNull<c_void>);

// SAFETY: libxpc's connections may be used from any thread; this type only sends, cancels and releases.
unsafe impl Send for Service {}
// SAFETY: as above.
unsafe impl Sync for Service {}

impl Connection for Service {
    fn send(&self, frame: &[u8]) {
        // SAFETY: no keys and no values make an empty dictionary; the key is a C string and `frame` is `length`
        // bytes, which libxpc copies. The connection is live, and the dictionary is released once libxpc has it.
        unsafe {
            let message = xpc_dictionary_create(ptr::null(), ptr::null(), 0);
            if message.is_null() {
                // Nothing can be sent: the holder is let go, and the caller reads the end.
                xpc_connection_cancel(self.0.as_ptr());
                return;
            }
            xpc_dictionary_set_data(message, FRAME.as_ptr(), frame.as_ptr().cast(), frame.len());
            xpc_connection_send_message(self.0.as_ptr(), message);
            xpc_release(message);
        }
    }

    fn cancel(&self) {
        // SAFETY: the connection is live; a second cancel does nothing.
        unsafe { xpc_connection_cancel(self.0.as_ptr()) };
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        self.cancel();
        // SAFETY: the one reference this type owns; libxpc keeps its own until the handler had its last event.
        unsafe { xpc_release(self.0.as_ptr()) };
    }
}
