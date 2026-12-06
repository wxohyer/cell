//! 实时烟火层的纯作者参数。

use crate::asset::{AssetError, AssetResult, require};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireDefinition {
    pub grid: FireGridDefinition,
    pub emitter: FireEmitterDefinition,
    pub buoyancy: f32,
    pub flame_brightness: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireGridDefinition {
    pub voxel_size: f32,
    pub max_voxels: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FireEmitterDefinition {
    pub shape: FireEmitterShape,
    /// 预览局部坐标，Y 向上。
    pub position: [f32; 3],
    pub radius: f32,
    pub flame: f32,
    pub heat: f32,
    pub smoke: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FireEmitterShape {
    Sphere,
    Disk,
}

impl FireDefinition {
    pub fn validate(&self) -> AssetResult<()> {
        // 首版实时预览限制驻留体素数量，准入无需创建 GPU 资源。
        if !(4096..=262_144).contains(&self.grid.max_voxels) {
            return Err(AssetError::Budget);
        }
        require(
            (0.02..=4.0).contains(&self.grid.voxel_size),
            "Fire 体素尺寸越界",
        )?;
        require((0.0..=20.0).contains(&self.buoyancy), "Fire 浮力越界")?;
        require(
            (0.0..=20.0).contains(&self.flame_brightness),
            "Fire 火焰亮度越界",
        )?;
        let emitter = &self.emitter;
        require(
            emitter
                .position
                .iter()
                .all(|value| (-100.0..=100.0).contains(value))
                && (0.01..=16.0).contains(&emitter.radius),
            "Fire 发射器位置或半径越界",
        )?;
        require(
            (0.0..=1.0).contains(&emitter.flame)
                && (0.0..=100.0).contains(&emitter.heat)
                && (0.0..=100.0).contains(&emitter.smoke),
            "Fire 发射量越界",
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::asset::{AssetData, AssetDocument};

    const CAMPFIRE: &[u8] = include_bytes!("fixtures/campfire.celleffect");

    #[test]
    fn live_fire_round_trips_without_analytical_layers() {
        let document = AssetDocument::decode(CAMPFIRE).unwrap();
        let AssetData::Effect(effect) = &document.data else {
            panic!("营火样本必须是 Effect 资源");
        };
        assert_eq!(effect.max_particle_candidates().unwrap(), 0);
        assert_eq!(effect.fire.unwrap().emitter.shape, FireEmitterShape::Disk);
        assert!(document.references().is_empty());
        assert_eq!(
            AssetDocument::decode(&document.encode().unwrap()).unwrap(),
            document
        );

        let old = AssetDocument::decode(include_bytes!("fixtures/engine.celleffect")).unwrap();
        let AssetData::Effect(effect) = &old.data else {
            panic!("机械样本必须是 Effect 资源");
        };
        assert!(effect.fire.is_none());
        let encoded = serde_json::to_value(&old).unwrap();
        assert!(encoded["data"]["value"].get("fire").is_none());
    }

    #[test]
    fn live_fire_rejects_invalid_shape_budget_and_values() {
        let encoded: serde_json::Value = serde_json::from_slice(CAMPFIRE).unwrap();
        let mut invalid = encoded.clone();
        invalid["data"]["value"]["fire"] = serde_json::Value::Null;
        assert!(AssetDocument::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
        let mut invalid = encoded.clone();
        invalid["data"]["value"]["fire"]["emitter"]["shape"] = "cone".into();
        assert!(AssetDocument::decode(&serde_json::to_vec(&invalid).unwrap()).is_err());
        let mut invalid = encoded;
        invalid["data"]["value"]["fire"]["grid"]["max_voxels"] = 262_145.into();
        assert!(matches!(
            AssetDocument::decode(&serde_json::to_vec(&invalid).unwrap()),
            Err(AssetError::Budget)
        ));
        let document = AssetDocument::decode(CAMPFIRE).unwrap();
        let AssetData::Effect(effect) = document.data else {
            panic!("营火样本必须是 Effect 资源");
        };
        let mut fire = effect.fire.unwrap();
        fire.flame_brightness = f32::NAN;
        assert!(fire.validate().is_err());
    }

    #[test]
    fn live_fire_rejects_analytical_layers_in_the_same_effect() {
        let mut document =
            AssetDocument::decode(include_bytes!("fixtures/engine.celleffect")).unwrap();
        let AssetData::Effect(effect) = &mut document.data else {
            panic!("机械样本必须是 Effect 资源");
        };
        let campfire = AssetDocument::decode(CAMPFIRE).unwrap();
        let AssetData::Effect(campfire) = campfire.data else {
            panic!("营火样本必须是 Effect 资源");
        };
        effect.fire = campfire.fire;
        assert!(document.encode().is_err());
        assert!(AssetDocument::decode(&serde_json::to_vec(&document).unwrap()).is_err());
    }
}
