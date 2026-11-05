//! 发布校验只回读固定摘要；校验凭据仍绑定真实 ticket 和当前 scene owner。
use super::*;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod gpu_tests;

pub(super) const SUMMARY_BYTES: u64 = 32;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct ValidationUniform {
    pub image: [u32; 4],
    pub mode: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct ValidationSummary {
    visited: u32,
    min_spp: u32,
    max_spp: u32,
    invalid_samples: u32,
    diagnostics: u32,
    flags: u32,
    first_bad: u32,
    reserved: u32,
}
impl ValidationSummary {
    fn empty() -> Self {
        Self {
            min_spp: u32::MAX,
            first_bad: u32::MAX,
            ..Self::zeroed()
        }
    }
    fn validate(self, count: u32, expected_spp: u32) -> Result<(), String> {
        if count == 0
            || expected_spp == 0
            || self.visited != count
            || self.min_spp != expected_spp
            || self.max_spp != expected_spp
        {
            return Err("GPU validation did not cover the requested whole sweep".into());
        }
        let mut diagnostics = TraceDiagnosticSummary::default();
        diagnostics.include_observed(self.diagnostics);
        diagnostics.validate(u64::from(self.invalid_samples))?;
        if self.flags != 0 || self.reserved != 0 {
            return Err(format!(
                "GPU validation rejected pixel {} (flags {:#x})",
                self.first_bad, self.flags
            ));
        }
        Ok(())
    }
}

impl ReadbackTicket {
    pub(in crate::pathtrace) fn is_validation_summary(&self) -> bool {
        self.summary_spp.is_some()
    }
    pub(in crate::pathtrace) fn poll_validation_summary(
        &mut self,
        expected_spp: u32,
    ) -> Option<Result<VerifiedSweepProof, String>> {
        if self.consumed {
            return None;
        }
        let result = self
            .result
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()?;
        self.consumed = true;
        if let Err(error) = result {
            return Some(Err(error.to_string()));
        }
        let decoded = (|| {
            if self.summary_spp != Some(expected_spp) {
                return Err("Validation ticket SPP differs from the completed sweep".into());
            }
            let view = self
                .buffer
                .slice(..)
                .get_mapped_range()
                .map_err(|error| format!("validation readback range failed: {error}"))?;
            if view.len() != SUMMARY_BYTES as usize {
                return Err("GPU validation summary byte count mismatch".into());
            }
            let summary = bytemuck::pod_read_unaligned::<ValidationSummary>(&view);
            summary.validate(self.width * self.height, expected_spp)?;
            let origin = self
                .validation_origin
                .as_ref()
                .ok_or("Validation summary has no snapshot origin")?;
            Ok(origin.verified(expected_spp))
        })();
        self.buffer.unmap();
        Some(decoded)
    }
}

impl PathTracer {
    pub(in crate::pathtrace) fn encode_validation_summary(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pins: &mut FramePins,
        budget: &mut FrameResourceBudget,
    ) -> Result<ReadbackTicket, String> {
        self.check_static_recipe_frame(budget)?;
        if !self.can_encode_validation_readback() {
            return Err("Validation requires a completed sweep and retired scene uses".into());
        }
        let expected_spp = self
            .expected_validation_spp()
            .ok_or("No requested validation sweep")?;
        let (_, settings) = self.configuration.ok_or("No current tracing configuration")?;
        let image_pixels = self.width * self.height;
        let pages = self.accumulation.active(image_pixels).count();
        let upload_bytes =
            SUMMARY_BYTES + pages as u64 * std::mem::size_of::<ValidationUniform>() as u64;
        if budget.upload_remaining() < upload_bytes {
            return Err("Validation page parameters exceed the frame upload budget".into());
        }
        // 先申请受限帧的唯一 signal，避免失败后留下多余 buffer 或回调 owner。
        let signal = budget
            .create_readback_signal()
            .map_err(|error| error.to_string())?;
        self.pin(pins)?;
        budget
            .reserve_dynamic_upload(SUMMARY_BYTES)
            .map_err(|error| error.to_string())?;
        let output_lease = lease(
            &self.domain,
            &self.consumer,
            ResourceClass::Readback,
            SUMMARY_BYTES,
        )?;
        let output = ManagedBuffer {
            buffer: self
                .domain
                .device()
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("raytrace validation summary"),
                    contents: bytemuck::bytes_of(&ValidationSummary::empty()),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                }),
            lease: output_lease,
        };
        let staging = allocate_buffer(
            &self.domain,
            &self.consumer,
            SUMMARY_BYTES,
            wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            ResourceClass::Readback,
            "raytrace validation readback",
        )?;
        pins.retain_resource(&output.lease)
            .map_err(|error| error.to_string())?;
        pins.retain_resource(&staging.lease)
            .map_err(|error| error.to_string())?;
        let mut uniforms: [Option<ManagedBuffer>; accumulation::MAX_PAGES] =
            std::array::from_fn(|_| None);
        for (index, page) in self.accumulation.active(image_pixels).enumerate() {
            let parameters = ValidationUniform {
                image: [self.width, self.height, self.epoch, expected_spp],
                mode: [
                    settings.debug_mode,
                    settings.background_mode,
                    u32::from(settings.shadow_catcher.is_some()),
                    page.first_pixel,
                ],
            };
            uniforms[index] = Some(self.uniform(bytemuck::bytes_of(&parameters), pins, budget)?);
        }
        // 各页合并到同一摘要，最后只回读一次；任何页都不能单独授予完整轮资格。
        for (index, page) in self.accumulation.active(image_pixels).enumerate() {
            let parameters = uniforms[index]
                .as_ref()
                .expect("admitted validation parameters");
            let group = self
                .domain
                .device()
                .create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("raytrace page validation"),
                    layout: &self.trace.resource.pack_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: parameters.buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: page.storage.buffer.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: output.buffer.as_entire_binding(),
                        },
                    ],
                });
            let count = page.pixel_capacity.min(image_pixels - page.first_pixel);
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("raytrace page validation"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.trace.resource.validation_pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output.buffer, 0, &staging.buffer, 0, SUMMARY_BYTES);
        let result = Arc::new(Mutex::new(None));
        budget
            .register_readback(signal.clone())
            .map_err(|error| error.to_string())?;
        encoder.map_buffer_on_submit(
            &staging.buffer,
            wgpu::MapMode::Read,
            ..,
            map_completion(MapGuard {
                result: result.clone(),
                signal: signal.clone(),
                finished: false,
            }),
        );
        self.track_scene_use(encoder)?;
        Ok(ReadbackTicket {
            buffer: staging.buffer,
            _lease: staging.lease,
            result,
            signal,
            width: self.width,
            height: self.height,
            consumed: false,
            generation: NEXT_READBACK.fetch_add(1, Ordering::Relaxed),
            epoch: self.epoch,
            debug_mode: settings.debug_mode,
            background_mode: settings.background_mode,
            shadow_catcher: settings.shadow_catcher.is_some(),
            summary_spp: Some(expected_spp),
            snapshot: None,
            validation_origin: Some(ReadbackOrigin {
                owner: self.scene_uses.clone(),
                epoch: self.epoch,
                mutation: self.publication_validation.mutation(),
                width: self.width,
                height: self.height,
            }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validation_shader_keeps_small_summary_and_two_storage_bindings() {
        let module =
            wgpu::naga::front::wgsl::parse_str(super::super::super::VALIDATION_SOURCE).unwrap();
        wgpu::naga::valid::Validator::new(
            wgpu::naga::valid::ValidationFlags::all(),
            wgpu::naga::valid::Capabilities::all(),
        )
        .validate(&module)
        .unwrap();
        let (_, summary) = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("ValidationSummary"))
            .unwrap();
        let wgpu::naga::TypeInner::Struct { span, .. } = &summary.inner else {
            panic!("summary must have an explicit ABI");
        };
        assert_eq!(u64::from(*span), SUMMARY_BYTES);
        assert_eq!(
            module
                .global_variables
                .iter()
                .filter(|(_, value)| {
                    matches!(value.space, wgpu::naga::AddressSpace::Storage { .. })
                })
                .count(),
            2
        );
    }

    #[test]
    fn summary_rejects_missing_pixels_mixed_spp_and_every_error_channel() {
        assert_eq!(std::mem::size_of::<ValidationSummary>() as u64, SUMMARY_BYTES);
        let valid = ValidationSummary {
            visited: 129,
            min_spp: 16,
            max_spp: 16,
            ..ValidationSummary::empty()
        };
        valid.validate(129, 16).unwrap();
        for invalid in [
            ValidationSummary {
                visited: 128,
                ..valid
            },
            ValidationSummary {
                min_spp: 15,
                ..valid
            },
            ValidationSummary {
                max_spp: 17,
                ..valid
            },
            ValidationSummary {
                invalid_samples: 1,
                ..valid
            },
            ValidationSummary {
                diagnostics: 1,
                ..valid
            },
            ValidationSummary {
                diagnostics: 1 << 31,
                ..valid
            },
            ValidationSummary { flags: 1, ..valid },
            ValidationSummary {
                reserved: 1,
                ..valid
            },
        ] {
            assert!(invalid.validate(129, 16).is_err());
        }
        assert!(valid.validate(129, 0).is_err());
        assert!(ValidationSummary::empty().validate(129, 16).is_err());
    }
}
