//! Bounded CPU skinning reference used to validate GPU palettes.

use crate::asset::AssetResult;

pub const MAX_JOINTS: usize = 256;
pub const MAX_INFLUENCES: usize = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JointPaletteMatrix(pub [[f64; 4]; 4]);

impl JointPaletteMatrix {
    pub fn transform_point(self, point: [f64; 3]) -> [f64; 3] {
        let m = self.0;
        [
            m[0][0] * point[0] + m[1][0] * point[1] + m[2][0] * point[2] + m[3][0],
            m[0][1] * point[0] + m[1][1] * point[1] + m[2][1] * point[2] + m[3][1],
            m[0][2] * point[0] + m[1][2] * point[1] + m[2][2] * point[2] + m[3][2],
        ]
    }
}

pub fn skin_positions(
    positions: &[[f64; 3]],
    joints: &[[u16; 4]],
    weights: &[[f64; 4]],
    palette: &[JointPaletteMatrix],
) -> AssetResult<Vec<[f64; 3]>> {
    if positions.len() != joints.len()
        || positions.len() != weights.len()
        || palette.len() > MAX_JOINTS
        || positions.iter().flatten().any(|v| !v.is_finite())
    {
        return Err(crate::asset::AssetError::Invalid("skin streams"));
    }
    let mut output = Vec::with_capacity(positions.len());
    for (position, (indices, influences)) in positions.iter().zip(joints.iter().zip(weights)) {
        if influences.iter().any(|v| !v.is_finite() || *v < 0.)
            || indices
                .iter()
                .any(|index| usize::from(*index) >= palette.len())
        {
            return Err(crate::asset::AssetError::Invalid(
                "skin weights or joint index",
            ));
        }
        let total: f64 = influences.iter().sum();
        if !total.is_finite() || (total - 1.).abs() > 1e-4 {
            return Err(crate::asset::AssetError::Invalid(
                "skin weights must sum to one",
            ));
        }
        let mut value = [0.; 3];
        for (index, weight) in indices.iter().zip(influences) {
            let transformed = palette[usize::from(*index)].transform_point(*position);
            for axis in 0..3 {
                value[axis] += transformed[axis] * *weight;
            }
        }
        if value.iter().any(|v| !v.is_finite()) {
            return Err(crate::asset::AssetError::Invalid("skinned position"));
        }
        output.push(value);
    }
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn translate(x: f64) -> JointPaletteMatrix {
        JointPaletteMatrix([
            [1., 0., 0., 0.],
            [0., 1., 0., 0.],
            [0., 0., 1., 0.],
            [x, 0., 0., 1.],
        ])
    }
    #[test]
    fn cpu_skinning_blends_four_influences_and_rejects_invalid_weights() {
        let result = skin_positions(
            &[[0., 0., 0.]],
            &[[0, 1, 0, 0]],
            &[[0.25, 0.75, 0., 0.]],
            &[translate(2.), translate(6.)],
        )
        .unwrap();
        assert_eq!(result, vec![[5., 0., 0.]]);
        assert!(
            skin_positions(
                &[[0., 0., 0.]],
                &[[0, 1, 0, 0]],
                &[[0.2, 0.2, 0., 0.]],
                &[translate(2.), translate(6.)]
            )
            .is_err()
        );
        assert!(
            skin_positions(
                &[[0., 0., 0.]],
                &[[0, 2, 0, 0]],
                &[[0.5, 0.5, 0., 0.]],
                &[translate(2.), translate(6.)]
            )
            .is_err()
        );
    }
}
