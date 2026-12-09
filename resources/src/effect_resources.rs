//! Effect-specific resident-resource and static-proxy admission checks shared by commit and reads.
use crate::{ResourceError, ResourceErrorCode};
use cell_3d::{
    asset::{AssetRef, ModelAsset, TextureAsset},
    effects::*,
};
use std::collections::BTreeSet;
fn invalid(s: &str) -> ResourceError {
    ResourceError::new(
        ResourceErrorCode::InvalidTarget,
        "validate Effect resources",
        s,
    )
}
pub fn validate<'a>(
    effect: &EffectAsset,
    textures: impl Fn(AssetRef) -> Option<&'a TextureAsset>,
    models: impl Fn(AssetRef) -> Option<&'a ModelAsset>,
    version: impl Fn(AssetRef) -> Option<cell_3d::projection::ResourceVersion>,
) -> Result<(), ResourceError> {
    let mut texture_bytes = 0u64;
    let mut unique = BTreeSet::new();
    for r in &effect.resources {
        match &r.source {
            EffectResourceSource::Builtin { builtin } => {
                if r.kind != ResourceKind::Texture || !is_builtin_texture(builtin) {
                    return Err(invalid("unknown builtin FX texture"));
                }
                texture_bytes = texture_bytes
                    .checked_add(
                        BUILTIN_TEXTURE_SIZE as u64 * BUILTIN_TEXTURE_SIZE as u64 * 4,
                    )
                    .ok_or_else(|| invalid("FX texture budget overflow"))?;
                for output in effect
                    .emitters
                    .iter()
                    .map(|e| &e.output)
                    .chain(effect.surfaces.iter().map(|s| &s.output))
                    .filter(|o| o.texture == r.id)
                {
                    if let Some(f) = output.flipbook {
                        f.validate_dimensions(BUILTIN_TEXTURE_SIZE, BUILTIN_TEXTURE_SIZE)
                            .map_err(|e| invalid(&e.to_string()))?;
                    }
                }
                continue;
            }
            EffectResourceSource::Alias { .. } => {
                return Err(invalid("unresolved FX resource alias"));
            }
            EffectResourceSource::Asset(_) => {}
        }
        let EffectResourceSource::Asset(reference) = r.source else {
            unreachable!();
        };
        match r.kind {
            ResourceKind::Texture => {
                let t = textures(reference)
                    .ok_or_else(|| invalid("missing or wrong-kind FX texture"))?;
                if t.mips.iter().any(|m| m.width > 2048 || m.height > 2048) {
                    return Err(invalid("FX texture exceeds 2048 pixels"));
                }
                if unique.insert(
                    version(reference).ok_or_else(|| invalid("FX texture version unresolved"))?,
                ) {
                    for m in &t.mips {
                        texture_bytes = texture_bytes
                            .checked_add(m.width as u64 * m.height as u64 * 4)
                            .ok_or_else(|| invalid("FX texture budget overflow"))?;
                    }
                }
                for output in effect
                    .emitters
                    .iter()
                    .map(|e| &e.output)
                    .chain(effect.surfaces.iter().map(|s| &s.output))
                    .filter(|o| o.texture == r.id)
                {
                    if let Some(f) = output.flipbook {
                        let m = t.mips.first().ok_or_else(|| invalid("empty FX texture"))?;
                        f.validate_dimensions(m.width, m.height)
                            .map_err(|e| invalid(&e.to_string()))?;
                    }
                }
            }
            ResourceKind::Model => {
                if models(reference).is_none() {
                    return Err(invalid("missing FX proxy Model"));
                }
            }
        }
    }
    if texture_bytes > 64 * 1024 * 1024 {
        return Err(invalid("FX texture residency exceeds 64 MiB"));
    }
    let mut triangles = 0u64;
    let mut geometry_bytes = 0u64;
    for surface in &effect.surfaces {
        match &surface.geometry {
            SurfaceGeometry::ModelPrimitive {
                model,
                node,
                primitive,
            } => {
                let r = effect
                    .resources
                    .iter()
                    .find(|r| &r.id == model)
                    .ok_or_else(|| invalid("FX proxy resource absent"))?;
                let EffectResourceSource::Asset(reference) = r.source else {
                    return Err(invalid("FX proxy unresolved"));
                };
                let model = models(reference).ok_or_else(|| invalid("FX proxy Model absent"))?;
                if model.skinning.is_some() {
                    return Err(invalid("FX proxy primitives must be static"));
                }
                let mesh = model
                    .nodes
                    .iter()
                    .find(|n| &n.id == node)
                    .and_then(|n| n.mesh.as_ref())
                    .and_then(|id| model.meshes.iter().find(|m| &m.id == id))
                    .ok_or_else(|| invalid("FX proxy node has no mesh"))?;
                let p = mesh
                    .primitives
                    .iter()
                    .find(|p| &p.id == primitive)
                    .ok_or_else(|| invalid("FX proxy primitive does not belong to node"))?;
                if p.texcoords.is_empty() || p.joints.is_some() || p.weights.is_some() {
                    return Err(invalid("FX proxy requires static geometry and UV0"));
                }
                triangles += p.indices.count / 3;
                geometry_bytes += p.positions.count * 20 + p.indices.count * 4;
            }
            SurfaceGeometry::Quad { .. } => {
                triangles += 2;
                geometry_bytes += 4 * 20 + 6 * 4;
            }
            SurfaceGeometry::CylinderShell { segments, .. } => triangles += *segments as u64 * 2,
        }
    }
    if geometry_bytes > 8 * 1024 * 1024 {
        return Err(invalid("FX proxy geometry exceeds 8 MiB"));
    }
    if triangles > 20_000 {
        return Err(invalid("FX proxy geometry exceeds 20000 triangles"));
    }
    Ok(())
}
