//! Adapts an authorized SceneResourceSnapshot to the platform-independent picker.

use cell_3d::{asset::DecodedPrimitive, picking::*, projection::GeometrySourceKey};
use std::sync::Arc;

use crate::SceneResourceSnapshot;

pub struct SnapshotPickGeometry<'a> {
    snapshot: &'a SceneResourceSnapshot,
}

impl<'a> SnapshotPickGeometry<'a> {
    pub fn new(snapshot: &'a SceneResourceSnapshot) -> Self {
        Self { snapshot }
    }
}

impl PickGeometrySource for SnapshotPickGeometry<'_> {
    fn primitive(&self, key: &GeometrySourceKey) -> Result<Arc<PickPrimitive>, PickError> {
        self.primitive_with_budget(key, 128 * 1024 * 1024)
    }
    fn primitive_with_budget(
        &self,
        key: &GeometrySourceKey,
        max_bytes: u64,
    ) -> Result<Arc<PickPrimitive>, PickError> {
        let max_bytes = max_bytes.min(128 * 1024 * 1024);
        if let GeometrySourceKey::Generated(key) = key {
            let prepared = self
                .snapshot
                .prepared
                .generated(key)
                .ok_or(PickError::MissingPrimitive)?;
            return pick_primitive(&prepared, max_bytes);
        }
        let key = key.model().ok_or(PickError::MissingPrimitive)?;
        let model = self
            .snapshot
            .resources
            .models
            .get(&key.model.asset)
            .filter(|model| model.version == key.model)
            .ok_or(PickError::MissingPrimitive)?;
        if let Some(prepared) = self.snapshot.prepared.primitive(key, &model.document) {
            if model
                .document
                .primitive_output_bytes(&key.primitive)
                .map_err(|_| PickError::InvalidGeometry)?
                > max_bytes
            {
                return Err(PickError::Budget);
            }
            return pick_primitive(&prepared, max_bytes);
        }
        let decoded = model
            .document
            .decode_primitive(&key.primitive, max_bytes, |block| {
                self.snapshot.blocks.get(&block.blob).map(AsRef::as_ref)
            })
            .map_err(|error| {
                if matches!(error, cell_3d::asset::AssetError::Budget) {
                    PickError::Budget
                } else {
                    PickError::InvalidGeometry
                }
            })?;
        pick_primitive(&decoded, max_bytes)
    }
}

fn pick_primitive(
    decoded: &DecodedPrimitive,
    max_bytes: u64,
) -> Result<Arc<PickPrimitive>, PickError> {
    let positions = Arc::<[[f32; 3]]>::from(decoded.positions.clone().into_boxed_slice());
    let indices = Arc::<[u32]>::from(decoded.indices.clone().into_boxed_slice());
    let normals = decoded
        .normals
        .as_ref()
        .map(|values| Arc::<[[f32; 3]]>::from(values.clone().into_boxed_slice()));
    let texcoords = decoded
        .texcoords
        .iter()
        .next()
        .map(|values| Arc::<[[f32; 2]]>::from(values.clone().into_boxed_slice()));
    PickPrimitive::new_with_budget(positions, indices, normals, texcoords, max_bytes).map(Arc::new)
}
