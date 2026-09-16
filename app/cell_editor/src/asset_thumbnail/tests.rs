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
    for triangle in primitive.indices.chunks_exact(3) {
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
        sphere: &sphere,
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
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(40);
    loop {
        if let Some(result) = host.poll() {
            return result;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "thumbnail background task timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn test_device_resources() -> Arc<DeviceResources> {
    pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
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
    // Outstanding foreground work defers admission; retirement restores background eligibility.
    let submitted = resources.new_frame().unwrap().submit().unwrap();
    assert!(!host.allows_background_work());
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
                .chunks_exact(4)
                .filter(|p| p[dominant] > p[other].saturating_add(40))
                .count()
                > 1000
        );
        assert!(image.pixels.chunks_exact(4).all(|p| p[3] == 255));
    }
    host.start(key(&blue), Arc::clone(&blue)).unwrap();
    let blue_image = wait(&mut host).result.unwrap();
    assert!(
        blue_image
            .pixels
            .chunks_exact(4)
            .filter(|p| p[2] > p[0].saturating_add(40))
            .count()
            > 1000
    );
    assert!(Arc::ptr_eq(
        &device,
        &host.state.as_ref().unwrap().context.shared_device()
    ));
    assert!(Arc::ptr_eq(&target, &host.state.as_ref().unwrap().target));

    // The same real geometry resource rendered with two different Model node transforms produces
    // different silhouettes, proving the host uses the frozen Model and its transforms/bounds.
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
    let round = Arc::new(round);
    host.start(key(&round), Arc::clone(&round)).unwrap();
    let round_image = wait(&mut host).result.unwrap();
    let mut elongated = (*round).clone();
    elongated.root.revision = SequenceIdGenerator::new(3000).generate();
    model.nodes[0].transform.scale = [0.22, 1.8, 0.22];
    elongated.models.clear();
    elongated.models.insert(elongated.root, Arc::new(model));
    let elongated = Arc::new(elongated);
    host.start(key(&elongated), Arc::clone(&elongated)).unwrap();
    let elongated_image = wait(&mut host).result.unwrap();
    let changed = round_image
        .pixels
        .chunks_exact(4)
        .zip(elongated_image.pixels.chunks_exact(4))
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
    assert_eq!(host.state.as_ref().unwrap().renderer.stats().draws, 0);
    assert_eq!(
        host.state.as_ref().unwrap().renderer.stats().geometry_bytes,
        0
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

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn thumbnail_worker_failure_reports_request_and_releases_pending_gate() {
    let snapshot = material_snapshot([1.; 4], 5000);
    let request = key(&snapshot);
    let mut host = AssetThumbnailHost::default();
    assert!(!host.allows_background_work());
    assert!(
        host.start(request.clone(), snapshot)
            .unwrap_err()
            .contains("GPU 尚未就绪")
    );
    assert!(!host.is_pending());

    let mut host = AssetThumbnailHost::default();
    host.tasks
        .dispatch(|| async { panic!("injected thumbnail panic") })
        .unwrap();
    host.pending = Some(request.clone());
    let completion = wait(&mut host);
    assert_eq!(completion.key, request);
    assert!(
        completion
            .result
            .unwrap_err()
            .contains("injected thumbnail panic")
    );
    assert!(!host.is_pending());
}
