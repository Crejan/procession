//! What may be shown to a person as it is (`doc/approval-formats.md`,
//! section 2; `doc/approvals.md`, R9). Text with a control character, a
//! bidirectional mark or a line or paragraph separator is refused, never cleaned.

/// The most characters of one field a dialog shows (`doc/approvals.md`,
/// section 7). Longer is refused.
pub const MAX_FIELD_CHARS: usize = 200;

/// Whether `text` holds nothing the shared rule refuses (its length is
/// the caller's limit, which differs by field).
#[must_use]
pub fn is_clean(text: &str) -> bool {
    p_ermit::text::check(text).is_ok()
}

/// Whether `text` can be shown as it is: at most [`MAX_FIELD_CHARS`]
/// characters, none refused by the shared rule.
#[must_use]
pub fn is_showable(text: &str) -> bool {
    text.chars().count() <= MAX_FIELD_CHARS && is_clean(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_is_showable() {
        assert!(is_showable("jan"));
        assert!(is_showable("git"));
        assert!(is_showable("Ünïcode ✓"));
        assert!(is_showable(""));
    }

    #[test]
    fn controls_are_not() {
        for text in ["a\nb", "a\tb", "a\u{0}b", "a\u{7F}b", "a\u{85}b", "a\u{9F}b", "\u{1B}[31m"] {
            assert!(!is_showable(text), "{text:?}");
        }
    }

    #[test]
    fn bidirectional_marks_are_not() {
        for c in ['\u{61C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202E}', '\u{2066}', '\u{2069}'] {
            assert!(!is_showable(&format!("ja{c}n")), "{c:?}");
        }
    }

    #[test]
    fn separators_are_not() {
        for c in ['\u{2028}', '\u{2029}'] {
            assert!(!is_showable(&format!("ja{c}n")), "{c:?}");
        }
    }

    #[test]
    fn length_counts_characters_not_bytes() {
        assert!(is_showable(&"é".repeat(MAX_FIELD_CHARS)));
        assert!(!is_showable(&"é".repeat(MAX_FIELD_CHARS + 1)));
    }
}
