use super::*;
use cell_id::{IdGeneratorExt, SequenceIdGenerator};
use std::collections::BTreeMap;

fn material_snapshot(color: [f64; 4], seed: u128) -> Arc<AssetResourceSnapshot> {
    let mut ids = SequenceIdGenerator::new(seed);
    let root = ResourceVersion {
        asset: ids.generate(),
        revision: ids.generate(),
    };
    Arc::new(AssetResourceSnapshot {
        effects: Default::default(),
        project: ids.generate(),
        project_revision: cell_project::ProjectRevision::INITIAL,
        root,
        kind: AssetKind::Material,
        model_animations: Default::default(),
        models: BTreeMap::new(),
        materials: BTreeMap::from([(
            root,
            Arc::new(MaterialAsset {
                model: MaterialModel::Pbr {
                    base_color: color,
                    metallic: 0.2,
                    roughness: 0.35,
                    emissive: [0.; 3],
                    normal_scale: 1.,
                    occlusion_strength: 1.,
                    extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
                },
                alpha: AlphaMode::Opaque,
                double_sided: false,
                textures: Vec::new(),
            }),
        )]),
        textures: BTreeMap::new(),
        blocks: BTreeMap::new(),
        current_versions: BTreeMap::from([(root.asset, root)]),
        stats: Default::default(),
        demand: cell_3d::display::ResourceDemand::FULL,
        prepared: Default::default(),
    })
}
fn key(snapshot: &AssetResourceSnapshot) -> ThumbnailRequestKey {
    ThumbnailRequestKey {
        project: snapshot.project,
        project_revision: snapshot.project_revision,
        asset: snapshot.root.asset,
        revision: snapshot.root.revision,
        generation: 7,
        profile: THUMBNAIL_PROFILE,
    }
}

#[test]
fn sphere_has_valid_unit_basis_uv_seam_and_outward_winding() {
    let sphere = sphere::PreviewSphere::new();
    let model = &sphere.model.document;
    model.validate().unwrap();
    AssetDocument::new(AssetData::Model(model.clone()))
        .validate_blob("preview-sphere", &sphere.bytes)
        .unwrap();
    let primitive = model
        .decode_primitive(&model.meshes[0].primitives[0].id, 2 * 1024 * 1024, |_| {
            Some(&sphere.bytes)
        })
        .unwrap();
    assert_eq!(primitive.positions.len(), 49 * 25);
    assert_eq!(primitive.indices.len(), 48 * 23 * 6);
    assert_eq!(primitive.texcoords.len(), 4);
    let normals = primitive.normals.as_ref().unwrap();
    let tangents = primitive.tangents.as_ref().unwrap();
    for (normal, tangent) in normals.iter().zip(tangents) {
        assert!((normal.iter().map(|v| v * v).sum::<f32>() - 1.).abs() < 1e-5);
        assert!((0..3).map(|i| normal[i] * tangent[i]).sum::<f32>().abs() < 1e-5);
        assert_eq!(tangent[3], 1.);
    }
    assert_eq!(primitive.texcoords[0][0], [0., 0.]);
    assert_eq!(primitive.texcoords[0][48], [1., 0.]);
    for triangle in primitive.indices.as_chunks::<3>().0 {
        let a = primitive.positions[triangle[0] as usize];
        let b = primitive.positions[triangle[1] as usize];
        let c = primitive.positions[triangle[2] as usize];
        let u: [f32; 3] = std::array::from_fn(|i| b[i] - a[i]);
        let v: [f32; 3] = std::array::from_fn(|i| c[i] - a[i]);
        let cross = [
            u[1] * v[2] - u[2] * v[1],
            u[2] * v[0] - u[0] * v[2],
            u[0] * v[1] - u[1] * v[0],
        ];
        assert!((0..3).map(|i| cross[i] * (a[i] + b[i] + c[i])).sum::<f32>() > 0.00001);
    }
}

#[test]
fn mismatched_snapshot_identity_is_rejected_before_gpu_dispatch() {
    let snapshot = material_snapshot([1., 0., 0., 1.], 100);
    let original = key(&snapshot);
    let mut host = AssetThumbnailHost::default();
    let mut bad = original.clone();
    bad.project_revision = cell_project::ProjectRevision::new(1);
    assert!(host.start(bad, Arc::clone(&snapshot)).is_err());
    assert!(!host.is_pending());
    let mut bad = original.clone();
    bad.asset = SequenceIdGenerator::new(500).generate();
    assert!(host.start(bad, Arc::clone(&snapshot)).is_err());
    let mut bad = original;
    bad.profile += 1;
    assert!(host.start(bad, snapshot).is_err());
    assert!(!host.is_pending());
}

#[test]
fn source_resolves_exact_pins_without_current_version_fallback() {
    let snapshot = material_snapshot([1.; 4], 800);
    let sphere = sphere::PreviewSphere::new();
    let source = SnapshotSource {
        snapshot: &snapshot,
        sphere: Some(&sphere),
    };
    let pinned = AssetRef {
        asset: snapshot.root.asset,
        revision: Some(snapshot.root.revision),
    };
    assert_eq!(source.resolve(&pinned), Some(snapshot.root));
    let missing = AssetRef {
        revision: Some(SequenceIdGenerator::new(950).generate()),
        ..pinned
    };
    assert_eq!(source.resolve(&missing), None);
    assert_eq!(
        source.resolve(&AssetRef {
            revision: None,
            ..pinned
        }),
        Some(snapshot.root)
    );
}

#[cfg(not(target_arch = "wasm32"))]
fn wait(host: &mut AssetThumbnailHost) -> ThumbnailResult {
    let resources = host.resources.as_ref().unwrap().clone();
    let context = RenderContext::from_device_resources(resources.clone(), None, None);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let uploads = render::core::upload_scheduler::UploadScheduler::shared(&resources).unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
    let small_limits = render::core::frame_resources::FrameResourceLimits {
        cpu_prepare_bytes: 4096,
        upload_bytes: 8192,
    };
    loop {
        resources.device().poll(wgpu::PollType::Poll).unwrap();
        uploads.collect_completed();
        if let Some(result) = host.poll() {
            return result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "thumbnail host frames timed out"
        );
        // 模拟 Host 双槽准入，不模拟缩略图自行推进上传或提交。
        if resources.budget().stats().submitted_frames + 2
            <= resources.budget().limits().max_inflight_frames
        {
            let limits = if host.state.is_none() {
                render::core::frame_resources::FrameResourceLimits {
                    cpu_prepare_bytes: 0,
                    ..Default::default()
                }
            } else {
                small_limits
            };
            let mut budget = render::core::frame_resources::FrameResourceBudget::new(limits);
            let mut pins = resources.new_frame().unwrap();
            let mut encoder = resources
                .device()
                .create_command_encoder(&Default::default());
            let _ = host.encode_pending(&mut eui_winit::UiGpuFrame {
                context: &context,
                encoder: &mut encoder,
                pins: &mut pins,
                images: ui.external_images_mut(),
                resources: &mut budget,
                logical_size: math::Vec2::splat(192.),
                physical_size: (192, 192),
                scale_factor: 1.,
            });
            let cap = budget.begin_upload_pump().unwrap();
            let report = uploads.pump(cap).unwrap();
            budget
                .finish_upload_pump(
                    report.staging_bytes,
                    report.payload_bytes,
                    report.blocked.is_some(),
                )
                .unwrap();
            assert_eq!(budget.stats().upload_pump_calls, 1);
            assert!(budget.stats().cpu_prepared_bytes <= limits.cpu_prepare_bytes);
            assert!(
                budget.stats().dynamic_upload_reserved_bytes
                    + budget.stats().scheduled_upload_bytes
                    <= limits.upload_bytes
            );
            resources.submit_tracked(encoder.finish(), pins).unwrap();
        }
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn test_device_resources() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("Thumbnail Host GPU: {:?}", adapter.get_info());
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: wgpu::Limits::downlevel_defaults()
                    .using_resolution(adapter.limits()),
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    })
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a real GPU adapter; run explicitly for thumbnail acceptance"]
fn gpu_thumbnail_host_reuses_device_and_renders_distinct_materials_and_models() {
    let red = material_snapshot([0.85, 0.015, 0.01, 1.], 1000);
    let blue = material_snapshot([0.01, 0.04, 0.85, 1.], 2000);
    let mut host = AssetThumbnailHost::default();
    let resources = test_device_resources();
    host.set_device_resources(resources.clone());
    assert!(host.allows_background_work());
    // 另一已跟踪槽位可用时，未完成 UI 工作不能饿死缩略图任务。
    let submitted = resources.new_frame().unwrap().submit().unwrap();
    assert!(host.allows_background_work());
    submitted.complete();
    assert!(host.allows_background_work());
    host.start(key(&red), Arc::clone(&red)).unwrap();
    assert!(host.is_pending());
    assert!(host.start(key(&blue), Arc::clone(&blue)).is_err());
    let first = wait(&mut host);
    assert_eq!(first.key, key(&red));
    let red_image = first.result.unwrap();
    assert!(Arc::ptr_eq(
        &resources,
        host.state.as_ref().unwrap().context.device_resources()
    ));
    let device = host.state.as_ref().unwrap().context.shared_device();
    let target = Arc::clone(&host.state.as_ref().unwrap().target);
    let rendered_materials = [(&red_image, 0usize, 2usize)];
    for (image, dominant, other) in rendered_materials {
        assert!(
            image
                .pixels
                .as_chunks::<4>()
                .0
                .iter()
                .filter(|p| p[dominant] > p[other].saturating_add(40))
                .count()
                > 1000
        );
        let chunks = image.pixels.as_chunks::<4>().0;
        // 透明背景：四角像素透明，主体球体像素不透明。
        assert_eq!(chunks[0][3], 0);
        assert_eq!(chunks[(THUMBNAIL_EDGE - 1) as usize][3], 0);
        assert!(chunks.iter().filter(|p| p[3] == 255).count() > 1000);
    }
    host.start(key(&blue), Arc::clone(&blue)).unwrap();
    let blue_image = wait(&mut host).result.unwrap();
    assert!(
        blue_image
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[2] > p[0].saturating_add(40))
            .count()
            > 1000
    );
    assert!(Arc::ptr_eq(
        &device,
        &host.state.as_ref().unwrap().context.shared_device()
    ));
    assert!(Arc::ptr_eq(&target, &host.state.as_ref().unwrap().target));

    // 同一真实几何使用两个不同模型节点变换会产生不同轮廓，
    // 用于证明 Host 使用冻结 Model 及其变换/包围盒。
    let sphere = sphere::PreviewSphere::new();
    let mut model = sphere.model.document;
    model.material_slots.push(MaterialSlot {
        id: LocalId::new("material").unwrap(),
        material: Some(AssetRef {
            asset: blue.root.asset,
            revision: Some(blue.root.revision),
        }),
    });
    model.meshes[0].primitives[0].material_slot = Some(LocalId::new("material").unwrap());
    let mut round = (*blue).clone();
    round.root = sphere.model.version;
    round.kind = AssetKind::Model;
    round.blocks.insert(model.blocks[0].blob, sphere.bytes);
    round.models.insert(round.root, Arc::new(model.clone()));
    let round = prepare_model_snapshot(round);
    host.start(key(&round), Arc::clone(&round)).unwrap();
    let round_image = wait(&mut host).result.unwrap();
    let mut elongated = (*round).clone();
    elongated.root.revision = SequenceIdGenerator::new(3000).generate();
    model.nodes[0].transform.scale = [0.22, 1.8, 0.22];
    elongated.models.clear();
    elongated.models.insert(elongated.root, Arc::new(model));
    let elongated = prepare_model_snapshot(elongated);
    host.start(key(&elongated), Arc::clone(&elongated)).unwrap();
    let elongated_image = wait(&mut host).result.unwrap();
    let changed = round_image
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(elongated_image.pixels.as_chunks::<4>().0)
        .filter(|(a, b)| (0..3).any(|i| a[i].abs_diff(b[i]) > 30))
        .count();
    assert!(
        changed > 1000,
        "different Model silhouettes must change pixels: {changed}"
    );
    assert!(Arc::ptr_eq(
        &device,
        &host.state.as_ref().unwrap().context.shared_device()
    ));
    assert!(Arc::ptr_eq(&target, &host.state.as_ref().unwrap().target));
    drop(elongated);
    host.poll();
    assert!(
        host.state.is_none(),
        "expired input releases the reusable thumbnail view and its leases"
    );
    for (name, image) in [
        ("red", red_image),
        ("blue", blue_image),
        ("round", round_image),
        ("elongated", elongated_image),
    ] {
        image::save_buffer(
            format!("/tmp/cell-thumbnail-{name}.png"),
            &image.pixels,
            image.width,
            image.height,
            image::ColorType::Rgba8,
        )
        .unwrap();
    }
}

#[test]
fn thumbnail_queue_requires_device_and_cancel_releases_pending_gate() {
    let snapshot = material_snapshot([1.; 4], 5000);
    let request = key(&snapshot);
    let mut host = AssetThumbnailHost::default();
    assert!(!host.allows_background_work());
    assert!(
        host.start(request.clone(), snapshot.clone())
            .unwrap_err()
            .contains("GPU 尚未就绪")
    );
    assert!(!host.is_pending());
    host.pending = Some(PendingThumbnail {
        key: request.clone(),
        snapshot,
        camera: None,
        #[cfg(feature = "pathtrace")]
        pathtrace: None,
        #[cfg(feature = "pathtrace")]
        use_raster_fallback: false,
        readback_premultiplied: false,
        mapping: None,
        cancelled: None,
        completed: None,
    });
    assert!(host.cancel_pending());
    let completion = host.poll().unwrap();
    assert_eq!(completion.key, request);
    assert!(completion.result.unwrap_err().contains("取消"));
    assert!(!host.is_pending());
    assert_eq!(host.frame_demand(), FrameDemand::default());
}

#[test]
fn map_callback_drop_marks_only_an_unsubmitted_request_as_abandoned() {
    let abandoned = MapSignal::default();
    drop(map_callback(abandoned.clone()));
    assert!(matches!(
        abandoned.0.lock().unwrap().take(),
        Some(MapOutcome::Abandoned)
    ));
    assert!(abandoned.2.is_complete());
    let mapped = MapSignal::default();
    map_callback(mapped.clone()).complete(Ok(()));
    assert!(matches!(
        mapped.0.lock().unwrap().take(),
        Some(MapOutcome::Finished(Ok(())))
    ));
    assert!(mapped.2.is_complete());
    assert_ne!(mapped.1, abandoned.1);
}

// 真实授权加载器在 Host 帧前创建不透明 VerifiedPrimitive。
// 手工构造且缺少 CPU 准备数据的模型快照不能触发 GPU 线程解码。
#[cfg(not(target_arch = "wasm32"))]
fn prepare_model_snapshot(snapshot: AssetResourceSnapshot) -> Arc<AssetResourceSnapshot> {
    use cell_project::{
        ProjectExplorerSnapshot, ProjectHistoryState, ProjectResourceBlob,
        ProjectResourceBlobRequest, ProjectSessionFuture, ProjectSessionPortError,
        ProjectSessionQueryPort,
    };
    use db::{
        AssetPath, AssetRecord, AssetRevision, BlobId, BlobReference, ProjectManifest,
        ResourceCatalog,
    };
    /// 缩略图测试使用的项目清单、目录和精确字节查询源。
    struct Source {
        manifest: ProjectManifest,
        catalog: ResourceCatalog,
        bytes: BTreeMap<(ResourceVersion, String), Vec<u8>>,
        revision: cell_project::ProjectRevision,
    }
    impl ProjectSessionQueryPort for Source {
        fn manifest(&self) -> &ProjectManifest {
            &self.manifest
        }
        fn current_catalog(&self) -> Result<ResourceCatalog, ProjectSessionPortError> {
            Ok(self.catalog.clone())
        }
        fn history_state(&self) -> Result<ProjectHistoryState, ProjectSessionPortError> {
            Ok(Default::default())
        }
        fn current_explorer_snapshot(
            &self,
        ) -> Result<ProjectExplorerSnapshot, ProjectSessionPortError> {
            Ok(ProjectExplorerSnapshot {
                project_id: self.manifest.project_id,
                generation: self.revision.value(),
                entries: vec![],
            })
        }
        fn read_resource_blob(
            &self,
            request: ProjectResourceBlobRequest,
            context: cell_storage::OperationContext,
        ) -> ProjectSessionFuture<'_, ProjectResourceBlob> {
            Box::pin(async move {
                assert_eq!(request.project, self.manifest.project_id);
                assert_eq!(request.expected_project_revision, Some(self.revision));
                let version = ResourceVersion {
                    asset: request.asset,
                    revision: request.revision,
                };
                let bytes = self.bytes[&(version, request.role.clone())].clone();
                context.check(bytes.len() as u64).unwrap();
                assert!(bytes.len() as u64 <= request.max_bytes);
                Ok(ProjectResourceBlob {
                    project: request.project,
                    project_revision: self.revision,
                    asset: request.asset,
                    revision: request.revision,
                    role: request.role,
                    blob: BlobId::for_bytes(&bytes),
                    bytes,
                })
            })
        }
    }
    let mut source = Source {
        manifest: ProjectManifest::new(snapshot.project, "Thumbnail CPU fixture"),
        catalog: ResourceCatalog::new(snapshot.project, "Thumbnail CPU fixture"),
        bytes: BTreeMap::new(),
        revision: snapshot.project_revision,
    };
    let mut documents: Vec<_> = snapshot
        .models
        .iter()
        .map(|(v, m)| (*v, AssetDocument::new(AssetData::Model((**m).clone()))))
        .collect();
    documents.extend(
        snapshot
            .materials
            .iter()
            .map(|(v, m)| (*v, AssetDocument::new(AssetData::Material((**m).clone())))),
    );
    let mut ids = SequenceIdGenerator::new(991000);
    for (version, document) in documents {
        let now = serde_json::from_str("\"2026-09-16T00:00:00Z\"").unwrap();
        source.catalog.assets.insert(
            version.asset,
            AssetRecord {
                id: version.asset,
                kind: document.kind(),
                path: AssetPath::new(format!("{}.asset", version.asset.as_raw())).unwrap(),
                display_name: "Thumbnail test".into(),
                tags: Default::default(),
                current_revision: Some(version.revision),
                created_at: now,
                updated_at: now,
            },
        );
        let mut payloads = vec![("content".to_owned(), document.encode().unwrap())];
        payloads.extend(
            document
                .blobs()
                .iter()
                .map(|b| (b.role.clone(), snapshot.blocks[&b.blob].to_vec())),
        );
        let mut blobs = Vec::new();
        for (role, bytes) in payloads {
            blobs.push(BlobReference {
                role: role.clone(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            });
            source.bytes.insert((version, role), bytes);
        }
        source.catalog.revisions.insert(
            version.revision,
            AssetRevision {
                id: version.revision,
                asset_id: version.asset,
                parent: None,
                author: ids.generate(),
                created_at: now,
                message: "Thumbnail fixture".into(),
                blobs,
            },
        );
    }
    Arc::new(
        pollster::block_on(AssetResourceSnapshot::load_with_cache(
            &source,
            snapshot.root,
            AssetKind::Model,
            scene_editor::SceneSnapshotRequest {
                project: snapshot.project,
                revision: snapshot.project_revision,
                limits: Default::default(),
                context: Default::default(),
            },
            None,
            snapshot.demand,
            Some(Arc::new(
                editor_resources::resource_cache::ResourceCache::default(),
            )),
        ))
        .unwrap(),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn encode_without_submit(
    host: &mut AssetThumbnailHost,
    resources: &Arc<DeviceResources>,
    limits: render::core::frame_resources::FrameResourceLimits,
) -> (
    wgpu::CommandBuffer,
    render::core::resource_budget::FramePins,
    render::core::frame_resources::FrameResourceStats,
) {
    encode_with_budget(
        host,
        resources,
        render::core::frame_resources::FrameResourceBudget::new(limits),
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn encode_with_budget(
    host: &mut AssetThumbnailHost,
    resources: &Arc<DeviceResources>,
    mut budget: render::core::frame_resources::FrameResourceBudget,
) -> (
    wgpu::CommandBuffer,
    render::core::resource_budget::FramePins,
    render::core::frame_resources::FrameResourceStats,
) {
    let context = RenderContext::from_device_resources(resources.clone(), None, None);
    let mut ui =
        render::UiMeshRenderer::new_with_format(&context, wgpu::TextureFormat::Rgba8UnormSrgb);
    let mut encoder = resources
        .device()
        .create_command_encoder(&Default::default());
    let mut pins = resources.new_frame().unwrap();
    host.encode_pending(&mut eui_winit::UiGpuFrame {
        context: &context,
        encoder: &mut encoder,
        pins: &mut pins,
        images: ui.external_images_mut(),
        resources: &mut budget,
        logical_size: math::Vec2::splat(192.),
        physical_size: (192, 192),
        scale_factor: 1.,
    })
    .unwrap();
    (encoder.finish(), pins, budget.stats())
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "requires a real GPU adapter; shared Host-frame cancellation and readback lifecycle"]
fn gpu_thumbnail_queue_defers_cancels_and_drains_old_device_readback() {
    use render::core::frame_resources::FrameResourceLimits;
    let red = material_snapshot([0.85, 0.015, 0.01, 1.], 12000);
    let blue = material_snapshot([0.01, 0.04, 0.85, 1.], 13000);
    let resources = test_device_resources();
    let mut host = AssetThumbnailHost::default();
    host.set_device_resources(resources.clone());
    let before = resources.budget().stats().physical_bytes;
    host.start(key(&red), red.clone()).unwrap();
    assert!(
        host.state.is_none(),
        "start must only queue input, not initialize GPU state"
    );
    assert_eq!(resources.budget().stats().physical_bytes, before);
    let mut exhausted = render::core::frame_resources::FrameResourceBudget::default();
    exhausted
        .reserve_dynamic_upload(exhausted.limits().upload_bytes)
        .unwrap();
    let (deferred, deferred_pins, _) = encode_with_budget(&mut host, &resources, exhausted);
    assert!(
        host.state.is_none(),
        "insufficient remaining allowance defers initialization"
    );
    assert!(host.is_pending(), "deferral must preserve the request");
    assert!(host.frame_demand().budget_deferred);
    drop(deferred);
    drop(deferred_pins);
    let (initialization, initialization_pins, initialization_stats) = encode_without_submit(
        &mut host,
        &resources,
        FrameResourceLimits {
            cpu_prepare_bytes: 0,
            ..Default::default()
        },
    );
    assert!(initialization_stats.dynamic_upload_reserved_bytes > 0);
    assert!(
        initialization_stats.dynamic_upload_reserved_bytes
            <= FrameResourceLimits::default().upload_bytes
    );
    assert_eq!(initialization_stats.cpu_prepared_bytes, 0);
    drop(initialization);
    drop(initialization_pins);
    let (command, pins, stats) = encode_without_submit(
        &mut host,
        &resources,
        FrameResourceLimits {
            cpu_prepare_bytes: 0,
            upload_bytes: 0,
        },
    );
    assert_eq!(stats.cpu_prepared_bytes, 0);
    assert_eq!(stats.dynamic_upload_reserved_bytes, 0);
    assert_eq!(stats.upload_pump_calls, 0, "only the Host may pump");
    assert!(host.frame_demand().cpu_preparation_pending);
    assert_eq!(
        resources.budget().stats().by_class[&ResourceClass::Readback],
        READBACK_BYTES
    );
    drop(command);
    drop(pins);
    assert!(host.cancel_pending());
    let cancelled = host.poll().unwrap();
    assert_eq!(cancelled.key, key(&red));
    assert!(cancelled.result.unwrap_err().contains("取消"));

    host.start(key(&blue), blue.clone()).unwrap();
    wait(&mut host).result.unwrap();
    host.start(key(&red), red.clone()).unwrap();
    let (command, pins, stats) =
        encode_without_submit(&mut host, &resources, FrameResourceLimits::default());
    assert_eq!(stats.upload_pump_calls, 0);
    assert!(host.frame_demand().gpu_readback_pending);
    drop(command); // Host 在提交前拒绝该帧，映射不能提前启动。
    drop(pins);
    assert!(host.poll().is_none());
    assert!(!host.frame_demand().gpu_readback_pending);
    assert!(host.frame_demand().budget_deferred);
    let retried = wait(&mut host);
    assert_eq!(retried.key, key(&red));
    retried.result.unwrap();

    host.start(key(&blue), blue.clone()).unwrap();
    let (command, pins, _) =
        encode_without_submit(&mut host, &resources, FrameResourceLimits::default());
    assert!(host.frame_demand().gpu_readback_pending);
    resources.submit_tracked(command, pins).unwrap();
    assert!(host.cancel_pending());
    let mapped_cancel = wait(&mut host);
    assert_eq!(mapped_cancel.key, key(&blue));
    assert!(mapped_cancel.result.unwrap_err().contains("取消"));
    assert!(!host.is_pending());

    host.start(key(&red), red.clone()).unwrap();
    let (command, pins, _) =
        encode_without_submit(&mut host, &resources, FrameResourceLimits::default());
    resources.submit_tracked(command, pins).unwrap();
    let replacement = test_device_resources();
    host.set_device_resources(replacement.clone());
    assert!(
        host.start(key(&blue), blue.clone()).is_err(),
        "old mapping must drain before another task starts"
    );
    let late = wait(&mut host);
    assert_eq!(late.key, key(&red));
    assert!(late.result.unwrap_err().contains("设备已更换"));
    assert!(host.state.is_none());
    host.start(key(&blue), blue.clone()).unwrap();
    wait(&mut host).result.unwrap();
    assert!(Arc::ptr_eq(
        &replacement,
        host.state.as_ref().unwrap().context.device_resources()
    ));
    assert!(!Arc::ptr_eq(
        &resources,
        host.state.as_ref().unwrap().context.device_resources()
    ));
}

fn map_callback(signal: MapSignal) -> MapCallback {
    let scheduler = Arc::new(GpuWorkScheduler::default());
    let client = scheduler.register(GpuWorkPriority::Thumbnail);
    MapCallback {
        signal,
        _admission: client.try_acquire().unwrap(),
    }
}

#[test]
fn suspended_surface_withdraws_waiting_thumbnail_and_background_turn_continues() {
    let scheduler = Arc::new(GpuWorkScheduler::default());
    let active = scheduler.register(GpuWorkPriority::Interactive);
    let background = scheduler.register(GpuWorkPriority::Background);
    let mut host = AssetThumbnailHost {
        admission: Some(scheduler.register(GpuWorkPriority::Thumbnail)),
        ..Default::default()
    };
    let permit = active.try_acquire().unwrap();
    assert!(host.admission.as_ref().unwrap().try_acquire().is_none());
    assert!(background.try_acquire().is_none());
    // Host 经 gpu_surface_unavailable 调用，无需取得 surface。
    host.suspend_background_work();
    drop(permit);
    assert!(background.try_acquire().is_some());
}

#[test]
#[cfg(feature = "pathtrace")]
fn subsurface_preview_sphere_is_the_same_canonical_closed_shell() {
    use render::pathtrace::{input::*, prepare};
    let sphere = sphere::PreviewSphere::new();
    let geometry = sphere.verified.decoded_arc();
    for row in 0..=24 {
        assert_eq!(
            geometry.positions[row * 49],
            geometry.positions[row * 49 + 48]
        );
    }
    for column in 0..=48 {
        assert_eq!(geometry.positions[column], [0., 1., 0.]);
        assert_eq!(geometry.positions[24 * 49 + column], [0., -1., 0.]);
    }
    let source = TraceScene {
        meshes: vec![TraceMesh {
            name: "canonical preview sphere".into(),
            geometry: (*geometry).clone(),
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial {
            base_color: [1.; 4],
            metallic: 0.,
            double_sided: true,
            extensions: cell_3d::asset::PbrExtensions {
                subsurface: cell_3d::asset::PbrSubsurface {
                    weight: 1.,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    };
    let prepared = prepare::prepare(&source).unwrap();
    assert!(prepared.features().has_subsurface);
}

#[test]
fn thumbnail_profile_is_v2_for_transparent_pathtrace() {
    assert_eq!(THUMBNAIL_PROFILE, 2);
    assert_eq!(BACKGROUND, [0.0, 0.0, 0.0, 0.0]);
}

#[test]
fn unpremultiply_rgba8_restores_straight_srgb_and_clears_transparent_pixels() {
    let mut pixels = vec![
        120, 80, 40, 0, // fully transparent -> RGB cleared to 0
        200, 100, 50, 255, // fully opaque -> unchanged
        100, 50, 25, 128, // ~50% premultiplied -> ~200, 100, 50
        255, 255, 255, 128, // clamped to 255
    ];
    unpremultiply_rgba8(&mut pixels);
    assert_eq!(&pixels[0..4], &[0, 0, 0, 0]);
    assert_eq!(&pixels[4..8], &[200, 100, 50, 255]);
    assert_eq!(&pixels[8..12], &[199, 100, 50, 128]);
    assert_eq!(&pixels[12..16], &[255, 255, 255, 128]);
}

#[test]
#[cfg(feature = "pathtrace")]
fn pathtrace_thumbnail_settings_and_studio_rig_enable_transparent_background() {
    let settings = thumbnail_trace_settings();
    assert_eq!(settings.background_mode, 4);
    assert!(settings.hide_rect_lights_from_camera);
    assert!(settings.adaptive_background);
    assert_eq!(
        settings.sampling,
        cell_3d::render_recipe::RecipeSampling::Sobol4
    );

    let bounds = WorldBounds {
        min: [-1.0, -1.0, -1.0],
        max: [1.0, 1.0, 1.0],
    };
    let lights = thumbnail_studio_lights(bounds).unwrap();
    assert_eq!(lights.len(), 3);

    let env = thumbnail_studio_environment().unwrap();
    assert_eq!(env.width, 256);
    assert_eq!(env.height, 128);
    assert_eq!(env.pixels.len(), 256 * 128);
}


#[test]
fn thumbnail_camera_views_are_distinct_and_default_is_front_perspective() {
    assert_eq!(ModelThumbnailView::default(), ModelThumbnailView::Front);
    let bounds = WorldBounds {
        min: [-1.0, -1.0, -1.0],
        max: [1.0, 1.0, 1.0],
    };
    let size = math::Vec2::splat(THUMBNAIL_EDGE as f32);
    let mut directions = Vec::new();
    for view in ModelThumbnailView::ALL {
        let mut orbit = OrbitCamera::default();
        apply_thumbnail_camera_view(&mut orbit, view);
        orbit.fit(Some(bounds), size).unwrap();
        let cam = orbit.camera(size).unwrap();
        assert_eq!(orbit.projection(), CameraProjection::Perspective);
        directions.push((view, cam.forward));
    }
    // Front looks from +Z toward origin (forward = [0, 0, -1])
    let front_fwd = directions[0].1;
    assert!(
        front_fwd[0].abs() < 1e-3 && front_fwd[1].abs() < 1e-3 && front_fwd[2] < -0.99,
        "unexpected front forward vector: {:?}",
        front_fwd
    );
    // All 6 viewpoints must produce distinct camera look directions
    for i in 0..directions.len() {
        for j in (i + 1)..directions.len() {
            let a = directions[i].1;
            let b = directions[j].1;
            let dist_sq = (a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2);
            assert!(
                dist_sq > 1e-2,
                "{:?} and {:?} produced nearly identical camera directions: {:?} vs {:?}",
                directions[i].0,
                directions[j].0,
                a,
                b
            );
        }
    }
}
