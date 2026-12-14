//! Resolve user requests against implemented features and a consumer's admitted limits.
use super::{
    ShadingMode as RendererShading, ShadingSettings, StaticRenderError, StaticSceneRenderer,
    StaticSceneView, StudioEnvironment,
};
use cell_3d::display::*;

/// Screen-space filters only. They do not select lights, change materials,
/// request extra texture roles, or alter the scene's single-sample depth.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RasterFilters {
    pub edge_antialiasing: bool,
    /// Enable normal-footprint filtering and conductor IBL compensation in lit passes.
    pub high_quality_pbr: bool,
}
impl RasterFilters {
    pub fn for_quality(quality: QualityProfile) -> Self {
        Self {
            edge_antialiasing: quality != QualityProfile::Low,
            high_quality_pbr: quality == QualityProfile::High,
        }
    }

    pub(super) fn for_shading(self, mode: RendererShading) -> Self {
        Self {
            high_quality_pbr: self.high_quality_pbr
                && matches!(
                    mode,
                    RendererShading::Scene | RendererShading::MaterialPreview
                ),
            ..self
        }
    }
}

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
            shadows: true,
            bloom: true,
            max_dimension: 8192,
        }
    }
}
#[derive(Clone, Copy, Debug)]
/// Limits the resolved view extent. Upload and CPU preparation use the Host's
/// shared `FrameResourceBudget`, passed to `apply_to_view_with_budget` at execution.
pub struct RenderPolicyBudget {
    pub max_dimension: u32,
}
impl Default for RenderPolicyBudget {
    fn default() -> Self {
        Self {
            max_dimension: 8192,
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
    pub reasons: Vec<RenderPolicyReason>,
}
impl ResolvedRenderPlan {
    pub fn resolve(
        request: DisplayRequest,
        caps: RenderPolicyCapabilities,
        budget: RenderPolicyBudget,
    ) -> Result<Self, StaticRenderError> {
        if !request.studio_light_intensity.is_finite()
            || !(0. ..=16.).contains(&request.studio_light_intensity)
            || !request.environment_intensity.is_finite()
            || !(0. ..=16.).contains(&request.environment_intensity)
            || !request.environment_rotation_radians.is_finite()
            || !request.exposure.is_finite()
            || !(0. ..=crate::display::MAX_EXPOSURE_GAIN).contains(&request.exposure)
            || request.exposure == 0.
            || caps.max_dimension == 0
            || budget.max_dimension == 0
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
            reasons,
        })
    }
    pub fn apply_to_view(
        &self,
        renderer: &StaticSceneRenderer,
        view: &mut StaticSceneView,
    ) -> Result<(), StaticRenderError> {
        self.apply_to_view_inner(renderer, view, None).map(|_| ())
    }
    /// Atomically defer all display settings when first-time IBL cannot fit this frame.
    pub fn apply_to_view_with_budget(
        &self,
        renderer: &StaticSceneRenderer,
        view: &mut StaticSceneView,
        budget: &mut crate::core::frame_resources::FrameResourceBudget,
    ) -> Result<bool, StaticRenderError> {
        self.apply_to_view_inner(renderer, view, Some(budget))
    }
    fn apply_to_view_inner(
        &self,
        renderer: &StaticSceneRenderer,
        view: &mut StaticSceneView,
        budget: Option<&mut crate::core::frame_resources::FrameResourceBudget>,
    ) -> Result<bool, StaticRenderError> {
        if !self.actual.exposure.is_finite()
            || !(0. ..=crate::display::MAX_EXPOSURE_GAIN).contains(&self.actual.exposure)
            || self.actual.exposure == 0.
        {
            return Err(StaticRenderError::NonFinite);
        }
        if [
            self.actual.studio_light_intensity,
            self.actual.environment_intensity,
        ]
        .iter()
        .any(|v| !v.is_finite() || !(0. ..=16.).contains(v))
            || !self.actual.environment_rotation_radians.is_finite()
        {
            return Err(StaticRenderError::NonFinite);
        }
        let mode = match (self.actual.shading, self.actual.lighting) {
            (ShadingMode::FlatColor, _) => RendererShading::FlatColor,
            (ShadingMode::SceneLit, LightingSource::StudioLights) => {
                RendererShading::MaterialPreview
            }
            (ShadingMode::SceneLit, _) => RendererShading::Scene,
            _ => RendererShading::BaseColor,
        };
        let studio = self.actual.studio_ibl.then_some(StudioEnvironment {
            intensity: self.actual.environment_intensity,
            rotation_radians: self.actual.environment_rotation_radians,
            background: self.actual.environment_background,
        });
        let shadows = self
            .actual
            .shadows
            .then_some(super::DirectionalShadowSettings {
                resolution: match self.actual.quality {
                    QualityProfile::Low => 512,
                    QualityProfile::Balanced => 1024,
                    QualityProfile::High => 2048,
                },
                ..Default::default()
            });
        if let Some(settings) = shadows {
            settings.validate()?;
        }
        let applied = if let Some(budget) = budget {
            renderer.set_studio_environment_with_budget(view, studio, budget)?
        } else {
            renderer.set_studio_environment(view, studio)?;
            true
        };
        if !applied {
            return Ok(false);
        }
        // Publish the filter selection atomically with the lighting request. A
        // deferred IBL upload must not change how the previous view is resolved.
        view.set_directional_shadows(shadows)?;
        view.set_raster_quality(self.actual.quality);
        view.set_bloom(self.actual.bloom);
        view.set_preview_light_intensity(self.actual.studio_light_intensity)?;
        view.scene_lights_enabled = self.actual.lighting == LightingSource::Scene;
        view.set_shading(ShadingSettings {
            mode,
            exposure: self.actual.exposure,
            tone_mapping: self.actual.tone_mapping,
        });
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quality_separates_display_aa_from_lit_material_filtering() {
        for (quality, edge, pbr) in [
            (QualityProfile::Low, false, false),
            (QualityProfile::Balanced, true, false),
            (QualityProfile::High, true, true),
        ] {
            let request = DisplayRequest {
                quality,
                ..DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::SceneEdit)
            };
            let plan = ResolvedRenderPlan::resolve(
                request,
                RenderPolicyCapabilities {
                    max_dimension: 1536,
                    ..Default::default()
                },
                Default::default(),
            )
            .unwrap();
            assert_eq!(plan.max_dimension, 1536);
            assert_eq!(plan.reasons, vec![RenderPolicyReason::DimensionLimited]);
            assert_eq!(plan.actual, request);
            let filters = RasterFilters::for_quality(plan.actual.quality);
            assert_eq!(filters.edge_antialiasing, edge);
            assert_eq!(
                filters.for_shading(RendererShading::Scene).high_quality_pbr,
                pbr
            );
            assert!(
                !filters
                    .for_shading(RendererShading::BaseColor)
                    .high_quality_pbr
            );
            assert!(
                !filters
                    .for_shading(RendererShading::FlatColor)
                    .high_quality_pbr
            );
        }
    }
    #[test]
    fn current_shading_requests_keep_direct_lighting_and_ibl_independent() {
        for (shading, lighting, ibl) in [
            (ShadingMode::FlatColor, LightingSource::None, false),
            (ShadingMode::UnlitTextured, LightingSource::None, false),
            (ShadingMode::SceneLit, LightingSource::Scene, false),
            (ShadingMode::SceneLit, LightingSource::StudioLights, false),
            (ShadingMode::SceneLit, LightingSource::None, true),
        ] {
            let request = DisplayRequest {
                shading,
                lighting,
                studio_ibl: ibl,
                shadows: false,
                tone_mapping: shading == ShadingMode::SceneLit,
                ..DisplayRequest::preset(DisplayPreset::EditPreview, ViewPurpose::SceneEdit)
            };
            let plan = ResolvedRenderPlan::resolve(request, Default::default(), Default::default())
                .unwrap();
            assert_eq!(plan.actual, request);
            assert_eq!(plan.demand.studio_ibl, ibl);
            assert_eq!(plan.demand.pbr_maps, shading == ShadingMode::SceneLit);
            assert!(plan.reasons.is_empty());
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
                assert!(plan.actual.editor_overlay);
                assert_eq!(
                    plan.actual.shadows,
                    matches!(
                        preset,
                        DisplayPreset::EditPreview | DisplayPreset::RuntimeQuality
                    )
                );
            }
        }
    }
    #[test]
    fn bloom_request_is_admitted_independently_of_exposure() {
        let mut request =
            DisplayRequest::preset(DisplayPreset::RuntimeQuality, ViewPurpose::RunPreview);
        request.bloom = true;
        let plan =
            ResolvedRenderPlan::resolve(request, Default::default(), Default::default()).unwrap();
        assert!(plan.actual.bloom);
        assert_eq!(plan.actual.exposure, request.exposure);
        assert!(!plan.reasons.contains(&RenderPolicyReason::BloomUnavailable));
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
                bloom: false,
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
    #[test]
    fn output_exposure_accepts_ev20_gain_and_rejects_above_the_contract() {
        let mut request =
            DisplayRequest::preset(DisplayPreset::AssetStudio, ViewPurpose::MaterialPreview);
        request.exposure = crate::display::exposure_gain(20.).unwrap();
        let plan =
            ResolvedRenderPlan::resolve(request, Default::default(), Default::default()).unwrap();
        assert_eq!(plan.actual.exposure, 1_048_576.);
        request.exposure = 1_048_577.;
        assert!(
            ResolvedRenderPlan::resolve(request, Default::default(), Default::default()).is_err()
        );
    }
}
