//! Complete, device-independent parameters for a frozen render request.
//! Hosts own provenance/envelopes and map these fields to their renderer.
use super::{GroundedBackground, ShadowCatcher, StageRecipe, StudioRecipe};
use serde::{Deserialize, Serialize};

pub(super) fn required_optional<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    deserializer: D,
) -> Result<Option<T>, D::Error> {
    Option::<T>::deserialize(deserializer)
}

/// The exact rebase frame used when capturing the camera. Origin is encoded as
/// IEEE-754 hex words: JSON/JavaScript number parsing must not change a frame by
/// one ULP. Position/target/up remain the renderer's original f32 values.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeCamera {
    #[serde(rename = "origin_f64_bits", with = "origin_bits")]
    pub origin: [f64; 3],
    pub position: [f32; 3],
    pub target: [f32; 3],
    pub up: [f32; 3],
    pub projection: RecipeProjection,
    pub fov_y_degrees: f32,
    #[serde(deserialize_with = "required_optional")]
    pub aspect_ratio: Option<f32>,
    pub near: f32,
    #[serde(deserialize_with = "required_optional")]
    pub far: Option<f32>,
}
mod origin_bits {
    use serde::{Deserialize, Serialize};
    pub fn serialize<S: serde::Serializer>(
        value: &[f64; 3],
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        value
            .map(|v| format!("{:016x}", v.to_bits()))
            .serialize(serializer)
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> Result<[f64; 3], D::Error> {
        let words = <[String; 3]>::deserialize(deserializer)?;
        let mut origin = [0.; 3];
        for (word, value) in words.iter().zip(&mut origin) {
            if word.len() != 16
                || !word
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            {
                return Err(serde::de::Error::custom(
                    "camera origin requires three lowercase f64 hex words",
                ));
            }
            *value =
                f64::from_bits(u64::from_str_radix(word, 16).map_err(serde::de::Error::custom)?);
        }
        if !origin.iter().all(|value| value.is_finite()) {
            return Err(serde::de::Error::custom("camera origin must be finite"));
        }
        Ok(origin)
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeProjection {
    Perspective,
    Orthographic { half_height: f32 },
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeBackground {
    Environment,
    White,
    Gray,
    Black,
    Transparent,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeDiagnostic {
    Beauty,
    Normals,
    Depth,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RecipeDenoise {
    Off,
    Oidn,
    OidnPrefiltered,
}
/// Versioned progressive sampling. Changing targets never reorders the prefix.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipeSampling {
    #[serde(rename = "counter-hash-v1")]
    CounterHash,
    #[serde(rename = "sobol4-shuffled-scrambled-v1")]
    Sobol4,
}
impl RecipeSampling {
    pub const ALL: &'static [Self] = &[Self::CounterHash, Self::Sobol4];
    pub fn key(self) -> &'static str {
        match self {
            Self::CounterHash => "counter-hash-v1",
            Self::Sobol4 => "sobol4-shuffled-scrambled-v1",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::CounterHash => "独立随机",
            Self::Sobol4 => "低差异 · Sobol",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|v| v.key() == key)
    }
}
/// Primary Mask material texture strategy; does not edit authored alpha or mip data.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipeMaskFilter {
    #[default]
    #[serde(rename = "mip-threshold-v1")]
    MipThreshold,
    #[serde(rename = "primary-base-material-v1")]
    PrimaryBase,
}
impl RecipeMaskFilter {
    pub const ALL: &'static [Self] = &[Self::MipThreshold, Self::PrimaryBase];
    pub fn key(self) -> &'static str {
        match self {
            Self::MipThreshold => "mip-threshold-v1",
            Self::PrimaryBase => "primary-base-material-v1",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::MipThreshold => "原有 mip",
            Self::PrimaryBase => "基底超采样 · 实验",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|v| v.key() == key)
    }
}
/// Optional primary normal-mip filtering. This is a derived quality policy, not authored roughness.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipeNormalFilter {
    #[default]
    #[serde(rename = "renormalize-v1")]
    Renormalize,
    #[serde(rename = "unit-mean-vmf-ggx-code-v1")]
    UnitMeanVmfGgx,
}
impl RecipeNormalFilter {
    pub const ALL: &'static [Self] = &[Self::Renormalize, Self::UnitMeanVmfGgx];
    pub fn key(self) -> &'static str {
        match self {
            Self::Renormalize => "renormalize-v1",
            Self::UnitMeanVmfGgx => "unit-mean-vmf-ggx-code-v1",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::Renormalize => "原有滤波",
            Self::UnitMeanVmfGgx => "高光抗锯齿 · 实验",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|v| v.key() == key)
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeTrace {
    pub mask_filter: RecipeMaskFilter,
    pub normal_filter: RecipeNormalFilter,
    pub sampling: RecipeSampling,
    #[serde(deserialize_with = "required_optional")]
    pub shadow_catcher: Option<ShadowCatcher>,
    #[serde(deserialize_with = "required_optional")]
    pub grounded_background: Option<GroundedBackground>,
    pub seed: u32,
    pub max_bounces: u32,
    pub diffuse_bounces: u32,
    pub glossy_bounces: u32,
    pub roulette_start: u32,
    pub environment_rotation_radians: f32,
    pub environment_intensity: f32,
    pub diagnostic: RecipeDiagnostic,
    pub background: RecipeBackground,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeOutput {
    pub display_profile: RecipeDisplayProfile,
    pub size: [u32; 2],
    pub samples_per_pixel: u32,
    pub batch_pixels: u32,
    pub exposure_ev: f32,
    pub denoise: RecipeDenoise,
}
/// Working RGB is linear; these profiles produce display-linear RGB before sRGB encoding.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipeDisplayProfile {
    #[default]
    #[serde(rename = "narkowicz-fit-srgb-v1")]
    NarkowiczFit,
    #[serde(rename = "linear-clamp-srgb-v1")]
    LinearClamp,
}
impl RecipeDisplayProfile {
    pub const ALL: &'static [Self] = &[Self::NarkowiczFit, Self::LinearClamp];
    pub fn key(self) -> &'static str {
        match self {
            Self::NarkowiczFit => "narkowicz-fit-srgb-v1",
            Self::LinearClamp => "linear-clamp-srgb-v1",
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::NarkowiczFit => "高光压缩",
            Self::LinearClamp => "线性检查",
        }
    }
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|v| v.key() == key)
    }
}
/// Simple floor/pedestal identify the existing model-bound compositions. Parts
/// is an explicitly edited recipe; no preset is reapplied during replay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeStage {
    None,
    Floor,
    Pedestal,
    Parts { recipe: StageRecipe },
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeLighting {
    Source,
    None,
    Studio,
    LightBox,
    Lights { recipe: StudioRecipe },
}
/// Index is meaningful only within the exact input qualified by the Host's
/// prepared-input digest. It is not a persistent Model slot or author identity.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecipeMaterialOverride {
    pub index: u32,
    pub metallic: f32,
    pub roughness: f32,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderRecipeParameters {
    pub camera: RecipeCamera,
    pub trace: RecipeTrace,
    pub output: RecipeOutput,
    pub stage: RecipeStage,
    pub lighting: RecipeLighting,
    pub material_overrides: Vec<RecipeMaterialOverride>,
}
impl RenderRecipeParameters {
    pub fn validate(&self) -> Result<(), &'static str> {
        let c = &self.camera;
        if !c.origin.iter().all(|v| v.is_finite())
            || !c
                .position
                .iter()
                .chain(&c.target)
                .chain(&c.up)
                .all(|v| v.is_finite())
            || !c.fov_y_degrees.is_finite()
            || !(0. ..179.).contains(&c.fov_y_degrees)
            || c.fov_y_degrees == 0.
            || c.aspect_ratio.is_some_and(|v| !v.is_finite() || v <= 0.)
            || !c.near.is_finite()
            || c.near < 0.
            || c.far.is_some_and(|v| !v.is_finite() || v <= c.near)
            || matches!(c.projection, RecipeProjection::Orthographic { half_height } if !half_height.is_finite() || half_height <= 0.)
        {
            return Err("invalid recipe camera frame or optics");
        }
        let forward = std::array::from_fn::<_, 3, _>(|i| c.target[i] as f64 - c.position[i] as f64);
        let up = c.up.map(f64::from);
        let cross = [
            forward[1] * up[2] - forward[2] * up[1],
            forward[2] * up[0] - forward[0] * up[2],
            forward[0] * up[1] - forward[1] * up[0],
        ];
        if cross.iter().all(|v| *v == 0.) {
            return Err("degenerate recipe camera axes");
        }
        let t = &self.trace;
        if let Some(catcher) = t.shadow_catcher {
            catcher.validate()?;
            if !matches!(self.stage, RecipeStage::None) {
                return Err("independent shadow receiver requires no stage");
            }
            if t.background == RecipeBackground::Environment {
                return Err("shadow receiver requires a solid or transparent background");
            }
        }
        if let Some(dome) = t.grounded_background {
            dome.validate()?;
        }
        if !(1..=32).contains(&t.max_bounces)
            || t.diffuse_bounces > 32
            || t.glossy_bounces > 32
            || t.roulette_start > 32
            || !t.environment_rotation_radians.is_finite()
            || !t.environment_intensity.is_finite()
            || t.environment_intensity < 0.
        {
            return Err("invalid recipe tracing settings");
        }
        let o = &self.output;
        if o.size.iter().any(|v| *v == 0 || *v > 8192)
            || !(1..=65536).contains(&o.samples_per_pixel)
            || o.batch_pixels == 0
            || o.batch_pixels > 1_048_576
            || !o.exposure_ev.is_finite()
            || !(-20. ..=20.).contains(&o.exposure_ev)
        {
            return Err("invalid bounded recipe output");
        }
        if let RecipeStage::Parts { recipe } = &self.stage {
            recipe.validate()?;
        }
        if let RecipeLighting::Lights { recipe } = &self.lighting {
            recipe.validate()?;
        }
        if self.material_overrides.len() > 128 {
            return Err("recipe material override budget exceeded");
        }
        for (at, patch) in self.material_overrides.iter().enumerate() {
            if patch.index >= 4096
                || !patch.metallic.is_finite()
                || !patch.roughness.is_finite()
                || !(0. ..=1.).contains(&patch.metallic)
                || !(0. ..=1.).contains(&patch.roughness)
                || self.material_overrides[..at]
                    .iter()
                    .any(|old| old.index == patch.index)
            {
                return Err("invalid or repeated recipe material target");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parameters() -> RenderRecipeParameters {
        RenderRecipeParameters {
            camera: RecipeCamera {
                origin: [f64::from_bits(0x43ab_cdef_1234_5678), 1e18, -0.],
                position: [1., 2., 4.],
                target: [0.; 3],
                up: [0., 1., 0.],
                projection: RecipeProjection::Orthographic { half_height: 2. },
                fov_y_degrees: 45.,
                aspect_ratio: Some(2.),
                near: 0.1,
                far: Some(100.),
            },
            trace: RecipeTrace {
                mask_filter: RecipeMaskFilter::default(),
                normal_filter: RecipeNormalFilter::default(),
                sampling: RecipeSampling::CounterHash,
                shadow_catcher: None,
                grounded_background: Some(GroundedBackground {
                    capture_height: 3.1,
                    radius: 21.35,
                    ground_height: -1.25,
                    center: [0.75, -2.5],
                }),
                seed: 31,
                max_bounces: 6,
                diffuse_bounces: 4,
                glossy_bounces: 4,
                roulette_start: 3,
                environment_rotation_radians: 0.8,
                environment_intensity: 1.2,
                diagnostic: RecipeDiagnostic::Beauty,
                background: RecipeBackground::Transparent,
            },
            output: RecipeOutput {
                display_profile: RecipeDisplayProfile::NarkowiczFit,
                size: [128, 64],
                samples_per_pixel: 16,
                batch_pixels: 4096,
                exposure_ev: 0.5,
                denoise: RecipeDenoise::Off,
            },
            stage: RecipeStage::Parts {
                recipe: StageRecipe::from_preset(super::super::StagePreset::ArchNiche),
            },
            lighting: RecipeLighting::Lights {
                recipe: StudioRecipe::from_preset(super::super::StudioPreset::Product),
            },
            material_overrides: vec![RecipeMaterialOverride {
                index: 0,
                metallic: 0.2,
                roughness: 0.7,
            }],
        }
    }
    #[test]
    fn mask_filter_profiles_are_required_and_versioned() {
        for &profile in RecipeMaskFilter::ALL {
            let mut p = parameters();
            p.trace.mask_filter = profile;
            let mut json = serde_json::to_value(&p).unwrap();
            assert_eq!(
                serde_json::from_value::<RenderRecipeParameters>(json.clone()).unwrap(),
                p
            );
            assert_eq!(RecipeMaskFilter::from_key(profile.key()), Some(profile));
            json["trace"]["mask_filter"] = serde_json::json!("unknown-mask-filter");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json.clone()).is_err());
            json["trace"].as_object_mut().unwrap().remove("mask_filter");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json).is_err());
        }
    }
    #[test]
    fn normal_filter_profiles_are_required_and_roundtrip_as_derived_trace_policy() {
        for &profile in RecipeNormalFilter::ALL {
            let mut p = parameters();
            p.trace.normal_filter = profile;
            let mut json = serde_json::to_value(&p).unwrap();
            assert_eq!(
                serde_json::from_value::<RenderRecipeParameters>(json.clone()).unwrap(),
                p
            );
            assert_eq!(RecipeNormalFilter::from_key(profile.key()), Some(profile));
            json["trace"]["normal_filter"] = serde_json::json!("unknown-normal-filter");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json.clone()).is_err());
            json["trace"]
                .as_object_mut()
                .unwrap()
                .remove("normal_filter");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json).is_err());
        }
    }
    #[test]
    fn display_profiles_are_required_versioned_output_policy() {
        for &profile in RecipeDisplayProfile::ALL {
            let mut p = parameters();
            p.output.display_profile = profile;
            let mut json = serde_json::to_value(&p).unwrap();
            assert_eq!(
                serde_json::from_value::<RenderRecipeParameters>(json.clone()).unwrap(),
                p
            );
            assert_eq!(RecipeDisplayProfile::from_key(profile.key()), Some(profile));
            json["output"]["display_profile"] = serde_json::json!("aces-filmic");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json.clone()).is_err());
            json["output"]
                .as_object_mut()
                .unwrap()
                .remove("display_profile");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json).is_err());
        }
    }
    #[test]
    fn versioned_sampling_roundtrips_and_rejects_missing_or_unknown_profiles() {
        for sampling in RecipeSampling::ALL {
            let mut p = parameters();
            p.trace.sampling = *sampling;
            p.validate().unwrap();
            let bytes = serde_json::to_vec(&p).unwrap();
            let decoded: RenderRecipeParameters = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(decoded, p);
            let mut json = serde_json::to_value(&p).unwrap();
            json["trace"]["sampling"] = serde_json::json!("unknown-sampling-profile");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json).is_err());
            let mut json = serde_json::to_value(&p).unwrap();
            json["trace"].as_object_mut().unwrap().remove("sampling");
            assert!(serde_json::from_value::<RenderRecipeParameters>(json).is_err());
        }
    }
    #[test]
    fn receiver_snapshot_is_explicit_and_rejects_unsupported_composites() {
        let mut p = parameters();
        p.stage = RecipeStage::None;
        p.trace.shadow_catcher = Some(ShadowCatcher { ground_height: -2. });
        p.validate().unwrap();
        assert_eq!(
            serde_json::from_slice::<RenderRecipeParameters>(&serde_json::to_vec(&p).unwrap())
                .unwrap(),
            p
        );
        p.trace.background = RecipeBackground::Environment;
        assert!(p.validate().is_err());
        p.trace.background = RecipeBackground::Transparent;
        p.stage = RecipeStage::Floor;
        assert!(p.validate().is_err());
        let mut json = serde_json::to_value(parameters()).unwrap();
        json["trace"]
            .as_object_mut()
            .unwrap()
            .remove("shadow_catcher");
        assert!(serde_json::from_value::<RenderRecipeParameters>(json).is_err());
    }
    #[test]
    fn auxiliary_prefilter_is_explicit_and_roundtrips_without_backend_support() {
        for mode in [
            RecipeDenoise::Off,
            RecipeDenoise::Oidn,
            RecipeDenoise::OidnPrefiltered,
        ] {
            let mut p = parameters();
            p.output.denoise = mode;
            p.validate().unwrap();
            let json = serde_json::to_vec(&p).unwrap();
            let decoded: RenderRecipeParameters = serde_json::from_slice(&json).unwrap();
            assert_eq!(decoded.output.denoise, mode);
        }
    }
    #[test]
    fn parameters_roundtrip_preserve_exact_frame_and_explicit_nullability() {
        let p = parameters();
        p.validate().unwrap();
        let bytes = serde_json::to_vec(&p).unwrap();
        let parsed: RenderRecipeParameters = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(parsed, p);
        assert_eq!(
            parsed.camera.origin.map(f64::to_bits),
            p.camera.origin.map(f64::to_bits)
        );
        let mut missing = serde_json::to_value(&p).unwrap();
        missing["trace"]
            .as_object_mut()
            .unwrap()
            .remove("grounded_background");
        assert!(serde_json::from_value::<RenderRecipeParameters>(missing).is_err());
        let mut value = serde_json::to_value(&p).unwrap();
        value["camera"]["far"] = serde_json::Value::Null;
        assert!(serde_json::from_value::<RenderRecipeParameters>(value.clone()).is_ok());
        value["camera"].as_object_mut().unwrap().remove("far");
        assert!(serde_json::from_value::<RenderRecipeParameters>(value).is_err());
    }
    #[test]
    fn unknown_fields_and_invalid_parameters_are_rejected() {
        let mut value = serde_json::to_value(parameters()).unwrap();
        value["trace"]["hidden_light"] = true.into();
        assert!(serde_json::from_value::<RenderRecipeParameters>(value).is_err());
        let mut p = parameters();
        p.material_overrides.push(p.material_overrides[0].clone());
        assert!(p.validate().is_err());
        let mut p = parameters();
        p.camera.target = p.camera.position;
        assert!(p.validate().is_err());
        let mut p = parameters();
        p.output.batch_pixels = 0;
        assert!(p.validate().is_err());
        let mut p = parameters();
        p.camera.origin[0] = f64::INFINITY;
        assert!(p.validate().is_err());
        let mut p = parameters();
        p.output.exposure_ev = f32::NAN;
        assert!(p.validate().is_err());
    }
}
