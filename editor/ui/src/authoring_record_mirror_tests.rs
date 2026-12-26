//! Independent complete-record Diff consumer for tests. It does not decode an
//! AuthoringEffect or call its patch validator/reducer.
#[path = "authoring_record_blueprint_mirror_tests.rs"]
mod blueprint;
use cell_semantics::{SemanticChange, SemanticDiff, SemanticValue};
use serde_json::Value;

fn exact(a: &Value, b: &Value) -> bool {
    serde_json::to_vec(a).unwrap() == serde_json::to_vec(b).unwrap()
}
fn record(witness: &Value) -> Option<&Value> {
    match witness["record"]["presence"].as_str().unwrap() {
        "missing" => None,
        "present" => Some(witness["record"].get("value").unwrap()),
        _ => panic!("closed record presence"),
    }
}
// The mirror walks canonical JSON arrays directly. It does not share the
// production tree/index, anchor insertion, curve list, or DTO decoder.
fn neighbors(rows: &[Value], index: usize, field: &str) -> (Value, Value) {
    (
        index
            .checked_sub(1)
            .map(|i| rows[i][field].clone())
            .unwrap_or(Value::Null),
        rows.get(index + 1)
            .map(|v| v[field].clone())
            .unwrap_or(Value::Null),
    )
}
fn insertion(rows: &[Value], previous: &Value, next: &Value, field: &str) -> usize {
    let index = if previous.is_null() {
        0
    } else {
        rows.iter()
            .position(|r| &r[field] == previous)
            .expect("previous neighbor must be live")
            + 1
    };
    assert_eq!(
        rows.get(index)
            .map(|v| v[field].clone())
            .unwrap_or(Value::Null),
        *next,
        "insertion neighbors must be adjacent"
    );
    index
}
fn child(body: &mut Value, id: &Value, before: Option<&Value>, after: Option<&Value>) {
    let rows = body["nodes"].as_array_mut().unwrap();
    let found: Vec<_> = rows
        .iter()
        .enumerate()
        .flat_map(|(parent, row)| {
            row["children"]
                .as_array()
                .unwrap()
                .iter()
                .enumerate()
                .filter_map(move |(index, link)| (&link["child"] == id).then_some((parent, index)))
        })
        .collect();
    match (found.as_slice(), before) {
        ([], None) => {}
        ([(parent, index)], Some(old)) => {
            assert_eq!(rows[*parent]["id"], old["parent"]);
            assert_eq!(old["link"]["child"], *id);
            let children = rows[*parent]["children"].as_array().unwrap();
            assert!(exact(&children[*index], &old["link"]));
            let (previous, next) = neighbors(children, *index, "child");
            assert_eq!(previous, old["previous"]);
            assert_eq!(next, old["next"]);
            rows[*parent]["children"]
                .as_array_mut()
                .unwrap()
                .remove(*index);
        }
        _ => panic!("complete old child identity and membership"),
    }
    if let Some(new) = after {
        assert_eq!(new["link"]["child"], *id);
        let parent = rows
            .iter_mut()
            .find(|row| row["id"] == new["parent"])
            .expect("new parent must be live");
        let children = parent["children"].as_array_mut().unwrap();
        let index = insertion(children, &new["previous"], &new["next"], "child");
        children.insert(index, new["link"].clone());
    }
}
fn series(body: &mut Value, id: &Value, before: Option<&Value>, after: Option<&Value>) {
    let map = body.as_object_mut().unwrap();
    if !map.contains_key("plot_curves") {
        assert!(before.is_none());
        map.insert("plot_curves".into(), Value::Array(vec![]));
    }
    let rows = map.get_mut("plot_curves").unwrap().as_array_mut().unwrap();
    let found: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| (&row["id"] == id).then_some(i))
        .collect();
    match (found.as_slice(), before) {
        ([], None) => {}
        ([index], Some(old)) => {
            assert_eq!(old["curve"]["id"], *id);
            assert!(exact(&rows[*index], &old["curve"]));
            let (previous, next) = neighbors(rows, *index, "id");
            assert_eq!(previous, old["previous"]);
            assert_eq!(next, old["next"]);
            rows.remove(*index);
        }
        _ => panic!("complete old series identity and membership"),
    }
    if let Some(new) = after {
        assert_eq!(new["curve"]["id"], *id);
        let index = insertion(rows, &new["previous"], &new["next"], "id");
        rows.insert(index, new["curve"].clone());
    }
    if rows.is_empty() {
        map.remove("plot_curves");
    }
}
fn property_binding(body: &mut Value, id: &Value, before: Option<&Value>, after: Option<&Value>) {
    let map = body.as_object_mut().unwrap();
    if !map.contains_key("property_bindings") {
        assert!(before.is_none());
        map.insert("property_bindings".into(), Value::Array(vec![]));
    }
    let rows = map
        .get_mut("property_bindings")
        .unwrap()
        .as_array_mut()
        .unwrap();
    let found: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, row)| (&row["id"] == id).then_some(i))
        .collect();
    match (found.as_slice(), before) {
        ([], None) => {}
        ([index], Some(old)) => {
            assert_eq!(old["binding"]["id"], *id);
            assert!(exact(&rows[*index], &old["binding"]));
            let (previous, next) = neighbors(rows, *index, "id");
            assert_eq!(previous, old["previous"]);
            assert_eq!(next, old["next"]);
            rows.remove(*index);
        }
        _ => panic!("complete old property binding identity and membership"),
    }
    if let Some(new) = after {
        assert_eq!(new["binding"]["id"], *id);
        let index = insertion(rows, &new["previous"], &new["next"], "id");
        rows.insert(index, new["binding"].clone());
    }
    if rows.is_empty() {
        map.remove("property_bindings");
    }
}
pub(crate) fn replay(mut body: Value, diff: &SemanticDiff) -> Value {
    for change in &diff.changes {
        let SemanticChange::PropertyChanged {
            target,
            property,
            before: Some(SemanticValue::Text(old)),
            after: Some(SemanticValue::Text(new)),
        } = change
        else {
            panic!("complete record change");
        };
        assert_eq!(property.as_str(), "ui.authoring_record");
        assert_eq!(target.kind.as_str(), "ui.authoring_record");
        let old: Value = serde_json::from_str(old).unwrap();
        let new: Value = serde_json::from_str(new).unwrap();
        assert_eq!(old["path"], new["path"]);
        let path = old["path"].as_array().unwrap();
        let expected = format!(
            "ui/authoring-records/{}",
            db::BlobId::for_bytes(&serde_json::to_vec(path).unwrap()).hex()
        );
        let cell_semantics::SemanticIdentity::DocumentPath { path: actual, .. } = &target.identity
        else {
            panic!("record identity");
        };
        assert_eq!(actual.as_str(), expected);
        let last = path.last().unwrap();
        let before = record(&old);
        let after = record(&new);
        if last["kind"] == "blueprint" {
            assert_eq!(path.len(), 4);
            for (index, key) in ["attachment", "source", "definition"]
                .into_iter()
                .enumerate()
            {
                assert_eq!(path[index]["kind"], "key");
                assert_eq!(path[index]["value"], key);
            }
            blueprint::apply(&mut body, &last["value"], before, after);
            continue;
        }
        if last["kind"] == "child" {
            assert_eq!(path.len(), 2);
            assert_eq!(path[0]["kind"], "key");
            assert_eq!(path[0]["value"], "nodes");
            child(&mut body, &last["value"], before, after);
            continue;
        }
        if last["kind"] == "series" {
            assert_eq!(path.len(), 2);
            assert_eq!(path[0]["kind"], "key");
            assert_eq!(path[0]["value"], "plot_curves");
            series(&mut body, &last["value"], before, after);
            continue;
        }
        if last["kind"] == "property_binding" {
            assert_eq!(path.len(), 2);
            assert_eq!(path[0]["kind"], "key");
            assert_eq!(path[0]["value"], "property_bindings");
            property_binding(&mut body, &last["value"], before, after);
            continue;
        }
        let mut parent = &mut body;
        for segment in &path[..path.len() - 1] {
            parent = match segment["kind"].as_str().unwrap() {
                "key" => parent
                    .as_object_mut()
                    .unwrap()
                    .get_mut(segment["value"].as_str().unwrap())
                    .unwrap(),
                "index" => {
                    &mut parent.as_array_mut().unwrap()[segment["value"].as_u64().unwrap() as usize]
                }
                "node" => {
                    let rows = parent.as_array_mut().unwrap();
                    let index = rows
                        .iter()
                        .position(|row| row["id"] == segment["value"])
                        .unwrap();
                    &mut rows[index]
                }
                _ => panic!("closed segment"),
            };
        }
        let last = path.last().unwrap();
        let before = record(&old);
        let after = record(&new);
        match last["kind"].as_str().unwrap() {
            "key" => {
                let key = last["value"].as_str().unwrap();
                let map = parent.as_object_mut().unwrap();
                assert!(match (map.get(key), before) {
                    (None, None) => true,
                    (Some(a), Some(b)) => exact(a, b),
                    _ => false,
                });
                match after {
                    Some(value) => {
                        map.insert(key.into(), value.clone());
                    }
                    None => {
                        map.remove(key);
                    }
                }
            }
            "index" => {
                let i = last["value"].as_u64().unwrap() as usize;
                let rows = parent.as_array_mut().unwrap();
                match (before, after) {
                    (None, Some(value)) => rows.insert(i, value.clone()),
                    (Some(old), Some(value)) => {
                        assert!(exact(&rows[i], old));
                        rows[i] = value.clone();
                    }
                    (Some(old), None) => {
                        assert!(exact(&rows[i], old));
                        rows.remove(i);
                    }
                    _ => panic!("record has a change"),
                }
            }
            "node" => {
                let id = last["value"].as_str().unwrap();
                let rows = parent.as_array_mut().unwrap();
                let found = rows.iter().position(|row| row["id"].as_str() == Some(id));
                match (found, before, after) {
                    (None, None, Some(value)) => {
                        assert_eq!(value["id"].as_str(), Some(id));
                        let index = rows
                            .iter()
                            .position(|row| row["id"].as_str().unwrap() > id)
                            .unwrap_or(rows.len());
                        rows.insert(index, value.clone());
                    }
                    (Some(index), Some(old), None) => {
                        let mut shell = rows[index].clone();
                        assert!(
                            shell["children"].as_array().unwrap().is_empty(),
                            "child records must detach before node retirement"
                        );
                        shell["children"] = Value::Array(vec![]);
                        assert!(exact(&shell, old));
                        rows.remove(index);
                    }
                    _ => panic!("a stable node birth or retirement"),
                }
            }
            _ => panic!("closed segment"),
        }
    }
    body
}

#[test]
fn child_mirror_rejects_nonadjacent_neighbors_and_preserves_link_payload() {
    let original = serde_json::json!({"nodes":[
        {"id":"parent","children":[{"child":"a","slot":{"width":1.0}},{"child":"b","slot":{"width":2.0}},{"child":"c","slot":{"width":3.0}}]},
        {"id":"other","children":[]}
    ]});
    let before = serde_json::json!({"parent":"parent","previous":"a","next":"c","link":{"child":"b","slot":{"width":2.0}}});
    let after = serde_json::json!({"parent":"other","previous":null,"next":null,"link":{"child":"b","slot":{"width":7.0}}});
    let mut actual = original.clone();
    child(
        &mut actual,
        &serde_json::json!("b"),
        Some(&before),
        Some(&after),
    );
    assert_eq!(actual["nodes"][0]["children"].as_array().unwrap().len(), 2);
    assert_eq!(actual["nodes"][1]["children"][0], after["link"]);
    child(
        &mut actual,
        &serde_json::json!("b"),
        Some(&after),
        Some(&before),
    );
    assert!(exact(&actual, &original));
    for field in ["previous", "next"] {
        let mut bad = before.clone();
        bad[field] = serde_json::json!("not-live");
        assert!(
            std::panic::catch_unwind(|| {
                let mut body = original.clone();
                child(&mut body, &serde_json::json!("b"), Some(&bad), None);
            })
            .is_err()
        );
    }
    let mut bad = after.clone();
    bad["previous"] = serde_json::json!("not-live");
    assert!(
        std::panic::catch_unwind(|| {
            let mut body = original.clone();
            child(
                &mut body,
                &serde_json::json!("b"),
                Some(&before),
                Some(&bad),
            );
        })
        .is_err()
    );
}
#[test]
fn series_mirror_handles_first_last_omission_and_exact_order() {
    let mut body = serde_json::json!({"nodes":[]});
    let empty = body.clone();
    let first = serde_json::json!({"previous":null,"next":null,"curve":{"id":"s1","x":-0.0}});
    let second = serde_json::json!({"previous":"s1","next":null,"curve":{"id":"s2","x":2.0}});
    series(&mut body, &serde_json::json!("s1"), None, Some(&first));
    series(&mut body, &serde_json::json!("s2"), None, Some(&second));
    let mut first_now = first.clone();
    first_now["next"] = serde_json::json!("s2");
    let mut bad = second.clone();
    bad["previous"] = Value::Null;
    assert!(
        std::panic::catch_unwind(|| {
            let mut candidate = body.clone();
            series(&mut candidate, &serde_json::json!("s2"), Some(&bad), None);
        })
        .is_err()
    );
    series(&mut body, &serde_json::json!("s1"), Some(&first_now), None);
    let mut last = second.clone();
    last["previous"] = Value::Null;
    series(&mut body, &serde_json::json!("s2"), Some(&last), None);
    assert!(exact(&body, &empty));
    assert!(body.get("plot_curves").is_none());
}
