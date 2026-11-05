//! 直接执行生产校验 kernel，不创建场景或编译路径积分 shader。
use super::*;
use std::{sync::mpsc, time::Duration};
use wgpu::util::DeviceExt;

const PIXELS: u32 = 129;
const EPOCH: u32 = 7;
const SPP: u32 = 16;
const WAIT: Duration = Duration::from_secs(30);

struct Harness {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    adapter: wgpu::AdapterInfo,
}

impl Harness {
    fn new() -> Result<Self, String> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&Default::default()))
            .map_err(|error| format!("validation adapter: {error}"))?;
        let info = adapter.get_info();
        println!("validation summary adapter: {info:?}");
        let (device, queue) = pollster::block_on(adapter.request_device(&Default::default()))
            .map_err(|error| format!("validation device {info:?}: {error}"))?;
        let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("production validation summary test"),
            source: wgpu::ShaderSource::Wgsl(crate::pathtrace::VALIDATION_SOURCE.into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("production validation summary test"),
            layout: None,
            module: &module,
            entry_point: Some("validate_main"),
            compilation_options: Default::default(),
            cache: None,
        });
        if let Some(error) = pollster::block_on(scope.pop()) {
            return Err(format!("validation pipeline {info:?}: {error}"));
        }
        Ok(Self {
            device,
            queue,
            pipeline,
            adapter: info,
        })
    }

    fn run(
        &self,
        label: &str,
        pixels: &[Pixel],
        parameters: ValidationUniform,
    ) -> Result<ValidationSummary, String> {
        let make = |label, contents: &[u8], usage| {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage,
                })
        };
        let uniform = make(
            "validation parameters",
            bytemuck::bytes_of(&parameters),
            wgpu::BufferUsages::UNIFORM,
        );
        let input = make(
            "validation pixels",
            bytemuck::cast_slice(pixels),
            wgpu::BufferUsages::STORAGE,
        );
        let output = make(
            "validation summary",
            bytemuck::bytes_of(&ValidationSummary::empty()),
            wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        );
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("validation test readback"),
            size: SUMMARY_BYTES,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("validation test"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: input.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(
                (parameters.image[0] * parameters.image[1]).div_ceil(64),
                1,
                1,
            );
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, SUMMARY_BYTES);
        let (sender, receiver) = mpsc::channel();
        encoder.map_buffer_on_submit(&readback, wgpu::MapMode::Read, .., move |result| {
            // 超时清理后允许迟到回调；保留第一次失败而不是再次 panic。
            let _ = sender.send(result);
        });
        let submission = self.queue.submit([encoder.finish()]);
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(WAIT),
            })
            .map_err(|error| format!("{label}: poll {WAIT:?} on {:?}: {error}", self.adapter))?;
        receiver
            .try_recv()
            .map_err(|error| format!("{label}: map callback after poll: {error}"))?
            .map_err(|error| format!("{label}: map failed: {error}"))?;
        let mapped = readback
            .slice(..)
            .get_mapped_range()
            .map_err(|error| format!("{label}: mapped range: {error}"))?;
        if mapped.len() != SUMMARY_BYTES as usize {
            return Err(format!("{label}: unexpected summary length {}", mapped.len()));
        }
        let summary = bytemuck::pod_read_unaligned(&mapped);
        drop(mapped);
        readback.unmap();
        Ok(summary)
    }
}

fn parameters() -> ValidationUniform {
    ValidationUniform {
        image: [PIXELS, 1, EPOCH, SPP],
        mode: [0, 1, 1, 0],
    }
}

fn valid_pixel() -> Pixel {
    // 16 SPP、半覆盖前景；receiver 可见量不超过参考量，覆盖不超过背景权重。
    Pixel {
        sum: [8., 4., 2., 8.],
        count: [SPP, EPOCH, 0, 0],
        catcher: [8., 4., 4., 0.],
        albedo: [4., 2., 1., 8.],
        normal: [0., 0., 8., 0.],
        compensation: [0.; 4],
    }
}

fn assert_valid(summary: ValidationSummary) {
    summary.validate(PIXELS, SPP).unwrap();
    assert_eq!(
        (summary.visited, summary.min_spp, summary.max_spp),
        (PIXELS, SPP, SPP)
    );
    assert_eq!(summary.invalid_samples, 0);
    assert_eq!(summary.diagnostics, 0);
    assert_eq!(summary.flags, 0);
    assert_eq!(summary.first_bad, u32::MAX);
    assert_eq!(summary.reserved, 0);
}

#[test]
fn production_summary_covers_workgroup_tail_and_rejects_pixel_faults() -> Result<(), String> {
    let harness = Harness::new()?;
    let pixels = vec![valid_pixel(); PIXELS as usize];
    let mut ordinary = parameters();
    ordinary.mode[2] = 0;
    assert_valid(harness.run("ordinary guides", &pixels, ordinary)?);
    assert_valid(harness.run("valid receiver statistics", &pixels, parameters())?);

    // 坏值放在第 129 个像素，确保第三个工作组及其余无效 lane 都正确归约。
    let reject = |label, corrupt: fn(&mut Pixel), flags| -> Result<ValidationSummary, String> {
        let mut input = pixels.clone();
        corrupt(input.last_mut().unwrap());
        let summary = harness.run(label, &input, parameters())?;
        assert_eq!(summary.visited, PIXELS, "{label}: {summary:?}");
        assert_eq!(summary.first_bad, PIXELS - 1, "{label}: {summary:?}");
        assert_eq!(summary.flags, flags, "{label}: {summary:?}");
        assert!(
            summary.validate(PIXELS, SPP).is_err(),
            "{label}: invalid GPU summary was accepted: {summary:?}"
        );
        Ok(summary)
    };

    let stale = reject("old epoch", |p| p.count[1] = EPOCH - 1, 1 | 4)?;
    assert_eq!((stale.min_spp, stale.max_spp), (0, SPP));
    let lower = reject("lower SPP", |p| p.count[0] = SPP - 1, 4)?;
    assert_eq!((lower.min_spp, lower.max_spp), (SPP - 1, SPP));
    let higher = reject("higher SPP", |p| p.count[0] = SPP + 1, 4)?;
    assert_eq!((higher.min_spp, higher.max_spp), (SPP, SPP + 1));
    let unknown = reject("unknown diagnostics", |p| p.count[3] = 1 << 31, 0)?;
    assert_eq!(unknown.diagnostics, 1 << 31);
    let overflow = reject("invalid counter over 255", |p| p.count[2] = 256, 2)?;
    assert_eq!(overflow.invalid_samples, 255);
    reject("nonfinite compensation", |p| p.compensation[0] = f32::NAN, 8)?;
    reject("nonfinite radiance", |p| p.sum[0] = f32::INFINITY, 128)?;
    reject("albedo exceeds coverage", |p| p.albedo[0] = 16., 16)?;
    reject("normal exceeds coverage", |p| p.normal[0] = 16., 16)?;
    reject("nonfinite guide", |p| p.normal[1] = f32::INFINITY, 16)?;
    reject("beauty and guide coverage differ", |p| p.sum[3] = 12., 32)?;
    reject("nonfinite receiver", |p| p.catcher[0] = f32::NAN, 64)?;
    reject("visible receiver exceeds reference", |p| p.catcher[1] = 12., 64)?;
    reject("receiver exceeds background coverage", |p| p.catcher[2] = 12., 64)?;

    // 同时合并三个工作组的各错误通道；首个坏像素必须是全局最小下标。
    let mut combined = pixels.clone();
    combined[17].count[2] = 1;
    combined[127].count[2] = 2;
    combined[128].count[2] = 3;
    combined[17].count[3] = 1;
    combined[128].count[3] = 1 << 31;
    combined[17].albedo[0] = 16.;
    combined[128].compensation[0] = f32::NAN;
    let summary = harness.run("combined workgroups", &combined, parameters())?;
    assert_eq!(summary.visited, PIXELS);
    assert_eq!((summary.min_spp, summary.max_spp), (SPP, SPP));
    assert_eq!(summary.invalid_samples, 6);
    assert_eq!(summary.diagnostics, 1 | (1 << 31));
    assert_eq!(summary.flags, 16 | 8);
    assert_eq!(summary.first_bad, 17);
    assert!(summary.validate(PIXELS, SPP).is_err());

    let mut missing = parameters();
    missing.image[0] += 1;
    let summary = harness.run("incomplete pixel buffer", &pixels, missing)?;
    assert_eq!(summary.visited, PIXELS);
    assert!(summary.validate(PIXELS + 1, SPP).is_err());
    assert_valid(harness.run("valid after rejected reads", &pixels, parameters())?);
    Ok(())
}
