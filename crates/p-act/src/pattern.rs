//! A pattern that holds a value only if it matches **the whole of it** (feature `pattern`): the one way a parameter is held
//! against a pattern, for a service's catalogue and for whatever else narrows a parameter by one.
//!
//! The pattern is compiled on its own first, so that it is one well-formed expression, and then used as
//! `\A(?:<pattern>)\z`. No flag a pattern sets changes what `\A` and `\z` mean, and a well-formed expression cannot close
//! the group it is put in. What it can do is end in a comment (`(?x)#`) that takes the end of the wrap with it: then the
//! whole does not compile, and the pattern is refused. The engine is the `regex` crate, which has no backreference and no
//! look-around and searches in time linear in the value's length.

use regex::{Regex, RegexBuilder};

/// What the engine is bounded by, stated by the caller; `None` leaves the engine's own limit. A pattern past a bound is
/// refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    /// The most the compiled pattern may take, in bytes.
    pub size_limit: Option<usize>,
    /// How deep the expression may nest, the wrap included.
    pub nest_limit: Option<u32>,
}

impl Bounds {
    /// The engine's standard limits.
    pub const ENGINE: Bounds = Bounds { size_limit: None, nest_limit: None };
}

/// A compiled pattern that holds whole values only.
#[derive(Debug)]
pub struct WholeValue(Regex);

impl WholeValue {
    /// Compiles `pattern` (the `regex` crate's syntax) within `bounds`.
    ///
    /// # Errors
    /// Why the engine does not take it, in one line.
    pub fn compile(pattern: &str, bounds: Bounds) -> Result<WholeValue, String> {
        build(pattern, bounds)?;
        build(&format!(r"\A(?:{pattern})\z"), bounds).map(WholeValue)
    }

    /// Whether the pattern matches all of `value`, from its first byte to its last.
    #[must_use]
    pub fn holds(&self, value: &str) -> bool {
        self.0.is_match(value)
    }
}

fn build(expression: &str, bounds: Bounds) -> Result<Regex, String> {
    let mut builder = RegexBuilder::new(expression);
    if let Some(bytes) = bounds.size_limit {
        builder.size_limit(bytes);
    }
    if let Some(depth) = bounds.nest_limit {
        builder.nest_limit(depth);
    }
    // The engine's message for a syntax error quotes the expression over several lines; the last line says what is wrong.
    builder.build().map_err(|e| {
        let text = e.to_string();
        text.lines().last().unwrap_or("the engine refuses it").trim_start_matches("error: ").to_owned()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compiled(pattern: &str) -> WholeValue {
        WholeValue::compile(pattern, Bounds::ENGINE).unwrap_or_else(|why| panic!("{pattern:?}: {why}"))
    }

    #[test]
    fn a_pattern_matches_only_the_whole_value() {
        // Unanchored, anchored by halves or by lines, with a top-level alternation, with flags that move `^` and `$`.
        for pattern in ["abc", "^abc", "abc$", "^abc$", "abc|xyz", "^abc|xyz$", "(?m)^abc$", "(?ms)abc"] {
            let whole = compiled(pattern);
            assert!(whole.holds("abc"), "{pattern}");
            for part in ["abc\n", "\nabc", "abc\nabc", "xabc", "abcx", "abc ", "xyzabc", ""] {
                assert!(!whole.holds(part), "{pattern}: {part:?}");
            }
        }
    }

    #[test]
    fn a_pattern_cannot_escape_the_wrap() {
        // Each would match a part if it were pasted into the wrap unseen.
        for closing in ["a)|(?:b", "a)|.*(?:", ")|(", "a)\\z|(?:", "(?x)a)|.*(?# ", "a\\", "[", "(?x)a #"] {
            assert!(WholeValue::compile(closing, Bounds::ENGINE).is_err(), "{closing:?}");
        }
        // A comment that hides a closing parenthesis from the compile of the pattern alone: refused with the wrap, or,
        // where the comment ends inside the pattern, still held to the whole value.
        assert!(WholeValue::compile("(?x)a # )|.*(?:", Bounds::ENGINE).is_err());
        let ends_inside = compiled("(?x)a # )|.*(?:\n");
        assert!(ends_inside.holds("a") && !ends_inside.holds("ab") && !ends_inside.holds("b"));
    }

    #[test]
    fn a_pattern_past_the_callers_bounds_is_refused() {
        let large = "a{1000}";
        assert!(WholeValue::compile(large, Bounds::ENGINE).is_ok());
        assert!(WholeValue::compile(large, Bounds { size_limit: Some(1024), ..Bounds::ENGINE }).is_err());
        let deep = "((((a))))";
        assert!(WholeValue::compile(deep, Bounds::ENGINE).is_ok());
        assert!(WholeValue::compile(deep, Bounds { nest_limit: Some(2), ..Bounds::ENGINE }).is_err());
    }
}
