// SPDX-License-Identifier: GPL-3.0-or-later
// Additional terms under GPL section 7: see ADDITIONAL-TERMS.md
// Copyright (c) 2026 Rayek

//! How the panel and the log show values that come from the panel or from conf.toml. The forms are the ones
//! DeckyLS 1.x wrote: a string as it is, other values as `None`, `True`, `[1, 'x']` or `{'a': 1}`.

/// The text the panel shows for a value from a call: a string as it is, anything else as a value.
pub fn json_text(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::String(s) => s.clone(),
        other => json_repr(other),
    }
}

fn json_repr(value: &serde_json::Value) -> String {
    match value {
        serde_json::Value::Null => "None".into(),
        serde_json::Value::Bool(true) => "True".into(),
        serde_json::Value::Bool(false) => "False".into(),
        serde_json::Value::Number(n) if n.is_f64() => float_text(n.as_f64().unwrap_or_default()),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::String(s) => quoted(s),
        serde_json::Value::Array(items) => format!(
            "[{}]",
            items.iter().map(json_repr).collect::<Vec<_>>().join(", ")
        ),
        serde_json::Value::Object(map) => format!(
            "{{{}}}",
            map.iter()
                .map(|(k, v)| format!("{}: {}", quoted(k), json_repr(v)))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `str(value)` of a value read from conf.toml.
pub fn toml_text(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => s.clone(),
        other => toml_repr(other),
    }
}

/// How a value read from conf.toml shows inside a message, a list or a table.
pub fn toml_repr(value: &toml::Value) -> String {
    match value {
        toml::Value::String(s) => quoted(s),
        toml::Value::Integer(i) => i.to_string(),
        toml::Value::Float(f) => match f {
            f if f.is_nan() => "nan".into(),
            f if f.is_infinite() => if *f > 0.0 { "inf" } else { "-inf" }.into(),
            f => float_text(*f),
        },
        toml::Value::Boolean(true) => "True".into(),
        toml::Value::Boolean(false) => "False".into(),
        // shortcut: a date or time as text, not its repr inside a list; only a hand-written profile name has one
        toml::Value::Datetime(d) => d.to_string().replacen('T', " ", 1),
        toml::Value::Array(items) => {
            let items: Vec<String> = items.iter().map(toml_repr).collect();
            format!("[{}]", items.join(", "))
        }
        toml::Value::Table(map) => {
            let items: Vec<String> = map
                .iter()
                .map(|(k, v)| format!("{}: {}", quoted(k), toml_repr(v)))
                .collect();
            format!("{{{}}}", items.join(", "))
        }
    }
}

/// Whether a value read from conf.toml counts as set (`bool(value)` of 1.x).
pub fn toml_truthy(value: &toml::Value) -> bool {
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

/// A float as the plugin writes it: the shortest digits that read back the same, plain notation between
/// 1e-4 and 1e16.
pub fn float_text(f: f64) -> String {
    if f.is_nan() {
        return "NaN".into();
    }
    if f.is_infinite() {
        return if f > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    let sci = format!("{f:e}");
    let (mantissa, exp) = sci.split_once('e').expect("{:e} has an exponent");
    let exp: i32 = exp.parse().expect("an integer exponent");
    let (sign, mantissa) = match mantissa.strip_prefix('-') {
        Some(m) => ("-", m),
        None => ("", mantissa),
    };
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    if !(-4..16).contains(&exp) {
        let (first, rest) = digits.split_at(1);
        let dot = if rest.is_empty() {
            String::new()
        } else {
            format!(".{rest}")
        };
        let esign = if exp < 0 { '-' } else { '+' };
        return format!("{sign}{first}{dot}e{esign}{:02}", exp.abs());
    }
    if exp < 0 {
        return format!("{sign}0.{}{digits}", "0".repeat((-exp - 1) as usize));
    }
    let point = exp as usize + 1;
    if digits.len() <= point {
        return format!("{sign}{digits}{}.0", "0".repeat(point - digits.len()));
    }
    format!("{sign}{}.{}", &digits[..point], &digits[point..])
}

/// A string inside a list, an object or a message: single quotes, or double ones when it holds a single quote
/// and no double one.
fn quoted(text: &str) -> String {
    let quote = if text.contains('\'') && !text.contains('"') {
        '"'
    } else {
        '\''
    };
    let mut out = String::from(quote);
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c == quote => {
                out.push('\\');
                out.push(c);
            }
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                out.push_str(&format!("\\x{:02x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push(quote);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conf_values_are_written_as_before() {
        let t: toml::Table = toml::from_str("a = [1, 'x', 2.5]\nb = true").unwrap();
        assert_eq!(toml_text(&t["a"]), "[1, 'x', 2.5]");
        assert_eq!(toml_text(&t["b"]), "True");
        assert_eq!(
            json_text(&serde_json::json!(["odd", {"x": 1.5}])),
            "['odd', {'x': 1.5}]"
        );
        assert_eq!(json_text(&serde_json::Value::Null), "None");
    }

    /// A hand-written `allow_fp16` or profile name of any type.
    #[test]
    fn what_counts_as_set_in_conf_toml() {
        let t: toml::Table = toml::from_str(
            "no = ['', 0, 0.0, false, [], {}]\nyes = ['x', -1, 0.5, true, [0], {a = 0}]",
        )
        .unwrap();
        assert!(t["no"].as_array().unwrap().iter().all(|v| !toml_truthy(v)));
        assert!(t["yes"].as_array().unwrap().iter().all(toml_truthy));
    }
}
