//! Current-format frozen source selection and view-only pause navigation.
use super::*;
use crate::run_compile::{PreparedRunInput, frozen_reference, prepare_run};
use crate::run_input::{FrozenAssetKey, FrozenRunAsset, FrozenRunInput, RunReadPolicy};
use ::blueprint::{DefinitionSourceKey, SourceLocation};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_project::ProjectDomainAdapter;
use std::{collections::BTreeMap, sync::Arc};

fn frozen_fixture() -> (
    PreparedRunInput,
    DefinitionSourceKey,
    ::blueprint::DebugSite,
) {
    let project = SystemIdGenerator.generate();
    let asset = SystemIdGenerator.generate();
    let key = FrozenAssetKey {
        asset,
        pinned: None,
    };
    let bytes = blueprint_editor::BlueprintProjectAdapter::new()
        .create_document(asset)
        .unwrap();
    let fingerprint = db::BlobId::for_bytes(&bytes);
    let input = FrozenRunInput {
        project,
        project_revision: cell_project::ProjectRevision::new(7),
        root: key,
        policy: RunReadPolicy::ConfirmedAuthor,
        assets: BTreeMap::from([(
            key,
            FrozenRunAsset {
                key,
                path: db::AssetPath::new("Blueprints/Pause.bp").unwrap(),
                kind: db::AssetKind::Blueprint,
                domain: "cell.blueprint".into(),
                saved_revision: None,
                author_revision: Some(11),
                dirty: true,
                bytes: Arc::new(bytes),
                fingerprint,
                references: Vec::new(),
                blobs: BTreeMap::new(),
            },
        )]),
        fingerprint,
        floating: BTreeMap::new(),
        payload_bytes_limit: 32 * 1024 * 1024,
        author_cursor: None,
    };
    let prepared = prepare_run(Arc::new(input), &[]).unwrap();
    let program = prepared.programs.get(&key).unwrap();
    let source = program.definition_source.unwrap();
    let site = program.debug_sites().into_iter().next().unwrap();
    (prepared, source, site)
}

#[test]
fn frozen_unsaved_bytes_are_selected_by_code_identity_not_endpoint() {
    let (mut input, source, site) = frozen_fixture();
    let expected = blueprint_editor::decode_program(&input.frozen.assets[&input.frozen.root].bytes)
        .unwrap()
        .attachment
        .inline_definition()
        .unwrap()
        .clone();
    // An endpoint can have the same graph/node IDs and a different body. Its
    // asset identity must never stand in for the runtime's code identity.
    let endpoint = FrozenAssetKey {
        asset: SystemIdGenerator.generate(),
        pinned: None,
    };
    let mut endpoint_asset = input.frozen.assets[&input.frozen.root].clone();
    endpoint_asset.key = endpoint;
    let mut endpoint_document = blueprint_editor::decode_program(&endpoint_asset.bytes).unwrap();
    endpoint_document
        .attachment
        .inline_definition_mut()
        .unwrap()
        .graphs[0]
        .name = "Endpoint body".into();
    let bytes = blueprint_editor::encode_program(&endpoint_document).unwrap();
    endpoint_asset.fingerprint = db::BlobId::for_bytes(&bytes);
    endpoint_asset.bytes = Arc::new(bytes);
    Arc::make_mut(&mut input.frozen)
        .assets
        .insert(endpoint, endpoint_asset);
    let actual = frozen_pause_definition(&input, source, &site.source, &site.runtime_node).unwrap();
    assert_eq!(actual, expected);
    assert!(matches!(
        source.resource.version,
        ::blueprint::ResourceVersion::Author {
            document_revision: 11,
            project_revision: 7,
            ..
        }
    ));
    let endpoint_source = DefinitionSourceKey {
        resource: frozen_reference(&input.frozen, endpoint.asset, None).unwrap(),
        definition: source.definition,
    };
    assert!(
        frozen_pause_definition(&input, endpoint_source, &site.source, &site.runtime_node).is_err()
    );
}

#[test]
fn visible_author_focus_requires_exact_code_graph_and_author_version() {
    let (_, source, site) = frozen_fixture();
    let context = crate::blueprint_actions::BlueprintEditContext {
        project: db::ProjectId::from_raw(source.resource.project),
        asset: db::AssetId::from_raw(source.resource.resource),
        graph: GraphTarget::Definition {
            definition: source.definition,
            graph: site.source.graph,
        },
        project_revision: cell_project::ProjectRevision::new(7),
        document_revision: 11,
    };
    assert!(author_matches_pause(context, source, site.source.graph));
    for wrong in [
        crate::blueprint_actions::BlueprintEditContext {
            asset: SystemIdGenerator.generate(),
            ..context
        },
        crate::blueprint_actions::BlueprintEditContext {
            document_revision: 12,
            ..context
        },
        crate::blueprint_actions::BlueprintEditContext {
            project_revision: cell_project::ProjectRevision::new(8),
            ..context
        },
    ] {
        assert!(!author_matches_pause(wrong, source, site.source.graph));
    }
    assert!(!author_matches_pause(
        context,
        source,
        SystemIdGenerator.generate()
    ));
}

#[test]
fn frozen_navigation_rejects_every_source_location_component_and_version() {
    let (input, source, site) = frozen_fixture();
    let mut versions = Vec::new();
    let ::blueprint::ResourceVersion::Author {
        project_revision,
        document_revision,
        fingerprint,
    } = source.resource.version
    else {
        panic!("author fixture")
    };
    versions.push(::blueprint::ResourceVersion::Author {
        project_revision: project_revision + 1,
        document_revision,
        fingerprint,
    });
    versions.push(::blueprint::ResourceVersion::Author {
        project_revision,
        document_revision: document_revision + 1,
        fingerprint,
    });
    let mut changed_fingerprint = fingerprint;
    changed_fingerprint[0] ^= 1;
    versions.push(::blueprint::ResourceVersion::Author {
        project_revision,
        document_revision,
        fingerprint: changed_fingerprint,
    });
    for version in versions {
        let wrong = DefinitionSourceKey {
            resource: ::blueprint::FrozenResourceRef {
                version,
                ..source.resource
            },
            ..source
        };
        assert!(frozen_pause_definition(&input, wrong, &site.source, &site.runtime_node).is_err());
    }
    let mut locations: Vec<SourceLocation> = Vec::new();
    macro_rules! wrong_location {
        ($($field:ident).+) => {{
            let mut wrong = site.source.clone();
            wrong.$($field).+ = SystemIdGenerator.generate();
            locations.push(wrong);
        }};
    }
    {
        let mut wrong = site.source.clone();
        wrong.owner.project = SystemIdGenerator.generate::<db::ProjectId>().into_raw();
        locations.push(wrong);
    }
    {
        let mut wrong = site.source.clone();
        wrong.owner.resource = SystemIdGenerator.generate::<db::AssetId>().into_raw();
        locations.push(wrong);
    }
    wrong_location!(owner.definition);
    wrong_location!(graph);
    let mut wrong = site.source.clone();
    wrong.node = Some(SystemIdGenerator.generate());
    locations.push(wrong);
    let mut wrong = site.source.clone();
    wrong.pin = Some(SystemIdGenerator.generate());
    locations.push(wrong);
    let mut wrong = site.source.clone();
    wrong.port = Some(SystemIdGenerator.generate());
    locations.push(wrong);
    for location in locations {
        assert!(frozen_pause_definition(&input, source, &location, &site.runtime_node).is_err());
    }
    assert!(
        frozen_pause_definition(&input, source, &site.source, &"foreign-runtime-node".into())
            .is_err()
    );
}

#[test]
fn frozen_navigation_rejects_missing_or_substituted_bytes() {
    let (mut input, source, site) = frozen_fixture();
    let key = input.frozen.root;
    let saved = input.frozen.assets[&key].clone();
    Arc::make_mut(&mut input.frozen).assets.remove(&key);
    assert!(frozen_pause_definition(&input, source, &site.source, &site.runtime_node).is_err());
    Arc::make_mut(&mut input.frozen).assets.insert(key, saved);
    Arc::make_mut(&mut input.frozen)
        .assets
        .get_mut(&key)
        .unwrap()
        .bytes = Arc::new(b"{}".to_vec());
    assert!(frozen_pause_definition(&input, source, &site.source, &site.runtime_node).is_err());
}

fn pause_lease() -> (
    super::super::debugger::DebugHostProof,
    cell_runtime::DebugTaskLease,
) {
    let run = SystemIdGenerator.generate();
    let owner = ::blueprint::OwnerHandle {
        run,
        owner: SystemIdGenerator.generate(),
        generation: 1,
    };
    let instance = ::blueprint::InstanceHandle {
        owner,
        instance: SystemIdGenerator.generate(),
        generation: 1,
    };
    let task = SystemIdGenerator.generate();
    let scope = ::blueprint::InvocationScope {
        run,
        owner,
        instance,
        invocation: SystemIdGenerator.generate(),
        task,
    };
    (
        super::super::debugger::DebugHostProof {
            run,
            session_generation: 3,
            host_generation: 9,
        },
        cell_runtime::DebugTaskLease {
            task: ::blueprint::TaskHandle {
                instance,
                task,
                generation: 1,
            },
            scope,
            pause_generation: 5,
            query_epoch: 8,
            host_generation: 9,
            core_pause_generation: Some(2),
        },
    )
}

#[test]
fn delayed_focus_requires_the_entire_live_pause_lease() {
    let (proof, lease) = pause_lease();
    assert!(validate_pause_identity(proof, &lease, Some(&lease)).is_ok());
    assert!(validate_pause_identity(proof, &lease, None).is_err());
    macro_rules! retired {
        ($($field:ident).+) => {{
            let mut current = lease.clone();
            current.$($field).+ += 1;
            assert!(validate_pause_identity(proof, &lease, Some(&current)).is_err());
        }};
    }
    retired!(pause_generation);
    retired!(query_epoch);
    retired!(host_generation);
    retired!(task.generation);
    retired!(scope.instance.generation);
    retired!(scope.owner.generation);
    let mut current = lease.clone();
    current.core_pause_generation = Some(3);
    assert!(validate_pause_identity(proof, &lease, Some(&current)).is_err());
    let mut new_run = proof;
    new_run.run = SystemIdGenerator.generate();
    assert!(validate_pause_identity(new_run, &lease, Some(&lease)).is_err());
    let mut pending = lease.clone();
    pending.core_pause_generation = None;
    assert!(validate_pause_identity(proof, &pending, Some(&pending)).is_err());
}

#[test]
fn readonly_focus_enters_folded_group_without_author_changes() {
    let (input, source, site) = frozen_fixture();
    let mut definition =
        frozen_pause_definition(&input, source, &site.source, &site.runtime_node).unwrap();
    let node = site.source.node.unwrap();
    let graph = definition
        .graphs
        .iter_mut()
        .find(|g| g.id == site.source.graph)
        .unwrap();
    let group = SystemIdGenerator.generate();
    graph.data.presentation.groups.insert(
        group,
        blueprint_editor::CollapsedGroup {
            id: group,
            title: "Paused group".into(),
            members: vec![node],
            parent: None,
            position: [0., 0.],
            size: [240., 160.],
        },
    );
    let editor = Arc::new(blueprint_editor::BlueprintEditor::from_graph_data(&graph.data).unwrap());
    let before = editor.to_graph_data().unwrap();
    let (canvas, document) = blueprint_editor_frontend::document::BlueprintDocument::new();
    document
        .views
        .sync(Some(editor.clone()), None, "Frozen".into());
    document.views.set_edit_context(None, true, false);
    let mut root = eui::VBox::new();
    root.add_child(canvas);
    let mut scene = eui::UiScene::new(root);
    scene.update(Vec2::new(900., 620.), Default::default());
    assert!(document.views.focus_node(&mut scene, node));
    assert_eq!(document.views.organization_scope(), Some(group));
    assert_eq!(editor.to_graph_data().unwrap(), before);
}

#[test]
fn rejected_navigation_without_live_authorization_keeps_author_history() {
    let (_temporary, mut app, _) = super::super::blueprint_tests::fixture();
    let (_, lease) = pause_lease();
    let before = app.project_controller.blueprint_snapshot().unwrap().clone();
    let history = app.project_controller.history_state_for_test();
    assert!(app.focus_debugger_pause(&lease).is_err());
    app.poll_debugger_pause_navigation();
    let after = app.project_controller.blueprint_snapshot().unwrap();
    assert_eq!(after.document_revision, before.document_revision);
    assert_eq!(after.project_revision, before.project_revision);
    assert_eq!(after.dirty, before.dirty);
    assert_eq!(after.author_definition, before.author_definition);
    assert_eq!(app.project_controller.history_state_for_test(), history);
    assert!(app.blueprint_navigation.debugger_pause.is_none());
}
