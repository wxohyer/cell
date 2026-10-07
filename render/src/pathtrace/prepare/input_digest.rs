//! One canonical input hash for static and refitted views. Explicit export work;
//! never invoked automatically by a sampling batch or candidate preparation.
use super::*;

fn word_bytes(hash: &mut Sha256, bytes: &[u8]) {
    #[cfg(target_endian = "little")]
    for chunk in bytes.chunks(4096) {
        hash.update(chunk);
    }
    #[cfg(target_endian = "big")]
    {
        let mut scratch = [0u8; 4096];
        for chunk in bytes.chunks(4096) {
            for (from, into) in chunk.chunks_exact(4).zip(scratch.chunks_exact_mut(4)) {
                into.copy_from_slice(&u32::from_ne_bytes(from.try_into().unwrap()).to_le_bytes());
            }
            hash.update(&scratch[..chunk.len()]);
        }
    }
}
fn words(hash: &mut Sha256, bytes: &[u8]) {
    hash.update((bytes.len() as u64).to_le_bytes());
    word_bytes(hash, bytes);
}

pub(super) fn digest(scene: &PreparedScene, refit: Option<&InstanceRefitCandidate>) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(PREPARED_INPUT_PROFILE.as_bytes());
    words(&mut hash, bytemuck::cast_slice(&scene.triangles));
    if let Some(refit) = refit {
        // Match the length prefix and exact word order of a full PreparedScene.
        // The gaps preserve BLAS and material bytes; there is no packed copy.
        hash.update((scene.records.len() as u64 * 16).to_le_bytes());
        let node_start = scene.record_offsets[0] as usize + scene.tlas_root as usize * 3;
        let instance_start = scene.record_offsets[1] as usize;
        let material_start = scene.record_offsets[2] as usize;
        let light_start = scene.record_offsets[3] as usize;
        for bytes in [
            bytemuck::cast_slice::<_, u8>(&scene.records[..node_start]),
            bytemuck::cast_slice::<_, u8>(&refit.nodes),
            bytemuck::cast_slice::<_, u8>(&refit.instances),
            bytemuck::cast_slice::<_, u8>(&scene.records[material_start..light_start]),
            bytemuck::cast_slice::<_, u8>(&refit.lights),
        ] {
            word_bytes(&mut hash, bytes);
        }
        debug_assert_eq!(node_start + refit.nodes.len() * 3, instance_start);
        debug_assert_eq!(instance_start + refit.instances.len() * 10, material_start);
        debug_assert_eq!(light_start + refit.lights.len() * 5, scene.records.len());
    } else {
        words(&mut hash, bytemuck::cast_slice(&scene.records));
    }
    words(&mut hash, bytemuck::cast_slice(&scene.texels));
    for value in scene.record_offsets.into_iter().chain([
        scene.tlas_root,
        scene.env_offset,
        scene.env_width,
        scene.env_height,
    ]) {
        hash.update(value.to_le_bytes());
    }
    let (power, bounds) = refit.map_or((scene.light_power, scene.bounds()), |v| {
        (v.light_power, v.bounds())
    });
    for value in [
        scene.env_intensity,
        scene.env_rotation,
        scene.env_radiance_max,
    ]
    .into_iter()
    .chain(power)
    .chain(bounds[0])
    .chain(bounds[1])
    {
        hash.update(value.to_bits().to_le_bytes());
    }
    for value in scene.origin {
        hash.update(value.to_bits().to_le_bytes());
    }
    hash.finalize().into()
}

impl PreparedScene {
    /// Exact canonical GPU inputs with this owner's derived instance candidate.
    /// This scans all static bytes without allocating. Use on an export worker;
    /// dynamic_digest is cheaper for coalescing and is NOT interchangeable.
    pub fn render_input_digest_with_refit(
        &self,
        refit: &InstanceRefitCandidate,
    ) -> TraceResult<[u8; 32]> {
        if !std::ptr::eq(self, refit.base_scene().as_ref()) {
            return Err("Refit input digest belongs to another prepared scene owner".into());
        }
        Ok(digest(self, Some(refit)))
    }
}
impl InstanceRefitCandidate {
    /// Includes immutable base data and replaced dynamic data, with the same
    /// canonical domain as exclusive refit. Camera/settings/material patches
    /// remain separately qualified by the Host. No byte arrays are duplicated.
    pub fn render_input_digest(&self) -> [u8; 32] {
        digest(&self.base, Some(self))
    }
}

#[cfg(test)]
#[path = "refit_digest_tests.rs"]
mod tests;
