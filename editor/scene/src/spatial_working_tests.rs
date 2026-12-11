use super::*;
use cell_3d::document::{PrefabDocument, SceneDocument, SceneEntityId};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_semantics::{SemanticName, SemanticValue};

#[test]
fn new_spatial_assets_have_distinct_empty_main_graphs() {
    let mut ids = SequenceIdGenerator::new(0x987657);
    let mut graphs = Vec::new();
    for prefab in [false, true] {
        let asset = ids.generate();
        let adapter = adapter(prefab);
        let bytes = adapter.create_document(asset).unwrap();
        assert_eq!(bytes, adapter.create_document(asset).unwrap());
        let scene = scene(prefab, &bytes);
        let definition = scene.attachment.as_ref().unwrap().inline_definition().unwrap();
        let main = definition.main_event_graph.unwrap();
        assert_eq!(definition.graphs.len(), 1);
        assert!(definition.graph(main).unwrap().nodes.is_empty());
        assert!(definition.handlers.is_empty());
        assert!(!graphs.contains(&main));
        graphs.push(main);
    }
}

fn n(value: &str) -> SemanticName {
    value.parse().unwrap()
}
fn request(
    asset: AssetId,
    prefab: bool,
    target: SemanticRef,
    revision: Option<u64>,
    operation: &str,
    arguments: Vec<(&str, SemanticValue)>,
) -> SemanticActionRequest {
    let mut ids = SequenceIdGenerator::new(0x987654);
    let _ = (asset, prefab);
    SemanticActionRequest {
        request_id: ids.generate(),
        target,
        operation: n(operation),
        arguments: arguments
            .into_iter()
            .map(|(key, value)| (n(key), value))
            .collect(),
        expected_revision: revision,
        dry_run: false,
    }
}
fn adapter(prefab: bool) -> Box<dyn ProjectDomainAdapter> {
    if prefab {
        Box::new(crate::PrefabProjectAdapter::new())
    } else {
        Box::new(crate::SceneProjectAdapter::new())
    }
}
fn scene(prefab: bool, bytes: &[u8]) -> SceneDocument {
    if prefab {
        crate::PrefabProjectAdapter::new()
            .decode(bytes)
            .unwrap()
            .scene
    } else {
        crate::SceneProjectAdapter::new().decode(bytes).unwrap()
    }
}
fn op(prefab: bool, suffix: &str) -> String {
    format!("{}.{suffix}", if prefab { "prefab" } else { "scene" })
}
fn entity_ref(prefab: bool, asset: AssetId, id: SceneEntityId) -> SemanticRef {
    if prefab {
        crate::prefab_entity_ref(asset, id)
    } else {
        crate::entity_ref(asset, id)
    }
}
fn transform(
    asset: AssetId,
    prefab: bool,
    id: SceneEntityId,
    revision: u64,
    x: f64,
) -> SemanticActionRequest {
    request(
        asset,
        prefab,
        entity_ref(prefab, asset, id),
        Some(revision),
        &op(prefab, "transform_set"),
        [
            ("translation_x", x),
            ("translation_y", 0.),
            ("translation_z", 0.),
            ("rotation_x", 0.),
            ("rotation_y", 0.),
            ("rotation_z", 0.),
            ("rotation_w", 1.),
            ("scale_x", 1.),
            ("scale_y", 1.),
            ("scale_z", 1.),
        ]
        .into_iter()
        .map(|(key, value)| {
            (
                format!("{}.{key}", if prefab { "prefab" } else { "scene" }),
                SemanticValue::Number(value),
            )
        })
        .map(|(key, value)| (key, value))
        .collect::<Vec<_>>()
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect(),
    )
}
fn create_request(
    asset: AssetId,
    prefab: bool,
    bytes: &[u8],
    revision: Option<u64>,
) -> SemanticActionRequest {
    let target = if prefab {
        let p: PrefabDocument = crate::PrefabProjectAdapter::new().decode(bytes).unwrap();
        crate::prefab_entity_ref(asset, p.root)
    } else {
        crate::scene_root_ref(asset)
    };
    request(
        asset,
        prefab,
        target,
        revision,
        &op(prefab, "entity_create"),
        vec![(
            if prefab { "prefab.name" } else { "scene.name" },
            SemanticValue::Text("Box".into()),
        )],
    )
}

#[test]
fn spatial_plain_scene_and_prefab_create_history_cold_and_noop_use_same_author_reducer() {
    for prefab in [false, true] {
        let mut ids = SequenceIdGenerator::new(0x5555);
        let asset = ids.generate();
        let a = adapter(prefab);
        let bytes = a.create_document(asset).unwrap();
        assert_eq!(a.canonical_image_bytes(asset, &bytes).unwrap(), bytes);
        assert!(bytes.len() <= a.initial_document_size_upper_bound().unwrap());
        let state = a.open_working_state(asset, &bytes).unwrap().unwrap();
        assert!(state.component(state.schema()).is_some());
        let create = create_request(asset, prefab, &bytes, Some(0));
        let prepared = state.prepare_action(asset, 0, &create).unwrap().unwrap();
        assert_eq!(
            prepared.delta,
            state
                .prepare_action(asset, 0, &create)
                .unwrap()
                .unwrap()
                .delta
        );
        let full = a.apply_action(asset, &bytes, 0, &create).unwrap();
        assert_eq!(prepared.diff, full.diff);
        assert_eq!(prepared.reverse_diff, full.reverse_diff);
        a.validate_persisted_delta(asset, state.schema(), &prepared.delta)
            .unwrap();
        let next = state.transition(&prepared.delta, false).unwrap();
        assert_eq!(next.encode(), full.bytes);
        assert_eq!(
            next.transition(&prepared.delta, true).unwrap().encode(),
            bytes
        );
        let old = scene(prefab, &bytes);
        let current = scene(prefab, &next.encode());
        let entity = *current
            .entities
            .keys()
            .find(|id| !old.entities.contains_key(id))
            .unwrap();
        let original_components = current.entities[&entity].components.clone();
        let changed = next
            .prepare_action(asset, 1, &transform(asset, prefab, entity, 1, 3.))
            .unwrap()
            .unwrap();
        assert!(!changed.diff.changes.is_empty());
        let moved = next.transition(&changed.delta, false).unwrap();
        assert_eq!(
            scene(prefab, &moved.encode()).entities[&entity].components,
            original_components
        );
        assert_eq!(
            moved.transition(&changed.delta, true).unwrap().encode(),
            next.encode()
        );
        let cold = a
            .open_working_state(asset, &moved.encode())
            .unwrap()
            .unwrap();
        let same = transform(asset, prefab, entity, 2, 3.);
        let proof = cold.prepare_action(asset, 2, &same).unwrap().unwrap();
        assert!(proof.diff.changes.is_empty());
        assert!(cold.is_noop_action(asset, 2, &same, &proof).unwrap());
        assert!(cold.transition(&proof.delta, false).is_err());
        assert!(
            a.validate_persisted_delta(asset, cold.schema(), &proof.delta)
                .is_err()
        );
        let mut forged = same.clone();
        forged.arguments.insert(
            n(if prefab {
                "prefab.translation_x"
            } else {
                "scene.translation_x"
            }),
            SemanticValue::Number(8.),
        );
        assert!(!cold.is_noop_action(asset, 2, &forged, &proof).unwrap());
        let delete = request(
            asset,
            prefab,
            entity_ref(prefab, asset, entity),
            Some(2),
            &op(prefab, "entity_delete"),
            vec![],
        );
        let deleted = cold.prepare_action(asset, 2, &delete).unwrap().unwrap();
        let after = cold.transition(&deleted.delta, false).unwrap();
        assert!(
            !scene(prefab, &after.encode())
                .entities
                .contains_key(&entity)
        );
        assert_eq!(
            after.transition(&deleted.delta, true).unwrap().encode(),
            cold.encode()
        );
        if prefab {
            let p = crate::PrefabProjectAdapter::new()
                .decode(&after.encode())
                .unwrap();
            assert_eq!(p.root, *old.roots.first().unwrap());
        }
    }
}

#[test]
fn spatial_negative_zero_has_complete_diff_and_exact_undo() {
    for prefab in [false, true] {
        let mut ids = SequenceIdGenerator::new(0x6666);
        let asset = ids.generate();
        let a = adapter(prefab);
        let initial = a.create_document(asset).unwrap();
        let state = a.open_working_state(asset, &initial).unwrap().unwrap();
        let create = create_request(asset, prefab, &initial, Some(0));
        let delta = state.prepare_action(asset, 0, &create).unwrap().unwrap();
        let state = state.transition(&delta.delta, false).unwrap();
        let old = scene(prefab, &initial);
        let before = state.encode();
        let current = scene(prefab, &before);
        let entity = *current
            .entities
            .keys()
            .find(|id| !old.entities.contains_key(id))
            .unwrap();
        let delta = state
            .prepare_action(asset, 1, &transform(asset, prefab, entity, 1, -0.))
            .unwrap()
            .unwrap();
        assert!(!delta.diff.changes.is_empty());
        assert!(delta.delta.get("spatial_noop").is_none());
        let next = state.transition(&delta.delta, false).unwrap();
        assert_ne!(next.encode(), before);
        assert_eq!(
            next.transition(&delta.delta, true).unwrap().encode(),
            before
        );
    }
}

#[test]
fn spatial_forged_scope_image_and_prefab_root_edits_are_rejected_atomically() {
    for prefab in [false, true] {
        let mut ids = SequenceIdGenerator::new(0x7777);
        let asset = ids.generate();
        let a = adapter(prefab);
        let bytes = a.create_document(asset).unwrap();
        let state = a.open_working_state(asset, &bytes).unwrap().unwrap();
        let create = create_request(asset, prefab, &bytes, Some(0));
        let prepared = state.prepare_action(asset, 0, &create).unwrap().unwrap();
        let mut changed = prepared.delta.clone();
        changed["ops"] = serde_json::json!([]);
        assert!(state.transition(&changed, false).is_err());
        assert!(
            a.validate_persisted_delta(asset, state.schema(), &changed)
                .is_err()
        );
        let mut changed = prepared.delta.clone();
        changed["request"]["operation"] = op(prefab, "prefab_instantiate").into();
        assert!(
            a.validate_persisted_delta(asset, state.schema(), &changed)
                .is_err()
        );
        let mut stale = create.clone();
        stale.expected_revision = Some(1);
        assert!(state.prepare_action(asset, 0, &stale).is_err());
        assert_eq!(state.encode(), bytes);
        if prefab {
            let p = crate::PrefabProjectAdapter::new().decode(&bytes).unwrap();
            let remove = request(
                asset,
                true,
                crate::prefab_entity_ref(asset, p.root),
                Some(0),
                "prefab.entity_delete",
                vec![],
            );
            assert!(state.prepare_action(asset, 0, &remove).is_err());
        }
    }
}

#[test]
fn spatial_delta_v1_legacy_history_remains_readable_and_reversible() {
    for prefab in [false, true] {
        let mut ids = SequenceIdGenerator::new(0x7788);
        let asset = ids.generate();
        let a = adapter(prefab);
        let before_bytes = a.create_document(asset).unwrap();
        let state = a.open_working_state(asset, &before_bytes).unwrap().unwrap();
        let create = create_request(asset, prefab, &before_bytes, Some(0));
        let full = a.apply_action(asset, &before_bytes, 0, &create).unwrap();
        let legacy_v1 = serde_json::json!({
            "schema_id": EFFECT_SCHEMA,
            "schema_version": 1,
            "asset": asset,
            "prefab": prefab,
            "request": create,
            "before": String::from_utf8(before_bytes.clone()).unwrap(),
            "after": String::from_utf8(full.bytes.clone()).unwrap(),
        });
        a.validate_persisted_delta(asset, state.schema(), &legacy_v1)
            .unwrap();
        let next = state.transition(&legacy_v1, false).unwrap();
        assert_eq!(next.encode(), full.bytes);
        let reverted = next.transition(&legacy_v1, true).unwrap();
        assert_eq!(reverted.encode(), before_bytes);
    }
}

#[test]
fn spatial_delta_v2_is_sparse_on_large_scene_and_supports_existing_external_refs() {
    let mut ids = SequenceIdGenerator::new(0x7799);
    let asset = ids.generate();
    let mesh_asset: AssetId = ids.generate();
    let a = crate::SceneProjectAdapter::new();
    let mut doc = SceneDocument::new("Large Sparse");
    let mut first = None;
    for i in 0..200 {
        let id = doc
            .create_entity(&mut ids, None, format!("Node_{i:03}"))
            .unwrap();
        if i == 0 {
            doc.add_component(
                &mut ids,
                id,
                cell_3d::document::SceneComponentKind::MeshRenderer {
                    model: mesh_asset,
                    material_bindings: Vec::new(),
                    cast_shadows: true,
                    receive_shadows: true,
                },
            )
            .unwrap();
            first = Some(id);
        }
    }
    let bytes = a.encode(&doc).unwrap();
    let state = a.open_working_state(asset, &bytes).unwrap().unwrap();
    assert!(!state.referenced_assets().is_empty());

    let move_req = transform(asset, false, first.unwrap(), 0, 42.0);
    let prepared = state.prepare_action(asset, 0, &move_req).unwrap().unwrap();
    assert_eq!(prepared.delta["schema_version"], 2);
    assert!(prepared.delta.get("before").is_none());
    assert!(prepared.delta.get("after").is_none());
    let delta_bytes = serde_json::to_vec(&prepared.delta).unwrap().len();
    assert!(
        delta_bytes < 4096 && delta_bytes * 10 < bytes.len(),
        "expected sparse v2 delta ({delta_bytes} B) to be << document ({} B)",
        bytes.len()
    );
    a.validate_persisted_delta(asset, state.schema(), &prepared.delta)
        .unwrap();
    let moved = state.transition(&prepared.delta, false).unwrap();
    assert_eq!(
        scene(false, &moved.encode())
            .transform(first.unwrap())
            .unwrap()
            .translation[0],
        42.0
    );
    let reverted = moved.transition(&prepared.delta, true).unwrap();
    assert_eq!(reverted.encode(), bytes);
}

#[test]
fn legacy_missing_expected_revision_still_allocates_distinct_ids_at_each_actual_revision() {
    let mut ids = SequenceIdGenerator::new(0x8888);
    let asset = ids.generate();
    let a = crate::SceneProjectAdapter::new();
    let bytes = a.create_document(asset).unwrap();
    let create = create_request(asset, false, &bytes, None);
    let first = a.apply_action(asset, &bytes, 0, &create).unwrap();
    let later = a.apply_action(asset, &bytes, 2, &create).unwrap();
    let first = a.decode(&first.bytes).unwrap();
    let later = a.decode(&later.bytes).unwrap();
    assert_ne!(first.roots, later.roots);
}

#[test]
fn spatial_request_budget_and_noop_cache_are_fail_closed() {
    let mut ids = SequenceIdGenerator::new(0x9999);
    let asset = ids.generate();
    let a = crate::SceneProjectAdapter::new();
    let bytes = a.create_document(asset).unwrap();
    let state = a.open_working_state(asset, &bytes).unwrap().unwrap();
    let create = create_request(asset, false, &bytes, Some(0));
    let prepared = state.prepare_action(asset, 0, &create).unwrap().unwrap();
    let state = state.transition(&prepared.delta, false).unwrap();
    let before = state.encode();
    let entity = a.decode(&before).unwrap().roots[0];
    let same = transform(asset, false, entity, 1, 0.);
    let proof = state.prepare_action(asset, 1, &same).unwrap().unwrap();
    assert!(state.is_noop_action(asset, 1, &same, &proof).unwrap());
    let mut huge = same.clone();
    huge.arguments.insert(
        n("scene.untrusted"),
        SemanticValue::Text("x".repeat(MAX_REQUEST_BYTES)),
    );
    assert_eq!(
        state.prepare_action(asset, 1, &huge).err().unwrap().code,
        ProjectErrorCode::BudgetExceeded
    );
    assert!(state.is_noop_action(asset, 1, &huge, &proof).is_err());
    // 缓存被另一项真实验证覆盖，旧请求不能仅凭相同的小 proof 借用它。
    let rename = request(
        asset,
        false,
        crate::entity_ref(asset, entity),
        Some(1),
        "scene.entity_rename",
        vec![("scene.name", SemanticValue::Text("Box".into()))],
    );
    let other = state.prepare_action(asset, 1, &rename).unwrap().unwrap();
    assert!(state.is_noop_action(asset, 1, &rename, &other).unwrap());
    assert!(!state.is_noop_action(asset, 1, &same, &proof).unwrap());
    assert_eq!(state.encode(), before);
}

#[test]
fn entities_reparent_atomic_batch_reorder_cross_parent_and_undo() {
    let mut ids = SequenceIdGenerator::new(0x9a11);
    let asset = ids.generate();
    let a = crate::SceneProjectAdapter::new();
    let mut doc = SceneDocument::new("Batch Reparent");
    let e_a = doc.create_entity(&mut ids, None, "A").unwrap();
    let e_b = doc.create_entity(&mut ids, None, "B").unwrap();
    let e_c = doc.create_entity(&mut ids, None, "C").unwrap();
    let e_d = doc.create_entity(&mut ids, None, "D").unwrap();
    let e_p = doc.create_entity(&mut ids, None, "P").unwrap();
    let e_p_child = doc.create_entity(&mut ids, Some(e_p), "PChild").unwrap();

    let bytes = a.encode(&doc).unwrap();
    let state = a.open_working_state(asset, &bytes).unwrap().unwrap();

    // 1. Same-parent forward batch reorder: move [A, B] before P (pre-removal index 4) -> [C, D, A, B, P]
    let forward = request(
        asset,
        false,
        crate::scene_root_ref(asset),
        Some(0),
        "scene.entities_reparent",
        vec![
            (
                "scene.entities",
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_b))),
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_a))),
                ]),
            ),
            ("scene.parent", SemanticValue::Null),
            ("scene.index", SemanticValue::Integer(4)),
        ],
    );
    let prepared = state.prepare_action(asset, 0, &forward).unwrap().unwrap();
    assert_eq!(prepared.delta["schema_version"], 2);
    a.validate_persisted_delta(asset, state.schema(), &prepared.delta)
        .unwrap();
    let after_forward = state.transition(&prepared.delta, false).unwrap();
    let doc_forward = a.decode(&after_forward.encode()).unwrap();
    assert_eq!(doc_forward.roots, vec![e_c, e_d, e_a, e_b, e_p]);
    // Single-step undo restores exact original order
    assert_eq!(
        after_forward
            .transition(&prepared.delta, true)
            .unwrap()
            .encode(),
        bytes
    );

    // 2. Cross-parent batch move into P at index 0 (before PChild), with descendant filtering
    let into_p = request(
        asset,
        false,
        crate::scene_root_ref(asset),
        Some(1),
        "scene.entities_reparent",
        vec![
            (
                "scene.entities",
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_c))),
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_a))),
                ]),
            ),
            (
                "scene.parent",
                SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_p))),
            ),
            ("scene.index", SemanticValue::Integer(0)),
        ],
    );
    let prepared2 = after_forward
        .prepare_action(asset, 1, &into_p)
        .unwrap()
        .unwrap();
    let after_into_p = after_forward.transition(&prepared2.delta, false).unwrap();
    let doc_into_p = a.decode(&after_into_p.encode()).unwrap();
    assert_eq!(doc_into_p.roots, vec![e_d, e_b, e_p]);
    assert_eq!(doc_into_p.entities[&e_p].children, vec![e_c, e_a, e_p_child]);
    assert_eq!(doc_into_p.entities[&e_c].parent, Some(e_p));
    assert_eq!(doc_into_p.entities[&e_a].parent, Some(e_p));

    // 3. Cycle rejection is atomic: moving [D, P] into PChild fails and leaves state untouched
    let cycle = request(
        asset,
        false,
        crate::scene_root_ref(asset),
        Some(2),
        "scene.entities_reparent",
        vec![
            (
                "scene.entities",
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_d))),
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_p))),
                ]),
            ),
            (
                "scene.parent",
                SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_p_child))),
            ),
            ("scene.index", SemanticValue::Integer(0)),
        ],
    );
    assert!(after_into_p.prepare_action(asset, 2, &cycle).is_err());
    assert_eq!(
        a.decode(&after_into_p.encode()).unwrap().roots,
        vec![e_d, e_b, e_p]
    );
}

#[test]
fn entities_active_set_batch_hide_unhide_and_undo() {
    let mut ids = SequenceIdGenerator::new(0x9b22);
    let asset = ids.generate();
    let a = crate::SceneProjectAdapter::new();
    let mut doc = SceneDocument::new("Batch Active");
    let e_a = doc.create_entity(&mut ids, None, "A").unwrap();
    let e_b = doc.create_entity(&mut ids, None, "B").unwrap();
    let e_c = doc.create_entity(&mut ids, None, "C").unwrap();

    let bytes = a.encode(&doc).unwrap();
    let state = a.open_working_state(asset, &bytes).unwrap().unwrap();

    // 批量隐藏 [A, B]
    let hide = request(
        asset,
        false,
        crate::scene_root_ref(asset),
        Some(0),
        "scene.entities_active_set",
        vec![
            (
                "scene.entities",
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_a))),
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_b))),
                ]),
            ),
            ("scene.active", SemanticValue::Bool(false)),
        ],
    );
    let prepared = state.prepare_action(asset, 0, &hide).unwrap().unwrap();
    assert_eq!(prepared.delta["schema_version"], 2);
    a.validate_persisted_delta(asset, state.schema(), &prepared.delta)
        .unwrap();
    let hidden = state.transition(&prepared.delta, false).unwrap();
    let doc_hidden = a.decode(&hidden.encode()).unwrap();
    assert!(!doc_hidden.entities[&e_a].active);
    assert!(!doc_hidden.entities[&e_b].active);
    assert!(doc_hidden.entities[&e_c].active);

    // 单步撤销恢复全部可见
    assert_eq!(
        hidden.transition(&prepared.delta, true).unwrap().encode(),
        bytes
    );

    // 批量显示 [A, B]
    let unhide = request(
        asset,
        false,
        crate::scene_root_ref(asset),
        Some(1),
        "scene.entities_active_set",
        vec![
            (
                "scene.entities",
                SemanticValue::List(vec![
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_a))),
                    SemanticValue::Reference(Box::new(crate::entity_ref(asset, e_b))),
                ]),
            ),
            ("scene.active", SemanticValue::Bool(true)),
        ],
    );
    let prepared2 = hidden.prepare_action(asset, 1, &unhide).unwrap().unwrap();
    let shown = hidden.transition(&prepared2.delta, false).unwrap();
    assert_eq!(shown.encode(), bytes);
}
