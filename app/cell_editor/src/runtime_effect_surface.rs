//! Read-only presentation of a standalone Effect run. The host remains the
//! only owner of simulation time and Blueprint controls.
use asset_preview::effect_preview::EffectPreview;
use cell_3d::effects::{EffectAsset, EffectFrame};
use cell_graphics::paint_image::ExternalImageId;
use eui::{PointerButton, PointerEventKind, UiEvent, UiEventKind};
use math::{Rect, Vec2};

pub(crate) struct RuntimeEffectPresentation {
    image: ExternalImageId,
    preview: EffectPreview,
    ready: bool,
    failed: bool,
    bounds_and_scale: Option<(Rect, f32)>,
    generation: u64,
    camera_dirty: bool,
    dragging: Option<(PointerButton, Vec2)>,
}

impl RuntimeEffectPresentation {
    pub(crate) fn new(asset: &EffectAsset) -> Result<Self, String> {
        let mut preview = EffectPreview::default();
        preview.set_frozen_builtin_effect(asset)?;
        Ok(Self {
            image: ExternalImageId::new(),
            preview,
            ready: false,
            failed: false,
            bounds_and_scale: None,
            generation: 0,
            camera_dirty: false,
            dragging: None,
        })
    }

    pub(crate) fn mark_dirty(&mut self) {
        self.camera_dirty = true;
    }

    pub(crate) fn needs_redraw(&self) -> bool {
        self.camera_dirty || self.preview.frozen_frame_pending()
    }

    pub(crate) fn presented(&mut self) {
        self.preview.frozen_frame_presented();
    }

    /// Keep 3D camera orbit/pan/zoom interactive even while simulation is frozen at a breakpoint.
    pub(crate) fn handle_camera_event(&mut self, event: &UiEvent, bounds: Rect) -> bool {
        if self.failed || bounds.width() <= 0. || bounds.height() <= 0. {
            return false;
        }
        match &event.kind {
            UiEventKind::Pointer(pointer) => match pointer.kind {
                PointerEventKind::Down
                    if (pointer.position.x >= bounds.min.x && pointer.position.x <= bounds.max.x && pointer.position.y >= bounds.min.y && pointer.position.y <= bounds.max.y)
                        && matches!(
                            pointer.button,
                            PointerButton::Primary
                                | PointerButton::Secondary
                                | PointerButton::Middle
                        ) =>
                {
                    self.dragging = Some((pointer.button, pointer.position));
                    true
                }
                PointerEventKind::Move => {
                    let Some((button, last)) = self.dragging else {
                        return false;
                    };
                    let delta = pointer.position - last;
                    self.dragging = Some((button, pointer.position));
                    if delta == Vec2::ZERO {
                        return true;
                    }
                    let changed = if button == PointerButton::Middle || pointer.modifiers.shift {
                        self.preview.orbit.pan(delta, bounds.size()).is_ok()
                    } else {
                        self.preview.orbit.rotate(delta).is_ok()
                    };
                    if changed {
                        self.camera_dirty = true;
                    }
                    true
                }
                PointerEventKind::Up | PointerEventKind::Cancel => self.dragging.take().is_some(),
                _ => false,
            },
            UiEventKind::Wheel(wheel) if (wheel.position.x >= bounds.min.x && wheel.position.x <= bounds.max.x && wheel.position.y >= bounds.min.y && wheel.position.y <= bounds.max.y) => {
                if self.preview.orbit.zoom(wheel.delta.y * 40.0).is_ok() {
                    self.camera_dirty = true;
                    true
                } else {
                    false
                }
            }
            _ => false,
        }
    }

    pub(crate) fn image(&self) -> ExternalImageId {
        self.image
    }

    pub(crate) fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) fn paint(&self, renderer: &mut eui::Renderer<'_>, bounds: Rect) {
        if self.ready {
            renderer.draw_external_image(self.image, bounds, math::Color32::white());
        }
    }

    pub(crate) fn demand(&self) -> eui_winit::FrameDemand {
        if self.failed {
            Default::default()
        } else {
            self.preview.gpu_frame_demand()
        }
    }

    pub(crate) fn unavailable(&mut self) {
        self.failed = true;
        self.preview.suspend_gpu_preparation();
    }

    pub(crate) fn failed(&self) -> bool {
        self.failed
    }

    pub(crate) fn encode(
        &mut self,
        gpu: &mut eui_winit::UiGpuFrame<'_>,
        bounds: Rect,
        sample: EffectFrame,
    ) -> Result<bool, String> {
        if self.failed
            || !bounds.width().is_finite()
            || !bounds.height().is_finite()
            || bounds.width() <= 0.
            || bounds.height() <= 0.
        {
            return Ok(false);
        }
        let geometry = (bounds, gpu.scale_factor);
        let changed = self.preview.set_frozen_effect_frame(sample);
        let demand = self.demand();
        if self.ready
            && !changed
            && !self.needs_redraw()
            && self.bounds_and_scale == Some(geometry)
            && !demand.cpu_preparation_pending
            && !demand.budget_deferred
        {
            return Ok(false);
        }
        self.preview.encode(gpu, self.image, bounds)?;
        let demand = self.demand();
        if demand.cpu_preparation_pending
            || demand.budget_deferred
            || gpu.images.get(self.image).is_none()
        {
            return Ok(false);
        }
        self.bounds_and_scale = Some(geometry);
        self.camera_dirty = false;
        self.generation = self.generation.wrapping_add(1);
        self.ready = true;
        Ok(true)
    }
}
