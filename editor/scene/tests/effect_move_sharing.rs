#![cfg(not(target_arch = "wasm32"))]

#[path = "effect_paging_benchmark/support.rs"]
mod support;

use blueprint_definition::{
    BehaviorAttachment, BehaviorSlot, BehaviorSource, work_observation::DefinitionWorkCapture,
};
use cell_3d::document::{PrefabDocument, SceneDocument};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::*;
use cell_semantics::{SemanticRef, SemanticValue};
use db::{AssetId, AssetKind};
use scene_editor::{EffectAdapter, PrefabProjectAdapter, SceneProjectAdapter, effect_asset_kind};
use support::*;

fn verify_moves(
    ids: &mut SequenceIdGenerator,
    adapter: &dyn ProjectDomainAdapter,
    asset: AssetId,
    kind: AssetKind,
    initial: Vec<u8>,
    target: SemanticRef,
) -> u64 {
    let initial_pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    let mut pages = adapter
        .encode_document_pages(asset, &kind, &initial)
        .unwrap();
    let frozen = adapter.open_document_pages(asset, &kind, &pages).unwrap();
    let mut current = frozen.clone();
    let project = ids.generate();
    let mut prepare = |revision, source: &_, pages: &_, step: Option<usize>| {
        let mut request = move_request(ids, &target, revision, step.unwrap_or(0));
        if step.is_none() {
            request
                .arguments
                .insert(n("blueprint.position_x"), SemanticValue::Number(0.0));
            request
                .arguments
                .insert(n("blueprint.position_y"), SemanticValue::Number(0.0));
        }
        let context = ProjectDomainPrepareContext::new(
            project,
            asset,
            ids.generate(),
            ProjectEditCursor {
                session: ids.generate(),
                seq: 1,
            },
        );
        adapter
            .prepare_document_page_changes(asset, revision, source, pages, &request, &context)
            .unwrap()
    };

    let capture = DefinitionWorkCapture::start();
    for revision in 0..50 {
        let change = prepare(revision, &current, &pages, Some(revision as usize));
        assert!(!change.splices.is_empty());
        apply_splices_to_pages(&mut pages, change.splices);
        current = change.candidate;
    }
    capture.stop();
    let clones = capture.snapshot().full_clone_calls;
    println!("{kind:?}: {clones} full clones across 50 moves");

    let frozen_bytes = frozen.encode();
    assert_eq!(
        frozen_bytes,
        adapter
            .open_document_pages(asset, &kind, &initial_pages)
            .unwrap()
            .encode()
    );
    let moved_bytes = current.encode();
    assert!(moved_bytes != frozen_bytes);
    assert_eq!(
        moved_bytes,
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode()
    );

    // Borrowing a component must also observe the pending positions, even if this
    // same immutable root will be retained by the history after the next edit.
    if matches!(kind, AssetKind::Scene | AssetKind::Prefab) {
        let component = current
            .component(current.schema())
            .unwrap()
            .downcast_ref::<SceneDocument>()
            .unwrap();
        let expected = if kind == AssetKind::Scene {
            SceneProjectAdapter::new().decode(&moved_bytes).unwrap()
        } else {
            PrefabProjectAdapter::new()
                .decode(&moved_bytes)
                .unwrap()
                .scene
        };
        assert_eq!(component, &expected);
    }
    let noop = prepare(50, &current, &pages, Some(49));
    assert!(noop.splices.is_empty());
    assert!(noop.result.diff.changes.is_empty());
    assert!(noop.result.reverse_diff.changes.is_empty());
    assert!(std::sync::Arc::ptr_eq(&noop.candidate, &current));
    let back = prepare(50, &current, &pages, None);
    apply_splices_to_pages(&mut pages, back.splices);
    assert_eq!(back.candidate.encode(), frozen_bytes);
    assert_eq!(current.encode(), moved_bytes);
    assert_eq!(
        adapter
            .open_document_pages(asset, &kind, &pages)
            .unwrap()
            .encode(),
        frozen_bytes
    );
    assert!(ProjectDocumentPageSplice::between(&initial_pages, pages).is_empty());
    verify_structural_sharing(ids, adapter, asset, &kind, initial_pages, &target);
    clones
}

#[test]
fn ordinary_embedded_moves_share_frozen_definitions() {
    let mut ids = SequenceIdGenerator::new(950_000);
    let effect_asset = ids.generate();
    let (effect, effect_target) = build_effect_with_embedded_blueprint(&mut ids, effect_asset, 96);
    let effect_clones = verify_moves(
        &mut ids,
        &EffectAdapter::new(),
        effect_asset,
        effect_asset_kind(),
        effect,
        effect_target,
    );

    let scene_asset = ids.generate();
    let (scene, _, scene_target) = spatial_document(&mut ids, scene_asset);
    let scene_adapter = SceneProjectAdapter::new();
    let scene_clones = verify_moves(
        &mut ids,
        &scene_adapter,
        scene_asset,
        AssetKind::Scene,
        scene_adapter.encode(&scene).unwrap(),
        scene_target,
    );

    let prefab_asset = ids.generate();
    let (scene, root, prefab_target) = spatial_document(&mut ids, prefab_asset);
    let prefab = PrefabDocument {
        schema_id: "cell.prefab".into(),
        schema_version: scene.schema_version,
        root,
        scene,
    };
    let prefab_adapter = PrefabProjectAdapter::new();
    let prefab_clones = verify_moves(
        &mut ids,
        &prefab_adapter,
        prefab_asset,
        AssetKind::Prefab,
        prefab_adapter.encode(&prefab).unwrap(),
        prefab_target,
    );

    assert_eq!([effect_clones, scene_clones, prefab_clones], [0; 3]);
}

fn spatial_document(
    ids: &mut SequenceIdGenerator,
    asset: AssetId,
) -> (SceneDocument, cell_3d::document::SceneEntityId, SemanticRef) {
    let mut scene = SceneDocument::new("MoveSharing");
    let root = scene.create_entity(ids, None, "Root").unwrap();
    let (definition, target) = build_inline_definition(ids, asset, 96);
    scene.attachment = Some(BehaviorAttachment {
        slot_id: ids.generate(),
        source: BehaviorSource::Inline {
            definition: Box::new(definition),
        },
        slot: BehaviorSlot::default(),
    });
    (scene, root, target)
}

// Share the isolated process with the move probe. A process-wide capture must
// not overlap a sibling test materializing a reference document.
fn verify_structural_sharing(
    ids: &mut SequenceIdGenerator,
    adapter: &dyn ProjectDomainAdapter,
    asset: AssetId,
    kind: &AssetKind,
    mut pages: ProjectDocumentPages,
    first: &SemanticRef,
) {
    use blueprint_definition::{NodeData, NodeTemplate};
    use blueprint_editor::{graph_semantic_ref, parse_node_target, pin_semantic_ref};
    use cell_semantics::{SemanticActionRequest, SemanticChange};
    use std::collections::BTreeMap;

    struct Budget;
    impl ProjectDomainPreparationBudget for Budget {
        fn reserve(&mut self, _: u64, _: u64, _: u64) -> Result<(), ProjectCommandError> {
            Ok(())
        }
    }
    adapter.prepare_environment(&mut Budget).unwrap();
    let frozen = adapter.open_document_pages(asset, kind, &pages).unwrap();
    let initial = frozen.encode();
    let mut root = frozen.clone();
    let (_, scope, first_id) = parse_node_target(first).unwrap();
    let graph = graph_semantic_ref(asset.into_raw(), scope);
    let number = NodeData::new(first_id, NodeTemplate::Float);
    let output = pin_semantic_ref(asset.into_raw(), scope, first_id, number.pins[0]);
    let project = ids.generate();
    let session = ids.generate();
    let capture = DefinitionWorkCapture::start();
    let mut step = 0;
    let mut apply = |operation, target, arguments| {
        let request = SemanticActionRequest {
            request_id: ids.generate(),
            target,
            operation: n(operation),
            expected_revision: Some(step),
            dry_run: false,
            arguments,
        };
        let context = ProjectDomainPrepareContext::new(
            project,
            asset,
            ids.generate(),
            ProjectEditCursor {
                session,
                seq: step + 1,
            },
        );
        let change = adapter
            .prepare_document_page_changes(asset, step, &root, &pages, &request, &context)
            .unwrap();
        assert!(!change.splices.is_empty(), "{kind:?} {operation}");
        assert!(!change.result.reverse_diff.changes.is_empty());
        apply_splices_to_pages(&mut pages, change.splices);
        root = change.candidate;
        step += 1;
        change.result.diff
    };
    for _ in 0..4 {
        let created = apply(
            "blueprint.node_create",
            graph.clone(),
            BTreeMap::from([
                (
                    n("blueprint.node_kind"),
                    SemanticValue::Text("blueprint.math.add".into()),
                ),
                (n("blueprint.position_x"), SemanticValue::Number(1.0)),
                (n("blueprint.position_y"), SemanticValue::Number(2.0)),
            ]),
        );
        let new_ref = created
            .changes
            .iter()
            .find_map(|change| match change {
                SemanticChange::NodeAdded { node }
                    if parse_node_target(&node.reference).is_some() =>
                {
                    Some(node.reference.clone())
                }
                _ => None,
            })
            .unwrap();
        let (_, _, id) = parse_node_target(&new_ref).unwrap();
        let input = pin_semantic_ref(
            asset.into_raw(),
            scope,
            id,
            NodeData::new(id, NodeTemplate::Add).pins[0],
        );
        let connect = || {
            BTreeMap::from([(
                n("blueprint.target_pin"),
                SemanticValue::Reference(Box::new(input.clone())),
            )])
        };
        apply("blueprint.pin_connect", output.clone(), connect());
        apply("blueprint.pin_disconnect", input.clone(), BTreeMap::new());
        apply("blueprint.pin_connect", output.clone(), connect());
        apply(
            "blueprint.nodes_delete",
            graph.clone(),
            BTreeMap::from([(
                n("blueprint.nodes"),
                SemanticValue::List(vec![SemanticValue::Reference(Box::new(new_ref))]),
            )]),
        );
    }
    capture.stop();
    let work = capture.snapshot();
    println!("{kind:?}: {step} structural commands, {work:?}");
    assert_eq!((work.full_clone_calls, work.full_validate_calls), (0, 0));
    assert_eq!(root.encoded_size_upper_bound(), initial.len());
    assert!(root.encode() == initial);
    assert!(frozen.encode() == initial);
    assert!(
        adapter
            .open_document_pages(asset, kind, &pages)
            .unwrap()
            .encode()
            == initial
    );
}
