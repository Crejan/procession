//! `p_ermit.text`: `p_ermit::text`.

use p_ermit::text;
use pyo3::prelude::*;
use pyo3::types::PyModule;

use crate::refusal;

/// `text::Escaped`.
#[pyclass(frozen, get_all, module = "p_ermit.text")]
struct Escaped {
    text: String,
    flagged: usize,
}

#[pymethods]
impl Escaped {
    fn __str__(&self) -> &str {
        &self.text
    }
}

/// `text::Clipped`.
#[pyclass(frozen, get_all, module = "p_ermit.text")]
struct Clipped {
    text: String,
    flagged: usize,
    clipped: bool,
    full_len: usize,
}

#[pymethods]
impl Clipped {
    fn __str__(&self) -> &str {
        &self.text
    }
}

impl From<text::Escaped> for Escaped {
    fn from(e: text::Escaped) -> Self {
        Escaped { text: e.text, flagged: e.flagged }
    }
}

/// Raises if `s` has a control character, a bidirectional mark or a line or paragraph separator.
#[pyfunction]
fn check(s: &str) -> PyResult<()> {
    text::check(s).map_err(refusal)
}

/// `s` with every character `check` refuses made visible.
#[pyfunction]
fn escape(s: &str) -> Escaped {
    text::escape(s).into()
}

/// `escape` for bytes; what is not UTF-8 is shown byte by byte.
#[pyfunction]
fn escape_bytes(b: &[u8]) -> Escaped {
    text::escape_bytes(b).into()
}

/// `escape`, cut to at most `limit` characters between escapes.
#[pyfunction]
fn escape_clipped(s: &str, limit: usize) -> Clipped {
    let c = text::escape_clipped(s, limit);
    Clipped { text: c.text, flagged: c.flagged, clipped: c.clipped, full_len: c.full_len }
}

/// The text an escaped string stands for, or `None` if it is not in that form or stands for bytes that are no UTF-8.
#[pyfunction]
fn unescape(s: &str) -> Option<String> {
    text::unescape(s)
}

pub(crate) fn fill(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Escaped>()?;
    m.add_class::<Clipped>()?;
    m.add_function(wrap_pyfunction!(check, m)?)?;
    m.add_function(wrap_pyfunction!(escape, m)?)?;
    m.add_function(wrap_pyfunction!(escape_bytes, m)?)?;
    m.add_function(wrap_pyfunction!(escape_clipped, m)?)?;
    m.add_function(wrap_pyfunction!(unescape, m)?)
}
