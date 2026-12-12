//! Pure conversion of frozen Recipe parameters into the prepared scene frame.
//! Hosts retain source identity, permissions, output policy and job lifecycle.
use super::{
    input::{TraceCamera, TraceProjection, TraceResult},
    tracer::TraceSettings,
};
use cell_3d::render_recipe::{
    RecipeBackground, RecipeDiagnostic, RecipeProjection, RecipeTrace, RenderRecipeParameters,
};

/// Translation from the captured Recipe frame to a scene rebased by the Host and prepare.
/// Subtract origins before adding relative coordinates; never construct large absolute f32 positions.
fn frame_delta(
    parameters: &RenderRecipeParameters,
    source_origin: [f64; 3],
    prepared_origin: [f64; 3],
) -> TraceResult<[f64; 3]> {
    if !source_origin
        .iter()
        .chain(&prepared_origin)
        .all(|v| v.is_finite())
    {
        return Err("invalid Recipe source or prepared origin".into());
    }
    let delta = std::array::from_fn(|i| {
        (parameters.camera.origin[i] - source_origin[i]) - prepared_origin[i]
    });
    if !delta.iter().all(|v| v.is_finite()) {
        return Err("Recipe frame translation overflow".into());
    }
    Ok(delta)
}

/// Preserve fixed optics while converting once to the actual prepared frame.
/// `source_origin` is the f64 origin subtracted from model instances and lights by the input bridge;
/// `prepared_origin` is prepare's origin in that already-relative scene.
pub fn camera_at(
    parameters: &RenderRecipeParameters,
    source_origin: [f64; 3],
    prepared_origin: [f64; 3],
) -> TraceResult<TraceCamera> {
    parameters.validate().map_err(str::to_owned)?;
    let delta = frame_delta(parameters, source_origin, prepared_origin)?;
    let c = &parameters.camera;
    let mut position = c.position;
    let mut target = c.target;
    for i in 0..3 {
        // Preserve original f32 bits, including negative zero, when the effective frame is unchanged.
        if delta[i] != 0. {
            position[i] = (f64::from(position[i]) + delta[i]) as f32;
            target[i] = (f64::from(target[i]) + delta[i]) as f32;
        }
    }
    if !position.iter().chain(&target).all(|v| v.is_finite()) || position == target {
        return Err("Recipe camera cannot be represented in the prepared f32 frame".into());
    }
    let forward = std::array::from_fn::<_, 3, _>(|i| f64::from(target[i]) - f64::from(position[i]));
    let up = c.up.map(f64::from);
    if [
        forward[1] * up[2] - forward[2] * up[1],
        forward[2] * up[0] - forward[0] * up[2],
        forward[0] * up[1] - forward[1] * up[0],
    ]
    .iter()
    .all(|v| *v == 0.)
    {
        return Err("Recipe camera axes collapse in the prepared f32 frame".into());
    }
    Ok(TraceCamera {
        position,
        target,
        up: c.up,
        projection: match c.projection {
            RecipeProjection::Perspective => TraceProjection::Perspective,
            RecipeProjection::Orthographic { half_height } => {
                TraceProjection::Orthographic { half_height }
            }
        },
        fov_y: c.fov_y_degrees,
        aspect_ratio: c.aspect_ratio,
        near: c.near,
        far: c.far,
    })
}

/// Field mapping only, without validation or origin conversion. Frozen-request callers validate
/// their complete Recipe first; use `trace_settings_at` when converting to a prepared frame.
pub fn map_trace_settings(t: &RecipeTrace) -> TraceSettings {
    TraceSettings {
        mask_filter: t.mask_filter,
        normal_filter: t.normal_filter,
        sampling: t.sampling,
        grounded_background: t.grounded_background,
        shadow_catcher: t.shadow_catcher,
        seed: t.seed,
        max_bounces: t.max_bounces,
        diffuse_bounces: t.diffuse_bounces,
        glossy_bounces: t.glossy_bounces,
        roulette_start: t.roulette_start,
        conservative_roulette: false,
        adaptive_background: false,
        environment_rotation: t.environment_rotation_radians,
        environment_intensity: t.environment_intensity,
        debug_mode: match t.diagnostic {
            RecipeDiagnostic::Beauty => 0,
            RecipeDiagnostic::Normals => 1,
            RecipeDiagnostic::Depth => 2,
        },
        hide_rect_lights_from_camera: false,
        background_mode: match t.background {
            RecipeBackground::Environment => 0,
            RecipeBackground::White => 1,
            RecipeBackground::Gray => 2,
            RecipeBackground::Black => 3,
            RecipeBackground::Transparent => 4,
        },
        filter_glossy: match t.normal_filter {
            cell_3d::render_recipe::RecipeNormalFilter::Renormalize => 0.5,
            cell_3d::render_recipe::RecipeNormalFilter::UnitMeanVmfGgx => 0.5,
        },
        clamp_direct: 0.0,
        clamp_indirect: 10.0,
    }
}

/// Validate the complete request and rebase receiver/background coordinates in the same f64 frame
/// as `camera_at`. No source reading, stage composition, exposure, SPP or denoising is executed.
pub fn trace_settings_at(
    parameters: &RenderRecipeParameters,
    source_origin: [f64; 3],
    prepared_origin: [f64; 3],
) -> TraceResult<TraceSettings> {
    parameters.validate().map_err(str::to_owned)?;
    let delta = frame_delta(parameters, source_origin, prepared_origin)?;
    let mut settings = map_trace_settings(&parameters.trace);
    if let Some(catcher) = settings.shadow_catcher {
        settings.shadow_catcher = Some(catcher.rebase(delta[1]).map_err(str::to_owned)?);
    }
    if let Some(dome) = settings.grounded_background {
        settings.grounded_background = Some(dome.rebase(delta).map_err(str::to_owned)?);
    }
    Ok(settings)
}

#[cfg(test)]
#[path = "recipe_input_tests.rs"]
mod tests;
