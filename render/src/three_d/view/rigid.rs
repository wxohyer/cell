//! Order-preserving model pages. Geometry is immutable; every encode copies the
//! current camera-relative instance records from the normal frame upload.
use super::*;
use crate::core::frame_resources::FrameResourceBudget;
use std::ops::Range;

// One skin binding holds 256 mat4 values. Each rigid transform uses seven vec4s.
const PALETTE_BYTES: u64 = 256 * 64;
const STRIDE: u64 = size_of::<Instance>() as u64;
const PAGE_DRAWS: usize = (PALETTE_BYTES / STRIDE) as usize;
const _: () = assert!(STRIDE == 112);
const PAGE_BYTES: u64 = 2 << 20;
const CACHE_BYTES: u64 = 32 << 20;

pub(super) struct Page {
    start: u32,
    keys: Vec<(PhysicalKey, PhysicalKey)>,
    ranges: Vec<Range<u32>>,
    pub index_count: u32,
    pub color: Vec<Run>,
    commands: Option<Commands>,
    buffer: Arc<Charged<wgpu::Buffer>>,
    selectors: u64,
    indices: u64,
    binding: wgpu::BindGroup,
    palette: Arc<Charged<wgpu::Buffer>>,
}

impl Page {
    pub(super) fn leases(&self) -> [&ResourceLease; 2] {
        [&self.buffer.lease, &self.palette.lease]
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Run {
    pub batch: usize,
    pub indices: Range<u32>,
}
impl Page {
    pub fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_bind_group(2, &self.binding, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..self.selectors));
        pass.set_vertex_buffer(2, self.buffer.slice(self.selectors..self.indices));
        pass.set_index_buffer(self.buffer.slice(self.indices..), wgpu::IndexFormat::Uint32);
    }

    pub fn len(&self) -> usize {
        self.keys.len()
    }
}

// Geometry, its selector buffer and its transform binding are immutable within a
// page. Pose uploads only change buffer contents, never the recorded commands.
struct Commands {
    bundle: wgpu::RenderBundle,
    runs: Vec<Run>,
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::BindGroup,
    shadow: Option<wgpu::BindGroup>,
    // A bundle references all of its material bindings. Retain their budget
    // leases even when a replacement snapshot is committed before the next draw.
    _materials: Vec<Arc<super::super::scene::Material>>,
}

impl StaticSceneView {
    // Release commands before dropping a referenced view target or HDR lease.
    // Geometry remains reusable when the lighting or the shadow map changes.
    pub(in crate::three_d) fn invalidate_rigid_commands(&mut self) {
        for page in &mut self.rigid_pages {
            page.commands = None;
        }
    }
}

impl Page {
    #[allow(clippy::too_many_arguments)]
    pub fn draw_color(
        &mut self,
        renderer: &StaticSceneRenderer,
        pass: &mut wgpu::RenderPass<'_>,
        batches: &[Batch],
        pipeline: &wgpu::RenderPipeline,
        camera: &wgpu::BindGroup,
        shadow: Option<&wgpu::BindGroup>,
        instances: &wgpu::Buffer,
    ) -> bool {
        if let Some(c) = &self.commands
            && c.runs == self.color
            && c.pipeline == *pipeline
            && c.camera == *camera
            && c.shadow.as_ref() == shadow
        {
            pass.execute_bundles([&c.bundle]);
            return true;
        }
        let mut encoder =
            renderer
                .device
                .create_render_bundle_encoder(&wgpu::RenderBundleEncoderDescriptor {
                    label: Some("render.model.rigid.color"),
                    color_formats: &[Some(wgpu::TextureFormat::Rgba16Float)],
                    depth_stencil: Some(wgpu::RenderBundleDepthStencil {
                        format: wgpu::TextureFormat::Depth32Float,
                        depth_read_only: false,
                        stencil_read_only: true,
                    }),
                    sample_count: 1,
                    multiview: None,
                });
        encoder.set_pipeline(pipeline);
        encoder.set_bind_group(0, camera, &[]);
        encoder.set_bind_group(2, &self.binding, &[]);
        if let Some(shadow) = shadow {
            encoder.set_bind_group(3, shadow, &[]);
        }
        encoder.set_vertex_buffer(0, self.buffer.slice(..self.selectors));
        encoder.set_vertex_buffer(1, instances.slice(..));
        encoder.set_vertex_buffer(2, self.buffer.slice(self.selectors..self.indices));
        encoder.set_index_buffer(self.buffer.slice(self.indices..), wgpu::IndexFormat::Uint32);
        let mut materials = Vec::with_capacity(self.color.len());
        for run in &self.color {
            let m = &renderer.materials[&batches[run.batch].key.material];
            encoder.set_bind_group(1, &m.gpu.bind_group, &[]);
            encoder.draw_indexed(run.indices.clone(), 0, 0..1);
            materials.push(m.clone());
        }
        let bundle = encoder.finish(&wgpu::RenderBundleDescriptor {
            label: Some("render.model.rigid.color"),
        });
        pass.execute_bundles([&bundle]);
        self.commands = Some(Commands {
            bundle,
            runs: self.color.clone(),
            pipeline: pipeline.clone(),
            camera: camera.clone(),
            shadow: shadow.cloned(),
            _materials: materials,
        });
        false
    }
}

// A single mesh used many times already has a hardware instanced draw. Keep
// those draws, skinned geometry and special material paths completely separate.
fn opaque(key: &BatchKey) -> bool {
    key.skin == 0
        && key.dynamic_material.is_none()
        && key.highlight.is_none()
        && key.geometry.model().is_some()
        && key.pipeline & !3 == 0
}

// Never swap overlapping primitives. LessEqual depth means even opaque surfaces
// can depend on their original order at coincident or quantized depths.
#[derive(Clone, Copy)]
struct Rect {
    min: [f64; 2],
    max: [f64; 2],
}
impl Rect {
    fn overlaps(self, other: Self) -> bool {
        (0..2).all(|i| self.max[i] >= other.min[i] && other.max[i] >= self.min[i])
    }

    fn project(
        bounds: cell_3d::asset::Bounds,
        instance: &Instance,
        camera: &StaticCamera,
        size: [u32; 2],
    ) -> Self {
        let full = Self {
            min: [f64::NEG_INFINITY; 2],
            max: [f64::INFINITY; 2],
        };
        // Interval projection of the local box. Include rounding of both GPU matrix
        // multiplies, and keep the original order whenever w could cross zero.
        let mut clip = [[0.; 2]; 3];
        for (range, row) in clip.iter_mut().zip([0, 1, 3]) {
            let mut error = 0.;
            for col in 0..4 {
                let mut coeff = 0.;
                let extent = if col == 3 {
                    1.
                } else {
                    bounds.min[col].abs().max(bounds.max[col].abs())
                };
                for k in 0..4 {
                    let w = if k == 3 {
                        f64::from(col == 3)
                    } else {
                        f64::from(instance.world[col][k])
                    };
                    let product = f64::from(camera.view_projection[k][row]) * w;
                    coeff += product;
                    error += product.abs() * extent;
                }
                if col == 3 {
                    range[0] += coeff;
                    range[1] += coeff;
                } else {
                    let a = coeff * bounds.min[col];
                    let b = coeff * bounds.max[col];
                    range[0] += a.min(b);
                    range[1] += a.max(b);
                }
            }
            let pad = 32. * f64::from(f32::EPSILON) * error;
            range[0] -= pad;
            range[1] += pad;
        }
        let [near, far] = clip[2];
        if near <= 0. || !clip.iter().flatten().all(|v| v.is_finite()) {
            return full;
        }
        let mut rect = full;
        for axis in 0..2 {
            let [a, b] = clip[axis];
            let pixel = 2. / f64::from(size[axis]);
            rect.min[axis] = (a / near).min(a / far) - pixel;
            rect.max[axis] = (b / near).max(b / far) + pixel;
        }
        rect
    }
}

// Ranges are contiguous per material and stable within each material.
// Each previous primitive is either still in order or moved to an earlier run.
// Append only if the new primitive can cross every intervening run safely.
fn collect_color(
    keys: &[(PhysicalKey, PhysicalKey)],
    ranges: &[Range<u32>],
    rects: &[Rect],
    out: &mut Vec<Run>,
) {
    out.clear();
    let mut last = BTreeMap::<PhysicalKey, usize>::new();
    let mut assigned = [0; PAGE_DRAWS];
    for (i, (_, material)) in keys.iter().enumerate() {
        if let Some(&prev) = last.get(material)
            && !(out[prev].batch + 1..i).any(|j| assigned[j] > prev && rects[j].overlaps(rects[i]))
        {
            debug_assert_eq!(out[prev].indices.end, ranges[i].start);
            out[prev].indices.end = ranges[i].end;
            assigned[i] = prev;
        } else {
            assigned[i] = out.len();
            last.insert(*material, out.len());
            out.push(Run {
                batch: i,
                indices: ranges[i].clone(),
            });
        }
    }
}

pub(super) struct Packing<'a> {
    pub source: &'a dyn SceneRenderSource,
    pub budget: &'a mut FrameResourceBudget,
    pub pins: &'a mut FramePins,
}

#[derive(Default)]
pub(super) struct Prepared {
    pub pages: BTreeMap<usize, usize>,
    pub geometry_bytes: u64,
    pub upload_bytes: u64,
    pub palette_bytes: u64,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare(
    renderer: &StaticSceneRenderer,
    view: &mut StaticSceneView,
    batches: &[Batch],
    matrices: &[Instance],
    camera: &StaticCamera,
    size: [u32; 2],
    packing: Option<Packing<'_>>,
    encoder: &mut wgpu::CommandEncoder,
    upload: &wgpu::Buffer,
    offset: u64,
) -> Prepared {
    let mut prepared = Prepared::default();
    let mut old = std::mem::take(&mut view.rigid_pages).into_iter().peekable();
    let Some(Packing {
        source,
        budget,
        pins,
    }) = packing
    else {
        return prepared;
    };
    let mut remaining = renderer
        .limits()
        .max_geometry_bytes
        .saturating_sub(renderer.stats().geometry_bytes)
        .min(CACHE_BYTES);
    let max_pages = view
        .limits
        .max_instance_bytes
        .saturating_sub(view.instance_capacity)
        / PALETTE_BYTES;
    let mut i = 0;
    while i < batches.len() && (view.rigid_pages.len() as u64) < max_pages {
        let start = i;
        let mut bytes = 0;
        while i < batches.len()
            && i - start < PAGE_DRAWS
            && batches[i].count == 1
            && opaque(&batches[i].key)
            && batches[i].key.pipeline == batches[start].key.pipeline
            && batches[i].key.cast_shadow == batches[start].key.cast_shadow
        {
            let g = &renderer.geometries[&batches[i].key.geometry];
            // A prior wireframe preview may have appended line indices. Only the
            // triangle representation is copied into an opaque page.
            let triangle_bytes = g.bytes
                - g.wire_indices
                    .as_ref()
                    .map_or(0, |lines| lines.slice(..).size());
            if g.max_joint_index.is_some() || triangle_bytes > PAGE_BYTES - bytes {
                break;
            }
            bytes += triangle_bytes;
            i += 1;
        }
        if i == start {
            i += 1;
            continue;
        }
        let group = &batches[start..i];
        if bytes > remaining || group.len() < 2 {
            continue;
        }
        if view.shadow.is_none() || !group[0].key.cast_shadow {
            let mut seen = std::collections::BTreeSet::new();
            if !group
                .iter()
                .any(|b| !seen.insert(renderer.materials[&b.key.material].gpu.key()))
            {
                continue;
            }
        }
        let keys = group.iter().map(|b| {
            (
                renderer.geometries[&b.key.geometry].key(),
                renderer.materials[&b.key.material].gpu.key(),
            )
        });
        // A skipped or over-budget page must not displace all later cached pages.
        let first = group[0].start;
        while old.peek().is_some_and(|page| page.start < first) {
            old.next();
        }
        let mut page = match old
            .next_if(|page| page.start == first)
            .filter(|p| keys.clone().eq(p.keys.iter().copied()))
        {
            Some(p) => p,
            None if prepared.upload_bytes == 0 => {
                let Some(p) = build(renderer, group, source, budget, bytes, keys.collect()) else {
                    continue;
                };
                prepared.upload_bytes = bytes;
                p
            }
            None => continue,
        };
        // Optional work must never take a pin needed by the base frame.
        if pins.retain_resources(&page.leases()).is_err() {
            continue;
        }
        remaining -= bytes;
        let slot = view.rigid_pages.len();
        let rects: Vec<_> = group
            .iter()
            .map(|b| {
                Rect::project(
                    renderer.geometries[&b.key.geometry].bounds,
                    &matrices[b.start as usize],
                    camera,
                    size,
                )
            })
            .collect();
        collect_color(&page.keys, &page.ranges, &rects, &mut page.color);
        prepared.pages.insert(start, slot);
        prepared.geometry_bytes += bytes;
        prepared.palette_bytes += PALETTE_BYTES;
        encoder.copy_buffer_to_buffer(
            upload,
            offset + u64::from(group[0].start) * STRIDE,
            &page.palette,
            0,
            group.len() as u64 * STRIDE,
        );
        view.rigid_pages.push(page);
    }
    prepared
}

fn build(
    renderer: &StaticSceneRenderer,
    group: &[Batch],
    source: &dyn SceneRenderSource,
    budget: &mut FrameResourceBudget,
    bytes: u64,
    keys: Vec<(PhysicalKey, PhysicalKey)>,
) -> Option<Page> {
    if bytes > budget.cpu_prepare_remaining()
        || bytes > budget.upload_remaining()
        || bytes > renderer.device.limits().max_buffer_size
    {
        return None;
    }
    let mut primitives = Vec::with_capacity(group.len());
    let mut vertices = 0usize;
    let mut indices = 0usize;
    for (batch, (key, _)) in group.iter().zip(&keys) {
        let data = source.decoded_primitive(batch.key.geometry.model()?)?;
        if data.fingerprint().as_bytes() != &key.digest
            || data.joints.is_some()
            || data.weights.is_some()
        {
            return None;
        }
        vertices += data.positions.len();
        indices += data.indices.len();
        primitives.push(data);
    }
    let selectors = vertices * size_of::<Vertex>();
    let index_start = selectors + vertices * size_of::<SkinVertex>();
    if index_start + indices * 4 != bytes as usize {
        return None;
    }
    let mut order: Vec<_> = (0..group.len()).collect();
    order.sort_by_key(|&slot| keys[slot].1);
    let _transaction = renderer.resources.allocation_transaction();
    let reserve = |class, bytes| {
        renderer
            .resources
            .budget()
            .reserve(
                renderer.consumer(),
                view_key(),
                ResourceInfo { class, bytes },
            )
            .ok()
    };
    let geometry = reserve(ResourceClass::Geometry, bytes)?;
    let uniform = reserve(ResourceClass::Instance, PALETTE_BYTES)?;
    budget.report_cpu_prepared(bytes).ok()?;
    budget.reserve_dynamic_upload(bytes).ok()?;
    let mut data_bytes = vec![0u8; bytes as usize];
    let (vertex_bytes, rest) = data_bytes.split_at_mut(selectors);
    let (selector_bytes, index_bytes) = rest.split_at_mut(index_start - selectors);
    let mut vertices = vertex_bytes.chunks_exact_mut(size_of::<Vertex>());
    let mut selectors_out = selector_bytes.chunks_exact_mut(size_of::<SkinVertex>());
    let mut indices = index_bytes.chunks_exact_mut(4);
    let mut base = 0u32;
    let mut ranges = vec![0..0; group.len()];
    let mut cursor = 0;
    for slot in order {
        let data = &primitives[slot];
        let end = cursor + data.indices.len() as u32;
        ranges[slot] = cursor..end;
        cursor = end;
        // 0xffff is outside the validated 0..256 joint range.
        let selector = [u32::MAX, slot as u32, 0, 0];
        for i in 0..data.positions.len() {
            let v = Vertex::from_decoded(data, i);
            vertices.next()?.copy_from_slice(bytemuck::bytes_of(&v));
            selectors_out
                .next()?
                .copy_from_slice(bytemuck::bytes_of(&selector));
        }
        for index in &data.indices {
            indices
                .next()?
                .copy_from_slice(&(base + index).to_ne_bytes());
        }
        base += data.positions.len() as u32;
    }
    let buffer = charged(
        renderer
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("render.model.rigid.geometry"),
                contents: &data_bytes,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::INDEX,
            }),
        geometry,
    )
    .ok()?;
    let palette = charged(
        renderer.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("render.model.rigid.transforms"),
            size: PALETTE_BYTES,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        }),
        uniform,
    )
    .ok()?;
    let binding = renderer
        .device
        .create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("render.model.rigid.binding"),
            layout: &renderer.skin_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: palette.as_entire_binding(),
            }],
        });
    Some(Page {
        start: group[0].start,
        keys,
        ranges,
        index_count: cursor,
        color: Vec::new(),
        commands: None,
        buffer,
        selectors: selectors as u64,
        indices: index_start as u64,
        binding,
        palette,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_disjoint_draws_can_cross_a_material_boundary() {
        let a = PhysicalKey {
            digest: [1; 32],
            representation: [0; 32],
        };
        let b = PhysicalKey {
            digest: [2; 32],
            ..a
        };
        let left = Rect {
            min: [-1., -1.],
            max: [-0.1, 1.],
        };
        let right = Rect {
            min: [0.1, -1.],
            max: [1., 1.],
        };
        let keys = [(a, a), (a, b), (a, a), (a, a)];
        let ranges = [0..3, 9..12, 3..6, 6..9];
        let mut out = Vec::new();
        collect_color(&keys, &ranges, &[left, right, left, left], &mut out);
        assert_eq!(out.len(), 2);
        assert_eq!(out[0].indices, 0..9);
        assert_eq!(out[1].indices, 9..12);
        // Motion brings the third item over the intervening draw. The fourth
        // must also stay after the third, even though it could cross the second.
        collect_color(&keys, &ranges, &[left, right, right, left], &mut out);
        assert_eq!(out.len(), 3);
        assert_eq!(out[0].indices, 0..3);
        assert_eq!(out[1].indices, 9..12);
        assert_eq!(out[2].indices, 3..9);
    }

    #[test]
    fn projection_crossing_eye_plane_never_allows_reordering() {
        let instance = Instance {
            world: math::core::Mat4::IDENTITY.to_cols_array_2d(),
            normal: [[0.; 4]; 3],
        };
        let mut camera = StaticCamera {
            view_projection: instance.world,
            origin: [0.; 3],
            forward: [0., 0., -1.],
        };
        let bounds = cell_3d::asset::Bounds {
            min: [0.1, 0.1, -1.],
            max: [0.2, 0.2, 1.],
        };
        let other = Rect {
            min: [-1., -1.],
            max: [-0.1, -0.1],
        };
        assert!(!Rect::project(bounds, &instance, &camera, [1024; 2]).overlaps(other));
        camera.view_projection[2][3] = -1.;
        camera.view_projection[3][3] = 0.;
        assert!(Rect::project(bounds, &instance, &camera, [1024; 2]).overlaps(other));
    }
}
