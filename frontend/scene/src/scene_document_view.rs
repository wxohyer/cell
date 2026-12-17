//! Scene 文档的纯视口、边栏与预演控件，不拥有作者状态。
use cell_3d::document::SceneEntityId;
use cell_graphics::paint_image::ExternalImageId;
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    DeclarativeUi, Theme, WidgetDescriptor, WidgetExt, WidgetFactoryRegistry, WidgetId,
    WidgetLayoutCapability, WidgetLayoutDescriptor, WidgetRef,
};
use eui_components::ImageViewport;
use scene_editor::SceneResourceSnapshot;
use std::{cell::RefCell, rc::Rc, sync::Arc};

use crate::{scene_display, scene_interaction, scene_preview::ScenePreview};

thread_local! {
    static DOCUMENT_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "document", 2, include_str!("../ui/document.eui.xml"),
        include_str!("../ui/document.eui.css"),
    ).expect("valid Scene document template");
}

#[derive(Clone, Copy, Debug)]
/// 一份 Scene 文档的视口、工具、显示及播放控件身份，用于跨区域协调。
pub struct SceneCanvasIds {
    pub viewport: WidgetId,
    pub create_menu: WidgetId,
    pub display_panel: WidgetId,
    pub scene_menu: WidgetId,
    pub view_menu: WidgetId,
    pub preview_tray: WidgetId,
    pub axis_dock: WidgetId,
    pub display_toggle: WidgetId,
    pub display_reset: WidgetId,
    pub import_button: WidgetId,
    pub write_buttons: [WidgetId; 4],
    pub navigation: WidgetId,
    pub timeline: WidgetId,
    pub time_label: WidgetId,
    pub playback_speed: WidgetId,
    pub playback_loop: WidgetId,
}

/// 创建文档视图时交付的根 Widget、模板、图像和控件句柄，交由 Host 挂载。
pub struct SceneViewParts {
    pub root: WidgetRef,
    pub image: ExternalImageId,
    pub document_template: TemplateInstance,
    pub ids: SceneCanvasIds,
    pub commands: Vec<(WidgetId, &'static str)>,
    pub display_controls: scene_display::DisplayControls,
}

/// 一份已挂载 Scene 文档的保留视图状态。Host 拥有 Tab 和 ProjectSession；
/// 前端只拥有展示投影与交互草稿。
pub struct SceneDocumentView {
    pub image: ExternalImageId,
    pub ids: SceneCanvasIds,
    pub commands: Vec<(WidgetId, &'static str)>,
    pub document_template: TemplateInstance,
    pub preview: ScenePreview,
    pub display_controls: scene_display::DisplayControls,
    pub snapshot: Option<Arc<SceneResourceSnapshot>>,
}

impl SceneDocumentView {
    pub fn new_with_theme(theme: &Theme) -> (WidgetRef, Self) {
        let mut preview = ScenePreview::default();
        preview.set_fire_view_options(render::fire_scene::FireViewOptions::interactive());
        preview.set_theme(theme);
        let mut display = cell_3d::display::DisplayRequest::preset(
            cell_3d::display::DisplayPreset::EditPreview,
            cell_3d::display::ViewPurpose::SceneEdit,
        );
        display.lighting = cell_3d::display::LightingSource::StudioLights;
        preview
            .set_display_request(display)
            .expect("default Scene studio preview must be valid");
        let SceneViewParts {
            root,
            image,
            document_template,
            ids,
            commands,
            display_controls,
        } = SceneViewParts::new_with_theme(theme);
        (
            root,
            Self {
                image,
                ids,
                commands,
                document_template,
                preview,
                display_controls,
                snapshot: None,
            },
        )
    }

    pub fn sync(&mut self, ui: &mut DeclarativeUi, frame: SceneViewFrame<'_>) {
        sync_scene_document_view(
            ui,
            &mut self.preview,
            &mut self.snapshot,
            &self.commands,
            frame,
        );
    }

    pub fn template_outputs_mut(&mut self) -> [&mut eui::BuildOutput; 2] {
        [
            self.document_template.output_mut(),
            self.display_controls.output_mut(),
        ]
    }

    pub fn command_for(&self, action: &eui::UiAction) -> Option<&'static str> {
        (action.kind == eui::UiActionKind::Activated)
            .then(|| {
                self.commands
                    .iter()
                    .find(|(id, command)| {
                        *id == action.source
                            && self
                                .document_template
                                .command_for(*id)
                                .is_some_and(|declared| declared == *command)
                    })
                    .map(|(_, command)| *command)
            })
            .flatten()
    }

    pub fn layout_command(ids: SceneCanvasIds, ui: &mut DeclarativeUi, command: &str) -> bool {
        use eui::{WidgetVisibility::*, layout::Visibility};

        let (target, close, peer) = match command {
            "scene-menu-scene" => (ids.scene_menu, false, Some(ids.view_menu)),
            "scene-menu-view" => (ids.view_menu, false, Some(ids.scene_menu)),
            "scene-menu-preview" => (ids.preview_tray, false, None),
            "scene-axis-toggle" => (ids.axis_dock, false, Some(ids.display_panel)),
            "scene-display-toggle" => (ids.display_panel, false, Some(ids.axis_dock)),
            "scene-display-reset" => (ids.display_panel, true, None),
            _ => return false,
        };
        let scene = ui.runtime_mut().scene_mut();
        if let Some(peer) = peer {
            scene.with_widget_mut(peer, |w| {
                w.as_any_mut()
                    .downcast_mut::<Visibility>()
                    .unwrap()
                    .set_visibility(Collapsed);
            });
        }
        scene.with_widget_mut(target, |w| {
            let panel = w.as_any_mut().downcast_mut::<Visibility>().unwrap();
            panel.set_visibility(if close || panel.visibility().is_visible() {
                Collapsed
            } else {
                Visible
            });
        });
        true
    }

    pub fn cancel_view_interaction(&mut self) {
        self.preview.interaction.cancel();
    }
}

/// Host 提供的只读授权帧；前端持有其展示投影和交互租约，
/// 不拥有 ProjectSession 状态。
pub struct SceneViewFrame<'a> {
    pub active: bool,
    pub current: Option<&'a SceneResourceSnapshot>,
    pub selected: Option<SceneEntityId>,
    pub busy: bool,
    pub writable: bool,
    pub preview_blocked: bool,
    pub has_error: bool,
}

pub fn sync_scene_document_view(
    ui: &mut DeclarativeUi,
    preview: &mut ScenePreview,
    snapshot: &mut Option<Arc<SceneResourceSnapshot>>,
    commands: &[(WidgetId, &'static str)],
    frame: SceneViewFrame<'_>,
) {
    preview.set_theme(&ui.theme());
    if let Some(current) = frame.current
        && snapshot.as_ref().is_none_or(|old| {
            old.project_revision != current.project_revision
                || old.author_revision != current.author_revision
                || old.demand != current.demand
                || old.residency_generation != current.residency_generation
        })
    {
        preview.accept_snapshot(current);
        *snapshot = Some(Arc::new(current.clone()));
    }
    if let Some((button, _)) = commands
        .iter()
        .find(|(_, command)| *command == "scene-next-clip")
    {
        let name = snapshot.as_ref().and_then(|snapshot| {
            preview.ensure_first_animation(snapshot).ok()?;
            preview.animation_name(snapshot)
        });
        let label = name.map_or_else(|| "片段：无".to_owned(), |name| format!("片段：{name}"));
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(*button, |widget| {
                let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                button.set_label(label);
                button.set_enabled(name.is_some());
            });
    }
    let owner = if frame.active
        && frame.writable
        && !frame.preview_blocked
        && ((!frame.busy && !frame.has_error)
            || (frame.busy && preview.interaction.has_submission()))
    {
        snapshot
            .as_ref()
            .zip(frame.selected)
            .map(|(snapshot, entity)| scene_interaction::Lease::new(snapshot, entity))
    } else {
        None
    };
    preview.selected = if frame.active && !frame.preview_blocked {
        frame.selected
    } else {
        None
    };
    if !frame.active && frame.busy && preview.interaction.has_submission() {
        // 切换作者表面只取消未结束手势；
        // 已提交结果保持可见、可消费，直到权威快照到达。
        preview.interaction.cancel_unconfirmed_draft();
    } else {
        preview.interaction.configure_frame(owner, frame.busy);
    }
    let current_tool = preview.interaction.tool();
    for (tool, name, label) in [
        (crate::scene_gizmo::Tool::Move, "scene-tool-move", "平移"),
        (
            crate::scene_gizmo::Tool::Rotate,
            "scene-tool-rotate",
            "旋转",
        ),
        (crate::scene_gizmo::Tool::Scale, "scene-tool-scale", "缩放"),
        (
            crate::scene_gizmo::Tool::Universal,
            "scene-tool-universal",
            "通用变换",
        ),
    ] {
        if let Some((id, _)) = commands.iter().find(|(_, cmd)| *cmd == name) {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*id, |w| {
                    let button = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                    button.set_label(if tool == current_tool {
                        format!("✓ {label}")
                    } else {
                        label.into()
                    });
                    button.set_enabled(
                        frame.active
                            && frame.writable
                            && !frame.preview_blocked
                            && !frame.has_error,
                    );
                });
        }
    }
    for (command, label) in [
        (
            "scene-space-toggle",
            format!("坐标系：{}", preview.interaction.space().label()),
        ),
        (
            "scene-pivot-cycle",
            format!("枢轴：{}", preview.interaction.pivot().label()),
        ),
        (
            "scene-snap-toggle",
            if preview.interaction.snap().enabled {
                "吸附：开".to_owned()
            } else {
                "吸附：关".to_owned()
            },
        ),
    ] {
        if let Some((button, _)) = commands.iter().find(|(_, cmd)| *cmd == command) {
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*button, |widget| {
                    let button = widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                    button.set_label(label);
                    button.set_enabled(frame.active);
                });
        }
    }
}

impl SceneViewParts {
    pub fn new() -> Self {
        Self::new_with_theme(&Theme::default())
    }

    pub fn new_with_theme(theme: &Theme) -> Self {
        let image = ExternalImageId::new();
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)
            .expect("Scene document factories");
        let viewport_descriptor = WidgetDescriptor::custom("SceneViewport");
        factories
            .register_composite_descriptor(viewport_descriptor, move |_, _, _| {
                let mut viewport = ImageViewport::new(image);
                viewport.set_blender_navigation(true);
                viewport.set_emit_transform_keys(true);
                viewport.set_emit_gestures(true);
                viewport.set_secondary_policy(
                    eui_components::ImageViewportSecondaryPolicy::ContextMenuShiftPan,
                );
                Ok(Box::new(viewport))
            })
            .expect("Scene viewport factory");
        factories
            .register_composite_descriptor(
                WidgetDescriptor::custom("SceneCreateMenu"),
                |_, _, _| Ok(Box::new(crate::scene_create_menu::SceneCreateMenu::new())),
            )
            .expect("Scene creation menu factory");
        let navigation_theme = *theme;
        factories
            .register_composite_descriptor(
                WidgetDescriptor::custom("SceneNavigation"),
                move |_, _, _| {
                    Ok(Box::new(eui_components::ViewNavigation::with_axis_palette(
                        crate::scene_tools::navigation_model(
                            &render::three_d::OrbitCamera::default(),
                        ),
                        &navigation_theme,
                        |theme| {
                            let palette = scene_view::viewport_palette(theme);
                            [palette.axis_x, palette.axis_y, palette.axis_z]
                        },
                    )))
                },
            )
            .expect("Scene navigation factory");
        let display_result = Rc::new(RefCell::new(None));
        let display_capture = display_result.clone();
        let display_theme = *theme;
        factories
            .register_composite_descriptor(
                WidgetDescriptor::custom("SceneDisplay"),
                move |_, _, _| {
                    let (panel, controls) =
                        scene_display::DisplayControls::new_with_theme(&display_theme);
                    *display_capture.borrow_mut() = Some(controls);
                    Ok(panel)
                },
            )
            .expect("Scene display factory");
        for tag in [
            "SceneViewport",
            "SceneCreateMenu",
            "SceneNavigation",
            "SceneDisplay",
        ] {
            factories
                .register_layout_descriptor(
                    tag,
                    WidgetLayoutDescriptor {
                        capability: WidgetLayoutCapability::Slot,
                        participation: Some(eui::LayoutParticipation::Flow),
                        ..Default::default()
                    },
                )
                .expect("Scene document leaf layout");
        }
        let mut document_template = DOCUMENT_TEMPLATE.with(|template| {
            template
                .instantiate(&factories, theme)
                .expect("Scene document build")
        });
        let mut commands = Vec::new();
        for command in [
            "scene-import",
            "scene-import-cancel",
            "scene-create",
            "scene-place",
            "scene-fit",
            "scene-space-toggle",
            "scene-pivot-cycle",
            "scene-snap-toggle",
            "scene-display-fast",
            "scene-display-preview",
            "scene-refresh",
            "scene-delete",
            "scene-save",
            "scene-next-clip",
            "scene-play",
            "scene-pause",
            "scene-step",
            "scene-step-back",
            "scene-stop",
            "resource-import",
            "effect-bindings",
            "scene-display-toggle",
            "scene-display-reset",
            "scene-menu-scene",
            "scene-menu-view",
            "scene-menu-preview",
            "scene-axis-toggle",
            "scene-focus",
            "scene-tool-move",
            "scene-tool-rotate",
            "scene-tool-scale",
            "scene-tool-universal",
            "scene-view-camera",
        ] {
            let id = document_template
                .id(command)
                .expect("declared Scene command");
            assert_eq!(document_template.command_for(id), Some(command));
            commands.push((id, command));
        }
        let id = |name| document_template.id(name).expect("declared Scene widget");
        let ids = SceneCanvasIds {
            viewport: id("scene-viewport"),
            create_menu: id("scene-create-menu"),
            scene_menu: id("scene-menu-scene-body"),
            view_menu: id("scene-menu-view-body"),
            preview_tray: id("scene-menu-preview-body"),
            axis_dock: id("scene-axis-dock"),
            display_panel: id("scene-display-dock"),
            display_toggle: id("scene-display-toggle"),
            display_reset: id("scene-display-reset"),
            import_button: id("scene-import"),
            write_buttons: ["scene-create", "scene-place", "scene-delete", "scene-save"].map(id),
            navigation: id("scene-navigation"),
            timeline: id("scene-timeline"),
            time_label: id("scene-time-label"),
            playback_speed: id("scene-playback-speed"),
            playback_loop: id("scene-playback-loop"),
        };
        let root = document_template.take_root();
        let display_controls = display_result
            .borrow_mut()
            .take()
            .expect("Scene display controls");
        Self {
            root,
            image,
            document_template,
            ids,
            commands,
            display_controls,
        }
    }
}

impl Default for SceneViewParts {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_scene_chrome_does_not_cover_the_canvas() {
        use eui::WidgetVisibility::Collapsed;
        let view = SceneViewParts::new();
        let mut scene = eui::UiScene::from_boxed(view.root);
        let size = math::Vec2::new(640., 480.);
        let frame = scene.update(size, Default::default());
        assert!(!frame.mesh.indices.is_empty());
        let canvas = scene
            .with_widget(view.ids.viewport, |w| w.bounds())
            .unwrap();
        assert_eq!(canvas.width(), size.x);
        assert_eq!(canvas.max.y, size.y);
        assert!(canvas.min.y > 0. && canvas.min.y < 56., "{canvas:?}");
        for id in [
            view.ids.scene_menu,
            view.ids.view_menu,
            view.ids.axis_dock,
            view.ids.display_panel,
            view.ids.preview_tray,
        ] {
            assert_eq!(scene.with_widget(id, |w| w.visibility()), Some(Collapsed));
        }
    }

    #[test]
    fn each_scene_document_owns_distinct_tool_ids() {
        let first = SceneViewParts::new();
        let second = SceneViewParts::new();
        assert_ne!(first.root.id(), second.root.id());
        assert_ne!(first.ids.viewport, second.ids.viewport);
        assert_ne!(first.ids.preview_tray, second.ids.preview_tray);
        assert_eq!(first.commands.len(), 33);
        for (id, command) in [
            (first.ids.display_toggle, "scene-display-toggle"),
            (first.ids.display_reset, "scene-display-reset"),
        ] {
            assert!(first.commands.contains(&(id, command)));
            assert!(!second.commands.iter().any(|(button, _)| *button == id));
        }
        for command in [
            "scene-tool-move",
            "scene-tool-rotate",
            "scene-view-camera",
            "scene-axis-toggle",
        ] {
            let id = first.document_template.id(command).unwrap();
            assert_eq!(first.document_template.command_for(id), Some(command));
            assert!(first.commands.contains(&(id, command)));
        }
        for id in first.ids.write_buttons {
            assert!(first.commands.iter().any(|(button, _)| *button == id));
            assert!(!second.commands.iter().any(|(button, _)| *button == id));
        }
    }

    #[test]
    fn mounted_scene_documents_route_only_their_own_commands() {
        let (_, first) = SceneDocumentView::new_with_theme(&Theme::dark());
        let (_, second) = SceneDocumentView::new_with_theme(&Theme::dark());
        for (id, command) in [
            (first.ids.import_button, "scene-import"),
            (first.ids.display_toggle, "scene-display-toggle"),
            (first.ids.display_reset, "scene-display-reset"),
        ] {
            let action = eui::UiAction::new(id, eui::UiActionKind::Activated);
            assert_eq!(first.command_for(&action), Some(command));
            assert_eq!(second.command_for(&action), None);
        }
        assert!(
            first.document_template.id("effect-enable").is_none(),
            "retired format upgrades have no live Widget or command"
        );
        assert!(
            !first
                .commands
                .iter()
                .any(|(_, command)| *command == "effect-enable")
        );
        for current in ["resource-import", "effect-bindings"] {
            let id = first
                .document_template
                .id(current)
                .expect("current Effect capability remains mounted");
            let action = eui::UiAction::new(id, eui::UiActionKind::Activated);
            assert_eq!(first.command_for(&action), Some(current));
            assert_eq!(second.command_for(&action), None);
        }
        for current in [
            "scene-space-toggle",
            "scene-pivot-cycle",
            "scene-snap-toggle",
        ] {
            let id = first
                .document_template
                .id(current)
                .expect("transform mode toolbar command remains mounted");
            let action = eui::UiAction::new(id, eui::UiActionKind::Activated);
            assert_eq!(first.command_for(&action), Some(current));
            assert_eq!(second.command_for(&action), None);
        }
        assert_ne!(first.ids.viewport, second.ids.viewport);
        assert_ne!(first.ids.preview_tray, second.ids.preview_tray);
    }

    #[test]
    fn sync_updates_space_pivot_and_snap_toolbar_labels() {
        let (root, mut doc) = SceneDocumentView::new_with_theme(&Theme::dark());
        let root_slot = Rc::new(RefCell::new(Some(root)));
        let mut factories = WidgetFactoryRegistry::new();
        let mut descriptor = WidgetDescriptor::custom("SceneDocHost");
        descriptor.child_policy = eui::WidgetChildPolicy::None;
        factories
            .register_composite_descriptor(descriptor, move |_, _, _| {
                Ok(root_slot.borrow_mut().take().unwrap())
            })
            .unwrap();
        let mut ui = DeclarativeUi::new_with_theme(
            "<SceneDocHost/>",
            "",
            &factories,
            Default::default(),
            Theme::dark(),
            eui::font::FontAtlas::default(),
        )
        .unwrap();
        let label_of = |ui: &DeclarativeUi, doc: &SceneDocumentView, cmd: &str| {
            let id = doc
                .commands
                .iter()
                .find(|(_, c)| *c == cmd)
                .map(|(id, _)| *id)
                .unwrap();
            ui.runtime()
                .scene()
                .with_widget(id, |w| {
                    let b = w.as_any().downcast_ref::<eui::Button>().unwrap();
                    (b.label().to_owned(), b.is_enabled())
                })
                .unwrap()
        };
        let make_frame = |active| SceneViewFrame {
            active,
            current: None,
            selected: None,
            busy: false,
            writable: true,
            preview_blocked: false,
            has_error: false,
        };
        SceneDocumentView::layout_command(doc.ids, &mut ui, "scene-menu-view");
        doc.sync(&mut ui, make_frame(true));
        assert_eq!(
            label_of(&ui, &doc, "scene-space-toggle"),
            ("坐标系：局部".into(), true)
        );
        assert_eq!(
            label_of(&ui, &doc, "scene-pivot-cycle"),
            ("枢轴：中位点".into(), true)
        );
        assert_eq!(
            label_of(&ui, &doc, "scene-snap-toggle"),
            ("吸附：关".into(), true)
        );

        doc.preview.interaction.toggle_space();
        doc.preview.interaction.cycle_pivot();
        doc.preview.interaction.toggle_snap();
        ui.set_theme(Theme::light()).unwrap();
        doc.sync(&mut ui, make_frame(false));
        assert!(!doc.preview.set_theme(&Theme::light()));
        assert_eq!(
            label_of(&ui, &doc, "scene-space-toggle"),
            ("坐标系：世界".into(), false)
        );
        assert_eq!(
            label_of(&ui, &doc, "scene-pivot-cycle"),
            ("枢轴：活动对象".into(), false)
        );
        assert_eq!(
            label_of(&ui, &doc, "scene-snap-toggle"),
            ("吸附：开".into(), false)
        );
    }
}
