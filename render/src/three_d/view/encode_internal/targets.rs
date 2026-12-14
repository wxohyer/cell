//! 视图渲染目标创建与每帧暂存缓冲上传/拷贝辅助函数。

use super::*;

impl StaticSceneRenderer {
    pub(super) fn create_color_target(
        &self,
        width: u32,
        height: u32,
        label: &'static str,
        extra_usage: wgpu::TextureUsages,
        reservation: Reservation,
    ) -> Result<Arc<Charged<HdrTarget>>, StaticRenderError> {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | extra_usage,
            view_formats: &[],
        });
        let hdr_view = texture.create_view(&Default::default());
        let binding = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.hdr.binding"),
            layout: &self.hdr_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&hdr_view),
            }],
        });
        charged((texture, hdr_view, binding, (width, height)), reservation)
    }

    pub(super) fn create_depth_target(
        &self,
        width: u32,
        height: u32,
        label: &'static str,
        usage: wgpu::TextureUsages,
        reservation: Reservation,
    ) -> Result<Arc<Charged<DepthTarget>>, StaticRenderError> {
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage,
            view_formats: &[],
        });
        let depth_view = texture.create_view(&Default::default());
        charged((texture, depth_view, (width, height)), reservation)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn stage_frame_upload(
        &self,
        cached: Option<Arc<Charged<wgpu::Buffer>>>,
        recycle: bool,
        packed: &[u8],
        base_upload_bytes: u64,
        upload_alloc_bytes: u64,
        upload_reservation: Option<Reservation>,
    ) -> Result<Arc<Charged<wgpu::Buffer>>, StaticRenderError> {
        if let Some(upload) = cached {
            upload
                .slice(..base_upload_bytes)
                .get_mapped_range_mut()
                .map_err(|_| StaticRenderError::Unsupported("mapped frame upload"))?
                .copy_from_slice(packed);
            upload.unmap();
            return Ok(upload);
        }
        let usage = if recycle {
            wgpu::BufferUsages::MAP_WRITE
        } else {
            wgpu::BufferUsages::VERTEX
        };
        let reservation = upload_reservation
            .ok_or(StaticRenderError::Missing("fresh staging buffer admission"))?;
        let buffer = if upload_alloc_bytes > base_upload_bytes {
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("render.three_d.view.frame-upload"),
                size: upload_alloc_bytes,
                usage: wgpu::BufferUsages::COPY_SRC | usage,
                mapped_at_creation: true,
            });
            buf.slice(..base_upload_bytes)
                .get_mapped_range_mut()
                .map_err(|_| StaticRenderError::Unsupported("mapped fresh frame upload"))?
                .copy_from_slice(packed);
            buf.unmap();
            buf
        } else {
            self.device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("render.three_d.view.frame-upload"),
                    contents: packed,
                    usage: wgpu::BufferUsages::COPY_SRC | usage,
                })
        };
        charged(buffer, reservation)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn copy_frame_uploads(
        encoder: &mut wgpu::CommandEncoder,
        view: &StaticSceneView,
        upload: &Charged<wgpu::Buffer>,
        shadow_upload: Option<&Arc<Charged<wgpu::Buffer>>>,
        line_bytes: u64,
        gizmo_bytes: u64,
        environment_bytes: u64,
        instance_bytes: u64,
    ) -> Result<(), StaticRenderError> {
        if let Some(shadow_buf) = shadow_upload {
            let target = view
                .shadow
                .as_ref()
                .ok_or(StaticRenderError::Missing("shadow target"))?;
            encoder.copy_buffer_to_buffer(&shadow_buf.value, 0, &target.camera, 0, CAMERA_BYTES);
            encoder.copy_buffer_to_buffer(
                &shadow_buf.value,
                CAMERA_BYTES,
                &target.uniform,
                0,
                super::super::shadow::SHADOW_UNIFORM_BYTES,
            );
        }
        encoder.copy_buffer_to_buffer(&upload.value, 0, &view.uniform.value, 0, CAMERA_BYTES);
        if gizmo_bytes > 0 {
            let gizmo_dst = &view
                .gizmo_vertices
                .as_ref()
                .ok_or(StaticRenderError::Missing("gizmo vertices"))?
                .value;
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes,
                gizmo_dst,
                0,
                gizmo_bytes,
            );
        }
        if environment_bytes > 0 {
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes + gizmo_bytes,
                &view.environment_uniform.value,
                0,
                environment_bytes,
            );
        }
        if instance_bytes > 0 {
            let instances_dst = &view
                .instances
                .as_ref()
                .ok_or(StaticRenderError::Missing("instance buffer"))?
                .value;
            encoder.copy_buffer_to_buffer(
                &upload.value,
                CAMERA_BYTES + line_bytes + gizmo_bytes + environment_bytes,
                instances_dst,
                0,
                instance_bytes,
            );
        }
        Ok(())
    }
}
