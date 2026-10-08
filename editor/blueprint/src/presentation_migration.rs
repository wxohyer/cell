//! Explicit migration of old layout-bearing node records. Normal codecs never call this.
use cell_project::{ProjectCommandError, ProjectErrorCode};
use serde_json::{Map, Value};

fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}

/// Return a new image without writing or replacing the input. The caller must publish
/// it through an authorized Project transaction, retaining the original revision.
pub fn migrate_node_presentation(bytes: &[u8]) -> Result<Vec<u8>, ProjectCommandError> {
    if bytes.len() > 32 * 1024 * 1024 {
        return Err(invalid("migration input exceeds budget"));
    }
    let mut value: Value = serde_json::from_slice(bytes).map_err(|e| invalid(e.to_string()))?;
    if value.get("format_generation").and_then(Value::as_str) != Some("cell-baseline-1") {
        return Err(invalid("migration requires the known baseline-1 identity"));
    }
    if !matches!(
        value.get("schema_id").and_then(Value::as_str),
        Some(
            "cell.blueprint_program"
                | "cell.blueprint_library"
                | "cell.ui"
                | "cell.scene"
                | "cell.prefab"
        )
    ) {
        return Err(invalid("document is not an owned Blueprint host"));
    }
    if !matches!(
        value.get("schema_version").and_then(Value::as_u64),
        Some(1 | 2)
    ) {
        return Err(invalid("unsupported migration schema version"));
    }
    let mut count = 0usize;
    migrate_value(&mut value, 0, &mut count)?;
    let output = serde_json::to_vec_pretty(&value).map_err(|e| invalid(e.to_string()))?;
    if output.len() > 32 * 1024 * 1024 {
        return Err(invalid("migration output exceeds budget"));
    }
    Ok(output)
}

fn pair(value: &Value) -> bool {
    value.as_array().is_some_and(|a| {
        a.len() == 2
            && a.iter().all(|v| {
                v.as_f64()
                    .is_some_and(|v| v.is_finite() && v.abs() <= 10_000_000.)
            })
    })
}
fn migrate_value(
    value: &mut Value,
    depth: usize,
    count: &mut usize,
) -> Result<(), ProjectCommandError> {
    *count += 1;
    if depth > 64 || *count > 262_144 {
        return Err(invalid("migration traversal exceeds budget"));
    }
    match value {
        Value::Object(object) => {
            if matches!(
                object.get("schema_id").and_then(Value::as_str),
                Some(
                    "cell.blueprint_program"
                        | "cell.blueprint_library"
                        | "cell.ui"
                        | "cell.scene"
                        | "cell.prefab"
                )
            ) {
                let version = object.get("schema_version").and_then(Value::as_u64);
                if !matches!(version, Some(1 | 2)) {
                    return Err(invalid("unknown nested author schema version"));
                }
                object.insert("schema_version".into(), Value::from(2));
            }
            let graph = object.contains_key("connections")
                && object.get("nodes").is_some_and(Value::is_array);
            if graph {
                let mut layouts = Map::new();
                let nodes = object.get_mut("nodes").unwrap().as_array_mut().unwrap();
                for node in nodes {
                    let Some(node) = node.as_object_mut().filter(|n| n.contains_key("template"))
                    else {
                        continue;
                    };
                    if node.contains_key("position") != node.contains_key("size") {
                        return Err(invalid("incomplete legacy node layout"));
                    }
                    if let (Some(position), Some(size)) = (node.get("position"), node.get("size")) {
                        if !pair(position)
                            || !pair(size)
                            || size
                                .as_array()
                                .unwrap()
                                .iter()
                                .any(|v| v.as_f64().unwrap() <= 0.)
                        {
                            return Err(invalid("invalid legacy node layout"));
                        }
                        let id = node
                            .get("id")
                            .and_then(Value::as_str)
                            .ok_or_else(|| invalid("legacy node identity is missing"))?
                            .to_owned();
                        if layouts
                            .insert(id, serde_json::json!({"position":position,"size":size}))
                            .is_some()
                        {
                            return Err(invalid("duplicate legacy node identity"));
                        }
                        node.remove("position");
                        node.remove("size");
                    }
                }
                if !layouts.is_empty() {
                    if object.contains_key("presentation") {
                        return Err(invalid("mixed legacy and new presentation"));
                    }
                    object.insert(
                        "presentation".into(),
                        serde_json::json!({"nodes":layouts,"comments":{},"groups":{},"routes":{}}),
                    );
                }
            }
            for child in object.values_mut() {
                migrate_value(child, depth + 1, count)?;
            }
        }
        Value::Array(values) => {
            for child in values {
                migrate_value(child, depth + 1, count)?;
            }
        }
        _ => {}
    }
    Ok(())
}
