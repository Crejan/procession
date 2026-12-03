//! Between Python objects and `serde_json`'s values, which are what the core of place reads and writes.

use p_ermit::text;
use pyo3::prelude::*;
use pyo3::types::{PyBool, PyDict, PyFloat, PyInt, PyList, PyString, PyTuple};
use serde_json::{Map, Number, Value};

use crate::{Error, refusal};

/// As deep as `serde_json` reads; a list or dict that holds itself ends here too.
const MAX_DEPTH: usize = 128;

pub(crate) fn to_python(py: Python<'_>, v: &Value) -> PyResult<Py<PyAny>> {
    Ok(match v {
        Value::Null => py.None(),
        Value::Bool(b) => PyBool::new(py, *b).to_owned().into_any().unbind(),
        Value::Number(n) => match (n.as_i64(), n.as_u64()) {
            (Some(i), _) => i.into_pyobject(py)?.into_any().unbind(),
            (None, Some(u)) => u.into_pyobject(py)?.into_any().unbind(),
            (None, None) => PyFloat::new(py, n.as_f64().ok_or_else(|| Error::new_err("a number"))?).into_any().unbind(),
        },
        Value::String(s) => PyString::new(py, s).into_any().unbind(),
        Value::Array(a) => {
            let list = PyList::empty(py);
            for x in a {
                list.append(to_python(py, x)?)?;
            }
            list.into_any().unbind()
        }
        Value::Object(o) => {
            let dict = PyDict::new(py);
            for (k, x) in o {
                dict.set_item(k, to_python(py, x)?)?;
            }
            dict.into_any().unbind()
        }
    })
}

/// `object` (`None`, `bool`, `int`, `float`, `str`, `list`, `tuple`, `dict` with `str` keys) as a value; anything
/// else, and what JSON or 64 bits cannot hold, is refused by its path from `$`. Nothing is coerced.
pub(crate) fn from_python(object: &Bound<'_, PyAny>) -> PyResult<Value> {
    value(object, "$", 0)
}

fn value(object: &Bound<'_, PyAny>, path: &str, depth: usize) -> PyResult<Value> {
    let no = |why: &str| refusal(format!("{why} at {path}"));
    if depth > MAX_DEPTH {
        return Err(refusal("the value is nested too deep"));
    }
    if object.is_none() {
        return Ok(Value::Null);
    }
    // Before `int`: a `bool` is one.
    if let Ok(b) = object.cast::<PyBool>() {
        return Ok(Value::Bool(b.is_true()));
    }
    if let Ok(i) = object.cast::<PyInt>() {
        return i
            .extract::<i64>()
            .map(Value::from)
            .or_else(|_| i.extract::<u64>().map(Value::from))
            .map_err(|_| no("an integer beyond 64 bits"));
    }
    if let Ok(f) = object.cast::<PyFloat>() {
        return Number::from_f64(f.value()).map(Value::Number).ok_or_else(|| no("a number that is not finite"));
    }
    if let Ok(s) = object.cast::<PyString>() {
        return s.to_str().map(Value::from).map_err(|_| no("a string that is not Unicode"));
    }
    let items = |all: &mut dyn Iterator<Item = Bound<'_, PyAny>>| {
        all.enumerate()
            .map(|(i, x)| value(&x, &format!("{path}[{i}]"), depth + 1))
            .collect::<PyResult<Vec<_>>>()
            .map(Value::Array)
    };
    if let Ok(list) = object.cast::<PyList>() {
        return items(&mut list.iter());
    }
    if let Ok(tuple) = object.cast::<PyTuple>() {
        return items(&mut tuple.iter());
    }
    if let Ok(dict) = object.cast::<PyDict>() {
        let mut members = Map::new();
        for (k, x) in dict.iter() {
            let key =
                k.cast::<PyString>().ok().and_then(|k| k.to_str().ok()).ok_or_else(|| no("a key that is no str"))?;
            let here = format!("{path}.{}", text::escape_clipped(key, 64).text);
            members.insert(key.to_owned(), value(&x, &here, depth + 1)?);
        }
        return Ok(Value::Object(members));
    }
    Err(no("a value that is not JSON"))
}
