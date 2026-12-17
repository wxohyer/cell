//! Bounded, deterministic HDR studio image based lighting. No resource or project IO.
use super::StaticRenderError;
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

/// Worker-side preparation limits, separate from per-view color targets and device residency.
#[derive(Clone, Copy, Debug)]
pub struct EnvironmentPrepareLimits {
    pub max_dimension: u32,
    pub max_pixels: u64,
    pub max_source_bytes: u64,
    pub max_packed_bytes: u64,
}
impl Default for EnvironmentPrepareLimits {
    fn default() -> Self {
        Self {
            max_dimension: 8192,
            max_pixels: 4_194_304,
            max_source_bytes: 48 * 1024 * 1024,
            max_packed_bytes: IMAGE_BYTES,
        }
    }
}

/// Immutable linear Rec.709 equirectangular environment, convolved before GPU admission.
/// No source IO or caller-supplied identity. The digest includes dimensions and every RGB bit.
/// The fixed profile is 64px/7 radiance mips, 16px diffuse, 64 samples per texel.
pub struct PreparedEnvironment {
    digest: [u8; 32],
    images: StudioImages,
    source_bytes: u64,
    backdrop: Option<BackdropPixels>,
    dominant_visibility: Option<[f32; 4]>,
}
impl std::fmt::Debug for PreparedEnvironment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreparedEnvironment")
            .field("digest", &self.digest)
            .field("source_bytes", &self.source_bytes)
            .field("packed_bytes", &self.packed_bytes())
            .finish()
    }
}
impl PreparedEnvironment {
    /// Fixed profile output and Arc header, before any cube allocation. Source
    /// RGB remains borrowed; convolution has no input-sized temporary arrays.
    pub fn managed_peak_bytes() -> usize {
        std::mem::size_of::<Self>()
            + 2 * std::mem::size_of::<usize>()
            + LEVELS as usize * std::mem::size_of::<Vec<u16>>()
            + IMAGE_BYTES as usize
    }
    /// Direct Rust value/vector capacities, excluding Arc and allocator headers.
    pub fn retained_layout_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.images.radiance.capacity() * std::mem::size_of::<Vec<u16>>()
            + self
                .images
                .radiance
                .iter()
                .map(|v| v.capacity() * 2)
                .sum::<usize>()
            + self.images.diffuse.capacity() * 2
            + self.backdrop.as_ref().map_or(0, |b| b.rgba.capacity() * 2)
    }
    /// Cancellation is checked before allocation, while validating/hashing, and at every cube row.
    /// Source remains borrowed; only packed output is retained. A failed candidate is discarded.
    pub fn prepare(
        width: u32,
        height: u32,
        rgb: &[[f32; 3]],
        limits: EnvironmentPrepareLimits,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, StaticRenderError> {
        let check = || {
            if cancelled() {
                Err(StaticRenderError::Cancelled)
            } else {
                Ok(())
            }
        };
        check()?;
        let count = u64::from(width) * u64::from(height);
        let source_bytes = count
            .checked_mul(12)
            .ok_or(StaticRenderError::Budget("environment source"))?;
        if width == 0
            || height == 0
            || width > limits.max_dimension
            || height > limits.max_dimension
            || count > limits.max_pixels
            || source_bytes > limits.max_source_bytes
            || IMAGE_BYTES > limits.max_packed_bytes
        {
            return Err(StaticRenderError::Budget("environment preparation"));
        }
        if count != rgb.len() as u64 {
            return Err(StaticRenderError::Missing("environment RGB dimensions"));
        }
        let mut hash = Sha256::new();
        hash.update(b"cell.static.equirect.rgb32.v1");
        hash.update(width.to_le_bytes());
        hash.update(height.to_le_bytes());
        for (index, pixel) in rgb.iter().enumerate() {
            if index % 1024 == 0 {
                check()?;
            }
            for value in pixel {
                if !value.is_finite() || *value < 0. {
                    return Err(StaticRenderError::NonFinite);
                }
                // Keep the existing half-float prefilter's proven finite range. Do not silently
                // clamp HDR highlights, or accept a source that becomes Infinity in RGBA16F.
                if *value > 60000. {
                    return Err(StaticRenderError::Unsupported(
                        "environment radiance exceeds finite half-float preview range (60000)",
                    ));
                }
                hash.update(value.to_bits().to_le_bytes());
            }
        }
        let sample = |n: V| equirectangular(width, height, rgb, n);
        let mut radiance = Vec::with_capacity(LEVELS as usize);
        for level in 0..LEVELS {
            let roughness = level as f32 / (LEVELS - 1) as f32;
            radiance.push(cube_cancelled(
                EDGE >> level,
                |n| {
                    if level == 0 {
                        sample(n)
                    } else {
                        convolve(n, roughness, false, sample)
                    }
                },
                cancelled,
            )?);
        }
        let diffuse = cube_cancelled(DIFFUSE_EDGE, |n| convolve(n, 1., true, sample), cancelled)?;
        check()?;
        Ok(Self {
            digest: hash.finalize().into(),
            images: StudioImages { radiance, diffuse },
            source_bytes,
            backdrop: None,
            dominant_visibility: dominant_visibility(sample),
        })
    }
    /// Attach camera-visible equirectangular pixels without changing the IBL convolved above.
    /// The distinct key shares identical complete payloads but never aliases a lower-res backdrop.
    pub fn with_backdrop(
        mut self,
        width: u32,
        height: u32,
        rgb: &[[f32; 3]],
        cancelled: &dyn Fn() -> bool,
    ) -> Result<Self, StaticRenderError> {
        let count = u64::from(width) * u64::from(height);
        if width == 0 || height == 0 || width.max(height) > 2048 || count != rgb.len() as u64 {
            return Err(StaticRenderError::Budget("environment backdrop dimensions"));
        }
        if cancelled() {
            return Err(StaticRenderError::Cancelled);
        }
        let mut rgba = Vec::with_capacity(rgb.len() * 4);
        let mut hash = Sha256::new();
        hash.update(b"cell.env.visible.rgba16.v1");
        hash.update(self.digest);
        hash.update(width.to_le_bytes());
        hash.update(height.to_le_bytes());
        for (i, c) in rgb.iter().enumerate() {
            if i % 2048 == 0 && cancelled() {
                return Err(StaticRenderError::Cancelled);
            }
            if c.iter()
                .any(|v| !v.is_finite() || !(0. ..=60000.).contains(v))
            {
                return Err(StaticRenderError::Unsupported(
                    "environment backdrop radiance outside finite HDR preview range",
                ));
            }
            let packed = [
                linear_half(c[0]),
                linear_half(c[1]),
                linear_half(c[2]),
                0x3c00,
            ];
            for v in packed {
                hash.update(v.to_le_bytes());
            }
            rgba.extend(packed);
        }
        self.digest = hash.finalize().into();
        self.backdrop = Some(BackdropPixels {
            width,
            height,
            rgba,
        });
        Ok(self)
    }
    pub fn backdrop_size(&self) -> Option<(u32, u32)> {
        self.backdrop.as_ref().map(|b| (b.width, b.height))
    }
    pub(super) fn dominant_visibility(&self) -> Option<[f32; 4]> {
        self.dominant_visibility
    }
    pub fn digest(&self) -> [u8; 32] {
        self.digest
    }
    pub fn packed_bytes(&self) -> u64 {
        IMAGE_BYTES
            + self
                .backdrop
                .as_ref()
                .map_or(0, |b| b.rgba.len() as u64 * 2)
    }
    pub fn source_bytes(&self) -> u64 {
        self.source_bytes
    }
    pub(super) fn key(&self) -> crate::core::resource_budget::PhysicalKey {
        let mut representation = [0; 32];
        let tag = b"cell.env.cube64.diff16.s64.v1";
        representation[..tag.len()].copy_from_slice(tag);
        crate::core::resource_budget::PhysicalKey {
            digest: self.digest,
            representation,
        }
    }
}

fn equirectangular(width: u32, height: u32, rgb: &[[f32; 3]], n: V) -> V {
    // Same world direction convention as the path tracer: atan2(z,x), +Y at image top.
    let x = (n[2].atan2(n[0]) / std::f32::consts::TAU + 0.5) * width as f32 - 0.5;
    let y = ((n[0] * n[0] + n[2] * n[2]).sqrt().atan2(n[1]) / std::f32::consts::PI) * height as f32
        - 0.5;
    let ix = x.floor() as i64;
    let iy = y.floor() as i64;
    let fx = x - x.floor();
    let fy = y - y.floor();
    let pixel = |x: i64, y: i64| {
        rgb[(y.clamp(0, i64::from(height) - 1) as u32 * width
            + x.rem_euclid(i64::from(width)) as u32) as usize]
    };
    let a = pixel(ix, iy);
    let b = pixel(ix + 1, iy);
    let c = pixel(ix, iy + 1);
    let d = pixel(ix + 1, iy + 1);
    std::array::from_fn(|i| {
        (a[i] * (1. - fx) + b[i] * fx) * (1. - fy) + (c[i] * (1. - fx) + d[i] * fx) * fy
    })
}
fn cube_cancelled(
    edge: u32,
    sample: impl Fn(V) -> V,
    cancelled: &dyn Fn() -> bool,
) -> Result<Vec<u16>, StaticRenderError> {
    let mut pixels = Vec::with_capacity((edge * edge * 6 * 4) as usize);
    for face in 0..6 {
        for y in 0..edge {
            if cancelled() {
                return Err(StaticRenderError::Cancelled);
            }
            for x in 0..edge {
                let n = direction(
                    face,
                    2. * (x as f32 + 0.5) / edge as f32 - 1.,
                    2. * (y as f32 + 0.5) / edge as f32 - 1.,
                );
                pixels.extend(sample(n).map(linear_half));
                pixels.push(0x3c00);
            }
        }
    }
    Ok(pixels)
}

// Round finite nonnegative values to nearest-even, including half subnormals. External HDR
// may contain meaningful radiance below the built-in studio's minimum normal brightness.
fn linear_half(value: f32) -> u16 {
    let bits = value.to_bits();
    let exponent = ((bits >> 23) & 0xff) as i32 - 127;
    if exponent < -25 {
        return 0;
    }
    if exponent < -14 {
        let mantissa = (bits & 0x7fffff) | 0x800000;
        let shift = (13 + (-14 - exponent)) as u32;
        let rounded = (mantissa + ((1u32 << (shift - 1)) - 1) + ((mantissa >> shift) & 1)) >> shift;
        return rounded as u16;
    }
    (((bits + 0xfff + ((bits >> 13) & 1)) >> 13) - (112 << 10)) as u16
}

/// View-only lighting. The same Y rotation and intensity drive reflection and background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StudioEnvironment {
    pub intensity: f32,
    pub rotation_radians: f32,
    pub background: bool,
}
impl Default for StudioEnvironment {
    fn default() -> Self {
        Self {
            intensity: 1.,
            rotation_radians: 0.,
            background: false,
        }
    }
}
impl StudioEnvironment {
    pub(super) fn validate(self) -> Result<(), StaticRenderError> {
        if !self.intensity.is_finite()
            || !(0. ..=16.).contains(&self.intensity)
            || !self.rotation_radians.is_finite()
        {
            return Err(StaticRenderError::NonFinite);
        }
        Ok(())
    }
    pub(super) fn uniform(self) -> [f32; 4] {
        let (sin, cos) = self
            .rotation_radians
            .rem_euclid(std::f32::consts::TAU)
            .sin_cos();
        [self.intensity, cos, sin, 1.]
    }
}

const EDGE: u32 = 64;
const LEVELS: u32 = 7;
const DIFFUSE_EDGE: u32 = 16;
const SAMPLES: u32 = 64;
pub(super) const IMAGE_BYTES: u64 = 274_416;
static IMAGES: OnceLock<StudioImages> = OnceLock::new();
/// CPU convolution is deliberately outside the device allocation and shared-pool mutexes.
pub(super) fn prepare_images() {
    IMAGES.get_or_init(StudioImages::generate);
}

struct BackdropPixels {
    width: u32,
    height: u32,
    rgba: Vec<u16>,
}

pub(super) struct StudioTextures {
    _backdrop: Option<wgpu::Texture>,
    backdrop: wgpu::TextureView,
    backdrop_sampler: wgpu::Sampler,
    _radiance: wgpu::Texture,
    _diffuse: wgpu::Texture,
    radiance: wgpu::TextureView,
    diffuse: wgpu::TextureView,
    sampler: wgpu::Sampler,
}
impl StudioTextures {
    pub(super) fn new(device: &wgpu::Device, queue: &wgpu::Queue, enabled: bool) -> Self {
        // The CPU convolution is independent of the GPU, model, camera and project. Retain only
        // packed half-float texels once per process; each device uploads at most one copy through the shared auxiliary pool.
        let black = StudioImages {
            radiance: vec![vec![0; 6 * 4]],
            diffuse: vec![0; 6 * 4],
        };
        let images = if enabled {
            IMAGES.get_or_init(StudioImages::generate)
        } else {
            &black
        };
        Self::upload(
            device,
            queue,
            if enabled { EDGE } else { 1 },
            if enabled { DIFFUSE_EDGE } else { 1 },
            images,
            None,
        )
    }
    fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        edge: u32,
        diffuse_edge: u32,
        images: &StudioImages,
        backdrop_pixels: Option<&BackdropPixels>,
    ) -> Self {
        let upload = |edge, mips: &[Vec<u16>]| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.studio.hdr-cube"),
                size: wgpu::Extent3d {
                    width: edge,
                    height: edge,
                    depth_or_array_layers: 6,
                },
                mip_level_count: mips.len() as u32,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            for (level, pixels) in mips.iter().enumerate() {
                let size = (edge >> level).max(1);
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: &texture,
                        mip_level: level as u32,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    bytemuck::cast_slice(pixels),
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(size * 8),
                        rows_per_image: Some(size),
                    },
                    wgpu::Extent3d {
                        width: size,
                        height: size,
                        depth_or_array_layers: 6,
                    },
                );
            }
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::Cube),
                ..Default::default()
            });
            (texture, view)
        };
        let (_radiance, radiance) = upload(edge, &images.radiance);
        let (_diffuse, diffuse) = upload(diffuse_edge, std::slice::from_ref(&images.diffuse));
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.three_d.studio.trilinear"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let _backdrop = backdrop_pixels.map(|pixels| {
            let size = wgpu::Extent3d {
                width: pixels.width,
                height: pixels.height,
                depth_or_array_layers: 1,
            };
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("render.three_d.studio.visible-panorama"),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba16Float,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            queue.write_texture(
                texture.as_image_copy(),
                bytemuck::cast_slice(&pixels.rgba),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(size.width * 8),
                    rows_per_image: Some(size.height),
                },
                size,
            );
            texture
        });
        let backdrop = if let Some(texture) = &_backdrop {
            texture.create_view(&Default::default())
        } else {
            // Bind a compatible 2D view with no additional allocation. Unused by the legacy path.
            _radiance.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                mip_level_count: Some(1),
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        let backdrop_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("render.three_d.studio.visible-panorama-sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self {
            _backdrop,
            backdrop,
            backdrop_sampler,
            _radiance,
            _diffuse,
            radiance,
            diffuse,
            sampler,
        }
    }
    pub(super) fn binding(
        &self,
        device: &wgpu::Device,
        layout: &wgpu::BindGroupLayout,
        uniform: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.three_d.view.camera-studio"),
            layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.radiance),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.diffuse),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.backdrop),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::Sampler(&self.backdrop_sampler),
                },
            ],
        })
    }
}

pub(super) fn layout_entries() -> [wgpu::BindGroupLayoutEntry; 5] {
    let texture = |binding| wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::Cube,
            multisampled: false,
        },
        count: None,
    };
    [
        texture(1),
        texture(2),
        wgpu::BindGroupLayoutEntry {
            binding: 3,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 4,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        },
        wgpu::BindGroupLayoutEntry {
            binding: 5,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        },
    ]
}

pub(super) fn background_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("render.three_d.studio.background"),
        source: wgpu::ShaderSource::Wgsl(
            format!(
                "{}\n{}\n{}",
                include_str!("view_types.wgsl"),
                include_str!("grounded_background.wgsl"),
                include_str!("studio_environment.wgsl")
            )
            .into(),
        ),
    });
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("render.three_d.studio.background-layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("render.three_d.studio.background"),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: wgpu::TextureFormat::Rgba16Float,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        primitive: Default::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth32Float,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Always),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    })
}

pub(super) struct StudioImages {
    radiance: Vec<Vec<u16>>,
    diffuse: Vec<u16>,
}
impl StudioTextures {
    pub(super) fn from_prepared(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        prepared: &PreparedEnvironment,
    ) -> Self {
        Self::upload(
            device,
            queue,
            EDGE,
            DIFFUSE_EDGE,
            &prepared.images,
            prepared.backdrop.as_ref(),
        )
    }
}
impl StudioImages {
    fn generate() -> Self {
        let radiance = (0..LEVELS)
            .map(|level| {
                let roughness = level as f32 / (LEVELS - 1) as f32;
                cube(EDGE >> level, |n| {
                    if level == 0 {
                        studio(n)
                    } else {
                        convolve(n, roughness, false, studio)
                    }
                })
            })
            .collect();
        let diffuse = cube(DIFFUSE_EDGE, |n| convolve(n, 1., true, studio));
        Self { radiance, diffuse }
    }
}
type V = [f32; 3];

/// A bounded first spherical moment estimates the direction of dominant
/// environment energy. Uniform/dark maps have no meaningful single direction.
fn dominant_visibility(sample: impl Fn(V) -> V) -> Option<[f32; 4]> {
    let mut energy = 0.;
    let mut moment = [0.; 3];
    for y in 0..32 {
        let up = 1. - 2. * (y as f32 + 0.5) / 32.;
        let ring = (1. - up * up).sqrt();
        for x in 0..64 {
            let (s, c) = ((x as f32 + 0.5) * std::f32::consts::TAU / 64.).sin_cos();
            let n = [ring * c, up, ring * s];
            let w = dot(sample(n), [0.2126, 0.7152, 0.0722]);
            energy += w;
            for axis in 0..3 {
                moment[axis] += n[axis] * w;
            }
        }
    }
    let length = dot(moment, moment).sqrt();
    if energy < 1e-4 || length < 0.08 * energy {
        return None;
    }
    let [x, y, z] = moment.map(|v| v / length);
    let strength = (1.1 * length / energy).clamp(0., 0.65);
    Some([x, y, z, strength])
}

pub(super) fn studio_dominant_visibility() -> Option<[f32; 4]> {
    static VALUE: std::sync::OnceLock<Option<[f32; 4]>> = std::sync::OnceLock::new();
    *VALUE.get_or_init(|| dominant_visibility(studio))
}

#[cfg(test)]
mod visibility_tests {
    use super::*;

    #[test]
    fn dominant_environment_visibility_rejects_uniform_maps_and_tracks_direction() {
        assert_eq!(dominant_visibility(|_| [0.7; 3]), None);
        assert_eq!(dominant_visibility(|_| [0.; 3]), None);
        let [x, y, z, strength] = dominant_visibility(|n| [n[2].max(0.).powi(8); 3]).unwrap();
        assert!(x.abs() < 0.001 && y.abs() < 0.001 && z > 0.999);
        assert!(strength > 0. && strength <= 0.65);
    }
}

fn dot(a: V, b: V) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn unit(v: V) -> V {
    let inv = 1. / dot(v, v).sqrt();
    v.map(|x| x * inv)
}
fn direction(face: u32, u: f32, v: f32) -> V {
    unit(match face {
        0 => [1., -v, -u],
        1 => [-1., -v, u],
        2 => [u, 1., v],
        3 => [u, -1., -v],
        4 => [u, -v, 1.],
        _ => [-u, -v, -1.],
    })
}
fn cube(edge: u32, sample: impl Fn(V) -> V) -> Vec<u16> {
    let mut pixels = Vec::with_capacity((edge * edge * 6 * 4) as usize);
    for face in 0..6 {
        for y in 0..edge {
            for x in 0..edge {
                let n = direction(
                    face,
                    2. * (x as f32 + 0.5) / edge as f32 - 1.,
                    2. * (y as f32 + 0.5) / edge as f32 - 1.,
                );
                pixels.extend(sample(n).map(positive_half));
                pixels.push(0x3c00);
            }
        }
    }
    pixels
}
// All studio texels are bounded, nonnegative normal half floats. This small conversion avoids
// a new dependency; underflow is black, and the 60000 ceiling keeps the half exponent finite.
fn positive_half(value: f32) -> u16 {
    if value < 0.000_061_035_156 {
        return 0;
    }
    (((value.min(60000.).to_bits() + 0x1000) >> 13) - (112 << 10)) as u16
}
fn studio(n: V) -> V {
    let mut value = [
        0.055 + n[1].max(0.) * 0.12,
        0.06 + n[1].max(0.) * 0.13,
        0.075 + n[1].max(0.) * 0.16,
    ];
    // Finite rectangular emitters at infinity: broad warm key, tall cool fill and ceiling panel.
    for (center, width, height, color) in [
        ([0.45, 0.55, 0.705], 0.32, 0.46, [9., 8.1, 6.9]),
        ([-0.8, 0.15, 0.58], 0.16, 0.65, [3.2, 4.0, 5.5]),
        ([0.1, 0.95, -0.3], 0.58, 0.30, [3.5, 3.7, 4.0]),
    ] {
        let center = unit(center);
        let facing = dot(n, center);
        if facing <= 0. {
            continue;
        }
        let right = unit(cross([0., 1., 0.], center));
        let up = cross(center, right);
        let horizontal = (dot(n, right) / facing / width).abs();
        let vertical = (dot(n, up) / facing / height).abs();
        let edge = ((1. - horizontal.max(vertical)) / 0.12).clamp(0., 1.);
        let weight = edge * edge * (3. - 2. * edge);
        for c in 0..3 {
            value[c] += color[c] * weight;
        }
    }
    value
}
fn convolve(n: V, roughness: f32, diffuse: bool, sample: impl Fn(V) -> V) -> V {
    let tangent = unit(cross(
        if n[2].abs() < 0.999 {
            [0., 0., 1.]
        } else {
            [1., 0., 0.]
        },
        n,
    ));
    let bitangent = cross(n, tangent);
    let mut sum = [0.; 3];
    let mut weight_sum = 0.;
    let a2 = roughness.powi(4);
    for index in 0..SAMPLES {
        let x = index as f32 / SAMPLES as f32;
        let y = index.reverse_bits() as f32 * 2.3283064e-10;
        let cos_theta = if diffuse {
            (1. - y).sqrt()
        } else {
            ((1. - y) / (1. + (a2 - 1.) * y)).sqrt()
        };
        let sin_theta = (1. - cos_theta * cos_theta).max(0.).sqrt();
        let (sin_phi, cos_phi) = (std::f32::consts::TAU * x).sin_cos();
        let h = std::array::from_fn(|i| {
            tangent[i] * cos_phi * sin_theta + bitangent[i] * sin_phi * sin_theta + n[i] * cos_theta
        });
        let l = if diffuse {
            h
        } else {
            std::array::from_fn(|i| 2. * cos_theta * h[i] - n[i])
        };
        let weight = if diffuse { 1. } else { dot(n, l).max(0.) };
        if weight > 0. {
            let color = sample(l);
            for i in 0..3 {
                sum[i] += color[i] * weight;
            }
            weight_sum += weight;
        }
    }
    sum.map(|v| v / weight_sum.max(1e-6))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn external_environment_constant_hdr_is_bounded_and_content_keyed() {
        let prepare = |color| {
            PreparedEnvironment::prepare(4, 2, &[color; 8], Default::default(), &|| false).unwrap()
        };
        let a = prepare([2., 3., 4.]);
        let b = prepare([2., 3., 4.]);
        assert_eq!(a.key(), b.key());
        assert_ne!(a.key(), prepare([2., 3., 5.]).key());
        assert_eq!(a.source_bytes(), 96);
        assert_eq!(a.packed_bytes(), IMAGE_BYTES);
        for pixels in a
            .images
            .radiance
            .iter()
            .chain(std::iter::once(&a.images.diffuse))
        {
            for pixel in pixels.as_chunks::<4>().0 {
                assert_eq!(pixel, &[0x4000, 0x4200, 0x4400, 0x3c00]);
            }
        }
    }
    #[test]
    fn external_environment_preserves_half_subnormal_radiance() {
        let image =
            PreparedEnvironment::prepare(1, 1, &[[1e-5, 1e-6, 6e-8]], Default::default(), &|| {
                false
            })
            .unwrap();
        for pixels in image
            .images
            .radiance
            .iter()
            .chain(std::iter::once(&image.images.diffuse))
        {
            for pixel in pixels.as_chunks::<4>().0 {
                assert_eq!(pixel, &[0x00a8, 0x0011, 0x0001, 0x3c00]);
            }
        }
        assert_eq!(linear_half(0.), 0);
        assert_eq!(linear_half(2f32.powi(-25)), 0); // ties to even
        assert_eq!(linear_half(3. * 2f32.powi(-25)), 2);
        assert_eq!(linear_half(2f32.powi(-14)), 0x0400);
        assert_eq!(linear_half(65504.), 0x7bff);
    }
    #[test]
    fn external_environment_preflight_and_mid_convolution_cancellation() {
        let prepare = |width, rgb: &[[f32; 3]], limits| {
            PreparedEnvironment::prepare(width, 1, rgb, limits, &|| false)
        };
        assert!(matches!(
            prepare(0, &[], Default::default()),
            Err(StaticRenderError::Budget(_))
        ));
        assert!(matches!(
            prepare(2, &[[1.; 3]], Default::default()),
            Err(StaticRenderError::Missing(_))
        ));
        assert!(matches!(
            prepare(
                1,
                &[[1.; 3]],
                EnvironmentPrepareLimits {
                    max_packed_bytes: IMAGE_BYTES - 1,
                    ..Default::default()
                }
            ),
            Err(StaticRenderError::Budget(_))
        ));
        for value in [-1., f32::NAN, f32::INFINITY] {
            assert!(matches!(
                prepare(1, &[[value; 3]], Default::default()),
                Err(StaticRenderError::NonFinite)
            ));
        }
        assert!(matches!(
            prepare(1, &[[60001.; 3]], Default::default()),
            Err(StaticRenderError::Unsupported(_))
        ));
        let checks = std::cell::Cell::new(0);
        assert!(matches!(
            PreparedEnvironment::prepare(1, 1, &[[1.; 3]], Default::default(), &|| {
                checks.set(checks.get() + 1);
                checks.get() > 12
            }),
            Err(StaticRenderError::Cancelled)
        ));
        assert_eq!(checks.get(), 13);
    }
    #[test]
    fn equirectangular_sampling_has_trace_orientation_wrap_and_pole_clamp() {
        let rgb = [
            [1., 0., 0.],
            [2., 0., 0.],
            [3., 0., 0.],
            [4., 0., 0.],
            [10., 0., 0.],
            [20., 0., 0.],
            [30., 0., 0.],
            [40., 0., 0.],
        ];
        assert_eq!(equirectangular(4, 2, &rgb, [0., 1., 0.]), [2.5, 0., 0.]);
        assert_eq!(equirectangular(4, 2, &rgb, [0., -1., 0.]), [25., 0., 0.]);
        let a = equirectangular(4, 2, &rgb, [-1., 0., 0.]);
        let b = equirectangular(4, 2, &rgb, [-1., 0., -0.]);
        assert!((a[0] - b[0]).abs() < 1e-5);
        assert_eq!(a, [13.75, 0., 0.]);
    }
    #[test]
    fn studio_convolution_preserves_constant_radiance_and_hdr_bounds() {
        for n in [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.], unit([1., 2., 3.])] {
            for roughness in [0.05, 0.5, 1.] {
                for diffuse in [false, true] {
                    let color = convolve(n, roughness, diffuse, |_| [2., 3., 4.]);
                    for (actual, expected) in color.into_iter().zip([2., 3., 4.]) {
                        assert!((actual - expected).abs() < 1e-5);
                    }
                }
            }
        }
        let images = StudioImages::generate();
        assert_eq!(
            (images.radiance.iter().map(Vec::len).sum::<usize>() + images.diffuse.len()) as u64 * 2,
            IMAGE_BYTES
        );
        assert!(
            images.radiance[0].iter().any(|value| *value > 0x3c00),
            "HDR must retain radiance above one"
        );
        assert!(
            images
                .radiance
                .iter()
                .flatten()
                .chain(images.diffuse.iter())
                .all(|value| *value < 0x7c00)
        );
        assert_eq!(positive_half(0.), 0);
        assert_eq!(positive_half(1.), 0x3c00);
        assert_eq!(positive_half(2.), 0x4000);
    }
    #[test]
    fn studio_settings_reject_nonfinite_and_unbounded_intensity() {
        for intensity in [-1., 16.1, f32::INFINITY, f32::NAN] {
            assert!(
                StudioEnvironment {
                    intensity,
                    ..Default::default()
                }
                .validate()
                .is_err()
            );
        }
        assert!(
            StudioEnvironment {
                rotation_radians: f32::NAN,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            StudioEnvironment {
                intensity: 0.,
                rotation_radians: f32::MAX,
                background: true
            }
            .uniform()
            .iter()
            .all(|v| v.is_finite())
        );
    }
}
