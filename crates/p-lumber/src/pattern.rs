//! Payload patterns in the style of Python's `struct`: byte order `< > =`, the letters `b B h H i I q Q f d`, `Ns`
//! bytes, `Nx` padding, optional field names (`seq:Q ts_ns:Q 6d`). No alignment is inserted: the size of a pattern
//! is the sum of its fields. Without a byte order the native one applies.
//!
//! A field named `seq` drives loss detection and one named `ts_ns` publisher-side latency; both must be a single
//! integer. Errors name a byte position in the pattern, never its text.

use std::fmt::{self, Write as _};

use serde::{Serialize, Serializer};

/// Byte order of multi-byte values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ByteOrder {
    /// `<`
    Little,
    /// `>`
    Big,
    /// `=` or no prefix.
    Native,
}

/// The type of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// `b`
    I8,
    /// `B`
    U8,
    /// `h`
    I16,
    /// `H`
    U16,
    /// `i`
    I32,
    /// `I`
    U32,
    /// `q`
    I64,
    /// `Q`
    U64,
    /// `f`
    F32,
    /// `d`
    F64,
    /// `Ns`: N bytes as one value.
    Bytes,
    /// `Nx`: N bytes skipped.
    Pad,
}

impl Kind {
    fn from_letter(c: char) -> Option<Self> {
        Some(match c {
            'b' => Self::I8,
            'B' => Self::U8,
            'h' => Self::I16,
            'H' => Self::U16,
            'i' => Self::I32,
            'I' => Self::U32,
            'q' => Self::I64,
            'Q' => Self::U64,
            'f' => Self::F32,
            'd' => Self::F64,
            's' => Self::Bytes,
            'x' => Self::Pad,
            _ => return None,
        })
    }

    /// Bytes of one value; for `Bytes` and `Pad` the count is the size.
    fn width(self) -> usize {
        match self {
            Self::I8 | Self::U8 | Self::Bytes | Self::Pad => 1,
            Self::I16 | Self::U16 => 2,
            Self::I32 | Self::U32 | Self::F32 => 4,
            Self::I64 | Self::U64 | Self::F64 => 8,
        }
    }

    fn is_integer(self) -> bool {
        !matches!(self, Self::F32 | Self::F64 | Self::Bytes | Self::Pad)
    }

    fn is_signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }
}

/// One item of a pattern: `count` values of `kind`, or for `Bytes` and `Pad` one item of `count` bytes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Field {
    /// The name before `:`.
    pub name: Option<String>,
    /// The type.
    pub kind: Kind,
    /// The count before the letter (1 when none).
    pub count: usize,
}

impl Field {
    fn size(&self) -> Option<usize> {
        self.kind.width().checked_mul(self.count)
    }
}

/// Why a pattern was refused. Positions are byte offsets into the pattern.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PatternError {
    /// No field at all.
    #[error("the pattern has no field")]
    Empty,
    /// A character that is no type letter.
    #[error("no type letter at byte {0} (one of b B h H i I q Q f d s x)")]
    UnknownLetter(usize),
    /// A count or a name with no letter after it.
    #[error("a count or a name at byte {0} has no type letter after it")]
    MissingLetter(usize),
    /// A count of zero.
    #[error("a count of 0 at byte {0}")]
    ZeroCount(usize),
    /// A count or a size beyond the address space.
    #[error("the pattern at byte {0} is larger than the address space")]
    TooLarge(usize),
    /// A `:` with no valid name before it.
    #[error("a field name at byte {0} is not of the form [A-Za-z_][A-Za-z0-9_]*")]
    BadName(usize),
    /// A name on a repeated number; each value needs its own name.
    #[error("the named field at byte {0} has a repeat count; name each value on its own")]
    NamedRepeat(usize),
    /// A name on padding.
    #[error("the padding at byte {0} has a name")]
    NamedPadding(usize),
    /// A name given twice.
    #[error("the field name at byte {0} is given twice")]
    DuplicateName(usize),
    /// `seq` or `ts_ns` is not a single integer.
    #[error("the field {0} must be a single integer (b B h H i I q Q)")]
    RoleType(&'static str),
}

/// A pattern's size against a payload's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the pattern is {pattern} bytes, the payload {payload} bytes")]
pub struct SizeMismatch {
    /// Size of the pattern.
    pub pattern: usize,
    /// Size of the payload.
    pub payload: usize,
}

/// Where a role field sits in the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RoleField {
    /// Byte offset.
    pub offset: usize,
    kind: Kind,
}

impl RoleField {
    /// Width of the field in bits; sequence numbers wrap there.
    #[must_use]
    pub fn bits(&self) -> u32 {
        u32::try_from(self.kind.width() * 8).unwrap_or(64)
    }
}

/// A parsed pattern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pattern {
    /// The byte order.
    pub order: ByteOrder,
    /// The items in order.
    pub fields: Vec<Field>,
    size: usize,
    seq: Option<RoleField>,
    ts_ns: Option<RoleField>,
}

/// Name of the field that drives loss detection.
pub const ROLE_SEQ: &str = "seq";
/// Name of the field that carries the publisher's `CLOCK_MONOTONIC` time in nanoseconds.
pub const ROLE_TS_NS: &str = "ts_ns";

fn is_name_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_name_char(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

impl Pattern {
    /// Parses a pattern.
    ///
    /// # Errors
    /// With the byte position of the first fault.
    pub fn parse(text: &str) -> Result<Self, PatternError> {
        let b = text.as_bytes();
        let mut i = 0;
        let order = match b.first() {
            Some(b'<') => ByteOrder::Little,
            Some(b'>') => ByteOrder::Big,
            Some(b'=') => ByteOrder::Native,
            _ => ByteOrder::Native,
        };
        if matches!(b.first(), Some(b'<' | b'>' | b'=')) {
            i = 1;
        }
        let mut fields: Vec<Field> = Vec::new();
        let mut size: usize = 0;
        let mut seq = None;
        let mut ts_ns = None;
        loop {
            while i < b.len() && b[i].is_ascii_whitespace() {
                i += 1;
            }
            if i == b.len() {
                break;
            }
            let start = i;
            // A name is an identifier directly followed by `:`.
            let mut name = None;
            let mut j = i;
            while j < b.len() && is_name_char(b[j]) {
                j += 1;
            }
            if j < b.len() && b[j] == b':' {
                if j == i || !is_name_start(b[i]) {
                    return Err(PatternError::BadName(start));
                }
                name = Some(text[i..j].to_owned());
                i = j + 1;
            }
            let digits = i;
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            let count = if i > digits {
                let n: usize = text[digits..i].parse().map_err(|_| PatternError::TooLarge(digits))?;
                if n == 0 {
                    return Err(PatternError::ZeroCount(digits));
                }
                Some(n)
            } else {
                None
            };
            let Some(&letter) = b.get(i) else {
                return Err(PatternError::MissingLetter(start));
            };
            let kind = match Kind::from_letter(char::from(letter)) {
                Some(k) => k,
                None if letter.is_ascii_whitespace() => return Err(PatternError::MissingLetter(start)),
                None => return Err(PatternError::UnknownLetter(i)),
            };
            i += 1;
            let field = Field { name, kind, count: count.unwrap_or(1) };
            if let Some(n) = &field.name {
                if kind == Kind::Pad {
                    return Err(PatternError::NamedPadding(start));
                }
                if kind != Kind::Bytes && field.count > 1 {
                    return Err(PatternError::NamedRepeat(start));
                }
                if fields.iter().any(|f| f.name.as_ref() == Some(n)) {
                    return Err(PatternError::DuplicateName(start));
                }
                for (role, slot) in [(ROLE_SEQ, &mut seq), (ROLE_TS_NS, &mut ts_ns)] {
                    if n == role {
                        if !kind.is_integer() {
                            return Err(PatternError::RoleType(role));
                        }
                        *slot = Some(RoleField { offset: size, kind });
                    }
                }
            }
            size = field.size().and_then(|s| size.checked_add(s)).ok_or(PatternError::TooLarge(start))?;
            fields.push(field);
        }
        if fields.is_empty() {
            return Err(PatternError::Empty);
        }
        Ok(Self { order, fields, size, seq, ts_ns })
    }

    /// Size in bytes.
    #[must_use]
    pub fn size(&self) -> usize {
        self.size
    }

    /// The `seq` field, if named.
    #[must_use]
    pub fn seq(&self) -> Option<RoleField> {
        self.seq
    }

    /// The `ts_ns` field, if named.
    #[must_use]
    pub fn ts_ns(&self) -> Option<RoleField> {
        self.ts_ns
    }

    /// Refuses a payload size other than the pattern's.
    ///
    /// # Errors
    /// [`SizeMismatch`] with both sizes.
    pub fn check_size(&self, payload: usize) -> Result<(), SizeMismatch> {
        if payload == self.size { Ok(()) } else { Err(SizeMismatch { pattern: self.size, payload }) }
    }

    fn bytes<const N: usize>(&self, d: &[u8]) -> [u8; N] {
        let mut a = [0u8; N];
        a.copy_from_slice(&d[..N]);
        if match self.order {
            ByteOrder::Little => cfg!(target_endian = "big"),
            ByteOrder::Big => cfg!(target_endian = "little"),
            ByteOrder::Native => false,
        } {
            a.reverse();
        }
        a
    }

    fn value(&self, kind: Kind, d: &[u8], count: usize) -> Value {
        match kind {
            Kind::I8 => Value::I8(i8::from_ne_bytes(self.bytes(d))),
            Kind::U8 => Value::U8(d[0]),
            Kind::I16 => Value::I16(i16::from_ne_bytes(self.bytes(d))),
            Kind::U16 => Value::U16(u16::from_ne_bytes(self.bytes(d))),
            Kind::I32 => Value::I32(i32::from_ne_bytes(self.bytes(d))),
            Kind::U32 => Value::U32(u32::from_ne_bytes(self.bytes(d))),
            Kind::I64 => Value::I64(i64::from_ne_bytes(self.bytes(d))),
            Kind::U64 => Value::U64(u64::from_ne_bytes(self.bytes(d))),
            Kind::F32 => Value::F32(f32::from_ne_bytes(self.bytes(d))),
            Kind::F64 => Value::F64(f64::from_ne_bytes(self.bytes(d))),
            Kind::Bytes | Kind::Pad => Value::Bytes(d[..count].to_vec()),
        }
    }

    /// Decodes a payload of exactly the pattern's size. Padding is skipped; a repeated number gives one value each.
    ///
    /// # Errors
    /// [`SizeMismatch`] when `data` is not the pattern's size.
    pub fn decode<'p>(&'p self, data: &[u8]) -> Result<Vec<Decoded<'p>>, SizeMismatch> {
        self.check_size(data.len())?;
        let mut out = Vec::new();
        let mut off = 0;
        for f in &self.fields {
            match f.kind {
                Kind::Pad => off += f.count,
                Kind::Bytes => {
                    out.push(Decoded {
                        name: f.name.as_deref(),
                        offset: off,
                        value: self.value(f.kind, &data[off..], f.count),
                    });
                    off += f.count;
                }
                k => {
                    for _ in 0..f.count {
                        out.push(Decoded {
                            name: f.name.as_deref(),
                            offset: off,
                            value: self.value(k, &data[off..], 1),
                        });
                        off += k.width();
                    }
                }
            }
        }
        Ok(out)
    }

    /// The integer at a role field, as the unsigned number of its width (a signed value keeps its bits).
    /// `None` when `data` is too short.
    #[must_use]
    pub fn read_unsigned(&self, f: RoleField, data: &[u8]) -> Option<u64> {
        let d = data.get(f.offset..f.offset + f.kind.width())?;
        Some(match self.value(f.kind, d, 1) {
            Value::I8(v) => u64::from(v.cast_unsigned()),
            Value::U8(v) => u64::from(v),
            Value::I16(v) => u64::from(v.cast_unsigned()),
            Value::U16(v) => u64::from(v),
            Value::I32(v) => u64::from(v.cast_unsigned()),
            Value::U32(v) => u64::from(v),
            Value::I64(v) => v.cast_unsigned(),
            Value::U64(v) => v,
            Value::F32(_) | Value::F64(_) | Value::Bytes(_) => return None,
        })
    }

    /// The `ts_ns` value of `data`; `None` without the field, for a short payload, or for a negative signed value.
    #[must_use]
    pub fn read_ts_ns(&self, data: &[u8]) -> Option<u64> {
        let f = self.ts_ns?;
        let v = self.read_unsigned(f, data)?;
        let negative = f.kind.is_signed() && (v >> (f.bits() - 1)) & 1 == 1;
        (!negative).then_some(v)
    }

    /// The `seq` value of `data`, unsigned in the field's width.
    #[must_use]
    pub fn read_seq(&self, data: &[u8]) -> Option<u64> {
        self.read_unsigned(self.seq?, data)
    }
}

/// One decoded value.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Decoded<'p> {
    /// The field's name.
    pub name: Option<&'p str>,
    /// Byte offset in the payload.
    pub offset: usize,
    /// The value.
    pub value: Value,
}

/// A decoded value.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    /// `b`
    I8(i8),
    /// `B`
    U8(u8),
    /// `h`
    I16(i16),
    /// `H`
    U16(u16),
    /// `i`
    I32(i32),
    /// `I`
    U32(u32),
    /// `q`
    I64(i64),
    /// `Q`
    U64(u64),
    /// `f`
    F32(f32),
    /// `d`
    F64(f64),
    /// `Ns`
    Bytes(Vec<u8>),
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Text form: numbers as they are, floats with six decimals, bytes as a quoted string when every byte is printable
/// ASCII, else `0x` and hex. Nothing in it can act on a terminal.
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::I8(v) => write!(f, "{v}"),
            Self::U8(v) => write!(f, "{v}"),
            Self::I16(v) => write!(f, "{v}"),
            Self::U16(v) => write!(f, "{v}"),
            Self::I32(v) => write!(f, "{v}"),
            Self::U32(v) => write!(f, "{v}"),
            Self::I64(v) => write!(f, "{v}"),
            Self::U64(v) => write!(f, "{v}"),
            Self::F32(v) => write!(f, "{v:.6}"),
            Self::F64(v) => write!(f, "{v:.6}"),
            Self::Bytes(v) if v.iter().all(|b| b.is_ascii_graphic() || *b == b' ') => {
                write!(f, "\"{}\"", String::from_utf8_lossy(v))
            }
            Self::Bytes(v) => write!(f, "0x{}", hex(v)),
        }
    }
}

/// JSON form: numbers as numbers (a non-finite float as `null`), bytes as a lower-case hex string.
impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::I8(v) => s.serialize_i8(*v),
            Self::U8(v) => s.serialize_u8(*v),
            Self::I16(v) => s.serialize_i16(*v),
            Self::U16(v) => s.serialize_u16(*v),
            Self::I32(v) => s.serialize_i32(*v),
            Self::U32(v) => s.serialize_u32(*v),
            Self::I64(v) => s.serialize_i64(*v),
            Self::U64(v) => s.serialize_u64(*v),
            Self::F32(v) if v.is_finite() => s.serialize_f32(*v),
            Self::F64(v) if v.is_finite() => s.serialize_f64(*v),
            Self::F32(_) | Self::F64(_) => s.serialize_none(),
            Self::Bytes(v) => s.serialize_str(&hex(v)),
        }
    }
}

/// A payload without a pattern: 16 bytes per line, offset, hex, and the printable ASCII with `.` for the rest.
#[must_use]
pub fn hex_dump(data: &[u8]) -> String {
    let mut o = String::new();
    for (n, chunk) in data.chunks(16).enumerate() {
        let _ = write!(o, "{:08x} ", n * 16);
        for i in 0..16 {
            if i == 8 {
                o.push(' ');
            }
            match chunk.get(i) {
                Some(b) => {
                    let _ = write!(o, " {b:02x}");
                }
                None => o.push_str("   "),
            }
        }
        o.push_str("  |");
        o.extend(chunk.iter().map(|&b| if b.is_ascii_graphic() || b == b' ' { char::from(b) } else { '.' }));
        o.push_str("|\n");
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(p: &Pattern) -> Vec<(Kind, usize)> {
        p.fields.iter().map(|f| (f.kind, f.count)).collect()
    }

    type Row = (&'static str, ByteOrder, &'static [(Kind, usize)], usize);

    #[test]
    fn letters_counts_and_sizes_parse_as_labcommander_table() {
        use Kind::*;
        let table: &[Row] = &[
            ("<HHI", ByteOrder::Little, &[(U16, 1), (U16, 1), (U32, 1)], 8),
            (">I4sH", ByteOrder::Big, &[(U32, 1), (Bytes, 4), (U16, 1)], 10),
            ("<H2xI", ByteOrder::Little, &[(U16, 1), (Pad, 2), (U32, 1)], 8),
            ("<3H", ByteOrder::Little, &[(U16, 3)], 6),
            (
                "=bBhHiIqQfd",
                ByteOrder::Native,
                &[(I8, 1), (U8, 1), (I16, 1), (U16, 1), (I32, 1), (U32, 1), (I64, 1), (U64, 1), (F32, 1), (F64, 1)],
                42,
            ),
            ("QQ", ByteOrder::Native, &[(U64, 1), (U64, 1)], 16),
        ];
        for (text, order, fields, size) in table {
            let p = Pattern::parse(text).unwrap_or_else(|e| panic!("{text}: {e}"));
            assert_eq!(p.order, *order, "{text}");
            assert_eq!(kinds(&p), *fields, "{text}");
            assert_eq!(p.size(), *size, "{text}");
        }
    }

    #[test]
    fn decode_follows_byte_order_skips_padding_and_keeps_bytes_as_labcommander_table() {
        let table: &[(&str, &[u8], &[Value])] = &[
            ("<HI", &[1, 0, 4, 3, 2, 1], &[Value::U16(1), Value::U32(0x0102_0304)]),
            (">HI", &[0, 1, 1, 2, 3, 4], &[Value::U16(1), Value::U32(0x0102_0304)]),
            ("<H4s", &[0x2a, 0, b't', b'e', b's', b't'], &[Value::U16(42), Value::Bytes(b"test".to_vec())]),
            ("<H2xI", &[1, 0, 0xff, 0xff, 4, 0, 0, 0], &[Value::U16(1), Value::U32(4)]),
            ("<2h", &[0xff, 0xff, 2, 0], &[Value::I16(-1), Value::I16(2)]),
            ("<f", &1.5f32.to_le_bytes(), &[Value::F32(1.5)]),
        ];
        for (text, data, want) in table {
            let p = Pattern::parse(text).unwrap();
            let got: Vec<Value> = p.decode(data).unwrap().into_iter().map(|d| d.value).collect();
            assert_eq!(&got, want, "{text}");
        }
        assert_eq!(Value::U16(42).to_string(), "42");
        assert_eq!(Value::F32(3.25).to_string(), "3.250000");
        assert_eq!(Value::Bytes(b"test".to_vec()).to_string(), "\"test\"");
        assert_eq!(Value::Bytes(vec![0, 0xff]).to_string(), "0x00ff");
    }

    #[test]
    fn size_mismatch_is_refused_with_both_sizes() {
        let p = Pattern::parse("<seq:Q ts_ns:Q 6d").unwrap();
        assert_eq!(p.size(), 64);
        let e = p.check_size(48).unwrap_err();
        assert_eq!(e, SizeMismatch { pattern: 64, payload: 48 });
        assert_eq!(e.to_string(), "the pattern is 64 bytes, the payload 48 bytes");
        assert!(p.decode(&[0u8; 65]).is_err(), "a longer payload is refused too");
        assert!(p.decode(&[0u8; 64]).is_ok());
    }

    #[test]
    fn named_fields_carry_names_and_roles() {
        let p = Pattern::parse("<seq:H ts_ns:Q x:f label:4s 2x").unwrap();
        let mut data = Vec::new();
        data.extend(7u16.to_le_bytes());
        data.extend(123u64.to_le_bytes());
        data.extend(0.5f32.to_le_bytes());
        data.extend(b"ab\0c");
        data.extend([0, 0]);
        let d = p.decode(&data).unwrap();
        let names: Vec<_> = d.iter().map(|d| (d.name, d.offset)).collect();
        assert_eq!(names, [(Some("seq"), 0), (Some("ts_ns"), 2), (Some("x"), 10), (Some("label"), 14)]);
        assert_eq!(p.read_seq(&data), Some(7));
        assert_eq!(p.seq().unwrap().bits(), 16);
        assert_eq!(p.read_ts_ns(&data), Some(123));

        assert_eq!(Pattern::parse("seq:d"), Err(PatternError::RoleType("seq")));
        assert_eq!(Pattern::parse("ts_ns:8s"), Err(PatternError::RoleType("ts_ns")));
        assert_eq!(Pattern::parse("a:Q a:Q"), Err(PatternError::DuplicateName(4)));
        assert_eq!(Pattern::parse("p:3d"), Err(PatternError::NamedRepeat(0)));
        assert_eq!(Pattern::parse("p:2x"), Err(PatternError::NamedPadding(0)));
        assert_eq!(Pattern::parse("9a:Q"), Err(PatternError::BadName(0)));
    }

    #[test]
    fn faults_are_refused_by_position_without_expanding_counts() {
        assert_eq!(Pattern::parse(""), Err(PatternError::Empty));
        assert_eq!(Pattern::parse("<"), Err(PatternError::Empty));
        assert_eq!(Pattern::parse("<HZ"), Err(PatternError::UnknownLetter(2)));
        assert_eq!(Pattern::parse("@H"), Err(PatternError::UnknownLetter(0)), "only < > = are byte orders");
        assert_eq!(Pattern::parse("<H 4"), Err(PatternError::MissingLetter(3)));
        assert_eq!(Pattern::parse("0s"), Err(PatternError::ZeroCount(0)));
        // A huge count is a size, not a vector of fields.
        assert_eq!(Pattern::parse("1000000000000Q").unwrap().size(), 8_000_000_000_000);
        assert_eq!(Pattern::parse("99999999999999999999Q"), Err(PatternError::TooLarge(0)));
        assert_eq!(Pattern::parse("3000000000000000000Q"), Err(PatternError::TooLarge(0)));
    }

    #[test]
    fn hex_dump_shows_offset_hex_and_printable_ascii_only() {
        let d = hex_dump(b"Hello\x1b[2J\x00world!!!!\x85z");
        assert_eq!(
            d,
            "00000000  48 65 6c 6c 6f 1b 5b 32  4a 00 77 6f 72 6c 64 21  |Hello.[2J.world!|\n\
             00000010  21 21 21 85 7a                                    |!!!.z|\n"
        );
    }
}
