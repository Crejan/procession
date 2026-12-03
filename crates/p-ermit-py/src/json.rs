//! `p_ermit.json`: `p_ermit::json`, and no number that would be rounded.

use p_ermit::json;
use pyo3::prelude::*;
use pyo3::types::{PyByteArray, PyBytes, PyModule, PyString};
use serde_json::Value;

use crate::convert::to_python;
use crate::{Error, refusal};

/// A document read strictly: no repeated key at any depth, every number kept.
pub(crate) fn read(bytes: &[u8]) -> PyResult<Value> {
    let value = json::parse_slice(bytes).map_err(refusal)?;
    numbers(bytes)?;
    Ok(value)
}

/// `json::check_numbers` on bytes that were read as JSON.
pub(crate) fn numbers(bytes: &[u8]) -> PyResult<()> {
    let text = std::str::from_utf8(bytes).map_err(|_| Error::new_err("not UTF-8"))?;
    json::check_numbers(text).map_err(refusal)
}

fn document(s: &Bound<'_, PyAny>) -> PyResult<Value> {
    if let Ok(s) = s.cast::<PyString>() {
        read(s.to_str().map_err(|_| Error::new_err("a string that is not Unicode"))?.as_bytes())
    } else if let Ok(b) = s.cast::<PyBytes>() {
        read(b.as_bytes())
    } else if let Ok(b) = s.cast::<PyByteArray>() {
        read(&b.to_vec())
    } else {
        Err(pyo3::exceptions::PyTypeError::new_err("a str or bytes is wanted"))
    }
}

/// The value of the JSON document `s` (`str` or `bytes`).
#[pyfunction]
fn loads(py: Python<'_>, s: &Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    to_python(py, &document(s)?)
}

/// Raises where `loads` would; keeps nothing.
#[pyfunction]
fn check(s: &Bound<'_, PyAny>) -> PyResult<()> {
    document(s).map(drop)
}

pub(crate) fn fill(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(loads, m)?)?;
    m.add_function(wrap_pyfunction!(check, m)?)
}
