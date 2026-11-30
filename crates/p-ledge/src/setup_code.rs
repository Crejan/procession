//! The one-time code an administrator hands a person, and the tag made with it (`doc/approval-formats.md`,
//! section 11).

use std::fmt;

use ring::hmac;
use serde_json::Value;

use crate::strict::FormatError;

const CHARACTERS: usize = 16;
const BYTES: usize = 10;

/// What a tag is over. A tag of one kind never verifies as the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tagged {
    /// The site bundle's document.
    PledgeSetup,
    /// The enrolment request's document.
    Enrolment,
}

impl Tagged {
    fn label(self) -> &'static str {
        match self {
            Self::PledgeSetup => "pledge-setup-v1@procession",
            Self::Enrolment => "enrolment-v1@procession",
        }
    }
}

/// Overwrites what held a secret, before it is freed.
pub(crate) fn wipe(bytes: &mut [u8]) {
    bytes.fill(0);
    // Keeps the compiler from dropping a write nothing reads.
    std::hint::black_box(bytes);
}

/// [`wipe`], of a string that is no longer needed.
pub(crate) fn wipe_string(text: String) {
    wipe(&mut text.into_bytes());
}

/// [`wipe`], of every string in a message that is no longer needed.
pub(crate) fn wipe_value(value: Value) {
    match value {
        Value::String(text) => wipe_string(text),
        Value::Array(items) => items.into_iter().for_each(wipe_value),
        Value::Object(members) => members.into_iter().for_each(|(_, member)| wipe_value(member)),
        _ => {}
    }
}

/// A one-time code: 80 bits. Cannot be printed; overwritten when it is dropped.
pub struct SetupCode([u8; BYTES]);

impl Drop for SetupCode {
    fn drop(&mut self) {
        wipe(&mut self.0);
    }
}

impl fmt::Debug for SetupCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SetupCode(..)")
    }
}

impl SetupCode {
    /// The code a person typed: spaces and hyphens are dropped and letters taken in either case; what is left has to
    /// be exactly 16 characters of the RFC 4648 base32 alphabet. Nothing is mapped: `0`, `1` and `8` are refused.
    ///
    /// # Errors
    ///
    /// [`FormatError::Code`].
    pub fn parse(typed: &str) -> Result<Self, FormatError> {
        let mut bits: u128 = 0;
        let mut count = 0_usize;
        for c in typed.chars().filter(|c| !matches!(c, ' ' | '-')) {
            let value = match c.to_ascii_uppercase() {
                letter @ 'A'..='Z' => u32::from(letter) - u32::from('A'),
                digit @ '2'..='7' => u32::from(digit) - u32::from('2') + 26,
                _ => return Err(FormatError::Code),
            };
            count += 1;
            if count > CHARACTERS {
                return Err(FormatError::Code);
            }
            bits = bits << 5 | u128::from(value);
        }
        if count != CHARACTERS {
            return Err(FormatError::Code);
        }
        let mut key = [0; BYTES];
        key.copy_from_slice(&bits.to_be_bytes()[16 - BYTES..]);
        Ok(Self(key))
    }

    fn message(kind: Tagged, doc: &[u8]) -> Vec<u8> {
        [kind.label().as_bytes(), &[0], doc].concat()
    }

    /// The tag of `doc`: HMAC-SHA256 under the code's 10 bytes over the kind's label, a zero byte and the document's
    /// bytes.
    #[must_use]
    pub fn tag(&self, kind: Tagged, doc: &[u8]) -> Vec<u8> {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.0);
        hmac::sign(&key, &Self::message(kind, doc)).as_ref().to_vec()
    }

    /// Checks `mac`, in constant time.
    ///
    /// # Errors
    ///
    /// [`FormatError::Tag`].
    pub fn check(&self, kind: Tagged, doc: &[u8], mac: &[u8]) -> Result<(), FormatError> {
        let key = hmac::Key::new(hmac::HMAC_SHA256, &self.0);
        hmac::verify(&key, &Self::message(kind, doc), mac).map_err(|_| FormatError::Tag)
    }
}
