// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! What Python 1.x did with text and values, where the panel or a file shows the result: dk::py's helpers, and
//! `str()` and `bool()` of conf.toml's values.

use dk::json::{float_repr, py_repr};
pub use dk::py::{head, splitlines, str_of, strip};

/// `str(value)` of a value read from conf.toml.
pub fn toml_str(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => s.clone(),
        other => toml_repr(other),
    }
}

/// `repr(value)` of a value read from conf.toml.
pub fn toml_repr(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => py_repr(s),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => match f {
            f if f.is_nan() => "nan".into(),
            f if f.is_infinite() => if *f > 0.0 { "inf" } else { "-inf" }.into(),
            f => float_repr(*f),
        },
        toml::Value::Boolean(true) => "True".into(),
        toml::Value::Boolean(false) => "False".into(),
        // shortcut: str() of a date or time, not its repr() inside a list; only a hand-written profile name has one
        toml::Value::Datetime(d) => d.to_string().replacen('T', " ", 1),
        toml::Value::Array(items) => {
            let items: Vec<String> = items.iter().map(toml_repr).collect();
            format!("[{}]", items.join(", "))
        }
        toml::Value::Table(map) => {
            let items: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(k), toml_repr(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// `bool(value)`.
pub fn truthy(value: &toml::Value) -> bool {
    match value {
        toml::Value::String(s) => !s.is_empty(),
        toml::Value::Integer(i) => *i != 0,
        toml::Value::Float(f) => *f != 0.0,
        toml::Value::Boolean(b) => *b,
        toml::Value::Datetime(_) => true,
        toml::Value::Array(a) => !a.is_empty(),
        toml::Value::Table(t) => !t.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn str_of_conf_toml_values_reads_like_pythons() {
        let t: toml::Table = toml::from_str("a = [1, 'x', 2.5]\nb = true").unwrap();
        assert_eq!(toml_str(&t["a"]), "[1, 'x', 2.5]");
        assert_eq!(toml_str(&t["b"]), "True");
    }

    /// A hand-written `allow_fp16` or profile name of any type.
    #[test]
    fn truth_of_conf_toml_values_is_pythons() {
        let t: toml::Table = toml::from_str(
            "no = ['', 0, 0.0, false, [], {}]\nyes = ['x', -1, 0.5, true, [0], {a = 0}]",
        )
        .unwrap();
        assert!(t["no"].as_array().unwrap().iter().all(|v| !truthy(v)));
        assert!(t["yes"].as_array().unwrap().iter().all(truthy));
    }
}
