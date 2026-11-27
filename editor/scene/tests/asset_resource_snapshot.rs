#![cfg(not(target_arch = "wasm32"))]

#[path = "support/current_project.rs"]
mod current_project;

use std::{cell::RefCell, collections::BTreeMap, sync::Arc};

use cell_3d::{
    asset::*,
    display::ResourceDemand,
    projection::{PrimitiveKey, ResourceVersion},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use cell_project::{
    ProjectExplorerSnapshot, ProjectHistoryState, ProjectResourceBlob, ProjectResourceBlobRequest,
    ProjectRevision, ProjectSessionErrorCode as Code, ProjectSessionFuture,
    ProjectSessionPortError as Error, ProjectSessionQueryPort,
};
use cell_storage::OperationContext;
use db::{
    AssetId, AssetKind, AssetPath, AssetRecord, AssetRevision, BlobId, BlobReference, ProjectId,
    ProjectManifest, ResourceCatalog,
};
use editor_resources::resource_cache::ResourceCache;
use scene_editor::{AssetResourceSnapshot, SceneSnapshotLimits};

#[derive(Clone, Copy, Default)]
enum Fault {
    #[default]
    None,
    Deny(AssetId),
    WrongProject,
    WrongAsset,
    WrongRevision,
    WrongRole,
    WrongDigest,
    WrongBytes,
    ChangedProjectRevision,
    FinalRootDenied,
    FinalRootChanged,
}

/// A read-only transfer endpoint: intentionally does not implement any author-document query or
/// command port. Faults simulate an untrusted/inconsistent transfer response, not Project policy.
struct Port {
    manifest: ProjectManifest,
    catalog: ResourceCatalog,
    revision: ProjectRevision,
    bytes: BTreeMap<(ResourceVersion, String), Vec<u8>>,
    reads: RefCell<Vec<(ResourceVersion, String)>>,
    fault: Fault,
    root: ResourceVersion,
    material: ResourceVersion,
    texture: ResourceVersion,
}
impl Port {
    fn new() -> Self {
        let mut ids = SequenceIdGenerator::new(81_000_000);
        let project = ids.generate();
        let root = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let material = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let texture = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let mut port = Self {
            manifest: ProjectManifest::new(project, "Preview reads"),
            catalog: ResourceCatalog::new(project, "Preview reads"),
            revision: ProjectRevision::new(7),
            bytes: BTreeMap::new(),
            reads: RefCell::new(vec![]),
            fault: Fault::None,
            root,
            material,
            texture,
        };
        let pixels = vec![64, 128, 255, 255];
        port.insert(
            texture,
            pixel_texture(&pixels),
            vec![("pixels/0", pixels)],
            true,
        );
        port.insert(
            material,
            material_document(AssetRef {
                asset: texture.asset,
                revision: None,
            }),
            vec![],
            true,
        );
        port.insert(
            root,
            AssetDocument::new(AssetData::Model(ModelAsset {
                coordinates: CoordinateSystem::RightHandedYUpMeters,
                nodes: vec![ModelNode {
                    id: local("root"),
                    name: "Root".into(),
                    parent: None,
                    transform: Transform::default(),
                    mesh: None,
                }],
                meshes: vec![],
                blocks: vec![],
                material_slots: vec![MaterialSlot {
                    id: local("material"),
                    material: Some(AssetRef {
                        asset: material.asset,
                        revision: None,
                    }),
                }],
                lighting: None,
                skinning: None,
            })),
            vec![],
            true,
        );
        port
    }

    fn insert(
        &mut self,
        version: ResourceVersion,
        document: AssetDocument,
        blocks: Vec<(&str, Vec<u8>)>,
        current: bool,
    ) {
        let kind = document.kind();
        let now = chrono::Utc::now();
        let record = self
            .catalog
            .assets
            .entry(version.asset)
            .or_insert_with(|| AssetRecord {
                id: version.asset,
                kind,
                path: AssetPath::new(format!("{}.asset", version.asset.as_raw())).unwrap(),
                display_name: version.asset.to_string(),
                tags: Default::default(),
                current_revision: None,
                created_at: now,
                updated_at: now,
            });
        if current {
            record.current_revision = Some(version.revision);
        }
        let mut blobs = vec![];
        for (role, bytes) in std::iter::once(("content", document.encode().unwrap())).chain(blocks)
        {
            blobs.push(BlobReference {
                role: role.into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            });
            self.bytes.insert((version, role.into()), bytes);
        }
        self.catalog.revisions.insert(
            version.revision,
            AssetRevision {
                id: version.revision,
                asset_id: version.asset,
                parent: None,
                author: SequenceIdGenerator::new(82_000_000).generate(),
                created_at: now,
                message: "Fixture".into(),
                blobs,
            },
        );
    }
    async fn load(
        &self,
        root: ResourceVersion,
        kind: AssetKind,
        limits: SceneSnapshotLimits,
        context: OperationContext,
        previous: Option<&AssetResourceSnapshot>,
    ) -> Result<AssetResourceSnapshot, Error> {
        AssetResourceSnapshot::load(
            self,
            root,
            kind,
            scene_editor::SceneSnapshotRequest {
                project: self.manifest.project_id,
                revision: self.revision,
                limits,
                context,
            },
            previous,
        )
        .await
    }
    async fn model(
        &self,
        previous: Option<&AssetResourceSnapshot>,
    ) -> Result<AssetResourceSnapshot, Error> {
        self.load(
            self.root,
            AssetKind::Model,
            SceneSnapshotLimits::default(),
            OperationContext::default(),
            previous,
        )
        .await
    }
}
impl ProjectSessionQueryPort for Port {
    fn manifest(&self) -> &ProjectManifest {
        &self.manifest
    }
    fn current_catalog(&self) -> Result<ResourceCatalog, Error> {
        Ok(self.catalog.clone())
    }
    fn history_state(&self) -> Result<ProjectHistoryState, Error> {
        Ok(ProjectHistoryState::default())
    }
    fn current_explorer_snapshot(&self) -> Result<ProjectExplorerSnapshot, Error> {
        Ok(ProjectExplorerSnapshot {
            project_id: self.manifest.project_id,
            generation: self.revision.value(),
            entries: vec![],
        })
    }
    fn read_resource_blob(
        &self,
        request: ProjectResourceBlobRequest,
        context: OperationContext,
    ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
        Box::pin(async move {
            let version = ResourceVersion {
                asset: request.asset,
                revision: request.revision,
            };
            assert_eq!(request.project, self.manifest.project_id);
            assert_eq!(request.expected_project_revision, Some(self.revision));
            self.reads
                .borrow_mut()
                .push((version, request.role.clone()));
            let final_root = version == self.root
                && request.role == "content"
                && self
                    .reads
                    .borrow()
                    .iter()
                    .filter(|(v, r)| *v == self.root && r == "content")
                    .count()
                    == 2;
            if matches!(self.fault, Fault::Deny(asset) if asset == version.asset)
                || (final_root && matches!(self.fault, Fault::FinalRootDenied))
            {
                return Err(Error::new(
                    Code::PermissionDenied,
                    "preview fixture",
                    "denied",
                ));
            }
            let bytes = self.bytes[&(version, request.role.clone())].clone();
            if bytes.len() as u64 > request.max_bytes || context.check(bytes.len() as u64).is_err()
            {
                return Err(Error::new(
                    Code::BudgetExceeded,
                    "preview fixture",
                    "byte budget",
                ));
            }
            let mut result = ProjectResourceBlob {
                project: request.project,
                project_revision: self.revision,
                asset: version.asset,
                revision: version.revision,
                role: request.role,
                blob: BlobId::for_bytes(&bytes),
                bytes,
            };
            let mut ids = SequenceIdGenerator::new(83_000_000);
            match self.fault {
                Fault::WrongProject => result.project = ids.generate(),
                Fault::WrongAsset => result.asset = ids.generate(),
                Fault::WrongRevision => result.revision = ids.generate(),
                Fault::WrongRole => result.role = "wrong".into(),
                Fault::WrongDigest => result.blob = BlobId::for_bytes(b"wrong"),
                Fault::WrongBytes => {
                    result.bytes.push(b' ');
                    result.blob = BlobId::for_bytes(&result.bytes);
                }
                Fault::ChangedProjectRevision => result.project_revision = ProjectRevision::new(8),
                Fault::FinalRootChanged if final_root => {
                    result.bytes.push(b' ');
                    result.blob = BlobId::for_bytes(&result.bytes);
                }
                _ => {}
            }
            Ok(result)
        })
    }
}
fn local(value: &str) -> LocalId {
    LocalId::new(value).unwrap()
}
fn pixel_texture(pixels: &[u8]) -> AssetDocument {
    AssetDocument::new(AssetData::Texture(TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba8Unorm,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "pixels/0".into(),
            blob: BlobId::for_bytes(pixels),
            len: pixels.len() as u64,
        }],
        mips: vec![TextureMip {
            width: 1,
            height: 1,
            chunks: vec![BlobSpan {
                role: "pixels/0".into(),
                offset: 0,
                len: 4,
            }],
        }],
    }))
}
fn material_document(texture: AssetRef) -> AssetDocument {
    AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Unlit { color: [1.; 4] },
        alpha: AlphaMode::Opaque,
        double_sided: false,
        textures: vec![TextureBinding {
            id: local("base-color"),
            texture,
            usage: TextureUsage::BaseColor,
            color_space: ColorSpace::Srgb,
            channels: TextureChannels::Rgba,
            uv_set: 0,
            transform: TextureTransform {
                offset: [0.; 2],
                scale: [1.; 2],
                rotation: 0.,
            },
            sampler: Sampler {
                wrap_u: WrapMode::Repeat,
                wrap_v: WrapMode::Repeat,
                min: FilterMode::Linear,
                mag: FilterMode::Linear,
                mip: None,
            },
        }],
    }))
}

fn demand_texture_binding(version: ResourceVersion, usage: TextureUsage) -> TextureBinding {
    let (id, color_space, channels) = match usage {
        TextureUsage::BaseColor => ("base", ColorSpace::Srgb, TextureChannels::Rgba),
        TextureUsage::MetallicRoughness => (
            "mr",
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        TextureUsage::Normal => (
            "normal",
            ColorSpace::Linear,
            TextureChannels::NormalRgbPositiveY,
        ),
        TextureUsage::Occlusion => ("ao", ColorSpace::Linear, TextureChannels::Red),
        TextureUsage::Emissive => ("emissive", ColorSpace::Srgb, TextureChannels::Rgb),
        TextureUsage::SpecularWeight => (
            "specular-weight",
            ColorSpace::Linear,
            TextureChannels::Alpha,
        ),
        TextureUsage::SpecularColor => ("specular-color", ColorSpace::Srgb, TextureChannels::Rgb),
        TextureUsage::MatCap => unreachable!("PBR demand fixture"),
    };
    TextureBinding {
        id: local(id),
        texture: AssetRef {
            asset: version.asset,
            revision: None,
        },
        usage,
        color_space,
        channels,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    }
}

fn pbr_demand_document(alpha: AlphaMode, textures: Vec<TextureBinding>) -> AssetDocument {
    AssetDocument::new(AssetData::Material(MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: [0.6, 0.4, 0.2, 0.8],
            metallic: 0.5,
            roughness: 0.7,
            emissive: [0.2; 3],
            normal_scale: 1.,
            occlusion_strength: 1.,
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
        },
        alpha,
        double_sided: false,
        textures,
    }))
}

fn pbr_demand_fixture(alpha: AlphaMode) -> (Port, [ResourceVersion; 7]) {
    let mut port = Port::new();
    let mut ids = SequenceIdGenerator::new(89_000_000);
    let textures = std::array::from_fn(|index| {
        if index == 0 {
            port.texture
        } else {
            ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            }
        }
    });
    for (index, version) in textures.iter().copied().enumerate() {
        // Different blobs ensure byte deduplication cannot hide an unwanted role read.
        let pixels = vec![11 + index as u8, 71 + index as u8, 131 + index as u8, 170];
        port.insert(
            version,
            pixel_texture(&pixels),
            vec![("pixels/0", pixels)],
            true,
        );
    }
    let bindings = [
        TextureUsage::BaseColor,
        TextureUsage::MetallicRoughness,
        TextureUsage::Normal,
        TextureUsage::Occlusion,
        TextureUsage::Emissive,
        TextureUsage::SpecularWeight,
        TextureUsage::SpecularColor,
    ]
    .into_iter()
    .zip(textures)
    .map(|(usage, version)| demand_texture_binding(version, usage))
    .collect();
    port.insert(
        port.material,
        pbr_demand_document(alpha, bindings),
        vec![],
        true,
    );
    (port, textures)
}

async fn load_model_demand(
    port: &Port,
    demand: ResourceDemand,
    previous: Option<&AssetResourceSnapshot>,
) -> Result<AssetResourceSnapshot, Error> {
    AssetResourceSnapshot::load_with_demand(
        port,
        port.root,
        AssetKind::Model,
        scene_editor::SceneSnapshotRequest {
            project: port.manifest.project_id,
            revision: port.revision,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        previous,
        demand,
    )
    .await
}

fn payload_reads(port: &Port) -> Vec<(ResourceVersion, String)> {
    port.reads
        .borrow()
        .iter()
        .filter(|(_, role)| role != "content")
        .cloned()
        .collect()
}

fn assert_demand_headers_authorized(port: &Port, textures: &[ResourceVersion]) {
    let reads = port.reads.borrow();
    for version in textures.iter().copied().chain([port.material]) {
        assert_eq!(
            reads
                .iter()
                .filter(|(v, role)| *v == version && role == "content")
                .count(),
            1,
            "every referenced descriptor must be authorized: {version:?}"
        );
    }
    assert_eq!(
        reads
            .iter()
            .filter(|(v, role)| *v == port.root && role == "content")
            .count(),
        2,
        "root authorization must be rechecked after preparing demanded payloads"
    );
}

#[test]
fn flat_opaque_skips_all_pbr_payloads_but_authorizes_every_descriptor() {
    pollster::block_on(async {
        let (port, textures) = pbr_demand_fixture(AlphaMode::Opaque);
        let snapshot = load_model_demand(&port, ResourceDemand::FLAT, None)
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert!(snapshot.blocks.is_empty());
        assert_eq!(snapshot.textures.len(), 7);
        assert_eq!(snapshot.stats.resource_bytes_read, 0);
        assert_eq!(snapshot.stats.unique_resource_bytes, 0);
        assert_demand_headers_authorized(&port, &textures);
    });
}

#[test]
fn flat_mask_and_blend_read_only_the_base_alpha_payload() {
    pollster::block_on(async {
        for alpha in [AlphaMode::Mask { cutoff: 0.5 }, AlphaMode::Blend] {
            let (port, textures) = pbr_demand_fixture(alpha);
            let snapshot = load_model_demand(&port, ResourceDemand::FLAT, None)
                .await
                .unwrap();
            assert_eq!(payload_reads(&port), vec![(textures[0], "pixels/0".into())]);
            assert_eq!(snapshot.blocks.len(), 1);
            assert_eq!(snapshot.stats.resource_bytes_read, 4);
            assert_eq!(snapshot.stats.unique_resource_bytes, 4);
            assert_demand_headers_authorized(&port, &textures);
        }
    });
}

#[test]
fn geometry_only_skips_original_material_payloads_including_alpha_maps() {
    pollster::block_on(async {
        let (port, textures) = pbr_demand_fixture(AlphaMode::Mask { cutoff: 0.5 });
        let snapshot = load_model_demand(&port, ResourceDemand::GEOMETRY_ONLY, None)
            .await
            .unwrap();
        assert_eq!(snapshot.models.len(), 1);
        assert_eq!(snapshot.materials.len(), 1);
        assert_eq!(snapshot.textures.len(), 7);
        assert!(snapshot.blocks.is_empty());
        assert!(payload_reads(&port).is_empty());
        assert_eq!(snapshot.stats.resource_bytes_read, 0);
        assert_demand_headers_authorized(&port, &textures);
    });
}

#[test]
fn full_demand_loads_missing_maps_and_reuses_only_requested_previous_payloads() {
    pollster::block_on(async {
        let (port, textures) = pbr_demand_fixture(AlphaMode::Mask { cutoff: 0.5 });
        let flat = load_model_demand(&port, ResourceDemand::FLAT, None)
            .await
            .unwrap();
        port.reads.borrow_mut().clear();
        let full = load_model_demand(&port, ResourceDemand::FULL, Some(&flat))
            .await
            .unwrap();
        let mut actual = payload_reads(&port);
        actual.sort();
        let mut expected: Vec<_> = textures[1..]
            .iter()
            .map(|v| (*v, "pixels/0".into()))
            .collect();
        expected.sort();
        assert_eq!(actual, expected);
        assert_eq!(full.blocks.len(), 7);
        assert_eq!(full.stats.resource_bytes_read, 24);
        assert_eq!(full.stats.reused_resource_bytes, 4);
        assert_eq!(full.stats.unique_resource_bytes, 28);
        for (blob, bytes) in &flat.blocks {
            assert!(Arc::ptr_eq(bytes, &full.blocks[blob]));
        }
        assert_demand_headers_authorized(&port, &textures);

        port.reads.borrow_mut().clear();
        let warm = load_model_demand(&port, ResourceDemand::FULL, Some(&full))
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert_eq!(warm.stats.resource_bytes_read, 0);
        assert_eq!(warm.stats.reused_resource_bytes, 28);
        for (blob, bytes) in &full.blocks {
            assert!(Arc::ptr_eq(bytes, &warm.blocks[blob]));
        }
        assert_demand_headers_authorized(&port, &textures);

        port.reads.borrow_mut().clear();
        let flat_again = load_model_demand(&port, ResourceDemand::FLAT, Some(&warm))
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert_eq!(flat_again.blocks.len(), 1);
        assert_eq!(flat_again.stats.reused_resource_bytes, 4);
        assert_eq!(flat_again.stats.unique_resource_bytes, 4);
        assert_demand_headers_authorized(&port, &textures);
    });
}

#[test]
fn ignored_texture_descriptor_denial_still_rejects_a_flat_cached_load() {
    pollster::block_on(async {
        let (mut port, textures) = pbr_demand_fixture(AlphaMode::Opaque);
        let previous = load_model_demand(&port, ResourceDemand::FULL, None)
            .await
            .unwrap();
        port.reads.borrow_mut().clear();
        port.fault = Fault::Deny(textures[2].asset);
        let error = load_model_demand(&port, ResourceDemand::FLAT, Some(&previous))
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::PermissionDenied);
        assert!(
            port.reads
                .borrow()
                .contains(&(textures[2], "content".into()))
        );
        assert!(payload_reads(&port).is_empty());
        assert_eq!(previous.blocks.len(), 7);
        assert_eq!(previous.stats.resource_bytes_read, 28);
    });
}

#[test]
fn shared_texture_demands_merge_across_material_roles_in_either_dependency_order() {
    pollster::block_on(async {
        for normal_first in [true, false] {
            let (mut port, textures) = pbr_demand_fixture(AlphaMode::Mask { cutoff: 0.5 });
            let mut ids = SequenceIdGenerator::new(90_000_000);
            let normal_material = ResourceVersion {
                asset: ids.generate(),
                revision: ids.generate(),
            };
            port.insert(
                normal_material,
                pbr_demand_document(
                    AlphaMode::Opaque,
                    vec![demand_texture_binding(textures[0], TextureUsage::Normal)],
                ),
                vec![],
                true,
            );
            let mut document =
                AssetDocument::decode(&port.bytes[&(port.root, "content".into())]).unwrap();
            let AssetData::Model(model) = &mut document.data else {
                panic!("model fixture")
            };
            model.material_slots.push(MaterialSlot {
                id: local("normal-only-material"),
                material: Some(AssetRef {
                    asset: normal_material.asset,
                    revision: None,
                }),
            });
            if normal_first {
                model.material_slots.reverse();
            }
            port.insert(port.root, document, vec![], true);

            let snapshot = load_model_demand(&port, ResourceDemand::FLAT, None)
                .await
                .unwrap();
            assert_eq!(payload_reads(&port), vec![(textures[0], "pixels/0".into())]);
            assert_eq!(snapshot.materials.len(), 2);
            assert_eq!(snapshot.textures.len(), 7);
            assert_eq!(snapshot.blocks.len(), 1);
            assert_eq!(snapshot.stats.resource_bytes_read, 4);
            assert_demand_headers_authorized(&port, &textures);
            assert_eq!(
                port.reads
                    .borrow()
                    .iter()
                    .filter(|(v, role)| *v == normal_material && role == "content")
                    .count(),
                1
            );
        }
    });
}

async fn load_shared_asset(
    port: &Port,
    root: ResourceVersion,
    kind: AssetKind,
    cache: &Arc<ResourceCache>,
    previous: Option<&AssetResourceSnapshot>,
) -> Result<AssetResourceSnapshot, Error> {
    AssetResourceSnapshot::load_with_cache(
        port,
        root,
        kind,
        scene_editor::SceneSnapshotRequest {
            project: port.manifest.project_id,
            revision: port.revision,
            limits: SceneSnapshotLimits::default(),
            context: OperationContext::default(),
        },
        previous,
        ResourceDemand::FULL,
        Some(cache.clone()),
    )
    .await
}

fn add_shared_cache_triangle(port: &mut Port) -> PrimitiveKey {
    let mut bytes = Vec::new();
    for value in [-0.5f32, -0.5, 0., 0.5, -0.5, 0., 0., 0.5, 0.] {
        bytes.extend(value.to_le_bytes());
    }
    for value in [0f32, 0., 1., 0., 0.5, 1.] {
        bytes.extend(value.to_le_bytes());
    }
    for value in [0u32, 1, 2] {
        bytes.extend(value.to_le_bytes());
    }
    let stream = |format: ElementFormat, offset: u64| TypedStream {
        format,
        count: 3,
        stride: format.size() as u32,
        chunks: vec![BlobSpan {
            role: "mesh/0".into(),
            offset,
            len: 3 * format.size(),
        }],
    };
    let mut document = AssetDocument::decode(&port.bytes[&(port.root, "content".into())]).unwrap();
    let AssetData::Model(model) = &mut document.data else {
        panic!("model fixture")
    };
    model.nodes[0].mesh = Some(local("mesh"));
    model.meshes.push(ModelMesh {
        id: local("mesh"),
        primitives: vec![MeshPrimitive {
            id: local("triangle"),
            positions: stream(ElementFormat::F32x3, 0),
            normals: None,
            tangents: None,
            texcoords: vec![stream(ElementFormat::F32x2, 36)],
            colors: None,
            joints: None,
            weights: None,
            indices: stream(ElementFormat::U32, 60),
            material_slot: Some(local("material")),
            bounds: Bounds {
                min: [-0.5, -0.5, 0.],
                max: [0.5, 0.5, 0.],
            },
        }],
    });
    model.blocks.push(DataBlock {
        role: "mesh/0".into(),
        blob: BlobId::for_bytes(&bytes),
        len: bytes.len() as u64,
    });
    port.insert(port.root, document, vec![("mesh/0", bytes)], true);
    PrimitiveKey {
        model: port.root,
        primitive: local("triangle"),
    }
}

#[test]
fn shared_cpu_cache_reuses_model_material_raw_and_mips_without_previous_snapshot() {
    pollster::block_on(async {
        let port = Port::new();
        let cache = Arc::new(ResourceCache::default());
        let model = load_shared_asset(&port, port.root, AssetKind::Model, &cache, None)
            .await
            .unwrap();
        let cold = cache.stats();
        assert_eq!(model.stats.resource_bytes_read, 4);
        assert_eq!(cold.raw_bytes, 4);
        assert!(cold.decoded_bytes > 0);

        port.reads.borrow_mut().clear();
        let material = load_shared_asset(&port, port.material, AssetKind::Material, &cache, None)
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert_eq!(material.stats.resource_bytes_read, 0);
        assert_eq!(material.stats.reused_resource_bytes, 4);
        let blob = *model.blocks.keys().next().unwrap();
        assert!(Arc::ptr_eq(&model.blocks[&blob], &material.blocks[&blob]));
        let model_mips = model
            .prepared
            .mips(port.texture, &model.textures[&port.texture])
            .unwrap();
        let material_mips = material
            .prepared
            .mips(port.texture, &material.textures[&port.texture])
            .unwrap();
        assert!(Arc::ptr_eq(&model_mips, &material_mips));
        assert!(Arc::ptr_eq(&model_mips[0], &material_mips[0]));
        assert_eq!(cache.stats().preparations, cold.preparations);
        assert!(cache.stats().cache_hits >= cold.cache_hits + 2);
        assert_eq!(cache.stats().raw_bytes, cold.raw_bytes);
        assert_eq!(cache.stats().decoded_bytes, cold.decoded_bytes);
        assert!(
            port.reads
                .borrow()
                .contains(&(port.texture, "content".into()))
        );
        let mip_bytes = model_mips.retained_bytes();
        let leaf = material_mips[0].clone();
        drop(model_mips);
        drop(material_mips);
        drop(model);

        cache.clear_unused();
        assert_eq!(cache.stats().raw_bytes, 4);
        assert_eq!(cache.stats().decoded_bytes, mip_bytes);
        assert_eq!(
            material
                .prepared
                .mips(port.texture, &material.textures[&port.texture])
                .unwrap()[0]
                .bytes(),
            [64, 128, 255, 255]
        );
        drop(material);
        cache.clear_unused();
        assert_eq!(cache.stats().raw_bytes, 0);
        assert_eq!(
            cache.stats().decoded_bytes,
            mip_bytes,
            "a retained mip leaf must remain charged after its snapshot closes"
        );
        assert_eq!(cache.stats().entries, 1);
        assert_eq!(leaf.bytes(), [64, 128, 255, 255]);
        drop(leaf);
        cache.clear_unused();
        let empty = cache.stats();
        assert_eq!(
            (
                empty.raw_bytes,
                empty.decoded_bytes,
                empty.total_bytes,
                empty.entries,
                empty.inflight
            ),
            (0, 0, 0, 0, 0)
        );
    });
}

#[test]
fn shared_cpu_geometry_survives_other_snapshot_close_and_stays_charged_through_decoded_arc() {
    pollster::block_on(async {
        let mut port = Port::new();
        let key = add_shared_cache_triangle(&mut port);
        let cache = Arc::new(ResourceCache::default());
        let first = load_shared_asset(&port, port.root, AssetKind::Model, &cache, None)
            .await
            .unwrap();
        let cold = cache.stats();
        port.reads.borrow_mut().clear();
        let second = load_shared_asset(&port, port.root, AssetKind::Model, &cache, None)
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert_eq!(second.stats.resource_bytes_read, 0);
        assert_eq!(second.stats.reused_resource_bytes, 76);
        assert_eq!(cache.stats().preparations, cold.preparations);
        let a = first
            .prepared
            .primitive(&key, &first.models[&port.root])
            .unwrap();
        let b = second
            .prepared
            .primitive(&key, &second.models[&port.root])
            .unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        let decoded = a.decoded_arc();
        assert!(Arc::ptr_eq(&decoded, &b.decoded_arc()));
        let geometry_bytes = a.retained_bytes();
        drop(a);
        drop(b);
        drop(first);
        cache.clear_unused();
        assert_eq!(cache.stats().decoded_bytes, cold.decoded_bytes);
        assert_eq!(cache.stats().raw_bytes, cold.raw_bytes);
        assert_eq!(
            second
                .prepared
                .primitive(&key, &second.models[&port.root])
                .unwrap()
                .indices,
            [0, 1, 2]
        );
        drop(second);
        cache.clear_unused();
        assert_eq!(cache.stats().raw_bytes, 0);
        assert_eq!(
            cache.stats().decoded_bytes,
            geometry_bytes,
            "decoded geometry retained by a consumer must not escape the cache ledger"
        );
        assert_eq!(cache.stats().entries, 1);
        assert_eq!(decoded.positions[2], [0., 0.5, 0.]);
        drop(decoded);
        cache.clear_unused();
        assert_eq!(cache.stats().total_bytes, 0);
        assert_eq!(cache.stats().entries, 0);
    });
}

#[test]
fn warm_shared_cpu_cache_does_not_bypass_texture_descriptor_authorization() {
    pollster::block_on(async {
        let mut port = Port::new();
        let cache = Arc::new(ResourceCache::default());
        let first = load_shared_asset(&port, port.root, AssetKind::Model, &cache, None)
            .await
            .unwrap();
        port.reads.borrow_mut().clear();
        port.fault = Fault::Deny(port.texture.asset);
        let error = load_shared_asset(&port, port.material, AssetKind::Material, &cache, None)
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::PermissionDenied);
        assert!(
            port.reads
                .borrow()
                .contains(&(port.texture, "content".into()))
        );
        assert!(payload_reads(&port).is_empty());
        assert_eq!(
            first
                .prepared
                .mips(port.texture, &first.textures[&port.texture])
                .unwrap()[0]
                .bytes(),
            [64, 128, 255, 255]
        );
        port.fault = Fault::None;
        port.reads.borrow_mut().clear();
        let recovered = load_shared_asset(&port, port.material, AssetKind::Material, &cache, None)
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert!(Arc::ptr_eq(
            &first
                .prepared
                .mips(port.texture, &first.textures[&port.texture])
                .unwrap(),
            &recovered
                .prepared
                .mips(port.texture, &recovered.textures[&port.texture])
                .unwrap()
        ));
    });
}

#[test]
fn shared_cpu_cache_keeps_fixed_texture_revisions_distinct_and_rechecks_pin_ownership() {
    pollster::block_on(async {
        let mut port = Port::new();
        let cache = Arc::new(ResourceCache::default());
        let current = load_shared_asset(&port, port.material, AssetKind::Material, &cache, None)
            .await
            .unwrap();
        let mut ids = SequenceIdGenerator::new(91_000_000);
        let old_texture = ResourceVersion {
            revision: ids.generate(),
            ..port.texture
        };
        let old_material = ResourceVersion {
            revision: ids.generate(),
            ..port.material
        };
        let pixels = vec![201, 31, 17, 255];
        port.insert(
            old_texture,
            pixel_texture(&pixels),
            vec![("pixels/0", pixels)],
            false,
        );
        port.insert(
            old_material,
            material_document(AssetRef {
                asset: old_texture.asset,
                revision: Some(old_texture.revision),
            }),
            vec![],
            false,
        );
        port.reads.borrow_mut().clear();
        let pinned = load_shared_asset(&port, old_material, AssetKind::Material, &cache, None)
            .await
            .unwrap();
        assert_eq!(payload_reads(&port), vec![(old_texture, "pixels/0".into())]);
        assert!(pinned.textures.contains_key(&old_texture));
        assert!(!pinned.textures.contains_key(&port.texture));
        let a = current
            .prepared
            .mips(port.texture, &current.textures[&port.texture])
            .unwrap();
        let b = pinned
            .prepared
            .mips(old_texture, &pinned.textures[&old_texture])
            .unwrap();
        assert!(!Arc::ptr_eq(&a, &b));
        assert_eq!(a[0].bytes(), [64, 128, 255, 255]);
        assert_eq!(b[0].bytes(), [201, 31, 17, 255]);
        port.reads.borrow_mut().clear();
        let again = load_shared_asset(&port, old_material, AssetKind::Material, &cache, None)
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert!(Arc::ptr_eq(
            &b,
            &again
                .prepared
                .mips(old_texture, &again.textures[&old_texture])
                .unwrap()
        ));
        port.catalog
            .revisions
            .get_mut(&old_texture.revision)
            .unwrap()
            .asset_id = port.material.asset;
        let error = load_shared_asset(&port, old_material, AssetKind::Material, &cache, None)
            .await
            .unwrap_err();
        assert_eq!(error.code(), Code::InvalidRequest);
        assert_eq!(b[0].bytes(), [201, 31, 17, 255]);
    });
}

#[test]
fn shared_blob_readiness_does_not_prepare_an_unrequested_texture_layout() {
    pollster::block_on(async {
        let mut port = Port::new();
        let mut ids = SequenceIdGenerator::new(92_000_000);
        let normal = ResourceVersion {
            asset: ids.generate(),
            revision: ids.generate(),
        };
        let pixels = vec![64, 128, 255, 255, 201, 31, 17, 0];
        let texture = |width, height| {
            let mut document = pixel_texture(&pixels);
            let AssetData::Texture(texture) = &mut document.data else {
                unreachable!()
            };
            texture.mips[0].width = width;
            texture.mips[0].height = height;
            texture.mips[0].chunks[0].len = 8;
            document
        };
        port.insert(
            port.texture,
            texture(2, 1),
            vec![("pixels/0", pixels.clone())],
            true,
        );
        port.insert(
            normal,
            texture(1, 2),
            vec![("pixels/0", pixels.clone())],
            true,
        );
        port.insert(
            port.material,
            pbr_demand_document(
                AlphaMode::Mask { cutoff: 0.5 },
                vec![
                    demand_texture_binding(port.texture, TextureUsage::BaseColor),
                    demand_texture_binding(normal, TextureUsage::Normal),
                ],
            ),
            vec![],
            true,
        );
        let cache = Arc::new(ResourceCache::default());
        let load = |demand| {
            AssetResourceSnapshot::load_with_cache(
                &port,
                port.root,
                AssetKind::Model,
                scene_editor::SceneSnapshotRequest {
                    project: port.manifest.project_id,
                    revision: port.revision,
                    limits: SceneSnapshotLimits::default(),
                    context: OperationContext::default(),
                },
                None,
                demand,
                Some(cache.clone()),
            )
        };
        let fast = load(ResourceDemand::FLAT).await.unwrap();
        assert_demand_headers_authorized(&port, &[port.texture, normal]);
        assert_eq!(
            payload_reads(&port),
            vec![(port.texture, "pixels/0".into())]
        );
        assert_eq!(fast.blocks.len(), 1);
        assert_eq!(fast.stats.resource_bytes_read, 8);
        let base = fast
            .prepared
            .mips(port.texture, &fast.textures[&port.texture])
            .unwrap();
        assert_eq!((base[0].width, base[0].height), (2, 1));
        assert!(
            fast.prepared
                .mips(normal, &fast.textures[&normal])
                .is_none()
        );
        assert_eq!(
            cache.stats().preparations,
            2,
            "only one raw block and the demanded base mip may be prepared"
        );

        port.reads.borrow_mut().clear();
        let full = load(ResourceDemand::FULL).await.unwrap();
        assert!(payload_reads(&port).is_empty());
        let normal_mips = full.prepared.mips(normal, &full.textures[&normal]).unwrap();
        assert_eq!((normal_mips[0].width, normal_mips[0].height), (1, 2));
        assert!(!Arc::ptr_eq(&base, &normal_mips));
        assert_eq!(normal_mips[0].bytes(), pixels);
        assert_eq!(
            cache.stats().preparations,
            3,
            "Full prepares only the newly requested texture layout"
        );

        port.reads.borrow_mut().clear();
        let fast_again = load(ResourceDemand::FLAT).await.unwrap();
        assert!(payload_reads(&port).is_empty());
        assert!(
            fast_again
                .prepared
                .mips(normal, &fast_again.textures[&normal])
                .is_none(),
            "an already cached mip is still not part of a Flat request"
        );
        assert_eq!(cache.stats().preparations, 3);
    });
}

#[test]
fn shared_cpu_cache_does_not_hide_a_poisoned_previous_snapshot_even_on_a_warm_hit() {
    pollster::block_on(async {
        for warm in [false, true] {
            let port = Port::new();
            let cache = Arc::new(ResourceCache::default());
            let previous = port.model(None).await.unwrap();
            if warm {
                load_shared_asset(&port, port.root, AssetKind::Model, &cache, None)
                    .await
                    .unwrap();
            }
            let mut poisoned = previous.clone();
            let blob = *poisoned.blocks.keys().next().unwrap();
            poisoned.blocks.insert(blob, Arc::from([0u8; 4]));
            port.reads.borrow_mut().clear();
            let error =
                load_shared_asset(&port, port.root, AssetKind::Model, &cache, Some(&poisoned))
                    .await
                    .unwrap_err();
            assert_eq!(error.code(), Code::InvalidRequest, "warm={warm}");
            assert!(payload_reads(&port).is_empty());
            assert_eq!(previous.blocks[&blob].as_ref(), &[64, 128, 255, 255]);
        }
    });
}

#[test]
fn standalone_model_and_material_load_without_author_port_and_reuse_only_authorized_blocks() {
    pollster::block_on(async {
        let mut port = Port::new();
        let catalog = port.catalog.clone();
        let history = port.history_state().unwrap();
        let snapshot = port.model(None).await.unwrap();
        assert_eq!(
            (
                snapshot.models.len(),
                snapshot.materials.len(),
                snapshot.textures.len()
            ),
            (1, 1, 1)
        );
        assert_eq!(snapshot.root, port.root);
        assert_eq!(snapshot.stats.resource_bytes_read, 4);
        assert_eq!(
            snapshot.texture_version(AssetRef {
                asset: port.texture.asset,
                revision: None
            }),
            Some(port.texture)
        );
        let material = port
            .load(
                port.material,
                AssetKind::Material,
                SceneSnapshotLimits::default(),
                OperationContext::default(),
                None,
            )
            .await
            .unwrap();
        assert!(material.models.is_empty());
        assert_eq!((material.materials.len(), material.textures.len()), (1, 1));
        port.reads.borrow_mut().clear();
        let reused = port.model(Some(&snapshot)).await.unwrap();
        assert_eq!(reused.stats.resource_bytes_read, 0);
        assert_eq!(reused.stats.reused_resource_bytes, 4);
        for (blob, bytes) in &snapshot.blocks {
            assert!(Arc::ptr_eq(bytes, &reused.blocks[blob]));
        }
        assert_eq!(
            port.reads
                .borrow()
                .iter()
                .filter(|(_, role)| role == "content")
                .count(),
            4
        );
        port.fault = Fault::Deny(port.texture.asset);
        assert_eq!(
            port.model(Some(&snapshot)).await.unwrap_err().code(),
            Code::PermissionDenied
        );
        assert_eq!(port.catalog, catalog);
        assert_eq!(port.history_state().unwrap(), history);
        assert_eq!(port.revision, snapshot.project_revision);
    });
}

#[test]
fn wrong_response_identity_integrity_and_final_root_change_never_replace_the_prior_snapshot() {
    pollster::block_on(async {
        let mut port = Port::new();
        let prior = port.model(None).await.unwrap();
        for fault in [
            Fault::WrongProject,
            Fault::WrongAsset,
            Fault::WrongRevision,
            Fault::WrongRole,
            Fault::WrongDigest,
            Fault::WrongBytes,
            Fault::ChangedProjectRevision,
            Fault::FinalRootChanged,
        ] {
            port.fault = fault;
            port.reads.borrow_mut().clear();
            assert_eq!(
                port.model(Some(&prior)).await.unwrap_err().code(),
                Code::InvalidRequest
            );
        }
        port.fault = Fault::FinalRootDenied;
        port.reads.borrow_mut().clear();
        assert_eq!(
            port.model(Some(&prior)).await.unwrap_err().code(),
            Code::PermissionDenied
        );
        assert_eq!(
            prior.blocks.values().next().unwrap().as_ref(),
            &[64, 128, 255, 255]
        );
    });
}

#[test]
fn budgets_cancellation_wrong_catalog_owner_and_poisoned_cached_blocks_are_rejected() {
    pollster::block_on(async {
        let mut port = Port::new();
        let prior = port.model(None).await.unwrap();
        for limits in [
            SceneSnapshotLimits {
                max_resources: 2,
                ..SceneSnapshotLimits::default()
            },
            SceneSnapshotLimits {
                max_blocks: 0,
                ..SceneSnapshotLimits::default()
            },
            SceneSnapshotLimits {
                max_resource_bytes: 3,
                ..SceneSnapshotLimits::default()
            },
            SceneSnapshotLimits {
                max_descriptor_bytes: 1,
                ..SceneSnapshotLimits::default()
            },
        ] {
            assert_eq!(
                port.load(
                    port.root,
                    AssetKind::Model,
                    limits,
                    OperationContext::default(),
                    Some(&prior)
                )
                .await
                .unwrap_err()
                .code(),
                Code::BudgetExceeded
            );
        }
        let context = OperationContext::default();
        context.cancellation.cancel();
        assert_eq!(
            port.load(
                port.root,
                AssetKind::Model,
                SceneSnapshotLimits::default(),
                context,
                None
            )
            .await
            .unwrap_err()
            .code(),
            Code::Cancelled
        );
        assert_eq!(
            port.load(
                port.root,
                AssetKind::Model,
                SceneSnapshotLimits::default(),
                OperationContext::default().with_budget(1),
                None
            )
            .await
            .unwrap_err()
            .code(),
            Code::BudgetExceeded
        );
        let mut poisoned = prior.clone();
        let blob = *poisoned.blocks.keys().next().unwrap();
        poisoned.blocks.insert(blob, Arc::from([0u8; 4]));
        assert_eq!(
            port.model(Some(&poisoned)).await.unwrap_err().code(),
            Code::InvalidRequest
        );
        port.catalog
            .revisions
            .get_mut(&port.root.revision)
            .unwrap()
            .asset_id = port.material.asset;
        assert_eq!(
            port.model(None).await.unwrap_err().code(),
            Code::InvalidRequest
        );
        port.catalog
            .revisions
            .get_mut(&port.root.revision)
            .unwrap()
            .asset_id = port.root.asset;
        port.catalog.project_id = SequenceIdGenerator::new(84_000_000).generate();
        assert_eq!(
            port.model(None).await.unwrap_err().code(),
            Code::InvalidTarget
        );
    });
}

#[test]
fn old_pins_and_floating_material_texture_versions_coexist_without_current_version_guessing() {
    pollster::block_on(async {
        let mut port = Port::new();
        let mut ids = SequenceIdGenerator::new(85_000_000);
        let old_texture = ResourceVersion {
            revision: ids.generate(),
            ..port.texture
        };
        let old_material = ResourceVersion {
            revision: ids.generate(),
            ..port.material
        };
        let old_pixels = vec![255, 0, 0, 255];
        port.insert(
            old_texture,
            pixel_texture(&old_pixels),
            vec![("pixels/0", old_pixels)],
            false,
        );
        port.insert(
            old_material,
            material_document(AssetRef {
                asset: old_texture.asset,
                revision: Some(old_texture.revision),
            }),
            vec![],
            false,
        );
        let mut document =
            AssetDocument::decode(&port.bytes[&(port.root, "content".into())]).unwrap();
        let AssetData::Model(model) = &mut document.data else {
            panic!("model fixture")
        };
        model.material_slots.insert(
            0,
            MaterialSlot {
                id: local("old-material"),
                material: Some(AssetRef {
                    asset: old_material.asset,
                    revision: Some(old_material.revision),
                }),
            },
        );
        port.insert(port.root, document, vec![], true);
        let snapshot = port.model(None).await.unwrap();
        assert_eq!((snapshot.materials.len(), snapshot.textures.len()), (2, 2));
        assert_eq!(
            snapshot.material_version(AssetRef {
                asset: port.material.asset,
                revision: None
            }),
            Some(port.material)
        );
        assert_eq!(
            snapshot.material_version(AssetRef {
                asset: port.material.asset,
                revision: Some(old_material.revision)
            }),
            Some(old_material)
        );
        assert_eq!(
            snapshot.texture_version(AssetRef {
                asset: port.texture.asset,
                revision: None
            }),
            Some(port.texture)
        );
        assert_eq!(
            snapshot.texture_version(AssetRef {
                asset: port.texture.asset,
                revision: Some(old_texture.revision)
            }),
            Some(old_texture)
        );
        assert_eq!(snapshot.stats.resource_bytes_read, 8);
    });
}

struct GeometrySource(Arc<[u8]>);
impl cell_3d_tools::SourceResolver for GeometrySource {
    fn resolve<'a>(
        &'a mut self,
        request: &'a cell_3d_tools::DependencyRequest,
    ) -> cell_3d_tools::ImportFuture<'a, Arc<[u8]>> {
        Box::pin(async move {
            assert_eq!(request.path, "triangle.bin");
            assert!(self.0.len() as u64 <= request.max_bytes);
            Ok(self.0.clone())
        })
    }
}

#[test]
fn real_project_model_and_material_preview_preserve_history_head_and_read_only_reopen() {
    use cell_3d::projection::{Versioned, project_static_model};
    use cell_project::{
        DesktopProjectSession, ProjectAccessMode, ProjectCommandStatus, ProjectEntryRef,
        ProjectSessionCommandPort,
    };
    use cell_storage::{DesktopFsStorage, StorageScheme};
    use db::{ProjectWorkspace, ResourceRepository};
    use scene_editor::{
        ImportRecordAdapter, PrefabProjectAdapter, StaticGltfImport, ThreeDResourceAdapter,
    };

    pollster::block_on(async {
        let temp = tempfile::tempdir().unwrap();
        let root_path = temp.path().join("AssetPreview.cell");
        let project: ProjectId = SequenceIdGenerator::default().generate();
        let workspace =
            ProjectWorkspace::create(&root_path, ProjectManifest::new(project, "Asset Preview"))
                .unwrap();
        let storage = DesktopFsStorage::builder()
            .mount(
                StorageScheme::Project,
                workspace.layout().resource_storage_root(),
            )
            .build()
            .unwrap();
        let repository =
            ResourceRepository::create(storage, SequenceIdGenerator::default(), "Asset Preview")
                .await
                .unwrap();
        assert_eq!(repository.catalog().project_id, project);
        let catalog = repository.catalog().clone();
        drop(repository);
        current_project::initialize_current(&root_path, catalog).await;
        let session = DesktopProjectSession::open(&root_path, ProjectAccessMode::Writable)
            .await
            .unwrap();
        session
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(ImportRecordAdapter::new()))
            .unwrap();
        session
            .register_domain_adapter(Arc::new(PrefabProjectAdapter::new()))
            .unwrap();
        let geometry = [0_f32, 0., 0., 1., 0., 0., 0., 1., 0.]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect::<Vec<_>>();
        let source = serde_json::to_vec(&serde_json::json!({
            "asset":{"version":"2.0"},"scene":0,"scenes":[{"nodes":[0,1]}],
            "nodes":[{"mesh":0},{"mesh":0,"translation":[2,0,0]}],
            "meshes":[{"primitives":[{"attributes":{"POSITION":0},"material":0}]}],
            "materials":[{"name":"Copper","pbrMetallicRoughness":{"baseColorFactor":[0.8,0.4,0.2,1],"metallicFactor":0.2,"roughnessFactor":0.7}}],
            "buffers":[{"byteLength":36,"uri":"triangle.bin"}],"bufferViews":[{"buffer":0,"byteLength":36}],
            "accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}]
        })).unwrap();
        let job = StaticGltfImport::begin(
            &session,
            cell_3d_tools::ImportOptions::new("asset-preview", "triangle.gltf"),
            session.revision(),
            OperationContext::default(),
        )
        .await
        .unwrap();
        let prepared = job
            .prepare(
                &session,
                &source,
                &mut GeometrySource(geometry.into()),
                &mut SequenceIdGenerator::new(86_000_000),
                ProjectEntryRef::Project { id: project },
            )
            .await
            .unwrap();
        assert_eq!(
            session.apply_prepared(prepared).await.unwrap().status,
            ProjectCommandStatus::Applied
        );
        let catalog = session.current_catalog();
        assert!(!catalog.assets.values().any(|a| a.kind == AssetKind::Scene));
        let model = catalog
            .assets
            .values()
            .find(|a| a.kind == AssetKind::Model)
            .unwrap();
        let model = ResourceVersion {
            asset: model.id,
            revision: model.current_revision.unwrap(),
        };
        let material = catalog
            .assets
            .values()
            .find(|a| a.kind == AssetKind::Material)
            .unwrap();
        let material = ResourceVersion {
            asset: material.id,
            revision: material.current_revision.unwrap(),
        };
        let before_head = std::fs::read(root_path.join(".cell/HEAD.json")).unwrap();
        let before_history = session.history_state();
        let before_revision = session.revision();
        let snapshot = AssetResourceSnapshot::load(
            &session,
            model,
            AssetKind::Model,
            scene_editor::SceneSnapshotRequest {
                project,
                revision: before_revision,
                limits: SceneSnapshotLimits::default(),
                context: OperationContext::default(),
            },
            None,
        )
        .await
        .unwrap();
        let material_snapshot = AssetResourceSnapshot::load(
            &session,
            material,
            AssetKind::Material,
            scene_editor::SceneSnapshotRequest {
                project,
                revision: before_revision,
                limits: SceneSnapshotLimits::default(),
                context: OperationContext::default(),
            },
            None,
        )
        .await
        .unwrap();
        assert_eq!(material_snapshot.materials.len(), 1);
        assert!(material_snapshot.models.is_empty());
        let versioned = Versioned {
            version: model,
            document: snapshot.models[&model].as_ref().clone(),
        };
        let projection = project_static_model(
            &versioned,
            SceneSnapshotLimits::default().projection,
            &|| false,
        )
        .unwrap();
        assert_eq!(projection.draws.len(), 2);
        assert_eq!(
            snapshot.models[&model]
                .decode_primitive(&projection.draws[0].geometry.primitive, 4096, |block| {
                    snapshot.blocks.get(&block.blob).map(AsRef::as_ref)
                })
                .unwrap()
                .positions
                .len(),
            3
        );
        assert_eq!(session.current_catalog(), catalog);
        assert_eq!(session.history_state(), before_history);
        assert_eq!(session.revision(), before_revision);
        assert_eq!(
            std::fs::read(root_path.join(".cell/HEAD.json")).unwrap(),
            before_head
        );
        drop(session);

        let reopened = DesktopProjectSession::open(&root_path, ProjectAccessMode::ReadOnly)
            .await
            .unwrap();
        reopened
            .register_domain_adapter(Arc::new(ThreeDResourceAdapter::new()))
            .unwrap();
        let loaded = AssetResourceSnapshot::load(
            &reopened,
            model,
            AssetKind::Model,
            scene_editor::SceneSnapshotRequest {
                project,
                revision: reopened.revision(),
                limits: SceneSnapshotLimits::default(),
                context: OperationContext::default(),
            },
            Some(&snapshot),
        )
        .await
        .unwrap();
        assert_eq!(loaded.models, snapshot.models);
        assert_eq!(loaded.materials, snapshot.materials);
        assert_eq!(loaded.stats.resource_bytes_read, 0);
        assert!(loaded.stats.reused_resource_bytes > 0);
        assert_eq!(
            std::fs::read(root_path.join(".cell/HEAD.json")).unwrap(),
            before_head
        );
    });
}

#[test]
fn payload_identity_is_hashed_once_cold_and_not_rescanned_on_authorized_warm_arcs() {
    pollster::block_on(async {
        let port = Port::new();
        let cache = Arc::new(ResourceCache::default());
        let cold = load_shared_asset(&port, port.root, AssetKind::Model, &cache, None)
            .await
            .unwrap();
        assert_eq!(
            (
                cold.stats.payload_content_hashes,
                cold.stats.payload_content_hash_bytes,
                cold.stats.payload_role_validations
            ),
            (1, 4, 1)
        );
        assert_eq!(
            cache.stats().raw_content_hashes,
            0,
            "the producer proof must prevent a second cache hash"
        );
        port.reads.borrow_mut().clear();
        let warm = load_shared_asset(&port, port.root, AssetKind::Model, &cache, None)
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert_eq!(
            (
                warm.stats.payload_content_hashes,
                warm.stats.payload_content_hash_bytes,
                warm.stats.payload_role_validations
            ),
            (0, 0, 1)
        );
        assert_demand_headers_authorized(&port, &[port.texture]);
        port.reads.borrow_mut().clear();
        let prior = load_shared_asset(&port, port.root, AssetKind::Model, &cache, Some(&cold))
            .await
            .unwrap();
        assert!(payload_reads(&port).is_empty());
        assert_eq!(
            (
                prior.stats.payload_content_hashes,
                prior.stats.payload_role_validations
            ),
            (0, 1),
            "same Arc, descriptor and role is validated only once"
        );
        // Equal bytes in a caller-created allocation are not implicitly trusted by a warm cache.
        let mut replaced = cold.clone();
        let (blob, bytes) = replaced.blocks.iter().next().unwrap();
        let blob = *blob;
        let bytes = Arc::<[u8]>::from(bytes.to_vec());
        replaced.blocks.insert(blob, bytes);
        let checked =
            load_shared_asset(&port, port.root, AssetKind::Model, &cache, Some(&replaced))
                .await
                .unwrap();
        assert_eq!(
            (
                checked.stats.payload_content_hashes,
                checked.stats.payload_content_hash_bytes
            ),
            (1, 4)
        );
        assert_eq!(cache.stats().raw_content_hashes, 0);
    });
}

#[test]
fn previous_without_shared_cache_is_still_rehashed_on_the_next_load() {
    pollster::block_on(async {
        let port = Port::new();
        let first = port.model(None).await.unwrap();
        port.reads.borrow_mut().clear();
        let second = port.model(Some(&first)).await.unwrap();
        assert!(payload_reads(&port).is_empty());
        assert_eq!(
            (
                second.stats.payload_content_hashes,
                second.stats.payload_content_hash_bytes,
                second.stats.payload_role_validations
            ),
            (1, 4, 1)
        );
    });
}
