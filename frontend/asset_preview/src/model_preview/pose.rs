//! Sample a disposable Model pose through the canonical animation and projection APIs.
//! The source Model and its resource version remain immutable; only draw transforms/palettes vary.
use cell_3d::{
    animation::AnimationClip,
    asset::{ModelAsset, Transform},
    document::SceneTransform,
    projection::{ModelProjection, ProjectionLimits, Versioned, project_static_model},
};
use std::collections::BTreeMap;

pub(super) fn project_pose(
    model: &Versioned<ModelAsset>,
    clip: &AnimationClip,
    time: f64,
    limits: ProjectionLimits,
) -> Result<ModelProjection, String> {
    // The sampling callback is only called after all track targets have been checked. Unknown
    // channels are an error, not a panic, silent omission or a chance to create author nodes.
    let nodes = model
        .document
        .nodes
        .iter()
        .enumerate()
        .map(|(index, node)| (node.id.clone(), index))
        .collect::<BTreeMap<_, _>>();
    if clip
        .tracks
        .iter()
        .any(|track| !nodes.contains_key(&track.node))
    {
        return Err("动画包含当前模型不存在的节点".into());
    }
    let samples = clip
        .sample(time, |id| {
            let transform = model.document.nodes[nodes[id]].transform;
            SceneTransform {
                translation: transform.translation,
                rotation: transform.rotation,
                scale: transform.scale,
            }
        })
        .map_err(|error| error.to_string())?;
    let mut posed = model.clone();
    for sample in samples {
        posed.document.nodes[nodes[&sample.node]].transform = Transform {
            translation: sample.transform.translation,
            rotation: sample.transform.rotation,
            scale: sample.transform.scale,
        };
    }
    // Canonical projection computes hierarchy worlds, mirrored transforms and per-mesh skin
    // palettes from the sampled joint nodes, while retaining the original primitive identities.
    project_static_model(&posed, limits, &|| false).map_err(|error| error.to_string())
}
