use super::*;
use cell_3d::{
    asset::LocalId,
    parametric::{ParametricMesh, generate_mesh},
    projection::{GeneratedGeometryKey, ProjectedComponentId},
};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

const ANCHOR: [[f64; 4]; 4] = [
    [1., 0., 0., 0.],
    [0., 1., 0., 0.],
    [0., 0., 1., 0.],
    [0., 0., 0., 1.],
];

fn pose(position: Point, angle: f64) -> Affine3d {
    let (s, c) = (angle * 0.5).sin_cos();
    Affine3d::from_scale_rotation_translation([1.; 3], [0., 0., s, c], position)
}

fn wall() -> SceneBody {
    let mut ids = SequenceIdGenerator::new(90400);
    let mut cube = cell_3d::parametric::CubeMesh::default();
    cube.length = 0.2;
    cube.height = 0.7;
    cube.width = 0.7;
    let mesh = generate_mesh(&ParametricMesh::Cube(cube)).unwrap();
    SceneBody {
        id: DrawIdentity {
            component: ProjectedComponentId::Prefab {
                instance: ids.generate(),
                component: ids.generate(),
            },
            node: LocalId::new("generated").unwrap(),
            primitive: LocalId::new("surface").unwrap(),
        },
        geometry: GeometrySourceKey::Generated(GeneratedGeometryKey {
            generator_version: 1,
            fingerprint: mesh.fingerprint(),
        }),
        shape: SceneShape::Box([0.2, 0.7, 0.7]),
        world: pose([0.3, 0.35, 0.35], 0.),
        mesh: Some(mesh.decoded_arc()),
    }
}

#[test]
fn fire_collision_rigid_step_handles_paused_edits_teleports_and_seeks() {
    let start = pose([0.; 3], 0.);
    let end = pose([0.06, 0., 0.], 0.3);
    let (middle, linear, angular) = next_pose(start, end, 2, 0.1).unwrap();
    assert_eq!(middle.columns()[3], [0.03, 0., 0.]);
    assert!((middle.columns()[0][1] - 0.15_f64.sin()).abs() < 1e-8);
    assert_eq!(linear, [1.8, 0., 0.]);
    assert_eq!(angular, [0., 0., 9.]);
    assert!(next_pose(start, start, 1, 0.1).is_none());
    assert!(next_pose(start, end, 0, 0.1).is_none());
    assert!(next_pose(start, end, 8, 0.1).is_none());
    assert!(next_pose(start, pose([1., 0., 0.], 0.), 1, 0.1).is_none());
}

#[test]
fn fire_collision_separates_prefabs_and_bakes_anchor_scale_and_mirror() {
    let mut ids = SequenceIdGenerator::new(90500);
    let mut second = wall();
    let ProjectedComponentId::Prefab { component, .. } = second.id.component else {
        unreachable!()
    };
    second.id.component = ProjectedComponentId::Prefab {
        instance: ids.generate(),
        component,
    };
    second.world = pose([1., 0., 0.], 0.);
    let bodies = SceneBodies {
        bodies: vec![wall(), second],
        skipped: 0,
    };
    let mut history = CollisionHistory::default();
    let mut anchor = ANCHOR;
    anchor[0][0] = -2.;
    anchor[3][0] = 0.1;
    let grid = SimulationGrid::default();
    let result = history.step(&bodies, anchor, grid, 0);
    assert_eq!(result.len(), 2);
    assert_eq!(history.previous.len(), 2);
    let ColliderFrame::Box {
        center,
        half_extents,
        ..
    } = result[0].shape()
    else {
        panic!()
    };
    assert_eq!(*center, [-0.1, 0.35, 0.35]);
    assert_eq!(*half_extents, [0.05, 0.35, 0.35]);
    let ColliderFrame::Box { center, .. } = result[1].shape() else {
        panic!()
    };
    assert_eq!(center[0], -0.45);
    assert!(
        history
            .step(&SceneBodies::default(), anchor, grid, 1)
            .is_empty()
    );
    assert!(history.previous.is_empty());
    let (shape, _) = analytic(SceneShape::Sphere(0.5), Affine3d::IDENTITY, 0.1).unwrap();
    assert!(matches!(shape, AnalyticCollider::Sphere { radius: 0.5 }));
    let (shape, _) = analytic(SceneShape::Box([0.001, 1., 1.]), Affine3d::IDENTITY, 0.1).unwrap();
    assert!(matches!(shape, AnalyticCollider::Box { size } if size[0] >= 0.1));
}

#[test]
fn fire_collision_voxelizes_shear_reuses_mask_and_rejects_open_mesh() {
    let mut body = wall();
    let mut matrix = body.world.columns();
    matrix[1][0] = 0.2;
    body.world = Affine3d::from_columns(matrix);
    let mut bodies = SceneBodies {
        bodies: vec![body],
        skipped: 0,
    };
    let mut history = CollisionHistory::default();
    let grid = SimulationGrid::default();
    let mask = |b: &SceneBoundary| {
        let ColliderFrame::Mesh {
            occupancy_words, ..
        } = b.shape()
        else {
            panic!()
        };
        occupancy_words.clone()
    };
    let first = mask(&history.step(&bodies, ANCHOR, grid, 1)[0]);
    assert!(first.iter().any(|v| *v != 0));
    let again = mask(&history.step(&bodies, ANCHOR, grid, 1)[0]);
    assert!(Arc::ptr_eq(&first, &again));
    let body = &mut bodies.bodies[0];
    body.shape = SceneShape::Mesh;
    Arc::make_mut(body.mesh.as_mut().unwrap())
        .indices
        .truncate(33);
    assert!(history.step(&bodies, ANCHOR, grid, 1).is_empty());
    assert!(history.warning.as_ref().unwrap().contains("闭合"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "需要支持 SHADER_F16 的计算设备，回读真实的稀疏密度和 MAC 界面速度"]
fn fire_collision_reads_solver_fields() {
    use cell_fire::{
        engine::{
            pool_layout::{BrickSize, GridDivisor},
            sparse_fluid::SparseFluid,
        },
        library::{
            fire_simulation::{FireSimulation, SimulationBackend},
            options::{EmitterKind, EmitterOptions, SimulationOptions, VelocityOptions},
        },
    };
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default())).unwrap();
    eprintln!("fire_collision adapter {:?}", adapter.get_info());
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_features: wgpu::Features::SHADER_F16
            | wgpu::Features::TEXTURE_ADAPTER_SPECIFIC_FORMAT_FEATURES,
        required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
        ..Default::default()
    }))
    .unwrap();
    let grid = SimulationGrid {
        brick_size: BrickSize::Eight,
        voxel_size: 0.1,
        velocity_divisor: GridDivisor::Full,
        seed: 904,
        ..Default::default()
    };
    let mut options = SimulationOptions::default();
    options.grid.max_voxels = 65536;
    options.motion.buoyancy = 0.;
    options.motion.smoke_weight = 0.;
    options.motion.vorticity = 0.;
    let mut scene = FireSimulation::new(grid, options).unwrap();
    let mut emitter = EmitterOptions::preset(EmitterKind::Smoke);
    emitter.radius = 0.15;
    emitter.velocity = None;
    emitter.emission.heat = 0.;
    scene
        .add_emitter(emitter, RigidTransform::translation([0.35; 3]).unwrap())
        .unwrap();
    let mut solver = SparseFluid::new(&device, &queue, grid, 128, 64).unwrap();
    let mut history = CollisionHistory::default();
    let read = |size, encode: &dyn Fn(&mut wgpu::CommandEncoder, &wgpu::Buffer)| {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("fire collision probe"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        encode(&mut encoder, &buffer);
        queue.submit([encoder.finish()]);
        let (send, receive) = std::sync::mpsc::channel();
        buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |r| send.send(r).unwrap());
        device
            .poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(std::time::Duration::from_secs(90)),
            })
            .unwrap();
        receive.recv().unwrap().unwrap();
        buffer.slice(..).get_mapped_range().unwrap().to_vec()
    };
    let probe = |name: &str, solver: &SparseFluid| {
        let source = solver.render_source_with_bricks();
        let slot = source
            .tiles
            .iter()
            .position(|p| p[..3] == [0; 3] && p[3] >= 0)
            .unwrap();
        let page = read(4, &|encoder, buffer| {
            encoder.copy_buffer_to_buffer(source.brick_pages, (slot * 64 * 4) as u64, buffer, 0, 4)
        });
        let page = u32::from_le_bytes(page.try_into().unwrap());
        assert!(page < 1 << 24, "emitter brick must be resident");
        let raw = read(1024, &|encoder, buffer| {
            for (i, (texture, x)) in [
                (source.field, 3),
                (solver.velocity(), 3),
                (solver.velocity(), 4),
                (source.field, 4),
            ]
            .into_iter()
            .enumerate()
            {
                let mut copy = texture.as_image_copy();
                copy.origin = wgpu::Origin3d {
                    x: (page & 255) * 9 + x,
                    y: ((page >> 8) & 255) * 9 + 3,
                    z: (page >> 16) * 9 + 3,
                };
                encoder.copy_texture_to_buffer(
                    copy,
                    wgpu::TexelCopyBufferInfo {
                        buffer,
                        layout: wgpu::TexelCopyBufferLayout {
                            offset: (i * 256) as u64,
                            ..Default::default()
                        },
                    },
                    wgpu::Extent3d {
                        width: 1,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                );
            }
        });
        let values = [0, 256, 512, 768].map(|i| u16::from_le_bytes([raw[i], raw[i + 1]]));
        assert!(values.iter().all(|v| v & 0x7c00 != 0x7c00));
        eprintln!("{name} half bits [density, boundary X, fluid X, behind] {values:04x?}");
        values
    };
    let mut sample = |name: &str, bodies: &SceneBodies, scene: &mut FireSimulation| {
        let input = history.step(bodies, ANCHOR, grid, 1);
        assert!(
            scene
                .update_with_boundaries(FIXED_DT, &mut solver, &input)
                .unwrap()
        );
        probe(name, &solver)
    };
    let empty = SceneBodies::default();
    let mut bodies = SceneBodies {
        bodies: vec![wall()],
        skipped: 0,
    };
    assert!(sample("open", &empty, &mut scene)[0] > 0);
    let blocked = sample("wall", &bodies, &mut scene);
    assert_eq!(blocked[0], 0);
    assert_eq!(blocked[1] & 0x7fff, 0);
    bodies.bodies[0].world = pose([0.3 + FIXED_DT, 0.35, 0.35], 0.);
    let moving = sample("moving", &bodies, &mut scene);
    assert_eq!(moving[1], 0x3c00, "wall should prescribe +1 m/s");
    assert_ne!(
        moving[2] & 0x7fff,
        0,
        "pressure must transfer momentum to the next fluid cell"
    );
    assert_eq!(sample("stopped", &bodies, &mut scene)[1] & 0x7fff, 0);
    bodies.bodies[0].world = pose([0.3, 1.35, 0.35], 0.);
    assert!(sample("door open", &bodies, &mut scene)[0] > 0);
    bodies.bodies[0] = wall();
    assert_eq!(sample("door closed", &bodies, &mut scene)[0], 0);
    assert!(sample("deleted", &empty, &mut scene)[0] > 0);
    let authored = scene
        .add_collider(
            Collider::analytic(
                AnalyticCollider::Sphere { radius: 0.2 },
                RigidTransform::translation([0.35; 3]).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    assert_eq!(sample("authored", &empty, &mut scene)[0], 0);
    assert!(scene.remove(authored));
    assert!(sample("authored removed", &empty, &mut scene)[0] > 0);

    // Probe 0.2 m above the ellipsoid centre. Only its long axis reaches
    // this cell. Rotating in place must invalidate the previous solid mask.
    let center = [0.35, 0.15, 0.35];
    let ellipsoid = scene
        .add_collider(
            Collider::analytic(
                AnalyticCollider::Ellipsoid {
                    radii: [0.26, 0.07, 0.1],
                },
                RigidTransform::translation(center).unwrap(),
            )
            .unwrap(),
        )
        .unwrap();
    assert!(sample("ellipsoid horizontal", &empty, &mut scene)[0] > 0);
    scene
        .collider_mut(ellipsoid)
        .unwrap()
        .set_transform(RigidTransform::euler_xyz(center, [0., 0., 90.]).unwrap());
    assert_eq!(sample("ellipsoid vertical", &empty, &mut scene)[0], 0);
    // Still within the oriented box, but (0.2/0.26)^2 + (0.06/0.07)^2 > 1.
    scene
        .collider_mut(ellipsoid)
        .unwrap()
        .set_transform(RigidTransform::euler_xyz([0.29, 0.15, 0.35], [0., 0., 90.]).unwrap());
    assert!(sample("outside curved surface", &empty, &mut scene)[0] > 0);
    assert!(scene.remove(ellipsoid));
    assert!(sample("ellipsoid removed", &empty, &mut scene)[0] > 0);

    // An independent jet aims at the wall from the negative-X side. Probe cell 4
    // outside the positive-X side so suppression inside a wall alone cannot pass.
    emitter.radius = 0.12;
    emitter.velocity = Some(VelocityOptions {
        direction: [1., 0., 0.],
        speed: 4.,
    });
    let mut plume = |name: &str, walls: &SceneBodies| {
        solver.reset().unwrap();
        let mut scene = FireSimulation::new(grid, options).unwrap();
        scene
            .add_emitter(
                emitter,
                RigidTransform::translation([0.15, 0.35, 0.35]).unwrap(),
            )
            .unwrap();
        let mut history = CollisionHistory::default();
        for _ in 0..18 {
            let input = history.step(walls, ANCHOR, grid, 1);
            assert!(
                scene
                    .update_with_boundaries(FIXED_DT, &mut solver, &input)
                    .unwrap()
            );
        }
        probe(name, &solver)[3]
    };
    let free = plume("jet free", &empty);
    let blocked = plume("jet blocked", &bodies);
    assert!(free > 0 && blocked < free);
    assert_eq!(plume("jet replay", &empty), free);
}
