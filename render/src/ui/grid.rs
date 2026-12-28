use bytemuck::{Pod, Zeroable, bytes_of};
use cell_graphics::paint_image::ExternalImageId;
use math::{Color32, Rect, Rgba, Vec2};
use wgpu::util::DeviceExt;

use super::external_image::{ExternalImageEncoding, ExternalImageRegistry};
use super::mesh_renderer::UiMeshRenderer;
use super::resources::UiResourceScope;
use crate::core::context::RenderContext;
use crate::core::resource_budget::{
    ConsumerBudgetLimits, ConsumerKind, ConsumerLease, FramePins, ResourceBudgetError,
    ResourceClass, ResourceLease,
};

/// Visual pattern for the 2D workspace grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum UiGridPattern {
    #[default]
    Lines,
    Dots,
}

/// Describes the state required to render the 2D workspace grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiGridState {
    /// Viewport in screen space where the grid should be visible.
    pub viewport: Rect,
    /// Top-left corner of the visible region expressed in canvas space.
    pub view_origin: Vec2,
    /// Scale factor from canvas space to screen space (pixels per unit).
    pub zoom: f32,
    /// Physical pixels per logical UI pixel.
    pub device_scale_factor: f32,
    /// Visual treatment for the workspace background and grid hierarchy.
    pub style: UiGridStyle,
}

impl UiGridState {
    pub fn new(viewport: Rect, view_origin: Vec2, zoom: f32) -> Self {
        Self {
            viewport,
            view_origin,
            zoom,
            device_scale_factor: 1.0,
            style: UiGridStyle::default(),
        }
    }

    pub fn with_style(mut self, style: UiGridStyle) -> Self {
        self.style = style;
        self
    }

    pub fn with_device_scale_factor(mut self, scale_factor: f32) -> Self {
        self.device_scale_factor = scale_factor.max(1.0e-3);
        self
    }
}

/// Colors and hierarchy controls for a 2D workspace grid.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiGridStyle {
    pub background: Color32,
    pub minor_line: Color32,
    pub major_line: Color32,
    pub axis_x: Color32,
    pub axis_y: Color32,
    pub minor_opacity: f32,
    pub major_opacity: f32,
    pub axis_opacity: f32,
    pub major_interval: f32,
    /// 细网格实心中心宽度（单位：像素），其余按 `minor_line_width` 渐变过渡。
    pub minor_line_width: f32,
    /// 细网格总宽度（单位：像素），`minor_line_width` + 羽化带宽度决定整体羽化范围。
    pub minor_line_total_width: f32,
    /// 主网格实心中心宽度（单位：像素），其余按 `major_line_width` 渐变过渡。
    pub major_line_width: f32,
    /// 主网格总宽度（单位：像素）。
    pub major_line_total_width: f32,
    /// 网格绘制模式：线条或点阵。
    pub pattern: UiGridPattern,
}

impl Default for UiGridStyle {
    fn default() -> Self {
        Self {
            background: Color32::from_rgb(15, 19, 24),
            minor_line: Color32::from_rgb(48, 59, 77),
            major_line: Color32::from_rgb(79, 92, 112),
            axis_x: Color32::from_rgb(242, 59, 59),
            axis_y: Color32::from_rgb(36, 209, 82),
            minor_opacity: 0.55,
            major_opacity: 0.85,
            axis_opacity: 1.0,
            major_interval: 5.0,
            minor_line_width: 0.52,
            minor_line_total_width: 0.92,
            major_line_width: 0.72,
            major_line_total_width: 1.42,
            pattern: UiGridPattern::Lines,
        }
    }
}

impl UiGridStyle {
    /// Shared five-division grid for an opaque document or a transparent artboard overlay.
    /// Keep opacity separate: converting a translucent Color32 to Rgba premultiplies its RGB.
    pub fn author_canvas(
        background: Color32,
        minor: Color32,
        major: Color32,
        axis: Color32,
    ) -> Self {
        Self {
            background,
            minor_line: minor.with_alpha(255),
            major_line: major.with_alpha(255),
            axis_x: axis.with_alpha(255),
            axis_y: axis.with_alpha(255),
            minor_opacity: f32::from(minor.a()) / 255.0,
            major_opacity: f32::from(major.a()) / 255.0,
            axis_opacity: f32::from(axis.a()) / 255.0,
            major_interval: 5.0,
            // Integer-aligned lines are sampled half a pixel from either side.
            // Cores below 0.5 leave only a nearly invisible feather at that phase.
            minor_line_width: 0.74,
            minor_line_total_width: 1.15,
            major_line_width: 0.86,
            major_line_total_width: 1.45,
            pattern: UiGridPattern::Lines,
        }
    }

    pub fn with_pattern(mut self, pattern: UiGridPattern) -> Self {
        self.pattern = pattern;
        self
    }

    fn line_widths_px(self, device_scale_factor: f32) -> [f32; 4] {
        // Scale toward logical pixels on HiDPI, without turning hairlines into thick bands.
        let scale = device_scale_factor.clamp(1.0, 2.0).sqrt();
        [
            self.minor_line_width.max(0.0),
            self.minor_line_total_width
                .max(self.minor_line_width)
                .max(0.001),
            self.major_line_width.max(0.0),
            self.major_line_total_width
                .max(self.major_line_width)
                .max(0.001),
        ]
        .map(|width| width * scale)
    }

    fn cache_key(self) -> UiGridStyleKey {
        let rgba = |c: Color32| [c.r(), c.g(), c.b(), c.a()];
        UiGridStyleKey {
            background: rgba(self.background),
            minor_line: rgba(self.minor_line),
            major_line: rgba(self.major_line),
            axis_x: rgba(self.axis_x),
            axis_y: rgba(self.axis_y),
            minor_opacity: self.minor_opacity.to_bits(),
            major_opacity: self.major_opacity.to_bits(),
            axis_opacity: self.axis_opacity.to_bits(),
            major_interval: self.major_interval.to_bits(),
            minor_line_width: self.minor_line_width.to_bits(),
            minor_line_total_width: self.minor_line_total_width.to_bits(),
            major_line_width: self.major_line_width.to_bits(),
            major_line_total_width: self.major_line_total_width.to_bits(),
            pattern: self.pattern,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct UiGridStyleKey {
    background: [u8; 4],
    minor_line: [u8; 4],
    major_line: [u8; 4],
    axis_x: [u8; 4],
    axis_y: [u8; 4],
    minor_opacity: u32,
    major_opacity: u32,
    axis_opacity: u32,
    major_interval: u32,
    minor_line_width: u32,
    minor_line_total_width: u32,
    major_line_width: u32,
    major_line_total_width: u32,
    pattern: UiGridPattern,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GridRenderKey {
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    encoding: ExternalImageEncoding,
    view_origin: [u32; 2],
    zoom: u32,
    dpr: u32,
    style: UiGridStyleKey,
    mesh_key: Option<u64>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GridUniform {
    viewport_min: [f32; 2],
    viewport_size: [f32; 2],
    view_origin: [f32; 2],
    flags: [f32; 2],
    params0: [f32; 4],
    params1: [f32; 4],
    params2: [f32; 4],
    params3: [f32; 4],
    background_color: [f32; 4],
    minor_color: [f32; 4],
    major_color: [f32; 4],
    axis_x_color: [f32; 4],
    axis_y_color: [f32; 4],
}

impl Default for GridUniform {
    fn default() -> Self {
        Self {
            viewport_min: [0.0; 2],
            viewport_size: [0.0; 2],
            view_origin: [0.0; 2],
            flags: [0.0; 2],
            params0: [1.0, 5.0, 1.0, 1.5],
            params1: [0.55, 0.8, 1.0, 0.0],
            params2: [0.52, 0.92, 0.72, 1.42],
            params3: [25.0, 0.8, 1.25, 0.0],
            background_color: color_uniform(Color32::from_rgb(15, 19, 24)),
            minor_color: color_uniform(Color32::from_rgb(48, 59, 77)),
            major_color: color_uniform(Color32::from_rgb(79, 92, 112)),
            axis_x_color: color_uniform(Color32::from_rgb(242, 59, 59)),
            axis_y_color: color_uniform(Color32::from_rgb(36, 209, 82)),
        }
    }
}

/// GPU renderer responsible for drawing the 2D editor grid.
pub struct UiGridRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform_buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
    uniform: GridUniform,
    uploaded_uniform: Option<GridUniform>,
    enabled: bool,
    allocation: ResourceLease,
    scope: UiResourceScope,
}

impl UiGridRenderer {
    pub fn new(ctx: &RenderContext) -> Self {
        let consumer = ctx
            .device_resources()
            .budget()
            .register_consumer(ConsumerKind::Workbench, ConsumerBudgetLimits::default())
            .expect("UI grid consumer");
        Self::with_consumer(ctx, consumer).expect("UI grid allocation")
    }

    pub fn with_consumer(
        ctx: &RenderContext,
        consumer: ConsumerLease,
    ) -> Result<Self, ResourceBudgetError> {
        let scope = UiResourceScope::new(ctx.device_resources().clone(), consumer)?;
        let allocation = scope.allocate(
            ResourceClass::PipelineAuxiliary,
            std::mem::size_of::<GridUniform>() as u64,
        )?;
        let device = ctx.device();
        let format = ctx
            .surface_config()
            .map(|config| config.format)
            .expect("UiGridRenderer requires a configured surface");

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("render.ui.grid.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../shaders/ui_grid.wgsl").into()),
        });

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("render.ui.grid.bind_group_layout"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let uniform = GridUniform::default();
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("render.ui.grid.uniform_buffer"),
            contents: bytes_of(&uniform),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.ui.grid.bind_group"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            }],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("render.ui.grid.pipeline_layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("render.ui.grid.pipeline"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                cull_mode: None,
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        Ok(Self {
            pipeline,
            uniform_buffer,
            bind_group,
            uniform,
            uploaded_uniform: None,
            enabled: false,
            allocation,
            scope,
        })
    }

    pub fn pin_frame(&self, pins: &mut FramePins) -> Result<(), ResourceBudgetError> {
        pins.retain_resource(&self.allocation)
    }

    /// Encode only for an explicitly tagged display-encoded intermediate.
    /// Default false preserves all existing linear/sRGB-attachment grid producers.
    pub fn set_srgb_encoded_output(&mut self, enabled: bool) {
        self.uniform.flags[0] = if enabled { 1.0 } else { 0.0 };
    }

    /// Update the grid parameters based on the current canvas transform.
    pub fn update_state(&mut self, ctx: &RenderContext, state: UiGridState) {
        let viewport = state.viewport;
        let size = viewport.size();
        if size.x <= f32::EPSILON || size.y <= f32::EPSILON {
            self.enabled = false;
            return;
        }

        if !std::sync::Arc::ptr_eq(ctx.device_resources(), &self.scope.domain) {
            return;
        }

        let zoom = state.zoom.max(0.0001);
        let style = state.style;
        let lod = compute_spacing_lod(zoom, state.device_scale_factor, style.major_interval);
        let lod_blend = smoothstep(lod.lod_t);
        let base_minor_opacity = style.minor_opacity.clamp(0.0, 1.0);
        let base_major_opacity = style.major_opacity.clamp(0.0, 1.0);
        let effective_minor_opacity = base_minor_opacity * (1.0 - lod_blend);
        let effective_major_opacity =
            base_major_opacity * (1.0 - lod_blend) + base_minor_opacity * lod_blend;
        let dot_radius_px = (1.15 * state.device_scale_factor.max(1.0)).clamp(1.0, 3.0);

        let mut next = self.uniform;
        next.viewport_min = [viewport.min.x, viewport.min.y];
        next.viewport_size = [size.x, size.y];
        next.view_origin = [state.view_origin.x, state.view_origin.y];
        next.flags[1] = match style.pattern {
            UiGridPattern::Lines => 0.0,
            UiGridPattern::Dots => 1.0,
        };
        next.params0 = [
            lod.minor_spacing,
            lod.major_spacing,
            zoom,
            (1.5 * state.device_scale_factor.max(1.0)).clamp(1.0, 4.0),
        ];
        next.params1 = [
            effective_minor_opacity,
            effective_major_opacity,
            style.axis_opacity.clamp(0.0, 1.0),
            lod_blend,
        ];
        next.params2 = style.line_widths_px(state.device_scale_factor);
        next.params3 = [lod.super_spacing, base_major_opacity, dot_radius_px, 0.0];
        next.background_color = color_uniform(style.background);
        next.minor_color = color_uniform(style.minor_line);
        next.major_color = color_uniform(style.major_line);
        next.axis_x_color = color_uniform(style.axis_x);
        next.axis_y_color = color_uniform(style.axis_y);

        self.uniform = next;
        if self.enabled
            && self
                .uploaded_uniform
                .is_some_and(|prev| bytes_of(&prev) == bytes_of(&next))
        {
            return;
        }

        let domain = self.scope.domain.clone();
        let transaction = domain.allocation_transaction();
        let Ok(mut pins) = transaction.new_upload_frame() else {
            return;
        };
        if pins.retain_resource(&self.allocation).is_err() {
            return;
        }

        ctx.queue()
            .write_buffer(&self.uniform_buffer, 0, bytes_of(&self.uniform));
        let encoder = ctx
            .device()
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("render.ui.grid-uniforms"),
            });
        if transaction.submit_tracked(encoder.finish(), pins).is_err() {
            return;
        }
        self.uploaded_uniform = Some(self.uniform);
        self.enabled = true;
    }

    /// Disable rendering until a new state is provided.
    pub fn clear_state(&mut self) {
        self.enabled = false;
    }

    pub fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if !self.enabled {
            return;
        }
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
}

/// Cached offscreen GPU grid target shared by Blueprint and UI Editor canvases.
/// Skips re-encoding the fullscreen grid pass whenever viewport/transform/style are unchanged.
#[derive(Default)]
pub struct UiGridTarget {
    device: Option<std::sync::Arc<wgpu::Device>>,
    renderer: Option<UiGridRenderer>,
    format: Option<wgpu::TextureFormat>,
    last_static_key: Option<GridRenderKey>,
}

impl UiGridTarget {
    pub fn invalidate(&mut self) {
        self.last_static_key = None;
    }

    /// Encodes the grid (and optional pan mesh) into `image_id`.
    /// Returns `Ok(true)` if a GPU pass was encoded, or `Ok(false)` if the cached texture was reused.
    #[allow(clippy::too_many_arguments)]
    pub fn encode(
        &mut self,
        ctx: &RenderContext<'_>,
        encoder: &mut wgpu::CommandEncoder,
        images: &mut ExternalImageRegistry,
        image_id: ExternalImageId,
        scale_factor: f32,
        bounds: Rect,
        view_origin: Vec2,
        scale: f32,
        style: UiGridStyle,
        mesh: Option<&UiMeshRenderer>,
    ) -> Result<bool, String> {
        self.encode_with_mesh_key(
            ctx,
            encoder,
            images,
            image_id,
            scale_factor,
            bounds,
            view_origin,
            scale,
            style,
            mesh,
            None,
        )
    }

    /// Encodes the grid and optional pan mesh into `image_id`, reusing the cached composite texture
    /// when `mesh_key` and all grid/camera parameters match the previous frame.
    #[allow(clippy::too_many_arguments)]
    pub fn encode_with_mesh_key(
        &mut self,
        ctx: &RenderContext<'_>,
        encoder: &mut wgpu::CommandEncoder,
        images: &mut ExternalImageRegistry,
        image_id: ExternalImageId,
        scale_factor: f32,
        bounds: Rect,
        view_origin: Vec2,
        scale: f32,
        style: UiGridStyle,
        mesh: Option<&UiMeshRenderer>,
        mesh_key: Option<u64>,
    ) -> Result<bool, String> {
        let size = bounds.size();
        if size.x <= 0.0 || size.y <= 0.0 || !scale.is_finite() || scale <= 0.0 {
            return Ok(false);
        }
        let format = ctx
            .surface_config()
            .ok_or("网格需要已配置的绘图表面")?
            .format;
        let device = ctx.shared_device();
        if self
            .device
            .as_ref()
            .is_none_or(|old| !std::sync::Arc::ptr_eq(old, &device))
            || self.format != Some(format)
        {
            self.renderer = Some(UiGridRenderer::new(ctx));
            self.device = Some(device);
            self.format = Some(format);
            self.last_static_key = None;
        }

        let width = (size.x * scale_factor).ceil().max(1.0) as u32;
        let height = (size.y * scale_factor).ceil().max(1.0) as u32;
        let opaque = style.background.a() == 255;
        let encoding = if format.is_srgb() {
            ExternalImageEncoding::LinearPremultiplied
        } else if opaque {
            ExternalImageEncoding::SrgbEncodedOpaque
        } else {
            ExternalImageEncoding::SrgbEncodedPremultiplied
        };

        let (target, reused_target) = match images.get(image_id) {
            Some(target)
                if target.size() == (width, height)
                    && target.format() == format
                    && target.encoding() == encoding =>
            {
                (target.clone(), true)
            }
            _ => (
                images
                    .create_target_with_encoding(image_id, width, height, format, encoding)
                    .map_err(|e| e.to_string())?,
                false,
            ),
        };

        let zoom = scale * scale_factor;
        let effective_mesh_key = if mesh.is_some() { mesh_key } else { None };
        let key = GridRenderKey {
            width,
            height,
            format,
            encoding,
            view_origin: [view_origin.x.to_bits(), view_origin.y.to_bits()],
            zoom: zoom.to_bits(),
            dpr: scale_factor.to_bits(),
            style: style.cache_key(),
            mesh_key: effective_mesh_key,
        };

        let cacheable_composite = mesh.is_none() || effective_mesh_key.is_some();
        if cacheable_composite && reused_target && self.last_static_key == Some(key) {
            return Ok(false);
        }

        let grid = self.renderer.as_mut().ok_or("网格渲染器未初始化")?;
        grid.set_srgb_encoded_output(encoding != ExternalImageEncoding::LinearPremultiplied);
        grid.update_state(
            ctx,
            UiGridState::new(
                Rect::from_min_max(Vec2::ZERO, Vec2::new(width as f32, height as f32)),
                view_origin,
                zoom,
            )
            .with_style(style)
            .with_device_scale_factor(scale_factor),
        );

        if let Some(mesh) = mesh {
            mesh.encode_to_view_with_grid(
                encoder,
                target.view(),
                wgpu::Color::TRANSPARENT,
                Some(grid),
            );
            self.last_static_key = effective_mesh_key.map(|_| key);
            return Ok(true);
        }

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("cell-editor.canvas-grid"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target.view(),
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        grid.draw(&mut pass);
        self.last_static_key = Some(key);
        Ok(true)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct GridLod {
    minor_spacing: f32,
    major_spacing: f32,
    super_spacing: f32,
    lod_t: f32,
}

fn smoothstep(t: f32) -> f32 {
    let x = t.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

fn compute_spacing_lod(zoom: f32, device_scale_factor: f32, major_interval: f32) -> GridLod {
    const TARGET_MINOR_PIXELS: f32 = 24.0;

    let interval = major_interval.max(2.0);
    let target_physical_pixels = TARGET_MINOR_PIXELS * device_scale_factor.max(1.0e-3);
    let mut raw_minor = target_physical_pixels / zoom.max(1.0e-3);
    if !raw_minor.is_finite() || raw_minor <= 0.0 {
        raw_minor = 1.0;
    }

    let log_level = raw_minor.log(interval);
    let level = log_level.floor();
    let lod_t = (log_level - level).clamp(0.0, 1.0);

    let minor = interval.powf(level).max(1.0e-3);
    let major = (minor * interval).max(minor);
    let super_major = (major * interval).max(major);
    GridLod {
        minor_spacing: minor,
        major_spacing: major,
        super_spacing: super_major,
        lod_t,
    }
}

#[cfg(test)]
fn compute_spacing(zoom: f32, device_scale_factor: f32, major_interval: f32) -> (f32, f32) {
    let lod = compute_spacing_lod(zoom, device_scale_factor, major_interval);
    (lod.minor_spacing, lod.major_spacing)
}

fn color_uniform(color: Color32) -> [f32; 4] {
    Rgba::from(color).to_array()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn author_grid_keeps_coverage_at_half_pixel_offsets_and_on_retina() {
        let ink = Color32::from_rgb(57, 63, 74);
        let clear = ink.with_alpha(0);
        let style =
            UiGridStyle::author_canvas(clear, ink.with_alpha(64), ink.with_alpha(132), clear);
        assert_eq!(style.background.a(), 0);
        assert_eq!(style.minor_line, ink);
        assert_eq!(style.major_line, ink);
        assert_eq!(style.axis_opacity, 0.0);
        assert_eq!(style.major_interval, 5.0);
        let standard = style.line_widths_px(1.0);
        let retina = style.line_widths_px(2.0);
        // Mirrors grid_line's solid core falloff at the worst sample phase.
        let coverage = |core: f32| 1.0 - smoothstep((0.5 - 0.55 * core) / (0.45 * core));
        assert!(coverage(standard[0]) >= 0.7);
        assert!(coverage(standard[2]) >= 0.9);
        assert!(retina[0] > standard[0] && retina[2] > standard[2]);
        assert!(retina[0] <= retina[1] && retina[2] <= retina[3]);

        let stronger =
            UiGridStyle::author_canvas(clear, ink.with_alpha(104), ink.with_alpha(168), clear);
        assert_ne!(style.cache_key(), stronger.cache_key());
    }

    #[test]
    fn major_grid_interval_is_configurable() {
        let (minor, major) = compute_spacing(1.0, 1.0, 4.0);
        assert_eq!(major, minor * 4.0);
    }

    #[test]
    fn grid_density_is_stable_across_device_scale_factors() {
        let standard = compute_spacing(1.0, 1.0, 4.0);
        let retina = compute_spacing(2.0, 2.0, 4.0);
        assert_eq!(retina, standard);
    }

    #[test]
    fn continuous_lod_transitions_smoothly_across_band_boundary() {
        // Just inside band k (lod_t -> 1.0) vs just entering band k+1 (lod_t -> 0.0)
        let before = compute_spacing_lod(24.0 / 15.999, 1.0, 4.0);
        let after = compute_spacing_lod(24.0 / 16.001, 1.0, 4.0);
        assert!(before.lod_t > 0.99);
        assert!(after.lod_t < 0.01);
        assert!((before.major_spacing - after.minor_spacing).abs() < 1.0e-3);
        assert!((before.super_spacing - after.major_spacing).abs() < 1.0e-3);
    }

    #[test]
    fn grid_state_keeps_default_style_until_overridden() {
        let state = UiGridState::new(Rect::from_min_max(Vec2::ZERO, Vec2::ZERO), Vec2::ZERO, 1.0);
        assert_eq!(state.style, UiGridStyle::default());
        assert_eq!(state.style.pattern, UiGridPattern::Lines);
    }
}
