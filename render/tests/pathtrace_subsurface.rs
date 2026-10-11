#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::{DecodedPrimitive, PbrExtensions};
use render::pathtrace::{self, input::*, prepare};
fn input(rough: f32, color: [f64; 3]) -> TraceScene {
    let g = DecodedPrimitive {
        positions: vec![
            [-1., -1., -1.],
            [1., -1., -1.],
            [1., 1., -1.],
            [-1., 1., -1.],
            [-1., -1., 1.],
            [1., -1., 1.],
            [1., 1., 1.],
            [-1., 1., 1.],
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1, 5, 0, 5,
            4, 3, 7, 6, 3, 6, 2,
        ],
        normals: None,
        tangents: None,
        colors: None,
        texcoords: vec![],
        joints: None,
        weights: None,
    };
    TraceScene {
        name: "closed world-unit glass cube".into(),
        meshes: vec![TraceMesh {
            name: "cube".into(),
            geometry: g,
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        environment: TraceEnvironment {
            pixels: vec![[1.; 3]],
            ..Default::default()
        },
        materials: vec![TraceMaterial {
            base_color: [color[0] as f32, color[1] as f32, color[2] as f32, 1.],
            metallic: 0.,
            roughness: rough,
            double_sided: true,
            extensions: PbrExtensions {
                ior: 1.,
                subsurface: cell_3d::asset::PbrSubsurface {
                    weight: 1.,
                    radius: [1.; 3],
                    scale: 1.,
                    anisotropy: 0.,
                },
                ..Default::default()
            },
            ..Default::default()
        }],
        ..Default::default()
    }
}
#[test]
fn subsurface_formal_preparation_reuses_closed_shell_qualification() {
    let source = input(0., [0.7, 0.5, 0.2]);
    let frozen = format!("{source:?}");
    let prepared = prepare::prepare(&source).unwrap();
    assert!(prepared.input_profile().contains("subsurface-homogeneous"));
    assert!(pathtrace::tracer::TraceTransportSpecialization::for_prepared(&prepared).is_solid());
    assert_eq!(frozen, format!("{source:?}"));
    assert!(
        prepare::estimate_preparation(&source)
            .unwrap()
            .scratch_bytes
            >= 64 * 1024 * 1024
    );
    let mut open = source.clone();
    open.meshes[0].geometry.indices.truncate(33);
    assert!(prepare::prepare(&open).is_err());
    let mut inverted = source.clone();
    for face in inverted.meshes[0].geometry.indices.chunks_mut(3) {
        face.swap(1, 2);
    }
    assert!(prepare::prepare(&inverted).is_err());
    let mut extreme = source.clone();
    extreme.materials[0].extensions.subsurface.scale = 1e-6;
    assert!(prepare::prepare(&extreme).is_err());
    let mut nonwhite = source.clone();
    nonwhite.meshes[0].geometry.colors = Some(vec![[0.5; 4]; 8]);
    assert!(prepare::prepare(&nonwhite).is_err());
}
#[test]
fn subsurface_refuses_unsupported_combinations_and_keeps_dormant_fields() {
    let source = input(0.25, [0.5; 3]);
    for mutation in 0..5 {
        let mut bad = source.clone();
        let m = &mut bad.materials[0];
        match mutation {
            0 => m.metallic = 0.1,
            1 => m.alpha_blend = true,
            2 => m.double_sided = false,
            3 => m.extensions.clearcoat.weight = 0.5,
            _ => m.extensions.transmission.factor = 1.,
        };
        assert!(prepare::prepare(&bad).is_err(), "{mutation}");
    }
    let mut dormant = source.clone();
    dormant.materials[0].extensions.subsurface.weight = 0.;
    dormant.materials[0].extensions.subsurface.radius = [1e100; 3];
    assert!(
        !prepare::prepare(&dormant)
            .unwrap()
            .input_profile()
            .contains("subsurface")
    );
}
#[test]
fn subsurface_both_trace_abis_and_raster_sources_validate() {
    let mut sources = pathtrace::shader_sources_for_abi(pathtrace::TraceAbi::Compact4)
        .into_iter()
        .map(|(_, s)| s.to_owned())
        .collect::<Vec<_>>();
    sources.extend(
        pathtrace::shader_sources_for_abi(pathtrace::TraceAbi::Extended8)
            .into_iter()
            .map(|(_, s)| s.to_owned()),
    );
    sources.push(render::three_d::static_preview_shader_source(false));
    sources.push(render::three_d::static_preview_shader_source(true));
    for s in sources {
        let m = wgpu::naga::front::wgsl::parse_str(&s)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&s)));
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&m)
        .unwrap();
    }
}
