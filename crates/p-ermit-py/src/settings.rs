//! `p_ermit.settings`: `p_ermit::settings`, the checks on the open file.

use std::path::PathBuf;

use p_ermit::settings::{self, DEFAULT_MAX_BYTES};
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyModule};

use crate::convert::to_python;
use crate::{json, refusal};

/// The bytes of a file only root or this user can write, at most `limit` of them.
#[pyfunction]
fn read_checked<'py>(py: Python<'py>, path: PathBuf, limit: u64) -> PyResult<Bound<'py, PyBytes>> {
    // `read_checked` reads one byte past the limit.
    let bytes = settings::read_checked(&path, limit.min(u64::MAX - 1)).map_err(refusal)?;
    Ok(PyBytes::new(py, &bytes))
}

/// `read_checked`, then `p_ermit.json.loads`.
#[pyfunction]
fn read_json(py: Python<'_>, path: PathBuf, limit: u64) -> PyResult<Py<PyAny>> {
    let bytes = settings::read_checked(&path, limit.min(u64::MAX - 1)).map_err(refusal)?;
    to_python(py, &json::read(&bytes)?)
}

/// The bytes of a file nobody but root or this user can read or write, at most 1 MiB.
#[pyfunction]
fn read_secret<'py>(py: Python<'py>, path: PathBuf) -> PyResult<Bound<'py, PyBytes>> {
    let bytes = settings::read_secret_checked(&path, DEFAULT_MAX_BYTES).map_err(refusal)?;
    Ok(PyBytes::new(py, &bytes))
}

/// `read_secret`, or `None` if there is no such file.
#[pyfunction]
fn read_secret_optional<'py>(py: Python<'py>, path: PathBuf) -> PyResult<Option<Bound<'py, PyBytes>>> {
    let bytes = settings::read_secret_optional(&path, DEFAULT_MAX_BYTES).map_err(refusal)?;
    Ok(bytes.map(|b| PyBytes::new(py, &b)))
}

pub(crate) fn fill(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_function(wrap_pyfunction!(read_checked, m)?)?;
    m.add_function(wrap_pyfunction!(read_json, m)?)?;
    m.add_function(wrap_pyfunction!(read_secret, m)?)?;
    m.add_function(wrap_pyfunction!(read_secret_optional, m)?)
}
