//! Borrowed synchronous observations. No clocks, retained owners or GPU state.

/// CPU scopes in the existing preparation algorithm. `Preparation` contains all
/// scopes; `GeometryPacking` contains the actual BLAS and TLAS builder calls.
/// Durations of nested scopes must not be summed as independent elapsed time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreparationPhase {
    /// Validation, estimates, allocation and every subsequent preparation step.
    Preparation,
    /// Material records and derived texture mip packing.
    MaterialsTextures,
    /// Geometry validation/packing, origin, instances, medium qualification and
    /// coplanar plane tags, including the nested BLAS/TLAS builder scopes.
    GeometryPacking,
    /// One actual BLAS builder call for the original source mesh ordinal.
    Blas { mesh_ordinal: usize },
    /// The actual TLAS builder call for the source instances.
    Tlas,
    /// Analytic/emissive light records, environment packing and proposal weights.
    LightProposal,
    /// Dynamic anisotropy and fixed BSDF energy table packing.
    EnergyTables,
    /// Node compaction, contiguous records, final layout/source validation.
    WirePacking,
}

/// `End` means that scope returned successfully. Errors and cancellation leave
/// begun scopes incomplete; no synthetic success event is emitted on unwind.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreparationEvent {
    Begin(PreparationPhase),
    End(PreparationPhase),
}

#[inline]
pub(super) fn emit(observer: Option<&dyn Fn(PreparationEvent)>, event: PreparationEvent) {
    if let Some(observer) = observer {
        observer(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pathtrace::{TraceAbi, input::*, prepare::*};
    use cell_3d::asset::DecodedPrimitive;
    use std::cell::{Cell, RefCell};

    fn fixture() -> TraceScene {
        let mesh = TraceMesh {
            name: "observation fixture".into(),
            geometry: DecodedPrimitive {
                positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
            },
        };
        TraceScene {
            meshes: vec![mesh.clone(), mesh],
            instances: (0..2)
                .map(|mesh| TraceInstance {
                    mesh,
                    material: 0,
                    world: IDENTITY,
                })
                .collect(),
            materials: vec![TraceMaterial::default()],
            ..Default::default()
        }
    }

    #[test]
    fn observations_preserve_exact_payload_and_source_bvh_order() {
        let scene = fixture();
        let events = RefCell::new(Vec::new());
        let observe = |event| events.borrow_mut().push(event);
        let observed = prepare_with_cancel_and_observer(&scene, &|| false, Some(&observe)).unwrap();
        let plain = prepare_with_cancel_and_observer(&scene, &|| false, None).unwrap();
        let existing = prepare_with_cancel(&scene, &|| false).unwrap();
        let qualified_none = prepare_with_qualification(&scene, &|| false, None).unwrap();
        for candidate in [&plain, &existing, &qualified_none] {
            assert_eq!(
                candidate.render_input_digest(),
                observed.render_input_digest()
            );
            assert_eq!(
                candidate.retained_cpu_bytes(),
                observed.retained_cpu_bytes()
            );
            let actual = candidate.bvh_statistics();
            let expected = observed.bvh_statistics();
            assert_eq!(
                (
                    actual.nodes,
                    actual.leaves,
                    actual.maximum_depth,
                    actual.sah_splits,
                    actual.median_fallbacks,
                    actual.median_fallback_items,
                    actual.median_sorted_items
                ),
                (
                    expected.nodes,
                    expected.leaves,
                    expected.maximum_depth,
                    expected.sah_splits,
                    expected.median_fallbacks,
                    expected.median_fallback_items,
                    expected.median_sorted_items
                ),
            );
            for (abi, buffers) in [(TraceAbi::Compact4, 3), (TraceAbi::Extended8, 7)] {
                for index in 0..buffers {
                    assert_eq!(
                        candidate.gpu_scene_bytes(abi, index),
                        observed.gpu_scene_bytes(abi, index)
                    );
                }
            }
        }
        use PreparationEvent::{Begin, End};
        use PreparationPhase::*;
        assert_eq!(
            *events.borrow(),
            [
                Begin(Preparation),
                Begin(MaterialsTextures),
                End(MaterialsTextures),
                Begin(GeometryPacking),
                Begin(Blas { mesh_ordinal: 0 }),
                End(Blas { mesh_ordinal: 0 }),
                Begin(Blas { mesh_ordinal: 1 }),
                End(Blas { mesh_ordinal: 1 }),
                Begin(Tlas),
                End(Tlas),
                End(GeometryPacking),
                Begin(LightProposal),
                End(LightProposal),
                Begin(EnergyTables),
                End(EnergyTables),
                Begin(WirePacking),
                End(WirePacking),
                End(Preparation),
            ]
        );
    }

    #[test]
    fn builder_cancellation_does_not_emit_successful_end_events() {
        let scene = fixture();
        let cancelled = Cell::new(false);
        let events = RefCell::new(Vec::new());
        // Deterministic interruption at the observed builder boundary exercises
        // failure reporting; no timer or allocation affects cancellation itself.
        let observe = |event| {
            events.borrow_mut().push(event);
            if event == PreparationEvent::Begin(PreparationPhase::Blas { mesh_ordinal: 0 }) {
                cancelled.set(true);
            }
        };
        assert!(
            prepare_with_cancel_and_observer(&scene, &|| cancelled.get(), Some(&observe)).is_err()
        );
        let events = events.borrow();
        assert_eq!(
            events.last(),
            Some(&PreparationEvent::Begin(PreparationPhase::Blas {
                mesh_ordinal: 0
            }))
        );
        assert!(!events.contains(&PreparationEvent::End(PreparationPhase::Preparation)));
        assert!(!events.contains(&PreparationEvent::Begin(PreparationPhase::Tlas)));
    }

    #[test]
    fn failed_geometry_scope_is_incomplete_and_early_cancel_never_enters_builder() {
        let mut scene = fixture();
        scene.instances[0].world = [[0.; 4]; 4];
        let events = RefCell::new(Vec::new());
        let observe = |event| events.borrow_mut().push(event);
        assert!(prepare_with_cancel_and_observer(&scene, &|| false, Some(&observe)).is_err());
        assert!(
            events
                .borrow()
                .contains(&PreparationEvent::Begin(PreparationPhase::GeometryPacking))
        );
        assert!(
            !events
                .borrow()
                .contains(&PreparationEvent::End(PreparationPhase::GeometryPacking))
        );
        assert!(
            !events
                .borrow()
                .contains(&PreparationEvent::End(PreparationPhase::Preparation))
        );
        events.borrow_mut().clear();
        assert!(prepare_with_cancel_and_observer(&fixture(), &|| true, Some(&observe)).is_err());
        assert_eq!(
            *events.borrow(),
            [PreparationEvent::Begin(PreparationPhase::Preparation)]
        );
        assert!(prepare_with_cancel_and_observer(&fixture(), &|| true, None).is_err());
    }
}
