//! Constructor wall time includes private buffers and CPU/backend initialization.
//! Explicit measurement, not a throughput or driver compilation benchmark.
#![cfg(all(feature = "pathtrace", not(target_arch = "wasm32")))]
use cell_3d::asset::DecodedPrimitive;
use render::{
    core::device_resources::DeviceResources,
    pathtrace::{self, TraceAbi, input::*, prepare, tracer::PathTracer},
};
use std::{sync::Arc, time::Instant};

fn scene_input() -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
                normals: None,
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
                indices: vec![0, 1, 2],
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        ..TraceScene::default()
    }
}

#[test]
#[ignore = "real GPU constructor timing; run with --nocapture --test-threads=1"]
fn cold_and_repeated_same_device_constructors() {
    let domain = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                apply_limit_buckets: false,
                ..Default::default()
            })
            .await
            .unwrap();
        eprintln!("pipeline timing adapter: {:?}", adapter.get_info());
        let mut profile =
            render::core::device_profile::for_adapter(&adapter, pathtrace::gpu_requirements(true))
                .unwrap();
        profile.limits.max_storage_buffers_per_shader_stage = 8;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    });
    let scene = Arc::new(prepare::prepare(&scene_input()).unwrap());
    let scope = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    for abi in [TraceAbi::Compact4, TraceAbi::Extended8] {
        let mut times = Vec::new();
        for index in 0..6 {
            let start = Instant::now();
            let tracer =
                PathTracer::new_with_abi(domain.clone(), scene.clone(), 32, 32, abi).unwrap();
            times.push(start.elapsed().as_secs_f64());
            assert_eq!(tracer.actual_abi(), abi);
            // Diagnostics are outside the measured interval. Committed pool
            // creations verify reuse independently of the observed wall time.
            let stats = tracer.shared_pipeline_stats();
            let trace_creations = if abi == TraceAbi::Compact4 { 1 } else { 2 };
            assert_eq!(stats.trace.allocations, trace_creations);
            assert_eq!(stats.trace.resources as u64, trace_creations);
            assert_eq!(stats.display.allocations, 1);
            assert_eq!(stats.display.resources, 1);
            assert_eq!(
                stats.trace.hits,
                index + if abi == TraceAbi::Compact4 { 0 } else { 5 }
            );
            assert_eq!(
                stats.display.hits,
                index + if abi == TraceAbi::Compact4 { 0 } else { 6 }
            );
            if index == 5 {
                eprintln!("PIPELINE_POOL_STATS {abi:?} {stats:?}");
            }
            drop(tracer);
            assert_eq!(domain.budget().stats().consumers, 0);
            assert_eq!(domain.budget().stats().physical_bytes, 0);
            assert_eq!(
                domain.budget().stats().physical_resources as u64,
                trace_creations + 1
            );
        }
        eprintln!(
            "PIPELINE_TIMING {{\"abi\":\"{abi:?}\",\"constructor_seconds\":{times:?},\"size\":[32,32],\"scene\":\"single canonical triangle\",\"cold_index\":0,\"warm_indices\":[1,2,3,4,5],\"same_device\":true}}"
        );
    }
    domain
        .device()
        .poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: Some(std::time::Duration::from_secs(10)),
        })
        .unwrap();
    assert!(pollster::block_on(scope.pop()).is_none());
}
