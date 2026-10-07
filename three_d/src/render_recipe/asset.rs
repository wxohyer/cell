//! Project-owned recipe data. No GPU indices, locators, sessions or generated identities.
use super::*;
use crate::asset::{AssetError, AssetRef, AssetResult};
use db::AssetKind;

pub const RENDER_RECIPE_SCHEMA: &str = "cell.render_recipe";
pub const MAX_RENDER_RECIPE_BYTES: usize = 256 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeSource {
    None,
    Model {
        #[serde(deserialize_with = "required_ref")]
        model: AssetRef,
    },
}
fn required_ref<'de, D: serde::Deserializer<'de>>(d: D) -> Result<AssetRef, D::Error> {
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RequiredRef {
        asset: db::AssetId,
        #[serde(deserialize_with = "super::parameters::required_optional")]
        revision: Option<db::AssetRevisionId>,
    }
    let value = RequiredRef::deserialize(d)?;
    Ok(AssetRef {
        asset: value.asset,
        revision: value.revision,
    })
}
/// Fixed, versioned built-in radiance source; never a local file name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipeBuiltinEnvironment {
    #[serde(rename = "cell.neutral-studio-v1")]
    NeutralStudio,
}
impl RecipeBuiltinEnvironment {
    /// v1 is a constant equirectangular 1x1 source in linear Rec.709/D65,
    /// with RGB radiance [0.04; 3], without studio lights. Intensity/rotation remain the trace authority.
    pub fn constant_radiance(self) -> [f32; 3] {
        match self {
            Self::NeutralStudio => [0.04; 3],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecipeEnvironmentMapping {
    #[serde(rename = "equirectangular-linear-rec709-radiance-v1")]
    EquirectangularLinearRec709Radiance,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum RecipeEnvironment {
    None,
    Builtin {
        profile: RecipeBuiltinEnvironment,
    },
    Texture {
        #[serde(deserialize_with = "required_ref")]
        texture: AssetRef,
        mapping: RecipeEnvironmentMapping,
    },
}
/// Same five parameter contracts as frozen jobs; prepared material indices are absent.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProjectRecipeSettings {
    pub camera: RecipeCamera,
    pub trace: RecipeTrace,
    pub output: RecipeOutput,
    pub stage: RecipeStage,
    pub lighting: RecipeLighting,
}
impl ProjectRecipeSettings {
    /// Convert already validated author settings into a transient frozen request.
    pub fn parameters(&self) -> RenderRecipeParameters {
        RenderRecipeParameters {
            camera: self.camera.clone(),
            trace: self.trace.clone(),
            output: self.output.clone(),
            stage: self.stage.clone(),
            lighting: self.lighting.clone(),
            material_overrides: vec![],
        }
    }
    pub fn validate(&self) -> AssetResult<()> {
        // Bound variable collections before the shared validator's temporary copy.
        if let RecipeStage::Parts { recipe } = &self.stage {
            recipe.validate().map_err(AssetError::Invalid)?;
        }
        if let RecipeLighting::Lights { recipe } = &self.lighting {
            recipe.validate().map_err(AssetError::Invalid)?;
        }
        self.parameters().validate().map_err(AssetError::Invalid)
    }
}
impl Default for ProjectRecipeSettings {
    fn default() -> Self {
        Self {
            camera: RecipeCamera {
                origin: [0.; 3],
                position: [0., 1., 4.],
                target: [0.; 3],
                up: [0., 1., 0.],
                projection: RecipeProjection::Perspective,
                fov_y_degrees: 45.,
                aspect_ratio: None,
                near: 0.01,
                far: None,
            },
            trace: RecipeTrace {
                mask_filter: RecipeMaskFilter::default(),
                normal_filter: RecipeNormalFilter::default(),
                sampling: RecipeSampling::CounterHash,
                shadow_catcher: None,
                grounded_background: None,
                seed: 0,
                max_bounces: 6,
                diffuse_bounces: 4,
                glossy_bounces: 4,
                roulette_start: 3,
                environment_rotation_radians: 0.,
                environment_intensity: 1.,
                diagnostic: RecipeDiagnostic::Beauty,
                background: RecipeBackground::Environment,
            },
            output: RecipeOutput {
                display_profile: RecipeDisplayProfile::NarkowiczFit,
                size: [512, 512],
                samples_per_pixel: 64,
                batch_pixels: 4096,
                exposure_ev: 0.,
                denoise: RecipeDenoise::Off,
            },
            stage: RecipeStage::None,
            lighting: RecipeLighting::Source,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AuthorRecipeDefinition {
    pub source: RecipeSource,
    pub environment: RecipeEnvironment,
    pub settings: ProjectRecipeSettings,
}
impl AuthorRecipeDefinition {
    pub fn validate(&self) -> AssetResult<()> {
        self.settings.validate()
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RenderRecipeAsset {
    pub format_generation: String,
    pub schema_id: String,
    pub schema_version: u32,
    pub source: RecipeSource,
    pub environment: RecipeEnvironment,
    pub settings: ProjectRecipeSettings,
}
impl Default for RenderRecipeAsset {
    fn default() -> Self {
        Self::new()
    }
}
impl RenderRecipeAsset {
    /// A complete, typed interaction candidate. Capture once when author state
    /// changes; this is not another document, identity or persistent envelope.
    pub fn definition(&self) -> AuthorRecipeDefinition {
        AuthorRecipeDefinition {
            source: self.source.clone(),
            environment: self.environment.clone(),
            settings: self.settings.clone(),
        }
    }

    pub fn new() -> Self {
        Self {
            format_generation: crate::FORMAT_GENERATION.into(),
            schema_id: RENDER_RECIPE_SCHEMA.into(),
            schema_version: crate::CURRENT_SCHEMA_VERSION,
            source: RecipeSource::None,
            environment: RecipeEnvironment::None,
            settings: ProjectRecipeSettings::default(),
        }
    }
    pub fn validate(&self) -> AssetResult<()> {
        if self.format_generation != crate::FORMAT_GENERATION
            || self.schema_id != RENDER_RECIPE_SCHEMA
            || self.schema_version != crate::CURRENT_SCHEMA_VERSION
        {
            return Err(AssetError::Unsupported);
        }
        self.settings.validate()
    }
    /// Unbound is valid author data, but may not be submitted for rendering.
    pub fn require_bound_source(&self) -> AssetResult<AssetRef> {
        self.validate()?;
        match self.source {
            RecipeSource::Model { model } => Ok(model),
            RecipeSource::None => Err(AssetError::Invalid("render recipe source is unbound")),
        }
    }
    pub fn references(&self) -> Vec<(AssetRef, AssetKind)> {
        let mut refs = vec![];
        if let RecipeSource::Model { model } = self.source {
            refs.push((model, AssetKind::Model));
        }
        if let RecipeEnvironment::Texture { texture, .. } = self.environment {
            refs.push((texture, AssetKind::Texture));
        }
        refs
    }
    pub fn decode(bytes: &[u8]) -> AssetResult<Self> {
        if bytes.len() > MAX_RENDER_RECIPE_BYTES {
            return Err(AssetError::Budget);
        }
        // Bound layout and reject duplicates before allocating typed vectors.
        strict_json(bytes)?;
        let asset: Self = serde_json::from_slice(bytes)?;
        asset.validate()?;
        Ok(asset)
    }
    pub fn encode(&self) -> AssetResult<Vec<u8>> {
        self.validate()?;
        let bytes = serde_json::to_vec_pretty(self)?;
        if bytes.len() > MAX_RENDER_RECIPE_BYTES {
            return Err(AssetError::Budget);
        }
        Ok(bytes)
    }
}

// Streaming admission runs before typed serde collection allocation.
fn strict_json(bytes: &[u8]) -> AssetResult<()> {
    use serde::de::{self, DeserializeSeed, MapAccess, SeqAccess, Visitor};
    use std::{cell::Cell, collections::BTreeSet, fmt};
    struct Value<'a> {
        depth: usize,
        nodes: &'a Cell<usize>,
    }
    impl<'de> DeserializeSeed<'de> for Value<'_> {
        type Value = ();
        fn deserialize<D: de::Deserializer<'de>>(self, d: D) -> Result<(), D::Error> {
            let count = self.nodes.get() + 1;
            if self.depth > 16 || count > 8192 {
                self.nodes.set(8193);
                return Err(de::Error::custom("recipe JSON layout budget"));
            }
            self.nodes.set(count);
            d.deserialize_any(self)
        }
    }
    impl<'de> Visitor<'de> for Value<'_> {
        type Value = ();
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("bounded strict recipe JSON")
        }
        fn visit_bool<E: de::Error>(self, _: bool) -> Result<(), E> {
            Ok(())
        }
        fn visit_i64<E: de::Error>(self, _: i64) -> Result<(), E> {
            Ok(())
        }
        fn visit_u64<E: de::Error>(self, _: u64) -> Result<(), E> {
            Ok(())
        }
        fn visit_f64<E: de::Error>(self, v: f64) -> Result<(), E> {
            if v.is_finite() {
                Ok(())
            } else {
                Err(de::Error::custom("nonfinite recipe JSON"))
            }
        }
        fn visit_str<E: de::Error>(self, _: &str) -> Result<(), E> {
            Ok(())
        }
        fn visit_unit<E: de::Error>(self) -> Result<(), E> {
            Ok(())
        }
        fn visit_seq<A: SeqAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
            while a
                .next_element_seed(Value {
                    depth: self.depth + 1,
                    nodes: self.nodes,
                })?
                .is_some()
            {}
            Ok(())
        }
        fn visit_map<A: MapAccess<'de>>(self, mut a: A) -> Result<(), A::Error> {
            let mut keys = BTreeSet::new();
            while let Some(key) = a.next_key::<String>()? {
                if !keys.insert(key) {
                    return Err(de::Error::custom("duplicate recipe JSON key"));
                }
                a.next_value_seed(Value {
                    depth: self.depth + 1,
                    nodes: self.nodes,
                })?;
            }
            Ok(())
        }
    }
    let nodes = Cell::new(0);
    let mut d = serde_json::Deserializer::from_slice(bytes);
    Value {
        depth: 0,
        nodes: &nodes,
    }
    .deserialize(&mut d)
    .map_err(|e| {
        if nodes.get() > 8192 {
            AssetError::Budget
        } else {
            AssetError::Json(e)
        }
    })?;
    d.end()?;
    Ok(())
}

#[cfg(test)]
#[path = "asset_tests.rs"]
mod tests;
