//! A single declarative projection language shared by the canvas, assistant,
//! portable projects and read-only query endpoints. No code-bearing fields.
use crate::error::{CoreError, CoreResult};
use serde_json::{json, Value};
use std::collections::HashSet;

fn invalid(msg: impl Into<String>) -> CoreError {
    CoreError::Validation(msg.into())
}
pub const MAX_INPUT: usize = 2 * 1024 * 1024;
pub const PRIMITIVES: [&str; 7] = [
    "text",
    "table",
    "chart",
    "group",
    "filter",
    "highlight",
    "action",
];

/// Strict UTF-8 CSV. Non-delimited values, including whitespace and leading zeroes, stay strings.
pub fn csv_rows(bytes: &[u8]) -> CoreResult<Vec<Value>> {
    if bytes.len() > MAX_INPUT {
        return Err(invalid("CSV exceeds the 2 MiB interactive limit"));
    }
    let mut it = std::str::from_utf8(bytes)
        .map_err(|_| invalid("Expected UTF-8 CSV"))?
        .trim_start_matches('\u{feff}')
        .chars()
        .peekable();
    let mut rows = vec![];
    let mut header: Vec<String> = vec![];
    while it.peek().is_some() {
        let mut fields = vec![];
        loop {
            let position = || {
                invalid(format!(
                    "Invalid CSV at record {}, column {}",
                    if header.is_empty() { 1 } else { rows.len() + 2 },
                    fields.len() + 1
                ))
            };
            let mut val = String::new();
            if it.peek() == Some(&'"') {
                it.next();
                loop {
                    match it.next() {
                        Some('"') if it.peek() == Some(&'"') => {
                            it.next();
                            val.push('"');
                        }
                        Some('"') => break,
                        Some(ch) => val.push(ch),
                        None => return Err(position()),
                    }
                }
            } else {
                while let Some(&ch) = it.peek() {
                    if matches!(ch, ',' | '\r' | '\n') {
                        break;
                    }
                    if ch == '"' {
                        return Err(position());
                    }
                    val.push(ch);
                    it.next();
                }
            }
            if val.len() > 65536 || fields.len() >= 256 {
                return Err(position());
            }
            let end = match it.next() {
                Some(',') => false,
                Some('\r') if it.next() == Some('\n') => true,
                Some('\n') | None => true,
                _ => return Err(position()),
            };
            fields.push(val);
            if end {
                break;
            }
        }
        if header.is_empty() {
            let mut keys = HashSet::new();
            if fields
                .iter()
                .any(|s| s.trim().is_empty() || s.len() > 256 || !keys.insert(s))
            {
                return Err(invalid("CSV needs unique non-empty column names"));
            }
            header = fields;
        } else {
            if fields.len() != header.len() {
                return Err(invalid(format!(
                    "Expected {} columns at CSV record {}, got {}",
                    header.len(),
                    rows.len() + 2,
                    fields.len()
                )));
            }
            if rows.len() >= 10000 || (rows.len() + 1) * header.len() > 100_000 {
                return Err(invalid("CSV exceeds projection limit"));
            }
            rows.push(Value::Object(
                header
                    .iter()
                    .cloned()
                    .zip(fields.into_iter().map(Value::String))
                    .collect(),
            ));
        }
    }
    if header.is_empty() {
        return Err(invalid("Missing CSV header"));
    }
    Ok(rows)
}
fn items(v: &Value, depth: usize, n: &mut usize) -> CoreResult<()> {
    let list = v
        .as_array()
        .ok_or_else(|| invalid("Expected a list of view items"))?;
    *n += list.len();
    if list.is_empty() || depth > 4 || *n > 48 {
        return Err(invalid("View needs 1–48 items and at most four levels"));
    }
    for i in list {
        let kind = i["kind"].as_str().unwrap_or("");
        if !PRIMITIVES.contains(&kind) {
            return Err(invalid(format!("Unknown view primitive '{kind}'")));
        }
        keys(
            i,
            &[
                "source",
                "key",
                "row_key",
                "select",
                "select_field",
                "dates",
                "filter",
                "highlight",
                "group_by",
                "measure",
                "operation",
                "target",
                "freeze",
                "time",
                "kind",
                "label",
                "field",
                "value",
                "action",
                "box",
                "days",
                "items",
                "layout",
                "format",
                "columns",
                "unit",
                "color",
                "aggregate",
                "width",
                "x",
                "y",
                "height",
            ],
        )?;
        if kind == "group" {
            items(&i["items"], depth + 1, n)?;
        } else if i.get("items").is_some() {
            return Err(invalid("Only groups may contain nested items"));
        }
        if kind == "action"
            && !(i["operation"] == "open_review" && i["target"].is_string())
            && (!matches!(i["action"].as_str(), Some("review" | "submit" | "run"))
                || i["box"].as_str().is_none())
        {
            return Err(invalid(
                "Action requires a supported operation and target box",
            ));
        }
        if kind == "highlight" && i["days"].as_i64().is_none_or(|d| !(0..=3650).contains(&d)) {
            return Err(invalid("Highlight needs days in 0–3650"));
        }
        if matches!(kind, "chart" | "filter" | "highlight")
            && !i["field"].is_string()
            && !i["group_by"].is_string()
        {
            return Err(invalid("Missing field name"));
        }
        if let Some(c) = i.get("columns") {
            if c.as_array()
                .is_none_or(|a| a.len() > 100 || a.iter().any(|v| !v.is_string()))
            {
                return Err(invalid("Invalid columns"));
            }
        }
    }
    Ok(())
}
fn keys(v: &Value, allowed: &[&str]) -> CoreResult<()> {
    for (k, val) in v
        .as_object()
        .ok_or_else(|| invalid("Expected a view object"))?
    {
        if !allowed.contains(&k.as_str()) {
            return Err(invalid(format!("Unknown view property '{k}'")));
        }
        match k.as_str() {
            "items" | "columns" => {}
            "dates"
                if val
                    .as_array()
                    .is_some_and(|a| a.len() <= 32 && a.iter().all(Value::is_string)) => {}
            "filter" | "highlight" => {
                crate::predicate::Predicate::compile(
                    val.as_str()
                        .ok_or_else(|| invalid("Expected a filter expression"))?,
                )?;
            }
            "x" | "y" | "height" | "width" | "days" => {
                if !val.as_f64().is_some_and(|v| v.abs() <= 10_000_000.0) {
                    return Err(invalid(format!("Invalid coordinate {k}")));
                }
            }
            "pinned" => {
                if !val.is_boolean() {
                    return Err(invalid("pinned must be a boolean"));
                }
            }
            "layout" => {
                if !matches!(val.as_str(), Some("grid" | "stack" | "spatial")) {
                    return Err(invalid("Unknown layout"));
                }
            }
            _ if val.as_str().is_some_and(|s| s.len() <= 1024) => {}
            _ => return Err(invalid(format!("Invalid value of '{k}'"))),
        }
    }
    Ok(())
}
pub fn validate(d: &Value) -> CoreResult<()> {
    keys(
        d,
        &[
            "box",
            "edge",
            "file",
            "row_key",
            "default_role",
            "source",
            "time",
            "zone",
            "evaluator",
            "title",
            "key",
            "items",
            "layout",
            "x",
            "y",
            "width",
            "height",
            "pinned",
            "freeze",
            "row_id",
            "path",
        ],
    )?;
    if !d["source"].is_string()
        && !d["items"].as_array().is_some_and(|a| {
            a.iter()
                .all(|i| i["source"].is_string() || i["kind"] == "action")
        })
        && d["box"].as_str().unwrap_or("").is_empty()
        && d["edge"].as_str().unwrap_or("").is_empty()
    {
        return Err(invalid("A view needs a source box or wire"));
    }
    if let Some(role) = d.get("default_role") {
        if !matches!(role.as_str(), Some("viewer" | "admin" | "operator")) {
            return Err(invalid("Unsupported role"));
        }
    }
    items(&d["items"], 1, &mut 0)?;
    let mut links = std::collections::HashMap::new();
    let mut refs = vec![];
    for i in d["items"].as_array().unwrap() {
        let mut r = vec![];
        for k in ["filter", "highlight"] {
            if let Some(t) = i[k].as_str() {
                r.extend(crate::predicate::Predicate::compile(t)?.refs)
            }
        }
        refs.extend(r.clone());
        if let Some(k) = i["select"].as_str() {
            if !matches!(i["kind"].as_str(), Some("table" | "chart" | "filter"))
                || k.is_empty()
                || links.insert(k.to_string(), r).is_some()
            {
                return Err(invalid("Choose a unique selection for each table or chart"));
            }
        }
    }
    if refs.iter().any(|k| !links.contains_key(k)) {
        return Err(invalid("Unknown view selection"));
    }
    while !links.is_empty() {
        let old = links.len();
        let keys = links.keys().cloned().collect::<HashSet<_>>();
        links.retain(|_, r| r.iter().any(|k| keys.contains(k)));
        if links.len() == old {
            return Err(invalid("View selections form a cycle"));
        }
    }
    Ok(())
}
pub fn expiring(value: &Value, at_ms: i64, days: i64) -> bool {
    use chrono::{DateTime, NaiveDate};
    let due = if let Some(ms) = value.as_i64() {
        ms
    } else if let Some(s) = value.as_str() {
        if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
            dt.timestamp_millis()
        } else if let Ok(date) = NaiveDate::parse_from_str(s, "%Y-%m-%d") {
            date.and_hms_opt(23, 59, 59)
                .unwrap()
                .and_utc()
                .timestamp_millis()
        } else {
            return false;
        }
    } else {
        return false;
    };
    (at_ms..=at_ms.saturating_add(days.saturating_mul(86_400_000))).contains(&due)
}
pub fn values(bytes: &[u8], name: &str, media: &str) -> CoreResult<Vec<Value>> {
    if bytes.len() > MAX_INPUT {
        return Err(invalid("File exceeds the interactive limit"));
    }
    if name.to_ascii_lowercase().ends_with(".csv") || media.starts_with("text/csv") {
        return csv_rows(bytes);
    }
    let data: Value = if name.ends_with(".jsonl") {
        Value::Array(
            std::str::from_utf8(bytes)
                .map_err(|_| invalid("Expected UTF-8 JSONL"))?
                .lines()
                .take(10001)
                .map(serde_json::from_str)
                .collect::<Result<Vec<_>, _>>()
                .map_err(|_| invalid("Invalid JSONL"))?,
        )
    } else if media.starts_with("text/") && !name.ends_with(".json") {
        json!({"text":std::str::from_utf8(bytes).map_err(|_|invalid("Expected UTF-8 text"))?})
    } else {
        serde_json::from_slice(bytes).map_err(|_| invalid("Expected JSON, CSV or text"))?
    };
    let rows = match data {
        Value::Array(rows) => rows,
        Value::Object(mut o) if o.get("rows").is_some_and(Value::is_array) => {
            o.remove("rows").unwrap().as_array().unwrap().clone()
        }
        v => vec![v],
    };
    if rows.len() > 10000 {
        return Err(invalid("Too many rows"));
    }
    Ok(rows
        .into_iter()
        .map(|r| if r.is_object() { r } else { json!({"value":r}) })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn csv_strings() {
        let rows = csv_rows(b"\xef\xbb\xbfid,note,empty\r\n01,\"a\r\n\"\"b\" ,\r\n");
        assert!(rows.is_err());
        assert_eq!(
            csv_rows(b"\xef\xbb\xbfid,note,empty\r\n01,\"a\r\n\"\"b\",\r\n").unwrap(),
            vec![json!({"id":"01","note":"a\r\n\"b","empty":""})]
        );
        for s in [
            "a,a\n1,2",
            "a,b\n1",
            "a\n\"x",
            "a\na\"b",
            "a\n\"b\"x",
            "a,\nx,y",
        ] {
            assert!(csv_rows(s.as_bytes()).is_err())
        }
    }
    #[test]
    fn tree_guard() {
        assert!(validate(&json!({"box":"x","items":[{"kind":"group","items":[{"kind":"chart","field":"state"}]}]})).is_ok());
        for i in [
            json!({"kind":"chart","field":"market","js":"1"}),
            json!({"kind":"action","box":"abc","action":"admin"}),
            json!({"kind":"script"}),
        ] {
            assert!(validate(&json!({"box":"x","items":[i]})).is_err())
        }
    }
    #[test]
    fn cursor_relative_days() {
        let date = json!("1970-01-04T00:00:00Z");
        assert!(expiring(&date, 0, 3));
        assert!(!expiring(&date, -1, 3));
        assert!(!expiring(&date, 345600000, 3));
    }
}
