//! Adapts an authorized SceneResourceSnapshot to the platform-independent picker.

use cell_3d::{asset::DecodedPrimitive, picking::*, projection::PrimitiveKey};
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
    fn primitive(&self, key: &PrimitiveKey) -> Result<Arc<PickPrimitive>, PickError> {
        let model = self
            .snapshot
            .resources
            .models
            .get(&key.model.asset)
            .filter(|model| model.version == key.model)
            .ok_or(PickError::MissingPrimitive)?;
        let decoded = model
            .document
            .decode_primitive(&key.primitive, 128 * 1024 * 1024, |block| {
                self.snapshot.blocks.get(&block.blob).map(AsRef::as_ref)
            })
            .map_err(|_| PickError::InvalidGeometry)?;
        pick_primitive(decoded)
    }
}

fn pick_primitive(decoded: DecodedPrimitive) -> Result<Arc<PickPrimitive>, PickError> {
    let positions = Arc::<[[f32; 3]]>::from(decoded.positions.into_boxed_slice());
    let indices = Arc::<[u32]>::from(decoded.indices.into_boxed_slice());
    let normals = decoded
        .normals
        .map(|values| Arc::<[[f32; 3]]>::from(values.into_boxed_slice()));
    let texcoords = decoded
        .texcoords
        .into_iter()
        .next()
        .map(|values| Arc::<[[f32; 2]]>::from(values.into_boxed_slice()));
    PickPrimitive::new(positions, indices, normals, texcoords).map(Arc::new)
}
