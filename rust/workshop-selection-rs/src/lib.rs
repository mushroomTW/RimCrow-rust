//! Python bindings for `backend/database/workshop_selection.py`: generated from the signatures in `port.rs` by rust-anything.
//! Regenerate with `rust-anything refresh` after changing them.

#![allow(clippy::too_many_arguments)]
// Without the module (a front door links the crate as a plain library) nothing calls these.
#![cfg_attr(not(feature = "python-module"), allow(dead_code, unused_imports))]

use pyo3::prelude::*;

pub mod js;
pub mod port;
pub mod pyconv;
pub mod pynum;

#[allow(unused_imports)]
use pynum::Num;

fn error(message: String) -> PyErr {
    use pyo3::exceptions as e;
    const ORIGINAL_PACKAGES: &[&str] = &["database"];
    /// The subclass that prints the message, made once per original class and kept, so every raise
    /// of the class gives the same type. It pickles through `_unpickled_error`, since pickle looks the
    /// name up and finds the original.
    fn printing<'py>(
        py: Python<'py>,
        class: &Bound<'py, pyo3::types::PyType>,
        base_str: &Bound<'py, PyAny>,
    ) -> Option<Bound<'py, pyo3::types::PyType>> {
        static MADE: pyo3::sync::PyOnceLock<Py<pyo3::types::PyDict>> =
            pyo3::sync::PyOnceLock::new();
        let made = MADE
            .get_or_init(py, || pyo3::types::PyDict::new(py).unbind())
            .bind(py);
        if let Ok(Some(found)) = made.get_item(class) {
            return found.cast_into().ok();
        }
        let attrs = pyo3::types::PyDict::new(py);
        attrs.set_item("__str__", base_str).ok()?;
        for key in ["__module__", "__qualname__", "__doc__"] {
            attrs.set_item(key, class.getattr(key).ok()?).ok()?;
        }
        static REDUCE: pyo3::sync::PyOnceLock<Option<Py<PyAny>>> = pyo3::sync::PyOnceLock::new();
        let reduce = REDUCE.get_or_init(py, || {
            let rebuild = NATIVE.get(py)?.bind(py).getattr("_unpickled_error").ok()?;
            let globals = pyo3::types::PyDict::new(py);
            py.run(
                cr"
def make(rebuild):
    def __reduce__(self):
        kind = f'{type(self).__module__}.{type(self).__name__}'
        state = getattr(self, '__dict__', None)
        return (rebuild, (kind, str(self)), state) if state else (rebuild, (kind, str(self)))
    return __reduce__
",
                Some(&globals),
                None,
            )
            .ok()?;
            Some(
                globals
                    .get_item("make")
                    .ok()??
                    .call1((rebuild,))
                    .ok()?
                    .unbind(),
            )
        });
        if let Some(reduce) = reduce {
            attrs.set_item("__reduce__", reduce.bind(py)).ok()?;
        }
        let built = py
            .import("builtins")
            .ok()?
            .getattr("type")
            .ok()?
            .call1((class.name().ok()?, (class,), attrs))
            .ok()?;
        let kept = made
            .call_method1("setdefault", (class, &built))
            .unwrap_or(built);
        kept.cast_into().ok()
    }
    /// The class made without running its `__init__`, for a constructor that takes other arguments
    /// than the message (or none): `__new__` keeps the message as the exception's `args`. A class
    /// whose own `__str__` reads what its `__init__` would have set is raised through a subclass of
    /// the same name and module that prints the message, so `except` on the class still catches it.
    fn without_init<'py>(
        py: Python<'py>,
        class: &Bound<'py, pyo3::types::PyType>,
        text: &str,
    ) -> Option<Bound<'py, PyAny>> {
        let builtins = py.import("builtins").ok()?;
        let base_str = builtins
            .getattr("BaseException")
            .ok()?
            .getattr("__str__")
            .ok()?;
        let target = if class.getattr("__str__").ok()?.is(&base_str) {
            class.clone()
        } else {
            printing(py, class, &base_str)?
        };
        let value = target.call_method1("__new__", (&target, text)).ok()?;
        // A `__new__` of the class's own may hand back another object: leave that one alone.
        if !value.is_instance(class).ok()? {
            return None;
        }
        // It may also drop its arguments: the message goes in `args` either way, through
        // `BaseException.args` itself, since the class may override `__setattr__`.
        builtins
            .getattr("BaseException")
            .ok()?
            .getattr("args")
            .ok()?
            .call_method1("__set__", (&value, (text,)))
            .ok()?;
        Some(value)
    }
    /// `Err("Kind: text")` for a `Kind` the match below does not know: a built-in exception's name or
    /// `package.module.Class`, called with the text, or made without its `__init__` when that takes
    /// other arguments. None when it names no `Exception` subclass or no instance can be made.
    fn named_error(kind: &str, text: &str) -> Option<PyErr> {
        Python::attach(|py| {
            // Each dotted part must be a Python identifier, by Python's own rules (`str.isidentifier`).
            let identifier = |part: &str| {
                pyo3::types::PyString::new(py, part)
                    .call_method0("isidentifier")
                    .and_then(|ok| ok.extract::<bool>())
                    .unwrap_or(false)
            };
            if !kind.split('.').all(identifier) {
                return None;
            }
            let (module, name) = kind.rsplit_once('.').unwrap_or(("builtins", kind));
            let target_mod = if module == "builtins" {
                py.import("builtins").ok()?.into_any()
            } else {
                let sys_modules = py.import("sys").ok()?.getattr("modules").ok()?;
                let top = module.split('.').next().unwrap_or(module);
                match sys_modules.get_item(module) {
                    Ok(loaded) => loaded,
                    Err(_) if ORIGINAL_PACKAGES.contains(&top) => {
                        py.import(module).ok()?.into_any()
                    }
                    Err(_) => return None,
                }
            };
            let class = target_mod.getattr(name).ok()?;
            let class = class.cast_into::<pyo3::types::PyType>().ok()?;
            if !class
                .is_subclass_of::<pyo3::exceptions::PyException>()
                .ok()?
            {
                return None;
            }
            let value = match class.call1((text,)) {
                Ok(value) if value.is_instance(&class).ok()? => value,
                _ => without_init(py, &class, text)?,
            };
            Some(PyErr::from_value(value))
        })
    }
    let (kind, text) = message.split_once(": ").unwrap_or(("", message.as_str()));
    let text = text.to_string();
    match kind {
        "TypeError" => e::PyTypeError::new_err(text),
        "KeyError" => key_error(text),
        "IndexError" => e::PyIndexError::new_err(text),
        "OverflowError" => e::PyOverflowError::new_err(text),
        "ZeroDivisionError" => e::PyZeroDivisionError::new_err(text),
        "AttributeError" => e::PyAttributeError::new_err(text),
        "RuntimeError" => e::PyRuntimeError::new_err(text),
        "NotImplementedError" => e::PyNotImplementedError::new_err(text),
        "LookupError" => e::PyLookupError::new_err(text),
        "ArithmeticError" => e::PyArithmeticError::new_err(text),
        "UnicodeError" => e::PyUnicodeError::new_err(text),
        "ValueError" => e::PyValueError::new_err(text),
        _ => named_error(kind, &text).unwrap_or_else(|| e::PyValueError::new_err(message)),
    }
}

fn key_error(text: String) -> PyErr {
    if text.is_empty() {
        return pyo3::exceptions::PyKeyError::new_err(());
    }
    let key = Python::attach(|py| {
        let literal = py
            .import("ast")
            .ok()?
            .call_method1("literal_eval", (&text,))
            .ok()
            .filter(|key| {
                key.repr()
                    .and_then(|r| r.extract::<String>())
                    .is_ok_and(|r| r == text)
            });
        if let Some(key) = literal {
            return Some(key.unbind());
        }
        static PRINTED: pyo3::sync::PyOnceLock<Option<Py<PyAny>>> = pyo3::sync::PyOnceLock::new();
        let printed = PRINTED.get_or_init(py, || {
            let globals = pyo3::types::PyDict::new(py);
            py.run(
                cr"
class KeyText(str):
    __slots__ = ()
    def __repr__(self):
        return str.__str__(self)
    def __reduce__(self):
        return (str, (str.__str__(self),))
",
                Some(&globals),
                None,
            )
            .ok()?;
            Some(globals.get_item("KeyText").ok()??.unbind())
        });
        Some(printed.as_ref()?.bind(py).call1((&text,)).ok()?.unbind())
    });
    match key {
        Some(key) => pyo3::exceptions::PyKeyError::new_err((key,)),
        None => pyo3::exceptions::PyKeyError::new_err(text),
    }
}

/// The native module, kept so `error()` can name `_unpickled_error` for pickle.
static NATIVE: pyo3::sync::PyOnceLock<Py<PyModule>> = pyo3::sync::PyOnceLock::new();

/// What unpickling (or copying) an error of an original class calls: the error `error()` raises
/// for `kind: text`.
#[pyfunction]
#[pyo3(name = "_unpickled_error")]
fn unpickled_error(py: Python<'_>, kind: &str, text: &str) -> Py<PyAny> {
    error(format!("{kind}: {text}"))
        .value(py)
        .clone()
        .into_any()
        .unbind()
}

mod py_str {
    use pyo3::prelude::*;
    use pyo3::types::PyString;

    fn lone(obj: &Bound<'_, PyAny>) -> bool {
        obj.is_instance_of::<PyString>() && obj.extract::<String>().is_err()
    }

    fn refused(name: &str) -> PyErr {
        pyo3::exceptions::PyTypeError::new_err(format!(
            "argument '{name}': str holds a lone surrogate, which a Rust String cannot hold"
        ))
    }

    #[allow(dead_code)]
    fn one(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<String> {
        obj.extract::<String>()
            .map_err(|e| if lone(obj) { refused(name) } else { e })
    }

    #[allow(dead_code)]
    fn optional(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<Option<String>> {
        if obj.is_none() {
            Ok(None)
        } else {
            one(obj, name).map(Some)
        }
    }

    #[allow(dead_code)]
    fn list(obj: &Bound<'_, PyAny>, name: &str) -> PyResult<Vec<String>> {
        obj.extract::<Vec<String>>().map_err(|e| {
            let holds_lone = !obj.is_instance_of::<PyString>()
                && obj
                    .try_iter()
                    .is_ok_and(|items| items.flatten().any(|x| lone(&x)));
            if holds_lone { refused(name) } else { e }
        })
    }

    pub fn one_current_game_version(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "current_game_version")
    }

    pub fn one_package_id(obj: &Bound<'_, PyAny>) -> PyResult<String> {
        one(obj, "package_id")
    }

    pub fn optional_fallback_package_id(obj: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
        optional(obj, "fallback_package_id")
    }

    pub fn optional_source_origin(obj: &Bound<'_, PyAny>) -> PyResult<Option<String>> {
        optional(obj, "source_origin")
    }
}

fn normalize_cached_workshop_id_inner(workshop_id: Bound<'_, PyAny>) -> Result<String, String> {
    let workshop_id: serde_json::Value = crate::pyconv::FromPy::from_py(&workshop_id)?;
    let out = port::normalize_cached_workshop_id(workshop_id)?;
    Ok(out)
}

/// `normalize_cached_workshop_id`.
#[pyfunction]
#[pyo3(name = "normalize_cached_workshop_id", signature = (workshop_id))]
fn normalize_cached_workshop_id_py(workshop_id: Bound<'_, PyAny>) -> PyResult<String> {
    normalize_cached_workshop_id_inner(workshop_id).map_err(crate::error)
}

fn extract_workshop_id_from_url_inner(value: Bound<'_, PyAny>) -> Result<String, String> {
    let value: serde_json::Value = crate::pyconv::FromPy::from_py(&value)?;
    let out = port::extract_workshop_id_from_url(value)?;
    Ok(out)
}

/// `extract_workshop_id_from_url`.
#[pyfunction]
#[pyo3(name = "extract_workshop_id_from_url", signature = (value))]
fn extract_workshop_id_from_url_py(value: Bound<'_, PyAny>) -> PyResult<String> {
    extract_workshop_id_from_url_inner(value).map_err(crate::error)
}

fn build_install_source_inner(
    raw: Option<Bound<'_, PyAny>>,
    fallback_package_id: Option<String>,
    source_origin: Option<String>,
    is_replacement: Option<bool>,
) -> Result<Option<serde_json::Value>, String> {
    let raw: Option<serde_json::Value> = match &raw {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let out = port::build_install_source(raw, fallback_package_id, source_origin, is_replacement)?;
    Ok(out)
}

/// `build_install_source`.
#[pyfunction]
#[pyo3(name = "build_install_source", signature = (raw, fallback_package_id=String::from(""), source_origin=String::from("unknown"), is_replacement=false))]
fn build_install_source_py(
    py: Python<'_>,
    raw: Option<Bound<'_, PyAny>>,
    #[pyo3(from_py_with = crate::py_str::optional_fallback_package_id)] fallback_package_id: Option<
        String,
    >,
    #[pyo3(from_py_with = crate::py_str::optional_source_origin)] source_origin: Option<String>,
    is_replacement: Option<bool>,
) -> PyResult<Py<PyAny>> {
    build_install_source_inner(raw, fallback_package_id, source_origin, is_replacement)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn dedupe_install_sources_inner(
    sources: Bound<'_, PyAny>,
) -> Result<Vec<serde_json::Value>, String> {
    let sources: serde_json::Value = crate::pyconv::FromPy::from_py(&sources)?;
    let out = port::dedupe_install_sources(sources)?;
    Ok(out)
}

/// `dedupe_install_sources`.
#[pyfunction]
#[pyo3(name = "dedupe_install_sources", signature = (sources))]
fn dedupe_install_sources_py(py: Python<'_>, sources: Bound<'_, PyAny>) -> PyResult<Py<PyAny>> {
    dedupe_install_sources_inner(sources)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn install_source_sort_key_inner(
    current_game_version: String,
    source: Bound<'_, PyAny>,
) -> Result<serde_json::Value, String> {
    let source: serde_json::Value = crate::pyconv::FromPy::from_py(&source)?;
    let out = port::install_source_sort_key(current_game_version, source)?;
    Ok(out)
}

/// `install_source_sort_key`.
#[pyfunction]
#[pyo3(name = "install_source_sort_key", signature = (current_game_version, source))]
fn install_source_sort_key_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_current_game_version)] current_game_version: String,
    source: Bound<'_, PyAny>,
) -> PyResult<Py<PyAny>> {
    install_source_sort_key_inner(current_game_version, source)
        .map_err(crate::error)
        .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn select_best_workshop_detail_for_package_inner(
    package_id: String,
    meta_candidates: Option<Bound<'_, PyAny>>,
    replacement_candidates: Option<Bound<'_, PyAny>>,
    replacement_meta_map: Option<Bound<'_, PyAny>>,
    current_game_version: String,
) -> Result<Option<serde_json::Value>, String> {
    let meta_candidates: Option<serde_json::Value> = match &meta_candidates {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let replacement_candidates: Option<serde_json::Value> = match &replacement_candidates {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let replacement_meta_map: Option<serde_json::Value> = match &replacement_meta_map {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let out = port::select_best_workshop_detail_for_package(
        package_id,
        meta_candidates,
        replacement_candidates,
        replacement_meta_map,
        current_game_version,
    )?;
    Ok(out)
}

/// `select_best_workshop_detail_for_package`.
#[pyfunction]
#[pyo3(name = "select_best_workshop_detail_for_package", signature = (package_id, meta_candidates, replacement_candidates, replacement_meta_map=None, current_game_version=String::from("")))]
fn select_best_workshop_detail_for_package_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_package_id)] package_id: String,
    meta_candidates: Option<Bound<'_, PyAny>>,
    replacement_candidates: Option<Bound<'_, PyAny>>,
    replacement_meta_map: Option<Bound<'_, PyAny>>,
    #[pyo3(from_py_with = crate::py_str::one_current_game_version)] current_game_version: String,
) -> PyResult<Py<PyAny>> {
    select_best_workshop_detail_for_package_inner(
        package_id,
        meta_candidates,
        replacement_candidates,
        replacement_meta_map,
        current_game_version,
    )
    .map_err(crate::error)
    .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

fn build_workshop_detail_lookup_inner(
    package_id: String,
    meta_candidates: Option<Bound<'_, PyAny>>,
    replacement_candidates: Option<Bound<'_, PyAny>>,
    replacement_meta_map: Option<Bound<'_, PyAny>>,
    current_game_version: String,
) -> Result<serde_json::Value, String> {
    let meta_candidates: Option<serde_json::Value> = match &meta_candidates {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let replacement_candidates: Option<serde_json::Value> = match &replacement_candidates {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let replacement_meta_map: Option<serde_json::Value> = match &replacement_meta_map {
        None => None,
        Some(v) => Some(crate::pyconv::FromPy::from_py(v)?),
    };
    let out = port::build_workshop_detail_lookup(
        package_id,
        meta_candidates,
        replacement_candidates,
        replacement_meta_map,
        current_game_version,
    )?;
    Ok(out)
}

/// `build_workshop_detail_lookup`.
#[pyfunction]
#[pyo3(name = "build_workshop_detail_lookup", signature = (package_id, meta_candidates, replacement_candidates, replacement_meta_map=None, current_game_version=String::from("")))]
fn build_workshop_detail_lookup_py(
    py: Python<'_>,
    #[pyo3(from_py_with = crate::py_str::one_package_id)] package_id: String,
    meta_candidates: Option<Bound<'_, PyAny>>,
    replacement_candidates: Option<Bound<'_, PyAny>>,
    replacement_meta_map: Option<Bound<'_, PyAny>>,
    #[pyo3(from_py_with = crate::py_str::one_current_game_version)] current_game_version: String,
) -> PyResult<Py<PyAny>> {
    build_workshop_detail_lookup_inner(
        package_id,
        meta_candidates,
        replacement_candidates,
        replacement_meta_map,
        current_game_version,
    )
    .map_err(crate::error)
    .and_then(|v| crate::pyconv::ToPy::into_py(v, py))
}

#[cfg(feature = "python-module")]
#[pymodule]
#[pyo3(name = "_native")]
fn native_module(m: &Bound<'_, PyModule>) -> PyResult<()> {
    let _ = crate::NATIVE.set(m.py(), m.clone().unbind());
    m.add_function(wrap_pyfunction!(crate::unpickled_error, m)?)?;
    m.add_function(wrap_pyfunction!(crate::normalize_cached_workshop_id_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::extract_workshop_id_from_url_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::build_install_source_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::dedupe_install_sources_py, m)?)?;
    m.add_function(wrap_pyfunction!(crate::install_source_sort_key_py, m)?)?;
    m.add_function(wrap_pyfunction!(
        crate::select_best_workshop_detail_for_package_py,
        m
    )?)?;
    m.add_function(wrap_pyfunction!(crate::build_workshop_detail_lookup_py, m)?)?;
    Ok(())
}
