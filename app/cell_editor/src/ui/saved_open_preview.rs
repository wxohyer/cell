use std::cell::Cell;
use std::rc::Rc;
use std::time::Instant;

use eui::{Renderer, SharedUiMesh, Theme, Widget, WidgetId};
use math::{Rect, Vec2};
use ui_editor::layout_document::{LayoutBudget, LayoutDocument};
use ui_editor_frontend::author_preview::LayoutPreview;

use super::CellEditor;

const HEADER_HEIGHT: f32 = 38.0;

#[derive(Clone, Copy)]
struct PreviewTrace {
    generation: u64,
    selected_at: Instant,
}

impl PreviewTrace {
    fn record(self, stage: &str) {
        eprintln!(
            "SAVED_PREVIEW_UI generation={} stage={stage} elapsed_us={}",
            self.generation,
            self.selected_at.elapsed().as_micros(),
        );
    }
}

pub(super) struct MountedPreview {
    generation: u64,
    surface: Option<(WidgetId, Rc<Cell<bool>>)>,
    presented: bool,
}

impl CellEditor {
    pub(super) fn sync_saved_open_preview(&mut self) -> bool {
        let source = self.project_controller.saved_open_preview();
        let generation = source.map(|source| source.generation);
        if self.saved_open_preview.as_ref().map(|view| view.generation) == generation {
            return false;
        }
        let mut detached = false;
        if let Some((id, _)) = self.saved_open_preview.take().and_then(|view| view.surface)
            && self
                .declarative
                .runtime()
                .scene()
                .with_widget(id, |_| ())
                .is_some()
        {
            self.with_workbench_mut(|workbench| {
                workbench.set_exclusive_body(None);
                detached = true;
            });
        }
        let Some(source) = self.project_controller.saved_open_preview() else {
            return detached;
        };
        let generation = source.generation;
        let trace = std::env::var_os("CELL_SAVED_PREVIEW_TRACE").map(|_| PreviewTrace {
            generation,
            selected_at: source.selected_at,
        });
        if let Some(trace) = trace {
            trace.record("mount_begin");
        }
        let painted = Rc::new(Cell::new(false));
        let surface = SavedLayoutSurface::build(
            &source.layout,
            source.revision,
            &source.path,
            self.declarative.runtime().scene(),
            painted.clone(),
        );
        let surface = match surface {
            Ok(surface) => {
                if let Some(trace) = trace {
                    trace.record("scene_built");
                    surface.trace.set(Some(trace));
                }
                let id = surface.id();
                let mut installed = false;
                self.with_workbench_mut(|workbench| {
                    if !workbench.has_exclusive_body() {
                        workbench.set_exclusive_body(Some(Box::new(surface)));
                        installed = true;
                    }
                });
                if installed && let Some(trace) = trace {
                    trace.record("mounted");
                }
                installed.then_some((id, painted))
            }
            Err(error) => {
                log::warn!(target: "cell_editor::saved_open_preview", "Saved layout presentation failed: {error}");
                None
            }
        };
        self.saved_open_preview = Some(MountedPreview {
            generation,
            surface,
            presented: false,
        });
        false
    }

    pub(super) fn observe_saved_open_preview_frame(&mut self) {
        let Some(view) = &mut self.saved_open_preview else {
            return;
        };
        if view.presented
            || !view
                .surface
                .as_ref()
                .is_some_and(|(_, painted)| painted.get())
        {
            return;
        }
        let Some(source) = self.project_controller.saved_open_preview() else {
            return;
        };
        if source.generation != view.generation {
            return;
        }
        view.presented = true;
        self.project_controller
            .mark_saved_ui_preview_presented(view.generation);
    }

    pub(super) fn reveal_saved_preview_handoff(&mut self) {
        self.with_workbench_mut(|workbench| workbench.set_panel_maximized(false));
        self.declarative
            .runtime_mut()
            .scene_mut()
            .with_widget_mut_preserving_structure(self.ids.project_browser, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui_components::ProjectBrowser>()
                    .expect("project-browser id must reference ProjectBrowser")
                    .set_maximized(false);
            });
    }
}

/// The nested layout is painted from the saved document. It stays outside the
/// host widget tree so every input, focus, clipboard and AX action stays in
/// the normal Workbench.
struct SavedLayoutSurface {
    id: WidgetId,
    title: String,
    theme: Theme,
    preview: LayoutPreview,
    painted: Rc<Cell<bool>>,
    trace: Cell<Option<PreviewTrace>>,
    layout_dirty: bool,
    repaint_needed: Cell<bool>,
    mesh: Option<SharedUiMesh>,
    bounds: Rect,
    content: Rect,
}

impl SavedLayoutSurface {
    fn build(
        document: &LayoutDocument,
        revision: u64,
        path: &str,
        host: &eui::UiScene,
        painted: Rc<Cell<bool>>,
    ) -> Result<Self, eui::layout::LayoutError> {
        let theme = host.theme();
        let registry = ui_editor::layout_document::author_registry();
        let mut preview = LayoutPreview::build_with_shared_resources_and_theme(
            document,
            revision,
            &registry,
            LayoutBudget::default(),
            host.font_atlas(),
            host.image_atlas(),
            theme,
        )?;
        if let Some(icons) = host.icon_resources() {
            preview.with_scene_mut(|scene| scene.set_icon_resources(icons));
        }
        let empty = Rect::from_min_max(Vec2::ZERO, Vec2::ZERO);
        Ok(Self {
            id: WidgetId::new_v4(),
            title: format!("已保存的只读预览 · {path} · 正在恢复项目"),
            theme,
            preview,
            painted,
            trace: Cell::new(None),
            layout_dirty: true,
            repaint_needed: Cell::new(false),
            mesh: None,
            bounds: empty,
            content: empty,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ui_editor::layout_document::{IntoStoredSlot, UiLayoutNode};

    #[test]
    fn saved_layout_paints_the_actual_button_without_exposing_its_input() {
        let budget = LayoutBudget::default();
        let registry = ui_editor::layout_document::author_registry();
        let mut document = LayoutDocument::new("Saved layout", UiLayoutNode::new("OverlayPanel"));
        let mut button = UiLayoutNode::new("Button");
        button.name = "saved-button".into();
        button.text = "Saved control".into();
        document
            .add_node(
                document.root,
                0,
                button,
                eui::OverlaySlot::default().into_stored(),
                &registry,
                budget,
            )
            .unwrap();
        let host = eui::UiScene::new(eui::Label::new("Host"));
        let painted = Rc::new(Cell::new(false));
        let surface =
            SavedLayoutSurface::build(&document, 1, "Main.eui", &host, painted.clone()).unwrap();
        let rendered_button = surface
            .preview
            .build_output()
            .id("saved-button")
            .expect("the saved control was materialized");
        let surface_id = surface.id();
        let home = eui::Label::new("Editor Home");
        let home_id = home.id();
        let mut workbench = eui_components::Workbench::new(
            Box::new(eui::Label::new("Primary")),
            Box::new(home),
            Box::new(eui::Label::new("Secondary")),
            Box::new(eui::Label::new("Project Browser")),
        );
        workbench.set_exclusive_body(Some(Box::new(surface)));
        let workbench_id = workbench.id();
        let mut scene =
            eui::UiScene::with_shared_resources(workbench, host.font_atlas(), host.image_atlas());

        scene.render(Vec2::new(900.0, HEADER_HEIGHT));
        assert!(
            !painted.get(),
            "the heading alone is not saved document paint"
        );

        let size = Vec2::new(900.0, 600.0);
        scene.render(size);
        assert!(painted.get(), "the nested saved layout was drawn");
        assert!(scene.with_widget(rendered_button, |_| ()).is_none());
        assert!(
            !scene
                .with_widget(home_id, |home| home.bounds().width() > 0.0)
                .unwrap(),
            "the underlying editor home stays covered"
        );

        let position = Vec2::new(450.0, 320.0);
        for released in [false, true] {
            let frame = scene.update(
                size,
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed: !released,
                        released,
                    }),
                    pointer_pressed: !released,
                    ..Default::default()
                },
            );
            assert!(frame.actions.is_empty());
            assert!(frame.clipboard_requests.is_empty());
        }

        scene.with_widget_mut(workbench_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui_components::Workbench>()
                .unwrap()
                .set_exclusive_body(None);
        });
        scene.render(size);
        assert!(scene.with_widget(surface_id, |_| ()).is_none());
        assert!(
            scene
                .with_widget(home_id, |home| home.bounds().width() > 0.0)
                .unwrap(),
            "the Workbench resumes its existing editor body"
        );
    }
}

impl Widget for SavedLayoutSurface {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.bounds.size()
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds = Rect::from_min_max(origin, origin + size);
        let content_origin = origin + Vec2::new(0.0, HEADER_HEIGHT.min(size.y));
        self.content = Rect::from_min_max(content_origin, self.bounds.max);
        self.repaint_needed.set(false);
        let trace = self.mesh.is_none().then(|| self.trace.get()).flatten();
        self.mesh = (self.content.width() > 0.0 && self.content.height() > 0.0).then(|| {
            if let Some(trace) = trace {
                trace.record("layout_begin");
            }
            let mesh = self
                .preview
                .with_scene_mut(|scene| scene.render(self.content.size()));
            if let Some(trace) = trace {
                trace.record("layout_complete");
            }
            mesh
        });
    }

    fn is_dirty(&self) -> bool {
        self.layout_dirty || self.repaint_needed.get()
    }

    fn mark_clean(&mut self) {
        self.layout_dirty = false;
    }

    fn needs_frame(&self) -> bool {
        self.repaint_needed.get()
    }

    fn hit_test_visible(&self) -> bool {
        false
    }

    fn semantics(&self) -> eui::WidgetSemantics {
        eui::WidgetSemantics {
            role: eui::SemanticsRole::Group,
            label: Some(self.title.clone()),
            read_only: true,
            ..Default::default()
        }
    }

    fn apply_theme(&mut self, theme: &Theme) {
        if self.preview.set_theme(*theme).is_ok() {
            self.theme = *theme;
            self.layout_dirty = true;
        }
    }

    fn render(&self, renderer: &mut Renderer) {
        let palette = self.theme.palette;
        renderer.draw_rect(self.bounds, Some(palette.surface), None);
        renderer.draw_rect(self.content, Some(palette.canvas), None);
        let header = Rect::from_min_max(
            self.bounds.min,
            Vec2::new(self.bounds.max.x, self.content.min.y),
        );
        renderer.push_clip(header);
        renderer.draw_text(
            self.bounds.min + Vec2::new(14.0, 10.0),
            &self.title,
            palette.text,
            13.0,
            None,
        );
        renderer.pop_clip();

        self.painted.set(false);
        if let Some(mesh) = &self.mesh
            && (!mesh.indices.is_empty() || !mesh.glyphs.is_empty())
        {
            let painted = renderer
                .draw_mesh_translated_clipped(mesh, self.content, self.content.min)
                .is_ok();
            self.painted.set(painted);
            self.repaint_needed.set(!painted);
            if painted && let Some(trace) = self.trace.take() {
                trace.record("paint_composed");
            }
        }
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}
