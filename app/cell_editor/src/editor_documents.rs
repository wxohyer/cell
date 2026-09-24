//! Real document views in the shared Workbench grid. ProjectSession owns all edits.
#[path = "scene_display.rs"]
mod scene_display;
use crate::{
    blueprint_surface::BlueprintViews,
    editor_registry::EditorKind,
    project_controller::{ProjectController, ProjectControllerOutcome},
    scene_preview::ScenePreview,
    ui_author_view::UiAuthorViews,
};
use cell_3d::document::SceneEntityId;
use cell_3d::projection::ProjectedEntityId;
use cell_graphics::paint_image::ExternalImageId;
use db::{AssetId, ProjectId};
use eui::{
    DeclarativeUi, TabView, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget,
    WidgetId, WidgetRef,
};
use eui_components::{
    ImageViewport, ImageViewportAction, ViewportIntent, WorkbenchView, WorkbenchViewGrid,
};
use math::Vec2;
use std::{collections::BTreeMap, sync::Arc};

#[cfg(test)]
#[path = "editor_document_clock_tests.rs"]
mod clock_tests;

struct Record {
    asset: AssetId,
    root: WidgetId,
    surface: Surface,
}
#[derive(Clone, Copy, Debug)]
pub struct SceneCanvasIds {
    pub viewport: WidgetId,
    pub tools: WidgetId,
    pub import_button: WidgetId,
    pub write_buttons: [WidgetId; 4],
    pub transform_tools: WidgetId,
    pub navigation: WidgetId,
    pub timeline: WidgetId,
    pub time_label: WidgetId,
    pub playback_speed: WidgetId,
    pub playback_loop: WidgetId,
}

enum Surface {
    Effect(crate::effect_document::EffectDocument),
    Material(crate::material_document::MaterialDocument),
    Model(crate::model_document::ModelDocument),
    Prefab(asset_preview::prefab_document::PrefabDocument),
    Scene {
        image: ExternalImageId,
        ids: SceneCanvasIds,
        commands: Vec<(WidgetId, &'static str)>,
        toolbar: WidgetId,
        preview: ScenePreview,
        display_controls: scene_display::DisplayControls,
        snapshot: Option<Arc<scene_editor::SceneResourceSnapshot>>,
    },
    Ui {
        views: UiAuthorViews,
        revision: Option<u64>,
    },
    Blueprint {
        views: BlueprintViews,
        commands: Vec<(WidgetId, &'static str)>,
        status: WidgetId,
        toolbar: WidgetId,
    },
    Asset {
        canvas: WidgetId,
        commands: Vec<(WidgetId, &'static str)>,
        toolbar: WidgetId,
    },
}
pub struct EditorDocuments {
    /// The real editor grid; retained name avoids changing unrelated application IDs.
    pub tabs: WidgetId,
    project: Option<ProjectId>,
    active: Option<String>,
    /// One disposable image tab. Pinning is owned by the controller's document view session.
    preview_image: Option<String>,
    records: BTreeMap<String, Record>,
    material_images: std::collections::BTreeSet<ExternalImageId>,
    scene_camera_inertia_active: bool,
    effect_bindings: Option<crate::effect_binding_dialog::EffectBindingDialog>,
}
impl EditorDocuments {
    pub fn new(tabs: WidgetId) -> Self {
        Self {
            tabs,
            project: None,
            active: None,
            preview_image: None,
            records: BTreeMap::new(),
            material_images: Default::default(),
            scene_camera_inertia_active: false,
            effect_bindings: None,
        }
    }

    pub fn set_effect_modal(&mut self, modal: WidgetId) {
        let mut dialog = crate::effect_binding_dialog::EffectBindingDialog::new().1;
        dialog.modal = modal;
        self.effect_bindings = Some(dialog);
    }
    pub fn sync(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        preview_blocked: bool,
    ) {
        if let Some(dialog) = &mut self.effect_bindings {
            dialog.sync(ui, controller);
        }
        let project = controller.current_project_id();
        if self.project != project {
            let keys: Vec<_> = self.records.keys().cloned().collect();
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.tabs, |widget| {
                    let grid = widget
                        .as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap();
                    for key in keys {
                        grid.close_view(&key);
                    }
                });
            self.records.clear();
            self.active = None;
            self.preview_image = None;
            self.scene_camera_inertia_active = false;
            self.project = project;
        }
        let (Some(project), Ok(catalog)) = (project, controller.document_catalog()) else {
            return;
        };
        let obsolete: Vec<_> = self
            .records
            .iter()
            .filter(|(_, record)| !catalog.iter().any(|(id, _, _)| *id == record.asset))
            .map(|(key, _)| key.clone())
            .collect();
        let active_removed = controller.active_document().is_some_and(|(asset, _)| {
            obsolete.iter().any(|key| {
                self.records
                    .get(key)
                    .is_some_and(|record| record.asset == asset)
            })
        });
        for key in obsolete {
            if let Some(record) = self.records.remove(&key) {
                controller.close_document(record.asset);
            }
            if self.preview_image.as_ref() == Some(&key) {
                self.preview_image = None;
            }
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut(self.tabs, |w| {
                    w.as_any_mut()
                        .downcast_mut::<WorkbenchViewGrid>()
                        .unwrap()
                        .close_view(&key);
                });
        }
        if active_removed {
            // Prune the whole batch before choosing: the Grid may first select another
            // deleted tab. Activate its final surviving neighbor through the normal domain
            // path so image reads and editor snapshots follow the visible document.
            let next = ui
                .runtime()
                .scene()
                .with_widget(self.tabs, |widget| {
                    let state = widget
                        .as_any()
                        .downcast_ref::<WorkbenchViewGrid>()
                        .unwrap()
                        .snapshot();
                    state
                        .groups
                        .iter()
                        .find(|group| Some(&group.key) == state.active_group.as_ref())
                        .and_then(|group| group.active_view.clone())
                        .or_else(|| {
                            state
                                .groups
                                .iter()
                                .find_map(|group| group.active_view.clone())
                        })
                })
                .flatten();
            if let Some(record) = next.as_ref().and_then(|key| self.records.get(key))
                && catalog.iter().any(|(asset, _, _)| *asset == record.asset)
            {
                controller.open_document(project, record.asset);
            }
        }
        if self.preview_image.as_ref().is_some_and(|key| {
            self.records.get(key).is_none_or(|record| {
                !matches!(
                    record.surface,
                    Surface::Asset { .. }
                        | Surface::Model(_)
                        | Surface::Prefab(_)
                        | Surface::Effect(_)
                ) || controller.image_document_is_pinned(record.asset)
            })
        }) {
            self.preview_image = None;
        }
        let active = controller.active_document().and_then(|(asset, kind)| {
            catalog
                .iter()
                .any(|(id, _, _)| *id == asset)
                .then_some((asset, kind))
        });
        let active_key = active.map(|(asset, _)| format!("{project}/{asset}"));
        let changed_active = self.active != active_key;
        if let Some((asset, kind)) = active {
            let key = active_key.as_ref().unwrap();
            if !self.records.contains_key(key) {
                let (content, surface): (WidgetRef, Surface) = match kind {
                    EditorKind::Effect => {
                        let (content, document) = crate::effect_document::EffectDocument::new();
                        (content, Surface::Effect(document))
                    }
                    EditorKind::Model => {
                        let (content, document) = crate::model_document::ModelDocument::new();
                        (content, Surface::Model(document))
                    }
                    EditorKind::Prefab => {
                        let (content, document) =
                            asset_preview::prefab_document::PrefabDocument::new();
                        (content, Surface::Prefab(document))
                    }
                    EditorKind::Material => {
                        let (content, document) = crate::material_document::MaterialDocument::new();
                        (content, Surface::Material(document))
                    }
                    EditorKind::Scene => {
                        let image = ExternalImageId::new();
                        let mut viewport = ImageViewport::new(image);
                        viewport.set_emit_gestures(true);
                        let mut toolbar = eui::WrapBox::new();
                        toolbar.set_spacing(Vec2::new(4., 4.));
                        toolbar.set_padding(Vec2::new(4., 4.));
                        let mut commands = Vec::new();
                        for (label, command, icon) in [
                            ("导入模型", "scene-import", "cell/resources/model"),
                            ("取消导入", "scene-import-cancel", "cell/actions/close"),
                            ("创建实体", "scene-create", "cell/actions/add"),
                            ("放置 Prefab", "scene-place", "cell/resources/prefab"),
                            ("适应场景", "scene-fit", "cell/editor/axis"),
                            (
                                "Edit Fast",
                                "scene-display-fast",
                                "cell/navigation/layout-grid",
                            ),
                            (
                                "Edit Preview",
                                "scene-display-preview",
                                "cell/resources/material",
                            ),
                            ("刷新", "scene-refresh", "cell/navigation/refresh"),
                            ("删除选中", "scene-delete", "cell/actions/trash"),
                            ("保存场景", "scene-save", "cell/actions/save"),
                            ("片段：无", "scene-next-clip", "cell/actions/step-over"),
                            ("播放动画", "scene-play", "cell/actions/play"),
                            ("暂停动画", "scene-pause", "cell/actions/pause"),
                            ("后一帧", "scene-step", "cell/actions/step-over"),
                            ("前一帧", "scene-step-back", "cell/actions/step-over"),
                            ("停止", "scene-stop", "cell/actions/stop"),
                            ("导入特效", "effect-import", "cell/actions/add"),
                            ("升级特效格式", "effect-enable", "cell/navigation/refresh"),
                            ("特效绑定", "effect-bindings", "cell/resources/model"),
                        ] {
                            let button = crate::editor_toolbar::button(label, icon);
                            commands.push((button.id(), command));
                            toolbar.push(button);
                        }
                        let mut timeline = eui::Slider::new(0., 1.);
                        timeline.style_mut().preferred_size = Vec2::new(180., 28.);
                        let timeline_id = timeline.id();
                        toolbar.push(timeline);
                        let mut time_label = eui::Label::new("0.000 s · 60fps");
                        time_label.style_mut().font_size = 11.;
                        let time_label_id = time_label.id();
                        toolbar.push(time_label);
                        let mut speed = eui::Select::from_options(
                            [("0.25", "0.25×"), ("0.5", "0.5×"), ("1", "1×"), ("2", "2×")]
                                .into_iter()
                                .map(|(k, l)| eui::SelectOption::new(k, l))
                                .collect(),
                        );
                        speed.set_value(Some("1"));
                        speed.style_mut().size = Vec2::new(72., 28.);
                        let playback_speed = speed.id();
                        toolbar.push(speed);
                        let mut looping = eui::Checkbox::new("循环");
                        looping.set_checked(true);
                        let playback_loop = looping.id();
                        toolbar.push(looping);
                        let viewport_id = viewport.id();
                        let reset =
                            crate::editor_toolbar::button("重置位置", "cell/navigation/refresh");
                        commands.push((reset.id(), "scene-tools-reset"));
                        toolbar.push(reset);
                        let toolbar = eui_components::EditToolbar::new(Box::new(toolbar));
                        let toolbar_id = toolbar.id();
                        let mut tools = eui_components::ViewportTools::new(
                            Box::new(viewport),
                            Box::new(toolbar),
                        )
                        .expect("valid scene tools");
                        let transform_tools =
                            crate::scene_tools::add_strips(&mut tools, &mut commands);
                        let navigation = eui_components::ViewNavigation::new(
                            crate::scene_tools::navigation_model(
                                &render::three_d::OrbitCamera::default(),
                            ),
                        );
                        let navigation = tools
                            .add_anchored_tool(
                                Box::new(navigation),
                                crate::scene_tools::fixed_slot(Vec2::splat(104.), true, 14.),
                            )
                            .expect("valid navigation region");
                        let (display_panel, display_controls) =
                            scene_display::DisplayControls::new();
                        let mut display_slot =
                            crate::scene_tools::fixed_slot(Vec2::new(296., 28.), true, 132.);
                        display_slot.item.size.height = eui::layout::LayoutLength::Auto;
                        let mut display_host = eui_components::EditToolbar::new(display_panel);
                        display_host.set_width(296.);
                        tools
                            .add_anchored_tool(Box::new(display_host), display_slot)
                            .expect("display settings region");
                        let ids = SceneCanvasIds {
                            viewport: viewport_id,
                            tools: tools.id(),
                            import_button: commands[0].0,
                            write_buttons: [
                                "scene-create",
                                "scene-place",
                                "scene-delete",
                                "scene-save",
                            ]
                            .map(|name| {
                                commands
                                    .iter()
                                    .find(|(_, command)| *command == name)
                                    .expect("scene write command is registered")
                                    .0
                            }),
                            transform_tools,
                            navigation,
                            timeline: timeline_id,
                            time_label: time_label_id,
                            playback_speed,
                            playback_loop,
                        };
                        (
                            Box::new(tools),
                            Surface::Scene {
                                image,
                                ids,
                                commands,
                                toolbar: toolbar_id,
                                preview: ScenePreview::default(),
                                display_controls,
                                snapshot: None,
                            },
                        )
                    }
                    EditorKind::Ui => {
                        let views = UiAuthorViews::new();
                        views.set_resources(
                            ui.runtime().scene().font_atlas(),
                            ui.runtime().scene().image_atlas(),
                        );
                        (
                            Box::new(
                                eui_components::ViewportTools::new(
                                    views.canvas_widget(),
                                    views.canvas_toolbar_widget(),
                                )
                                .expect("UI toolbar"),
                            ),
                            Surface::Ui {
                                views,
                                revision: None,
                            },
                        )
                    }
                    EditorKind::Blueprint => {
                        let views = BlueprintViews::new();
                        let mut toolbar = eui::WrapBox::new();
                        toolbar.set_spacing(Vec2::new(4., 4.));
                        toolbar.set_padding(Vec2::new(4., 4.));
                        let mut commands = Vec::new();
                        for (label, command, icon) in [
                            ("保存", "blueprint-save", "cell/actions/save"),
                            ("撤销", "blueprint-undo", "cell/actions/undo"),
                            ("重做", "blueprint-redo", "cell/actions/redo"),
                            ("执行", "blueprint-run", "cell/actions/play"),
                            ("终止", "blueprint-stop", "cell/actions/stop"),
                            ("适应视图", "blueprint-fit", "cell/editor/axis"),
                        ] {
                            let mut button = crate::editor_toolbar::button(label, icon);
                            let style = button.style_mut();
                            style.font_size = 11.;
                            commands.push((button.id(), command));
                            toolbar.push(button);
                        }
                        let status = eui::Label::new("未运行");
                        let status_id = status.id();
                        toolbar.push(status);
                        let toolbar = eui_components::EditToolbar::new(Box::new(toolbar));
                        let toolbar_id = toolbar.id();
                        let tools = eui_components::ViewportTools::new(
                            views.canvas_widget(),
                            Box::new(toolbar),
                        )
                        .expect("Blueprint toolbar");
                        (
                            Box::new(tools),
                            Surface::Blueprint {
                                views,
                                commands,
                                status: status_id,
                                toolbar: toolbar_id,
                            },
                        )
                    }
                    EditorKind::Asset => {
                        let canvas = crate::image_preview::ImagePreviewCanvas::new();
                        let canvas_id = canvas.id();
                        let mut toolbar = eui::WrapBox::new();
                        toolbar.set_spacing(Vec2::new(4., 4.));
                        toolbar.set_padding(Vec2::new(4., 4.));
                        let mut commands = Vec::new();
                        for (label, command, icon) in [
                            ("适应视图", "image-fit", "cell/navigation/fit-view"),
                            ("原始尺寸", "image-zoom-reset", "cell/navigation/refresh"),
                            ("缩小", "image-zoom-out", "cell/navigation/zoom-out"),
                            ("放大", "image-zoom-in", "cell/navigation/zoom-in"),
                            ("向左旋转", "image-rotate-left", "cell/actions/undo"),
                            ("向右旋转", "image-rotate-right", "cell/actions/redo"),
                            ("背景", "image-background", "cell/navigation/layout-grid"),
                        ] {
                            let button = crate::editor_toolbar::button(label, icon);
                            commands.push((button.id(), command));
                            toolbar.push(button);
                        }
                        let toolbar = eui_components::EditToolbar::new(Box::new(toolbar));
                        let toolbar_id = toolbar.id();
                        let tools =
                            eui_components::ViewportTools::new(Box::new(canvas), Box::new(toolbar))
                                .expect("image preview toolbar");
                        (
                            Box::new(tools),
                            Surface::Asset {
                                canvas: canvas_id,
                                commands,
                                toolbar: toolbar_id,
                            },
                        )
                    }
                };
                let root = content.id();
                let title = catalog
                    .iter()
                    .find(|(id, _, _)| *id == asset)
                    .unwrap()
                    .1
                    .clone();
                let icon = match kind {
                    EditorKind::Ui => cell_icons::builtin::resources::UI_SCENE,
                    EditorKind::Blueprint => cell_icons::builtin::resources::BLUEPRINT_SCENE,
                    EditorKind::Asset => cell_icons::builtin::resources::PROJECT_IDENTITY_THUMBNAIL,
                    EditorKind::Material => cell_icons::builtin::resources::MATERIAL,
                    EditorKind::Model => cell_icons::builtin::resources::MODEL,
                    _ => cell_icons::builtin::resources::SCENE_3D,
                };
                let inserted = ui
                    .runtime_mut()
                    .scene_mut()
                    .with_widget_mut(self.tabs, |widget| {
                        let grid = widget
                            .as_any_mut()
                            .downcast_mut::<WorkbenchViewGrid>()
                            .unwrap();
                        let state = grid.snapshot();
                        let group = state
                            .active_group
                            .or_else(|| state.groups.first().map(|g| g.key.clone()))
                            .unwrap_or_else(|| "main".into());
                        if grid.group_count() == 0 {
                            grid.add_group(&group);
                        }
                        grid.add_view(
                            &group,
                            WorkbenchView::new(key, title, content)
                                .with_icon(icon)
                                .closable(true),
                        )
                    })
                    .unwrap_or(false);
                if inserted {
                    self.records.insert(
                        key.clone(),
                        Record {
                            asset,
                            root,
                            surface,
                        },
                    );
                }
            }
        }
        if let Some((
            asset,
            EditorKind::Asset | EditorKind::Model | EditorKind::Prefab | EditorKind::Effect,
        )) = active
            && !controller.image_document_is_pinned(asset)
            && let Some(key) = active_key
                .as_ref()
                .filter(|key| self.records.contains_key(*key))
        {
            if changed_active
                && let Some(previous) = self.preview_image.take().filter(|previous| previous != key)
            {
                // Insert the new view first, preserving an otherwise empty split group.
                // Dropping both the record and real widget also releases its raster Arcs.
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut(self.tabs, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<WorkbenchViewGrid>()
                            .unwrap()
                            .close_view(&previous);
                    });
                if let Some(record) = self.records.remove(&previous) {
                    controller.close_document(record.asset);
                }
            }
            self.preview_image = Some(key.clone());
        }
        // Only an actual domain activation changes Grid focus; synchronization must not undo dragging.
        self.active = active_key.clone();
        let preview_image = self.preview_image.clone();
        let theme = ui.runtime().scene().theme().clone();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.tabs, |widget| {
                let grid = widget
                    .as_any_mut()
                    .downcast_mut::<WorkbenchViewGrid>()
                    .unwrap();
                if changed_active {
                    if let Some(key) = &active_key {
                        if let Some(group) = grid
                            .snapshot()
                            .groups
                            .iter()
                            .find(|g| g.view_order.contains(key))
                        {
                            grid.set_active_view(&group.key, key);
                        }
                    }
                }
                grid.visit_all_children_mut(&mut |child| {
                    if let Some(tabs) = child.as_any_mut().downcast_mut::<TabView>() {
                        let mut style =
                            eui_components::WorkbenchViewGridStyle::from_theme(&theme).tabs;
                        style.tab_max_width = Some(200.);
                        style.tab_min_width = 100.;
                        if *tabs.style() != style {
                            tabs.set_style(style);
                        }
                        for page in tabs.pages_mut() {
                            if let Some((_, title, _)) = catalog.iter().find(|(id, _, _)| {
                                page.key() == Some(format!("{project}/{id}").as_str())
                            }) {
                                let title = if page.key() == preview_image.as_deref() {
                                    format!("{title} · 预览")
                                } else {
                                    title.clone()
                                };
                                if page.title() != title {
                                    page.set_title(title);
                                }
                            }
                        }
                    }
                });
            });
        let writable = controller.has_project_write_access();
        let busy = controller.has_pending_operation();
        if !active.is_some_and(|(_, kind)| kind == EditorKind::Material) {
            controller.clear_material_preview();
        }
        let binding_read = self
            .effect_bindings
            .as_ref()
            .is_some_and(|d| d.is_open() && d.wants_preview_read());
        if !binding_read
            && !active.is_some_and(|(_, kind)| {
                matches!(
                    kind,
                    EditorKind::Model | EditorKind::Effect | EditorKind::Prefab
                )
            })
        {
            controller.clear_model_preview();
        }
        for (key, record) in &mut self.records {
            match &mut record.surface {
                Surface::Effect(document) => document.sync(
                    ui,
                    controller,
                    record.asset,
                    Some(key) == active_key.as_ref(),
                ),
                Surface::Model(document) => document.sync(
                    ui,
                    controller,
                    record.asset,
                    Some(key) == active_key.as_ref(),
                ),
                Surface::Prefab(document) => document.sync(
                    ui,
                    controller,
                    record.asset,
                    Some(key) == active_key.as_ref(),
                ),
                Surface::Material(document) => {
                    document.sync(
                        ui,
                        controller,
                        record.asset,
                        Some(key) == active_key.as_ref(),
                    );
                }
                Surface::Scene {
                    snapshot,
                    preview,
                    ids,
                    commands,
                    ..
                } => {
                    let active = Some(key) == active_key.as_ref();
                    let busy = controller.has_pending_author_operation();
                    let writable = controller.scene_write_access();
                    if let Some(current) = controller
                        .scene_snapshot()
                        .filter(|s| active && s.project == project && s.scene_asset == record.asset)
                    {
                        if snapshot.as_ref().is_none_or(|old| {
                            old.project_revision != current.project_revision
                                || old.author_revision != current.author_revision
                                || old.demand != current.demand
                                || old.residency_generation != current.residency_generation
                        }) {
                            preview.accept_snapshot(current);
                            *snapshot = Some(Arc::new(current.clone()));
                        }
                    }
                    if let Some((button, _)) = commands
                        .iter()
                        .find(|(_, command)| *command == "scene-next-clip")
                    {
                        let name = snapshot.as_ref().and_then(|snapshot| {
                            preview.ensure_first_animation(snapshot).ok()?;
                            preview.animation_name(snapshot)
                        });
                        let label = name
                            .map_or_else(|| "片段：无".to_owned(), |name| format!("片段：{name}"));
                        ui.runtime_mut()
                            .scene_mut()
                            .with_widget_mut_preserving_structure(*button, |widget| {
                                let button =
                                    widget.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                                button.set_label(label);
                                button.set_enabled(name.is_some());
                            });
                    }
                    let owner = if active
                        && writable
                        && !preview_blocked
                        && ((!busy && controller.scene_error().is_none())
                            || (busy && preview.interaction.has_submission()))
                    {
                        snapshot
                            .as_ref()
                            .zip(controller.scene_selected_entity())
                            .map(|(s, e)| crate::scene_interaction::Lease::new(s, e))
                    } else {
                        None
                    };
                    preview.selected = if active && !preview_blocked {
                        controller.scene_selected_entity()
                    } else {
                        None
                    };
                    preview.interaction.configure_frame(owner, busy);
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(ids.transform_tools, |w| {
                            w.as_any_mut()
                                .downcast_mut::<crate::scene_tools::SceneToolStrip>()
                                .unwrap()
                                .set_transform_state(
                                    !busy && owner.is_some(),
                                    preview.interaction.tool(),
                                );
                        });
                }
                Surface::Ui { views, revision } => {
                    views.set_read_only(!writable || Some(key) != active_key.as_ref());
                    views.set_busy(busy);
                    if Some(key) == active_key.as_ref() {
                        if let Some(snapshot) = controller
                            .ui_snapshot()
                            .filter(|s| s.project == project && s.asset == record.asset)
                        {
                            if *revision != Some(snapshot.document_revision) {
                                let patched = controller.ui_font_receipt().is_some_and(|receipt| {
                                    receipt.project == project
                                        && receipt.asset == record.asset
                                        && *revision == Some(receipt.before_revision)
                                        && snapshot.document_revision == receipt.after_revision
                                        && snapshot.project_revision == receipt.project_revision
                                        && views.apply_font_receipt(receipt)
                                });
                                if !patched {
                                    views.set_document(
                                        snapshot.document.clone().map(Arc::new),
                                        snapshot.document_revision,
                                    );
                                }
                                *revision = Some(snapshot.document_revision);
                            }
                            views.set_selections(
                                controller.ui_selected_node(),
                                controller.ui_selected_nodes().to_vec(),
                            );
                        }
                        views.set_error(controller.ui_error().map(str::to_owned));
                    }
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
                Surface::Blueprint { views, .. } => {
                    views.set_applied_receipt(controller.blueprint_applied_receipt());
                    let writable = controller.scene_write_access();
                    let active = Some(key) == active_key.as_ref();
                    views.set_edit_context(
                        if active {
                            controller.blueprint_edit_context()
                        } else {
                            None
                        },
                        !writable || !active,
                        busy,
                    );
                    if let Some(snapshot) = controller
                        .blueprint_snapshot()
                        .filter(|s| active && s.project == project && s.asset == record.asset)
                    {
                        views.sync_author_snapshot(
                            snapshot.document.clone(),
                            crate::blueprint_actions::BlueprintEditContext {
                                project: snapshot.project,
                                asset: snapshot.asset,
                                project_revision: snapshot.project_revision,
                                document_revision: snapshot.document_revision,
                            },
                            controller.blueprint_selected_node(),
                            controller.blueprint_status(),
                        );
                        views.set_selections(
                            &controller.blueprint_selected_nodes(),
                            controller.blueprint_selected_node(),
                        );
                    }
                    views.invalidate_changed_views(ui.runtime_mut().scene_mut());
                }
                Surface::Asset { canvas, .. } => {
                    let preview = controller.image_preview(record.asset).cloned();
                    let error = controller
                        .image_preview_error(record.asset)
                        .map(str::to_owned);
                    ui.runtime_mut()
                        .scene_mut()
                        .with_widget_mut_preserving_structure(*canvas, |widget| {
                            let canvas = widget
                                .as_any_mut()
                                .downcast_mut::<crate::image_preview::ImagePreviewCanvas>()
                                .unwrap();
                            if let Some(preview) = preview {
                                canvas.set_preview(preview);
                            } else if let Some(error) = error {
                                canvas.set_error(error);
                            } else {
                                canvas.set_loading();
                            }
                        });
                }
            }
        }
        self.sync_scene_playback_widgets(ui);
        self.sync_scene_display_widgets(ui);
    }

    pub(crate) fn preview_inspector_submission(
        &mut self,
        lease: crate::scene_interaction::Lease,
        value: cell_3d::document::SceneTransform,
    ) {
        if self.project != Some(lease.project) {
            return;
        }
        for record in self.records.values_mut() {
            if record.asset == lease.asset
                && let Surface::Scene {
                    preview,
                    snapshot: Some(snapshot),
                    ..
                } = &mut record.surface
                && crate::scene_interaction::Lease::new(snapshot, lease.entity) == lease
                && snapshot.scene.entities.contains_key(&lease.entity)
            {
                preview.interaction.submit_inspector_transform(lease, value);
            }
        }
    }

    /// Payload completion updates render input only, not widget identities or capabilities.
    pub(crate) fn sync_scene_residency(&mut self, controller: &ProjectController) {
        let Some(current) = controller.scene_snapshot() else {
            return;
        };
        if self.project != Some(current.project) {
            return;
        }
        for record in self.records.values_mut() {
            if record.asset == current.scene_asset
                && let Surface::Scene {
                    preview, snapshot, ..
                } = &mut record.surface
                && snapshot.as_ref().is_some_and(|old| {
                    old.project_revision == current.project_revision
                        && old.author_revision == current.author_revision
                        && (old.residency_generation != current.residency_generation
                            || old.demand != current.demand)
                })
            {
                preview.accept_snapshot(current);
                *snapshot = Some(Arc::new(current.clone()));
            }
        }
    }

    pub fn sync_blueprint_toolbar(
        &self,
        ui: &mut DeclarativeUi,
        controller: &ProjectController,
        run: &crate::blueprint_runtime::BlueprintRunState,
    ) {
        for record in self.records.values() {
            let Surface::Blueprint {
                commands, status, ..
            } = &record.surface
            else {
                continue;
            };
            let active = controller
                .active_document()
                .is_some_and(|(id, _)| id == record.asset);
            let ready = active
                && controller.blueprint_snapshot().is_some()
                && !controller.has_pending_operation();
            for &(id, command) in commands {
                let enabled = match command {
                    "blueprint-fit" => true,
                    "blueprint-run" => ready && !run.is_running(),
                    "blueprint-stop" => active && run.is_running(),
                    "blueprint-save" => {
                        ready
                            && controller.can_modify_project()
                            && controller.blueprint_snapshot().is_some_and(|s| s.dirty)
                    }
                    "blueprint-undo" => {
                        ready && controller.can_modify_project() && controller.can_undo()
                    }
                    "blueprint-redo" => {
                        ready && controller.can_modify_project() && controller.can_redo()
                    }
                    _ => false,
                };
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(id, |w| {
                        let button = w.as_any_mut().downcast_mut::<eui::Button>().unwrap();
                        if button.is_enabled() != enabled {
                            button.set_enabled(enabled);
                        }
                    });
            }
            let text = if active && !run.status().is_empty() {
                run.status().to_owned()
            } else {
                "未运行".into()
            };
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(*status, |w| {
                    w.as_any_mut()
                        .downcast_mut::<eui::Label>()
                        .unwrap()
                        .set_text(text);
                });
        }
    }

    pub fn active_ui_views(&self) -> Option<UiAuthorViews> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Ui { views, .. } => Some(views.clone()),
            _ => None,
        }
    }
    pub fn active_blueprint_views(&self) -> Option<BlueprintViews> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Blueprint { views, .. } => Some(views.clone()),
            _ => None,
        }
    }
    pub(crate) fn active_scene_observer(&self) -> Option<render::three_d::OrbitCamera> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene { preview, .. } => Some(preview.orbit),
            _ => None,
        }
    }
    /// View preference only. The caller forwards returned demand to the disposable resource loader.
    pub(crate) fn active_scene_display_demand(&self) -> Option<cell_3d::display::ResourceDemand> {
        let Surface::Scene { preview, .. } = &self.records.get(self.active.as_ref()?)?.surface
        else {
            return None;
        };
        preview.resolved_display_plan().ok().map(|plan| plan.demand)
    }

    pub(crate) fn set_scene_display_preset(
        &mut self,
        preset: cell_3d::display::DisplayPreset,
    ) -> Option<cell_3d::display::ResourceDemand> {
        let Surface::Scene { preview, .. } =
            &mut self.records.get_mut(self.active.as_ref()?)?.surface
        else {
            return None;
        };
        preview
            .set_display_request(cell_3d::display::DisplayRequest::preset(
                preset,
                cell_3d::display::ViewPurpose::SceneEdit,
            ))
            .ok()?;
        Some(preview.resolved_display_plan().ok()?.demand)
    }
    /// Display preferences never issue author Commands. The caller forwards only a changed
    /// resource demand to the existing disposable loader and requests a repaint.
    pub(crate) fn scene_display_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<cell_3d::display::ResourceDemand, String>> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        let Surface::Scene {
            preview,
            display_controls,
            ..
        } = &mut record.surface
        else {
            return None;
        };
        let intent = display_controls.action(action)?;
        let result = intent
            .and_then(|intent| intent.apply(preview.display_request()))
            .and_then(|request| {
                preview.set_display_request(request)?;
                Ok(preview.resolved_display_plan()?.demand)
            });
        self.sync_scene_display_widgets(ui);
        Some(result)
    }
    pub(crate) fn sync_scene_display_widgets(&self, ui: &mut DeclarativeUi) {
        for record in self.records.values() {
            if let Surface::Scene {
                preview,
                display_controls,
                ..
            } = &record.surface
            {
                display_controls.sync(
                    ui,
                    preview.display_request(),
                    preview.display_shadow_status(),
                    preview.display_preparing(),
                );
            }
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_display_ids_for_test(&self) -> Option<BTreeMap<&'static str, WidgetId>> {
        let Surface::Scene {
            display_controls, ..
        } = &self.records.get(self.active.as_ref()?)?.surface
        else {
            return None;
        };
        Some(display_controls.test_ids().into_iter().collect())
    }
    #[cfg(test)]
    pub(crate) fn scene_display_request_for_test(
        &self,
    ) -> Option<cell_3d::display::DisplayRequest> {
        let Surface::Scene { preview, .. } = &self.records.get(self.active.as_ref()?)?.surface
        else {
            return None;
        };
        Some(preview.display_request())
    }
    pub fn active_scene_ids(&self) -> Option<SceneCanvasIds> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene { ids, .. } => Some(*ids),
            _ => None,
        }
    }
    #[allow(dead_code)]
    pub fn active_scene_viewport(&self) -> Option<WidgetId> {
        self.active_scene_ids().map(|ids| ids.viewport)
    }
    pub fn command_for(&self, action: &UiAction) -> Option<(AssetId, &'static str)> {
        if action.kind != UiActionKind::Activated {
            return None;
        }
        self.records
            .values()
            .find_map(|record| match &record.surface {
                Surface::Scene { commands, .. }
                | Surface::Blueprint { commands, .. }
                | Surface::Asset { commands, .. } => commands
                    .iter()
                    .find(|(id, _)| *id == action.source)
                    .map(|(_, command)| (record.asset, *command)),
                Surface::Material(document) => document
                    .external_command(action)
                    .map(|command| (record.asset, command)),
                _ => None,
            })
    }

    pub fn material_feedback_pending(&self) -> bool {
        self.records.values().any(|record| match &record.surface {
            Surface::Material(document) => document.feedback_pending(),
            Surface::Model(document) => document.feedback_pending(),
            Surface::Effect(document) => document.feedback_pending(),
            Surface::Prefab(document) => document.feedback_pending(),
            Surface::Scene { preview, .. } => preview.feedback_pending(),
            _ => false,
        })
    }

    pub fn model_animation_active(&self) -> bool {
        self.records.values().any(|record| match &record.surface {
            Surface::Model(d) => d.is_playing(),
            Surface::Effect(d) => d.is_playing(),
            Surface::Prefab(d) => d.is_playing(),
            _ => false,
        })
    }

    pub fn tick_model_animations(&mut self, ui: &mut DeclarativeUi, dt: f32) {
        for record in self.records.values_mut() {
            if let Surface::Model(document) = &mut record.surface {
                document.tick(ui, dt);
            }
            if let Surface::Effect(document) = &mut record.surface {
                document.tick(ui, dt);
            }
            if let Surface::Prefab(document) = &mut record.surface {
                document.tick(ui, dt);
            }
        }
    }

    #[cfg(test)]
    pub fn model_preview_ready(&self, asset: AssetId) -> bool {
        self.records.values().any(|record| {
            record.asset == asset
                && matches!(&record.surface, Surface::Model(document) if document.is_ready())
        })
    }

    #[cfg(test)]
    pub fn material_preview_ready(&self, asset: AssetId) -> bool {
        self.records.values().any(|record| {
            record.asset == asset
                && matches!(&record.surface, Surface::Material(document) if document.is_ready())
        })
    }

    pub fn flush_material_feedback(&mut self, ui: &mut DeclarativeUi) {
        for record in self.records.values_mut() {
            if let Surface::Scene { preview, .. } = &mut record.surface {
                preview.acknowledge_feedback();
            }
            if let Surface::Model(document) = &mut record.surface {
                document.flush_feedback(ui);
            }
            if let Surface::Effect(document) = &mut record.surface {
                document.flush_feedback(ui);
            }
            if let Surface::Prefab(document) = &mut record.surface {
                document.acknowledge_feedback();
            }
            if let Surface::Material(document) = &mut record.surface {
                document.flush_feedback(ui);
            }
        }
    }

    /// Standard controls express preview-only intents; Project reads retain their own revision.
    pub fn material_preview_action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
    ) -> bool {
        if let Some(dialog) = &mut self.effect_bindings {
            if dialog.action(ui, controller, action) {
                return true;
            }
        }
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return false;
        };

        if let Surface::Effect(document) = &mut record.surface {
            document.action(ui, controller, record.asset, action)
        } else if let Surface::Prefab(document) = &mut record.surface {
            document.action(ui, controller, record.asset, action)
        } else if let Surface::Model(document) = &mut record.surface {
            let handled = document.action(ui, controller, record.asset, action);
            if handled && ImageViewportAction::from_ui(action, document.viewport).is_none() {
                document.sync(ui, controller, record.asset, true);
            }
            handled
        } else if let Surface::Material(document) = &mut record.surface {
            let handled = document.action(ui, controller, record.asset, action);
            if handled && ImageViewportAction::from_ui(action, document.viewport).is_none() {
                document.sync(ui, controller, record.asset, true);
            }
            handled
        } else {
            false
        }
    }

    /// Buttons share the same semantic navigation intents as the image Input adapter.
    pub fn image_preview_action(&mut self, ui: &mut DeclarativeUi, action: &UiAction) -> bool {
        if action.kind != UiActionKind::Activated {
            return false;
        }
        let command = self.records.values().find_map(|record| {
            let Surface::Asset {
                canvas, commands, ..
            } = &record.surface
            else {
                return None;
            };
            commands
                .iter()
                .find(|(id, _)| *id == action.source)
                .map(|(_, command)| (*canvas, *command))
        });
        let Some((canvas, command)) = command else {
            return false;
        };
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(canvas, |widget| {
                let canvas = widget
                    .as_any_mut()
                    .downcast_mut::<crate::image_preview::ImagePreviewCanvas>()
                    .unwrap();
                use crate::image_view_state::ImageViewIntent;
                let intent = match command {
                    "image-fit" => ImageViewIntent::Fit,
                    "image-zoom-in" => ImageViewIntent::ZoomAt {
                        factor: 1.25,
                        anchor: None,
                    },
                    "image-zoom-out" => ImageViewIntent::ZoomAt {
                        factor: 0.8,
                        anchor: None,
                    },
                    "image-zoom-reset" => ImageViewIntent::Original,
                    "image-rotate-left" => ImageViewIntent::Rotate(-1),
                    "image-rotate-right" => ImageViewIntent::Rotate(1),
                    "image-background" => ImageViewIntent::CycleBackground,
                    _ => return false,
                };
                canvas.apply_intent(intent);
                true
            })
            .unwrap_or(false)
    }

    pub fn canvas_point_available(&self, ui: &DeclarativeUi, point: Vec2) -> bool {
        let Some(record) = self.active.as_ref().and_then(|key| self.records.get(key)) else {
            return false;
        };
        ui.runtime()
            .scene()
            .with_widget(record.root, |w| {
                let Some(tools) = w.as_any().downcast_ref::<eui_components::ViewportTools>() else {
                    return false;
                };
                let contains = |r: math::Rect| {
                    point.x >= r.min.x
                        && point.x < r.max.x
                        && point.y >= r.min.y
                        && point.y < r.max.y
                };
                contains(w.bounds()) && !tools.tool_region_bounds().into_iter().any(contains)
            })
            .unwrap_or(false)
    }

    pub fn document_at(&self, ui: &DeclarativeUi, point: Vec2) -> Option<(ProjectId, AssetId)> {
        let project = self.project?;
        let visible = self.visible_keys(ui);
        visible.into_iter().find_map(|key| {
            let record = self.records.get(&key)?;
            ui.runtime()
                .scene()
                .with_widget(record.root, |w| {
                    let b = w.bounds();
                    (b.width() > 0.
                        && b.height() > 0.
                        && point.x >= b.min.x
                        && point.y >= b.min.y
                        && point.x < b.max.x
                        && point.y < b.max.y)
                        .then_some((project, record.asset))
                })
                .flatten()
        })
    }
    /// Resource work for the same visible panes that encode_gpu_frame will visit. Execution
    /// state is not inspected here; the exclusive runtime host chooses its own demand instead.
    pub(crate) fn suspend_gpu_preparation(&mut self) {
        for record in self.records.values_mut() {
            match &mut record.surface {
                Surface::Scene { preview, .. } => preview.suspend_gpu_preparation(),
                Surface::Model(document) => document.suspend_gpu_preparation(),
                Surface::Prefab(document) => document.suspend_gpu_preparation(),
                Surface::Material(document) => document.suspend_gpu_preparation(),
                Surface::Effect(document) => document.suspend_gpu_preparation(),
                _ => {}
            }
        }
    }
    pub(crate) fn scene_gpu_frame_demand(&self, ui: &DeclarativeUi) -> eui_winit::FrameDemand {
        let mut demand = eui_winit::FrameDemand::default();
        for key in self.visible_keys(ui) {
            let Some(record) = self.records.get(&key) else {
                continue;
            };
            let view = match &record.surface {
                Surface::Scene { preview, ids, .. } => {
                    let drawable = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |widget| {
                            let bounds = widget.bounds();
                            bounds.width() > 0. && bounds.height() > 0.
                        })
                        .unwrap_or(false);
                    if drawable {
                        preview.gpu_frame_demand()
                    } else {
                        Default::default()
                    }
                }
                Surface::Effect(document) => document.gpu_frame_demand(),
                Surface::Model(document) => document.gpu_frame_demand(),
                Surface::Prefab(document) => document.gpu_frame_demand(),
                Surface::Material(document) => document.gpu_frame_demand(),
                _ => Default::default(),
            };
            demand.cpu_preparation_pending |= view.cpu_preparation_pending;
            demand.budget_deferred |= view.budget_deferred;
        }
        demand
    }
    fn visible_keys(&self, ui: &DeclarativeUi) -> Vec<String> {
        ui.runtime()
            .scene()
            .with_widget(self.tabs, |w| {
                let grid = w.as_any().downcast_ref::<WorkbenchViewGrid>().unwrap();
                grid.snapshot()
                    .groups
                    .into_iter()
                    .filter(|g| {
                        grid.group_bounds(&g.key)
                            .is_some_and(|b| b.width() > 0. && b.height() > 0.)
                    })
                    .filter_map(|g| g.active_view)
                    .collect()
            })
            .unwrap_or_default()
    }
    /// Layout-only input adapter: resolve a passive probe to its visible, unoccluded viewport.
    pub fn update_scene_hover(&mut self, ui: &DeclarativeUi, point: Option<Vec2>) {
        let visible = self.visible_keys(ui);
        for (key, record) in &mut self.records {
            let Surface::Scene { preview, ids, .. } = &mut record.surface else {
                continue;
            };
            let probe = point
                .filter(|p| {
                    visible.contains(key)
                        && ui
                            .runtime()
                            .scene()
                            .overlay_manager()
                            .topmost_blocking(*p)
                            .is_none()
                })
                .and_then(|p| {
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds())?;
                    let contains = |r: math::Rect| {
                        p.x >= r.min.x && p.y >= r.min.y && p.x < r.max.x && p.y < r.max.y
                    };
                    let blocked = ui
                        .runtime()
                        .scene()
                        .with_widget(record.root, |w| {
                            w.as_any()
                                .downcast_ref::<eui_components::ViewportTools>()
                                .is_none_or(|t| t.tool_region_bounds().into_iter().any(contains))
                        })
                        .unwrap_or(true);
                    (contains(bounds) && !blocked).then_some((p - bounds.min, bounds))
                });
            preview.hover_probe = probe;
        }
    }

    #[cfg(test)]
    pub(crate) fn scene_highlight_for_test(
        &self,
    ) -> Option<(Option<SceneEntityId>, Option<(Vec2, math::Rect)>)> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene { preview, .. } => Some((preview.selected, preview.hover_probe)),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_hovered_for_test(&self) -> Option<SceneEntityId> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene { preview, .. } => preview.hovered_for_test(),
            _ => None,
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_demand_for_test(&self) -> Option<cell_3d::display::ResourceDemand> {
        match &self.records.get(self.active.as_ref()?)?.surface {
            Surface::Scene { snapshot, .. } => snapshot.as_ref().map(|s| s.demand),
            _ => None,
        }
    }
    pub fn begin_scene_input(&mut self) {
        for record in self.records.values_mut() {
            if let Surface::Scene { preview, .. } = &mut record.surface {
                preview.interaction.begin_frame();
            }
        }
    }

    pub fn tick_scene_camera_inertia(&mut self, ui: &DeclarativeUi, delta_seconds: f32) {
        let mut active = false;
        for record in self.records.values_mut() {
            let Surface::Scene { preview, ids, .. } = &mut record.surface else {
                continue;
            };
            let size = ui
                .runtime()
                .scene()
                .with_widget(ids.viewport, |w| w.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            if preview
                .orbit
                .tick_pan_inertia(size, delta_seconds)
                .unwrap_or(false)
            {
                active = true;
            }
        }
        self.scene_camera_inertia_active = active;
    }

    pub fn scene_camera_inertia_active(&self) -> bool {
        self.scene_camera_inertia_active
    }
    pub fn cancel_scene_gestures(&mut self) {
        for record in self.records.values_mut() {
            if let Surface::Scene { preview, .. } = &mut record.surface {
                preview.interaction.cancel();
                preview.orbit.cancel_pan_inertia();
            }
        }
    }
    pub fn scene_interaction_active(&self) -> bool {
        self.active.as_ref().and_then(|key| self.records.get(key)).is_some_and(|record| {
            matches!(&record.surface, Surface::Scene { preview, .. } if preview.interaction.has_active_gesture())
        })
    }
    pub fn set_scene_tool(&mut self, tool: crate::scene_gizmo::Tool) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        {
            if let Surface::Scene { preview, .. } = &mut record.surface {
                preview.interaction.set_tool(tool);
            }
        }
    }
    pub fn scene_gizmo_hint(&self) -> Option<String> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Surface::Scene { preview, .. } = &record.surface {
            preview.interaction.hint()
        } else {
            None
        }
    }
    #[cfg(test)]
    pub fn scene_draft(&self) -> Option<cell_3d::document::SceneTransform> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Surface::Scene { preview, .. } = &record.surface {
            preview.interaction.draft()
        } else {
            None
        }
    }
    pub fn scene_visual_transform(&self) -> Option<cell_3d::document::SceneTransform> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Surface::Scene { preview, .. } = &record.surface {
            preview.interaction.visual_transform()
        } else {
            None
        }
    }
    pub fn discard_submitted_edits(&mut self) {
        for record in self.records.values_mut() {
            match &mut record.surface {
                Surface::Scene { preview, .. } => preview.interaction.reject_submission(),
                Surface::Blueprint { views, .. } => views.reject_submitted_move(),
                Surface::Ui { .. }
                | Surface::Asset { .. }
                | Surface::Material(_)
                | Surface::Model(_)
                | Surface::Prefab(_)
                | Surface::Effect(_) => {}
            }
        }
    }
    pub fn validate_scene_gestures(
        &mut self,
        ui: &DeclarativeUi,
        controller: &ProjectController,
        blocked: bool,
    ) {
        let busy = controller.has_pending_author_operation();
        for record in self.records.values_mut() {
            if let Surface::Scene {
                preview,
                ids,
                snapshot,
                ..
            } = &mut record.surface
            {
                let current = controller.scene_snapshot().filter(|s| {
                    Some(s.project) == self.project
                        && s.scene_asset == record.asset
                        && controller.active_scene_asset() == Some(record.asset)
                });
                // Install the new render base before retiring its submitted override.
                // Otherwise input validation can clear the pose one frame before sync().
                if let Some(current) = current {
                    if snapshot.as_ref().is_none_or(|old| {
                        old.project_revision != current.project_revision
                            || old.author_revision != current.author_revision
                            || old.demand != current.demand
                            || old.residency_generation != current.residency_generation
                    }) {
                        preview.accept_snapshot(current);
                        *snapshot = Some(Arc::new(current.clone()));
                    }
                }
                let owner = if !blocked
                    && controller.scene_write_access()
                    && ((!busy && controller.scene_error().is_none())
                        || (busy && preview.interaction.has_submission()))
                {
                    current
                        .zip(controller.scene_selected_entity())
                        .map(|(s, e)| crate::scene_interaction::Lease::new(s, e))
                } else {
                    None
                };
                preview.interaction.configure_frame(owner, busy);
                let bounds = ui
                    .runtime()
                    .scene()
                    .with_widget(ids.viewport, |w| w.bounds())
                    .unwrap_or(math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
                preview.interaction.validate_layout(bounds);
                preview
                    .interaction
                    .validate_scale(ui.runtime().scene().scale_factor());
            }
        }
    }
    pub fn scene_gesture_action(
        &mut self,
        ui: &DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
        blocked: bool,
    ) -> Option<ProjectControllerOutcome> {
        self.validate_scene_gestures(ui, controller, blocked);
        for record in self.records.values_mut() {
            if let Surface::Scene { preview, ids, .. } = &mut record.surface {
                if let Some(gesture) =
                    eui_components::ImageViewportGestureAction::from_ui(action, ids.viewport)
                {
                    return Some(match preview.interaction.gesture(gesture) {
                        Ok(Some((lease, value))) if preview.interaction.owner == Some(lease) => {
                            let outcome = controller.scene_set_transform(value);
                            if outcome.error_code.is_some() || !controller.has_pending_operation() {
                                preview.interaction.reject_submission();
                            }
                            outcome
                        }
                        Ok(_) => ProjectControllerOutcome::default(),
                        Err(error) => crate::scene_ui::status(error),
                    });
                }
            }
        }
        None
    }

    #[cfg(test)]
    pub(crate) fn prepare_gizmo_for_test(&mut self, ui: &DeclarativeUi) -> Vec2 {
        let record = self.records.get_mut(self.active.as_ref().unwrap()).unwrap();
        let Surface::Scene {
            preview,
            ids,
            snapshot,
            ..
        } = &mut record.surface
        else {
            panic!("Scene")
        };
        let bounds = ui
            .runtime()
            .scene()
            .with_widget(ids.viewport, |w| w.bounds())
            .unwrap();
        let camera = preview.orbit.camera(bounds.size()).unwrap();
        preview
            .interaction
            .prepare(snapshot.as_ref(), camera, bounds, 1.)
            .unwrap();
        preview
            .interaction
            .test_axis_point()
            .expect("visible X handle")
    }
    #[cfg(test)]
    pub(crate) fn prepare_gizmo_handle_for_test(
        &mut self,
        ui: &DeclarativeUi,
        handle: crate::scene_gizmo::Handle,
    ) -> Vec2 {
        self.prepare_gizmo_for_test(ui);
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Surface::Scene { preview, .. } = &record.surface else {
            panic!("Scene")
        };
        preview
            .interaction
            .test_handle_point(handle)
            .expect("visible requested handle")
    }
    #[cfg(test)]
    pub(crate) fn presented_gizmo_point_for_test(&self) -> Option<Vec2> {
        let record = self.records.get(self.active.as_ref()?)?;
        if let Surface::Scene { preview, .. } = &record.surface {
            preview.interaction.test_axis_point()
        } else {
            None
        }
    }
    #[cfg(test)]
    pub(crate) fn scene_camera_for_test(&self) -> render::three_d::OrbitCamera {
        let record = self.records.get(self.active.as_ref().unwrap()).unwrap();
        let Surface::Scene { preview, .. } = &record.surface else {
            panic!("Scene")
        };
        preview.orbit.clone()
    }

    pub fn camera_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<bool, String>> {
        let visible = self.visible_keys(ui);
        for key in visible {
            let record = self.records.get_mut(&key)?;
            if let Surface::Scene { preview, ids, .. } = &mut record.surface {
                let navigation = ui
                    .runtime()
                    .scene()
                    .with_widget(ids.navigation, |w| {
                        w.as_any()
                            .downcast_ref::<eui_components::ViewNavigation>()
                            .unwrap()
                            .action(action)
                    })
                    .flatten();
                if let Some(navigation) = navigation {
                    preview.interaction.cancel();
                    crate::scene_tools::navigate(&mut preview.orbit, navigation);
                    sync_navigation(ui, ids.navigation, &preview.orbit);
                    return Some(Ok(false));
                }
                if let Some(action) = ImageViewportAction::from_ui(action, ids.viewport) {
                    if preview.interaction.blocks_camera(action) {
                        return Some(Ok(false));
                    }
                    let size = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds().size())
                        .unwrap_or(Vec2::splat(1.));
                    let result = match action.intent() {
                        ViewportIntent::Orbit(delta) => preview.orbit.rotate(delta),
                        ViewportIntent::Pan(delta) => {
                            preview.orbit.pan_inertial(delta, size, 1. / 60.)
                        }
                        ViewportIntent::Zoom(delta) => preview.orbit.zoom(delta.y),
                        _ => Ok(()),
                    };
                    if matches!(action.intent(), ViewportIntent::Pan(_)) {
                        self.scene_camera_inertia_active = preview.orbit.pan_inertia_active();
                    }
                    sync_navigation(ui, ids.navigation, &preview.orbit);
                    return Some(
                        result
                            .map(|_| matches!(action.intent(), ViewportIntent::Activate(_)))
                            .map_err(|e| e.to_string()),
                    );
                }
            }
        }
        None
    }

    /// Consume a viewport activation for read-only scene picking. The caller decides whether the
    /// returned author entity becomes selected; no Scene or Project command is issued here.
    pub fn pick_action(
        &mut self,
        ui: &DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<Option<SceneEntityId>, String>> {
        let visible = self.visible_keys(ui);
        for key in visible {
            let record = self.records.get_mut(&key)?;
            let Surface::Scene {
                preview,
                snapshot,
                ids,
                ..
            } = &mut record.surface
            else {
                continue;
            };
            let Some(point) = ImageViewportAction::from_ui(action, ids.viewport)
                .and_then(|action| action.activation_point())
            else {
                continue;
            };
            if preview
                .interaction
                .blocks_camera(ImageViewportAction::Activate(point))
            {
                return None;
            }
            let Some(snapshot) = snapshot.as_ref() else {
                return None;
            };
            let size = ui
                .runtime()
                .scene()
                .with_widget(ids.viewport, |widget| widget.bounds().size())
                .unwrap_or(Vec2::splat(1.));
            let result = match preview.pick(snapshot, size, point) {
                Ok(result) => result,
                Err(error) => return Some(Err(error)),
            };
            let Some(hit) = result.nearest() else {
                return Some(Ok(None));
            };
            let mut entity = hit.entity;
            loop {
                match entity {
                    ProjectedEntityId::Author(id) => return Some(Ok(Some(id))),
                    ProjectedEntityId::Prefab { .. } => {
                        let Some(parent) = snapshot
                            .projection
                            .entities
                            .iter()
                            .find(|candidate| candidate.id == entity)
                            .and_then(|candidate| candidate.parent)
                        else {
                            return None;
                        };
                        entity = parent;
                    }
                }
            }
        }
        None
    }
    pub fn fit(&mut self) {
        if let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        {
            if let Surface::Scene { preview, .. } = &mut record.surface {
                preview.interaction.cancel();
                preview.fit_requested = true;
            }
        }
    }
    pub fn open_effect_bindings(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
    ) -> Result<(), String> {
        self.effect_bindings
            .as_mut()
            .ok_or("特效弹窗尚未安装")?
            .open(ui, controller)
    }
    pub fn play_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Surface::Scene {
            preview, snapshot, ..
        } = &mut record.surface
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.ensure_first_animation(snapshot)?;
        preview.play_animation();
        Ok(())
    }
    pub fn scene_animation_playing(&self) -> bool {
        self.active
            .as_ref()
            .and_then(|key| self.records.get(key))
            .is_some_and(|record| match &record.surface {
                Surface::Scene { preview, .. } => preview.is_animation_playing(),
                _ => false,
            })
    }
    /// Advance the active Scene once per input frame, independently of GPU redraw count.
    pub fn tick_scene_animation(&mut self, delta_seconds: f32) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Ok(());
        };
        if let Surface::Scene {
            preview,
            snapshot: Some(snapshot),
            ..
        } = &mut record.surface
        {
            preview.update_animation(snapshot, f64::from(delta_seconds.max(0.)))?;
        }
        Ok(())
    }
    pub fn next_scene_animation(&mut self) -> Result<String, String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Surface::Scene {
            preview, snapshot, ..
        } = &mut record.surface
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.next_animation_clip(snapshot)
    }
    pub fn sync_scene_playback_widgets(&mut self, ui: &mut DeclarativeUi) {
        for record in self.records.values() {
            if let Surface::Scene { preview, ids, .. } = &record.surface {
                let (time, duration) = preview.playback_position();
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(ids.timeline, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Slider>()
                            .unwrap()
                            .set_value(if duration > 0. {
                                (time / duration) as f32
                            } else {
                                0.
                            })
                    });
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(ids.time_label, |w| {
                        w.as_any_mut()
                            .downcast_mut::<eui::Label>()
                            .unwrap()
                            .set_text(format!(
                                "帧 {} · {time:.3}/{duration:.2}s{}",
                                (time * 60.).floor() as u64,
                                preview
                                    .playback_warning()
                                    .map(|s| format!(" · {s}"))
                                    .unwrap_or_default()
                            ))
                    });
            }
        }
    }
    pub fn scene_playback_action(
        &mut self,
        ui: &mut DeclarativeUi,
        action: &UiAction,
    ) -> Option<Result<(), String>> {
        let record = self.records.get_mut(self.active.as_ref()?)?;
        let Surface::Scene {
            preview,
            ids,
            snapshot: Some(snapshot),
            ..
        } = &mut record.surface
        else {
            return None;
        };
        let result = if action.source == ids.timeline && action.kind == UiActionKind::ValueChanged {
            let UiActionValue::Number(value) = action.value else {
                return None;
            };
            if !value.is_finite() {
                return Some(Err("时间必须为有限数".into()));
            }
            preview.ensure_first_animation(snapshot).and_then(|_| {
                let (_, duration) = preview.playback_position();
                preview.seek_animation(snapshot, value.clamp(0., 1.) * duration)
            })
        } else if action.source == ids.playback_loop && action.kind == UiActionKind::ValueChanged {
            let UiActionValue::Bool(value) = action.value else {
                return None;
            };
            preview.set_looping(snapshot, value)
        } else if action.source == ids.playback_speed
            && action.kind == UiActionKind::SelectionChanged
        {
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return None;
            };
            key.parse::<f64>()
                .map_err(|_| "无效播放速度".into())
                .and_then(|value| preview.set_speed(snapshot, value))
        } else {
            return None;
        };
        self.sync_scene_playback_widgets(ui);
        Some(result)
    }
    pub fn stop_scene_animation(&mut self) -> Result<(), String> {
        let record = self
            .records
            .get_mut(self.active.as_ref().ok_or("没有打开的Scene")?)
            .ok_or("没有打开的Scene")?;
        let Surface::Scene { preview, .. } = &mut record.surface else {
            return Err("当前文档不是Scene".into());
        };
        preview.stop_animation();
        Ok(())
    }
    pub fn step_scene_animation_back(&mut self) -> Result<(), String> {
        let record = self
            .records
            .get_mut(self.active.as_ref().ok_or("没有打开的Scene")?)
            .ok_or("没有打开的Scene")?;
        let Surface::Scene {
            preview,
            snapshot: Some(snapshot),
            ..
        } = &mut record.surface
        else {
            return Err("Scene尚未就绪".into());
        };
        preview.ensure_first_animation(snapshot)?;
        preview.step_frame(snapshot, false)
    }
    pub fn pause_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Surface::Scene { preview, .. } = &mut record.surface else {
            return Err("当前文档不是 Scene".into());
        };
        preview.pause_animation();
        Ok(())
    }
    pub fn step_scene_animation(&mut self) -> Result<(), String> {
        let Some(record) = self
            .active
            .as_ref()
            .and_then(|key| self.records.get_mut(key))
        else {
            return Err("没有打开的 Scene".into());
        };
        let Surface::Scene {
            preview, snapshot, ..
        } = &mut record.surface
        else {
            return Err("当前文档不是 Scene".into());
        };
        let snapshot = snapshot.as_ref().ok_or("Scene 快照尚未就绪")?;
        preview.ensure_first_animation(snapshot)?;
        preview.step_animation(snapshot)
    }
    /// Measure each visible toolbar against its own split width.
    pub fn reflow(&mut self, ui: &mut DeclarativeUi) -> bool {
        let mut changed = false;
        for key in self.visible_keys(ui) {
            let Some(record) = self.records.get(&key) else {
                continue;
            };
            let toolbar = match &record.surface {
                Surface::Scene { toolbar, .. }
                | Surface::Blueprint { toolbar, .. }
                | Surface::Asset { toolbar, .. } => *toolbar,
                Surface::Material(document) => document.toolbar,
                Surface::Model(document) => document.toolbar,
                Surface::Prefab(document) => document.toolbar,
                Surface::Effect(document) => document.toolbar,
                _ => continue,
            };
            let width = ui
                .runtime()
                .scene()
                .with_widget(record.root, |w| w.bounds().width())
                .unwrap_or(0.);
            let available = if matches!(&record.surface, Surface::Scene { .. }) {
                // Leave room for the right-top view navigation region.
                width - 142.
            } else {
                width - 28.
            };
            ui.runtime_mut()
                .scene_mut()
                .with_widget_mut_preserving_structure(toolbar, |widget| {
                    changed |= widget
                        .as_any_mut()
                        .downcast_mut::<eui_components::EditToolbar>()
                        .unwrap()
                        .set_width(available.max(0.).min(720.));
                });
            if let Surface::Asset { canvas, .. } = &record.surface {
                let toolbar_height = ui
                    .runtime()
                    .scene()
                    .with_widget(toolbar, |widget| widget.preferred_size().y)
                    .unwrap_or(36.0);
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(*canvas, |widget| {
                        changed |= widget
                            .as_any_mut()
                            .downcast_mut::<crate::image_preview::ImagePreviewCanvas>()
                            .unwrap()
                            .set_toolbar_height(toolbar_height + 24.0);
                    });
            }
            if let Surface::Scene { ids, .. } = &record.surface {
                let toolbar_height = ui
                    .runtime()
                    .scene()
                    // set_width changed packing, while bounds still describes the last frame.
                    .with_widget(toolbar, |w| w.preferred_size().y)
                    .unwrap_or(0.);
                let slot = crate::scene_tools::fixed_slot(
                    Vec2::new(44., 180.),
                    false,
                    (toolbar_height + 24.).max(64.),
                );
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut_preserving_structure(ids.tools, |widget| {
                        changed |= widget
                            .as_any_mut()
                            .downcast_mut::<eui_components::ViewportTools>()
                            .unwrap()
                            .set_tool_slot(ids.transform_tools, slot)
                            .unwrap_or(false);
                    });
            }
        }
        changed
    }

    pub fn release_unused_material_images(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>) {
        let live_images: std::collections::BTreeSet<_> = self
            .records
            .iter()
            .filter(|(key, _)| Some(*key) == self.active.as_ref())
            .filter_map(|(_, record)| {
                if let Surface::Material(document) = &record.surface {
                    Some(document.image())
                } else if let Surface::Effect(document) = &record.surface {
                    Some(document.image())
                } else if let Surface::Model(document) = &record.surface {
                    Some(document.image())
                } else if let Surface::Prefab(document) = &record.surface {
                    Some(document.image())
                } else {
                    None
                }
            })
            .collect();
        for image in self.material_images.difference(&live_images) {
            frame.images.unregister(*image);
        }
        self.material_images = live_images;
    }

    pub fn encode_gpu(
        &mut self,
        ui: &DeclarativeUi,
        frame: &mut eui_winit::UiGpuFrame<'_>,
    ) -> Result<bool, String> {
        self.release_unused_material_images(frame);
        let mut encoded = false;
        for key in self.visible_keys(ui) {
            if let Some(record) = self.records.get_mut(&key) {
                if let Surface::Effect(document) = &mut record.surface {
                    document.encode(ui, frame);
                }
                if let Surface::Model(document) = &mut record.surface {
                    document.encode(ui, frame);
                }
                if let Surface::Prefab(document) = &mut record.surface {
                    document.encode(ui, frame);
                }
                if let Surface::Material(document) = &mut record.surface {
                    document.encode(ui, frame);
                }
                if let Surface::Blueprint { views, .. } = &record.surface {
                    encoded |= views.encode_grid(ui.runtime().scene(), frame)?;
                }
                if let Surface::Scene {
                    image,
                    preview,
                    snapshot,
                    ids,
                    ..
                } = &mut record.surface
                {
                    let bounds = ui
                        .runtime()
                        .scene()
                        .with_widget(ids.viewport, |w| w.bounds())
                        .unwrap_or(math::Rect::from_min_max(Vec2::ZERO, Vec2::ZERO));
                    if bounds.width() > 0. && bounds.height() > 0. {
                        preview.encode(frame, *image, bounds, snapshot.as_ref())?;
                        encoded = true;
                    }
                }
            }
        }
        Ok(encoded)
    }

    pub fn action(
        &mut self,
        ui: &mut DeclarativeUi,
        controller: &mut ProjectController,
        action: &UiAction,
    ) -> Option<ProjectControllerOutcome> {
        let project = self
            .project
            .filter(|p| Some(*p) == controller.current_project_id())?;
        let moved = action.source == self.tabs && action.kind == UiActionKind::Moved;
        let key = if moved {
            ui.runtime()
                .scene()
                .with_widget(self.tabs, |w| {
                    let state = w
                        .as_any()
                        .downcast_ref::<WorkbenchViewGrid>()
                        .unwrap()
                        .snapshot();
                    state
                        .groups
                        .iter()
                        .find(|g| Some(&g.key) == state.active_group.as_ref())
                        .and_then(|g| g.active_view.clone())
                })
                .flatten()?
        } else {
            if !matches!(
                action.kind,
                UiActionKind::SelectionChanged | UiActionKind::CloseRequested
            ) {
                return None;
            }
            let UiActionValue::Selection {
                key: Some(UiSelectionKey::Text(key)),
                ..
            } = &action.value
            else {
                return None;
            };
            let valid = ui
                .runtime()
                .scene()
                .with_widget(self.tabs, |w| {
                    let mut valid = false;
                    w.visit_all_children(&mut |child| {
                        if child.id() == action.source {
                            if let Some(tabs) = child.as_any().downcast_ref::<TabView>() {
                                valid = tabs.pages().iter().any(|p| p.key() == Some(key.as_str()));
                            }
                        }
                    });
                    valid
                })
                .unwrap_or(false);
            if !valid {
                return None;
            }
            key.clone()
        };
        let asset = self.records.get(&key)?.asset;
        if controller.has_pending_operation() {
            if let Some(active) = &self.active {
                ui.runtime_mut()
                    .scene_mut()
                    .with_widget_mut(self.tabs, |widget| {
                        let grid = widget
                            .as_any_mut()
                            .downcast_mut::<WorkbenchViewGrid>()
                            .unwrap();
                        if let Some(group) = grid
                            .snapshot()
                            .groups
                            .iter()
                            .find(|g| g.view_order.contains(active))
                        {
                            grid.set_active_view(&group.key, active);
                        }
                    });
            }
            return Some(ProjectControllerOutcome {
                status: "文档操作进行中，请稍候".into(),
                ..Default::default()
            });
        }
        if action.kind != UiActionKind::CloseRequested {
            return Some(controller.open_document(project, asset));
        }
        let mut next = None;
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(self.tabs, |w| {
                let grid = w.as_any_mut().downcast_mut::<WorkbenchViewGrid>().unwrap();
                grid.close_view(&key);
                let state = grid.snapshot();
                next = state
                    .groups
                    .iter()
                    .find(|g| Some(&g.key) == state.active_group.as_ref())
                    .and_then(|g| g.active_view.clone())
                    .or_else(|| state.groups.iter().find_map(|g| g.active_view.clone()));
            });
        let document_closed = self.records.remove(&key).is_some();
        if self.preview_image.as_ref() == Some(&key) {
            self.preview_image = None;
        }
        let was_active = controller
            .active_document()
            .is_some_and(|(id, _)| id == asset);
        if document_closed {
            // Every open document owns one set of CPU/GPU resource references. Closing an
            // inactive tab must release those references too; activation never does.
            controller.close_document(asset);
        }
        if was_active {
            self.active = None;
            if let Some(record) = next.as_ref().and_then(|key| self.records.get(key)) {
                return Some(controller.open_document(project, record.asset));
            }
        }
        Some(ProjectControllerOutcome {
            status: "已关闭文档视图；修改保留在项目中".into(),
            ..Default::default()
        })
    }
}

fn sync_navigation(ui: &mut DeclarativeUi, id: WidgetId, orbit: &render::three_d::OrbitCamera) {
    ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui_components::ViewNavigation>()
            .unwrap()
            .set_model(crate::scene_tools::navigation_model(orbit));
    });
}
