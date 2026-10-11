//! Shared scalar anisotropic-metal admission. Authoring remains broader than rendering.
use cell_3d::asset::{AlphaMode, MaterialAsset, MaterialModel};

pub(crate) const PROFILE: &str = "anisotropy requires scalar opaque metallic=1, roughness in [0.1,1], and no clearcoat/transmission; author values retained";

pub(crate) fn validate_material(material: &MaterialAsset) -> Result<(), &'static str> {
    if let MaterialModel::Pbr {
        metallic,
        roughness,
        extensions,
        ..
    } = material.model
    {
        if extensions.anisotropy.strength > 0.
            && !(extensions.anisotropy.strength as f32).is_normal()
        {
            return Err("anisotropy strength outside normal f32 range; author value retained");
        }
        if extensions.anisotropy.strength > 0.
            && extensions.anisotropy.rotation != 0.
            && !(extensions.anisotropy.rotation as f32).is_normal()
        {
            return Err("anisotropy rotation outside normal f32 range; author value retained");
        }
        if extensions.anisotropy.strength > 0.
            && (metallic != 1.
                || !(0.1..=1.).contains(&roughness)
                || !matches!(material.alpha, AlphaMode::Opaque)
                || !material.textures.is_empty()
                || extensions.clearcoat.weight != 0.
                || extensions.transmission.factor != 0.)
        {
            return Err(PROFILE);
        }
    }
    Ok(())
}
