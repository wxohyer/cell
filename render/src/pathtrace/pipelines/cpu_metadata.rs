//! Static registered PipelineCache ingredients for a later job preflight. This
//! is not a complete lifetime forecast and does not construct any GPU object.
use super::*;
use crate::core::{
    device_resources::{StaticOneServiceRegistryLayout, static_one_service_registry_layout},
    shared_gpu_pool::ImmutableNestedCpuMetadata,
};

/// These bounds have not been supplied or enforced by this registered subset.
/// There is intentionally no complete/none variant or caller switch to clear them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PipelineMetadataMissingLifetimes {
    ExternalOwnersDropTailsRetirementAndEviction,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct StaticPipelineCpuMetadata {
    pub domain_registry: StaticOneServiceRegistryLayout,
    /// Pool headers are already included in the PipelineCache service value Arc.
    pub trace_registered_heap_upper_bytes: u64,
    pub display_registered_heap_upper_bytes: u64,
    /// Cell-owned factory temporary heap only: fixed descriptor arrays are on
    /// the execution stack, handles are inline and WGSL is borrowed static text.
    /// This excludes execution stacks, opaque wgpu/compiler/driver allocations,
    /// and final resource Arcs already included in the registered subset.
    pub factory_owned_heap_upper_bytes: u64,
    pub missing_lifetimes: PipelineMetadataMissingLifetimes,
}
impl PipelineCache {
    /// Ten compiled trace keys and one display key bound the registered cache,
    /// not historical external Arc/Weak owners. No creation, callback or query.
    /// A later job plan must still supply lifetime bounds and other owners.
    pub(crate) fn static_cpu_metadata() -> Result<StaticPipelineCpuMetadata, ResourceBudgetError> {
        let domain_registry = static_one_service_registry_layout::<Self>()?;
        let nested = ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(0);
        let trace = SharedGpuPool::<TracePipeline>::static_registered_cpu_metadata(
            TRACE_PIPELINE_KEY_COUNT,
            nested,
        )?;
        let display = SharedGpuPool::<DisplayPipeline>::static_registered_cpu_metadata(
            DISPLAY_PIPELINE_KEY_COUNT,
            nested,
        )?;
        let trace_heap = trace
            .registered_upper
            .ok_or(ResourceBudgetError::LimitExceeded(
                "unknown trace pipeline nested metadata",
            ))?
            .owned_heap_upper_bytes;
        let display_heap = display
            .registered_upper
            .ok_or(ResourceBudgetError::LimitExceeded(
                "unknown display pipeline nested metadata",
            ))?
            .owned_heap_upper_bytes;
        // Validate the known heap combination without granting a complete CPU allowance.
        domain_registry
            .service_registry_heap_upper_bytes
            .checked_add(trace_heap)
            .and_then(|n| n.checked_add(display_heap))
            .ok_or(ResourceBudgetError::Overflow)?;
        Ok(StaticPipelineCpuMetadata {
            domain_registry,
            trace_registered_heap_upper_bytes: trace_heap,
            display_registered_heap_upper_bytes: display_heap,
            factory_owned_heap_upper_bytes: 0,
            missing_lifetimes:
                PipelineMetadataMissingLifetimes::ExternalOwnersDropTailsRetirementAndEviction,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::resource_budget::DeviceBudgetLimits;
    use std::mem::size_of;

    #[test]
    fn trace_descriptor_arrays_preserve_every_compact_and_extended_binding_property() {
        for (abi, count, pixel_binding) in [(TraceAbi::Compact4, 5, 4), (TraceAbi::Extended8, 9, 8)]
        {
            let bindings = TraceLayoutBindings::new(abi);
            assert_eq!(bindings.entries.len(), 9);
            assert_eq!(bindings.as_slice().len(), count);
            for (index, entry) in bindings.as_slice().iter().enumerate() {
                assert_eq!(entry.binding, index as u32);
                assert_eq!(entry.visibility, wgpu::ShaderStages::COMPUTE);
                assert_eq!(entry.count, None);
                match entry.ty {
                    wgpu::BindingType::Buffer {
                        ty,
                        has_dynamic_offset,
                        min_binding_size,
                    } => {
                        assert!(!has_dynamic_offset);
                        assert_eq!(min_binding_size, None);
                        if index == 0 {
                            assert_eq!(ty, wgpu::BufferBindingType::Uniform);
                        } else {
                            assert_eq!(
                                ty,
                                wgpu::BufferBindingType::Storage {
                                    read_only: index != pixel_binding,
                                }
                            );
                        }
                    }
                    _ => panic!("pipeline binding changed resource kind"),
                }
            }
        }
    }

    #[test]
    fn static_pipeline_composes_actual_typed_owners_without_double_inline_or_hidden_bounds() {
        let plan = PipelineCache::static_cpu_metadata().unwrap();
        let core = static_one_service_registry_layout::<PipelineCache>().unwrap();
        assert_eq!(plan.domain_registry, core);
        assert_eq!(
            core.service_value_inline_bytes,
            size_of::<PipelineCache>() as u64
        );
        let known = ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(0);
        let trace = SharedGpuPool::<TracePipeline>::static_registered_cpu_metadata(
            TRACE_PIPELINE_KEY_COUNT,
            known,
        )
        .unwrap();
        let display =
            SharedGpuPool::<DisplayPipeline>::static_registered_cpu_metadata(1, known).unwrap();
        assert_eq!(
            plan.trace_registered_heap_upper_bytes,
            trace.registered_upper.unwrap().owned_heap_upper_bytes
        );
        assert_eq!(
            plan.display_registered_heap_upper_bytes,
            display.registered_upper.unwrap().owned_heap_upper_bytes
        );
        assert!(trace.direct.inline_bytes > 0 && display.direct.inline_bytes > 0);
        assert!(
            core.service_value_inline_bytes
                >= trace.direct.inline_bytes + display.direct.inline_bytes
        );
        assert_eq!(plan.factory_owned_heap_upper_bytes, 0);
        assert_eq!(
            plan.missing_lifetimes,
            PipelineMetadataMissingLifetimes::ExternalOwnersDropTailsRetirementAndEviction
        );
        // Use the production cache owner without a Device or executing a GPU factory.
        let cache = PipelineCache::new(DeviceBudget::new(127, DeviceBudgetLimits::default()));
        assert_eq!(cache.trace_keys.len(), TRACE_PIPELINE_KEY_COUNT);
        assert_eq!(DISPLAY_PIPELINE_KEY_COUNT, 1);
        assert_eq!(TRACE_PIPELINE_KEY_COUNT, 10);
        for left in 0..TRACE_PIPELINE_KEY_COUNT {
            for right in left + 1..TRACE_PIPELINE_KEY_COUNT {
                assert_ne!(cache.trace_keys[left], cache.trace_keys[right]);
            }
        }
        assert_eq!(cache.trace_keys[0].digest, cache.trace_keys[1].digest);
        assert_eq!(cache.trace_keys[3].digest, cache.trace_keys[4].digest);
        assert_ne!(cache.trace_keys[0].digest, cache.trace_keys[3].digest);
        assert!(!cache.trace_keys.contains(&cache.display_key));
        assert_eq!(cache.stats().trace.resources, 0);
        assert_eq!(cache.stats().display.resources, 0);
        assert_eq!(info().bytes, 0);
    }
    fn prepared_source(mode: u8) -> super::super::super::prepare::PreparedScene {
        use super::super::super::input::*;
        let geometry = cell_3d::asset::DecodedPrimitive {
            positions: vec![[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]],
            indices: vec![0, 1, 2],
            normals: None,
            tangents: None,
            colors: None,
            texcoords: vec![],
            joints: None,
            weights: None,
        };
        let scene = TraceScene {
            meshes: vec![TraceMesh {
                name: "derived transport".into(),
                geometry,
            }],
            instances: vec![TraceInstance {
                mesh: 0,
                material: 0,
                world: IDENTITY,
            }],
            materials: vec![TraceMaterial {
                roughness: 0.,
                double_sided: true,
                extensions: cell_3d::asset::PbrExtensions {
                    clearcoat: cell_3d::asset::PbrClearcoat {
                        weight: if mode == 2 { 0.5 } else { 0. },
                        roughness: 0.,
                        ..Default::default()
                    },
                    transmission: cell_3d::asset::PbrTransmission {
                        factor: if mode == 1 { 1. } else { 0. },
                        ..Default::default()
                    },
                    ..Default::default()
                },
                ..Default::default()
            }],
            ..Default::default()
        };
        super::super::super::prepare::prepare(&scene).unwrap()
    }
    #[test]
    fn actual_prepared_transport_selects_distinct_keys_and_two_static_constants() {
        let opaque = TraceTransportSpecialization::for_prepared(&prepared_source(0));
        let thin = TraceTransportSpecialization::for_prepared(&prepared_source(1));
        let coat = TraceTransportSpecialization::for_prepared(&prepared_source(2));
        assert!(coat.is_coated() && !coat.is_thin());
        assert_eq!(
            coat.constants(),
            &[("CELL_THIN_TRANSPORT", 0.0), ("CELL_COAT_TRANSPORT", 1.0)]
        );
        assert_eq!(
            [
                coat.key_index(TraceAbi::Compact4),
                coat.key_index(TraceAbi::Extended8)
            ],
            [2, 5]
        );
        assert!(!opaque.is_thin());
        assert!(thin.is_thin());
        assert_eq!(
            opaque.constants(),
            &[("CELL_THIN_TRANSPORT", 0.0), ("CELL_COAT_TRANSPORT", 0.0)]
        );
        assert_eq!(
            thin.constants(),
            &[("CELL_THIN_TRANSPORT", 1.0), ("CELL_COAT_TRANSPORT", 0.0)]
        );
        assert_eq!(
            [
                opaque.key_index(TraceAbi::Compact4),
                thin.key_index(TraceAbi::Compact4),
                opaque.key_index(TraceAbi::Extended8),
                thin.key_index(TraceAbi::Extended8)
            ],
            [0, 1, 3, 4]
        );
        let cache = PipelineCache::new(DeviceBudget::new(127, DeviceBudgetLimits::default()));
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let o = cache.trace_keys[opaque.key_index(abi)];
            let t = cache.trace_keys[thin.key_index(abi)];
            assert_eq!(o.digest, t.digest);
            assert_ne!(o.representation, t.representation);
        }
    }
    #[test]
    fn registered_transport_keys_increase_known_reserve_without_clearing_missing_lifetimes() {
        let nested = ImmutableNestedCpuMetadata::ImmutableOwnedMetadataUpper(0);
        let old =
            SharedGpuPool::<TracePipeline>::static_registered_cpu_metadata(2, nested).unwrap();
        let new = SharedGpuPool::<TracePipeline>::static_registered_cpu_metadata(
            TRACE_PIPELINE_KEY_COUNT,
            nested,
        )
        .unwrap();
        let plan = PipelineCache::static_cpu_metadata().unwrap();
        assert_eq!(
            plan.trace_registered_heap_upper_bytes,
            new.registered_upper.unwrap().owned_heap_upper_bytes
        );
        assert!(
            plan.trace_registered_heap_upper_bytes
                > old.registered_upper.unwrap().owned_heap_upper_bytes
        );
        assert_eq!(new.max_registered_entries, TRACE_PIPELINE_KEY_COUNT);
        assert_eq!(
            plan.missing_lifetimes,
            PipelineMetadataMissingLifetimes::ExternalOwnersDropTailsRetirementAndEviction
        );
        assert_eq!(
            plan.domain_registry.service_value_inline_bytes,
            size_of::<PipelineCache>() as u64
        );
    }
    #[test]
    fn canonical_source_resolves_both_actual_scene_specializations_for_each_abi() {
        let profiles = [
            TraceTransportSpecialization::for_prepared(&prepared_source(0)),
            TraceTransportSpecialization::for_prepared(&prepared_source(1)),
            TraceTransportSpecialization::for_prepared(&prepared_source(2)),
        ];
        for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
            let text = super::super::super::shader_sources_for_abi(abi)[0].1;
            let module = wgpu::naga::front::wgsl::parse_str(text).unwrap();
            let info = wgpu::naga::valid::Validator::new(
                wgpu::naga::valid::ValidationFlags::all(),
                wgpu::naga::valid::Capabilities::all(),
            )
            .validate(&module)
            .unwrap();
            for profile in profiles {
                let constants = wgpu::naga::back::PipelineConstants::from_iter(
                    profile
                        .constants()
                        .iter()
                        .map(|(name, value)| (name.to_string(), *value)),
                );
                let (resolved, _) = wgpu::naga::back::pipeline_constants::process_overrides(
                    &module,
                    &info,
                    Some((wgpu::naga::ShaderStage::Compute, "trace_main")),
                    &constants,
                )
                .unwrap();
                let value = resolved
                    .constants
                    .iter()
                    .find(|(_, c)| c.name.as_deref() == Some("CELL_THIN_TRANSPORT"))
                    .unwrap()
                    .1;
                assert!(
                    matches!(resolved.global_expressions[value.init],wgpu::naga::Expression::Literal(wgpu::naga::Literal::Bool(v)) if v==profile.is_thin())
                );
                let coat = resolved
                    .constants
                    .iter()
                    .find(|(_, c)| c.name.as_deref() == Some("CELL_COAT_TRANSPORT"))
                    .unwrap()
                    .1;
                assert!(
                    matches!(resolved.global_expressions[coat.init], wgpu::naga::Expression::Literal(wgpu::naga::Literal::Bool(v)) if v==profile.is_coated())
                );
                assert!(
                    resolved.entry_points[0]
                        .function
                        .expressions
                        .iter()
                        .all(|(_, e)| !matches!(e, wgpu::naga::Expression::Override(_)))
                );
            }
        }
    }
}
