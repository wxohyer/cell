//! Immutable in-memory display fixtures. These identities belong only to this demo snapshot;
//! this module does not open a ProjectSession, create author content, or persist anything.

use cell_3d::{asset::*, projection::*};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use db::BlobId;
use math::core::Affine3d;
use render::three_d::SceneRenderSource;

pub struct MeshFixture {
    model_version: ResourceVersion,
    model: ModelAsset,
    bytes: Vec<u8>,
    materials: [(ResourceVersion, MaterialAsset); 3],
    display: Vec<(String, StaticDraw)>,
    occluder: StaticDraw,
}

impl Default for MeshFixture {
    fn default() -> Self {
        Self::new()
    }
}

impl MeshFixture {
    pub fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(0x4753_4d45_5348);
        let mut version = || ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let model_version = version();
        let dark = version();
        let cyan = version();
        let amber = version();
        let materials = [
            (dark, pbr([0.065, 0.079, 0.105], 0.32, 0.48)),
            (cyan, pbr([0.035, 0.34, 0.53], 0.15, 0.35)),
            (amber, pbr([0.68, 0.235, 0.05], 0.18, 0.38)),
        ];
        let (model, bytes) = cube();
        let mut draw = |material: ResourceVersion, world| StaticDraw {
            section_plane: None,
            id: DrawIdentity {
                component: ProjectedComponentId::Author(ids.generate()),
                node: local("display-cube"),
                primitive: local("unit-cube"),
            },
            entity: ProjectedEntityId::Author(ids.generate()),
            geometry: PrimitiveKey {
                model: model_version,
                primitive: local("unit-cube"),
            }
            .into(),
            world,
            material: Some(AssetRef {
                asset: material.asset,
                revision: Some(material.revision),
            }),
            cast_shadows: false,
            receive_shadows: false,
            skin_palette: None,
        };
        let display = vec![
            (
                "Display platform".into(),
                draw(dark, trs([1.5, 0.06, 1.5], [0., -0.41, 0.])),
            ),
            (
                "Platform lower rim".into(),
                draw(dark, trs([1.54, 0.025, 1.54], [0., -0.495, 0.])),
            ),
            (
                "Cyan scale marker".into(),
                draw(cyan, trs([0.055, 0.06, 0.18], [-1.35, -0.29, 1.13])),
            ),
            (
                "Amber scale marker".into(),
                draw(amber, trs([0.065, 0.10, 0.10], [1.32, -0.25, -1.17])),
            ),
        ];
        let occluder = draw(cyan, Affine3d::IDENTITY);
        Self {
            model_version,
            model,
            bytes,
            materials,
            display,
            occluder,
        }
    }

    /// Projects the fixed display plus an optional opaque unit cube. The supplied occluder
    /// transform is complete, including scale: e.g. half extents `[0.2, 1.1, 0.05]` for a panel.
    /// All resource versions and draw identities remain stable as this preview transform changes.
    pub fn projection(&self, occluder: Option<Affine3d>) -> SceneProjection {
        let mut entries = self.display.clone();
        if let Some(world) = occluder {
            let mut panel = self.occluder.clone();
            panel.world = world;
            entries.push(("Opaque depth comparison panel".into(), panel));
        }
        let mut bounds = WorldBounds {
            min: [f64::INFINITY; 3],
            max: [f64::NEG_INFINITY; 3],
        };
        for (_, draw) in &entries {
            for corner in 0..8 {
                let point = draw.world.transform_point(std::array::from_fn(|axis| {
                    if corner & (1 << axis) == 0 { -1. } else { 1. }
                }));
                for (axis, value) in point.into_iter().enumerate() {
                    bounds.min[axis] = bounds.min[axis].min(value);
                    bounds.max[axis] = bounds.max[axis].max(value);
                }
            }
        }
        let entities = entries
            .iter()
            .map(|(name, draw)| ProjectedEntity {
                id: draw.entity,
                parent: None,
                name: name.clone(),
                world: draw.world,
                active: true,
            })
            .collect();
        SceneProjection {
            entities,
            draws: entries.into_iter().map(|(_, draw)| draw).collect(),
            bounds: Some(bounds),
            unique_primitives: 1,
            model_nodes: 1,
            ..Default::default()
        }
    }
}

impl SceneRenderSource for MeshFixture {
    fn resolve(&self, reference: &AssetRef) -> Option<ResourceVersion> {
        std::iter::once(self.model_version)
            .chain(self.materials.iter().map(|(version, _)| *version))
            .find(|version| {
                version.asset == reference.asset
                    && reference.revision.is_none_or(|pin| pin == version.revision)
            })
    }
    fn model(&self, version: ResourceVersion) -> Option<&ModelAsset> {
        (version == self.model_version).then_some(&self.model)
    }
    fn material(&self, version: ResourceVersion) -> Option<&MaterialAsset> {
        self.materials
            .iter()
            .find_map(|(key, material)| (*key == version).then_some(material))
    }
    fn texture(&self, _: ResourceVersion) -> Option<&TextureAsset> {
        None
    }
    fn block(&self, block: &DataBlock) -> Option<&[u8]> {
        (block == &self.model.blocks[0]).then_some(self.bytes.as_slice())
    }
}

fn local(value: &str) -> LocalId {
    LocalId::new(value).expect("built-in fixture identifier")
}

fn trs(scale: [f64; 3], translation: [f64; 3]) -> Affine3d {
    Affine3d::from_scale_rotation_translation(scale, [0., 0., 0., 1.], translation)
}

fn pbr(base: [f64; 3], metallic: f64, roughness: f64) -> MaterialAsset {
    MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [base[0], base[1], base[2], 1.],
            metallic,
            roughness,
            emissive: [0.; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![],
    }
}

fn cube() -> (ModelAsset, Vec<u8>) {
    // Each face gets distinct vertices so its unit normal remains hard across cube edges.
    // The basis is right-handed: cross(u, v) = normal, giving CCW triangle winding.
    let faces = [
        ([1., 0., 0.], [0., 0., -1.], [0., 1., 0.]),
        ([-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]),
        ([0., 1., 0.], [1., 0., 0.], [0., 0., -1.]),
        ([0., -1., 0.], [1., 0., 0.], [0., 0., 1.]),
        ([0., 0., 1.], [1., 0., 0.], [0., 1., 0.]),
        ([0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]),
    ];
    let mut positions = Vec::<[f32; 3]>::with_capacity(24);
    let mut normals = Vec::<[f32; 3]>::with_capacity(24);
    let mut indices = Vec::<u32>::with_capacity(36);
    for (normal, u, v) in faces {
        let first = positions.len() as u32;
        for [x, y] in [[-1., -1.], [1., -1.], [1., 1.], [-1., 1.]] {
            positions.push(std::array::from_fn(|axis| {
                normal[axis] + u[axis] * x + v[axis] * y
            }));
            normals.push(normal);
        }
        indices.extend([first, first + 1, first + 2, first, first + 2, first + 3]);
    }
    let mut bytes = Vec::with_capacity(720);
    let mut append = |format: ElementFormat, count, data: &[u8]| {
        let offset = bytes.len() as u64;
        bytes.extend_from_slice(data);
        TypedStream {
            format,
            count,
            stride: format.size() as u32,
            chunks: vec![BlobSpan {
                role: "cube-geometry".into(),
                offset,
                len: data.len() as u64,
            }],
        }
    };
    let positions = append(ElementFormat::F32x3, 24, bytemuck::cast_slice(&positions));
    let normals = append(ElementFormat::F32x3, 24, bytemuck::cast_slice(&normals));
    let indices = append(ElementFormat::U32, 36, bytemuck::cast_slice(&indices));
    let model = ModelAsset {
        coordinates: CoordinateSystem::RightHandedYUpMeters,
        blocks: vec![DataBlock {
            role: "cube-geometry".into(),
            blob: BlobId::for_bytes(&bytes),
            len: bytes.len() as u64,
        }],
        nodes: vec![ModelNode {
            id: local("display-cube"),
            name: "Shared display cube".into(),
            parent: None,
            transform: Transform::default(),
            mesh: Some(local("cube-mesh")),
        }],
        meshes: vec![ModelMesh {
            id: local("cube-mesh"),
            primitives: vec![MeshPrimitive {
                id: local("unit-cube"),
                positions,
                normals: Some(normals),
                tangents: None,
                texcoords: vec![],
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
        material_slots: vec![],
        lighting: None,
        skinning: None,
        thumbnail_view: Default::default(),
    };
    model
        .validate()
        .expect("built-in cube is a canonical model");
    (model, bytes)
}
