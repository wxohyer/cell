//! Host 私有 UV 球体；临时资源身份不发布到 Project/Catalog。
use cell_3d::{asset::*, projection::*};
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use db::BlobId;
use std::sync::Arc;

/// 缩略图使用的私有 UV 球体，持有临时模型、字节和已校验图元。
pub(crate) struct PreviewSphere {
    pub model: Versioned<ModelAsset>,
    pub bytes: Arc<[u8]>,
    pub verified: Arc<VerifiedPrimitive>,
}

impl PreviewSphere {
    pub fn new() -> Self {
        const COLUMNS: u32 = 48;
        const ROWS: u32 = 24;
        let mut positions = Vec::new();
        let mut normals = Vec::new();
        let mut tangents = Vec::new();
        let mut uvs = Vec::new();
        let mut indices = Vec::new();
        for row in 0..=ROWS {
            let v = row as f32 / ROWS as f32;
            // UV 接缝仅复制属性，不改变几何位置。采用数学端点，
            // 让闭合介质校验焊接同一规范球体，无需渲染器专用修补网格。
            let (sin_phi, cos_phi) = match row {
                0 => (0., 1.),
                ROWS => (0., -1.),
                _ => (v * std::f32::consts::PI).sin_cos(),
            };
            for column in 0..=COLUMNS {
                let u = column as f32 / COLUMNS as f32;
                let (sin_theta, cos_theta) = if column == COLUMNS {
                    (0., 1.)
                } else {
                    (u * std::f32::consts::TAU).sin_cos()
                };
                let normal = [sin_phi * cos_theta, cos_phi, sin_phi * sin_theta];
                positions.extend(normal);
                normals.extend(normal);
                tangents.extend([-sin_theta, 0., cos_theta, 1.]);
                uvs.extend([u, v]);
            }
        }
        for row in 0..ROWS {
            for column in 0..COLUMNS {
                let a = row * (COLUMNS + 1) + column;
                let b = a + COLUMNS + 1;
                if row != 0 {
                    indices.extend([a, a + 1, b]);
                }
                if row != ROWS - 1 {
                    indices.extend([a + 1, b + 1, b]);
                }
            }
        }
        let mut bytes = Vec::new();
        let positions = append_floats(&mut bytes, ElementFormat::F32x3, positions);
        let normals = append_floats(&mut bytes, ElementFormat::F32x3, normals);
        let tangents = append_floats(&mut bytes, ElementFormat::F32x4, tangents);
        let uv = append_floats(&mut bytes, ElementFormat::F32x2, uvs);
        let indices = append(
            &mut bytes,
            ElementFormat::U32,
            indices.into_iter().flat_map(u32::to_le_bytes).collect(),
        );
        let model = ModelAsset {
            coordinates: CoordinateSystem::RightHandedYUpMeters,
            blocks: vec![DataBlock {
                role: "preview-sphere".into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            }],
            nodes: vec![ModelNode {
                id: local("sphere-node"),
                name: "Material preview sphere".into(),
                parent: None,
                transform: Transform::default(),
                mesh: Some(local("sphere-mesh")),
            }],
            meshes: vec![ModelMesh {
                id: local("sphere-mesh"),
                primitives: vec![MeshPrimitive {
                    id: local("sphere-primitive"),
                    positions,
                    normals: Some(normals),
                    tangents: Some(tangents),
                    // 材质可引用任意受支持 UV 集；球体只有一套展开，
                    // 四个集合共享同一不可变流，不复制 blob 字节。
                    texcoords: vec![uv; 4],
                    colors: None,
                    joints: None,
                    weights: None,
                    indices,
                    material_slot: None,
                    bounds: Bounds {
                        min: [-1.; 3],
                        max: [1.; 3],
                    },
                }],
            }],
            material_slots: Vec::new(),
            lighting: None,
            skinning: None,
            thumbnail_view: Default::default(),
        };
        let verified = Arc::new(
            model
                .decode_verified_primitive(
                    &model.meshes[0].primitives[0].id,
                    4 * 1024 * 1024,
                    |_| Some(bytes.as_slice()),
                )
                .expect("valid bounded preview sphere"),
        );
        let mut ids = SystemIdGenerator;
        Self {
            verified,
            model: Versioned {
                version: ResourceVersion {
                    asset: ids.generate(),
                    revision: ids.generate(),
                },
                document: model,
            },
            bytes: bytes.into(),
        }
    }
}

fn local(value: &str) -> LocalId {
    LocalId::new(value).expect("static preview LocalId")
}
fn append_floats(bytes: &mut Vec<u8>, format: ElementFormat, values: Vec<f32>) -> TypedStream {
    append(
        bytes,
        format,
        values.into_iter().flat_map(f32::to_le_bytes).collect(),
    )
}
fn append(bytes: &mut Vec<u8>, format: ElementFormat, values: Vec<u8>) -> TypedStream {
    let offset = bytes.len() as u64;
    let len = values.len() as u64;
    bytes.extend(values);
    TypedStream {
        format,
        count: len / format.size(),
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "preview-sphere".into(),
            offset,
            len,
        }],
    }
}
