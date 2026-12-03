//! Disposable model viewport staging on an owned, already projected trace input.
use super::{input::*, input_layout};
use cell_3d::{
    projection::WorldBounds,
    render_recipe::{
        RecipeStage, StagePart, StageRecipe, estimate_stage_geometry, generate_stage_geometry,
        stage_part_transform,
    },
};
use math::core::Affine3d;
use std::mem::size_of;

fn add(a: usize, b: usize) -> TraceResult<usize> {
    a.checked_add(b).ok_or("Model stage layout overflow".into())
}

/// Bound temporary copies made by the viewport Host and its DTO validation.
pub fn stage_parameter_copy_upper_bytes(stage: &RecipeStage) -> TraceResult<usize> {
    let RecipeStage::Parts { recipe } = stage else {
        return Ok(0);
    };
    recipe.validate().map_err(str::to_owned)?;
    recipe
        .parts
        .len()
        .checked_mul(4 * size_of::<StagePart>())
        .ok_or("Model stage parameter layout overflow".into())
}

fn visible_parts(recipe: &StageRecipe) -> impl Iterator<Item = &StagePart> {
    recipe.parts.iter().filter(|p| recipe.enabled && p.visible)
}

/// The old Model stays charged by the Host while these replacement arrays,
/// generated geometry and the largest generator scratch allocation coexist.
pub fn estimate_model_preview_stage(
    scene: &TraceScene,
    recipe: &StageRecipe,
) -> TraceResult<usize> {
    recipe.validate().map_err(str::to_owned)?;
    let count = visible_parts(recipe).count();
    if count == 0 {
        return Ok(0);
    }
    let mut bytes = 0;
    for (len, slot, limit) in [
        (scene.meshes.len(), size_of::<TraceMesh>(), 16_384),
        (scene.instances.len(), size_of::<TraceInstance>(), 65_536),
        (scene.materials.len(), size_of::<TraceMaterial>(), 4_096),
    ] {
        let len = add(len, count)?;
        if len > limit {
            return Err("Model stage scene exceeds trace object budget".into());
        }
        bytes = add(bytes, len * slot)?;
    }
    let mut scratch = 0;
    for part in visible_parts(recipe) {
        let estimate = estimate_stage_geometry(part).map_err(|error| error.to_string())?;
        let geometry = usize::try_from(estimate.retained_bytes)
            .map_err(|_| "Model stage geometry layout overflow")?;
        bytes = add(bytes, add(geometry, part.kind.label().len() * 2)?)?;
        scratch = scratch.max(
            usize::try_from(estimate.scratch_bytes).map_err(|_| "Model stage scratch overflow")?,
        );
    }
    add(bytes, scratch)
}

pub(super) fn compose(
    scene: &mut TraceScene,
    recipe: &StageRecipe,
    bounds: WorldBounds,
    origin: [f64; 3],
    allowance: usize,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<()> {
    if cancelled() {
        return Err("Model stage composition cancelled".into());
    }
    let forecast = estimate_model_preview_stage(scene, recipe)?;
    if forecast > allowance {
        return Err("Model stage exceeds admitted composition layout".into());
    }
    if forecast == 0 {
        return Ok(());
    }
    let count = visible_parts(recipe).count();
    let mut meshes = input_layout::reserve(scene.meshes.len() + count)?;
    let mut materials = input_layout::reserve(scene.materials.len() + count)?;
    let mut instances = input_layout::reserve(scene.instances.len() + count)?;
    meshes.append(&mut scene.meshes);
    materials.append(&mut scene.materials);
    instances.append(&mut scene.instances);
    for part in visible_parts(recipe) {
        let estimate = estimate_stage_geometry(part).map_err(|error| error.to_string())?;
        let geometry =
            generate_stage_geometry(part, cancelled).map_err(|error| error.to_string())?;
        if input_layout::geometry_bytes(&geometry, true, cancelled)? as u64
            > estimate.retained_bytes
        {
            return Err("Model stage geometry exceeded its admitted layout".into());
        }
        let transform = stage_part_transform(recipe, part, bounds.min, bounds.max);
        let translation = std::array::from_fn(|axis| transform.translation[axis] - origin[axis]);
        let columns = Affine3d::from_scale_rotation_translation(
            transform.scale,
            transform.rotation,
            translation,
        )
        .columns();
        let world = std::array::from_fn(|column| {
            let [x, y, z] = columns[column];
            [x, y, z, if column == 3 { 1. } else { 0. }]
        });
        instances.push(TraceInstance {
            mesh: meshes.len(),
            material: materials.len(),
            world,
        });
        meshes.push(TraceMesh {
            name: input_layout::copy_string(part.kind.label(), cancelled)?,
            geometry,
        });
        let [r, g, b] = part.color;
        materials.push(TraceMaterial {
            name: input_layout::copy_string(part.kind.label(), cancelled)?,
            base_color: [r, g, b, 1.],
            roughness: part.roughness,
            metallic: part.metallic,
            double_sided: true,
            ..Default::default()
        });
    }
    scene.meshes = meshes;
    scene.materials = materials;
    scene.instances = instances;
    Ok(())
}
