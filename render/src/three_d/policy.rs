//! Resolve user requests against implemented features and a consumer's admitted limits.
use super::{
    ShadingMode as LegacyShading, ShadingSettings, StaticRenderError, StaticSceneRenderer,
    StaticSceneView, StudioEnvironment,
};
use cell_3d::display::*;

#[derive(Clone, Copy, Debug)]
pub struct RenderPolicyCapabilities {
    pub flat_color: bool,
    pub studio_ibl: bool,
    pub shadows: bool,
    pub bloom: bool,
    pub max_dimension: u32,
}
impl Default for RenderPolicyCapabilities {
    fn default() -> Self {
        Self {
            flat_color: true,
            studio_ibl: true,
            shadows: false,
            bloom: false,
            max_dimension: 8192,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct RenderPolicyBudget {
    pub max_dimension: u32,
    pub upload_bytes_per_frame: u64,
    pub decode_bytes_per_job: u64,
}
impl Default for RenderPolicyBudget {
    fn default() -> Self {
        Self {
            max_dimension: 8192,
            upload_bytes_per_frame: 16 * 1024 * 1024,
            decode_bytes_per_job: 64 * 1024 * 1024,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenderPolicyReason {
    FlatColorUnavailable,
    ShadowsUnavailable,
    BloomUnavailable,
    StudioUnavailable,
    UnlitDisablesLighting,
    DimensionLimited,
}
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedRenderPlan {
    pub requested: DisplayRequest,
    pub actual: DisplayRequest,
    pub demand: ResourceDemand,
    pub max_dimension: u32,
    pub upload_bytes_per_frame: u64,
    pub decode_bytes_per_job: u64,
    pub reasons: Vec<RenderPolicyReason>,
}
impl ResolvedRenderPlan {
    /// Preserve existing view choices during staged migration. Studio IBL remains opt-in.
    pub fn legacy_request(
        settings: ShadingSettings,
        studio: Option<StudioEnvironment>,
        purpose: ViewPurpose,
    ) -> DisplayRequest {
        let mut request = DisplayRequest::preset(DisplayPreset::EditPreview, purpose);
        (request.shading, request.lighting) = match settings.mode {
            LegacyShading::FlatColor => (ShadingMode::FlatColor, LightingSource::None),
            LegacyShading::BaseColor => (ShadingMode::UnlitTextured, LightingSource::None),
            LegacyShading::Scene => (ShadingMode::SceneLit, LightingSource::Scene),
            LegacyShading::MaterialPreview => (ShadingMode::SceneLit, LightingSource::StudioLights),
        };
        request.shadows = false;
        request.studio_ibl = studio.is_some();
        request.environment_background = studio.is_some_and(|s| s.background);
        request.exposure = settings.exposure;
        request.tone_mapping = settings.tone_mapping;
        request
    }
    pub fn resolve(
        request: DisplayRequest,
        caps: RenderPolicyCapabilities,
        budget: RenderPolicyBudget,
    ) -> Result<Self, StaticRenderError> {
        if !request.exposure.is_finite()
            || !(0. ..=1e6).contains(&request.exposure)
            || request.exposure == 0.
            || caps.max_dimension == 0
            || budget.max_dimension == 0
            || budget.upload_bytes_per_frame == 0
            || budget.decode_bytes_per_job == 0
        {
            return Err(StaticRenderError::NonFinite);
        }
        let mut actual = request;
        let mut reasons = Vec::new();
        if actual.shading == ShadingMode::FlatColor && !caps.flat_color {
            actual.shading = ShadingMode::UnlitTextured;
            reasons.push(RenderPolicyReason::FlatColorUnavailable);
        }
        if actual.shadows && !caps.shadows {
            actual.shadows = false;
            reasons.push(RenderPolicyReason::ShadowsUnavailable);
        }
        if actual.bloom && !caps.bloom {
            actual.bloom = false;
            reasons.push(RenderPolicyReason::BloomUnavailable);
        }
        if actual.studio_ibl && !caps.studio_ibl {
            actual.studio_ibl = false;
            reasons.push(RenderPolicyReason::StudioUnavailable);
        }
        if actual.shading != ShadingMode::SceneLit {
            if actual.lighting != LightingSource::None
                || actual.studio_ibl
                || actual.shadows
                || actual.tone_mapping
            {
                reasons.push(RenderPolicyReason::UnlitDisablesLighting);
            }
            actual.lighting = LightingSource::None;
            actual.studio_ibl = false;
            actual.shadows = false;
            actual.tone_mapping = false;
        }
        actual.environment_background &= actual.studio_ibl;
        let preferred_dimension = match actual.quality {
            QualityProfile::Low => 2048,
            QualityProfile::Balanced => 4096,
            QualityProfile::High => 8192,
        };
        let max_dimension = preferred_dimension
            .min(caps.max_dimension)
            .min(budget.max_dimension);
        if max_dimension < preferred_dimension {
            reasons.push(RenderPolicyReason::DimensionLimited);
        }
        let demand = ResourceDemand {
            alpha_coverage: true,
            base_color: actual.shading != ShadingMode::FlatColor,
            pbr_maps: actual.shading == ShadingMode::SceneLit,
            matcap: actual.shading != ShadingMode::FlatColor,
            studio_ibl: actual.studio_ibl,
        };
        Ok(Self {
            requested: request,
            actual,
            demand,
            max_dimension,
            upload_bytes_per_frame: budget.upload_bytes_per_frame,
            decode_bytes_per_job: budget.decode_bytes_per_job,
            reasons,
        })
    }
    pub fn apply_to_view(
        &self,
        renderer: &StaticSceneRenderer,
        view: &mut StaticSceneView,
    ) -> Result<(), StaticRenderError> {
        let mode = match (self.actual.shading, self.actual.lighting) {
            (ShadingMode::FlatColor, _) => LegacyShading::FlatColor,
            (ShadingMode::SceneLit, LightingSource::StudioLights) => LegacyShading::MaterialPreview,
            (ShadingMode::SceneLit, _) => LegacyShading::Scene,
            _ => LegacyShading::BaseColor,
        };
        renderer.set_studio_environment(
            view,
            self.actual.studio_ibl.then_some(StudioEnvironment {
                background: self.actual.environment_background,
                ..Default::default()
            }),
        )?;
        view.scene_lights_enabled = self.actual.lighting == LightingSource::Scene;
        view.set_shading(ShadingSettings {
            mode,
            exposure: self.actual.exposure,
            tone_mapping: self.actual.tone_mapping,
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_preview_keeps_direct_lights_and_ibl_independent() {
        for (mode, expected) in [
            (LegacyShading::BaseColor, LightingSource::None),
            (LegacyShading::Scene, LightingSource::Scene),
            (LegacyShading::MaterialPreview, LightingSource::StudioLights),
        ] {
            let request = ResolvedRenderPlan::legacy_request(
                ShadingSettings {
                    mode,
                    ..Default::default()
                },
                None,
                ViewPurpose::ModelPreview,
            );
            let plan = ResolvedRenderPlan::resolve(request, Default::default(), Default::default())
                .unwrap();
            assert_eq!(plan.actual.lighting, expected);
            assert!(!plan.actual.studio_ibl);
            assert!(!plan.actual.shadows);
            assert_eq!(plan.actual.tone_mapping, mode != LegacyShading::BaseColor);
        }
    }
    #[test]
    fn display_resolution_never_advances_or_stops_simulation() {
        let mut clock = cell_3d::runtime::PlaybackGroup::new(4.).unwrap();
        for playing in [false, true] {
            clock.playing = playing;
            let before = clock.sample();
            for preset in [
                DisplayPreset::EditFast,
                DisplayPreset::EditPreview,
                DisplayPreset::RuntimeQuality,
                DisplayPreset::AssetStudio,
            ] {
                let plan = ResolvedRenderPlan::resolve(
                    DisplayRequest::preset(preset, ViewPurpose::SceneEdit),
                    Default::default(),
                    Default::default(),
                )
                .unwrap();
                assert_eq!(clock.playing, playing);
                assert_eq!(clock.sample(), before);
                assert_eq!(plan.actual.editor_overlay, true);
                assert!(!plan.actual.shadows);
            }
        }
    }
    #[test]
    fn resolved_demand_reports_fallback_and_budget_constraints() {
        let mut request = DisplayRequest::preset(DisplayPreset::EditFast, ViewPurpose::RunPreview);
        let plan = ResolvedRenderPlan::resolve(
            request,
            RenderPolicyCapabilities {
                flat_color: false,
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();
        assert!(
            plan.reasons
                .contains(&RenderPolicyReason::FlatColorUnavailable)
        );
        assert!(!plan.actual.editor_overlay);
        assert!(!plan.demand.pbr_maps);
        assert!(plan.demand.needs_base_texture(true));
        request = DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::MaterialPreview);
        request.bloom = true;
        let plan = ResolvedRenderPlan::resolve(
            request,
            RenderPolicyCapabilities {
                studio_ibl: false,
                max_dimension: 1024,
                ..Default::default()
            },
            Default::default(),
        )
        .unwrap();
        assert_eq!(plan.max_dimension, 1024);
        assert!(!plan.demand.studio_ibl);
        assert!(!plan.actual.bloom);
        assert_eq!(plan.actual.lighting, LightingSource::StudioLights);
        assert!(
            plan.reasons
                .contains(&RenderPolicyReason::StudioUnavailable)
        );
        request.exposure = f32::NAN;
        assert!(
            ResolvedRenderPlan::resolve(request, Default::default(), Default::default()).is_err()
        );
    }
}
