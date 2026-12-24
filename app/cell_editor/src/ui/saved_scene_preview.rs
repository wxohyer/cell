//! A passive external image backed by the same renderer as an open Scene tab.
use std::{cell::Cell, rc::Rc, sync::Arc};

use cell_graphics::paint_image::ExternalImageId;
use eui::{Renderer, Widget, WidgetId, WidgetRef};
use math::{Color32, Rect, Vec2};
use scene_editor::SceneResourceSnapshot;
use scene_editor_frontend::scene_preview::ScenePreview;

#[derive(Default)]
pub(super) struct SavedSceneGpu {
    current: Option<SceneImage>,
    retired: Vec<ExternalImageId>,
}

struct SceneImage {
    generation: u64,
    image: ExternalImageId,
    renderer: ScenePreview,
    source: Arc<SceneResourceSnapshot>,
    bounds: Rc<Cell<Rect>>,
    encoded_bounds: Option<Rect>,
    failed: bool,
}

impl SavedSceneGpu {
    pub(super) fn set_theme(&mut self, theme: &eui::Theme) {
        if let Some(view) = &mut self.current
            && view.renderer.set_theme(theme)
        {
            view.encoded_bounds = None;
        }
    }

    pub(super) fn gpu_frame_demand(&self) -> eui_winit::FrameDemand {
        self.current
            .as_ref()
            .filter(|view| !view.failed && view.encoded_bounds != Some(view.bounds.get()))
            .map(|view| view.renderer.gpu_frame_demand())
            .unwrap_or_default()
    }

    pub(super) fn ready_for(&self, generation: u64) -> bool {
        self.current.as_ref().is_some_and(|view| {
            view.generation == generation && view.encoded_bounds == Some(view.bounds.get())
        })
    }

    pub(super) fn encode(&mut self, frame: &mut eui_winit::UiGpuFrame<'_>, current: Option<u64>) {
        for image in self.retired.drain(..) {
            frame.images.unregister(image);
        }
        if self
            .current
            .as_ref()
            .is_some_and(|view| Some(view.generation) != current)
            && let Some(old) = self.current.take()
        {
            frame.images.unregister(old.image);
        }
        let Some(view) = self.current.as_mut() else {
            return;
        };
        let bounds = view.bounds.get();
        if view.failed
            || bounds.width() <= 0.
            || bounds.height() <= 0.
            || view.encoded_bounds == Some(bounds)
        {
            return;
        }
        match view
            .renderer
            .encode(frame, view.image, bounds, Some(&view.source))
        {
            Ok(true) if view.renderer.capture_editor_view_for(&view.source).is_ok() => {
                view.encoded_bounds = Some(bounds);
            }
            Ok(_) => {}
            Err(error) => {
                view.failed = true;
                log::warn!("Saved Scene view: {error}");
            }
        }
    }
}

pub(super) fn scene_viewport(
    host: &mut SavedSceneGpu,
    theme: &eui::Theme,
    generation: u64,
    source: Arc<SceneResourceSnapshot>,
) -> WidgetRef {
    if let Some(old) = host.current.take() {
        host.retired.push(old.image);
    }
    let image = ExternalImageId::new();
    let bounds = Rc::new(Cell::new(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)));
    let mut renderer = ScenePreview::default();
    renderer.set_theme(theme);
    renderer.accept_snapshot(&source);
    if let Some(camera) = source.scene.main_camera {
        renderer.view_from_camera(camera);
    }
    host.current = Some(SceneImage {
        generation,
        image,
        renderer,
        source,
        bounds: bounds.clone(),
        encoded_bounds: None,
        failed: false,
    });
    Box::new(SavedSceneViewport {
        id: WidgetId::new_v4(),
        image,
        bounds,
    })
}

// Share the nested viewport's exact logical extent with the GPU encoder.
// The outer Workbench owns all inputs and paints the common recovery header.
struct SavedSceneViewport {
    id: WidgetId,
    image: ExternalImageId,
    bounds: Rc<Cell<Rect>>,
}
impl Widget for SavedSceneViewport {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds.get()
    }
    fn preferred_size(&self) -> Vec2 {
        self.bounds.get().size()
    }
    fn layout(&mut self, origin: Vec2, size: Vec2) {
        self.bounds.set(Rect::from_min_max(origin, origin + size));
    }
    fn render(&self, renderer: &mut Renderer) {
        renderer.draw_external_image(self.image, self.bounds.get(), Color32::white());
    }
    fn mark_clean(&mut self) {}
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn invalidation(&self) -> eui::WidgetInvalidation {
        if false {
            eui::WidgetInvalidation::Layout
        } else {
            eui::WidgetInvalidation::Clean
        }
    }
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            hit_test_visible: false,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for SavedSceneViewport {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}
