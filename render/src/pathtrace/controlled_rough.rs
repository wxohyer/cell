//! Private whole-source qualification for the first controlled rough Recipe.
//! This is derived runtime state; Hosts retain author/resource-read authority.
use super::{TraceAbi, input::*, tracer::TraceSettings};
use cell_3d::asset::PbrClearcoat;

// Exact rotations reachable from normalized dyadic author quaternions.
// The four cyclic permutations are 120-degree rotations, not rounded 90-degree
// poses. There is no approximate matrix matching or author transform snapping.
const AXIS_FRAMES: [Matrix4; 6] = [
    IDENTITY,
    [
        [1., 0., 0., 0.],
        [0., -1., 0., 0.],
        [0., 0., -1., 0.],
        [0., 0., 0., 1.],
    ],
    [
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [1., 0., 0., 0.],
        [0., 0., 0., 1.],
    ],
    [
        [0., 0., 1., 0.],
        [1., 0., 0., 0.],
        [0., 1., 0., 0.],
        [0., 0., 0., 1.],
    ],
    [
        [0., -1., 0., 0.],
        [0., 0., 1., 0.],
        [-1., 0., 0., 0.],
        [0., 0., 0., 1.],
    ],
    [
        [0., 0., -1., 0.],
        [1., 0., 0., 0.],
        [0., -1., 0., 0.],
        [0., 0., 0., 1.],
    ],
];
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PreparedR1State {
    pub(super) camera: TraceCamera,
    pub(super) settings: TraceSettings,
    pub(super) size: (u32, u32),
    pub(super) spp: u32,
}
pub(super) struct R1SourceQualification<'a> {
    scene: &'a TraceScene,
    camera: TraceCamera,
    settings: TraceSettings,
    size: (u32, u32),
    spp: u32,
}
impl<'a> R1SourceQualification<'a> {
    pub(super) fn scene(&self) -> &'a TraceScene {
        self.scene
    }
    pub(super) fn prepared_state(&self) -> PreparedR1State {
        PreparedR1State {
            camera: self.camera,
            settings: self.settings,
            size: self.size,
            spp: self.spp,
        }
    }
    pub(super) fn validate_material(&self, value: &TraceMaterial) -> Result<(), String> {
        if !self
            .scene
            .materials
            .iter()
            .any(|material| std::ptr::eq(value, material))
        {
            return Err("Controlled rough material belongs to another source".into());
        }
        value.extensions.validate().map_err(|e| e.to_string())
    }
    pub(super) fn validate_extensions(
        &self,
        value: &cell_3d::asset::PbrExtensions,
    ) -> Result<(), String> {
        if !self
            .scene
            .materials
            .iter()
            .any(|material| std::ptr::eq(value, &material.extensions))
        {
            return Err("Controlled rough factors belong to another source".into());
        }
        value.validate().map_err(|e| e.to_string())
    }
    pub(super) fn matches_scene(&self, value: &TraceScene) -> bool {
        std::ptr::eq(value, self.scene)
    }

    pub(super) fn check(
        scene: &'a TraceScene,
        camera: TraceCamera,
        settings: TraceSettings,
        size: (u32, u32),
        spp: u32,
        _abi: TraceAbi,
    ) -> Result<Self, String> {
        let unsupported = || {
            "Unsupported controlled normal-view r1 source or recipe; author value retained"
                .to_owned()
        };
        // The multisample qualification is a finite extension of the original
        // single-sample domain. It does not grant arbitrary sample counts or
        // reuse the index-zero reference for later CounterHash addresses.
        let qualified_sampling = spp == 1
            || (matches!(spp, 2 | 16 | 64) && settings.seed <= 1 && settings.max_bounces == 2);
        if size != (64, 64)
            || !qualified_sampling
            || scene.meshes.len() != 1
            || scene.instances.len() != 1
            || !(1..=2).contains(&scene.materials.len())
            || !scene.textures.is_empty()
            || !scene.lights.is_empty()
        {
            return Err(unsupported());
        }
        let instance = &scene.instances[0];
        if instance.mesh != 0 || instance.material >= scene.materials.len() {
            return Err(unsupported());
        }
        let frame = AXIS_FRAMES
            .iter()
            .position(|world| *world == instance.world)
            .ok_or_else(unsupported)?;
        if frame != 0 && !(spp == 1 && settings.seed == 0 && settings.max_bounces == 2) {
            return Err(unsupported());
        }
        let g = &scene.meshes[0].geometry;
        if g.positions != [[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]]
            || g.indices != [0, 1, 2, 0, 2, 3]
            || g.normals.as_ref().is_some_and(|values| {
                values.len() != 4 || values.iter().any(|n| *n != [0., 0., 1.])
            })
            || g.tangents.is_some()
            || g.colors.is_some()
            || !g.texcoords.is_empty()
            || g.joints.is_some()
            || g.weights.is_some()
        {
            return Err(unsupported());
        }
        if scene.materials.len() == 2 {
            if instance.material != 1 {
                return Err(unsupported());
            }
            let unused = &scene.materials[0];
            if unused.base_color != [1.; 4]
                || unused.metallic != 0.
                || unused.roughness != 0.8
                || unused.emissive != [0.; 3]
                || unused.normal_scale != 1.
                || unused.double_sided
                || unused.alpha_cutoff.is_some()
                || unused.alpha_blend
                || unused.maps.iter().any(Option::is_some)
                || unused.specular_maps.iter().any(Option::is_some)
                || unused.extensions != cell_3d::asset::PbrExtensions::NEUTRAL
            {
                return Err(unsupported());
            }
        }
        let material = &scene.materials[instance.material];
        let coat = material.extensions.clearcoat;
        if coat
            != (PbrClearcoat {
                weight: 1.,
                roughness: 1.,
                ior: 1.5,
                tint: [0.; 3],
            })
            || material.base_color != [1.; 4]
            || material.metallic != 0.
            || material.roughness != 0.5
            || material.normal_scale != 1.
            || material.double_sided
            || material.alpha_cutoff.is_some()
            || material.alpha_blend
            || material.emissive != [0.; 3]
            || material.maps.iter().any(Option::is_some)
            || material.specular_maps.iter().any(Option::is_some)
        {
            return Err(unsupported());
        }
        let mut extension = material.extensions;
        extension.clearcoat = Default::default();
        if extension != cell_3d::asset::PbrExtensions::NEUTRAL {
            return Err(unsupported());
        }
        let environment = &scene.environment;
        if environment.width != 1
            || environment.height != 1
            || environment.pixels != [[1.; 3]]
            || environment.intensity != 1.
            || environment.rotation != 0.
        {
            return Err(unsupported());
        }
        if camera.fov_y != 45.
            || camera.position != std::array::from_fn(|i| (2. * instance.world[2][i]) as f32)
            || camera.target != [0.; 3]
            || camera.up != std::array::from_fn(|i| instance.world[1][i] as f32)
            || camera.near != 0.01
            || camera.far.is_some()
            || camera.projection != (TraceProjection::Orthographic { half_height: 0.5 })
            || camera.aspect_ratio.is_some()
        {
            return Err(unsupported());
        }
        if settings.mask_filter != Default::default()
            || settings.normal_filter != Default::default()
            || settings.seed > 7
            || !(settings.max_bounces == 1 || settings.max_bounces == 2)
            || settings.diffuse_bounces != 0
            || settings.glossy_bounces != 2
            || settings.roulette_start != 3
            || settings.debug_mode != 0
            || settings.background_mode != 0
            || settings.environment_rotation != 0.
            || settings.environment_intensity != 1.
            || settings.shadow_catcher.is_some()
            || settings.grounded_background.is_some()
            || settings.sampling != cell_3d::render_recipe::RecipeSampling::CounterHash
        {
            return Err(unsupported());
        }
        Ok(Self {
            scene,
            camera,
            settings,
            size,
            spp,
        })
    }
}

#[cfg(test)]
pub(in crate::pathtrace) mod tests {
    use super::*;
    pub(in crate::pathtrace) fn scene() -> TraceScene {
        TraceScene {
            meshes: vec![TraceMesh {
                name: "plane".into(),
                geometry: cell_3d::asset::DecodedPrimitive {
                    positions: vec![[-1., -1., 0.], [1., -1., 0.], [1., 1., 0.], [-1., 1., 0.]],
                    indices: vec![0, 1, 2, 0, 2, 3],
                    normals: None,
                    tangents: None,
                    colors: None,
                    texcoords: vec![],
                    joints: None,
                    weights: None,
                },
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.5,
                extensions: cell_3d::asset::PbrExtensions {
                    clearcoat: PbrClearcoat {
                        weight: 1.,
                        roughness: 1.,
                        ior: 1.5,
                        tint: [0.; 3],
                    },
                    ..Default::default()
                },
                ..Default::default()
            }],
            environment: TraceEnvironment {
                width: 1,
                height: 1,
                pixels: vec![[1.; 3]],
                intensity: 1.,
                rotation: 0.,
            },
            ..Default::default()
        }
    }
    pub(in crate::pathtrace) fn camera() -> TraceCamera {
        TraceCamera {
            position: [0., 0., 2.],
            target: [0.; 3],
            projection: TraceProjection::Orthographic { half_height: 0.5 },
            near: 0.01,
            ..Default::default()
        }
    }
    pub(in crate::pathtrace) fn axis_scene(frame: usize) -> TraceScene {
        let mut source = scene();
        source.instances[0].world = AXIS_FRAMES[frame];
        source
    }
    pub(in crate::pathtrace) fn axis_camera(frame: usize) -> TraceCamera {
        let mut camera = camera();
        camera.position = std::array::from_fn(|i| (2. * AXIS_FRAMES[frame][2][i]) as f32);
        camera.up = std::array::from_fn(|i| AXIS_FRAMES[frame][1][i] as f32);
        camera
    }
    pub(in crate::pathtrace) fn settings() -> TraceSettings {
        TraceSettings {
            seed: 0,
            max_bounces: 2,
            diffuse_bounces: 0,
            glossy_bounces: 2,
            roulette_start: 3,
            ..Default::default()
        }
    }
    #[test]
    fn borrowed_whole_source_qualifier_prepares_real_rough_and_rejects_foreign_source() {
        let source = scene();
        let ordinary = super::super::prepare::prepare(&source).unwrap();
        assert!(ordinary.controlled_r1.is_none());
        assert_eq!(
            ordinary.input_profile(),
            super::super::prepare::ROUGH_PBR_PREPARED_INPUT_PROFILE
        );
        let owner = R1SourceQualification::check(
            &source,
            camera(),
            settings(),
            (64, 64),
            1,
            TraceAbi::Compact4,
        )
        .unwrap();
        let prepared =
            super::super::prepare::prepare_with_qualification(&source, &|| false, Some(&owner))
                .unwrap();
        assert!(prepared.controlled_r1.is_some());
        assert!(prepared.has_clearcoat());
        let foreign = source.clone();
        assert!(
            super::super::prepare::prepare_with_qualification(&foreign, &|| false, Some(&owner))
                .is_err()
        );
        assert!(owner.validate_material(&foreign.materials[0]).is_err());
        assert!(
            owner
                .validate_extensions(&foreign.materials[0].extensions)
                .is_err()
        );
        let estimate = super::super::prepare::estimate_controlled(&owner).unwrap();
        assert!(prepared.retained_cpu_bytes().unwrap() <= estimate.retained_bytes);
    }
    #[test]
    fn model_bridge_default_material_and_explicit_normals_preserve_real_source() {
        let mut source = scene();
        source.meshes[0].geometry.normals = Some(vec![[0., 0., 1.]; 4]);
        source.materials.insert(
            0,
            TraceMaterial {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.8,
                ..Default::default()
            },
        );
        source.instances[0].material = 1;
        let owner = R1SourceQualification::check(
            &source,
            camera(),
            settings(),
            (64, 64),
            1,
            TraceAbi::Extended8,
        )
        .unwrap();
        let prepared =
            super::super::prepare::prepare_with_qualification(&source, &|| false, Some(&owner))
                .unwrap();
        assert!(prepared.controlled_r1.is_some());
        let mut wrong = source.clone();
        wrong.materials[0].emissive = [1.; 3];
        assert!(
            R1SourceQualification::check(
                &wrong,
                camera(),
                settings(),
                (64, 64),
                1,
                TraceAbi::Compact4
            )
            .is_err()
        );
        let mut wrong = source.clone();
        wrong.meshes[0].geometry.normals.as_mut().unwrap()[0] = [0., 0., -1.];
        assert!(
            R1SourceQualification::check(
                &wrong,
                camera(),
                settings(),
                (64, 64),
                1,
                TraceAbi::Compact4
            )
            .is_err()
        );
    }
    #[test]
    fn altered_source_and_config_are_rejected_before_preparation() {
        let source = scene();
        for mode in 0..12 {
            let mut candidate = source.clone();
            let mut cam = camera();
            let mut cfg = settings();
            match mode {
                0 => candidate.instances.push(candidate.instances[0].clone()),
                1 => candidate.meshes[0].geometry.positions[0][2] = 0.1,
                2 => candidate.materials[0].extensions.clearcoat.weight = 0.5,
                3 => candidate.materials[0].extensions.clearcoat.tint = [1.; 3],
                4 => candidate.materials[0].emissive = [1.; 3],
                5 => candidate.materials[0].alpha_blend = true,
                6 => cam.projection = TraceProjection::Perspective,
                7 => cam.target[0] = 0.1,
                8 => cam.fov_y = f32::NAN,
                9 => cfg.max_bounces = 3,
                10 => cfg.roulette_start = 1,
                11 => candidate.environment.pixels[0] = [0.5; 3],
                _ => unreachable!(),
            }
            assert!(
                R1SourceQualification::check(&candidate, cam, cfg, (64, 64), 1, TraceAbi::Compact4)
                    .is_err(),
                "mode{mode}"
            );
        }
    }
    #[test]
    fn multispp_qualification_is_the_exact_frozen_sampling_union() {
        let source = scene();
        for seed in 0..=8 {
            for depth in [1, 2, 3] {
                for spp in [0, 1, 2, 3, 16, 32, 63, 64, 65] {
                    let mut cfg = settings();
                    cfg.seed = seed;
                    cfg.max_bounces = depth;
                    let expected = (spp == 1 && seed <= 7 && matches!(depth, 1 | 2))
                        || (matches!(spp, 2 | 16 | 64) && seed <= 1 && depth == 2);
                    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
                        assert_eq!(
                            R1SourceQualification::check(
                                &source,
                                camera(),
                                cfg,
                                (64, 64),
                                spp,
                                abi
                            )
                            .is_ok(),
                            expected,
                            "seed{seed} depth{depth} spp{spp} {abi:?}"
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn world_axis_profiles_preserve_exact_author_trs_camera_and_packed_normal() {
        let rotations = [
            [0., 0., 0., 1.],
            [1., 0., 0., 0.],
            [0.5, 0.5, 0.5, 0.5],
            [-0.5, -0.5, -0.5, 0.5],
            [0.5, -0.5, -0.5, 0.5],
            [0.5, 0.5, -0.5, 0.5],
        ];
        let normals = [
            [0., 0., 1.],
            [0., 0., -1.],
            [1., 0., 0.],
            [0., 1., 0.],
            [-1., 0., 0.],
            [0., -1., 0.],
        ];
        for i in 0..6 {
            let transform = cell_3d::asset::Transform {
                rotation: rotations[i],
                ..Default::default()
            };
            transform.validate().unwrap();
            let matrix = math::core::Affine3d::from_scale_rotation_translation(
                transform.scale,
                transform.rotation,
                transform.translation,
            )
            .columns();
            for col in 0..4 {
                for row in 0..3 {
                    assert_eq!(matrix[col][row], AXIS_FRAMES[i][col][row]);
                }
            }
            assert_eq!(&AXIS_FRAMES[i][2][..3], &normals[i]);
            let source = axis_scene(i);
            let camera = axis_camera(i);
            let frame = super::super::camera::frame(camera, 64, 64).unwrap();
            assert_eq!(frame.forward, normals[i].map(|x| -x as f32));
            assert_eq!(
                frame.right,
                std::array::from_fn(|j| 0.5 * AXIS_FRAMES[i][0][j] as f32)
            );
            assert_eq!(
                frame.up,
                std::array::from_fn(|j| 0.5 * AXIS_FRAMES[i][1][j] as f32)
            );
            let owner = R1SourceQualification::check(
                &source,
                camera,
                settings(),
                (64, 64),
                1,
                TraceAbi::Compact4,
            )
            .unwrap();
            let prepared =
                super::super::prepare::prepare_with_qualification(&source, &|| false, Some(&owner))
                    .unwrap();
            let gpu = &prepared.instances[0];
            assert_eq!(gpu.meta[2], 0);
            for row in 0..3 {
                for col in 0..3 {
                    assert_eq!(gpu.normal[row][col], AXIS_FRAMES[i][col][row] as f32);
                }
            }
            if i != 0 {
                for (spp, seed, depth) in [(2, 0, 2), (1, 1, 2), (1, 0, 1)] {
                    let mut cfg = settings();
                    cfg.seed = seed;
                    cfg.max_bounces = depth;
                    assert!(
                        R1SourceQualification::check(
                            &source,
                            camera,
                            cfg,
                            (64, 64),
                            spp,
                            TraceAbi::Compact4
                        )
                        .is_err()
                    );
                }
                assert!(
                    R1SourceQualification::check(
                        &source,
                        super::tests::camera(),
                        settings(),
                        (64, 64),
                        1,
                        TraceAbi::Compact4
                    )
                    .is_err()
                );
            }
            let mut changed = source.clone();
            changed.instances[0].world[3][0] = 1e-20;
            assert!(
                R1SourceQualification::check(
                    &changed,
                    camera,
                    settings(),
                    (64, 64),
                    1,
                    TraceAbi::Compact4
                )
                .is_err()
            );
        }
        // Ordinary 90-degree quaternion author values are not rounded into a profile.
        let q = 0.5f64.sqrt();
        let world =
            math::core::Affine3d::from_scale_rotation_translation([1.; 3], [0., q, 0., q], [0.; 3])
                .columns();
        let mut source = scene();
        for c in 0..4 {
            for r in 0..3 {
                source.instances[0].world[c][r] = world[c][r];
            }
        }
        assert!(
            R1SourceQualification::check(
                &source,
                axis_camera(2),
                settings(),
                (64, 64),
                1,
                TraceAbi::Compact4
            )
            .is_err()
        );
    }
    #[test]
    fn controlled_shader_has_two_naga_validated_sources_and_separate_transport_keys() {
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let source = if abi == TraceAbi::Compact4 {
                super::super::CONTROLLED_R1_COMPACT_SOURCE
            } else {
                super::super::CONTROLLED_R1_EXTENDED_SOURCE
            };
            let module = wgpu::naga::front::wgsl::parse_str(source)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
            wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
        }
    }
}
