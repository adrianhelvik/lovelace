//! JSON Patch (RFC 6902) over a `serde_json::Value`, with JSON Pointer
//! paths (RFC 6901).
//!
//! The six operations are `add`, `remove`, `replace`, `move`, `copy` and
//! `test`. A patch applies as a whole or not at all: [`apply`] works on a
//! copy and returns it only when every operation succeeds.

use serde_json::Value;

/// One operation that failed, with its position in the patch (from 1) and a
/// sentence that says what was wrong.
#[derive(Debug, Clone, PartialEq)]
pub struct PatchError {
    pub index: usize,
    pub message: String,
}

impl std::fmt::Display for PatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Change {}: {}", self.index, self.message)
    }
}

/// `doc` with every operation of `patch` applied, in order.
pub fn apply(doc: &Value, patch: &[Value]) -> Result<Value, PatchError> {
    let mut out = doc.clone();
    for (i, op) in patch.iter().enumerate() {
        apply_one(&mut out, op).map_err(|message| PatchError { index: i + 1, message })?;
    }
    Ok(out)
}

/// `doc` with the first `count` operations of `patch` applied. Used to find
/// the change after which a song stops being valid.
pub fn apply_prefix(doc: &Value, patch: &[Value], count: usize) -> Result<Value, PatchError> {
    apply(doc, &patch[..count.min(patch.len())])
}

fn apply_one(doc: &mut Value, op: &Value) -> Result<(), String> {
    let name = op.get("op").and_then(Value::as_str).ok_or("it has no \"op\". Use add, remove, replace, move, copy or test.")?;
    let path = op.get("path").and_then(Value::as_str).ok_or("it has no \"path\". A path is a JSON Pointer such as \"/tracks/0/volume\".")?;
    let value = || op.get("value").cloned().ok_or_else(|| format!("\"{name}\" needs a \"value\"."));
    let from = || op.get("from").and_then(Value::as_str).ok_or_else(|| format!("\"{name}\" needs a \"from\" path."));
    match name {
        "add" => add(doc, path, value()?),
        "remove" => remove(doc, path).map(|_| ()),
        "replace" => {
            let v = value()?;
            let target = pointer_mut(doc, path)?;
            *target = v;
            Ok(())
        }
        "move" => {
            let from = from()?;
            if path != from && path.starts_with(&format!("{from}/")) {
                return Err(format!("cannot move {from} into its own child {path}."));
            }
            let v = remove(doc, from)?;
            add(doc, path, v)
        }
        "copy" => {
            let v = pointer(doc, from()?)?.clone();
            add(doc, path, v)
        }
        "test" => {
            let expected = value()?;
            let actual = pointer(doc, path)?;
            if *actual == expected {
                Ok(())
            } else {
                Err(format!("the test failed: {path} is {actual}, not {expected}."))
            }
        }
        other => Err(format!("there is no operation \"{other}\". Use add, remove, replace, move, copy or test.")),
    }
}

/// The reference tokens of a JSON Pointer, unescaped.
fn tokens(path: &str) -> Result<Vec<String>, String> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let Some(rest) = path.strip_prefix('/') else {
        return Err(format!("the path \"{path}\" must start with \"/\"."));
    };
    Ok(rest.split('/').map(|t| t.replace("~1", "/").replace("~0", "~")).collect())
}

fn index(token: &str, len: usize, path: &str, allow_end: bool) -> Result<usize, String> {
    let bad = || format!("{path}: \"{token}\" is not an index into a list of {len}.");
    if token.is_empty() || (token.len() > 1 && token.starts_with('0')) || !token.bytes().all(|b| b.is_ascii_digit()) {
        return Err(bad());
    }
    let i: usize = token.parse().map_err(|_| bad())?;
    if i < len || (allow_end && i == len) {
        Ok(i)
    } else {
        Err(bad())
    }
}

fn child<'a>(value: &'a Value, token: &str, path: &str) -> Result<&'a Value, String> {
    match value {
        Value::Object(map) => map.get(token).ok_or_else(|| missing(path, token)),
        Value::Array(list) => Ok(&list[index(token, list.len(), path, false)?]),
        _ => Err(format!("{path}: \"{token}\" is inside a {}, which has no parts.", kind(value))),
    }
}

fn child_mut<'a>(value: &'a mut Value, token: &str, path: &str) -> Result<&'a mut Value, String> {
    let k = kind(value);
    match value {
        Value::Object(map) => map.get_mut(token).ok_or_else(|| missing(path, token)),
        Value::Array(list) => {
            let i = index(token, list.len(), path, false)?;
            Ok(&mut list[i])
        }
        _ => Err(format!("{path}: \"{token}\" is inside a {k}, which has no parts.")),
    }
}

fn missing(path: &str, token: &str) -> String {
    format!("{path}: there is no \"{token}\". get_song shows the field names.")
}

fn kind(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(_) => "number",
        Value::String(_) => "text",
        Value::Array(_) => "list",
        Value::Object(_) => "object",
    }
}

fn pointer<'a>(doc: &'a Value, path: &str) -> Result<&'a Value, String> {
    tokens(path)?.iter().try_fold(doc, |v, t| child(v, t, path))
}

fn pointer_mut<'a>(doc: &'a mut Value, path: &str) -> Result<&'a mut Value, String> {
    let mut v = doc;
    for t in tokens(path)? {
        v = child_mut(v, &t, path)?;
    }
    Ok(v)
}

/// The parent of `path` and the last token.
fn parent_mut<'a>(doc: &'a mut Value, path: &str) -> Result<(&'a mut Value, String), String> {
    let mut all = tokens(path)?;
    let last = all.pop().ok_or("the path \"\" is the whole song. Use a path inside it.")?;
    let mut v = doc;
    for t in &all {
        v = child_mut(v, t, path)?;
    }
    Ok((v, last))
}

fn add(doc: &mut Value, path: &str, value: Value) -> Result<(), String> {
    let (parent, last) = parent_mut(doc, path)?;
    let k = kind(parent);
    match parent {
        Value::Object(map) => {
            map.insert(last, value);
            Ok(())
        }
        Value::Array(list) => {
            let i = if last == "-" { list.len() } else { index(&last, list.len(), path, true)? };
            list.insert(i, value);
            Ok(())
        }
        _ => Err(format!("{path}: cannot add to a {k}.")),
    }
}

fn remove(doc: &mut Value, path: &str) -> Result<Value, String> {
    let (parent, last) = parent_mut(doc, path)?;
    let k = kind(parent);
    match parent {
        Value::Object(map) => map.remove(&last).ok_or_else(|| missing(path, &last)),
        Value::Array(list) => {
            let i = index(&last, list.len(), path, false)?;
            Ok(list.remove(i))
        }
        _ => Err(format!("{path}: cannot remove from a {k}.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(doc: Value, patch: Value) -> Result<Value, PatchError> {
        apply(&doc, patch.as_array().unwrap())
    }

    #[test]
    fn each_operation_does_what_rfc_6902_says() {
        let doc = json!({"a": [1, 2], "b": {"c": 3}, "x/y": 4, "t~": 5});
        let out = run(
            doc,
            json!([
                {"op": "add", "path": "/a/1", "value": 9},
                {"op": "add", "path": "/a/-", "value": 10},
                {"op": "replace", "path": "/b/c", "value": 30},
                {"op": "remove", "path": "/a/0"},
                {"op": "copy", "from": "/b/c", "path": "/d"},
                {"op": "move", "from": "/x~1y", "path": "/e"},
                {"op": "test", "path": "/t~0", "value": 5}
            ]),
        )
        .unwrap();
        assert_eq!(out, json!({"a": [9, 2, 10], "b": {"c": 30}, "d": 30, "e": 4, "t~": 5}));
    }

    #[test]
    fn a_failed_operation_reports_its_number_and_leaves_the_document_unchanged() {
        let doc = json!({"a": 1});
        let err = run(doc.clone(), json!([{"op": "replace", "path": "/a", "value": 2}, {"op": "replace", "path": "/b", "value": 3}])).unwrap_err();
        assert_eq!(err.index, 2);
        assert!(err.message.contains("no \"b\""), "{}", err.message);
        assert_eq!(doc, json!({"a": 1}));
    }

    #[test]
    fn a_failed_test_stops_the_patch() {
        let err = run(json!({"a": 1}), json!([{"op": "test", "path": "/a", "value": 2}])).unwrap_err();
        assert!(err.message.contains("test failed"));
    }

    #[test]
    fn list_indexes_must_be_in_range_and_without_leading_zeros() {
        assert!(run(json!({"a": [1]}), json!([{"op": "replace", "path": "/a/1", "value": 0}])).is_err());
        assert!(run(json!({"a": [1, 2]}), json!([{"op": "replace", "path": "/a/01", "value": 0}])).is_err());
        assert!(run(json!({"a": [1]}), json!([{"op": "add", "path": "/a/1", "value": 0}])).is_ok());
    }

    #[test]
    fn a_value_cannot_move_into_itself() {
        assert!(run(json!({"a": {"b": 1}}), json!([{"op": "move", "from": "/a", "path": "/a/c"}])).is_err());
    }
}
