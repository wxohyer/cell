//! Immutable CPU runtime plan for one frozen Recipe input/configuration.
//! Hosts own resource access and persistence. This plan never grants those permissions.
use super::{
    TraceAbi,
    controlled_rough::R1SourceQualification,
    input::*,
    job::RenderJob,
    prepare::{self, PreparationEstimate, PreparedScene},
    tracer::TraceSettings,
};
use crate::core::{device_resources::DeviceResources, frame_resources::FrameResourceLimits};
use cell_3d::render_recipe::RenderRecipeParameters;
use std::sync::Arc;
pub struct RecipeRenderPlan {
    prepared: Arc<PreparedScene>,
    camera: TraceCamera,
    settings: TraceSettings,
    size: (u32, u32),
    spp: u32,
    controlled: bool,
}
impl RecipeRenderPlan {
    /// Estimate with the same source-specific validation used by the constructor.
    /// Allocation/SourceLoader/driver/retirement exclusions remain unchanged.
    pub fn estimate(
        scene: &TraceScene,
        parameters: &RenderRecipeParameters,
        source_origin: [f64; 3],
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<PreparationEstimate> {
        let camera = super::recipe_input::camera_at(parameters, source_origin, [0.; 3])?;
        let settings = super::recipe_input::trace_settings_at(parameters, source_origin, [0.; 3])?;
        let size = (parameters.output.size[0], parameters.output.size[1]);
        let spp = parameters.output.samples_per_pixel;
        if let Some(owner) = Self::controlled_owner(scene, camera, settings, size, spp)? {
            if parameters.output.batch_pixels != 4096 {
                return Err("Controlled normal-view r1 requires its fixed batch profile".into());
            }
            prepare::estimate_controlled_with_cancel(&owner, cancelled)
        } else {
            Self::validate_ordinary_settings(scene, settings)?;
            prepare::estimate_preparation_with_cancel(scene, cancelled)
        }
    }
    pub fn new(
        scene: &TraceScene,
        parameters: &RenderRecipeParameters,
        source_origin: [f64; 3],
        cancelled: &dyn Fn() -> bool,
    ) -> TraceResult<Self> {
        let camera = super::recipe_input::camera_at(parameters, source_origin, [0.; 3])?;
        let settings = super::recipe_input::trace_settings_at(parameters, source_origin, [0.; 3])?;
        let size = (parameters.output.size[0], parameters.output.size[1]);
        let spp = parameters.output.samples_per_pixel;
        let owner = Self::controlled_owner(scene, camera, settings, size, spp)?;
        let controlled = owner.is_some();
        let prepared = if let Some(owner) = owner {
            if parameters.output.batch_pixels != 4096 {
                return Err("Controlled normal-view r1 requires its fixed batch profile".into());
            }
            prepare::prepare_with_qualification(scene, cancelled, Some(&owner))?
        } else {
            Self::validate_ordinary_settings(scene, settings)?;
            prepare::prepare_with_cancel(scene, cancelled)?
        };
        let camera = super::recipe_input::camera_at(parameters, source_origin, prepared.origin())?;
        let settings =
            super::recipe_input::trace_settings_at(parameters, source_origin, prepared.origin())?;
        super::tracer::validate_scene_settings(&prepared, settings)?;
        prepared.validate_solid_camera(camera)?;
        super::camera::frame(camera, size.0, size.1)?;
        Ok(Self {
            prepared: Arc::new(prepared),
            camera,
            settings,
            size,
            spp,
            controlled,
        })
    }
    pub fn camera(&self) -> TraceCamera {
        self.camera
    }
    pub fn settings(&self) -> TraceSettings {
        self.settings
    }
    fn requests_controlled(scene: &TraceScene) -> bool {
        scene.materials.iter().any(|material| {
            material.extensions.clearcoat.weight != 0.
                && material.extensions.clearcoat.roughness != 0.
                && material.extensions.clearcoat.ior != 1.
                && !super::rough_lambert::material_candidate(material)
        })
    }
    fn validate_ordinary_settings(scene: &TraceScene, settings: TraceSettings) -> TraceResult<()> {
        if scene
            .materials
            .iter()
            .any(|m| super::solid::closed_medium(&m.extensions))
        {
            super::tracer::validate_settings(settings)?;
            if settings.debug_mode != 0
                || settings.shadow_catcher.is_some()
                || settings.grounded_background.is_some()
                || settings.diffuse_bounces < settings.max_bounces
                || settings.glossy_bounces < settings.max_bounces
            {
                return Err("Solid glass requires Beauty with full D/G depth and no catcher/grounded background".into());
            }
        }
        if scene
            .materials
            .iter()
            .any(|m| m.extensions.clearcoat.weight != 0.)
        {
            super::tracer::validate_ordinary_coat_settings(settings)?;
        }
        Ok(())
    }
    fn controlled_owner(
        scene: &TraceScene,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
        spp: u32,
    ) -> TraceResult<Option<R1SourceQualification<'_>>> {
        if !Self::requests_controlled(scene) {
            return Ok(None);
        }
        // Keep the previously qualified complete fixture on its exact pipeline.
        // Other intrinsic PBR sources use the ordinary validated renderer plan.
        match R1SourceQualification::check(scene, camera, settings, size, spp, TraceAbi::Compact4) {
            Ok(owner) => Ok(Some(owner)),
            Err(_)
                if scene.materials.iter().all(|m| {
                    let c = m.extensions.clearcoat;
                    c.weight == 0.
                        || c.roughness == 0.
                        || c.ior == 1.
                        || super::rough_lambert::material_candidate(m)
                        || super::rough_pbr::material_candidate(m)
                }) =>
            {
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
    pub fn reconfigured(
        &self,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
        spp: u32,
    ) -> TraceResult<Self> {
        if self.controlled && !self.matches_config(camera, settings, size, spp) {
            return Err("Controlled Recipe requires a newly qualified source plan".into());
        }
        super::tracer::validate_scene_settings(&self.prepared, settings)?;
        super::camera::frame(camera, size.0, size.1)?;
        self.prepared.validate_solid_camera(camera)?;
        if spp == 0 || spp > 65536 {
            return Err("Recipe plan target samples out of range".into());
        }
        Ok(Self {
            prepared: self.prepared.clone(),
            camera,
            settings,
            size,
            spp,
            controlled: self.controlled,
        })
    }
    pub fn matches_config(
        &self,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
        spp: u32,
    ) -> bool {
        self.camera == camera && self.settings == settings && self.size == size && self.spp == spp
    }
    pub fn prepared(&self) -> &Arc<PreparedScene> {
        &self.prepared
    }
    pub fn is_controlled(&self) -> bool {
        self.controlled
    }
    pub fn retained_direct_layout_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
    }
    pub fn create_job(
        &self,
        domain: Arc<DeviceResources>,
        abi: TraceAbi,
        frame_limits: Option<FrameResourceLimits>,
    ) -> TraceResult<RenderJob> {
        if self.controlled {
            RenderJob::from_controlled_plan(
                domain,
                self.prepared.clone(),
                self.camera,
                self.settings,
                self.size,
                self.spp,
                abi,
                frame_limits,
            )
        } else {
            let mut job = RenderJob::new_with_abi(
                domain,
                self.prepared.clone(),
                self.camera,
                self.size.0,
                self.size.1,
                self.spp,
                abi,
            )?;
            job.settings = self.settings;
            Ok(job)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::render_recipe::*;
    fn parameters() -> RenderRecipeParameters {
        RenderRecipeParameters {
            camera: RecipeCamera {
                origin: [0.; 3],
                position: [0., 0., 2.],
                target: [0.; 3],
                up: [0., 1., 0.],
                projection: RecipeProjection::Orthographic { half_height: 0.5 },
                fov_y_degrees: 45.,
                aspect_ratio: None,
                near: 0.01,
                far: None,
            },
            trace: RecipeTrace {
                mask_filter: Default::default(),
                normal_filter: Default::default(),
                sampling: RecipeSampling::CounterHash,
                shadow_catcher: None,
                grounded_background: None,
                seed: 0,
                max_bounces: 2,
                diffuse_bounces: 0,
                glossy_bounces: 2,
                roulette_start: 3,
                environment_rotation_radians: 0.,
                environment_intensity: 1.,
                diagnostic: RecipeDiagnostic::Beauty,
                background: RecipeBackground::Environment,
            },
            output: RecipeOutput {
                display_profile: RecipeDisplayProfile::NarkowiczFit,
                size: [64, 64],
                samples_per_pixel: 1,
                batch_pixels: 4096,
                exposure_ev: 0.,
                denoise: RecipeDenoise::Off,
            },
            stage: RecipeStage::None,
            lighting: RecipeLighting::Source,
            material_overrides: vec![],
        }
    }
    #[test]
    fn controlled_plan_keeps_real_source_and_shares_only_identical_sampling_config() {
        let scene = super::super::controlled_rough::tests::scene();
        let params = parameters();
        let estimate = RecipeRenderPlan::estimate(&scene, &params, [0.; 3], &|| false).unwrap();
        let plan = RecipeRenderPlan::new(&scene, &params, [0.; 3], &|| false).unwrap();
        assert!(
            estimate.managed_peak_bytes > 0
                && plan.is_controlled()
                && plan.prepared.requires_controlled_recipe_plan()
        );
        let shared = plan
            .reconfigured(plan.camera, plan.settings, plan.size, plan.spp)
            .unwrap();
        assert!(Arc::ptr_eq(shared.prepared(), plan.prepared()));
        let mut settings = plan.settings;
        settings.seed = 1;
        assert!(
            plan.reconfigured(plan.camera, settings, plan.size, plan.spp)
                .is_err()
        );
        let mut changed = params.clone();
        changed.trace.seed = 1;
        let rebuilt = RecipeRenderPlan::new(&scene, &changed, [0.; 3], &|| false).unwrap();
        assert_eq!(rebuilt.settings.seed, 1);
        assert!(!Arc::ptr_eq(rebuilt.prepared(), plan.prepared()));
        assert!(
            plan.reconfigured(plan.camera, plan.settings, plan.size, 2)
                .is_err()
        );
        for spp in [2, 16, 64] {
            let mut changed = params.clone();
            changed.output.samples_per_pixel = spp;
            let rebuilt = RecipeRenderPlan::new(&scene, &changed, [0.; 3], &|| false).unwrap();
            assert_eq!(rebuilt.spp, spp);
            assert!(!Arc::ptr_eq(rebuilt.prepared(), plan.prepared()));
            assert!(
                rebuilt
                    .reconfigured(rebuilt.camera, rebuilt.settings, rebuilt.size, spp)
                    .is_ok()
            );
            assert!(
                rebuilt
                    .reconfigured(rebuilt.camera, rebuilt.settings, rebuilt.size, 1)
                    .is_err()
            );
        }
        assert!(
            plan.reconfigured(plan.camera, plan.settings, (32, 32), 1)
                .is_err()
        );
    }
    #[test]
    fn controlled_plan_rejects_out_of_scope_author_parameters_before_preparation() {
        let scene = super::super::controlled_rough::tests::scene();
        for mode in 0..5 {
            let mut params = parameters();
            match mode {
                0 => params.trace.seed = 8,
                1 => params.output.batch_pixels = 1024,
                2 => params.output.samples_per_pixel = 3,
                3 => params.camera.position[0] = 0.1,
                4 => params.trace.max_bounces = 3,
                _ => unreachable!(),
            }
            assert!(
                RecipeRenderPlan::estimate(&scene, &params, [0.; 3], &|| false).is_err(),
                "mode{mode}"
            );
            assert!(
                RecipeRenderPlan::new(&scene, &params, [0.; 3], &|| false).is_err(),
                "mode{mode}"
            );
        }
        assert!(RecipeRenderPlan::new(&scene, &parameters(), [0.; 3], &|| true).is_err());
    }
    #[test]
    fn matched_ior_rough_coat_uses_ordinary_plan_and_preserves_coated_transport() {
        let mut scene = super::super::controlled_rough::tests::scene();
        scene.materials[0].extensions.clearcoat.ior = 1.;
        scene.materials[0].extensions.clearcoat.roughness = 0.5;
        scene.materials[0].extensions.clearcoat.tint = [0.25, 0.5, 1.];
        let before = scene.materials[0].extensions;
        let mut params = parameters();
        params.trace.diffuse_bounces = 2;
        params.trace.seed = 137;
        params.output.size = [32, 16];
        params.output.samples_per_pixel = 7;
        let plan = RecipeRenderPlan::new(&scene, &params, [0.; 3], &|| false).unwrap();
        assert!(!plan.is_controlled());
        assert!(plan.prepared.has_clearcoat());
        assert!(!plan.prepared.requires_controlled_recipe_plan());
        assert_eq!(scene.materials[0].extensions, before);
        let changed = plan
            .reconfigured(plan.camera, plan.settings, (16, 16), 3)
            .unwrap();
        assert!(Arc::ptr_eq(plan.prepared(), changed.prepared()));
    }
    #[test]
    fn ordinary_reconfiguration_updates_plan_without_repacking_scene() {
        let mut scene = super::super::controlled_rough::tests::scene();
        scene.materials[0].extensions.clearcoat.weight = 0.;
        let plan = RecipeRenderPlan::new(&scene, &parameters(), [0.; 3], &|| false).unwrap();
        assert!(!plan.is_controlled());
        let mut settings = plan.settings;
        settings.seed = 23;
        let changed = plan
            .reconfigured(plan.camera, settings, (32, 32), 7)
            .unwrap();
        assert!(Arc::ptr_eq(plan.prepared(), changed.prepared()));
        assert!(changed.matches_config(plan.camera, settings, (32, 32), 7));
        assert!(!changed.matches_config(plan.camera, plan.settings, plan.size, plan.spp));
    }
}
