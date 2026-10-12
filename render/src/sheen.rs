//! Renderer-only admission and packing for the scalar microfiber layer.
//! It does not edit author data or acquire resources.
use cell_3d::asset::PbrExtensions;

pub(crate) fn record(e: &PbrExtensions) -> Result<Option<[f32; 4]>, &'static str> {
    e.sheen
        .validate()
        .map_err(|_| "invalid sheen author parameters")?;
    if !e.sheen.is_enabled() {
        return Ok(None);
    }
    if e.clearcoat.weight != 0. || e.transmission.factor != 0. {
        return Err(
            "sheen cannot be combined with active clearcoat or transmission in this rendering profile; author values retained",
        );
    }
    let color = e.sheen.tint.map(|v| v * e.sheen.weight);
    if e.sheen
        .tint
        .into_iter()
        .zip(color)
        .any(|(source, v)| source != 0. && (!(1. / 4294967296. ..=1.).contains(&v)))
    {
        return Err(
            "sheen weighted tint outside the finite scalar rendering profile; author values retained",
        );
    }
    Ok(Some([
        color[0] as f32,
        color[1] as f32,
        color[2] as f32,
        e.sheen.roughness.max(0.001) as f32,
    ]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_3d::asset::PbrSheen;
    #[test]
    fn disabled_fields_are_retained_and_packing_does_not_alias_other_closures() {
        let mut e = PbrExtensions::NEUTRAL;
        e.sheen = PbrSheen {
            weight: 0.,
            roughness: 0.25,
            tint: [0.2, 0.4, 0.8],
        };
        assert_eq!(record(&e), Ok(None));
        e.sheen.weight = 0.5;
        assert_eq!(record(&e), Ok(Some([0.1, 0.2, 0.4, 0.25])));
        e.clearcoat.weight = 0.1;
        assert!(record(&e).unwrap_err().contains("clearcoat"));
        e.clearcoat.weight = 0.;
        e.transmission.factor = 0.1;
        assert!(record(&e).is_err());
        e.transmission.factor = 0.;
        e.sheen.tint[0] = f64::MIN_POSITIVE;
        assert!(record(&e).is_err());
        e.sheen.weight = 1e-300;
        e.sheen.tint = [1e-300; 3];
        assert!(
            record(&e).is_err(),
            "positive author products must not disappear through f64 underflow"
        );
        e.sheen.weight = 0.;
        assert_eq!(record(&e), Ok(None));
    }
}
