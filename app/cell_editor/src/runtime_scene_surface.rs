//! View-only runtime Scene presentation. The outer application surface owns focus
//! and HUD hit testing; this helper owns no Widget tree, Project port or clock.
use blueprint::OwnerHandle;
use cell_graphics::paint_image::ExternalImageId;
use eui::{
    EventContext, PointerButton, PointerEventKind, UiAction, UiEvent, UiEventKind, UiEventPhase,
    Widget, WidgetId,
};
use eui_components::{ImageViewport, ImageViewportAction, ViewportIntent};
use eui_winit::UiGpuFrame;
use math::{Rect, Vec2};
use render::three_d::OrbitCamera;
use scene_editor_frontend::{
    scene_execution::SceneRenderSource, scene_execution_view::SceneExecutionView,
};

pub(crate) struct RuntimeScenePresentation {
    image: ExternalImageId,
    observer: OrbitCamera,
    view: SceneExecutionView,
    viewport: ImageViewport,
    bounds: Rect,
    capturing: bool,
    captured_button: Option<PointerButton>,
    input_owner: Option<OwnerHandle>,
    dirty: bool,
    render_failed: bool,
}
impl Default for RuntimeScenePresentation {
    fn default() -> Self {
        Self::new()
    }
}
impl RuntimeScenePresentation {
    pub fn new() -> Self {
        let image = ExternalImageId::new();
        let mut viewport = ImageViewport::new(image);
        viewport.set_alt("运行场景");
        Self {
            image,
            observer: OrbitCamera::default(),
            view: SceneExecutionView::default(),
            viewport,
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            capturing: false,
            captured_button: None,
            input_owner: None,
            dirty: true,
            render_failed: false,
        }
    }
    /// Retire only transient viewport input. Image, observer, arranged bounds
    /// and GPU presentation remain intact; no runtime or author values change.
    pub fn retire_input(&mut self) {
        self.viewport = ImageViewport::new(self.image);
        self.viewport.set_alt("运行场景");
        self.viewport.arrange_in_slot(self.bounds);
        self.capturing = false;
        self.captured_button = None;
    }
    /// A fatal draw failure retains the last image and stops frame-driven retries.
    pub fn suspend_render(&mut self) {
        self.retire_input();
        self.render_failed = true;
        self.dirty = false;
    }
    pub fn retry_render(&mut self) {
        if self.render_failed {
            self.render_failed = false;
            self.dirty = true;
        }
    }
    pub fn install_camera_plan(
        &mut self,
        plan: scene_editor_frontend::scene_camera::RunCameraPlan,
    ) {
        if let scene_editor_frontend::scene_camera::RunCameraPlan::EditorFallback(seed) = plan {
            self.observer = seed.observer();
        }
        self.view.set_camera_plan(plan);
        self.retire_input();
        self.retry_render();
        self.dirty = true;
    }
    /// View-only identity lease, independent of the GPU first-frame fit token.
    pub fn bind_owner(&mut self, owner: Option<OwnerHandle>) -> bool {
        if self.input_owner == owner {
            return false;
        }
        self.retire_input();
        self.retry_render();
        self.input_owner = owner;
        true
    }
    #[cfg(test)]
    pub fn image(&self) -> ExternalImageId {
        self.image
    }
    #[cfg(test)]
    pub fn observer(&self) -> OrbitCamera {
        self.observer
    }
    #[cfg(test)]
    pub fn bounds(&self) -> Rect {
        self.bounds
    }
    pub fn arrange(&mut self, bounds: Rect) -> Result<(), String> {
        if !bounds.min.x.is_finite()
            || !bounds.min.y.is_finite()
            || !bounds.max.x.is_finite()
            || !bounds.max.y.is_finite()
            || bounds.width() < 0.
            || bounds.height() < 0.
        {
            return Err("运行场景区域无效".into());
        }
        if self.bounds != bounds {
            self.bounds = bounds;
            self.viewport.arrange_in_slot(bounds);
            self.dirty = true;
        }
        Ok(())
    }
    /// Paint before the CPU UI/HUD. The shared image registry resolves the target.
    pub fn paint(&self, renderer: &mut eui::Renderer<'_>) {
        self.viewport.render(renderer);
    }
    /// Common ImageViewport is the input adapter. The caller supplies the HUD
    /// hit result; an active captured gesture retains ownership across HUD motion.
    pub fn handle_event(
        &mut self,
        ctx: &mut EventContext<'_>,
        event: &UiEvent,
        hud_hit: bool,
    ) -> bool {
        if ctx.phase() != UiEventPhase::Target {
            return false;
        }
        let cancelled = matches!(event.kind,UiEventKind::Pointer(ref p) if p.kind==PointerEventKind::Cancel)
            || matches!(event.kind,UiEventKind::Focus(ref f) if f.kind==eui::UiFocusEventKind::Out);
        // Cancellation is lifecycle input and must bypass HUD arbitration.
        if cancelled {
            self.viewport.handle_event(ctx, event);
            self.retire_input();
            ctx.release_pointer();
            return true;
        }
        let ending = matches!(event.kind,UiEventKind::Pointer(ref p) if p.kind==PointerEventKind::Up && self.captured_button==Some(p.button));
        if hud_hit && !self.capturing {
            return false;
        }
        if let UiEventKind::Pointer(pointer) = &event.kind {
            if pointer.kind == PointerEventKind::Down && !self.capturing {
                let p = pointer.position;
                if p.x < self.bounds.min.x
                    || p.x > self.bounds.max.x
                    || p.y < self.bounds.min.y
                    || p.y > self.bounds.max.y
                {
                    return false;
                }
                self.capturing = true;
                self.captured_button = Some(pointer.button);
            }
        }
        self.viewport.handle_event(ctx, event);
        if ending {
            self.retire_input();
        }
        true
    }
    /// Decode only actions routed by the outer surface's viewport adapter.
    /// HUD actions carry their own IDs and must not be passed as this owner.
    pub fn apply_action(
        &mut self,
        action: &UiAction,
        routed_owner: WidgetId,
    ) -> Result<bool, String> {
        let Some(action) = ImageViewportAction::from_ui(action, routed_owner) else {
            return Ok(false);
        };
        self.apply_intent(action.intent())?;
        Ok(true)
    }
    pub fn apply_intent(&mut self, intent: ViewportIntent) -> Result<bool, String> {
        let changed = match intent {
            ViewportIntent::Orbit(delta) => {
                self.observer.rotate(delta).map_err(|e| e.to_string())?;
                delta != Vec2::ZERO
            }
            ViewportIntent::Pan(delta) => {
                self.observer
                    .pan(delta, self.bounds.size())
                    .map_err(|e| e.to_string())?;
                delta != Vec2::ZERO
            }
            ViewportIntent::Zoom(delta) => {
                self.observer.zoom(delta.y).map_err(|e| e.to_string())?;
                delta.y != 0.
            }
            ViewportIntent::Cancel => {
                self.retire_input();
                false
            }
            ViewportIntent::Activate(_) => false,
        };
        self.dirty |= changed;
        Ok(changed)
    }
    #[cfg(test)]
    pub fn fit(
        &mut self,
        bounds: Option<cell_3d::projection::WorldBounds>,
    ) -> Result<bool, String> {
        let before = self.observer;
        self.observer
            .fit(bounds, self.bounds.size())
            .map_err(|e| e.to_string())?;
        let changed = self.observer != before;
        self.dirty |= changed;
        Ok(changed)
    }
    pub fn needs_frame(&self) -> bool {
        !self.render_failed && (self.dirty || self.view.cpu_preparation_pending())
    }
    #[cfg(test)]
    pub fn camera_plan(&self) -> Option<scene_editor_frontend::scene_camera::RunCameraPlan> {
        self.view.camera_plan()
    }
    pub fn encode(
        &mut self,
        frame: &mut UiGpuFrame<'_>,
        bounds: Rect,
        source: &dyn SceneRenderSource,
    ) -> Result<bool, String> {
        if self.render_failed {
            return Ok(false);
        }
        self.arrange(bounds)?;
        if let Err(error) =
            self.view
                .encode_source(frame, self.image, bounds, source, self.observer)
        {
            self.suspend_render();
            return Err(error);
        }
        self.dirty = false;
        Ok(self.view.complete_frame_ready(source, bounds))
    }
    /// The host must retire the returned image in its GPU registry, even when
    /// no further Scene frame will be encoded. Submitted pins retain themselves.
    pub fn clear(&mut self) -> ExternalImageId {
        self.view.clear();
        self.view.clear_camera_plan();
        self.retire_input();
        self.input_owner = None;
        self.render_failed = false;
        self.dirty = true;
        self.image
    }
    pub fn release_image(&mut self, frame: &mut UiGpuFrame<'_>) {
        let image = self.clear();
        frame.images.unregister(image);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn camera_is_view_only_and_invalid_layout_does_not_replace_valid_bounds() {
        let mut view = RuntimeScenePresentation::new();
        let bounds = Rect::from_min_max(Vec2::ZERO, Vec2::new(400., 300.));
        view.arrange(bounds).unwrap();
        view.fit(None).unwrap();
        let before = view.observer();
        assert!(
            view.apply_intent(ViewportIntent::Orbit(Vec2::new(20., 0.)))
                .unwrap()
        );
        assert_ne!(view.observer(), before);
        assert_eq!(view.bounds(), bounds);
        assert!(
            view.arrange(Rect::from_min_max(Vec2::ZERO, Vec2::new(f32::NAN, 30.)))
                .is_err()
        );
        assert_eq!(view.bounds(), bounds);
        assert!(view.needs_frame());
        let image = view.image();
        assert_eq!(view.clear(), image);
    }
    #[test]
    fn only_matching_viewport_actions_change_the_observer() {
        let mut view = RuntimeScenePresentation::new();
        view.arrange(Rect::from_min_max(Vec2::ZERO, Vec2::new(400., 300.)))
            .unwrap();
        let owner = WidgetId::from_u128(10);
        let other = WidgetId::from_u128(11);
        let before = view.observer();
        let action = ImageViewportAction::PrimaryDrag(Vec2::new(20., 0.)).to_ui(owner);
        assert!(!view.apply_action(&action, other).unwrap());
        assert_eq!(view.observer(), before);
        assert!(view.apply_action(&action, owner).unwrap());
        assert_ne!(view.observer(), before);
    }
}

#[cfg(test)]
#[path = "runtime_scene_surface_input_tests.rs"]
mod input_tests;
