//! Sample a disposable Model pose through the canonical animation and projection APIs.
//! The source Model and its resource version remain immutable; only draw transforms/palettes vary.
use cell_3d::{
    animation::AnimationClip,
    asset::ModelAsset,
    projection::{ModelProjection, ProjectionLimits, Versioned, project_static_model},
};

pub(super) fn project_pose(
    model: &Versioned<ModelAsset>,
    clip: &AnimationClip,
    time: f64,
    limits: ProjectionLimits,
) -> Result<ModelProjection, String> {
    let mut posed = model.clone();
    clip.apply_model_pose(&mut posed.document, time)
        .map_err(|error| error.to_string())?;
    // Canonical projection computes hierarchy worlds, mirrored transforms and per-mesh skin
    // palettes from the sampled joint nodes, while retaining the original primitive identities.
    project_static_model(&posed, limits, &|| false).map_err(|error| error.to_string())
}
