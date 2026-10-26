//! 受控静态 TraceImage 显示，独立于受限 Job presentation 路径。
use super::{Active, TraceRecipeFrameWork};
use cell_3d::render_recipe::RecipeDisplayProfile;
use cell_graphics::paint_image::ExternalImageId;
use eui_winit::UiGpuFrame;
use math::Rect;
use render::core::resource_budget::{
    ConsumerBudgetLimits, ConsumerKind, PhysicalKey, ResourceClass, ResourceInfo,
};
use render::ui::external_image::ExternalImageTarget;
use std::sync::{
    Arc,
    atomic::{AtomicU8, AtomicU64, Ordering},
};
use wgpu::util::DeviceExt;
#[derive(Clone, Copy, PartialEq)]
/// 受控静态光追图的采样 epoch、曝光和显示 profile 身份。
struct DisplayKey {
    epoch: u32,
    exposure: u32,
    profile: RecipeDisplayProfile,
}
#[derive(Default)]
/// 受控 CPU 光追图的前台、待提交和已就绪 GPU 显示目标。
pub(super) struct StaticDisplay {
    front: Option<(DisplayKey, Arc<ExternalImageTarget>)>,
    pending: Option<(DisplayKey, Arc<AtomicU8>, Arc<ExternalImageTarget>)>,
    ready: Option<(DisplayKey, Arc<ExternalImageTarget>)>,
}
/// 受控显示上传的完成守卫；提交或放弃后记录结果并唤醒 Host。
struct Completion {
    state: Arc<AtomicU8>,
    finished: bool,
    wake: Option<render::pathtrace::job::Wake>,
}
impl Completion {
    fn finish(mut self) {
        self.finished = true;
        self.state.store(1, Ordering::Release);
        if let Some(wake) = &self.wake {
            wake();
        }
    }
}
impl Drop for Completion {
    fn drop(&mut self) {
        if !self.finished {
            self.state.store(2, Ordering::Release);
            if let Some(wake) = &self.wake {
                wake();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;
    #[test]
    fn upload_completion_and_abandonment_publish_state_before_one_host_wake() {
        for finished in [false, true] {
            let state = Arc::new(AtomicU8::new(0));
            let wakes = Arc::new(AtomicUsize::new(0));
            let seen = state.clone();
            let counter = wakes.clone();
            let completion = Completion {
                state: state.clone(),
                finished: false,
                wake: Some(Arc::new(move || {
                    assert_eq!(seen.load(Ordering::Acquire), if finished { 1 } else { 2 });
                    counter.fetch_add(1, Ordering::Relaxed);
                })),
            };
            assert_eq!(state.load(Ordering::Acquire), 0);
            if finished {
                completion.finish();
            } else {
                drop(completion);
            }
            assert_eq!(wakes.load(Ordering::Relaxed), 1);
        }
    }
}
impl StaticDisplay {
    pub(super) fn pending(&self) -> bool {
        self.pending.is_some()
    }
    pub(super) fn presented(&self) -> bool {
        self.front.is_some()
    }
}
pub(super) fn retire(active: &mut Active) -> Result<bool, String> {
    let Some((_, state, _)) = active.static_display.pending.as_ref() else {
        return Ok(false);
    };
    match state.load(Ordering::Acquire) {
        0 => Ok(false),
        1 => {
            let (key, _, target) = active.static_display.pending.take().unwrap();
            active.static_display.ready = Some((key, target));
            Ok(true)
        }
        _ => Err("Controlled Trace display upload was abandoned".into()),
    }
}
pub(super) fn encode(
    active: &mut Active,
    frame: &mut UiGpuFrame<'_>,
    image: ExternalImageId,
    bounds: Rect,
    wake: Option<render::pathtrace::job::Wake>,
) -> Result<TraceRecipeFrameWork, String> {
    let mut work = TraceRecipeFrameWork::default();
    if !active.job.is_complete() || active.job.image.is_none() {
        frame.images.unregister(image);
        return Ok(work);
    }
    active.job.validate_static_recipe_for_export()?;
    let raw = active.job.image.as_ref().unwrap();
    let size = bounds.size();
    if !size.x.is_finite() || !size.y.is_finite() {
        return Err("Controlled Trace display bounds nonfinite".into());
    }
    if size.x <= 0. || size.y <= 0. {
        frame.images.unregister(image);
        return Ok(work);
    }
    let dimensions = (raw.width, raw.height);
    let key = DisplayKey {
        epoch: raw.epoch,
        exposure: active.data.output().exposure_ev.to_bits(),
        profile: active.data.output().display_profile,
    };
    if active.static_display.pending() {
        work.waiting_admission = true;
        return Ok(work);
    }
    if let Some((ready_key, target)) = active.static_display.ready.take() {
        let source = active.publication.pending.take();
        if ready_key == key
            && source
                .as_ref()
                .is_some_and(|(_, data)| data.same_phase(&active.data))
        {
            frame
                .images
                .register(image, target.clone())
                .map_err(|e| e.to_string())?;
            active.static_display.front = Some((ready_key, target));
            active.publication.front = source;
        }
    }
    if let Some((front_key, target)) = &active.static_display.front {
        if *front_key == key {
            if !frame
                .images
                .get(image)
                .is_some_and(|registered| Arc::ptr_eq(registered, target))
            {
                frame
                    .images
                    .register(image, target.clone())
                    .map_err(|e| e.to_string())?;
            }
            target.pin_frame(frame.pins).map_err(|e| e.to_string())?;
            work.resolved = true;
            return Ok(work);
        }
    }
    let payload = (dimensions.0 as u64)
        .checked_mul(dimensions.1 as u64)
        .and_then(|n| n.checked_mul(4))
        .ok_or("Controlled Trace display layout overflow")?;
    let cpu = payload
        .checked_add(std::mem::size_of::<Vec<u8>>() as u64)
        .ok_or("Controlled Trace display CPU layout overflow")?;
    if frame.resources.stats().upload_pump_calls != 0
        || cpu > frame.resources.cpu_prepare_remaining()
        || payload > frame.resources.upload_remaining()
    {
        work.waiting_admission = true;
        return Ok(work);
    }
    let (rgba, _) = raw.tone_mapped_rgba8_profile_admitted(
        active.data.output().exposure_ev,
        active.data.output().display_profile,
        |bytes| {
            frame
                .resources
                .report_cpu_prepared(bytes as u64)
                .map_err(|e| e.to_string())
        },
    )?;
    if rgba.capacity() as u64 > payload || rgba.len() as u64 != payload {
        return Err("Controlled display allocation exceeds admitted layout".into());
    }
    if rgba.chunks_exact(4).any(|pixel| pixel[3] != 255) {
        return Err("Controlled static display requires opaque completed image".into());
    }
    frame
        .resources
        .reserve_dynamic_upload(payload)
        .map_err(|e| e.to_string())?;
    let target = frame
        .images
        .create_target_candidate(
            dimensions.0,
            dimensions.1,
            wgpu::TextureFormat::Rgba8UnormSrgb,
        )
        .map_err(|e| e.to_string())?;
    target.pin_frame(frame.pins).map_err(|e| e.to_string())?;
    let domain = frame.context.device_resources();
    let consumer = domain
        .scoped_consumer(
            &format!("cell.trace.static-display.{image:?}"),
            ConsumerKind::Asset,
            ConsumerBudgetLimits {
                max_working_set_bytes: 1024 * 1024,
                max_resources: 64,
            },
        )
        .map_err(|e| e.to_string())?;
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let id = NEXT
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |v| v.checked_add(1))
        .map_err(|_| "Controlled display resource identity exhausted")?;
    let mut digest = [0u8; 32];
    digest[..8].copy_from_slice(&id.to_le_bytes());
    let mut representation = [0u8; 32];
    let tag = b"cell.trace.static-upload.v1";
    representation[..tag.len()].copy_from_slice(tag);
    let lease = domain
        .budget()
        .reserve(
            &consumer,
            PhysicalKey {
                digest,
                representation,
            },
            ResourceInfo {
                class: ResourceClass::Upload,
                bytes: payload,
            },
        )
        .and_then(|reservation| reservation.commit())
        .map_err(|e| e.to_string())?;
    let staging = domain
        .device()
        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("controlled static Trace image upload"),
            contents: &rgba,
            usage: wgpu::BufferUsages::COPY_SRC,
        });
    frame
        .pins
        .retain_resource(&lease)
        .map_err(|e| e.to_string())?;
    if dimensions.0 * 4 % wgpu::COPY_BYTES_PER_ROW_ALIGNMENT != 0 {
        return Err("Controlled Trace display rows do not meet fixed upload profile".into());
    }
    frame.encoder.copy_buffer_to_texture(
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(dimensions.0 * 4),
                rows_per_image: Some(dimensions.1),
            },
        },
        wgpu::TexelCopyTextureInfo {
            texture: target.texture(),
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::Extent3d {
            width: dimensions.0,
            height: dimensions.1,
            depth_or_array_layers: 1,
        },
    );
    let state = Arc::new(AtomicU8::new(0));
    let completion = Completion {
        state: state.clone(),
        finished: false,
        wake,
    };
    frame
        .encoder
        .on_submitted_work_done(move || completion.finish());
    active.static_display.pending = Some((key, state, target));
    active.publication.pending = Some(active.publication.working.clone());
    work.waiting_admission = true;
    Ok(work)
}
