//! Bounded CPU skinning reference used to validate GPU palettes.

use crate::{
    asset::{AssetResult, LocalId},
    document::SceneTransform,
};
use serde::{Deserialize, Serialize};

pub const MAX_JOINTS: usize = 256;
pub const MAX_INFLUENCES: usize = 4;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skeleton {
    pub id: LocalId,
    pub joints: Vec<LocalId>,
    pub parents: Vec<Option<u16>>,
    pub rest_pose: Vec<SceneTransform>,
}

impl Skeleton {
    pub fn validate(&self) -> AssetResult<()> {
        if self.joints.is_empty()
            || self.joints.len() > MAX_JOINTS
            || self.parents.len() != self.joints.len()
            || self.rest_pose.len() != self.joints.len()
        {
            return Err(crate::asset::AssetError::Invalid("skeleton topology"));
        }
        let mut ids = std::collections::BTreeSet::new();
        for (index, joint) in self.joints.iter().enumerate() {
            if !ids.insert(joint)
                || self.parents[index]
                    .is_some_and(|parent| usize::from(parent) >= self.joints.len())
            {
                return Err(crate::asset::AssetError::Invalid("skeleton joint identity"));
            }
            self.rest_pose[index]
                .validate()
                .map_err(|_| crate::asset::AssetError::Invalid("skeleton rest pose"))?;
        }
        for start in 0..self.joints.len() {
            let mut seen = std::collections::BTreeSet::new();
            let mut current = Some(start);
            while let Some(index) = current {
                if !seen.insert(index) {
                    return Err(crate::asset::AssetError::Invalid("skeleton cycle"));
                }
                current = self.parents[index].map(usize::from);
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinBinding {
    pub skeleton: LocalId,
    pub joint_nodes: Vec<LocalId>,
    /// Column-major inverse-bind matrices in the same order as JOINTS indices.
    pub inverse_bind: Vec<[[f64; 4]; 4]>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinnedModel {
    pub skeleton: Skeleton,
    pub bindings: Vec<SkinBinding>,
}

impl SkinnedModel {
    pub fn validate(&self) -> AssetResult<()> {
        self.skeleton.validate()?;
        if self.bindings.is_empty() || self.bindings.len() > MAX_JOINTS {
            return Err(crate::asset::AssetError::Invalid("skinned model bindings"));
        }
        for binding in &self.bindings {
            binding.validate(&self.skeleton)?;
        }
        Ok(())
    }
}

impl SkinBinding {
    pub fn validate(&self, skeleton: &Skeleton) -> AssetResult<()> {
        skeleton.validate()?;
        if self.skeleton != skeleton.id
            || self.joint_nodes.len() != self.inverse_bind.len()
            || self.joint_nodes.len() != skeleton.joints.len()
            || self
                .inverse_bind
                .iter()
                .flatten()
                .flatten()
                .any(|v| !v.is_finite())
        {
            return Err(crate::asset::AssetError::Invalid("skin binding"));
        }
        Ok(())
    }
}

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

    #[test]
    fn skeleton_keeps_joint_order_and_rejects_cycles_or_mismatched_inverse_bind() {
        let joints = vec![
            LocalId::new("root").unwrap(),
            LocalId::new("child").unwrap(),
        ];
        let skeleton = Skeleton {
            id: LocalId::new("skeleton").unwrap(),
            joints: joints.clone(),
            parents: vec![None, Some(0)],
            rest_pose: vec![SceneTransform::default(); 2],
        };
        skeleton.validate().unwrap();
        let binding = SkinBinding {
            skeleton: skeleton.id.clone(),
            joint_nodes: joints,
            inverse_bind: vec![[[1., 0., 0., 0.]; 4]; 2],
        };
        binding.validate(&skeleton).unwrap();
        assert!(
            Skeleton {
                parents: vec![Some(1), Some(0)],
                ..skeleton.clone()
            }
            .validate()
            .is_err()
        );
        assert!(
            SkinBinding {
                inverse_bind: vec![[[1., 0., 0., 0.]; 4]],
                ..binding
            }
            .validate(&skeleton)
            .is_err()
        );
    }
}
