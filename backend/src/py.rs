// SPDX-License-Identifier: BSD-3-Clause
// Copyright (c) 2026 Rayek

//! What Python 1.x did with text and values, where the panel or a file shows the result: `str()`, `strip()`,
//! `splitlines()`, text-mode reading.

use dk::json::{float_repr, py_repr};
use serde_json::Value;

/// `str(value)` of a value the panel sent.
pub fn str_of(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => repr(other),
    }
}

/// `repr(value)` of a JSON value as Python holds it.
fn repr(value: &Value) -> String {
    match value {
        Value::Null => "None".into(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Number(n) => match n.as_f64() {
            Some(f) if n.is_f64() => float_repr(f),
            _ => n.to_string(),
        },
        Value::String(s) => py_repr(s),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(repr).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(map) => {
            let items: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", py_repr(k), repr(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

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

/// `str.isspace()` of one character.
fn space(c: char) -> bool {
    c.is_whitespace() || ('\x1c'..='\x1f').contains(&c)
}

/// `text.strip()`.
pub fn strip(text: &str) -> &str {
    text.trim_matches(space)
}

/// `text[:n]`: the first n characters.
pub fn head(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// `text.splitlines()`.
pub fn splitlines(text: &str) -> Vec<&str> {
    let mut lines = vec![];
    let mut start = 0;
    let mut chars = text.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        let breaks = matches!(
            c,
            '\n' | '\r'
                | '\x0b'
                | '\x0c'
                | '\x1c'
                | '\x1d'
                | '\x1e'
                | '\u{85}'
                | '\u{2028}'
                | '\u{2029}'
        );
        if !breaks {
            continue;
        }
        lines.push(&text[start..i]);
        start = i + c.len_utf8();
        if c == '\r' && chars.peek().is_some_and(|(_, n)| *n == '\n') {
            chars.next();
            start += 1;
        }
    }
    if start < text.len() {
        lines.push(&text[start..]);
    }
    lines
}

/// What `open(path, encoding="utf-8", errors="replace").read()` gives for these bytes: undecodable bytes replaced and
/// every `\r\n` or lone `\r` read as `\n`.
pub fn text_mode(data: &[u8]) -> String {
    String::from_utf8_lossy(data)
        .replace("\r\n", "\n")
        .replace('\r', "\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn str_reads_like_pythons() {
        assert_eq!(str_of(&json!("Hades")), "Hades");
        assert_eq!(str_of(&json!(null)), "None");
        assert_eq!(str_of(&json!(true)), "True");
        assert_eq!(str_of(&json!(1e16)), "1e+16");
        assert_eq!(
            str_of(&json!(["a", 1, {"b": false}])),
            "['a', 1, {'b': False}]"
        );
        let t: toml::Table = toml::from_str("a = [1, 'x', 2.5]\nb = true").unwrap();
        assert_eq!(toml_str(&t["a"]), "[1, 'x', 2.5]");
        assert_eq!(toml_str(&t["b"]), "True");
    }

    #[test]
    fn lines_and_spaces_as_in_python() {
        assert_eq!(
            splitlines("a\r\nb\rc\n\nd\x1ce"),
            ["a", "b", "c", "", "d", "e"]
        );
        assert_eq!(splitlines("a\n"), ["a"]);
        assert!(splitlines("").is_empty());
        assert_eq!(strip("\x1f \t x y\u{3000}\n"), "x y");
        assert_eq!(head("zażółć", 3), "zaż");
        assert_eq!(text_mode(b"a\r\nb\rc\xff"), "a\nb\nc\u{fffd}");
    }
}
