//! Shared admission for renderer layers that alias the fixed material tail.
//! Author values remain intact; rendering rejects combinations without a defined layer model.
use cell_3d::asset::PbrExtensions;

pub(crate) fn validate_extensions(e: &PbrExtensions) -> Result<(), &'static str> {
    let anisotropy = e.anisotropy.strength != 0.;
    let sheen = e.sheen.is_enabled();
    let subsurface = e.subsurface.is_enabled();
    if u8::from(anisotropy) + u8::from(sheen) + u8::from(subsurface) > 1 {
        return Err(
            "anisotropy, sheen and subsurface closures cannot share one material in this rendering profile; author values retained",
        );
    }
    if (anisotropy || sheen || subsurface)
        && (e.clearcoat.is_enabled() || e.transmission.factor != 0.)
    {
        return Err(
            "anisotropy, sheen and subsurface cannot be combined with active clearcoat or transmission on one material in this rendering profile; author values retained",
        );
    }
    Ok(())
}
