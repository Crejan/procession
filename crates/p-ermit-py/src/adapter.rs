//! `p_ermit.adapter`: the adapter's side of place's contract, `p-lace-adapter`.

use p_lace_adapter::{Answer, AnswerError, Describe, MAX_STDIN, read_call as read};
use pyo3::exceptions::PySystemExit;
use pyo3::prelude::*;
use pyo3::types::{PyBytes, PyModule};
use serde_json::Value;

use crate::convert::{from_python, to_python};
use crate::{Error, json, refusal};

/// A call as the contract's input object says it; a member that the verb has not is `None`.
#[pyclass(frozen, get_all, module = "p_ermit.adapter")]
struct Call {
    verb: &'static str,
    config: Py<PyAny>,
    resource: Py<PyAny>,
    reservations: Py<PyAny>,
    action: Py<PyAny>,
    params: Py<PyAny>,
    caller: Py<PyAny>,
    event: Py<PyAny>,
    before: Py<PyAny>,
    after: Py<PyAny>,
}

/// Standard input to its end, or one byte more than a call may have.
fn input(stdin: &Bound<'_, PyAny>) -> PyResult<Vec<u8>> {
    // `sys.stdin` is text over `buffer`; what is read here is bytes.
    let stream = stdin.getattr_opt("buffer")?.unwrap_or_else(|| stdin.clone());
    let mut bytes = Vec::new();
    while bytes.len() <= MAX_STDIN {
        let chunk = stream.call_method1("read", (MAX_STDIN + 1 - bytes.len(),))?;
        let chunk = chunk.cast::<PyBytes>().map_err(|_| Error::new_err("standard input does not give bytes"))?;
        if chunk.as_bytes().is_empty() {
            break;
        }
        bytes.extend_from_slice(chunk.as_bytes());
    }
    Ok(bytes)
}

/// The call of the core: the verb from the last of `argv`, the object from `stdin` (`sys.stdin` or a binary stream).
#[pyfunction]
fn read_call(py: Python<'_>, argv: Vec<String>, stdin: &Bound<'_, PyAny>) -> PyResult<Call> {
    let bytes = input(stdin)?;
    let call = read(&argv, bytes.as_slice()).map_err(refusal)?;
    json::numbers(&bytes)?;
    // The wire object of the call that was read and typed.
    let wire = call.to_input().map_err(refusal)?;
    let wire = p_ermit::json::parse_slice(&wire).map_err(refusal)?;
    let member = |name: &str| to_python(py, wire.get(name).unwrap_or(&Value::Null));
    Ok(Call {
        verb: call.verb().as_str(),
        config: member("config")?,
        resource: member("resource")?,
        reservations: member("reservations")?,
        action: member("action")?,
        params: member("params")?,
        caller: member("caller")?,
        event: member("event")?,
        before: member("before")?,
        after: member("after")?,
    })
}

/// Raises unless `params` fit the schema of `action` in `describe`, by the validator the core uses.
#[pyfunction]
fn check_params(describe: &Bound<'_, PyAny>, action: &str, params: &Bound<'_, PyAny>) -> PyResult<()> {
    let describe: Describe = serde_json::from_value(from_python(describe)?)
        .map_err(|_| Error::new_err("the description is not of the contract's form"))?;
    describe.check_params(action, &from_python(params)?).map_err(refusal)
}

/// Write the answer and raise `SystemExit` with its code; or raise `p_ermit.Error` with nothing written.
fn end(answer: Result<Answer, AnswerError>) -> PyResult<()> {
    let code = answer.map_err(refusal)?.write_out();
    Err(PySystemExit::new_err(code))
}

/// Exit 0 with this `dict` (`schema_version` is added).
#[pyfunction]
fn answer(obj: &Bound<'_, PyAny>) -> PyResult<()> {
    end(Answer::try_done(from_python(obj)?))
}

/// Exit 1: refused, with the reason the caller is shown.
#[pyfunction]
fn refuse(message: &str) -> PyResult<()> {
    end(Answer::try_refused(message))
}

/// Exit 2: the target cannot be reached now.
#[pyfunction]
fn unreachable(message: &str) -> PyResult<()> {
    end(Answer::try_unreachable(message))
}

pub(crate) fn fill(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add_class::<Call>()?;
    m.add_function(wrap_pyfunction!(read_call, m)?)?;
    m.add_function(wrap_pyfunction!(check_params, m)?)?;
    m.add_function(wrap_pyfunction!(answer, m)?)?;
    m.add_function(wrap_pyfunction!(refuse, m)?)?;
    m.add_function(wrap_pyfunction!(unreachable, m)?)
}
