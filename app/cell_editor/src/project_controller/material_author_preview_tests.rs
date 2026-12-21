//! Actual controller/Project fixtures; no independent author authority.
use super::*;
#[test]
fn retired_source_read_keeps_pending_slot_until_receipt() {
    let mut state = MaterialAuthorPreviewState::default();
    let context = state.read.begin(cell_storage::OperationPriority::Normal);
    state.reset();
    assert!(context.cancellation.is_cancelled());
    assert!(state.read.is_cancelled());
}

use super::super::tests::material_author_tests::fixture;
use asset_preview::material_inspector::{MaterialApplyRequest, MaterialAuthorVersion};
use cell_3d::asset::{AssetData, AssetDocument};

fn wait_source(controller: &mut ProjectController, asset: AssetId) -> Arc<MaterialPreviewInput> {
    let deadline = Instant::now() + Duration::from_secs(15);
    let mut retired = 0;
    let mut updated = 0;
    loop {
        controller.request_material_author(Some(asset));
        controller.request_author_material_preview(asset);
        if let Some(result) = controller.poll_async() {
            retired += usize::from(result.status.contains("退休材质"));
            updated += usize::from(result.status.contains("完整作者来源已更新"));
        }
        if let Some(input) = controller.author_material_preview_input(asset) {
            return input;
        }
        assert!(
            controller.author_material_preview_error(asset).is_none(),
            "{:?}",
            controller.author_material_preview_error(asset)
        );
        assert!(
            Instant::now() < deadline,
            "author source timeout: author={} read={} pending={} candidate={} install={} error={:?} root={} gate={} cancelled={} model={} recipe={} retired={} updated={} legacy={}",
            controller.cached_material_author(asset).is_some(),
            controller.previews.author_material_previews.read_in_flight(),
            controller.previews.author_material_previews.pending.is_some(),
            controller.previews.author_material_previews.input.is_some(),
            controller.previews.author_material_previews.awaiting_validation,
            controller.author_material_preview_error(asset),
            controller.has_pending_operation(),
            controller.read_metadata_admitted(ReadLane::AuthorMaterial),
            controller.previews.author_material_previews.read.is_cancelled(),
            controller.previews.model_previews.is_pending(),
            controller.previews.recipe_previews.is_pending(),
            retired,
            updated,
            controller.previews.material_previews.debug_state(),
        );
        std::thread::yield_now();
    }
}
#[test]
fn full_author_source_and_32_scalar_polls_reuse_same_owner_without_reads_or_transactions() {
    let (_dir, mut controller, asset) = fixture("MaterialSourceHost");
    controller.request_material_preview(asset, None);
    let before = controller
        .session
        .as_ref()
        .unwrap()
        .history_state()
        .unwrap();
    let input = wait_source(&mut controller, asset);
    let MaterialPreviewSource::Author(source) = &input.source else {
        panic!("saved cannot masquerade as author")
    };
    assert_eq!(source.key().asset, asset);
    assert!(
        source.key().author_revision
            == controller
                .cached_material_author(asset)
                .unwrap()
                .document
                .revision
    );
    let cache = controller.resource_cache.stats();
    for _ in 0..32 {
        controller.request_author_material_preview(asset);
        controller.poll_async();
        let same = controller.author_material_preview_input(asset).unwrap();
        assert!(Arc::ptr_eq(&input, &same));
        assert!(!controller.previews.material_previews.read_in_flight());
        assert!(!controller.previews.author_material_previews.read_in_flight());
    }
    assert_eq!(controller.resource_cache.stats(), cache);
    assert_eq!(
        controller
            .session
            .as_ref()
            .unwrap()
            .history_state()
            .unwrap(),
        before
    );
}
#[test]
fn confirmed_author_change_retires_source_and_never_relabels_as_saved() {
    let (_dir, mut controller, asset) = fixture("MaterialSourceChanged");
    controller.request_material_preview(asset, None);
    let old = wait_source(&mut controller, asset);
    let old_key = match &old.source {
        MaterialPreviewSource::Author(s) => s.key().clone(),
        _ => panic!(),
    };
    let author = controller.cached_material_author(asset).unwrap();
    let AssetData::Material(material) = AssetDocument::decode(&author.document.bytes).unwrap().data
    else {
        panic!()
    };
    let mut parameters = material.model.base_parameters().unwrap();
    parameters.roughness = 0.234;
    let request = MaterialApplyRequest {
        version: MaterialAuthorVersion {
            project: author.project,
            asset,
            project_revision: author.project_revision,
            author_revision: author.document.revision,
        },
        target: scene_editor::ThreeDResourceAdapter::material_root_ref(asset),
        parameters,
    };
    let initial = controller.apply_material_author(request);
    super::super::tests::drain_scene_tasks(&mut controller, initial);
    assert!(controller.author_material_preview_input(asset).is_none());
    let next = wait_source(&mut controller, asset);
    assert!(!Arc::ptr_eq(&old, &next));
    let MaterialPreviewSource::Author(source) = &next.source else {
        panic!()
    };
    assert_ne!(source.key(), &old_key);
    assert!(source.key().dirty);
    assert_eq!(
        source.material().model.base_parameters().unwrap().roughness,
        0.234
    );
}
#[test]
fn inactive_material_wanted_never_resurrects_under_recipe_or_other_view() {
    let (_dir, mut controller, asset) = fixture("MaterialSourceRetired");
    controller.request_material_preview(asset, None);
    wait_source(&mut controller, asset);
    controller.workbench.active_document = None;
    controller.request_material_author(None);
    controller.refresh_author_material_preview();
    assert!(controller.previews.author_material_previews.wanted.is_none());
    assert!(controller.previews.author_material_previews.input.is_none());
    for _ in 0..32 {
        controller.poll_async();
        assert!(!controller.previews.author_material_previews.read_in_flight());
    }
}

#[test]
fn selected_model_is_same_pr_geometry_and_selection_change_retires_whole_input() {
    let (_dir, mut controller, asset) = fixture("MaterialSourceModel");
    let model = controller
        .current_catalog()
        .unwrap()
        .assets
        .values()
        .find(|entry| entry.kind == AssetKind::Model)
        .unwrap()
        .id;
    controller.request_material_preview(asset, Some(model));
    let with_model = wait_source(&mut controller, asset);
    let snapshot = with_model.model.as_ref().unwrap();
    assert_eq!(snapshot.root.asset, model);
    assert_eq!(snapshot.project, with_model.source.project());
    assert_eq!(
        snapshot.project_revision,
        with_model.source.project_revision()
    );
    assert_eq!(
        snapshot.demand,
        cell_3d::display::ResourceDemand::GEOMETRY_ONLY
    );
    let current = controller.current_catalog().unwrap().assets[&model].current_revision;
    assert_eq!(current, Some(snapshot.root.revision));
    controller.request_material_preview(asset, None);
    assert!(controller.author_material_preview_input(asset).is_none());
    let primitive = wait_source(&mut controller, asset);
    assert!(primitive.model.is_none());
    assert!(!Arc::ptr_eq(&primitive, &with_model));
}

#[test]
fn same_versions_with_foreign_cache_or_session_generation_are_not_authorized() {
    let (_dir, mut controller, asset) = fixture("MaterialSourceOwners");
    let input = wait_source(&mut controller, asset);
    let generation = controller.session_binding_generation;
    controller.session_binding_generation += 1;
    assert!(controller.author_material_preview_input(asset).is_none());
    controller.session_binding_generation = generation;
    assert!(Arc::ptr_eq(
        &input,
        &controller.author_material_preview_input(asset).unwrap()
    ));
    let original = controller.resource_cache.clone();
    controller.resource_cache =
        Arc::new(editor_resources::resource_cache::ResourceCache::default());
    assert!(controller.author_material_preview_input(asset).is_none());
    controller.resource_cache = original;
    assert!(Arc::ptr_eq(
        &input,
        &controller.author_material_preview_input(asset).unwrap()
    ));
    // Hold every version/body/selection field unchanged while replacing only
    // the frozen Session owner. Numeric identities do not authorize an alias.
    let (_other_dir, other) = super::super::tests::controller_fixture("MaterialSourceForeignOwner");
    let original_owner = controller
        .previews.author_material_previews
        .key
        .as_ref()
        .unwrap()
        .session
        .clone();
    controller
        .previews.author_material_previews
        .key
        .as_mut()
        .unwrap()
        .session = weak_session(other.session.as_ref().unwrap());
    assert!(controller.author_material_preview_input(asset).is_none());
    controller
        .previews.author_material_previews
        .key
        .as_mut()
        .unwrap()
        .session = original_owner;
    assert!(Arc::ptr_eq(
        &input,
        &controller.author_material_preview_input(asset).unwrap()
    ));
}

#[test]
fn view_retirement_cancels_pending_source_and_drains_receipt_without_installing() {
    let (_dir, mut controller, asset) = fixture("MaterialSourcePendingRetired");
    // Author metadata is ready in the production fixture; dispatch only the
    // complete-source worker and retire its view before polling its receipt.
    assert!(controller.request_author_material_preview(asset));
    assert!(controller.previews.author_material_previews.read_in_flight());
    controller.workbench.active_document = None;
    controller.request_material_author(None);
    controller.refresh_author_material_preview();
    assert!(controller.previews.author_material_previews.read.is_cancelled());
    let deadline = Instant::now() + Duration::from_secs(15);
    while controller.previews.author_material_previews.read_in_flight() {
        controller.poll_async();
        assert!(
            Instant::now() < deadline,
            "cancelled source receipt timeout"
        );
        std::thread::yield_now();
    }
    assert!(controller.previews.author_material_previews.input.is_none());
    assert!(controller.previews.author_material_previews.wanted.is_none());
    assert!(controller.author_material_preview_input(asset).is_none());
}

#[test]
fn full_author_busy_past_old_budget_remains_recoverable() {
    let (_dir, mut controller, asset) = fixture("MaterialLongResourceBusy");
    let key = controller.author_material_preview_intent(asset).unwrap();
    controller.previews.author_material_previews.wanted = Some(asset);
    controller.previews.author_material_previews.key = Some(key.clone());
    controller.previews.author_material_previews.retries = 32;
    controller.previews.author_material_previews.pending = Some(key.clone());
    controller
        .previews.author_material_previews
        .read
        .begin(cell_storage::OperationPriority::Normal);
    let session = controller.session.clone().unwrap();
    let cache = controller.resource_cache.clone();
    controller
        .previews.author_material_previews
        .tasks
        .dispatch(move || async move {
            Reply {
                key,
                session,
                cache,
                parameters: false,
                result: Err(ProjectSessionPortError::new(
                    ProjectSessionErrorCode::Busy,
                    "read author document",
                    "another operation owns the resource session",
                )),
            }
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if controller.poll_author_material_preview().is_some() {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(
        controller.author_material_preview_error(asset).is_none(),
        "resource Busy must remain recoverable without a manual retry: {:?}",
        controller.author_material_preview_error(asset)
    );
    controller.previews.author_material_previews.reset();
}
