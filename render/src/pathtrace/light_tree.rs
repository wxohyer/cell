//! Direct lighting acceleration:
//! 1. Analytic punctual & area lights (`Point`, `Directional`, `Spot`, `Rectangle`).
//! 2. Emissive triangle extraction + Spatial Power `LightTreeBVH` (`32 B/node`).
//! 3. 2D piecewise-bilinear HDR Environment CDF (`EnvironmentCdfData`) for importance sampling.
use super::input::{TraceEnvironment, TraceLight, TraceResult};
use bytemuck::{Pod, Zeroable};

pub const LIGHT_TYPE_POINT: u32 = 0;
pub const LIGHT_TYPE_DIRECTIONAL: u32 = 1;
pub const LIGHT_TYPE_SPOT: u32 = 2;
pub const LIGHT_TYPE_RECTANGLE: u32 = 3;

/// 64 bytes (4 × `vec4<f32>`) per analytic light.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuAnalyticLight {
    /// `xyz`: position (Point/Spot) or corner (Rectangle) or direction toward scene (Directional),
    /// `w`: `f32::from_bits(light_type)`.
    pub pos_or_dir: [f32; 4],
    /// `xyz`: linear intensity/radiance, `w`: selection weight / power.
    pub emission_weight: [f32; 4],
    /// `xyz`: `u` edge (Rectangle) or spot direction (Spot), `w`: range (`0` = infinite) or area (Rectangle).
    pub u_or_dir: [f32; 4],
    /// `xyz`: `v` edge (Rectangle), `w`: packed spot cosines (`cos_inner`, `cos_outer` in `xy` when Spot).
    pub v_or_angles: [f32; 4],
}

pub const MAX_EMISSIVE_TRIANGLES: usize = 65_536;

/// 64 bytes (4 × `vec4<f32>`) per world-space emissive triangle for direct light sampling.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuEmissiveTriangle {
    pub p0_area: [f32; 4],
    pub e1_inst: [f32; 4],
    pub e2_tri: [f32; 4],
    /// x = tree selection probability after construction; w = unnormalized power.
    /// Actual emitted radiance comes from the material and atlas at the sampled UV.
    pub selection: [f32; 4],
}

/// 32 bytes (2 × `vec4<f32>`) per LightTreeBVH node.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct GpuLightTreeNode {
    pub aabb_min: [f32; 3],
    pub power: f32,
    pub aabb_max: [f32; 3],
    /// High bit `0x8000_0000` set => leaf `emissive_tri_index = child & 0x7fff_ffff`.
    /// High bit clear => internal node with `left = child` and `right = child + 1`.
    pub left_or_leaf: u32,
}

#[derive(Clone, Debug, Default)]
pub struct BuiltLightAcceleration {
    pub analytic_lights: Vec<GpuAnalyticLight>,
    pub analytic_total_weight: f32,
    pub emissive_triangles: Vec<GpuEmissiveTriangle>,
    pub light_tree: Vec<GpuLightTreeNode>,
    pub emissive_total_power: f32,
}

#[derive(Clone, Debug)]
pub struct EnvironmentCdfData {
    pub env_width: u32,
    pub env_height: u32,
    /// RGB is the unfiltered radiance. A is the sampling density per steradian.
    pub env_rgba32f: Vec<f32>,
    pub cdf_width: u32,
    pub cdf_height: u32,
    pub cdf_r32f: Vec<f32>,
    pub total_integral: f32,
}

#[inline]
pub fn luminance(rgb: [f32; 3]) -> f32 {
    0.2126 * rgb[0].max(0.0) + 0.7152 * rgb[1].max(0.0) + 0.0722 * rgb[2].max(0.0)
}

fn normalize3(v: [f32; 3]) -> Option<[f32; 3]> {
    let len2 = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if len2 > 1e-20 && len2.is_finite() {
        let inv = len2.sqrt().recip();
        Some([v[0] * inv, v[1] * inv, v[2] * inv])
    } else {
        None
    }
}

fn cross3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub fn pack_analytic_lights(
    lights: &[TraceLight],
    scene_radius: f32,
) -> TraceResult<(Vec<GpuAnalyticLight>, f32)> {
    let mut out = Vec::with_capacity(lights.len());
    let mut total_weight = 0.0f32;
    let scene_area = std::f32::consts::PI * scene_radius.max(1.0).powi(2);

    for light in lights {
        match *light {
            TraceLight::Point {
                position,
                intensity,
                range,
            } => {
                let lum = luminance(intensity);
                if lum <= 0.0 {
                    continue;
                }
                let weight = (4.0 * std::f32::consts::PI * lum).max(1e-6);
                total_weight += weight;
                out.push(GpuAnalyticLight {
                    pos_or_dir: [
                        position[0],
                        position[1],
                        position[2],
                        f32::from_bits(LIGHT_TYPE_POINT),
                    ],
                    emission_weight: [intensity[0], intensity[1], intensity[2], weight],
                    u_or_dir: [0.0, 0.0, 0.0, range.unwrap_or(0.0).max(0.0)],
                    v_or_angles: [0.0; 4],
                });
            }
            TraceLight::Directional {
                direction,
                radiance,
            } => {
                let Some(dir) = normalize3(direction) else {
                    return Err("Degenerate directional light vector".into());
                };
                let lum = luminance(radiance);
                if lum <= 0.0 {
                    continue;
                }
                // Direction in `TraceLight::Directional` points along light propagation; store `-dir` (toward light).
                let to_light = [-dir[0], -dir[1], -dir[2]];
                let weight = (lum * scene_area * 0.25).max(lum).max(1e-6);
                total_weight += weight;
                out.push(GpuAnalyticLight {
                    pos_or_dir: [
                        to_light[0],
                        to_light[1],
                        to_light[2],
                        f32::from_bits(LIGHT_TYPE_DIRECTIONAL),
                    ],
                    emission_weight: [radiance[0], radiance[1], radiance[2], weight],
                    u_or_dir: [0.0; 4],
                    v_or_angles: [0.0; 4],
                });
            }
            TraceLight::Spot {
                position,
                direction,
                intensity,
                range,
                inner_angle,
                outer_angle,
            } => {
                let Some(dir) = normalize3(direction) else {
                    return Err("Degenerate spot light direction".into());
                };
                if !inner_angle.is_finite()
                    || !outer_angle.is_finite()
                    || inner_angle < 0.0
                    || outer_angle <= inner_angle
                    || outer_angle > std::f32::consts::PI
                {
                    return Err("Invalid spot light cone angles".into());
                }
                let lum = luminance(intensity);
                if lum <= 0.0 {
                    continue;
                }
                let cos_inner = inner_angle.cos();
                let cos_outer = outer_angle.cos();
                let solid_angle = 2.0 * std::f32::consts::PI * (1.0 - cos_outer).max(1e-4);
                let weight = (lum * solid_angle).max(1e-6);
                total_weight += weight;
                out.push(GpuAnalyticLight {
                    pos_or_dir: [
                        position[0],
                        position[1],
                        position[2],
                        f32::from_bits(LIGHT_TYPE_SPOT),
                    ],
                    emission_weight: [intensity[0], intensity[1], intensity[2], weight],
                    u_or_dir: [dir[0], dir[1], dir[2], range.unwrap_or(0.0).max(0.0)],
                    v_or_angles: [cos_inner, cos_outer, 0.0, 0.0],
                });
            }
            TraceLight::Rectangle {
                corner,
                u,
                v,
                radiance,
            } => {
                let n = cross3(u, v);
                let area = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                if !area.is_finite() || area <= 1e-12 {
                    return Err("Degenerate rectangle area light".into());
                }
                let lum = luminance(radiance);
                if lum <= 0.0 {
                    continue;
                }
                let weight = (area * std::f32::consts::PI * lum).max(1e-6);
                total_weight += weight;
                out.push(GpuAnalyticLight {
                    pos_or_dir: [
                        corner[0],
                        corner[1],
                        corner[2],
                        f32::from_bits(LIGHT_TYPE_RECTANGLE),
                    ],
                    emission_weight: [radiance[0], radiance[1], radiance[2], weight],
                    u_or_dir: [u[0], u[1], u[2], area],
                    v_or_angles: [v[0], v[1], v[2], 1.0 / area],
                });
            }
        }
    }
    Ok((out, total_weight))
}

pub fn build_light_tree(
    mut tris: Vec<GpuEmissiveTriangle>,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<(Vec<GpuEmissiveTriangle>, Vec<GpuLightTreeNode>, f32)> {
    if tris.is_empty() {
        return Ok((Vec::new(), Vec::new(), 0.0));
    }

    struct Item {
        record: u32,
        min: [f32; 3],
        max: [f32; 3],
        centroid: [f32; 3],
        power: f32,
    }

    // Keep the GPU records searchable by hit identity. The spatial tree permutes
    // only its own lightweight items; its leaves point into this canonical table.
    tris.sort_unstable_by_key(|tri| (tri.e1_inst[3].to_bits(), tri.e2_tri[3].to_bits()));
    let mut items = Vec::with_capacity(tris.len());
    for (record, tri) in tris.iter().enumerate() {
        let p0 = [tri.p0_area[0], tri.p0_area[1], tri.p0_area[2]];
        let p1 = [
            p0[0] + tri.e1_inst[0],
            p0[1] + tri.e1_inst[1],
            p0[2] + tri.e1_inst[2],
        ];
        let p2 = [
            p0[0] + tri.e2_tri[0],
            p0[1] + tri.e2_tri[1],
            p0[2] + tri.e2_tri[2],
        ];
        let min = std::array::from_fn(|i| p0[i].min(p1[i]).min(p2[i]));
        let max = std::array::from_fn(|i| p0[i].max(p1[i]).max(p2[i]));
        let centroid = std::array::from_fn(|i| (p0[i] + p1[i] + p2[i]) * (1.0 / 3.0));
        items.push(Item {
            power: tri.selection[3],
            record: record as u32,
            min,
            max,
            centroid,
        });
    }

    let mut nodes = Vec::with_capacity(items.len() * 2);
    nodes.push(GpuLightTreeNode::default());

    struct Task {
        node_idx: usize,
        start: usize,
        end: usize,
    }
    let mut stack = vec![Task {
        node_idx: 0,
        start: 0,
        end: items.len(),
    }];

    let mut step = 0usize;
    while let Some(task) = stack.pop() {
        step += 1;
        if step & 255 == 0 && cancelled() {
            return Err("Light tree build cancelled".into());
        }
        let slice = &mut items[task.start..task.end];
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        let mut cmin = [f32::INFINITY; 3];
        let mut cmax = [f32::NEG_INFINITY; 3];
        let mut total_power = 0.0f32;
        for it in slice.iter() {
            total_power += it.power;
            for i in 0..3 {
                min[i] = min[i].min(it.min[i]);
                max[i] = max[i].max(it.max[i]);
                cmin[i] = cmin[i].min(it.centroid[i]);
                cmax[i] = cmax[i].max(it.centroid[i]);
            }
        }

        if slice.len() == 1 {
            nodes[task.node_idx] = GpuLightTreeNode {
                aabb_min: min,
                power: total_power,
                aabb_max: max,
                left_or_leaf: 0x8000_0000u32 | slice[0].record,
            };
            continue;
        }

        let axis = {
            let ex = cmax[0] - cmin[0];
            let ey = cmax[1] - cmin[1];
            let ez = cmax[2] - cmin[2];
            if ex >= ey && ex >= ez {
                0
            } else if ey >= ez {
                1
            } else {
                2
            }
        };
        let mid = slice.len() / 2;
        slice.select_nth_unstable_by(mid, |a, b| a.centroid[axis].total_cmp(&b.centroid[axis]));
        let split = task.start + mid;
        let left = nodes.len();
        nodes.push(GpuLightTreeNode::default());
        nodes.push(GpuLightTreeNode::default());
        nodes[task.node_idx] = GpuLightTreeNode {
            aabb_min: min,
            power: total_power,
            aabb_max: max,
            left_or_leaf: left as u32,
        };
        stack.push(Task {
            node_idx: left + 1,
            start: split,
            end: task.end,
        });
        stack.push(Task {
            node_idx: left,
            start: task.start,
            end: split,
        });
    }

    let root_power = nodes[0].power;
    if !root_power.is_finite() || root_power <= 0.0 {
        return Err("Invalid emissive tree power".into());
    }
    // Store the same product of branching probabilities used by GPU traversal.
    // Texture brightness changes radiance, not the probability of selecting a leaf.
    let mut todo = vec![(0usize, 1.0f32)];
    let mut visited = 0usize;
    while let Some((index, probability)) = todo.pop() {
        visited += 1;
        if visited & 255 == 0 && cancelled() {
            return Err("Light tree build cancelled".into());
        }
        let child = nodes[index].left_or_leaf;
        if child & 0x8000_0000 != 0 {
            tris[(child & 0x7fff_ffff) as usize].selection[0] = probability;
        } else {
            let left = child as usize;
            let lp = nodes[left].power;
            let rp = nodes[left + 1].power;
            let split = lp / (lp + rp);
            todo.push((left, probability * split));
            todo.push((left + 1, probability * (1.0 - split)));
        }
    }
    Ok((tris, nodes, root_power))
}

/// Builds an equirectangular RGBA32F payload and a compact 2D `R32Float` marginal+conditional CDF.
pub fn build_environment_cdf(
    env: &TraceEnvironment,
    max_dim: u32,
    cancelled: &dyn Fn() -> bool,
) -> TraceResult<EnvironmentCdfData> {
    if env.width == 0 || env.height == 0 || env.width > max_dim || env.height > max_dim {
        return Err("Invalid environment dimensions".into());
    }
    let expected = (env.width as usize)
        .checked_mul(env.height as usize)
        .ok_or("Environment texel count overflow")?;
    if env.pixels.len() != expected {
        return Err("Environment pixel count mismatch".into());
    }

    let w = env.width as usize;
    let h = env.height as usize;
    let mut rgba = Vec::new();
    rgba.try_reserve_exact(expected * 4)
        .map_err(|_| "Cannot allocate environment RGBA32F staging")?;
    for (idx, px) in env.pixels.iter().enumerate() {
        if idx & 4095 == 0 && cancelled() {
            return Err("Environment preparation cancelled".into());
        }
        if px.iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err("Environment contains negative or non-finite radiance".into());
        }
        rgba.extend_from_slice(&[px[0], px[1], px[2], 1.0]);
    }

    // Marginal CDF has `h + 1` entries; each row conditional CDF has `w + 1` entries.
    // Total entries = `(h + 1) + h * (w + 1)`. Pack into a 2D `R32Float` texture of width `cdf_w`.
    let total_entries = (h + 1)
        .checked_add(h.checked_mul(w + 1).ok_or("Environment CDF overflow")?)
        .ok_or("Environment CDF overflow")?;
    let cdf_w = (w + 1).max(64).min(max_dim as usize);
    let cdf_h = total_entries.div_ceil(cdf_w);
    if cdf_h > max_dim as usize {
        return Err("Environment CDF exceeds max 2D texture height".into());
    }

    let mut cdf = vec![0.0f32; cdf_w * cdf_h];
    let mut row_integrals = vec![0.0f64; h];
    let d_theta = std::f64::consts::PI / h as f64;
    let d_phi = std::f64::consts::TAU / w as f64;

    // Integrate the same bilinear reconstruction as sample_env_bilinear. A bright
    // texel contributes to the adjacent cells too, including across the seam.
    // Reuse A as scratch for the horizontal integral (periodic tent kernel).
    for y in 0..h {
        if y & 31 == 0 && cancelled() {
            return Err("Environment CDF cancelled".into());
        }
        let row = &env.pixels[y * w..(y + 1) * w];
        let mut prev = luminance(row[w - 1]);
        let mut center = luminance(row[0]);
        for x in 0..w {
            let next = luminance(row[(x + 1) % w]);
            rgba[(y * w + x) * 4 + 3] = 0.125 * prev + 0.75 * center + 0.125 * next;
            prev = center;
            center = next;
        }
    }

    for y in 0..h {
        if y & 31 == 0 && cancelled() {
            return Err("Environment CDF cancelled".into());
        }
        // Integrate the vertical tent times sin(theta) on each half-cell.
        // At the poles the adjacent row is clamped, just like the RGB lookup.
        let top = y as f64 * d_theta;
        let mid = top + 0.5 * d_theta;
        let bottom = (y + 1) as f64 * d_theta;
        let above = 0.5 * top.cos() + (top.sin() - mid.sin()) / d_theta;
        let below = (bottom.sin() - mid.sin()) / d_theta - 0.5 * bottom.cos();
        let center = top.cos() - bottom.cos() - above - below;
        let mass = |x: usize| {
            let at = |row| f64::from(rgba[(row * w + x) * 4 + 3]);
            above * at(y.saturating_sub(1)) + center * at(y) + below * at((y + 1).min(h - 1))
        };
        let row_sum = (0..w).map(mass).sum::<f64>();
        row_integrals[y] = row_sum * d_phi;
        let offset = h + 1 + y * (w + 1);
        let mut prefix = 0.0;
        for x in 0..w {
            prefix += mass(x);
            cdf[offset + x + 1] = if row_sum > 0.0 {
                (prefix / row_sum) as f32
            } else {
                ((x + 1) as f64 / w as f64) as f32
            };
        }
    }

    let total = row_integrals.iter().sum::<f64>();
    if !(total as f32).is_finite() {
        return Err("Environment integral exceeds finite f32 range".into());
    }
    let mut prefix = 0.0;
    for y in 0..h {
        if y & 31 == 0 && cancelled() {
            return Err("Environment CDF cancelled".into());
        }
        prefix += row_integrals[y];
        cdf[y + 1] = if total > 0.0 {
            (prefix / total) as f32
        } else {
            ((y + 1) as f64 / h as f64) as f32
        };
        // Use actual R32F CDF intervals for both NEE and BSDF-hit MIS, even
        // where tiny intervals next to an HDR spike rounded to zero.
        let area = d_phi * ((y as f64 * d_theta).cos() - ((y + 1) as f64 * d_theta).cos());
        let row_density = if total > 0.0 {
            f64::from(cdf[y + 1] - cdf[y]) / area
        } else {
            0.0
        };
        let offset = h + 1 + y * (w + 1);
        for x in 0..w {
            let probability = f64::from(cdf[offset + x + 1] - cdf[offset + x]);
            rgba[(y * w + x) * 4 + 3] = (row_density * probability) as f32;
        }
    }

    Ok(EnvironmentCdfData {
        env_width: env.width,
        env_height: env.height,
        env_rgba32f: rgba,
        cdf_width: cdf_w as u32,
        cdf_height: cdf_h as u32,
        cdf_r32f: cdf,
        total_integral: total as f32,
    })
}

#[cfg(test)]
mod environment_tests {
    use super::*;
    use std::f64::consts::{PI, TAU};

    fn build(width: u32, height: u32, pixels: Vec<[f32; 3]>) -> EnvironmentCdfData {
        build_environment_cdf(
            &TraceEnvironment {
                width,
                height,
                pixels,
                ..Default::default()
            },
            8192,
            &|| false,
        )
        .unwrap()
    }

    fn check_sampling_density(data: &EnvironmentCdfData) {
        let (w, h) = (data.env_width as usize, data.env_height as usize);
        let cdf = &data.cdf_r32f;
        let mut integral = 0.0;
        for y in 0..h {
            let theta = |row: usize| row as f64 * PI / h as f64;
            let area = (theta(y).cos() - theta(y + 1).cos()) * TAU / w as f64;
            for x in 0..w {
                let i = h + 1 + y * (w + 1) + x;
                let mass = f64::from(cdf[y + 1] - cdf[y]) * f64::from(cdf[i + 1] - cdf[i]);
                let pdf = f64::from(data.env_rgba32f[(y * w + x) * 4 + 3]);
                assert!(pdf.is_finite() && pdf >= 0.0);
                assert!((pdf * area - mass).abs() <= mass * 2e-7);
                integral += pdf * area;
            }
        }
        assert!((integral - 1.0).abs() < 1e-6, "{integral}");
    }

    #[test]
    fn constant_radiance_integrates_to_four_pi_at_any_resolution() {
        for (w, h) in [(1, 1), (2, 2), (4, 3), (16, 8), (1, 4096)] {
            let data = build(w, h, vec![[1.0; 3]; (w * h) as usize]);
            assert!((f64::from(data.total_integral) - 4.0 * PI).abs() < 1e-6);
            check_sampling_density(&data);
            for row in 0..=h {
                let expected = (1.0 - (PI * f64::from(row) / f64::from(h)).cos()) / 2.0;
                assert!((f64::from(data.cdf_r32f[row as usize]) - expected).abs() < 1e-7);
            }
        }
    }

    #[test]
    fn isolated_hdr_texel_samples_bilinear_shoulders_seam_and_poles() {
        for (h, y) in [(1, 0), (3, 1), (4096, 0), (4096, 4095)] {
            let mut pixels = vec![[0.0; 3]; 4 * h];
            pixels[4 * y] = [65504.0; 3];
            let data = build(4, h as u32, pixels);
            check_sampling_density(&data);
            let pdf = |x: usize, y: usize| data.env_rgba32f[(4 * y + x) * 4 + 3];
            for row in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                assert!(pdf(0, row) > 0.0 && pdf(1, row) > 0.0 && pdf(3, row) > 0.0);
                assert_eq!(pdf(2, row), 0.0);
                assert!((pdf(0, row) / pdf(3, row) - 6.0).abs() < 1e-5);
            }
            assert_eq!(&data.env_rgba32f[16 * y..16 * y + 3], &[65504.0; 3]);
        }
    }

    #[test]
    fn black_environment_has_no_light_density() {
        let data = build(3, 2, vec![[0.; 3]; 6]);
        assert_eq!(data.total_integral, 0.);
        assert!(data.cdf_r32f.iter().all(|v| v.is_finite()));
        assert!(data.env_rgba32f.iter().all(|v| *v == 0.));
    }
}
