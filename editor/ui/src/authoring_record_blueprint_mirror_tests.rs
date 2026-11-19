//! Independent canonical JSON implementation of Blueprint member witnesses.
//! No production Definition component, persistent collection or reducer is used.
use serde_json::{Value, json};
fn exact(a: &Value, b: &Value) -> bool {
    serde_json::to_vec(a).unwrap() == serde_json::to_vec(b).unwrap()
}
fn row_key(kind: &str, graph: Option<&Value>, row: &Value) -> Value {
    let member = if kind == "wire" {
        Value::Array(vec![
            graph.unwrap().clone(),
            row["from_node"].clone(),
            row["from_pin"].clone(),
            row["to_node"].clone(),
            row["to_pin"].clone(),
        ])
    } else if let Some(graph) = graph {
        Value::Array(vec![graph.clone(), row["id"].clone()])
    } else {
        row["id"].clone()
    };
    let mut key = serde_json::Map::new();
    key.insert(kind.into(), member);
    Value::Object(key)
}
fn graph_empty(row: &Value) -> bool {
    row.get("locals")
        .is_none_or(|v| v.as_array().unwrap().is_empty())
        && row["data"]["nodes"].as_array().unwrap().is_empty()
        && row["data"]["connections"].as_array().unwrap().is_empty()
        && row["data"]["presentation"]
            .as_object()
            .unwrap()
            .values()
            .all(|v| v.as_object().unwrap().is_empty())
}
fn image(kind: &str, row: &Value) -> Value {
    if kind == "graph" {
        json!({"id":row["id"],"name":row["name"]})
    } else {
        row.clone()
    }
}
fn ordered(
    rows: &mut Vec<Value>,
    kind: &str,
    graph: Option<&Value>,
    key: &Value,
    before: Option<&Value>,
    after: Option<&Value>,
) {
    let found: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| (&row_key(kind, graph, row) == key).then_some(i))
        .collect();
    match (found.as_slice(), before) {
        ([], None) => {}
        ([index], Some(old)) => {
            assert!(exact(&image(kind, &rows[*index]), &old["value"]));
            assert_eq!(
                index
                    .checked_sub(1)
                    .map(|i| row_key(kind, graph, &rows[i]))
                    .unwrap_or(Value::Null),
                old["previous"]
            );
            assert_eq!(
                rows.get(index + 1)
                    .map(|r| row_key(kind, graph, r))
                    .unwrap_or(Value::Null),
                old["next"]
            );
            if kind == "graph" && after.is_none() {
                assert!(
                    graph_empty(&rows[*index]),
                    "graph members must retire first"
                );
            }
        }
        _ => panic!("complete ordered Blueprint before member"),
    }
    let old = found.first().map(|&i| rows.remove(i));
    if let Some(new) = after {
        assert_eq!(row_key(kind, graph, &new["value"]), *key);
        let index = if new["previous"].is_null() {
            0
        } else {
            rows.iter()
                .position(|r| row_key(kind, graph, r) == new["previous"])
                .expect("Blueprint previous must live")
                + 1
        };
        assert_eq!(
            rows.get(index)
                .map(|r| row_key(kind, graph, r))
                .unwrap_or(Value::Null),
            new["next"],
            "Blueprint anchors must be adjacent"
        );
        let row = if kind == "graph" {
            let mut row=old.unwrap_or_else(||json!({"id":new["value"]["id"],"name":new["value"]["name"],"data":{"nodes":[],"connections":[],"presentation":{"nodes":{},"comments":{},"groups":{},"group_pins":{},"routes":{}}}}));
            row["id"] = new["value"]["id"].clone();
            row["name"] = new["value"]["name"].clone();
            row
        } else {
            new["value"].clone()
        };
        rows.insert(index, row);
    }
}
fn map(
    map: &mut serde_json::Map<String, Value>,
    key: &str,
    before: Option<&Value>,
    after: Option<&Value>,
) {
    assert!(match (map.get(key), before) {
        (None, None) => true,
        (Some(a), Some(b)) => exact(a, b),
        _ => false,
    });
    if let Some(value) = after {
        map.insert(key.into(), value.clone());
    } else {
        map.remove(key);
    }
}
pub(super) fn apply(body: &mut Value, key: &Value, before: Option<&Value>, after: Option<&Value>) {
    let definition = body
        .pointer_mut("/attachment/source/definition")
        .expect("owning inline Definition");
    if key.as_str() == Some("main_event_graph") {
        map(
            definition.as_object_mut().unwrap(),
            "main_event_graph",
            before,
            after,
        );
        return;
    }
    let object = key.as_object().unwrap();
    assert_eq!(object.len(), 1);
    let (kind, id) = object.iter().next().unwrap();
    let top = match kind.as_str() {
        "graph" => Some("graphs"),
        "library_import" => Some("library_imports"),
        "variable" => Some("variables"),
        "interface" => Some("interfaces"),
        "event" => Some("events"),
        "binding" => Some("bindings"),
        "handler" => Some("handlers"),
        _ => None,
    };
    if let Some(field) = top {
        let map = definition.as_object_mut().unwrap();
        if field == "library_imports" && !map.contains_key(field) {
            assert!(before.is_none());
            map.insert(field.into(), json!([]));
        }
        let rows = map.get_mut(field).unwrap().as_array_mut().unwrap();
        ordered(rows, kind, None, key, before, after);
        if field == "library_imports" && rows.is_empty() {
            map.remove(field);
        }
        return;
    }
    let parts = id.as_array().unwrap();
    let graph_id = &parts[0];
    let graph = definition["graphs"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|g| &g["id"] == graph_id)
        .expect("current exact graph");
    match kind.as_str() {
        "local" => {
            let graph = graph.as_object_mut().unwrap();
            if !graph.contains_key("locals") {
                assert!(before.is_none());
                graph.insert("locals".into(), json!([]));
            }
            let rows = graph.get_mut("locals").unwrap().as_array_mut().unwrap();
            ordered(rows, kind, Some(graph_id), key, before, after);
            if rows.is_empty() {
                graph.remove("locals");
            }
        }
        "node" => ordered(
            graph["data"]["nodes"].as_array_mut().unwrap(),
            kind,
            Some(graph_id),
            key,
            before,
            after,
        ),
        "wire" => ordered(
            graph["data"]["connections"].as_array_mut().unwrap(),
            kind,
            Some(graph_id),
            key,
            before,
            after,
        ),
        "presentation" | "comment" | "group" | "group_pins" | "route" => {
            let field = match kind.as_str() {
                "presentation" => "nodes",
                "comment" => "comments",
                "group" => "groups",
                "group_pins" => "group_pins",
                _ => "routes",
            };
            map(
                graph["data"]["presentation"][field]
                    .as_object_mut()
                    .unwrap(),
                parts[1].as_str().unwrap(),
                before,
                after,
            );
        }
        _ => panic!("closed Blueprint record key"),
    }
}

#[test]
fn blueprint_mirror_graph_local_node_and_wire_rows_use_exact_anchors() {
    let mut body = json!({"attachment":{"source":{"definition":{"graphs":[],"variables":[],"interfaces":[],"events":[],"bindings":[],"handlers":[]}}}});
    let original = body.clone();
    let library =
        json!({"value":{"id":"library","package_source":null},"previous":null,"next":null});
    apply(
        &mut body,
        &json!({"library_import":"library"}),
        None,
        Some(&library),
    );
    apply(
        &mut body,
        &json!({"library_import":"library"}),
        Some(&library),
        None,
    );

    let graph = json!({"value":{"id":"g","name":"Graph"},"previous":null,"next":null});
    apply(&mut body, &json!({"graph":"g"}), None, Some(&graph));
    let node = json!({"value":{"id":"n","payload":-0.0},"previous":null,"next":null});
    apply(&mut body, &json!({"node":["g","n"]}), None, Some(&node));
    assert!(
        std::panic::catch_unwind(|| {
            let mut bad = body.clone();
            apply(&mut bad, &json!({"graph":"g"}), Some(&graph), None);
        })
        .is_err()
    );
    let local = json!({"value":{"id":"v","name":"local"},"previous":null,"next":null});
    apply(&mut body, &json!({"local":["g","v"]}), None, Some(&local));
    let wire = json!({"value":{"from_node":"n","from_pin":"p1","to_node":"n","to_pin":"p2"},"previous":null,"next":null});
    apply(
        &mut body,
        &json!({"wire":["g","n","p1","n","p2"]}),
        None,
        Some(&wire),
    );
    let bad_key = json!({"wire":["g","n","p1","n","wrong-pin"]});
    assert!(
        std::panic::catch_unwind(|| {
            let mut bad = body.clone();
            apply(&mut bad, &bad_key, Some(&wire), None);
        })
        .is_err()
    );
    apply(
        &mut body,
        &json!({"wire":["g","n","p1","n","p2"]}),
        Some(&wire),
        None,
    );
    apply(&mut body, &json!({"local":["g","v"]}), Some(&local), None);
    assert!(
        body.pointer("/attachment/source/definition/graphs/0/locals")
            .is_none()
    );
    apply(&mut body, &json!({"node":["g","n"]}), Some(&node), None);
    apply(&mut body, &json!({"graph":"g"}), Some(&graph), None);
    assert!(exact(&body, &original));
}
