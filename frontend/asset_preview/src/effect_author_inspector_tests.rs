use super::*;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use std::sync::Arc;

fn fixture() -> (
    DeclarativeUi,
    EffectAuthorInspector,
    ProjectAuthorDocument,
    EffectViewLease,
    WidgetId,
) {
    let mut ids = SystemIdGenerator;
    let mut document = AssetDocument::decode(include_bytes!(
        "../../../three_d/src/effects/fixtures/engine.fx"
    ))
    .unwrap();
    let AssetData::Effect(effect) = &mut document.data else {
        panic!()
    };
    for resource in &mut effect.resources {
        resource.source = cell_3d::effects::EffectResourceSource::Asset(cell_3d::asset::AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        });
    }
    let author = ProjectAuthorDocument {
        project: ids.generate(),
        asset: ids.generate(),
        project_revision: ProjectRevision::new(4),
        saved_revision: Some(ids.generate()),
        document: cell_project::ProjectWorkingCopy {
            domain: "cell.effect".into(),
            revision: 7,
            bytes: Arc::new(document.encode().unwrap()).into(),
            dirty: false,
        },
        references: vec![],
    };
    let mut ui = DeclarativeUi::new_with_theme(
        "<DockPanel id=\"mount\" padding=\"0\"/>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        BTreeMap::new(),
        eui::Theme::dark(),
        eui::font::FontAtlas::default(),
    )
    .unwrap();
    let (root, view) = EffectAuthorInspector::new();
    let scroll = root.id();
    let mount = ui.output().id("mount").unwrap();
    ui.runtime_mut().scene_mut().with_widget_mut(mount, |w| {
        w.as_any_mut()
            .downcast_mut::<eui::DockPanel>()
            .unwrap()
            .set_right(eui::DockItem::with_widget(
                root,
                eui::DockSize::Pixels(290.),
            ));
    });
    (
        ui,
        view,
        author,
        EffectViewLease {
            owner: eui::WidgetId::new_v4(),
            generation: 1,
        },
        scroll,
    )
}
fn sync(
    ui: &mut DeclarativeUi,
    view: &mut EffectAuthorInspector,
    author: &ProjectAuthorDocument,
    lease: EffectViewLease,
    writable: bool,
) {
    view.sync(
        ui,
        Some(EffectAuthorFrame {
            project: author.project,
            asset: author.asset,
            project_revision: author.project_revision,
            author: Some(author),
            lease,
            writable,
            pending: false,
            unknown: false,
            error: None,
        }),
    );
}
#[test]
fn effect_form_updates_are_disposable_and_apply_keeps_exact_original_identity() {
    let (mut ui, mut view, author, lease, _) = fixture();
    let original = author.clone();
    sync(&mut ui, &mut view, &author, lease, true);
    let seed = view.numbers[7];
    view.action(&mut ui, &UiAction::new(seed, UiActionKind::EditStarted));
    for value in 100..200 {
        assert!(matches!(
            view.action(
                &mut ui,
                &UiAction::new(seed, UiActionKind::ValueChanged)
                    .with_value(UiActionValue::Number(value as f64))
            ),
            Some(EffectAuthorDecision::Updated)
        ));
    }
    view.action(
        &mut ui,
        &UiAction::new(seed, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(199.)),
    );
    assert_eq!(author, original);
    assert_eq!(view.preview_candidate().unwrap().2.seed, 199);
    assert!(
        view.has_unconfirmed_draft(),
        "autosave must wait for the frozen Draft"
    );
    let EffectAuthorDecision::Apply(request) = view
        .action(&mut ui, &UiAction::new(view.apply, UiActionKind::Activated))
        .unwrap()
    else {
        panic!("one confirmation")
    };
    assert!(
        !view.has_unconfirmed_draft(),
        "Apply freezes one submitted request and releases the interaction hint"
    );
    assert_eq!(request.version.author_revision, 7);
    assert_eq!(request.version.project_revision, author.project_revision);
    assert_eq!(
        request.original_hash,
        db::BlobId::for_bytes(&author.document.bytes)
    );
    let action = request
        .semantic_request(SystemIdGenerator.generate())
        .unwrap();
    assert_eq!(action.target, scene_editor::effect_root_ref(author.asset));
    assert_eq!(action.operation.as_str(), "effect.replace_document");
    assert_eq!(action.expected_revision, Some(7));
    assert!(
        matches!(
            view.action(&mut ui, &UiAction::new(view.apply, UiActionKind::Activated)),
            Some(EffectAuthorDecision::Updated)
        ),
        "submitted Apply cannot duplicate a command"
    );
    assert_eq!(author, original);
}

#[test]
fn fire_scrub_confirms_one_command_and_cancel_restores_the_author() {
    let (mut ui, mut view, mut author, lease, _) = fixture();
    author.document.bytes =
        Arc::new(include_bytes!("../../../three_d/src/effects/fixtures/campfire.fx").to_vec())
            .into();
    let original = author.clone();
    sync(&mut ui, &mut view, &author, lease, true);
    let buoyancy = view.fire_numbers[0];
    let action =
        |kind, value| UiAction::new(buoyancy, kind).with_value(UiActionValue::Number(value));
    let original_value = view.preview_candidate().unwrap().2.systems[0]
        .fire()
        .unwrap()
        .motion
        .buoyancy;
    view.action(&mut ui, &action(UiActionKind::EditStarted, 0.));
    view.action(&mut ui, &action(UiActionKind::ValueChanged, 5.));
    assert_eq!(
        view.preview_candidate().unwrap().2.systems[0]
            .fire()
            .unwrap()
            .motion
            .buoyancy,
        5.
    );
    view.action(&mut ui, &action(UiActionKind::EditCancelled, 0.));
    assert_eq!(
        view.preview_candidate().unwrap().2.systems[0]
            .fire()
            .unwrap()
            .motion
            .buoyancy,
        original_value
    );
    assert!(!view.has_unconfirmed_draft());
    view.action(&mut ui, &action(UiActionKind::EditStarted, 0.));
    for value in [2., 4., 6.] {
        assert!(matches!(
            view.action(&mut ui, &action(UiActionKind::ValueChanged, value)),
            Some(EffectAuthorDecision::Updated)
        ));
    }
    assert!(view.has_unconfirmed_draft());
    let Some(EffectAuthorDecision::Apply(request)) =
        view.action(&mut ui, &action(UiActionKind::EditConfirmed, 6.))
    else {
        panic!("松手应只交出一次正式命令");
    };
    assert_eq!(
        request
            .semantic_request(SystemIdGenerator.generate())
            .unwrap()
            .operation
            .as_str(),
        "effect.replace_document"
    );
    assert_eq!(
        request.definition.systems[0]
            .fire()
            .unwrap()
            .motion
            .buoyancy,
        6.
    );
    assert!(matches!(
        view.action(&mut ui, &action(UiActionKind::EditConfirmed, 6.)),
        Some(EffectAuthorDecision::Updated)
    ));
    assert_eq!(author, original);
}
#[test]
fn effect_cancel_permission_and_author_change_retire_old_drafts() {
    let (mut ui, mut view, mut author, lease, _) = fixture();
    sync(&mut ui, &mut view, &author, lease, true);
    let accepted_seed = view.draft.as_ref().unwrap().seed;
    let seed = view.numbers[7];
    let change =
        UiAction::new(seed, UiActionKind::ValueChanged).with_value(UiActionValue::Number(1234.));
    view.action(&mut ui, &UiAction::new(seed, UiActionKind::EditStarted));
    view.action(&mut ui, &change);
    view.action(
        &mut ui,
        &UiAction::new(seed, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(1234.)),
    );
    view.action(
        &mut ui,
        &UiAction::new(view.cancel, UiActionKind::Activated),
    );
    assert_eq!(view.draft.as_ref().unwrap().seed, accepted_seed);
    assert!(!view.has_unconfirmed_draft());
    assert!(!view.dirty);
    view.action(&mut ui, &UiAction::new(seed, UiActionKind::EditStarted));
    view.action(&mut ui, &change);
    view.action(
        &mut ui,
        &UiAction::new(seed, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(1234.)),
    );
    sync(&mut ui, &mut view, &author, lease, false);
    assert_eq!(view.draft.as_ref().unwrap().seed, accepted_seed);
    assert!(!view.has_unconfirmed_draft());
    assert!(!view.dirty);
    sync(&mut ui, &mut view, &author, lease, true);
    view.action(&mut ui, &UiAction::new(seed, UiActionKind::EditStarted));
    view.action(&mut ui, &change);
    view.action(
        &mut ui,
        &UiAction::new(seed, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(1234.)),
    );
    author.document.revision += 1;
    sync(&mut ui, &mut view, &author, lease, true);
    assert_eq!(view.draft.as_ref().unwrap().seed, accepted_seed);
    assert!(!view.has_unconfirmed_draft());
    assert!(!view.dirty);
}
#[test]
fn effect_unknown_result_offers_verification_without_resubmitting() {
    let (mut ui, mut view, author, lease, _) = fixture();
    sync(&mut ui, &mut view, &author, lease, true);
    let version = view.baseline.as_ref().unwrap().version;
    view.complete(
        &mut ui,
        version,
        lease,
        EffectSubmissionResult::Unknown("transport interruption".into()),
    );
    let unknown_draft = view.draft.clone();
    assert!(!view.cancel_unconfirmed_draft(&mut ui));
    assert!(view.submitted && view.unknown);
    assert_eq!(view.draft, unknown_draft);
    assert_eq!(view.baseline.as_ref().unwrap().version, version);
    assert_eq!(view.baseline.as_ref().unwrap().lease, lease);
    assert!(matches!(
        view.action(
            &mut ui,
            &UiAction::new(view.verify, UiActionKind::Activated)
        ),
        Some(EffectAuthorDecision::Verify)
    ));
    assert!(matches!(
        view.action(&mut ui, &UiAction::new(view.apply, UiActionKind::Activated)),
        Some(EffectAuthorDecision::Updated)
    ));
    assert!(view.preview_candidate().is_none());
}

#[test]
fn late_numeric_confirmation_cannot_edit_a_new_author_revision() {
    let (mut ui, mut view, mut author, lease, _) = fixture();
    sync(&mut ui, &mut view, &author, lease, true);
    let original_seed = view.draft.as_ref().unwrap().seed;
    let source = view.numbers[7];
    view.action(&mut ui, &UiAction::new(source, UiActionKind::EditStarted));
    author.document.revision += 1;
    sync(&mut ui, &mut view, &author, lease, true);
    view.action(
        &mut ui,
        &UiAction::new(source, UiActionKind::EditConfirmed).with_value(UiActionValue::Number(999.)),
    );
    assert_eq!(view.draft.as_ref().unwrap().seed, original_seed);
    assert!(!view.dirty);
}

#[test]
fn effect_form_uses_real_finite_dock_and_scroll_geometry_with_intrinsic_selects() {
    let (mut ui, mut view, author, lease, scroll) = fixture();
    sync(&mut ui, &mut view, &author, lease, true);
    for size in [math::Vec2::new(900., 460.), math::Vec2::new(560., 720.)] {
        ui.runtime_mut().update(size);
        let (viewport, range) = ui
            .runtime()
            .scene()
            .with_widget(scroll, |w| {
                let scroll = w
                    .as_any()
                    .downcast_ref::<eui::widgets::ScrollView>()
                    .unwrap();
                (scroll.viewport_rect(), scroll.vertical_scroll_range())
            })
            .unwrap();
        assert!(
            viewport.width() > 200. && viewport.width() <= 290.,
            "{viewport:?}"
        );
        assert!(
            viewport.height() <= size.y && range > 0.,
            "{viewport:?}, scroll={range}"
        );
        for control in [view.layer, view.phase, view.quality, view.numbers[0]] {
            let bounds = ui
                .runtime()
                .scene()
                .with_widget(control, |w| w.bounds())
                .unwrap();
            assert!(bounds.width() > 0. && bounds.height() > 0., "{bounds:?}");
            assert!(
                bounds.min.x >= viewport.min.x && bounds.max.x <= viewport.max.x + 0.1,
                "control must fit actual Inspector viewport: {bounds:?}, {viewport:?}"
            );
        }
    }
}
