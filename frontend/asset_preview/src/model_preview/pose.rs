//! 通过规范动画与投影 API 采样可丢弃模型姿态。
//! 源 Model 及资源版本保持不可变，仅绘制变换/调色板变化。
use cell_3d::{
    animation::AnimationClip,
    asset::ModelAsset,
    projection::{
        ModelProjection, ProjectionLimits, ResourceVersion, Versioned,
        project_static_model_from_asset,
    },
};

pub(super) fn project_pose(
    model: &Versioned<ModelAsset>,
    clip: &AnimationClip,
    time: f64,
    limits: ProjectionLimits,
) -> Result<ModelProjection, String> {
    project_asset_pose(model.version, &model.document, clip, time, limits)
}

pub(crate) fn project_asset_pose(
    version: ResourceVersion,
    model: &ModelAsset,
    clip: &AnimationClip,
    time: f64,
    limits: ProjectionLimits,
) -> Result<ModelProjection, String> {
    let mut posed = model.clone();
    clip.apply_model_pose(&mut posed, time)
        .map_err(|error| error.to_string())?;
    // 规范投影从采样关节节点计算层级世界变换、镜像变换及逐网格蒙皮调色板，
    // 同时保留原图元身份。
    project_static_model_from_asset(version, &posed, limits, &|| false)
        .map_err(|error| error.to_string())
}
