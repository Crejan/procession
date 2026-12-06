//! What a Mac says of a process's code signature and parent, for `code_identity.rs`: bindings of pledge's own to
//! `libproc` and Security.framework, as `holder_xpc.rs` has them for libxpc. It builds for macOS only, and every
//! `unsafe` of the check is here.
//!
//! The declarations are those of `Security/SecCode.h`, `Security/SecRequirement.h`, `Security/CSCommon.h` and
//! `CoreFoundation` as they are known, not read from an SDK: a Linux guest can type-check this file and cannot link
//! or run it. `mac/hand-test/identity-run.sh` shows what only a Mac shows.

use std::ffi::{CString, c_char, c_int, c_void};
use std::ptr;

use crate::code_identity::{LETTING_CODE_IN, Link, Signing, System};

/// `xpc_object_t`'s kin: every CoreFoundation and Security reference.
type Object = *mut c_void;

/// An object a framework exports, of which only the address is used.
#[repr(C)]
struct Exported {
    _opaque: [u8; 0],
}

#[link(name = "Security", kind = "framework")]
unsafe extern "C" {
    static kSecGuestAttributePid: Object;
    static kSecCodeInfoIdentifier: Object;
    static kSecCodeInfoTeamIdentifier: Object;
    static kSecCodeInfoUnique: Object;
    static kSecCodeInfoFlags: Object;
    static kSecCodeInfoStatus: Object;
    static kSecCodeInfoEntitlementsDict: Object;

    fn SecCodeCopyGuestWithAttributes(host: Object, attributes: Object, flags: u32, guest: *mut Object) -> i32;
    fn SecCodeCopySigningInformation(code: Object, flags: u32, information: *mut Object) -> i32;
    fn SecCodeCheckValidity(code: Object, flags: u32, requirement: Object) -> i32;
    fn SecRequirementCreateWithString(text: Object, flags: u32, requirement: *mut Object) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    static kCFTypeDictionaryKeyCallBacks: Exported;
    static kCFTypeDictionaryValueCallBacks: Exported;

    fn CFDictionaryCreate(
        allocator: Object,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: isize,
        key_callbacks: *const Exported,
        value_callbacks: *const Exported,
    ) -> Object;
    fn CFDictionaryGetValue(dictionary: Object, key: *const c_void) -> Object;
    fn CFDictionaryContainsKey(dictionary: Object, key: *const c_void) -> u8;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFNumberCreate(allocator: Object, kind: isize, value: *const c_void) -> Object;
    fn CFNumberGetValue(number: Object, kind: isize, value: *mut c_void) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFDataGetBytePtr(data: Object) -> *const u8;
    fn CFDataGetLength(data: Object) -> isize;
    fn CFDataGetTypeID() -> usize;
    fn CFStringCreateWithCString(allocator: Object, text: *const c_char, encoding: u32) -> Object;
    fn CFStringGetCString(string: Object, buffer: *mut c_char, size: isize, encoding: u32) -> u8;
    fn CFStringGetTypeID() -> usize;
    fn CFGetTypeID(object: Object) -> usize;
    fn CFRelease(object: Object);
}

/// `errSecSuccess`.
const SUCCESS: i32 = 0;
/// `errSecCSUnsigned`: the code has no signature at all.
const UNSIGNED: i32 = -67_062;
/// `kSecCSDefaultFlags`.
const DEFAULT: u32 = 0;
/// `kSecCSSigningInformation` and `kSecCSDynamicInformation`: what the signature says, and what the system holds of
/// the running code.
const SIGNING_AND_DYNAMIC: u32 = (1 << 1) | (1 << 3);
/// `kCFNumberSInt32Type` and `kCFNumberSInt64Type`.
const SINT32: isize = 3;
const SINT64: isize = 4;
/// `kCFStringEncodingUTF8`.
const UTF8: u32 = 0x0800_0100;

/// `kSecCodeSignatureAdhoc` and `kSecCodeSignatureRuntime`, of `kSecCodeInfoFlags`.
const FLAG_ADHOC: u64 = 0x2;
const FLAG_RUNTIME: u64 = 0x1_0000;
/// `kSecCodeStatusValid` and `kSecCodeStatusDebugged`, of `kSecCodeInfoStatus` (as `mac/src/BuildSignature.swift`).
const STATUS_VALID: u64 = 0x1;
const STATUS_DEBUGGED: u64 = 0x1000_0000;

/// Signed by Apple.
const APPLE: &str = "anchor apple";
/// Signed with a Developer ID Application certificate (the team is read from the signature).
const DEVELOPER_ID: &str = "anchor apple generic and certificate leaf[field.1.2.840.113635.100.6.1.13] exists";

/// A CoreFoundation or Security reference this code owns and releases.
struct Owned(Object);

impl Owned {
    fn new(object: Object) -> Option<Self> {
        (!object.is_null()).then_some(Self(object))
    }

    /// The running code of process `pid`, as the system finds it by its process id.
    fn guest(pid: i32) -> Option<Self> {
        let mut number = pid;
        // SAFETY: a number made from a live `i32`, which CoreFoundation copies; released below.
        let number = Self::new(unsafe { CFNumberCreate(ptr::null_mut(), SINT32, (&raw mut number).cast()) })?;
        let keys = [exported(&raw const kSecGuestAttributePid)];
        let values = [number.0.cast_const()];
        // SAFETY: one key, a CFString constant of the framework, and one value, the number above, both live for the
        // call; the dictionary retains them. A null allocator is the default one.
        let attributes = Self::new(unsafe {
            CFDictionaryCreate(
                ptr::null_mut(),
                keys.as_ptr(),
                values.as_ptr(),
                1,
                &raw const kCFTypeDictionaryKeyCallBacks,
                &raw const kCFTypeDictionaryValueCallBacks,
            )
        })?;
        let mut guest: Object = ptr::null_mut();
        // SAFETY: no host (the system's), a live attributes dictionary, default flags and a place for the reference
        // the call gives.
        let status = unsafe { SecCodeCopyGuestWithAttributes(ptr::null_mut(), attributes.0, DEFAULT, &raw mut guest) };
        if status != SUCCESS {
            return None;
        }
        Self::new(guest)
    }

    /// Whether this code satisfies `requirement`; `None` if the question could not be asked.
    fn satisfies(&self, requirement: &str) -> Option<bool> {
        let text = CString::new(requirement).ok()?;
        // SAFETY: a C string and the UTF-8 encoding make a string, released below.
        let text = Self::new(unsafe { CFStringCreateWithCString(ptr::null_mut(), text.as_ptr(), UTF8) })?;
        let mut parsed: Object = ptr::null_mut();
        // SAFETY: a live string, default flags and a place for the requirement.
        if unsafe { SecRequirementCreateWithString(text.0, DEFAULT, &raw mut parsed) } != SUCCESS {
            return None;
        }
        let parsed = Self::new(parsed)?;
        // SAFETY: live code and a live requirement.
        let status = unsafe { SecCodeCheckValidity(self.0, DEFAULT, parsed.0) };
        // Anything but success is code that does not satisfy it, or code the system will not vouch for; both are no.
        Some(status == SUCCESS)
    }

    /// What the signature and the system say of this code: `Ok(None)` for code with no signature at all.
    fn information(&self) -> Result<Option<Self>, ()> {
        let mut information: Object = ptr::null_mut();
        // SAFETY: live code, flags the framework defines, and a place for the dictionary the call gives.
        let status = unsafe { SecCodeCopySigningInformation(self.0, SIGNING_AND_DYNAMIC, &raw mut information) };
        match status {
            SUCCESS => Self::new(information).map(Some).ok_or(()),
            UNSIGNED => Ok(None),
            _ => Err(()),
        }
    }

    /// The value of `key` of this dictionary, borrowed.
    fn value(&self, key: *const Object) -> Object {
        // SAFETY: a live dictionary and a CFString constant of the framework.
        unsafe { CFDictionaryGetValue(self.0, exported(key)) }
    }

    fn text(&self, key: *const Object) -> Option<String> {
        let value = self.value(key);
        if value.is_null() {
            return None;
        }
        let mut buffer = [0_u8; 512];
        // SAFETY: the value is read as a string only if it is one; the buffer is as long as the call is told.
        let read = unsafe {
            CFGetTypeID(value) == CFStringGetTypeID()
                && CFStringGetCString(value, buffer.as_mut_ptr().cast(), 512, UTF8) != 0
        };
        read.then(|| std::ffi::CStr::from_bytes_until_nul(&buffer).ok()?.to_str().ok().map(str::to_owned)).flatten()
    }

    fn number(&self, key: *const Object) -> Option<u64> {
        let value = self.value(key);
        let mut found: i64 = 0;
        // SAFETY: the value is read as a number only if it is one.
        let read = !value.is_null()
            && unsafe {
                CFGetTypeID(value) == CFNumberGetTypeID()
                    && CFNumberGetValue(value, SINT64, (&raw mut found).cast()) != 0
            };
        read.then_some(u64::try_from(found).ok()).flatten()
    }

    /// The hash of the code directory as lower-case hex.
    fn hash(&self, key: *const Object) -> Option<String> {
        let value = self.value(key);
        if value.is_null() {
            return None;
        }
        // SAFETY: the value is read as data only if it is data, for as many bytes as it says, while the dictionary
        // that holds it lives.
        let bytes = unsafe {
            if CFGetTypeID(value) != CFDataGetTypeID() {
                return None;
            }
            let (bytes, length) = (CFDataGetBytePtr(value), usize::try_from(CFDataGetLength(value)).ok()?);
            if bytes.is_null() || length == 0 || length > 64 {
                return None;
            }
            std::slice::from_raw_parts(bytes, length)
        };
        Some(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }

    /// Which of the entitlements that let code in this code's signature holds, when it has a dictionary of them.
    fn letting_in(&self, key: *const Object) -> Vec<String> {
        let value = self.value(key);
        // SAFETY: the value is used as a dictionary only if it is one.
        if value.is_null() || unsafe { CFGetTypeID(value) != CFDictionaryGetTypeID() } {
            return Vec::new();
        }
        LETTING_CODE_IN
            .into_iter()
            .filter(|name| {
                let Ok(name_c) = CString::new(*name) else { return false };
                // SAFETY: a C string and the UTF-8 encoding make a string, released below.
                let Some(name_cf) =
                    Self::new(unsafe { CFStringCreateWithCString(ptr::null_mut(), name_c.as_ptr(), UTF8) })
                else {
                    return false;
                };
                // SAFETY: a live dictionary and a live string.
                unsafe { CFDictionaryContainsKey(value, name_cf.0.cast_const()) != 0 }
            })
            .map(str::to_owned)
            .collect()
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: the one reference this value owns.
        unsafe { CFRelease(self.0) };
    }
}

/// The value of a constant the framework exports (a `CFStringRef`).
fn exported(constant: *const Object) -> *const c_void {
    // SAFETY: `constant` is the address of an exported constant, which holds a live reference for the whole run.
    unsafe { (*constant).cast_const() }
}

/// The Mac pledge runs on.
pub(crate) struct Mac;

impl System for Mac {
    fn parent(&self, pid: i32) -> Option<i32> {
        // SAFETY: an all-zero `proc_bsdinfo` is a valid value of a plain C struct.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = c_int::try_from(std::mem::size_of::<libc::proc_bsdinfo>()).ok()?;
        // SAFETY: the buffer is `size` bytes of the struct the flavour fills.
        let read = unsafe { libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, (&raw mut info).cast(), size) };
        (read == size).then(|| i32::try_from(info.pbi_ppid).ok()).flatten()
    }

    fn link(&self, pid: i32) -> Option<Link> {
        let path = p_ermit::peer::program_path(pid);
        let unsigned = |path: Option<String>| Link {
            pid,
            path,
            signing: Signing::Unsigned,
            identifier: None,
            hash: None,
            hardened_runtime: false,
            valid: false,
            debugged: false,
            letting_in: Vec::new(),
        };
        let code = Owned::guest(pid)?;
        let Some(information) = code.information().ok()? else { return Some(unsigned(path)) };
        // The addresses of constants the framework exports.
        let (identifier, team, unique) =
            (&raw const kSecCodeInfoIdentifier, &raw const kSecCodeInfoTeamIdentifier, &raw const kSecCodeInfoUnique);
        let (flags, status, entitlements) =
            (&raw const kSecCodeInfoFlags, &raw const kSecCodeInfoStatus, &raw const kSecCodeInfoEntitlementsDict);
        let flags = information.number(flags).unwrap_or(0);
        let status = information.number(status).unwrap_or(0);
        let signing = if flags & FLAG_ADHOC != 0 {
            Signing::AdHoc
        } else if code.satisfies(APPLE)? {
            Signing::Apple
        } else if code.satisfies(DEVELOPER_ID)? {
            match information.text(team) {
                Some(team) => Signing::DeveloperId { team },
                None => Signing::Other,
            }
        } else {
            Signing::Other
        };
        Some(Link {
            pid,
            path,
            signing,
            identifier: information.text(identifier),
            hash: information.hash(unique),
            hardened_runtime: flags & FLAG_RUNTIME != 0,
            valid: status & STATUS_VALID != 0,
            debugged: status & STATUS_DEBUGGED != 0,
            letting_in: information.letting_in(entitlements),
        })
    }
}
