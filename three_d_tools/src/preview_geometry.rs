//! Bounded canonical packaging for Host preview geometry. No Catalog IDs,
//! Project publication, rendering, file IO or arbitrary verified-array wrapper.
use crate::{ImportControl, ImportError, ImportResult};
use cell_3d::asset::*;
use db::BlobId;
use std::{mem::size_of, sync::Arc};

const ROLE: &str = "preview-geometry";
const NODE: &str = "preview-node";
const MESH: &str = "preview-mesh";
const PRIMITIVE: &str = "preview-primitive";

#[derive(Clone, Copy, Debug)]
pub struct PreviewGeometryLimits {
    pub max_vertices: usize,
    pub max_indices: usize,
    pub max_encoded_bytes: usize,
}
impl Default for PreviewGeometryLimits {
    fn default() -> Self {
        Self {
            max_vertices: 65_536,
            max_indices: 196_608,
            max_encoded_bytes: MAX_BLOB_BYTES as usize,
        }
    }
}
/// Logical allocation upper bounds for this single-primitive wrapper. Source
/// arrays and Host resource/projection containers are separate. Includes the
/// fixed descriptor validation/fingerprint scratch, not allocator/stack overhead.
#[derive(Clone, Copy, Debug)]
pub struct PreviewGeometryEstimate {
    pub encoded_bytes: usize,
    pub decoded_bytes: usize,
    pub metadata_bytes_upper: usize,
    pub scratch_bytes_upper: usize,
}
impl PreviewGeometryEstimate {
    pub fn managed_peak_bytes(self) -> ImportResult<usize> {
        checked_add(
            checked_add(self.encoded_bytes, self.decoded_bytes)?,
            checked_add(self.metadata_bytes_upper, self.scratch_bytes_upper)?,
        )
    }
}
pub struct CanonicalPreviewGeometry {
    pub model: ModelAsset,
    pub bytes: Vec<u8>,
    pub verified: Arc<VerifiedPrimitive>,
}

pub fn estimate_preview_geometry(
    geometry: &DecodedPrimitive,
    name: &str,
    limits: PreviewGeometryLimits,
) -> ImportResult<PreviewGeometryEstimate> {
    if name.trim().is_empty() || name.len() > 256 || name.chars().any(char::is_control) {
        return Err(ImportError::Invalid("preview geometry name".into()));
    }
    let n = geometry.positions.len();
    if n == 0
        || n > limits.max_vertices
        || geometry.indices.is_empty()
        || geometry.indices.len() > limits.max_indices
        || !geometry.indices.len().is_multiple_of(3)
        || geometry.texcoords.len() > 4
    {
        return Err(ImportError::Budget("preview geometry counts"));
    }
    if geometry.joints.is_some() || geometry.weights.is_some() {
        return Err(ImportError::Unsupported(
            "preview geometry skin streams require a skeleton".into(),
        ));
    }
    for len in geometry
        .normals
        .as_ref()
        .map(Vec::len)
        .into_iter()
        .chain(geometry.tangents.as_ref().map(Vec::len))
        .chain(geometry.colors.as_ref().map(Vec::len))
        .chain(geometry.texcoords.iter().map(Vec::len))
    {
        if len != n {
            return Err(ImportError::Invalid(
                "preview geometry attribute count".into(),
            ));
        }
    }
    let mut encoded = checked_add(checked_mul(n, 12)?, checked_mul(geometry.indices.len(), 4)?)?;
    let streams = 2
        + usize::from(geometry.normals.is_some())
        + usize::from(geometry.tangents.is_some())
        + usize::from(geometry.colors.is_some())
        + geometry.texcoords.len();
    for stride in geometry
        .normals
        .iter()
        .map(|_| 12)
        .chain(geometry.tangents.iter().map(|_| 16))
        .chain(geometry.colors.iter().map(|_| 16))
        .chain(geometry.texcoords.iter().map(|_| 8))
    {
        encoded = checked_add(encoded, checked_mul(n, stride)?)?;
    }
    // This wrapper emits one canonical block. Even a permissive Host limit
    // cannot widen the formal per-block maximum.
    if encoded > limits.max_encoded_bytes || encoded as u64 > MAX_BLOB_BYTES {
        return Err(ImportError::Budget("preview geometry bytes"));
    }
    // Canonical attribute arrays request exact counts. Keep a conservative 2×
    // payload allowance; the Result collector's UV headers may start at four.
    let decoded = checked_add(
        checked_mul(encoded, 2)?,
        size_of::<DecodedPrimitive>() + 4 * size_of::<Vec<[f32; 2]>>(),
    )?;
    // One Model, node, mesh, primitive and block; all stream chunks have one fixed
    // role, IDs are fixed short strings, name <=256 bytes. Exact-sized factories
    // do not create an input-proportional descriptor or serialization buffer.
    let metadata = size_of::<CanonicalPreviewGeometry>()
        + size_of::<ModelNode>()
        + size_of::<ModelMesh>()
        + size_of::<MeshPrimitive>()
        + size_of::<DataBlock>()
        + size_of::<VerifiedPrimitive>()
        + 4 * size_of::<usize>()
        + 256
        + 512
        + geometry.texcoords.len() * size_of::<TypedStream>()
        + streams * (size_of::<BlobSpan>() + ROLE.len());
    Ok(PreviewGeometryEstimate {
        encoded_bytes: encoded,
        decoded_bytes: decoded,
        metadata_bytes_upper: metadata,
        scratch_bytes_upper: 64 * 1024,
    })
}

pub fn encode_preview_geometry(
    geometry: &DecodedPrimitive,
    name: &str,
    limits: PreviewGeometryLimits,
    control: &ImportControl<'_>,
) -> ImportResult<CanonicalPreviewGeometry> {
    control.check()?;
    let estimate = estimate_preview_geometry(geometry, name, limits)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(estimate.encoded_bytes)
        .map_err(|_| ImportError::Budget("preview geometry allocation"))?;
    let mut writer = Writer { bytes, control };
    let positions = writer.floats(&geometry.positions, ElementFormat::F32x3)?;
    let normals = geometry
        .normals
        .as_ref()
        .map(|v| writer.floats(v, ElementFormat::F32x3))
        .transpose()?;
    let tangents = geometry
        .tangents
        .as_ref()
        .map(|v| writer.floats(v, ElementFormat::F32x4))
        .transpose()?;
    let colors = geometry
        .colors
        .as_ref()
        .map(|v| writer.floats(v, ElementFormat::F32x4))
        .transpose()?;
    let mut texcoords = Vec::new();
    texcoords
        .try_reserve_exact(geometry.texcoords.len())
        .map_err(|_| ImportError::Budget("preview UV allocation"))?;
    for uv in &geometry.texcoords {
        texcoords.push(writer.floats(uv, ElementFormat::F32x2)?);
    }
    let first = writer.bytes.len();
    for (index, value) in geometry.indices.iter().enumerate() {
        if index % 4096 == 0 {
            control.check()?;
        }
        writer.bytes.extend_from_slice(&value.to_le_bytes());
    }
    let indices = writer.stream(first, ElementFormat::U32);
    let mut bounds = Bounds {
        min: [f64::INFINITY; 3],
        max: [f64::NEG_INFINITY; 3],
    };
    for (index, position) in geometry.positions.iter().enumerate() {
        if index % 4096 == 0 {
            control.check()?;
        }
        for (axis, &component) in position.iter().enumerate() {
            let value = f64::from(component);
            if !value.is_finite() {
                return Err(ImportError::Invalid(
                    "preview position is non-finite".into(),
                ));
            }
            bounds.min[axis] = bounds.min[axis].min(value);
            bounds.max[axis] = bounds.max[axis].max(value);
        }
    }
    let local = |text: &str| LocalId::new(text).map_err(ImportError::from);
    let primitive = local(PRIMITIVE)?;
    let bytes = writer.bytes;
    if bytes.len() != estimate.encoded_bytes {
        return Err(ImportError::Invalid(
            "preview encoded layout changed".into(),
        ));
    }
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: ROLE.into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: local(NODE)?,
            name: name.into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(local(MESH)?),
        }],
        meshes: vec![ModelMesh {
            id: local(MESH)?,
            primitives: vec![MeshPrimitive {
                id: primitive.clone(),
                positions,
                normals,
                tangents,
                texcoords,
                colors,
                joints: None,
                weights: None,
                indices,
                material_slot: None,
                bounds,
            }],
        }],
        material_slots: vec![],
        lighting: None,
        skinning: None,
        thumbnail_view: Default::default(),
    };
    control.check()?;
    let verified = Arc::new(model.decode_verified_primitive(
        &primitive,
        estimate.encoded_bytes as u64,
        |_| Some(bytes.as_slice()),
    )?);
    control.check()?;
    Ok(CanonicalPreviewGeometry {
        model,
        bytes,
        verified,
    })
}
struct Writer<'a, 'b> {
    bytes: Vec<u8>,
    control: &'a ImportControl<'b>,
}
impl Writer<'_, '_> {
    fn floats<const N: usize>(
        &mut self,
        values: &[[f32; N]],
        format: ElementFormat,
    ) -> ImportResult<TypedStream> {
        let first = self.bytes.len();
        for (index, values) in values.iter().enumerate() {
            if index % 4096 == 0 {
                self.control.check()?;
            }
            for value in values {
                self.bytes.extend_from_slice(&value.to_le_bytes());
            }
        }
        Ok(self.stream(first, format))
    }
    fn stream(&self, first: usize, format: ElementFormat) -> TypedStream {
        let len = self.bytes.len() - first;
        TypedStream {
            format,
            count: len as u64 / format.size(),
            stride: format.size() as u32,
            chunks: vec![BlobSpan {
                role: ROLE.into(),
                offset: first as u64,
                len: len as u64,
            }],
        }
    }
}
fn checked_add(a: usize, b: usize) -> ImportResult<usize> {
    a.checked_add(b)
        .ok_or(ImportError::Budget("preview geometry layout"))
}
fn checked_mul(a: usize, b: usize) -> ImportResult<usize> {
    a.checked_mul(b)
        .ok_or(ImportError::Budget("preview geometry layout"))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn triangle() -> DecodedPrimitive {
        DecodedPrimitive {
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            normals: Some(vec![[0., 0., 1.]; 3]),
            tangents: Some(vec![[1., 0., 0., 1.]; 3]),
            texcoords: vec![vec![[0., 0.], [1., 0.], [0., 1.]]; 4],
            colors: Some(vec![[0.4, 0.3, 0.2, 0.5]; 3]),
            joints: None,
            weights: None,
            indices: vec![0, 1, 2],
        }
    }
    #[test]
    fn canonical_preview_roundtrip_preserves_all_static_attributes() {
        let geometry = triangle();
        let estimate =
            estimate_preview_geometry(&geometry, "triangle", Default::default()).unwrap();
        let output = encode_preview_geometry(
            &geometry,
            "triangle",
            Default::default(),
            &ImportControl::default(),
        )
        .unwrap();
        assert_eq!(output.bytes.len(), estimate.encoded_bytes);
        assert_eq!(output.bytes.capacity(), estimate.encoded_bytes);
        assert_eq!(&**output.verified, &geometry);
        assert!(
            output.verified.retained_bytes() as usize + 2 * size_of::<usize>()
                <= estimate.decoded_bytes + estimate.metadata_bytes_upper
        );
        let primitive = &output.model.meshes[0].primitives[0];
        assert_eq!(
            output.verified.fingerprint(),
            output.model.primitive_fingerprint(&primitive.id).unwrap()
        );
        assert!(output.verified.generated_mesh().is_none());
        assert_eq!(
            primitive.bounds,
            Bounds {
                min: [0.; 3],
                max: [1., 1., 0.]
            }
        );
        assert_eq!(
            output.model.blocks[0].blob,
            BlobId::for_bytes(&output.bytes)
        );
    }
    #[test]
    fn canonical_preview_rejects_limits_malformed_streams_and_cancels() {
        let geometry = triangle();
        let limits = PreviewGeometryLimits {
            max_encoded_bytes: 1,
            ..Default::default()
        };
        assert!(matches!(
            estimate_preview_geometry(&geometry, "triangle", limits),
            Err(ImportError::Budget(_))
        ));
        assert!(matches!(
            encode_preview_geometry(
                &geometry,
                "triangle",
                Default::default(),
                &ImportControl::new(&|| true)
            ),
            Err(ImportError::Cancelled)
        ));
        let mut bad = geometry.clone();
        bad.normals.as_mut().unwrap().pop();
        assert!(estimate_preview_geometry(&bad, "triangle", Default::default()).is_err());
        let mut bad = geometry.clone();
        bad.positions[0][0] = f32::NAN;
        assert!(
            encode_preview_geometry(
                &bad,
                "triangle",
                Default::default(),
                &ImportControl::default()
            )
            .is_err()
        );
        let mut bad = geometry.clone();
        bad.indices[0] = 3;
        assert!(
            encode_preview_geometry(
                &bad,
                "triangle",
                Default::default(),
                &ImportControl::default()
            )
            .is_err()
        );
        let mut bad = geometry;
        bad.joints = Some(vec![[0; 4]; 3]);
        assert!(matches!(
            estimate_preview_geometry(&bad, "triangle", Default::default()),
            Err(ImportError::Unsupported(_))
        ));
    }
    #[test]
    fn every_shared_stage_part_packages_through_the_canonical_decoder() {
        use cell_3d::render_recipe::*;
        for preset in StagePreset::ALL {
            for part in StageRecipe::from_preset(*preset).parts {
                let geometry = generate_stage_geometry(&part, &|| false).unwrap();
                let output = encode_preview_geometry(
                    &geometry,
                    part.kind.label(),
                    Default::default(),
                    &ImportControl::default(),
                )
                .unwrap();
                assert_eq!(&**output.verified, &geometry, "{}", part.kind.label());
            }
        }
    }
    #[test]
    fn permissive_host_limit_cannot_exceed_the_canonical_single_block_size() {
        let n = 50_000;
        let geometry = DecodedPrimitive {
            positions: vec![[0.; 3]; n],
            normals: Some(vec![[0., 0., 1.]; n]),
            tangents: Some(vec![[1., 0., 0., 1.]; n]),
            colors: Some(vec![[1.; 4]; n]),
            texcoords: vec![vec![[0.; 2]; n]; 4],
            joints: None,
            weights: None,
            indices: vec![0, 1, 2],
        };
        let limits = PreviewGeometryLimits {
            max_encoded_bytes: 16 * 1024 * 1024,
            ..Default::default()
        };
        assert!(matches!(
            estimate_preview_geometry(&geometry, "single block", limits),
            Err(ImportError::Budget("preview geometry bytes"))
        ));
    }
}
