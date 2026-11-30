//! Proven Texture -> existing TraceEnvironment. CPU/browser tests prove conversion,
//! not environment AssetRef/Loader wiring. One explicit native GPU pairing test.
#![cfg(feature = "pathtrace")]

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

use cell_3d::asset::*;
use db::BlobId;
use render::pathtrace::{environment_texture::*, input::*, prepare};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;
use std::{cell::Cell, mem::size_of};

fn encoded(pixels: &[[u16; 4]]) -> Vec<u8> {
    pixels
        .iter()
        .flatten()
        .flat_map(|v| v.to_le_bytes())
        .collect()
}
fn proof(width: u32, height: u32, pixels: &[[u16; 4]], format: PixelFormat) -> VerifiedTextureMips {
    let bytes = match format {
        PixelFormat::Rgba16Float => encoded(pixels),
        PixelFormat::Rgba8Unorm => vec![127; pixels.len() * 4],
    };
    let chunk_size = MAX_BLOB_BYTES as usize;
    let blocks: Vec<_> = bytes
        .chunks(chunk_size)
        .enumerate()
        .map(|(i, chunk)| DataBlock {
            role: format!("canonical{i}"),
            blob: BlobId::for_bytes(chunk),
            len: chunk.len() as u64,
        })
        .collect();
    let chunks = blocks
        .iter()
        .map(|block| BlobSpan {
            role: block.role.clone(),
            offset: 0,
            len: block.len,
        })
        .collect();
    TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format,
        origin: PixelOrigin::TopLeft,
        blocks,
        mips: vec![TextureMip {
            width,
            height,
            chunks,
        }],
    }
    .decode_verified_mips(bytes.len() as u64, |block| {
        let index: usize = block.role.strip_prefix("canonical")?.parse().ok()?;
        let start = index.checked_mul(chunk_size)?;
        bytes.get(start..start + block.len as usize)
    })
    .unwrap()
}
fn convert(proof: &VerifiedTextureMips) -> Result<TraceEnvironment, String> {
    let params = EnvironmentTextureParams::default();
    let residency = EnvironmentTextureResidency::default();
    let estimate = estimate_environment_texture(proof, params, residency)?;
    environment_from_texture(
        proof,
        params,
        residency,
        estimate.managed_peak_bytes,
        &|| false,
    )
}
fn half_reference(bits: u16) -> f32 {
    let mantissa = (bits & 1023) as f64;
    let exponent = (bits >> 10) & 31;
    let value = if exponent == 0 {
        mantissa * 2f64.powi(-24)
    } else {
        (1. + mantissa / 1024.) * 2f64.powi(exponent as i32 - 15)
    };
    (if bits & 0x8000 != 0 { -value } else { value }) as f32
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn all_nonnegative_finite_half_values_are_exact_linear_radiance() {
    let pixels: Vec<_> = (0..0x7c00).map(|bits| [bits, bits, bits, 0x3c00]).collect();
    let proof = proof(512, 62, &pixels, PixelFormat::Rgba16Float);
    let before = proof[0].bytes().to_vec();
    let environment = convert(&proof).unwrap();
    for (bits, p) in environment.pixels.iter().enumerate() {
        let expected = half_reference(bits as u16).to_bits();
        assert!(p.iter().all(|v| v.to_bits() == expected), "half {bits:04x}");
    }
    assert_eq!(environment.pixels.last().unwrap()[0], 65504.);
    assert_eq!(proof[0].bytes(), before);
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn every_finite_alpha_is_ignored_and_negative_zero_rgb_is_preserved() {
    let pixels: Vec<_> = (0u16..0x7c00)
        .chain(0x8000..0xfc00)
        .map(|alpha| [0x8000, 1, 0x4000, alpha])
        .collect();
    let proof = proof(1024, 62, &pixels, PixelFormat::Rgba16Float);
    let environment = convert(&proof).unwrap();
    for p in &environment.pixels {
        assert_eq!(
            p.map(f32::to_bits),
            [(-0f32).to_bits(), 2f32.powi(-24).to_bits(), 2f32.to_bits()]
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn signed_negative_rgb_is_rejected_without_changing_proven_bytes() {
    for bits in [0x8001, 0x83ff, 0x8400, 0xbc00, 0xfbff] {
        for channel in 0..3 {
            let mut pixel = [0x3c00; 4];
            pixel[channel] = bits;
            let proof = proof(1, 1, &[pixel], PixelFormat::Rgba16Float);
            let before = proof[0].bytes().to_vec();
            assert!(convert(&proof).unwrap_err().contains("nonnegative RGB"));
            assert_eq!(proof[0].bytes(), before);
        }
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn parameters_match_existing_environment_rules_and_rgba8_is_unsupported() {
    let proof = proof(
        1,
        1,
        &[[0x4000, 0x3c00, 0, 0x3c00]],
        PixelFormat::Rgba16Float,
    );
    for intensity in [0., 1., 1e6] {
        let params = EnvironmentTextureParams {
            intensity,
            rotation: f32::MAX,
        };
        let estimate = estimate_environment_texture(&proof, params, Default::default()).unwrap();
        let result = environment_from_texture(
            &proof,
            params,
            Default::default(),
            estimate.managed_peak_bytes,
            &|| false,
        )
        .unwrap();
        assert_eq!(result.intensity.to_bits(), intensity.to_bits());
        assert_eq!(result.rotation.to_bits(), f32::MAX.to_bits());
        assert_eq!(result.pixels, [[2., 1., 0.]]);
    }
    for intensity in [-1., 1e6 + 1., f32::NAN, f32::INFINITY] {
        assert!(
            estimate_environment_texture(
                &proof,
                EnvironmentTextureParams {
                    intensity,
                    rotation: 0.
                },
                Default::default()
            )
            .is_err()
        );
    }
    for rotation in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
        assert!(
            estimate_environment_texture(
                &proof,
                EnvironmentTextureParams {
                    intensity: 1.,
                    rotation
                },
                Default::default()
            )
            .is_err()
        );
    }
    let rgba8 = self::proof(1, 1, &[[0; 4]], PixelFormat::Rgba8Unorm);
    assert!(convert(&rgba8).unwrap_err().contains("Unsupported"));
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn peak_admission_counts_all_proof_mips_capacity_metadata_and_host_residency() {
    let bytes = encoded(&[[0x4000, 0, 0, 0]; 5]);
    let texture = TextureAsset {
        encoding: cell_3d::asset::TextureEncoding::Raw,
        format: PixelFormat::Rgba16Float,
        origin: PixelOrigin::TopLeft,
        blocks: vec![DataBlock {
            role: "p".into(),
            blob: BlobId::for_bytes(&bytes),
            len: 40,
        }],
        mips: vec![
            TextureMip {
                width: 2,
                height: 2,
                chunks: vec![BlobSpan {
                    role: "p".into(),
                    offset: 0,
                    len: 32,
                }],
            },
            TextureMip {
                width: 1,
                height: 1,
                chunks: vec![BlobSpan {
                    role: "p".into(),
                    offset: 32,
                    len: 8,
                }],
            },
        ],
    };
    let proof = texture
        .decode_verified_mips(40, |_| Some(bytes.as_slice()))
        .unwrap();
    let params = Default::default();
    let residency = EnvironmentTextureResidency {
        additional_host_bytes: 8192,
    };
    let estimate = estimate_environment_texture(&proof, params, residency).unwrap();
    assert_eq!(estimate.texels, 4);
    assert_eq!(estimate.proof_retained_bytes, proof.retained_bytes());
    assert_eq!(
        estimate.output_retained_bytes,
        48 + size_of::<TraceEnvironment>() as u64
    );
    assert_eq!(
        estimate.managed_peak_bytes,
        proof.retained_bytes() + estimate.output_retained_bytes + 8192
    );
    let calls = Cell::new(0);
    assert!(
        environment_from_texture(
            &proof,
            params,
            residency,
            estimate.managed_peak_bytes - 1,
            &|| {
                calls.set(calls.get() + 1);
                false
            }
        )
        .unwrap_err()
        .contains("Host admitted")
    );
    assert_eq!(calls.get(), 0, "budget precedes scan and allocation");
    assert_eq!(
        environment_from_texture(
            &proof,
            params,
            residency,
            estimate.managed_peak_bytes,
            &|| false
        )
        .unwrap()
        .pixels
        .len(),
        4
    );
    for extra in [u64::MAX, 512 * 1024 * 1024] {
        assert!(
            estimate_environment_texture(
                &proof,
                params,
                EnvironmentTextureResidency {
                    additional_host_bytes: extra
                }
            )
            .is_err()
        );
    }
    // Real sealed oversized proof; no fake proof metadata or output allocation.
    // This large (192MiB fixture peak) branch is native-only. Small real-proof
    // capacity/admission assertions above run in both browser and native tests.
    #[cfg(not(target_arch = "wasm32"))]
    {
        let oversized = self::proof(
            4096,
            2048,
            &vec![[0; 4]; 4096 * 2048],
            PixelFormat::Rgba16Float,
        );
        let calls = Cell::new(0);
        assert!(
            environment_from_texture(&oversized, params, Default::default(), u64::MAX, &|| {
                calls.set(calls.get() + 1);
                false
            })
            .unwrap_err()
            .contains("texel budget")
        );
        assert_eq!(
            calls.get(),
            0,
            "texel cap precedes scan and output allocation"
        );
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn cancellation_during_preflight_or_fill_returns_no_environment() {
    let proof = proof(2048, 1, &vec![[0x3c00; 4]; 2048], PixelFormat::Rgba16Float);
    let params = Default::default();
    let residency = Default::default();
    let estimate = estimate_environment_texture(&proof, params, residency).unwrap();
    // Entry, validation second chunk, fill first/second chunk, final publication.
    for stop in [1, 3, 5, 6, 7] {
        let calls = Cell::new(0);
        let result = environment_from_texture(
            &proof,
            params,
            residency,
            estimate.managed_peak_bytes,
            &|| {
                let n = calls.get() + 1;
                calls.set(n);
                n >= stop
            },
        );
        assert!(result.unwrap_err().contains("cancelled"));
        assert_eq!(calls.get(), stop);
    }
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn sealed_decoder_rejects_malformed_dimensions_bytes_and_nonfinite_components() {
    let decode = |width, height, bytes: Vec<u8>| {
        TextureAsset {
            encoding: cell_3d::asset::TextureEncoding::Raw,
            format: PixelFormat::Rgba16Float,
            origin: PixelOrigin::TopLeft,
            blocks: vec![DataBlock {
                role: "p".into(),
                blob: BlobId::for_bytes(&bytes),
                len: bytes.len() as u64,
            }],
            mips: vec![TextureMip {
                width,
                height,
                chunks: vec![BlobSpan {
                    role: "p".into(),
                    offset: 0,
                    len: bytes.len() as u64,
                }],
            }],
        }
        .decode_verified_mips(bytes.len() as u64, |_| Some(bytes.as_slice()))
    };
    for (w, h) in [(0, 1), (1, 0), (16385, 1), (u32::MAX, u32::MAX)] {
        assert!(decode(w, h, encoded(&[[0; 4]])).is_err());
    }
    assert!(decode(1, 1, vec![0; 7]).is_err());
    assert!(decode(2, 1, vec![0; 8]).is_err());
    for bits in [0x7c00, 0xfc00, 0x7c01, 0x7e00, 0xfc01, 0xfe00] {
        for channel in 0..4 {
            let mut pixel = [0x3c00; 4];
            pixel[channel] = bits;
            assert!(decode(1, 1, encoded(&[pixel])).is_err());
        }
    }
}

fn scene(environment: TraceEnvironment) -> TraceScene {
    TraceScene {
        meshes: vec![TraceMesh {
            name: "environment bridge triangle".into(),
            geometry: DecodedPrimitive {
                positions: vec![[-1., -1., 0.], [1., -1., 0.], [-1., 1., 0.]],
                indices: vec![0, 1, 2],
                normals: Some(vec![[0., 0., 1.]; 3]),
                tangents: None,
                texcoords: vec![],
                colors: None,
                joints: None,
                weights: None,
            },
        }],
        instances: vec![TraceInstance {
            mesh: 0,
            material: 0,
            world: IDENTITY,
        }],
        materials: vec![TraceMaterial::default()],
        environment,
        default_camera: TraceCamera {
            position: [0., 0., 2.],
            target: [0.; 3],
            projection: TraceProjection::Orthographic { half_height: 1. },
            ..Default::default()
        },
        ..Default::default()
    }
}
fn paired_inputs() -> (TraceScene, TraceScene) {
    let p = proof(
        2,
        2,
        &[
            [0x4000, 0x3c00, 0x3800, 0],
            [0x4400, 0x3800, 0x3c00, 0xbc00],
            [0x3c00, 0x4200, 0x4000, 0x4000],
            [0x3800, 0x4000, 0x4600, 0x3c00],
        ],
        PixelFormat::Rgba16Float,
    );
    let params = EnvironmentTextureParams {
        intensity: 0.75,
        rotation: 0.25,
    };
    let estimate = estimate_environment_texture(&p, params, Default::default()).unwrap();
    let converted = environment_from_texture(
        &p,
        params,
        Default::default(),
        estimate.managed_peak_bytes,
        &|| false,
    )
    .unwrap();
    let reference = TraceEnvironment {
        width: 2,
        height: 2,
        pixels: vec![[2., 1., 0.5], [4., 0.5, 1.], [1., 3., 2.], [0.5, 2., 6.]],
        intensity: 0.75,
        rotation: 0.25,
    };
    (scene(converted), scene(reference))
}

#[cfg_attr(target_arch = "wasm32", wasm_bindgen_test::wasm_bindgen_test)]
#[cfg_attr(not(target_arch = "wasm32"), test)]
fn existing_prepare_consumes_real_decoded_texture_identically_to_f32_environment() {
    let (converted, reference) = paired_inputs();
    let a = prepare::prepare(&converted).unwrap();
    let b = prepare::prepare(&reference).unwrap();
    assert_eq!(a.render_input_digest(), b.render_input_digest());
    assert_eq!(
        a.retained_cpu_bytes().unwrap(),
        b.retained_cpu_bytes().unwrap()
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "actual GPU environment pairing; run serially with explicit authorization"]
fn metal_job_matches_original_f32_environment_raw_guides_and_samples() {
    use render::{
        core::{
            device_resources::DeviceResources,
            frame_resources::FrameResourceBudget,
            gpu_work::{GpuWorkPriority, GpuWorkScheduler},
        },
        pathtrace::{self, job::RenderJob, tracer::TraceSettings},
    };
    use std::time::{Duration, Instant};
    let domain = pollster::block_on(async {
        let instance = Arc::new(wgpu::Instance::new(
            wgpu::InstanceDescriptor::new_without_display_handle(),
        ));
        let adapter = instance.request_adapter(&Default::default()).await.unwrap();
        eprintln!("environment bridge adapter: {:?}", adapter.get_info());
        let profile =
            render::core::device_profile::for_adapter(&adapter, pathtrace::gpu_requirements(true))
                .unwrap();
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                required_limits: profile.limits,
                ..Default::default()
            })
            .await
            .unwrap();
        DeviceResources::new(instance, device, queue, Default::default())
    });
    let errors = domain
        .device()
        .push_error_scope(wgpu::ErrorFilter::Validation);
    let admission = domain
        .shared(GpuWorkScheduler::default)
        .register(GpuWorkPriority::Background);
    let (a, b) = paired_inputs();
    let mut outputs = Vec::new();
    for source in [a, b] {
        let prepared = Arc::new(prepare::prepare(&source).unwrap());
        let mut job = RenderJob::new(
            domain.clone(),
            prepared.clone(),
            prepared.default_camera(),
            16,
            16,
            4,
        )
        .unwrap();
        job.tile_pixels = 256;
        job.settings = TraceSettings {
            seed: 31,
            background_mode: 0,
            ..Default::default()
        };
        let deadline = Instant::now() + Duration::from_secs(60);
        while !job.is_complete() {
            assert!(Instant::now() < deadline, "environment bridge watchdog");
            domain.device().poll(wgpu::PollType::Poll).unwrap();
            job.retire_completed().unwrap();
            if !job.needs_encode() {
                admission.withdraw();
            } else if domain.has_submission_capacity() {
                if let Some(permit) = admission.try_acquire() {
                    let mut encoder = domain.device().create_command_encoder(&Default::default());
                    let mut pins = domain.new_frame().unwrap();
                    if let Some(batch) = job
                        .encode_next(&mut encoder, &mut pins, &mut FrameResourceBudget::default())
                        .unwrap()
                    {
                        domain.submit_tracked(encoder.finish(), pins).unwrap();
                        let done = batch.into_completion();
                        domain.queue().on_submitted_work_done(move || {
                            done();
                            drop(permit);
                        });
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let image = job.image.as_ref().unwrap();
        assert_eq!((image.width, image.height), (16, 16));
        assert_eq!(image.pixels.len(), 256);
        assert_eq!(image.samples.len(), 256);
        assert_eq!(image.albedo.as_ref().unwrap().len(), 256);
        assert_eq!(image.normals.as_ref().unwrap().len(), 256);
        assert_eq!(image.invalid_samples, 0);
        assert!(image.samples.iter().all(|v| *v == 4));
        assert!(image.pixels.iter().any(|p| p[..3].iter().any(|v| *v > 1.)));
        outputs.push((
            image
                .pixels
                .iter()
                .map(|p| p.map(f32::to_bits))
                .collect::<Vec<_>>(),
            image
                .albedo
                .as_ref()
                .unwrap()
                .iter()
                .map(|p| p.map(f32::to_bits))
                .collect::<Vec<_>>(),
            image
                .normals
                .as_ref()
                .unwrap()
                .iter()
                .map(|p| p.map(f32::to_bits))
                .collect::<Vec<_>>(),
            image.samples.clone(),
        ));
    }
    assert_eq!(outputs[0], outputs[1]);
    domain
        .device()
        .poll(wgpu::PollType::wait_indefinitely())
        .unwrap();
    assert!(pollster::block_on(errors.pop()).is_none());
}
