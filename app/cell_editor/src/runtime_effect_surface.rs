//! Read-only presentation of a standalone Effect run. The host remains the
//! only owner of simulation time and Blueprint controls.
use asset_preview::effect_preview::EffectPreview;
use cell_3d::effects::{EffectAsset, EffectFrame};
use cell_graphics::paint_image::ExternalImageId;
use math::Rect;

pub(crate) struct RuntimeEffectPresentation {
    image: ExternalImageId,
    preview: EffectPreview,
    ready: bool,
    failed: bool,
    bounds_and_scale: Option<(Rect, f32)>,
    generation: u64,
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
        })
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
        self.generation = self.generation.wrapping_add(1);
        self.ready = true;
        Ok(true)
    }
}
