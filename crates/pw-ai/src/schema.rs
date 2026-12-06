//! A small JSON Schema validator for the subset agents use: `type`, `properties`, `required`,
//! `additionalProperties: false`, `items`, `enum`, `anyOf`. Every agent answer and every tool input
//! is checked before use, whether or not the provider enforced the schema.

use serde_json::Value;

/// Validates `value` against `schema`. The error names the first offending path.
pub fn validate(schema: &Value, value: &Value) -> Result<(), String> {
    check(schema, value, "$")
}

fn type_matches(t: &str, v: &Value) -> bool {
    match t {
        "object" => v.is_object(),
        "array" => v.is_array(),
        "string" => v.is_string(),
        "number" => v.is_number(),
        "integer" => v.is_i64() || v.is_u64() || v.as_f64().is_some_and(|f| f.fract() == 0.0),
        "boolean" => v.is_boolean(),
        "null" => v.is_null(),
        _ => true,
    }
}

fn check(schema: &Value, v: &Value, path: &str) -> Result<(), String> {
    if let Some(any) = schema.get("anyOf").and_then(Value::as_array) {
        if any.iter().any(|s| check(s, v, path).is_ok()) {
            return Ok(());
        }
        return Err(format!("{path}: matches none of the allowed shapes"));
    }
    match schema.get("type") {
        Some(Value::String(t)) if !type_matches(t, v) => {
            return Err(format!("{path}: expected {t}"));
        }
        Some(Value::Array(ts)) if !ts.iter().filter_map(Value::as_str).any(|t| type_matches(t, v)) => {
            return Err(format!("{path}: expected one of {ts:?}"));
        }
        _ => {}
    }
    if let Some(allowed) = schema.get("enum").and_then(Value::as_array)
        && !allowed.contains(v)
    {
        return Err(format!(
            "{path}: {v} is not one of {}",
            Value::Array(allowed.clone())
        ));
    }
    if let Value::Object(obj) = v {
        let props = schema.get("properties").and_then(Value::as_object);
        if let Some(req) = schema.get("required").and_then(Value::as_array) {
            for key in req.iter().filter_map(Value::as_str) {
                if !obj.contains_key(key) {
                    return Err(format!("{path}: missing \"{key}\""));
                }
            }
        }
        for (key, val) in obj {
            match props.and_then(|p| p.get(key)) {
                Some(sub) => check(sub, val, &format!("{path}.{key}"))?,
                None if schema.get("additionalProperties") == Some(&Value::Bool(false)) => {
                    return Err(format!("{path}: unexpected \"{key}\""));
                }
                None => {}
            }
        }
    }
    if let (Value::Array(items), Some(item_schema)) = (v, schema.get("items")) {
        for (i, item) in items.iter().enumerate() {
            check(item_schema, item, &format!("{path}[{i}]"))?;
        }
    }
    Ok(())
}

/// Parses a model's final text as JSON: the whole text, or the first fenced or braced block.
pub fn parse_json(text: &str) -> Result<Value, String> {
    let t = text.trim();
    if let Ok(v) = serde_json::from_str(t) {
        return Ok(v);
    }
    if let Some(start) = t.find("```") {
        let rest = &t[start + 3..];
        let rest = rest.strip_prefix("json").unwrap_or(rest);
        if let Some(end) = rest.find("```")
            && let Ok(v) = serde_json::from_str(rest[..end].trim())
        {
            return Ok(v);
        }
    }
    if let (Some(a), Some(b)) = (t.find('{'), t.rfind('}'))
        && a < b
        && let Ok(v) = serde_json::from_str(&t[a..=b])
    {
        return Ok(v);
    }
    Err("the answer is not JSON".into())
}

/// An object schema in the strict subset: every property required, nothing else allowed.
pub fn object(properties: Value) -> Value {
    let required: Vec<Value> = properties
        .as_object()
        .map(|p| p.keys().map(|k| Value::String(k.clone())).collect())
        .unwrap_or_default();
    serde_json::json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn validates_the_subset_agents_use() {
        let s = object(json!({
            "verdicts": {"type": "array", "items": object(json!({
                "index": {"type": "integer"},
                "approve": {"type": "boolean"},
                "kind": {"type": "string", "enum": ["window", "decay"]},
                "note": {"type": ["string", "null"]}
            }))}
        }));
        let ok = json!({"verdicts": [{"index": 0, "approve": true, "kind": "decay", "note": null}]});
        assert!(validate(&s, &ok).is_ok());
        let missing = json!({"verdicts": [{"index": 0, "approve": true, "kind": "decay"}]});
        assert!(validate(&s, &missing).unwrap_err().contains("missing \"note\""));
        let extra = json!({"verdicts": [], "more": 1});
        assert!(validate(&s, &extra).unwrap_err().contains("unexpected"));
        let bad_enum = json!({"verdicts": [{"index": 0, "approve": true, "kind": "sign", "note": "x"}]});
        assert!(
            validate(&s, &bad_enum)
                .unwrap_err()
                .contains("$.verdicts[0].kind")
        );
        assert!(
            validate(
                &s,
                &json!({"verdicts": [{"index": 0.5, "approve": true, "kind": "decay", "note": null}]})
            )
            .is_err()
        );
    }

    #[test]
    fn finds_json_in_text() {
        assert_eq!(parse_json(" {\"a\": 1} ").unwrap(), json!({"a": 1}));
        assert_eq!(
            parse_json("Here:\n```json\n{\"a\": 2}\n```").unwrap(),
            json!({"a": 2})
        );
        assert_eq!(parse_json("so {\"a\": 3} done").unwrap(), json!({"a": 3}));
        assert!(parse_json("no json").is_err());
    }
}
