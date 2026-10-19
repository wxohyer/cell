//! Author command error adapter for the shared Effect resource validator.
use cell_3d::{
    asset::{AssetRef, ModelAsset, TextureAsset},
    effects::EffectAsset,
};
use cell_project::{ProjectCommandError, ProjectErrorCode};

pub fn validate<'a>(
    effect: &EffectAsset,
    textures: impl Fn(AssetRef) -> Option<&'a TextureAsset>,
    models: impl Fn(AssetRef) -> Option<&'a ModelAsset>,
    version: impl Fn(AssetRef) -> Option<cell_3d::projection::ResourceVersion>,
) -> Result<(), ProjectCommandError> {
    cell_resources::effect_resources::validate(effect, textures, models, version).map_err(|error| {
        ProjectCommandError::new(ProjectErrorCode::InvalidTarget, error.provider_message())
    })
}
