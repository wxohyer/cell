use super::*;
use cell_3d::asset::{DecodedPrimitive, PbrTransmissionProfile};

fn closed_scene() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "material composition cube".into(),
            geometry: DecodedPrimitive {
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
                    0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 4, 7, 0, 7, 3, 1, 2, 6, 1, 6, 5, 0, 1,
                    5, 0, 5, 4, 3, 7, 6, 3, 6, 2,
                ],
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
            double_sided: true,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn sheen() -> TraceMaterial {
    let mut material = TraceMaterial::default();
    material.extensions.sheen.weight = 0.5;
    material
}

fn subsurface() -> TraceMaterial {
    let mut material = TraceMaterial {
        double_sided: true,
        ..Default::default()
    };
    material.extensions.subsurface.weight = 0.5;
    material.extensions.subsurface.anisotropy = 0.6;
    material
}

fn add_surface(scene: &mut TraceScene, material: TraceMaterial) {
    let index = scene.materials.len();
    scene.materials.push(material);
    let mut world = IDENTITY;
    world[3][0] = 4.;
    scene.instances.push(TraceInstance {
        mesh: 0,
        material: index,
        world,
    });
}

#[test]
fn sss_directionality_does_not_alias_coat_and_keeps_both_abi_tables_valid() {
    let mut source = closed_scene();
    source.materials[0] = subsurface();
    for g in [-0.6, 0., 0.6] {
        source.materials[0].extensions.subsurface.anisotropy = g;
        let prepared = prepare(&source).unwrap();
        assert!(prepared.has_solid());
        assert!(!prepared.has_clearcoat());
        assert!(!prepared.has_rough_lambert());
        assert!(!prepared.has_rough_pbr());
        assert_eq!(prepared.input_profile(), SUBSURFACE_PREPARED_INPUT_PROFILE);
        assert_eq!(prepared.materials[0].flags[2], 2);
        assert_eq!(prepared.materials[0].coat_factors[0], g as f32);
        assert_eq!(
            prepared.texels.len(),
            memory::estimate_preparation(&source).unwrap().texels
        );
        for abi in [
            super::super::TraceAbi::Compact4,
            super::super::TraceAbi::Extended8,
        ] {
            let start = prepared.bsdf_table_offset(abi);
            assert_eq!(
                start,
                if abi == super::super::TraceAbi::Compact4 {
                    (prepared.texels.len() - BSDF_ENERGY_TEXELS) as u32
                } else {
                    0
                }
            );
        }
    }
}

#[test]
fn closed_medium_and_independent_coat_are_rejected_during_preflight() {
    for sss in [false, true] {
        let mut source = closed_scene();
        if sss {
            source.materials[0] = subsurface();
        } else {
            source.materials[0].base_color = [1.; 4];
            source.materials[0].extensions.transmission.factor = 1.;
            source.materials[0].extensions.transmission.profile = PbrTransmissionProfile::Solid;
        }
        let mut coat = TraceMaterial::default();
        coat.extensions.clearcoat.weight = 0.5;
        add_surface(&mut source, coat);
        let before = format!("{source:?}");
        for error in [
            memory::estimate_preparation(&source).unwrap_err(),
            prepare(&source).unwrap_err(),
        ] {
            assert!(
                error.contains("closed medium") && error.contains("Coat"),
                "{error}"
            );
        }
        assert_eq!(before, format!("{source:?}"));
    }
}

#[test]
fn independent_surface_closures_preserve_transport_and_composite_profile() {
    let mut source = closed_scene();
    source.materials[0] = subsurface();
    add_surface(&mut source, sheen());
    let closed = prepare(&source).unwrap();
    assert_eq!(
        closed.input_profile(),
        COMPOSITE_CLOSED_PREPARED_INPUT_PROFILE
    );
    assert!(closed.has_solid());
    assert!(!closed.has_clearcoat());
    let mut coat = TraceMaterial::default();
    coat.extensions.clearcoat.weight = 0.5;
    source.materials[0] = coat;
    let surface = prepare(&source).unwrap();
    assert_eq!(
        surface.input_profile(),
        COMPOSITE_SURFACE_PREPARED_INPUT_PROFILE
    );
    assert!(surface.has_clearcoat());
    assert!(!surface.has_solid());
    source.materials[0] = TraceMaterial::default();
    assert_eq!(
        prepare(&source).unwrap().input_profile(),
        SHEEN_PREPARED_INPUT_PROFILE
    );
}

#[test]
fn conflicting_new_closures_are_rejected_in_raw_trace_before_energy_generation() {
    for (a, b) in [(0, 1), (0, 2), (1, 2)] {
        let mut source = closed_scene();
        let m = &mut source.materials[0];
        for kind in [a, b] {
            match kind {
                0 => m.extensions.anisotropy.strength = 0.5,
                1 => m.extensions.sheen.weight = 0.5,
                _ => m.extensions.subsurface.weight = 0.5,
            }
        }
        let before = m.extensions;
        assert!(
            memory::estimate_preparation(&source)
                .unwrap_err()
                .contains("cannot share one material")
        );
        assert!(
            prepare(&source)
                .unwrap_err()
                .contains("cannot share one material")
        );
        assert_eq!(source.materials[0].extensions, before);
    }
}
