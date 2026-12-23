//! Admission scans run on borrowed values before decoding or cloning step
//! arguments. The semantic profile is 256 KiB regardless of the enclosing
//! Project request/effect size.
use super::*;
use serde_json::Value;
pub const MAX_REQUEST_BYTES: usize = 256 * 1024;
fn budget_error() -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        format!("behavior request exceeds its size or depth limit (max_bytes={MAX_REQUEST_BYTES})"),
    )
}
fn budget_error_bytes(got: usize) -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        format!(
            "behavior request exceeds its size or depth limit (bytes: got={got}, max={MAX_REQUEST_BYTES})"
        ),
    )
}
fn budget_error_depth(depth: usize, limit: usize) -> ProjectCommandError {
    ProjectCommandError::new(
        ProjectErrorCode::BudgetExceeded,
        format!(
            "behavior request exceeds its size or depth limit (depth: got={depth}, max={limit})"
        ),
    )
}
fn span(total: &mut usize, bytes: usize) -> Result<(), ProjectCommandError> {
    let next = total.saturating_add(bytes);
    if total.checked_add(bytes).is_none() || next > MAX_REQUEST_BYTES {
        return Err(budget_error_bytes(next));
    }
    *total = next;
    Ok(())
}
fn reference(total: &mut usize, r: &SemanticRef) -> Result<(), ProjectCommandError> {
    span(total, r.kind.as_str().len())?;
    match &r.identity {
        cell_semantics::SemanticIdentity::DocumentPath { path, .. } => {
            span(total, path.as_str().len())
        }
        cell_semantics::SemanticIdentity::Runtime { local, .. } => span(total, local.len()),
        _ => Ok(()),
    }
}
fn check_typed(
    v: &SemanticValue,
    depth: usize,
    limit: usize,
    total: &mut usize,
) -> Result<(), ProjectCommandError> {
    if depth > limit {
        return Err(budget_error_depth(depth, limit));
    }
    span(total, 1)?;
    match v {
        SemanticValue::Reference(r) => reference(total, r)?,
        SemanticValue::Text(s) => span(total, s.len())?,
        SemanticValue::List(rows) => {
            if rows.len() > MAX_REQUEST_BYTES {
                return Err(budget_error());
            }
            for r in rows {
                check_typed(r, depth + 1, limit, total)?
            }
        }
        SemanticValue::Object(m) => {
            if m.len() > MAX_REQUEST_BYTES {
                return Err(budget_error());
            }
            for (k, v) in m {
                span(total, k.as_str().len())?;
                check_typed(v, depth + 1, limit, total)?
            }
        }
        SemanticValue::Number(v) if !v.is_finite() => {
            return Err(fail("finite graph arguments required"));
        }
        _ => {}
    }
    Ok(())
}
fn wire<T: serde::Serialize>(value: &T) -> Result<u64, ProjectCommandError> {
    struct Sink(usize);
    impl std::io::Write for Sink {
        fn write(&mut self, v: &[u8]) -> std::io::Result<usize> {
            self.0 = self
                .0
                .checked_add(v.len())
                .filter(|n| *n <= MAX_REQUEST_BYTES)
                .ok_or_else(|| std::io::Error::other("behavior request byte limit"))?;
            Ok(v.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut sink = Sink(0);
    serde_json::to_writer(&mut sink, value).map_err(|_| budget_error())?;
    Ok(sink.0 as u64)
}
/// Returns the actual compact request length. Constructor shapes, alias counts
/// and nesting are checked before traversing or copying user-owned subtrees.
pub fn validate_request_extent(r: &SemanticActionRequest) -> Result<u64, ProjectCommandError> {
    let mut total = 0;
    reference(&mut total, &r.target)?;
    if r.operation.as_str() == OPERATION {
        let rows = super::sequence::action_rows(r)?;
        if let Some(a) = r.arguments.get("behavior.aliases") {
            let SemanticValue::List(a) = a else {
                return Err(fail("graph aliases must be a list"));
            };
            if a.len() > MAX_ALIASES {
                return Err(fail("graph alias count exceeds budget"));
            }
        }
        for row in rows {
            let f = object(row)?;
            if f.len() > 4
                || f.keys().any(|k| {
                    !matches!(
                        k.as_str(),
                        "behavior.operation"
                            | "behavior.target"
                            | "behavior.arguments"
                            | "behavior.alias"
                    )
                })
            {
                return Err(fail("unknown graph action field"));
            }
            if !allowed(text(f, "behavior.operation")?) {
                return Err(fail("unsupported graph action operation"));
            }
            if let Some(a) = f.get("behavior.alias") {
                let SemanticValue::Text(a) = a else {
                    return Err(fail("alias must be text"));
                };
                alias_name(a)?
            }
            for v in [f.get("behavior.target"), f.get("behavior.arguments")]
                .into_iter()
                .flatten()
            {
                // Use the same depth origin as resolve_from.
                check_typed(v, 0, 32, &mut total)?;
            }
        }
    }
    total = 0;
    for (k, v) in &r.arguments {
        span(&mut total, k.as_str().len())?;
        check_typed(v, 0, 128, &mut total)?
    }
    wire(r)
}
fn raw_visit(v: &Value, depth: usize, total: &mut usize) -> Result<(), ProjectCommandError> {
    if depth > 128 {
        return Err(budget_error());
    }
    span(total, 1)?;
    match v {
        Value::String(s) => span(total, s.len())?,
        Value::Array(a) => {
            if a.len() > MAX_REQUEST_BYTES {
                return Err(budget_error());
            }
            for v in a {
                raw_visit(v, depth + 1, total)?
            }
        }
        Value::Object(o) => {
            if o.len() > MAX_REQUEST_BYTES {
                return Err(budget_error());
            }
            for (k, v) in o {
                span(total, k.len())?;
                raw_visit(v, depth + 1, total)?
            }
        }
        _ => {}
    }
    Ok(())
}
fn payload<'a>(v: &'a Value, kind: &str) -> Option<&'a Value> {
    let m = v.as_object()?;
    (m.len() == 2 && m.get("kind")?.as_str() == Some(kind))
        .then(|| m.get("value"))
        .flatten()
}
fn raw_ref(v: &Value) -> bool {
    let Some(r) = v.as_object().filter(|m| m.len() == 2) else {
        return false;
    };
    if r.get("kind").and_then(Value::as_str).is_none() {
        return false;
    }
    let Some(id) = r.get("identity").and_then(Value::as_object) else {
        return false;
    };
    match id.get("identity").and_then(Value::as_str) {
        Some("document_path") => {
            id.len() == 3
                && id.get("document").is_some_and(Value::is_string)
                && id.get("path").is_some_and(Value::is_string)
        }
        Some("persistent") => id.len() == 2 && id.get("id").is_some_and(Value::is_string),
        Some("runtime") => {
            id.len() == 3
                && id.get("session").is_some_and(Value::is_string)
                && id.get("local").is_some_and(Value::is_string)
        }
        _ => false,
    }
}

fn raw_alias_references(v: &Value) -> Result<(), ProjectCommandError> {
    if let Some(fields) = payload(v, "object").and_then(Value::as_object) {
        if let Some(name) = fields.get("behavior.node_alias") {
            alias_name(
                payload(name, "text")
                    .and_then(Value::as_str)
                    .ok_or_else(|| fail("invalid graph alias reference"))?,
            )?;
            if fields.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "behavior.node_alias" | "behavior.pin_index" | "behavior.pin_key"
                )
            }) || (fields.contains_key("behavior.pin_key")
                && fields.contains_key("behavior.pin_index"))
                || fields
                    .get("behavior.pin_key")
                    .is_some_and(|v| payload(v, "text").and_then(Value::as_str).is_none())
                || fields.get("behavior.pin_index").is_some_and(|v| {
                    payload(v, "integer")
                        .and_then(Value::as_i64)
                        .is_none_or(|i| i < 0)
                })
            {
                return Err(fail("invalid or ambiguous graph pin reference"));
            }
        } else {
            for value in fields.values() {
                raw_alias_references(value)?
            }
        }
    } else if let Some(rows) = payload(v, "list").and_then(Value::as_array) {
        for r in rows {
            raw_alias_references(r)?
        }
    }
    Ok(())
}
fn raw_semantic(v: &Value, depth: usize, limit: usize) -> Result<(), ProjectCommandError> {
    if depth > limit {
        return Err(budget_error());
    }
    let m = v
        .as_object()
        .ok_or_else(|| fail("invalid tagged behavior value"))?;
    let value = m.get("value");
    let valid = match m.get("kind").and_then(Value::as_str) {
        Some("null") => value.is_none() && m.len() == 1,
        Some("boolean") => value.is_some_and(Value::is_boolean),
        Some("integer") => value.and_then(Value::as_i64).is_some(),
        Some("number") => value.and_then(Value::as_f64).is_some_and(f64::is_finite),
        Some("text") => value.is_some_and(Value::is_string),
        Some("object") => {
            let o = value
                .and_then(Value::as_object)
                .ok_or_else(|| fail("invalid behavior value object"))?;
            for v in o.values() {
                raw_semantic(v, depth + 1, limit)?
            }
            true
        }
        Some("list") => {
            let a = value
                .and_then(Value::as_array)
                .ok_or_else(|| fail("invalid behavior list"))?;
            for v in a {
                raw_semantic(v, depth + 1, limit)?
            }
            true
        }
        Some("reference") => value.is_some_and(raw_ref),
        _ => false,
    };
    if !valid || m.len() > 2 {
        return Err(fail("invalid tagged behavior request value"));
    }
    Ok(())
}
/// For an effect that still carries the original request as borrowed JSON.
/// No SemanticPath/String/Vec/alias table is decoded before these checks.
pub fn validate_raw_request_extent(raw: &Value) -> Result<u64, ProjectCommandError> {
    let m = raw
        .as_object()
        .filter(|m| m.len() == 6)
        .ok_or_else(|| fail("invalid original behavior request envelope"))?;
    if m.keys().any(|k| {
        !matches!(
            k.as_str(),
            "request_id" | "target" | "operation" | "arguments" | "expected_revision" | "dry_run"
        )
    }) || m.get("request_id").and_then(Value::as_str).is_none()
        || m.get("operation").and_then(Value::as_str).is_none()
        || m.get("dry_run").and_then(Value::as_bool).is_none()
        || !m
            .get("expected_revision")
            .is_some_and(|v| v.is_null() || v.is_u64())
        || m.get("target").is_none_or(|v| !raw_ref(v))
    {
        return Err(fail("invalid original behavior request fields"));
    }
    let args = m
        .get("arguments")
        .and_then(Value::as_object)
        .ok_or_else(|| fail("missing original behavior arguments"))?;
    if m.get("operation").and_then(Value::as_str) == Some(OPERATION) {
        if args.len() > 2
            || args
                .keys()
                .any(|k| !matches!(k.as_str(), "behavior.actions" | "behavior.aliases"))
        {
            return Err(fail("unexpected graph sequence arguments"));
        }
        let rows = args
            .get("behavior.actions")
            .and_then(|v| payload(v, "list"))
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty() && a.len() <= MAX_ACTIONS)
            .ok_or_else(|| fail("invalid graph sequence count"))?;
        if let Some(a) = args.get("behavior.aliases")
            && a.get("value")
                .and_then(Value::as_array)
                .is_none_or(|a| a.len() > MAX_ALIASES)
        {
            return Err(fail("invalid graph aliases count"));
        }
        for row in rows {
            let o = payload(row, "object")
                .and_then(Value::as_object)
                .filter(|o| o.len() <= 4)
                .ok_or_else(|| fail("invalid graph step"))?;
            if o.keys().any(|k| {
                !matches!(
                    k.as_str(),
                    "behavior.operation"
                        | "behavior.target"
                        | "behavior.arguments"
                        | "behavior.alias"
                )
            }) {
                return Err(fail("invalid graph step fields"));
            }
            let op = o
                .get("behavior.operation")
                .and_then(|v| payload(v, "text"))
                .and_then(Value::as_str)
                .ok_or_else(|| fail("invalid graph step operation"))?;
            if !allowed(op) {
                return Err(fail("unsupported graph action"));
            }
            if let Some(v) = o.get("behavior.alias") {
                alias_name(
                    payload(v, "text")
                        .and_then(Value::as_str)
                        .ok_or_else(|| fail("invalid graph alias name"))?,
                )?
            }
            if o.get("behavior.arguments")
                .and_then(|v| payload(v, "object"))
                .is_none_or(|v| !v.is_object())
            {
                return Err(fail("graph step requires arguments"));
            }
        }
    }
    // Check the total borrowed extent first, so even one oversized malformed
    // node cannot cause an unbounded scan in the more precise schema visitor.
    raw_visit(raw, 0, &mut 0)?;
    for v in args.values() {
        raw_semantic(v, 0, 128)?
    }
    if m.get("operation").and_then(Value::as_str) == Some(OPERATION) {
        if let Some(v) = args.get("behavior.aliases") {
            let aliases = payload(v, "list")
                .and_then(Value::as_array)
                .ok_or_else(|| fail("invalid graph initial aliases"))?;
            for a in aliases {
                let f = payload(a, "object")
                    .and_then(Value::as_object)
                    .filter(|f| f.len() == 2)
                    .ok_or_else(|| fail("invalid initial graph alias row"))?;
                alias_name(
                    f.get("behavior.alias")
                        .and_then(|v| payload(v, "text"))
                        .and_then(Value::as_str)
                        .ok_or_else(|| fail("missing initial alias name"))?,
                )?;
                if f.get("behavior.reference")
                    .and_then(|v| payload(v, "reference"))
                    .is_none_or(|v| !raw_ref(v))
                {
                    return Err(fail("invalid initial graph reference"));
                }
            }
        }
        for step in args["behavior.actions"]["value"]
            .as_array()
            .expect("checked")
        {
            let fields = &step["value"];
            for v in [
                fields.get("behavior.arguments"),
                fields.get("behavior.target"),
            ]
            .into_iter()
            .flatten()
            {
                raw_semantic(v, 0, 32)?;
                raw_alias_references(v)?
            }
        }
    }
    wire(raw)
}
