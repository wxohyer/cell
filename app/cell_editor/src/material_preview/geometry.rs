//! Small host-owned geometry; IDs and bytes are transient and never enter the Catalog.
use cell_3d::{asset::*, projection::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::BlobId;
use std::sync::Arc;

pub(super) struct PreviewGeometry {
    pub model: Versioned<ModelAsset>,
    pub bytes: Arc<[u8]>,
    pub verified: std::collections::BTreeMap<LocalId, Arc<VerifiedPrimitive>>,
}
pub(super) fn version() -> ResourceVersion {
    let mut ids = SystemIdGenerator;
    ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    }
}
#[derive(Default)]
struct Mesh {
    positions: Vec<f32>,
    normals: Vec<f32>,
    tangents: Vec<f32>,
    uvs: Vec<f32>,
    indices: Vec<u32>,
}
impl Mesh {
    fn vertex(&mut self, p: [f32; 3], n: [f32; 3], t: [f32; 4], uv: [f32; 2]) -> u32 {
        let index = self.positions.len() as u32 / 3;
        self.positions.extend(p);
        self.normals.extend(n);
        self.tangents.extend(t);
        self.uvs.extend(uv);
        index
    }
    fn finish(self, prefix: &str, bounds: Bounds, transform: Transform) -> PreviewGeometry {
        let mut bytes = Vec::new();
        let positions = floats(&mut bytes, prefix, ElementFormat::F32x3, self.positions);
        let normals = floats(&mut bytes, prefix, ElementFormat::F32x3, self.normals);
        let tangents = floats(&mut bytes, prefix, ElementFormat::F32x4, self.tangents);
        let uv = floats(&mut bytes, prefix, ElementFormat::F32x2, self.uvs);
        let indices = stream(
            &mut bytes,
            prefix,
            ElementFormat::U32,
            self.indices
                .into_iter()
                .flat_map(u32::to_le_bytes)
                .collect(),
        );
        let local =
            |suffix: &str| LocalId::new(format!("{prefix}-{suffix}")).expect("generated local id");
        let model = ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![DataBlock {
                role: prefix.into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            }],
            nodes: vec![ModelNode {
                id: local("node"),
                name: prefix.into(),
                parent: None,
                transform,
                mesh: Some(local("mesh")),
            }],
            meshes: vec![ModelMesh {
                id: local("mesh"),
                primitives: vec![MeshPrimitive {
                    id: local("primitive"),
                    positions,
                    normals: Some(normals),
                    tangents: Some(tangents),
                    texcoords: vec![uv; 4],
                    colors: None,
                    joints: None,
                    weights: None,
                    indices,
                    material_slot: None,
                    bounds,
                }],
            }],
            material_slots: Vec::new(),
            lighting: None,
            skinning: None,
        };
        // This host-owned primitive is bounded by the fixed sphere/cylinder/floor generators.
        // Validate once here; the foreground renderer never performs a source decode fallback.
        let primitive = model.meshes[0].primitives[0].id.clone();
        let verified = Arc::new(
            model
                .decode_verified_primitive(&primitive, 4 * 1024 * 1024, |_| Some(bytes.as_slice()))
                .expect("valid bounded preview geometry"),
        );
        PreviewGeometry {
            verified: std::collections::BTreeMap::from([(primitive, verified)]),
            model: Versioned {
                version: version(),
                document: model,
            },
            bytes: bytes.into(),
        }
    }
}
pub(super) fn cylinder() -> PreviewGeometry {
    const SEGMENTS: u32 = 64;
    let mut mesh = Mesh::default();
    for row in 0..2 {
        for column in 0..=SEGMENTS {
            let u = column as f32 / SEGMENTS as f32;
            let (s, c) = (u * std::f32::consts::TAU).sin_cos();
            mesh.vertex(
                [c, 1. - row as f32 * 2., s],
                [c, 0., s],
                [-s, 0., c, 1.],
                [u, row as f32],
            );
        }
    }
    for c in 0..SEGMENTS {
        let b = c + SEGMENTS + 1;
        mesh.indices.extend([c, c + 1, b, c + 1, b + 1, b]);
    }
    for sign in [1., -1.] {
        let center = mesh.vertex(
            [0., sign, 0.],
            [0., sign, 0.],
            [1., 0., 0., -sign],
            [0.5, 0.5],
        );
        for c in 0..=SEGMENTS {
            let (s, x) = (c as f32 / SEGMENTS as f32 * std::f32::consts::TAU).sin_cos();
            mesh.vertex(
                [x, sign, s],
                [0., sign, 0.],
                [1., 0., 0., -sign],
                [x * 0.5 + 0.5, s * 0.5 + 0.5],
            );
        }
        for c in 0..SEGMENTS {
            let a = center + 1 + c;
            if sign > 0. {
                mesh.indices.extend([center, a + 1, a]);
            } else {
                mesh.indices.extend([center, a, a + 1]);
            }
        }
    }
    mesh.finish(
        "preview-cylinder",
        Bounds {
            min: [-1.; 3],
            max: [1.; 3],
        },
        Transform::default(),
    )
}
pub(super) fn floor(bounds: WorldBounds, prefix: &str) -> Result<PreviewGeometry, String> {
    let radius = (0..3)
        .map(|i| bounds.max[i] - bounds.min[i])
        .fold(0_f64, f64::max)
        .max(0.001);
    if !radius.is_finite() || radius > 1e9 {
        return Err("模型尺寸超过材质预览范围".into());
    }
    let mut mesh = Mesh::default();
    for (x, z, u, v) in [
        (-1., -1., 0., 0.),
        (-1., 1., 0., 1.),
        (1., 1., 1., 1.),
        (1., -1., 1., 0.),
    ] {
        mesh.vertex([x, 0., z], [0., 1., 0.], [1., 0., 0., -1.], [u, v]);
    }
    mesh.indices.extend([0, 1, 2, 0, 2, 3]);
    Ok(mesh.finish(
        prefix,
        Bounds {
            min: [-1., 0., -1.],
            max: [1., 0., 1.],
        },
        Transform {
            translation: [
                (bounds.min[0] + bounds.max[0]) * 0.5,
                bounds.min[1] - radius * 0.003,
                (bounds.min[2] + bounds.max[2]) * 0.5,
            ],
            scale: [radius * 4., 1., radius * 4.],
            ..Default::default()
        },
    ))
}
fn floats(bytes: &mut Vec<u8>, role: &str, format: ElementFormat, values: Vec<f32>) -> TypedStream {
    stream(
        bytes,
        role,
        format,
        values.into_iter().flat_map(f32::to_le_bytes).collect(),
    )
}
fn stream(bytes: &mut Vec<u8>, role: &str, format: ElementFormat, values: Vec<u8>) -> TypedStream {
    let offset = bytes.len() as u64;
    let len = values.len() as u64;
    bytes.extend(values);
    TypedStream {
        format,
        count: len / format.size(),
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: role.into(),
            offset,
            len,
        }],
    }
}
