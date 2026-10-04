//! Retained Scene document toolbar and anchored view presentation, without author ownership.
use cell_3d::document::SceneEntityId;
use cell_graphics::paint_image::ExternalImageId;
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{
    DeclarativeUi, Theme, Widget, WidgetChildPolicy, WidgetDescriptor, WidgetFactoryRegistry,
    WidgetId, WidgetLayoutCapability, WidgetLayoutDescriptor, WidgetRef,
};
use eui_components::ImageViewport;
use scene_editor::SceneResourceSnapshot;
use std::{cell::RefCell, rc::Rc, sync::Arc};

use crate::{scene_display, scene_interaction, scene_preview::ScenePreview, scene_tools};

thread_local! {
    static TOOLBAR_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "toolbar", 1,
        include_str!("../ui/toolbar.eui.xml"),
        include_str!("../ui/toolbar.eui.css"),
    ).expect("valid Scene toolbar template");
    static TOOLBAR_FACTORIES: WidgetFactoryRegistry = {
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)
            .expect("Scene toolbar factories");
        factories
    };
    static DOCUMENT_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "scene", "document", 1, include_str!("../ui/document.eui.xml"), "",
    ).expect("valid Scene document template");
}

fn toolbar_template(theme: &Theme) -> TemplateInstance {
    TOOLBAR_TEMPLATE.with(|template| {
        TOOLBAR_FACTORIES.with(|factories| {
            template
                .instantiate(factories, theme)
                .expect("Scene toolbar build")
        })
    })
}

#[derive(Clone, Copy, Debug)]
pub struct SceneCanvasIds {
    pub viewport: WidgetId,
    pub create_menu: WidgetId,
    pub tools: WidgetId,
    pub display_panel: WidgetId,
    pub display_collapse: WidgetId,
    pub display_toggle: WidgetId,
    pub display_reset: WidgetId,
    pub import_button: WidgetId,
    pub write_buttons: [WidgetId; 4],
    pub transform_tools: WidgetId,
    pub navigation: WidgetId,
    pub timeline: WidgetId,
    pub time_label: WidgetId,
    pub playback_speed: WidgetId,
    pub playback_loop: WidgetId,
}

pub struct SceneViewParts {
    pub root: WidgetRef,
    pub image: ExternalImageId,
    pub document_template: TemplateInstance,
    pub toolbar_template: TemplateInstance,
    pub ids: SceneCanvasIds,
    pub commands: Vec<(WidgetId, &'static str)>,
    pub toolbar: WidgetId,
    pub display_controls: scene_display::DisplayControls,
}

/// One mounted Scene document's retained view state. The Host owns the Tab and
/// ProjectSession; this frontend owns display projection and interaction Draft.
pub struct SceneDocumentView {
    pub image: ExternalImageId,
    pub ids: SceneCanvasIds,
    pub commands: Vec<(WidgetId, &'static str)>,
    pub document_template: TemplateInstance,
    pub toolbar_template: TemplateInstance,
    pub toolbar: WidgetId,
    pub preview: ScenePreview,
    pub display_controls: scene_display::DisplayControls,
    pub snapshot: Option<Arc<SceneResourceSnapshot>>,
}

impl SceneDocumentView {
    pub fn new_with_theme(theme: &Theme) -> (WidgetRef, Self) {
        let mut preview = ScenePreview::default();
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
            toolbar_template,
            ids,
            commands,
            toolbar,
            display_controls,
        } = SceneViewParts::new_with_theme(theme);
        (
            root,
            Self {
                image,
                ids,
                commands,
                document_template,
                toolbar_template,
                toolbar,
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
            self.ids,
            &self.commands,
            frame,
        );
    }

    pub fn template_outputs_mut(&mut self) -> [&mut eui::BuildOutput; 3] {
        [
            self.document_template.output_mut(),
            self.toolbar_template.output_mut(),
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
                                .toolbar_template
                                .command_for(*id)
                                .or_else(|| self.document_template.command_for(*id))
                                .is_some_and(|declared| declared == *command)
                    })
                    .map(|(_, command)| *command)
            })
            .flatten()
    }

    pub fn cancel_view_interaction(&mut self) {
        self.preview.interaction.cancel();
    }
}

/// A read-only, authorized frame supplied by the Host. This frontend owns the
/// resulting view projection and interaction lease, never ProjectSession state.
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
    ids: SceneCanvasIds,
    commands: &[(WidgetId, &'static str)],
    frame: SceneViewFrame<'_>,
) {
    if let Some(current) = frame.current {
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
        // Changing the author face cancels only the unfinished gesture. The submitted
        // result stays visible/consumable until the authoritative snapshot arrives.
        preview.interaction.cancel_unconfirmed_draft();
    } else {
        preview.interaction.configure_frame(owner, frame.busy);
    }
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(ids.transform_tools, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<scene_tools::SceneToolStrip>()
                .unwrap()
                .set_transform_state(!frame.busy && owner.is_some(), preview.interaction.tool());
        });
}

impl SceneViewParts {
    pub fn new() -> Self {
        Self::new_with_theme(&Theme::default())
    }

    pub fn new_with_theme(theme: &Theme) -> Self {
        let image = ExternalImageId::new();
        let mut toolbar_template = toolbar_template(theme);
        let mut commands = Vec::new();
        for command in [
            "scene-import",
            "scene-import-cancel",
            "scene-create",
            "scene-place",
            "scene-fit",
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
            "effect-import",
            "effect-bindings",
            "scene-display-toggle",
            "scene-display-reset",
            "scene-tools-reset",
        ] {
            let id = toolbar_template
                .id(command)
                .expect("declared Scene command");
            assert_eq!(toolbar_template.command_for(id), Some(command));
            commands.push((id, command));
        }
        let timeline_id = toolbar_template.id("scene-timeline").unwrap();
        let time_label_id = toolbar_template.id("scene-time-label").unwrap();
        let playback_speed = toolbar_template.id("scene-playback-speed").unwrap();
        let playback_loop = toolbar_template.id("scene-playback-loop").unwrap();
        let toolbar = eui_components::EditToolbar::new(toolbar_template.take_root());
        let toolbar_id = toolbar.id();
        let toolbar_widget: Rc<RefCell<Option<WidgetRef>>> =
            Rc::new(RefCell::new(Some(Box::new(toolbar))));
        let mut factories = WidgetFactoryRegistry::new();
        eui_components::register_declarative_factories(&mut factories)
            .expect("Scene document factories");
        let viewport_descriptor = WidgetDescriptor::custom("SceneViewport");
        factories
            .register_composite_descriptor(viewport_descriptor, move |_, _, _| {
                let mut viewport = ImageViewport::new(image);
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
        let mut toolbar_descriptor = WidgetDescriptor::custom("SceneToolbar");
        toolbar_descriptor.child_policy = WidgetChildPolicy::None;
        factories
            .register_composite_descriptor(toolbar_descriptor, move |_, _, _| {
                toolbar_widget
                    .borrow_mut()
                    .take()
                    .ok_or_else(|| eui::DeclarativeError::Build {
                        tag: "SceneToolbar".into(),
                        message: "toolbar was built more than once".into(),
                    })
            })
            .expect("Scene toolbar factory");
        let strip_commands: Rc<RefCell<Vec<(WidgetId, &'static str)>>> =
            Rc::new(RefCell::new(Vec::new()));
        scene_tools::register_strip_factories(&mut factories, strip_commands.clone())
            .expect("Scene strip factories");
        factories
            .register_composite_descriptor(
                WidgetDescriptor::custom("SceneNavigation"),
                |_, _, _| {
                    Ok(Box::new(eui_components::ViewNavigation::new(
                        crate::scene_tools::navigation_model(
                            &render::three_d::OrbitCamera::default(),
                        ),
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
                    let mut host = eui_components::EditToolbar::new(panel);
                    host.set_width(296.);
                    Ok(Box::new(host))
                },
            )
            .expect("Scene display factory");
        for tag in [
            "SceneViewport",
            "SceneCreateMenu",
            "SceneToolbar",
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
        let viewport_id = document_template.id("scene-viewport").unwrap();
        let transform_tools = document_template.id("scene-transform-strip").unwrap();
        let navigation = document_template.id("scene-navigation").unwrap();
        commands.extend(strip_commands.borrow().iter().copied());
        let display_controls = display_result
            .borrow_mut()
            .take()
            .expect("Scene display controls");
        let mut root = document_template.take_root();
        if let Some(panel) = root
            .as_any_mut()
            .downcast_mut::<eui_components::ViewportTools>()
            .and_then(|tools| {
                tools.secondary_panel_mut(document_template.id("scene-display-floating").unwrap())
            })
        {
            let _ = panel.restore(&scene_display::default_panel_state());
        }
        assert!(root.as_any().is::<eui_components::ViewportTools>());
        let ids = SceneCanvasIds {
            viewport: viewport_id,
            create_menu: document_template.id("scene-create-menu").unwrap(),
            tools: document_template.id("scene-tools").unwrap(),
            display_panel: document_template.id("scene-display-floating").unwrap(),
            display_collapse: display_controls.panel_id(),
            display_toggle: toolbar_template.id("scene-display-toggle").unwrap(),
            display_reset: toolbar_template.id("scene-display-reset").unwrap(),
            import_button: toolbar_template.id("scene-import").unwrap(),
            write_buttons: ["scene-create", "scene-place", "scene-delete", "scene-save"].map(
                |name| {
                    commands
                        .iter()
                        .find(|(_, command)| *command == name)
                        .expect("scene write command is registered")
                        .0
                },
            ),
            transform_tools,
            navigation,
            timeline: timeline_id,
            time_label: time_label_id,
            playback_speed,
            playback_loop,
        };
        Self {
            root,
            image,
            document_template,
            toolbar_template,
            ids,
            commands,
            toolbar: toolbar_id,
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
    fn each_scene_document_owns_distinct_tool_ids() {
        let first = SceneViewParts::new();
        let second = SceneViewParts::new();
        assert_ne!(first.root.id(), second.root.id());
        assert_ne!(first.ids.viewport, second.ids.viewport);
        assert_ne!(first.toolbar, second.toolbar);
        assert_eq!(first.commands.len(), 29);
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
            "scene-view-pan",
            "scene-view-grid",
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
            first.toolbar_template.id("effect-enable").is_none(),
            "retired format upgrades have no live Widget or command"
        );
        assert!(
            !first
                .commands
                .iter()
                .any(|(_, command)| *command == "effect-enable")
        );
        for current in ["effect-import", "effect-bindings"] {
            let id = first
                .toolbar_template
                .id(current)
                .expect("current Effect capability remains mounted");
            let action = eui::UiAction::new(id, eui::UiActionKind::Activated);
            assert_eq!(first.command_for(&action), Some(current));
            assert_eq!(second.command_for(&action), None);
        }
        assert_ne!(first.ids.viewport, second.ids.viewport);
        assert_ne!(first.toolbar, second.toolbar);
    }
}
