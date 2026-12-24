//! Reads the hub's and the engine's answers without trusting their shape: what
//! is missing, or of another kind, is blank.

use serde_json::{Map, Value};

pub type Object = Map<String, Value>;

pub fn text(v: &Value, key: &str) -> String {
    v.get(key).map(as_text).unwrap_or_default()
}

/// A text as it is, a number as it is written, anything else blank.
pub fn as_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

pub fn num_opt(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(Value::as_f64).filter(|n| n.is_finite())
}

pub fn num(v: &Value, key: &str) -> f64 {
    num_opt(v, key).unwrap_or(0.0)
}

pub fn int(v: &Value, key: &str) -> i64 {
    let Some(x) = v.get(key) else { return 0 };
    x.as_i64()
        .or_else(|| {
            x.as_f64()
                .filter(|n| n.is_finite() && n.abs() < 9e18)
                .map(|n| n as i64)
        })
        .unwrap_or(0)
}

pub fn flag(v: &Value, key: &str) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(false)
}

pub fn flag_or(v: &Value, key: &str, missing: bool) -> bool {
    v.get(key).and_then(Value::as_bool).unwrap_or(missing)
}

/// The objects of a list; anything else in it is skipped.
pub fn list<'a>(v: &'a Value, key: &str) -> Vec<&'a Value> {
    v.get(key).map(rows).unwrap_or_default()
}

pub fn rows(v: &Value) -> Vec<&Value> {
    v.as_array()
        .map(|a| a.iter().filter(|x| x.is_object()).collect())
        .unwrap_or_default()
}

/// A list of plain numbers. `list` reads objects only.
pub fn numbers(v: &Value, key: &str) -> Vec<f64> {
    v.get(key)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .collect()
}

pub fn words(v: &Value, key: &str) -> Vec<String> {
    v.get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().map(as_text).filter(|s| !s.is_empty()).collect())
        .unwrap_or_default()
}

/// The value at a dotted path such as "default_rules.breakeven.enabled".
pub fn at<'a>(v: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(v, |at, key| at.get(key))
}

/// Puts a value at a dotted path, making the objects on the way.
pub fn put(root: &mut Value, path: &str, value: Value) {
    let mut at = root;
    let keys: Vec<&str> = path.split('.').collect();
    for key in &keys[..keys.len() - 1] {
        if !at.is_object() {
            *at = Value::Object(Object::new());
        }
        at = at
            .as_object_mut()
            .expect("made an object above")
            .entry(key.to_string())
            .or_insert_with(|| Value::Object(Object::new()));
    }
    if !at.is_object() {
        *at = Value::Object(Object::new());
    }
    at.as_object_mut()
        .expect("made an object above")
        .insert(keys[keys.len() - 1].to_string(), value);
}

/// A piece of a web address, written so nothing in it can change the address.
pub fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// The first letter made a capital: the engine and the hub start in lower case.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(first) => first.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_is_missing_or_of_another_kind_is_blank() {
        let v = json!({"a": "x", "n": 5, "f": 1.5, "l": [1, {"k": 1}], "b": true});
        assert_eq!(text(&v, "a"), "x");
        assert_eq!(text(&v, "zz"), "");
        assert_eq!(text(&v, "l"), "");
        assert_eq!(num(&v, "f"), 1.5);
        assert_eq!(num(&v, "a"), 0.0);
        assert_eq!(int(&v, "n"), 5);
        assert_eq!(list(&v, "l").len(), 1);
        assert_eq!(numbers(&v, "l"), [1.0]);
        assert!(numbers(&v, "a").is_empty() && numbers(&v, "zz").is_empty());
        assert!(flag(&v, "b") && !flag(&v, "a"));
        assert_eq!(text(&Value::Null, "a"), "");
    }

    #[test]
    fn a_path_is_made_on_the_way() {
        let mut v = json!({"a": 1});
        put(&mut v, "x.y.z", json!(2));
        assert_eq!(at(&v, "x.y.z"), Some(&json!(2)));
        assert_eq!(at(&v, "a"), Some(&json!(1)));
        assert_eq!(at(&v, "a.b"), None);
    }

    #[test]
    fn an_address_piece_cannot_leave_its_place() {
        assert_eq!(seg("a/b?c=d e+"), "a%2Fb%3Fc%3Dd%20e%2B");
    }
}
