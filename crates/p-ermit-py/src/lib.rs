//! The Python package `p_ermit` (`doc/adr/python-binding-of-p-ermit.md`; what it offers: `SPEC.md`): PyO3 glue over
//! `p-ermit` and `p-lace-adapter`. No rule lives here: every function hands to a function that Rust callers use too, and
//! a refusal is `p_ermit.Error` with that function's text, which names a path or a key and never a value.

use pyo3::exceptions::PyValueError;
use pyo3::prelude::*;
use pyo3::types::PyModule;

mod adapter;
mod convert;
mod json;
mod settings;
mod text;

pyo3::create_exception!(p_ermit, Error, PyValueError, "A refusal of p_ermit: what and where, never a value.");

fn refusal(e: impl std::fmt::Display) -> PyErr {
    Error::new_err(e.to_string())
}

/// `p_ermit.<name>`, as an attribute of `parent` and importable by that name.
fn submodule(parent: &Bound<'_, PyModule>, name: &str, fill: fn(&Bound<'_, PyModule>) -> PyResult<()>) -> PyResult<()> {
    let py = parent.py();
    let full = format!("p_ermit.{name}");
    let module = PyModule::new(py, &full)?;
    fill(&module)?;
    parent.add(name, &module)?;
    py.import("sys")?.getattr("modules")?.set_item(full, module)
}

#[pymodule]
#[pyo3(name = "p_ermit")]
fn python_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("Error", m.py().get_type::<Error>())?;
    submodule(m, "text", text::fill)?;
    submodule(m, "json", json::fill)?;
    submodule(m, "settings", settings::fill)?;
    submodule(m, "adapter", adapter::fill)
}
