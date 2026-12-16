//! 共用的特效层级、属性、粒子曲线和时间轴。
pub mod collider_wire;
pub mod curve_panel;
pub mod curve_preview;
mod force_kind;
pub mod guides;
pub mod hierarchy;
pub mod inspector;
pub mod timeline;
mod transform;

pub use curve_panel::{ParticleCurveAction, ParticleCurvePanel};
pub use curve_preview::{ColorRampWidget, SizeCurveWidget};
pub use guides::build_particle_guides;
pub use hierarchy::{
    ParticleHierarchyAction, ParticleHierarchyPanel, ParticleSelection, ParticleVisibilityFilter,
};
pub use inspector::ParticleInspector;
pub use timeline::{ParticleTimelineAction, ParticleTimelineWidget};
pub use transform::ParticleTransformTarget;

#[cfg(test)]
mod tests {
    use super::inspector::NumField;
    use super::*;
    use crate::effect_author_inspector::{
        EffectAuthorDecision, EffectAuthorFrame, EffectSubmissionResult, EffectViewLease,
    };
    use cell_3d::asset::{AssetData, AssetDocument, AssetRef};
    use cell_3d::effects::{EffectAsset, EffectResourceSource};
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    use cell_project::{ProjectAuthorDocument, ProjectRevision};
    use eui::{DeclarativeUi, UiAction, UiActionKind, UiActionValue};
    use std::collections::BTreeMap;
    use std::sync::Arc;

    pub(super) fn sample_particle_asset() -> EffectAsset {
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
            "systems":[{"id":"particles","name":"ParticleSystem","enabled":true,"kind":{"type":"particle_system","definition":{"emitters": [{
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
            }]}}}],
            "surfaces": []
        }))
        .unwrap()
    }

    pub(super) fn inspector_fixture() -> (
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
    fn particle_viewport_transform_emits_one_command_on_current_baseline() {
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
        let (version, _, baseline) = inspector.spatial_edit_source().unwrap();
        let baseline = baseline.clone();
        let target = ParticleTransformTarget::selected(&baseline, inspector.selected()).unwrap();
        let mut candidate = baseline.clone();
        let mut pose = target.pose(&candidate).unwrap().0;
        pose.translation[0] = 2.;
        assert!(target.write_pose(&mut candidate, pose));
        assert_eq!(inspector.draft(), Some(&baseline));

        assert!(
            inspector
                .submit_spatial_edit(&mut ui, version, lease, &baseline)
                .unwrap()
                .is_none()
        );
        let stale = EffectViewLease {
            generation: lease.generation + 1,
            ..lease
        };
        assert!(
            inspector
                .submit_spatial_edit(&mut ui, version, stale, &candidate)
                .is_err()
        );
        let Some(EffectAuthorDecision::Apply(request)) = inspector
            .submit_spatial_edit(&mut ui, version, lease, &candidate)
            .unwrap()
        else {
            panic!("应生成一个正式特效修改请求");
        };
        assert_eq!(request.definition, candidate);
        assert!(
            request
                .semantic_request(SystemIdGenerator.generate())
                .is_ok()
        );
        assert!(
            inspector
                .submit_spatial_edit(&mut ui, version, lease, &candidate)
                .is_err()
        );
        assert_eq!(inspector.draft(), Some(&baseline));
        assert_eq!(inspector.preview_candidate().unwrap().2, &candidate);
        inspector.complete(
            &mut ui,
            version,
            lease,
            EffectSubmissionResult::Rejected("冲突".into()),
        );
        assert_eq!(inspector.preview_candidate().unwrap().2, &baseline);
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
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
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
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .bursts
                .len(),
            2
        );

        // Apply emits one command with updated emitter fields
        assert!(inspector.can_apply());
        let Some(EffectAuthorDecision::Apply(req)) = inspector.apply(&mut ui) else {
            panic!("expected Apply decision");
        };
        assert_eq!(req.definition.emitter(0).unwrap().rate_per_second, 180);
        assert_eq!(req.definition.emitter(0).unwrap().bursts.len(), 2);
        assert!(matches!(
            req.definition.emitter(0).unwrap().motion,
            cell_3d::effects::Motion::Ballistic { cone_degrees, .. } if (cone_degrees - 55.).abs() < 1e-6
        ));
        assert!(req.semantic_request(SystemIdGenerator.generate()).is_ok());
    }

    #[test]
    fn effect_inspector_accepts_fire_assets_and_cancel_restores_emitter() {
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
        assert!(inspector.can_cancel());
        assert!(inspector.cancel(&mut ui));
        assert_eq!(
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
            80
        );
        assert!(!inspector.has_unconfirmed_draft());

        // A Fire-only document uses the same inspector and draft lifecycle.
        author.document.revision += 1;
        author.document.bytes = Arc::new(
            include_bytes!("../../../../three_d/src/effects/fixtures/campfire.fx").to_vec(),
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
        assert!(inspector.preview_candidate().unwrap().2.has_fire());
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
            true,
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
    fn particle_panels_follow_the_theme_across_tree_refresh_and_hidden_sections() {
        let (mut ui, inspector, _, _) = inspector_fixture();
        let asset = sample_particle_asset();
        let (root, mut panel) = ParticleHierarchyPanel::new();
        let mut scene = eui::UiScene::from_boxed(root);
        for theme in [eui::Theme::light(), eui::Theme::dark()] {
            ui.set_theme(theme).unwrap();
            scene.set_theme(theme).unwrap();
            panel.sync(
                &mut scene,
                Some(&asset),
                &ParticleSelection::Emitter(0),
                &ParticleVisibilityFilter::default(),
                true,
            );
            scene
                .with_widget(panel.tree_id(), |w| {
                    let tree = w.as_any().downcast_ref::<eui::TreeView>().unwrap();
                    assert!(tree.style().compact_indicators);
                    assert_eq!(tree.style().text_color, theme.palette.text);
                    assert_eq!(
                        tree.style().selected_color,
                        theme.palette.selection_surface()
                    );
                    assert_eq!(tree.selected_keys(), ["emitter:core_sparks"]);
                })
                .unwrap();
            for field in [NumField::DurationTicks, NumField::EmitTx] {
                ui.runtime()
                    .scene()
                    .with_widget(inspector.number_widget(field), |widget| {
                        let input = widget.as_any().downcast_ref::<eui::InputNumber>().unwrap();
                        assert_eq!(input.style().background_color, theme.palette.field);
                        assert_eq!(input.style().text_color, theme.palette.text);
                        assert_eq!(input.style().size.y, 24.);
                    })
                    .unwrap();
            }
        }
    }

    #[test]
    fn engine_fixture_loads_into_particle_inspector_cleanly() {
        let mut ids = SystemIdGenerator;
        let mut doc = AssetDocument::decode(include_bytes!(
            "../../../../three_d/src/effects/fixtures/engine.fx"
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
        assert!(!effect.has_fire());
        let (guide_frame, _) = build_particle_guides(effect, None, &ParticleSelection::Global);
        assert!(!guide_frame.particles.is_empty());
    }

    #[test]
    fn particle_tab_resumes_local_history_only_for_unchanged_author() {
        for changed in [false, true] {
            let (mut ui, mut inspector, author, lease) = inspector_fixture();
            let mut next = author.clone();
            next.project_revision = ProjectRevision::new(3);
            if changed {
                next.document.revision += 1;
            }
            fn frame(
                source: &ProjectAuthorDocument,
                lease: EffectViewLease,
            ) -> EffectAuthorFrame<'_> {
                EffectAuthorFrame {
                    project: source.project,
                    asset: source.asset,
                    project_revision: source.project_revision,
                    lease,
                    author: Some(source),
                    writable: true,
                    pending: false,
                    unknown: false,
                    error: None,
                }
            }
            inspector.sync(&mut ui, Some(frame(&author, lease)));
            assert!(inspector.add_emitter(&mut ui));
            let mut parked = inspector.suspend_tab(&mut ui);
            inspector.sync_tab(&mut ui, None, true, &mut parked);
            assert!(inspector.draft().is_none());
            let renewed = EffectViewLease {
                generation: lease.generation + 2,
                ..lease
            };
            inspector.sync_tab(&mut ui, Some(frame(&next, renewed)), false, &mut parked);
            assert!(!inspector.can_apply());
            inspector.sync(&mut ui, Some(frame(&next, renewed)));
            assert!(parked.is_none());
            if changed {
                assert_eq!(inspector.draft().unwrap().emitter_count(), 1);
                assert!(!inspector.has_unconfirmed_draft());
                assert!(!inspector.can_undo());
                continue;
            }
            assert_eq!(inspector.selected(), &ParticleSelection::Emitter(1));
            assert!(inspector.undo(&mut ui));
            assert_eq!(inspector.draft().unwrap().emitter_count(), 1);
            assert!(inspector.redo(&mut ui));
            let Some(EffectAuthorDecision::Apply(request)) = inspector.apply(&mut ui) else {
                panic!("expected a single apply");
            };
            assert_eq!(request.lease, renewed);
            assert_eq!(request.version.project_revision, next.project_revision);
            assert_eq!(request.definition.emitter_count(), 2);
            assert!(inspector.apply(&mut ui).is_none());
        }
    }

    #[test]
    fn emitter_add_duplicate_delete_and_empty_system() {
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

        // An empty system remains a valid editing target.
        let del_btn = inspector.emit_delete_button();
        inspector.action(&mut ui, &UiAction::new(del_btn, UiActionKind::Activated));
        assert_eq!(inspector.draft().unwrap().emitter_count(), 0);
        inspector.draft().unwrap().validate_committed().unwrap();
        assert!(inspector.add_emitter(&mut ui));

        // Add a new emitter -> selected and valid
        assert!(inspector.add_emitter(&mut ui));
        assert_eq!(inspector.draft().unwrap().emitter_count(), 2);
        assert_eq!(inspector.selected(), &ParticleSelection::Emitter(1));
        assert!(inspector.draft().unwrap().validate_committed().is_ok());

        // Duplicate emitter -> unique ID and valid
        let dup_btn = inspector.emit_duplicate_button();
        inspector.action(&mut ui, &UiAction::new(dup_btn, UiActionKind::Activated));
        assert_eq!(inspector.draft().unwrap().emitter_count(), 3);
        assert_eq!(inspector.selected(), &ParticleSelection::Emitter(2));
        assert!(inspector.draft().unwrap().validate_committed().is_ok());

        // Delete the duplicated emitter
        inspector.action(&mut ui, &UiAction::new(del_btn, UiActionKind::Activated));
        assert_eq!(inspector.draft().unwrap().emitter_count(), 2);
        assert!(inspector.draft().unwrap().validate_committed().is_ok());
    }

    #[test]
    fn path_add_append_c0_bezier_edit_and_reference_delete_guard() {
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

        // Add a new path and append a 2nd C0-continuous Bezier segment
        assert!(inspector.add_path(&mut ui));
        assert_eq!(inspector.selected(), &ParticleSelection::Path(0));
        assert!(inspector.toggle_path_edit_mode(&mut ui));
        let seg_add = inspector.path_seg_add_button();
        inspector.action(&mut ui, &UiAction::new(seg_add, UiActionKind::Activated));
        assert_eq!(inspector.draft().unwrap().paths[0].segments.len(), 2);

        // Editing P0.Y of segment 1 must keep segment 0's P3.Y continuous
        let p0y = inspector.number_widget(NumField::PathP0Y);
        inspector.action(&mut ui, &UiAction::new(p0y, UiActionKind::EditStarted));
        inspector.action(
            &mut ui,
            &UiAction::new(p0y, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(1.25)),
        );
        let segs = &inspector.draft().unwrap().paths[0].segments;
        assert!((segs[0][3][1] - 1.25).abs() < 1e-9);
        assert!((segs[1][0][1] - 1.25).abs() < 1e-9);
        assert!(inspector.draft().unwrap().validate_committed().is_ok());

        // Bind emitter 0 to Motion::Path
        inspector.set_selected(&mut ui, ParticleSelection::Emitter(0));
        let motion_sel = inspector.emit_motion_select();
        let opt_gen = inspector.option_generation();
        inspector.action(
            &mut ui,
            &UiAction::new(motion_sel, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 1,
                    key: Some(eui::UiSelectionKey::Text(format!("{opt_gen}:path"))),
                },
            ),
        );
        assert!(matches!(
            inspector.draft().unwrap().emitter(0).unwrap().motion,
            cell_3d::effects::Motion::Path { .. }
        ));
        assert!(inspector.draft().unwrap().validate_committed().is_ok());

        // Referenced path cannot be deleted
        inspector.set_selected(&mut ui, ParticleSelection::Path(0));
        let path_del = inspector.path_delete_button();
        inspector.action(&mut ui, &UiAction::new(path_del, UiActionKind::Activated));
        assert_eq!(inspector.draft().unwrap().paths.len(), 1);

        // Switch emitter back to ballistic, then path can be deleted
        inspector.set_selected(&mut ui, ParticleSelection::Emitter(0));
        let opt_gen = inspector.option_generation();
        inspector.action(
            &mut ui,
            &UiAction::new(motion_sel, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(eui::UiSelectionKey::Text(format!("{opt_gen}:ballistic"))),
                },
            ),
        );
        inspector.set_selected(&mut ui, ParticleSelection::Path(0));
        inspector.action(&mut ui, &UiAction::new(path_del, UiActionKind::Activated));
        assert!(inspector.draft().unwrap().paths.is_empty());
    }

    #[test]
    fn curve_keyframes_add_edit_u_and_endpoint_protection() {
        let (mut ui, mut inspector, author, lease) = inspector_fixture();
        let (curve_root, mut curve_panel) = ParticleCurvePanel::new();
        let mount = ui.output().id("mount").unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(mount, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::DockPanel>()
                .unwrap()
                .set_bottom(eui::DockItem::with_widget(
                    curve_root,
                    eui::DockSize::Pixels(220.),
                ));
        });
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
        let sync_curves = |ui: &mut DeclarativeUi,
                           inspector: &ParticleInspector,
                           curve_panel: &mut ParticleCurvePanel| {
            curve_panel.sync(
                ui.runtime_mut().scene_mut(),
                inspector.draft(),
                inspector.selected(),
                inspector.size_key_index(),
                inspector.color_key_index(),
                inspector.is_writable(),
            );
        };
        sync_curves(&mut ui, &inspector, &mut curve_panel);

        // Endpoint u=0 cannot be removed
        let size_rm = curve_panel.size_key_remove_button();
        if let Some(act) = curve_panel.action(&UiAction::new(size_rm, UiActionKind::Activated)) {
            inspector.apply_curve_action(&mut ui, act);
        }
        assert_eq!(
            inspector
                .draft()
                .unwrap()
                .emitter(0)
                .unwrap()
                .size_over_life
                .len(),
            2
        );

        // Add an interior size keyframe at u=0.5, move it to u=0.35, then remove it
        let size_add = curve_panel.size_key_add_button();
        let act = curve_panel
            .action(&UiAction::new(size_add, UiActionKind::Activated))
            .unwrap();
        inspector.apply_curve_action(&mut ui, act);
        sync_curves(&mut ui, &inspector, &mut curve_panel);
        assert_eq!(
            inspector
                .draft()
                .unwrap()
                .emitter(0)
                .unwrap()
                .size_over_life
                .len(),
            3
        );

        let size_u = curve_panel.size_key_u_widget();
        curve_panel.action(&UiAction::new(size_u, UiActionKind::EditStarted));
        let act = curve_panel
            .action(
                &UiAction::new(size_u, UiActionKind::EditConfirmed)
                    .with_value(UiActionValue::Number(0.35)),
            )
            .unwrap();
        inspector.apply_curve_action(&mut ui, act);
        assert!(
            (inspector
                .draft()
                .unwrap()
                .emitter(0)
                .unwrap()
                .size_over_life[1]
                .u
                - 0.35)
                .abs()
                < 1e-9
        );
        assert!(inspector.draft().unwrap().validate_committed().is_ok());

        // Add an interior color keyframe too
        let color_add = curve_panel.color_key_add_button();
        let act = curve_panel
            .action(&UiAction::new(color_add, UiActionKind::Activated))
            .unwrap();
        inspector.apply_curve_action(&mut ui, act);
        assert_eq!(
            inspector
                .draft()
                .unwrap()
                .emitter(0)
                .unwrap()
                .color_over_life
                .len(),
            3
        );
        assert!(inspector.draft().unwrap().validate_committed().is_ok());

        // Remove the interior size keyframe
        let act = curve_panel
            .action(&UiAction::new(size_rm, UiActionKind::Activated))
            .unwrap();
        inspector.apply_curve_action(&mut ui, act);
        assert_eq!(
            inspector
                .draft()
                .unwrap()
                .emitter(0)
                .unwrap()
                .size_over_life
                .len(),
            2
        );
    }

    #[test]
    fn anchor_add_and_delete_guards() {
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

        // Referenced anchor 0 cannot be deleted
        inspector.set_selected(&mut ui, ParticleSelection::Anchor(0));
        let anchor_del = inspector.anchor_delete_button();
        inspector.action(&mut ui, &UiAction::new(anchor_del, UiActionKind::Activated));
        assert_eq!(inspector.draft().unwrap().anchors.len(), 1);

        // Add a 2nd anchor and delete it cleanly
        assert!(inspector.add_anchor(&mut ui));
        assert_eq!(inspector.draft().unwrap().anchors.len(), 2);
        assert_eq!(inspector.selected(), &ParticleSelection::Anchor(1));
        assert!(inspector.draft().unwrap().validate_committed().is_ok());
        inspector.action(&mut ui, &UiAction::new(anchor_del, UiActionKind::Activated));
        assert_eq!(inspector.draft().unwrap().anchors.len(), 1);
    }

    #[test]
    fn curve_preview_widgets_sync_and_select_keyframes() {
        let (mut ui, mut inspector, author, lease) = inspector_fixture();
        let (curve_root, mut curve_panel) = ParticleCurvePanel::new();
        let mount = ui.output().id("mount").unwrap();
        ui.runtime_mut().scene_mut().with_widget_mut(mount, |w| {
            w.as_any_mut()
                .downcast_mut::<eui::DockPanel>()
                .unwrap()
                .set_bottom(eui::DockItem::with_widget(
                    curve_root,
                    eui::DockSize::Pixels(220.),
                ));
        });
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
        curve_panel.sync(
            ui.runtime_mut().scene_mut(),
            inspector.draft(),
            inspector.selected(),
            inspector.size_key_index(),
            inspector.color_key_index(),
            inspector.is_writable(),
        );

        // Click keyframe 1 (u=1.0, value=0.05) in SizeCurveWidget
        let size_curve_id = curve_panel.size_curve_preview_widget();
        let act = curve_panel
            .action(
                &UiAction::new(size_curve_id, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index: 1,
                        key: None,
                    },
                ),
            )
            .unwrap();
        inspector.apply_curve_action(&mut ui, act);
        curve_panel.sync(
            ui.runtime_mut().scene_mut(),
            inspector.draft(),
            inspector.selected(),
            inspector.size_key_index(),
            inspector.color_key_index(),
            inspector.is_writable(),
        );
        let size_val_id = curve_panel.size_key_val_widget();
        let size_val = ui
            .runtime()
            .scene()
            .with_widget(size_val_id, |w| {
                w.as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value()
            })
            .unwrap();
        assert!((size_val - 0.05).abs() < 1e-6);

        // Click keyframe 1 (u=1.0, rgba=[0.5, 0.1, 0.0, 0.0]) in ColorRampWidget
        let color_ramp_id = curve_panel.color_ramp_preview_widget();
        let act = curve_panel
            .action(
                &UiAction::new(color_ramp_id, UiActionKind::SelectionChanged).with_value(
                    UiActionValue::Selection {
                        index: 1,
                        key: None,
                    },
                ),
            )
            .unwrap();
        inspector.apply_curve_action(&mut ui, act);
        curve_panel.sync(
            ui.runtime_mut().scene_mut(),
            inspector.draft(),
            inspector.selected(),
            inspector.size_key_index(),
            inspector.color_key_index(),
            inspector.is_writable(),
        );
        let color_r_id = curve_panel.color_r_widget();
        let color_r = ui
            .runtime()
            .scene()
            .with_widget(color_r_id, |w| {
                w.as_any()
                    .downcast_ref::<eui::InputNumber>()
                    .unwrap()
                    .value()
            })
            .unwrap();
        assert!((color_r - 0.5).abs() < 1e-6);
    }

    #[test]
    fn timeline_widget_syncs_tracks_and_parses_scrub_and_select_actions() {
        let asset = sample_particle_asset();
        let mut widget = ParticleTimelineWidget::new();
        let wid = eui::Widget::id(&widget);
        let vis = ParticleVisibilityFilter::default();
        widget.sync_state(Some(&asset), &ParticleSelection::Emitter(0), &vis, 0.25);

        // Scrub action
        let scrub_ui =
            UiAction::new(wid, UiActionKind::ValueChanged).with_value(UiActionValue::Number(0.625));
        assert!(matches!(
            ParticleTimelineWidget::parse_action(wid, Some(&asset), &scrub_ui),
            Some(ParticleTimelineAction::Scrub(p)) if (p - 0.625).abs() < 1e-9
        ));

        // Track selection action
        let select_ui = UiAction::new(wid, UiActionKind::SelectionChanged).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::Text("emitter:core_sparks".into())),
            },
        );
        assert_eq!(
            ParticleTimelineWidget::parse_action(wid, Some(&asset), &select_ui),
            Some(ParticleTimelineAction::Select(ParticleSelection::Emitter(
                0
            )))
        );
    }

    #[test]
    fn particle_inspector_local_undo_redo_and_diff_summary() {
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
        assert!(!inspector.can_undo());
        assert!(!inspector.can_redo());
        assert_eq!(inspector.diff_summary().as_deref(), Some("无变更"));

        // Add emitter then add path
        assert!(inspector.add_emitter(&mut ui));
        assert!(inspector.add_path(&mut ui));
        assert!(inspector.can_undo());
        assert_eq!(inspector.draft().unwrap().emitter_count(), 2);
        assert_eq!(inspector.draft().unwrap().paths.len(), 1);
        assert_eq!(
            inspector.diff_summary().as_deref(),
            Some("发射器 +1 · 路径 +1")
        );

        // Undo path -> back to 0 paths, still dirty
        assert!(inspector.undo(&mut ui));
        assert!(inspector.draft().unwrap().paths.is_empty());
        assert_eq!(inspector.draft().unwrap().emitter_count(), 2);
        assert!(inspector.can_redo());
        assert_eq!(inspector.diff_summary().as_deref(), Some("发射器 +1"));

        // Undo emitter -> back to baseline, no longer dirty
        assert!(inspector.undo(&mut ui));
        assert_eq!(inspector.draft().unwrap().emitter_count(), 1);
        assert!(!inspector.has_unconfirmed_draft());
        assert!(!inspector.can_undo());
        assert_eq!(inspector.diff_summary().as_deref(), Some("无变更"));

        // Redo emitter -> restored cleanly
        assert!(inspector.redo(&mut ui));
        assert_eq!(inspector.draft().unwrap().emitter_count(), 2);
        assert!(inspector.has_unconfirmed_draft());
    }

    #[test]
    fn numeric_drag_updates_preview_without_undo_spam_and_cancels_only_active_gesture() {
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

        let rate_id = inspector.number_widget(NumField::EmitRate);
        let gen0 = inspector.preview_candidate().unwrap().1;

        // First numeric drag: preview updates live, history stays empty until EditConfirmed
        inspector.action(&mut ui, &UiAction::new(rate_id, UiActionKind::EditStarted));
        inspector.action(
            &mut ui,
            &UiAction::new(rate_id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(120.)),
        );
        let gen1 = inspector.preview_candidate().unwrap().1;
        assert!(gen1 > gen0);
        assert_eq!(
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
            120
        );
        assert!(!inspector.can_undo());

        inspector.action(
            &mut ui,
            &UiAction::new(rate_id, UiActionKind::Incremented)
                .with_value(UiActionValue::Number(140.)),
        );
        let gen2 = inspector.preview_candidate().unwrap().1;
        assert!(gen2 > gen1);
        assert_eq!(
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
            140
        );
        assert!(!inspector.can_undo());

        inspector.action(
            &mut ui,
            &UiAction::new(rate_id, UiActionKind::EditConfirmed)
                .with_value(UiActionValue::Number(150.)),
        );
        assert_eq!(
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
            150
        );
        assert!(inspector.can_undo());

        // Second numeric drag cancelled: reverts to 150 (only active gesture rolled back)
        inspector.action(&mut ui, &UiAction::new(rate_id, UiActionKind::EditStarted));
        inspector.action(
            &mut ui,
            &UiAction::new(rate_id, UiActionKind::ValueChanged)
                .with_value(UiActionValue::Number(300.)),
        );
        assert_eq!(
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
            300
        );
        inspector.action(
            &mut ui,
            &UiAction::new(rate_id, UiActionKind::EditCancelled),
        );
        assert_eq!(
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
            150
        );

        // Single undo reverts the first confirmed edit cleanly back to baseline (80)
        assert!(inspector.undo(&mut ui));
        assert_eq!(
            inspector
                .preview_candidate()
                .unwrap()
                .2
                .emitter(0)
                .unwrap()
                .rate_per_second,
            80
        );
        assert!(!inspector.can_undo());
    }
}
