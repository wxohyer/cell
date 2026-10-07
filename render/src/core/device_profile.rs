//! Startup capability requests. Runtime mode switches never request another device.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GpuRequirements {
    /// Zero keeps the ordinary raster baseline, including WebGL2.
    pub required_compute_storage_buffers: u32,
    /// Reserve when available; a preference never prevents the raster app starting.
    pub preferred_compute_storage_buffers: u32,
}
impl GpuRequirements {
    pub fn merge(self, other: Self) -> Self {
        Self {
            required_compute_storage_buffers: self
                .required_compute_storage_buffers
                .max(other.required_compute_storage_buffers),
            preferred_compute_storage_buffers: self
                .preferred_compute_storage_buffers
                .max(other.preferred_compute_storage_buffers),
        }
    }
}
#[derive(Clone, Debug)]
pub struct NegotiatedDeviceProfile {
    pub limits: wgpu::Limits,
    pub reserved_compute_storage_buffers: u32,
    pub fallback_reason: Option<String>,
}
/// Pure negotiation; the caller requests exactly these limits once during bootstrap.
pub fn negotiate(
    baseline: wgpu::Limits,
    available: &wgpu::Limits,
    compute_supported: bool,
    request: GpuRequirements,
) -> Result<NegotiatedDeviceProfile, String> {
    let required = request.required_compute_storage_buffers;
    let preferred = required.max(request.preferred_compute_storage_buffers);
    let compute = compute_supported
        && available.max_compute_invocations_per_workgroup >= 64
        && available.max_compute_workgroup_size_x >= 64;
    let supported = if compute {
        available.max_storage_buffers_per_shader_stage
    } else {
        0
    };
    if supported < required {
        return Err(format!(
            "GPU compute profile requires {required} storage buffers and a 64-invocation workgroup; adapter supports {supported}"
        ));
    }
    let selected = if supported >= preferred {
        preferred
    } else {
        required
    };
    let mut limits = baseline;
    if selected > 0 {
        limits.max_storage_buffers_per_shader_stage =
            limits.max_storage_buffers_per_shader_stage.max(selected);
    }
    let reserved = if compute {
        limits.max_storage_buffers_per_shader_stage
    } else {
        0
    };
    let fallback_reason = (supported < preferred).then(|| format!("Preferred {preferred}-buffer compute profile unavailable ({supported} available); startup retains {reserved}-buffer profile"));
    Ok(NegotiatedDeviceProfile {
        reserved_compute_storage_buffers: reserved,
        limits,
        fallback_reason,
    })
}
/// Shared windowed/headless adapter negotiation.
pub fn for_adapter(
    adapter: &wgpu::Adapter,
    request: GpuRequirements,
) -> Result<NegotiatedDeviceProfile, String> {
    let available = adapter.limits();
    let baseline = if adapter.get_info().backend == wgpu::Backend::Gl {
        wgpu::Limits::downlevel_webgl2_defaults().using_resolution(available.clone())
    } else {
        wgpu::Limits::downlevel_defaults().using_resolution(available.clone())
    };
    negotiate(
        baseline,
        &available,
        adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::COMPUTE_SHADERS),
        request,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(required: u32, preferred: u32) -> GpuRequirements {
        GpuRequirements {
            required_compute_storage_buffers: required,
            preferred_compute_storage_buffers: preferred,
        }
    }
    #[test]
    fn reserves_eight_and_falls_back_to_four_explicitly() {
        let mut available = wgpu::Limits {
            max_storage_buffers_per_shader_stage: 8,
            ..Default::default()
        };
        let p = negotiate(
            wgpu::Limits::downlevel_defaults(),
            &available,
            true,
            request(4, 8),
        )
        .unwrap();
        assert_eq!(p.limits.max_storage_buffers_per_shader_stage, 8);
        assert!(p.fallback_reason.is_none());
        available.max_storage_buffers_per_shader_stage = 4;
        let p = negotiate(
            wgpu::Limits::downlevel_defaults(),
            &available,
            true,
            request(4, 8),
        )
        .unwrap();
        assert_eq!(p.reserved_compute_storage_buffers, 4);
        assert!(p.fallback_reason.is_some());
    }
    #[test]
    fn required_compute_rejects_gl_but_optional_preserves_it() {
        let available = wgpu::Limits::downlevel_webgl2_defaults();
        assert!(negotiate(available.clone(), &available, false, request(4, 8)).is_err());
        let p = negotiate(available.clone(), &available, false, request(0, 8)).unwrap();
        assert_eq!(p.limits.max_storage_buffers_per_shader_stage, 0);
        assert!(p.fallback_reason.is_some());
    }
    #[test]
    fn optional_preference_reports_actual_four_buffer_baseline() {
        let available = wgpu::Limits {
            max_storage_buffers_per_shader_stage: 4,
            ..Default::default()
        };
        let p = negotiate(
            wgpu::Limits::downlevel_defaults(),
            &available,
            true,
            request(0, 8),
        )
        .unwrap();
        assert_eq!(p.reserved_compute_storage_buffers, 4);
        assert!(p.fallback_reason.unwrap().contains("retains 4-buffer"));
    }
    #[test]
    fn combines_registered_requirements_without_downgrading_existing_limits() {
        assert_eq!(request(0, 8).merge(request(4, 4)), request(4, 8));
        let available = wgpu::Limits::default();
        let baseline = wgpu::Limits::default();
        let p = negotiate(baseline.clone(), &available, true, request(0, 0)).unwrap();
        assert_eq!(
            p.limits.max_storage_buffers_per_shader_stage,
            baseline.max_storage_buffers_per_shader_stage
        );
    }
}
