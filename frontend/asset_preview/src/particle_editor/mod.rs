//! 独立粒子资源编辑浏览器模块（归类在 `asset_preview` / AssetView 体系中）。
//! 与实时烟火编辑器（`fire_editor`）完全解耦，专注解析型粒子发射器、路径、锚点、表面与体积层。

pub mod guides;
pub mod hierarchy;
pub mod inspector;

pub use guides::build_particle_guides;
pub use hierarchy::{
    ParticleHierarchyAction, ParticleHierarchyPanel, ParticleSelection, ParticleVisibilityFilter,
};
pub use inspector::ParticleInspector;

#[cfg(test)]
mod tests {
    use super::inspector::NumField;
    use super::*;
    use crate::effect_author_inspector::{
        EffectAuthorDecision, EffectAuthorFrame, EffectViewLease,
    };
    use cell_3d::asset::{AssetData, AssetDocument, AssetRef};
    use cell_3d::effects::{EffectAsset, EffectResourceSource};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{ProjectAuthorDocument, ProjectRevision};
    use eui::{DeclarativeUi, UiAction, UiActionKind, UiActionValue};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    fn sample_particle_asset() -> EffectAsset {
        let mut ids = SystemIdGenerator;
        let tex_ref = AssetRef {
            asset: ids.generate(),
            revision: Some(ids.generate()),
        };
        serde_json::from_value(serde_json::json!({
            "name": "spark_test",
            "profile": "teaching_v1",
            "tick_rate": 120,
            "duration_ticks": 480,
            "play_mode": "periodic",
            "seed": 42,
            "resources": [{
                "id": "spark_tex",
                "kind": "texture",
                "source": tex_ref
            }],
            "anchors": [{
                "id": "origin",
                "preview_transform": {
                    "translation": [0.0, 0.0, 0.0],
                    "rotation": [0.0, 0.0, 0.0, 1.0],
                    "scale": [1.0, 1.0, 1.0]
                }
            }],
            "paths": [],
            "emitters": [{
                "id": "core_sparks",
                "anchor": "origin",
                "transform": {
                    "translation": [0.0, 0.0, 0.0],
                    "rotation": [0.0, 0.0, 0.0, 1.0],
                    "scale": [1.0, 1.0, 1.0]
                },
                "space": "anchor_local",
                "window": [0, 360],
                "rate_per_second": 80,
                "bursts": [{ "tick": 12, "count": 20 }],
                "lifetime_ticks": [40, 100],
                "motion": {
                    "kind": "ballistic",
                    "speed": [1.0, 2.5],
                    "cone_degrees": 30.0,
                    "acceleration": [0.0, -2.0, 0.0]
                },
                "output": {
                    "texture": "spark_tex",
                    "blend": "additive",
                    "intensity": 1.5
                },
                "size_over_life": [
                    { "u": 0.0, "value": 0.2 },
                    { "u": 1.0, "value": 0.05 }
                ],
                "color_over_life": [
                    { "u": 0.0, "value": [1.0, 0.9, 0.5, 1.0] },
                    { "u": 1.0, "value": [0.5, 0.1, 0.0, 0.0] }
                ]
            }],
            "surfaces": []
        }))
        .unwrap()
    }

    fn inspector_fixture() -> (
        DeclarativeUi,
        ParticleInspector,
        ProjectAuthorDocument,
        EffectViewLease,
    ) {
        let mut ids = SystemIdGenerator;
        let asset = sample_particle_asset();
        let document = AssetDocument::new(AssetData::Effect(asset));
        let author = ProjectAuthorDocument {
            project: ids.generate(),
            asset: ids.generate(),
            project_revision: ProjectRevision::new(2),
            saved_revision: Some(ids.generate()),
            document: cell_project::ProjectWorkingCopy {
                domain: "cell.effect".into(),
                revision: 5,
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
        let (root, inspector) = ParticleInspector::new();
        let mount = ui.output().id("mount").unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(mount, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::DockPanel>()
                .unwrap()
                .set_right(eui::DockItem::with_widget(
                    root,
                    eui::DockSize::Pixels(304.),
                ));
        });
        (
            ui,
            inspector,
            author,
            EffectViewLease {
                owner: eui::WidgetId::new_v4(),
                generation: 1,
            },
        )
    }

    #[test]
    fn particle_inspector_edits_emitter_rate_cone_bursts_and_applies_once() {
        let (mut ui, mut inspector, author, lease) = inspector_fixture();
        inspector.sync(
            &mut ui,
            Some(EffectAuthorFrame {
                project: author.project,
                asset: author.asset,
                project_revision: author.project_revision,
                lease,
                author: Some(&author),
                writable: true,
                pending: false,
                unknown: false,
                error: None,
            }),
        );
        assert_eq!(inspector.selected(), &ParticleSelection::Emitter(0));

        // Edit rate_per_second
        let rate_id = inspector.number_widget(NumField::EmitRate);
        inspector.action(&mut ui, &UiAction::new(rate_id, UiActionKind::EditStarted));
        inspector.action(
            &mut ui,
            &UiAction::new(rate_id, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(180.)),
        );
        assert_eq!(
            inspector.preview_candidate().unwrap().2.emitters[0].rate_per_second,
            180
        );

        // Edit cone_degrees
        let cone_id = inspector.number_widget(NumField::ConeDegrees);
        inspector.action(&mut ui, &UiAction::new(cone_id, UiActionKind::EditStarted));
        inspector.action(
            &mut ui,
            &UiAction::new(cone_id, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(55.)),
        );

        // Add a burst
        let add_btn = inspector.burst_add_button();
        inspector.action(&mut ui, &UiAction::new(add_btn, UiActionKind::Activated));
        assert_eq!(
            inspector.preview_candidate().unwrap().2.emitters[0].bursts.len(),
            2
        );

        // Apply emits one command with updated emitter fields
        let apply_btn = inspector.apply_button();
        let Some(EffectAuthorDecision::Apply(req)) =
            inspector.action(&mut ui, &UiAction::new(apply_btn, UiActionKind::Activated))
        else {
            panic!("expected Apply decision");
        };
        assert_eq!(req.definition.emitters[0].rate_per_second, 180);
        assert_eq!(req.definition.emitters[0].bursts.len(), 2);
        assert!(matches!(
            req.definition.emitters[0].motion,
            cell_3d::effects::Motion::Ballistic { cone_degrees, .. } if (cone_degrees - 55.).abs() < 1e-6
        ));
        assert!(
            req.semantic_request(SystemIdGenerator.generate())
                .is_ok()
        );
    }

    #[test]
    fn particle_inspector_ignores_live_fire_assets_and_cancel_restores_emitter() {
        let (mut ui, mut inspector, mut author, lease) = inspector_fixture();
        // Cancel restores emitter draft
        inspector.sync(
            &mut ui,
            Some(EffectAuthorFrame {
                project: author.project,
                asset: author.asset,
                project_revision: author.project_revision,
                lease,
                author: Some(&author),
                writable: true,
                pending: false,
                unknown: false,
                error: None,
            }),
        );
        let rate_id = inspector.number_widget(NumField::EmitRate);
        inspector.action(&mut ui, &UiAction::new(rate_id, UiActionKind::EditStarted));
        inspector.action(
            &mut ui,
            &UiAction::new(rate_id, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(240.)),
        );
        let cancel_btn = inspector.cancel_button();
        inspector.action(&mut ui, &UiAction::new(cancel_btn, UiActionKind::Activated));
        assert_eq!(
            inspector.preview_candidate().unwrap().2.emitters[0].rate_per_second,
            80
        );
        assert!(!inspector.has_unconfirmed_draft());

        // Switching to a live fire asset clears the particle inspector (fire is separate!)
        author.document.revision += 1;
        author.document.bytes = Arc::new(
            include_bytes!("../../../../three_d/src/effects/fixtures/campfire.celleffect").to_vec(),
        )
        .into();
        inspector.sync(
            &mut ui,
            Some(EffectAuthorFrame {
                project: author.project,
                asset: author.asset,
                project_revision: author.project_revision,
                lease,
                author: Some(&author),
                writable: true,
                pending: false,
                unknown: false,
                error: None,
            }),
        );
        assert!(inspector.preview_candidate().is_none());
    }

    #[test]
    fn visibility_filter_hides_and_solos_emitters_without_mutating_asset() {
        let asset = sample_particle_asset();
        let program = asset.compile().unwrap();
        let mut frame = program
            .evaluate(
                cell_3d::runtime::TimeSample::from_ticks(30., 0).unwrap(),
                &Default::default(),
            )
            .unwrap();
        assert!(!frame.particles.is_empty());

        let mut filter = ParticleVisibilityFilter::default();
        assert!(filter.toggle_key("emitter:core_sparks"));
        filter.filter_frame(&mut frame, &ParticleSelection::Emitter(0), &asset);
        assert!(frame.particles.is_empty());

        // Guides generate cone markers for ballistic emitters
        let (guide_frame, _) = build_particle_guides(&asset, None, &ParticleSelection::Emitter(0));
        assert!(!guide_frame.particles.is_empty());
    }

    #[test]
    fn hierarchy_panel_builds_tree_and_resolves_selection_keys() {
        let asset = sample_particle_asset();
        let (root, mut panel) = ParticleHierarchyPanel::new();
        let mut scene = eui::UiScene::from_boxed(root);
        let visibility = ParticleVisibilityFilter::default();
        panel.sync(
            &mut scene,
            Some(&asset),
            &ParticleSelection::Emitter(0),
            &visibility,
        );
        assert_eq!(
            ParticleSelection::from_key("emitter:core_sparks", &asset),
            Some(ParticleSelection::Emitter(0))
        );
        assert_eq!(
            ParticleSelection::from_key("global", &asset),
            Some(ParticleSelection::Global)
        );
    }

    #[test]
    fn engine_fixture_loads_into_particle_inspector_cleanly() {
        let mut ids = SystemIdGenerator;
        let mut doc = AssetDocument::decode(include_bytes!(
            "../../../../three_d/src/effects/fixtures/engine.celleffect"
        ))
        .unwrap();
        let AssetData::Effect(effect) = &mut doc.data else {
            panic!()
        };
        for r in &mut effect.resources {
            r.source = EffectResourceSource::Asset(AssetRef {
                asset: ids.generate(),
                revision: Some(ids.generate()),
            });
        }
        assert!(effect.fire.is_none());
        let (guide_frame, _) = build_particle_guides(effect, None, &ParticleSelection::Global);
        assert!(!guide_frame.particles.is_empty());
    }
}
