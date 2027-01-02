//! 网格 SDF 烘焙器、OBJ 加载器、内置程序化网格库与 GPU SDFCollider。

use std::f32::consts::PI;
use std::path::Path;

use bytemuck::{Pod, Zeroable};

use crate::gpu::viewport_renderer::MeshVertex;
use crate::sim::core::particles::ParticleSystem;

#[derive(Clone, Debug)]
pub struct TriMesh {
    pub positions: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

impl TriMesh {
    pub fn to_mesh_vertices(&self) -> Vec<MeshVertex> {
        self.positions
            .iter()
            .zip(self.normals.iter())
            .map(|(&pos, &normal)| MeshVertex { pos, normal })
            .collect()
    }

    pub fn recompute_normals(&mut self) {
        let mut n = vec![[0.0f32; 3]; self.positions.len()];
        for tri in self.indices.chunks_exact(3) {
            let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
            let a = self.positions[i0];
            let b = self.positions[i1];
            let c = self.positions[i2];
            let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let ac = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let cr = [
                ab[1] * ac[2] - ab[2] * ac[1],
                ab[2] * ac[0] - ab[0] * ac[2],
                ab[0] * ac[1] - ab[1] * ac[0],
            ];
            for idx in [i0, i1, i2] {
                n[idx][0] += cr[0];
                n[idx][1] += cr[1];
                n[idx][2] += cr[2];
            }
        }
        for v in &mut n {
            let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt().max(1e-8);
            v[0] /= l;
            v[1] /= l;
            v[2] /= l;
        }
        self.normals = n;
    }

    pub fn bounds(&self) -> ([f32; 3], [f32; 3]) {
        let mut bmin = [f32::INFINITY; 3];
        let mut bmax = [f32::NEG_INFINITY; 3];
        for p in &self.positions {
            for k in 0..3 {
                bmin[k] = bmin[k].min(p[k]);
                bmax[k] = bmax[k].max(p[k]);
            }
        }
        (bmin, bmax)
    }

    /// 归一化网格：底面贴合 y=0，水平居中，最大维度缩放到 target_height。
    pub fn normalize_grounded(&mut self, target_size: f32) {
        let (bmin, bmax) = self.bounds();
        let ext = [bmax[0] - bmin[0], bmax[1] - bmin[1], bmax[2] - bmin[2]];
        let max_ext = ext[0].max(ext[1]).max(ext[2]).max(1e-5);
        let s = target_size / max_ext;
        let cx = 0.5 * (bmin[0] + bmax[0]);
        let cz = 0.5 * (bmin[2] + bmax[2]);
        for p in &mut self.positions {
            p[0] = (p[0] - cx) * s;
            p[1] = (p[1] - bmin[1]) * s;
            p[2] = (p[2] - cz) * s;
        }
        self.recompute_normals();
    }

    /// 归一化网格：中心位于原点，最大维度缩放到 target_size。
    pub fn normalize_centered(&mut self, target_size: f32) {
        let (bmin, bmax) = self.bounds();
        let ext = [bmax[0] - bmin[0], bmax[1] - bmin[1], bmax[2] - bmin[2]];
        let max_ext = ext[0].max(ext[1]).max(ext[2]).max(1e-5);
        let s = target_size / max_ext;
        let c = [
            0.5 * (bmin[0] + bmax[0]),
            0.5 * (bmin[1] + bmax[1]),
            0.5 * (bmin[2] + bmax[2]),
        ];
        for p in &mut self.positions {
            p[0] = (p[0] - c[0]) * s;
            p[1] = (p[1] - c[1]) * s;
            p[2] = (p[2] - c[2]) * s;
        }
        self.recompute_normals();
    }
}

/// 轻量级 Wavefront OBJ 加载器（支持三角形与多边形扇形三角化）。
pub fn parse_obj_str(text: &str) -> Option<TriMesh> {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("v ") {
            let mut it = rest.split_whitespace();
            let x: f32 = it.next()?.parse().ok()?;
            let y: f32 = it.next()?.parse().ok()?;
            let z: f32 = it.next()?.parse().ok()?;
            positions.push([x, y, z]);
        } else if let Some(rest) = line.strip_prefix("f ") {
            let mut poly = Vec::new();
            for tok in rest.split_whitespace() {
                let idx_str = tok.split('/').next()?;
                let raw: i32 = idx_str.parse().ok()?;
                let idx = if raw < 0 {
                    (positions.len() as i32 + raw) as u32
                } else {
                    (raw - 1) as u32
                };
                poly.push(idx);
            }
            for k in 1..poly.len().saturating_sub(1) {
                indices.push(poly[0]);
                indices.push(poly[k]);
                indices.push(poly[k + 1]);
            }
        }
    }
    if positions.is_empty() || indices.is_empty() {
        return None;
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut mesh = TriMesh {
        positions,
        normals,
        indices,
    };
    mesh.recompute_normals();
    Some(mesh)
}

#[allow(dead_code)]
pub fn load_obj_file(path: &Path) -> Option<TriMesh> {
    let text = std::fs::read_to_string(path).ok()?;
    parse_obj_str(&text)
}

/// 解码 `bunny.mesh.bin`（magic = `BBUN`, 36 字节头 + uint16 量化顶点 + uint16 索引）。
pub fn decode_bunny_mesh_bin(bytes: &[u8]) -> Option<TriMesh> {
    const MESH_MAGIC: u32 = 0x4e55_4242; // "BBUN"
    const HEADER: usize = 36;
    if bytes.len() < HEADER {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let read_f32 = |off: usize| -> f32 {
        f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    if read_u32(0) != MESH_MAGIC {
        return None;
    }
    let vert_count = read_u32(4) as usize;
    let idx_count = read_u32(8) as usize;
    let min = [read_f32(12), read_f32(16), read_f32(20)];
    let max = [read_f32(24), read_f32(28), read_f32(32)];
    let pos_bytes = vert_count * 6;
    let idx_bytes = idx_count * 2;
    if bytes.len() < HEADER + pos_bytes + idx_bytes {
        return None;
    }
    let mut positions = Vec::with_capacity(vert_count);
    for v in 0..vert_count {
        let base = HEADER + v * 6;
        let qx = u16::from_le_bytes(bytes[base..base + 2].try_into().unwrap()) as f32 / 65535.0;
        let qy = u16::from_le_bytes(bytes[base + 2..base + 4].try_into().unwrap()) as f32 / 65535.0;
        let qz = u16::from_le_bytes(bytes[base + 4..base + 6].try_into().unwrap()) as f32 / 65535.0;
        positions.push([
            min[0] + qx * (max[0] - min[0]),
            min[1] + qy * (max[1] - min[1]),
            min[2] + qz * (max[2] - min[2]),
        ]);
    }
    let mut indices = Vec::with_capacity(idx_count);
    let idx_base = HEADER + pos_bytes;
    for k in 0..idx_count {
        let off = idx_base + k * 2;
        indices.push(u16::from_le_bytes(bytes[off..off + 2].try_into().unwrap()) as u32);
    }
    let normals = vec![[0.0, 1.0, 0.0]; vert_count];
    let mut mesh = TriMesh {
        positions,
        normals,
        indices,
    };
    mesh.recompute_normals();
    Some(mesh)
}

/// 解码 `bunny.sdf.bin`（magic = `PSDF`, version = 1, 48 字节头 + z 主序 f32 体素）。
pub fn decode_psdf_bin(bytes: &[u8]) -> Option<SdfData> {
    const SDF_MAGIC: u32 = 0x4644_5350; // "PSDF"
    const HEADER: usize = 48;
    if bytes.len() < HEADER {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let read_f32 = |off: usize| -> f32 {
        f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    if read_u32(0) != SDF_MAGIC || read_u32(4) != 1 {
        return None;
    }
    let nx = read_u32(8);
    let ny = read_u32(12);
    let nz = read_u32(16);
    let origin = [read_f32(24), read_f32(28), read_f32(32)];
    let voxel_size = [read_f32(36), read_f32(40), read_f32(44)];
    let count = (nx as usize).checked_mul(ny as usize)?.checked_mul(nz as usize)?;
    if bytes.len() < HEADER + count * 4 {
        return None;
    }
    let mut data = Vec::with_capacity(count);
    for k in 0..count {
        data.push(read_f32(HEADER + k * 4));
    }
    Some(SdfData {
        data,
        resolution: [nx, ny, nz],
        origin,
        voxel_size,
    })
}

/// 解码平滑软体网格（`SMES` 二进制：magic + vcount + icount + pos[3f] + normal[3f] + uv[2f] + indices[u32]）。
pub fn decode_smesh_bin(bytes: &[u8]) -> Option<(TriMesh, Vec<[f32; 2]>)> {
    const MAGIC: u32 = 0x5345_4d53; // "SMES"
    if bytes.len() < 12 {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let read_f32 = |off: usize| -> f32 {
        f32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    if read_u32(0) != MAGIC {
        return None;
    }
    let vc = read_u32(4) as usize;
    let ic = read_u32(8) as usize;
    let pos_off = 12usize;
    let nrm_off = pos_off + vc * 12;
    let uv_off = nrm_off + vc * 12;
    let idx_off = uv_off + vc * 8;
    if bytes.len() < idx_off + ic * 4 {
        return None;
    }
    let mut positions = Vec::with_capacity(vc);
    let mut normals = Vec::with_capacity(vc);
    let mut uvs = Vec::with_capacity(vc);
    for v in 0..vc {
        let p = pos_off + v * 12;
        positions.push([read_f32(p), read_f32(p + 4), read_f32(p + 8)]);
        let n = nrm_off + v * 12;
        normals.push([read_f32(n), read_f32(n + 4), read_f32(n + 8)]);
        let t = uv_off + v * 8;
        uvs.push([read_f32(t), read_f32(t + 4)]);
    }
    let mut indices = Vec::with_capacity(ic);
    for k in 0..ic {
        indices.push(read_u32(idx_off + k * 4));
    }
    Some((
        TriMesh {
            positions,
            normals,
            indices,
        },
        uvs,
    ))
}

/// 解码内置 RGBA8 纹理（16 字节头：magic=`RGBA`, width, height, pad）。
pub fn decode_rgba_asset(bytes: &[u8]) -> Option<(u32, u32, &[u8])> {
    const MAGIC: u32 = 0x4142_4752; // "RGBA"
    if bytes.len() < 16 {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    if read_u32(0) != MAGIC {
        return None;
    }
    let w = read_u32(4);
    let h = read_u32(8);
    let expected = (w as usize).checked_mul(h as usize)?.checked_mul(4)?;
    if bytes.len() < 16 + expected {
        return None;
    }
    Some((w, h, &bytes[16..16 + expected]))
}

pub fn elastic_colormap_rgba() -> &'static [u8] {
    include_bytes!("../../../assets/elastic/colormap.rgba")
}

pub fn duck_albedo_rgba() -> &'static [u8] {
    include_bytes!("../../../assets/buoyancy/duck_albedo.rgba")
}

pub fn duck_normal_rgba() -> &'static [u8] {
    include_bytes!("../../../assets/buoyancy/duck_normal.rgba")
}

pub fn duck_mr_rgba() -> &'static [u8] {
    include_bytes!("../../../assets/buoyancy/duck_mr.rgba")
}

/// 解码单原语 GLB v2（用于 `rubber-duck.glb`，含法线与 UV，零额外依赖）。
pub fn decode_rubber_duck_glb_with_uv(bytes: &[u8]) -> Option<(TriMesh, Vec<[f32; 2]>)> {
    if bytes.len() < 20 || &bytes[0..4] != b"glTF" {
        return None;
    }
    let read_u32 = |off: usize| -> u32 {
        u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap())
    };
    let json_len = read_u32(12) as usize;
    let bin_header = 20 + json_len;
    if bytes.len() < bin_header + 8 || &bytes[bin_header + 4..bin_header + 8] != b"BIN\0" {
        return None;
    }
    let bin_len = read_u32(bin_header) as usize;
    let bin_start = bin_header + 8;
    if bytes.len() < bin_start + bin_len {
        return None;
    }
    let bin = &bytes[bin_start..bin_start + bin_len];
    // 布局已核实：POSITION(0..29868, 2489 vec3f), NORMAL(29868..59736), UV(59736..79648), INDICES(79648..105376, 12864 u16)
    const VERTS: usize = 2489;
    const INDICES: usize = 12864;
    if bin.len() < 79648 + INDICES * 2 {
        return None;
    }
    let mut positions = Vec::with_capacity(VERTS);
    let mut normals = Vec::with_capacity(VERTS);
    let mut uvs = Vec::with_capacity(VERTS);
    for v in 0..VERTS {
        let p = v * 12;
        positions.push([
            f32::from_le_bytes(bin[p..p + 4].try_into().unwrap()),
            f32::from_le_bytes(bin[p + 4..p + 8].try_into().unwrap()),
            f32::from_le_bytes(bin[p + 8..p + 12].try_into().unwrap()),
        ]);
        let n = 29868 + v * 12;
        normals.push([
            f32::from_le_bytes(bin[n..n + 4].try_into().unwrap()),
            f32::from_le_bytes(bin[n + 4..n + 8].try_into().unwrap()),
            f32::from_le_bytes(bin[n + 8..n + 12].try_into().unwrap()),
        ]);
        let t = 59736 + v * 8;
        uvs.push([
            f32::from_le_bytes(bin[t..t + 4].try_into().unwrap()),
            f32::from_le_bytes(bin[t + 4..t + 8].try_into().unwrap()),
        ]);
    }
    let mut indices = Vec::with_capacity(INDICES);
    for k in 0..INDICES {
        let off = 79648 + k * 2;
        indices.push(u16::from_le_bytes(bin[off..off + 2].try_into().unwrap()) as u32);
    }
    Some((
        TriMesh {
            positions,
            normals,
            indices,
        },
        uvs,
    ))
}

#[allow(dead_code)]
pub fn decode_rubber_duck_glb(bytes: &[u8]) -> Option<TriMesh> {
    decode_rubber_duck_glb_with_uv(bytes).map(|(m, _)| m)
}

/// 加载平滑高分辨率软体网格与 UV（用于 Kenney 美食套件 + Poly Haven 小鸭 + Stanford Bunny）。
pub fn load_softbody_asset(asset_name: &str, target_size: f32, grounded: bool) -> (TriMesh, Vec<[f32; 2]>) {
    let (mut mesh, uvs) = match asset_name {
        "donut" => decode_smesh_bin(include_bytes!("../../../assets/elastic/donut.smesh.bin"))
            .unwrap_or_else(|| {
                let m = make_torus_mesh(0.32, 0.14, 24, 14);
                let uv = vec![[0.0; 2]; m.positions.len()];
                (m, uv)
            }),
        "banana" => decode_smesh_bin(include_bytes!("../../../assets/elastic/banana.smesh.bin"))
            .unwrap_or_else(|| {
                let m = make_banana_mesh();
                let uv = vec![[0.0; 2]; m.positions.len()];
                (m, uv)
            }),
        "croissant" => decode_smesh_bin(include_bytes!("../../../assets/elastic/croissant.smesh.bin"))
            .unwrap_or_else(|| {
                let m = make_croissant_mesh();
                let uv = vec![[0.0; 2]; m.positions.len()];
                (m, uv)
            }),
        "ginger-bread" => decode_smesh_bin(include_bytes!("../../../assets/elastic/ginger-bread.smesh.bin"))
            .unwrap_or_else(|| {
                let m = make_gingerbread_mesh();
                let uv = vec![[0.0; 2]; m.positions.len()];
                (m, uv)
            }),
        "duck" => decode_rubber_duck_glb_with_uv(include_bytes!("../../../assets/buoyancy/rubber-duck.glb"))
            .unwrap_or_else(|| {
                let m = make_duck_mesh();
                let uv = vec![[0.0; 2]; m.positions.len()];
                (m, uv)
            }),
        "bunny" => {
            let m = decode_bunny_mesh_bin(include_bytes!("../../../assets/honey/bunny.mesh.bin"))
                .unwrap_or_else(make_bunny_mesh);
            let uv = vec![[0.0; 2]; m.positions.len()];
            (m, uv)
        }
        _ => {
            let m = make_bunny_mesh();
            let uv = vec![[0.0; 2]; m.positions.len()];
            (m, uv)
        }
    };
    if grounded {
        mesh.normalize_grounded(target_size);
    } else {
        mesh.normalize_centered(target_size);
    }
    (mesh, uvs)
}

/// 加载内嵌的真实 Stanford Bunny 展示网格与预烘焙 48³ SDF（高度归一化为 0.42 m，底面 y=0）。
pub fn load_stanford_bunny_pair() -> (TriMesh, SdfData) {
    let mesh_bytes = include_bytes!("../../../assets/honey/bunny.mesh.bin");
    let sdf_bytes = include_bytes!("../../../assets/honey/bunny.sdf.bin");
    let mesh = decode_bunny_mesh_bin(mesh_bytes).unwrap_or_else(|| {
        let mut m = make_bunny_mesh();
        m.normalize_grounded(0.42);
        m
    });
    let sdf = decode_psdf_bin(sdf_bytes).unwrap_or_else(|| bake_mesh_to_sdf(&mesh, 28, 0.08));
    (mesh, sdf)
}

/// 加载内嵌的 CC0 / Stanford 真实资产（优先内嵌副本，失败回退程序化网格）。
#[allow(dead_code)]
pub fn load_asset_or_fallback(asset_name: &str, target_size: f32, grounded: bool) -> TriMesh {
    let mut mesh = match asset_name {
        "donut" => parse_obj_str(include_str!("../../../assets/elastic/donut.obj"))
            .unwrap_or_else(|| make_torus_mesh(0.32, 0.14, 24, 14)),
        "banana" => parse_obj_str(include_str!("../../../assets/elastic/banana.obj"))
            .unwrap_or_else(make_banana_mesh),
        "croissant" => parse_obj_str(include_str!("../../../assets/elastic/croissant.obj"))
            .unwrap_or_else(make_croissant_mesh),
        "ginger-bread" => parse_obj_str(include_str!("../../../assets/elastic/ginger-bread.obj"))
            .unwrap_or_else(make_gingerbread_mesh),
        "duck" => decode_rubber_duck_glb(include_bytes!("../../../assets/buoyancy/rubber-duck.glb"))
            .unwrap_or_else(make_duck_mesh),
        "bunny" => decode_bunny_mesh_bin(include_bytes!("../../../assets/honey/bunny.mesh.bin"))
            .unwrap_or_else(make_bunny_mesh),
        _ => make_bunny_mesh(),
    };
    if grounded {
        mesh.normalize_grounded(target_size);
    } else {
        mesh.normalize_centered(target_size);
    }
    mesh
}

/// 合并多个椭球/胶囊组件（用于内置兔子、小鸭、姜饼人等程序化封闭网格）。
fn append_ellipsoid(
    positions: &mut Vec<[f32; 3]>,
    indices: &mut Vec<u32>,
    center: [f32; 3],
    radii: [f32; 3],
    tilt_z: f32,
    stacks: u32,
    slices: u32,
) {
    let base = positions.len() as u32;
    let (s, c) = tilt_z.sin_cos();
    for i in 0..=stacks {
        let v = i as f32 / stacks as f32;
        let phi = v * PI;
        let sp = phi.sin();
        let cp = phi.cos();
        for j in 0..=slices {
            let u = j as f32 / slices as f32;
            let theta = u * 2.0 * PI;
            let lx = sp * theta.cos() * radii[0];
            let ly = cp * radii[1];
            let lz = sp * theta.sin() * radii[2];
            let rx = lx * c - ly * s;
            let ry = lx * s + ly * c;
            positions.push([center[0] + rx, center[1] + ry, center[2] + lz]);
        }
    }
    let stride = slices + 1;
    for i in 0..stacks {
        for j in 0..slices {
            let a = base + i * stride + j;
            let b = a + stride;
            indices.push(a);
            indices.push(b);
            indices.push(a + 1);
            indices.push(a + 1);
            indices.push(b);
            indices.push(b + 1);
        }
    }
}

pub fn make_sphere_mesh(radius: f32, stacks: u32, slices: u32) -> TriMesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    append_ellipsoid(
        &mut positions,
        &mut indices,
        [0.0; 3],
        [radius; 3],
        0.0,
        stacks,
        slices,
    );
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut m = TriMesh {
        positions,
        normals,
        indices,
    };
    m.recompute_normals();
    m
}

/// 倒角立方体网格（平直大面 + 仅在边缘 `bevel` 宽度内平滑过渡的真实倒角，零鼓包法线）。
pub fn make_beveled_box_mesh(hx: f32, hy: f32, hz: f32, bevel: f32) -> TriMesh {
    let b = bevel.min(hx * 0.35).min(hy * 0.35).min(hz * 0.35);
    if b <= 1e-4 {
        return make_box_mesh(hx, hy, hz);
    }
    let ix = hx - b;
    let iy = hy - b;
    let iz = hz - b;
    // 在每个面上显式布置 4 条采样带：[-h, -inner, +inner, +h]，确保大面法线 100% 平直且边缘产生锐利高光倒角
    let face_axes: [([f32; 3], [f32; 3], [f32; 3], f32, f32, f32); 6] = [
        ([0.0, 0.0, 1.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0], hx, hy, hz),
        ([0.0, 0.0, -1.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], hx, hy, hz),
        ([1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, 1.0, 0.0], hz, hy, hx),
        ([-1.0, 0.0, 0.0], [0.0, 0.0, 1.0], [0.0, 1.0, 0.0], hz, hy, hx),
        ([0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0], hx, hz, hy),
        ([0.0, -1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0], hx, hz, hy),
    ];
    let project = |p: [f32; 3], fallback_n: [f32; 3]| -> ([f32; 3], [f32; 3]) {
        let cx = p[0].clamp(-ix, ix);
        let cy = p[1].clamp(-iy, iy);
        let cz = p[2].clamp(-iz, iz);
        let dx = p[0] - cx;
        let dy = p[1] - cy;
        let dz = p[2] - cz;
        let l = (dx * dx + dy * dy + dz * dz).sqrt();
        if l < 1e-6 {
            return (p, fallback_n);
        }
        let n = [dx / l, dy / l, dz / l];
        ([cx + n[0] * b, cy + n[1] * b, cz + n[2] * b], n)
    };
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for (fnrm, uax, vax, uh, vh, fh) in face_axes {
        let ui = (uh - b).max(0.0);
        let vi = (vh - b).max(0.0);
        let us = [-uh, -ui, ui, uh];
        let vs = [-vh, -vi, vi, vh];
        let base = positions.len() as u32;
        for &tv in &vs {
            for &tu in &us {
                let raw = [
                    fnrm[0] * fh + uax[0] * tu + vax[0] * tv,
                    fnrm[1] * fh + uax[1] * tu + vax[1] * tv,
                    fnrm[2] * fh + uax[2] * tu + vax[2] * tv,
                ];
                let (p, n) = project(raw, fnrm);
                positions.push(p);
                normals.push(n);
            }
        }
        let stride = 4u32;
        for iv in 0..3u32 {
            for iu in 0..3u32 {
                let a = base + iv * stride + iu;
                let b_i = a + stride;
                indices.push(a);
                indices.push(a + 1);
                indices.push(b_i + 1);
                indices.push(a);
                indices.push(b_i + 1);
                indices.push(b_i);
            }
        }
    }
    TriMesh {
        positions,
        normals,
        indices,
    }
}

/// 车削圆形金属底座（对齐 stage.ts 的 `pedestal(radius)`，顶面位于 y=0，带阶梯倒角）。
pub fn make_lathe_pedestal_mesh(radius: f32, segs: u32) -> TriMesh {
    let segs = segs.max(16);
    let profile: [(f32, f32); 10] = [
        (0.0, -0.14),
        (radius - 0.07, -0.14),
        (radius - 0.05, -0.12),
        (radius - 0.05, -0.10),
        (radius - 0.01, -0.09),
        (radius, -0.075),
        (radius, -0.028),
        (radius - 0.012, -0.01),
        (radius - 0.035, 0.0),
        (0.0, 0.0),
    ];
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    for seg in 0..(profile.len() - 1) {
        let (r0, y0) = profile[seg];
        let (r1, y1) = profile[seg + 1];
        let dr = r1 - r0;
        let dy = y1 - y0;
        let nlen = (dr * dr + dy * dy).sqrt().max(1e-6);
        let (nr, ny) = (dy / nlen, -dr / nlen);
        let base = positions.len() as u32;
        for s in 0..=segs {
            let th = (s as f32 / segs as f32) * 2.0 * PI;
            let (ct, st) = (th.cos(), th.sin());
            let nrm = [nr * ct, ny, -nr * st];
            positions.push([r0 * ct, y0, -r0 * st]);
            normals.push(nrm);
            positions.push([r1 * ct, y1, -r1 * st]);
            normals.push(nrm);
        }
        for s in 0..segs {
            let a = base + s * 2;
            let b = base + (s + 1) * 2;
            indices.push(a);
            indices.push(b);
            indices.push(b + 1);
            indices.push(a);
            indices.push(b + 1);
            indices.push(a + 1);
        }
    }
    TriMesh {
        positions,
        normals,
        indices,
    }
}

/// 圆角一体式矩形框外壳（无拼缝接缝，用于水槽边框与圆角玻璃缸，对齐 stage.ts 的 basinRim / glassShell）。
pub fn make_rounded_rect_shell_mesh(
    outer_hx: f32,
    outer_hz: f32,
    wall_t: f32,
    height: f32,
    corner_r: f32,
    corner_segs: u32,
) -> TriMesh {
    let build_loop = |hx: f32, hz: f32, r: f32| -> Vec<[f32; 2]> {
        let rc = r.clamp(0.002, hx.min(hz) * 0.9);
        let mut pts = Vec::with_capacity((corner_segs as usize + 1) * 4);
        let centers = [
            (hx - rc, hz - rc, 0.0f32),
            (-hx + rc, hz - rc, PI * 0.5),
            (-hx + rc, -hz + rc, PI),
            (hx - rc, -hz + rc, PI * 1.5),
        ];
        for (cx, cz, a0) in centers {
            for s in 0..=corner_segs {
                let a = a0 + (s as f32 / corner_segs as f32) * (PI * 0.5);
                pts.push([cx + a.cos() * rc, cz + a.sin() * rc]);
            }
        }
        pts
    };
    let outer = build_loop(outer_hx, outer_hz, corner_r);
    let inner = build_loop(
        (outer_hx - wall_t).max(0.01),
        (outer_hz - wall_t).max(0.01),
        (corner_r - wall_t).max(0.002),
    );
    let n = outer.len();
    let hy = height * 0.5;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();

    // 侧壁辅助函数（flip=false 外壁，flip=true 内壁）
    let mut add_wall = |loop_pts: &[[f32; 2]], flip: bool| {
        let base = positions.len() as u32;
        for i in 0..n {
            let p = loop_pts[i];
            let next = loop_pts[(i + 1) % n];
            let prev = loop_pts[(i + n - 1) % n];
            let tx = next[0] - prev[0];
            let tz = next[1] - prev[1];
            let tl = (tx * tx + tz * tz).sqrt().max(1e-6);
            // loop 按 +X → +Z（顺时针俯视？检查：(hx, hz) 到 (-hx, hz) 切向 (-1, 0)，外法线 (0, +1) = (-tz, tx)）
            let (mut nx, mut nz) = (-tz / tl, tx / tl);
            if flip {
                nx = -nx;
                nz = -nz;
            }
            positions.push([p[0], -hy, p[1]]);
            normals.push([nx, 0.0, nz]);
            positions.push([p[0], hy, p[1]]);
            normals.push([nx, 0.0, nz]);
        }
        for i in 0..n {
            let ni = (i + 1) % n;
            let a = base + (i * 2) as u32;
            let b = base + (ni * 2) as u32;
            if flip {
                indices.extend_from_slice(&[a, a + 1, b + 1, a, b + 1, b]);
            } else {
                indices.extend_from_slice(&[a, b + 1, a + 1, a, b, b + 1]);
            }
        }
    };
    add_wall(&outer, false);
    add_wall(&inner, true);

    // 顶/底环面
    let mut add_cap = |y: f32, up: bool| {
        let base = positions.len() as u32;
        let ny = if up { 1.0 } else { -1.0 };
        for i in 0..n {
            positions.push([outer[i][0], y, outer[i][1]]);
            normals.push([0.0, ny, 0.0]);
            positions.push([inner[i][0], y, inner[i][1]]);
            normals.push([0.0, ny, 0.0]);
        }
        for i in 0..n {
            let ni = (i + 1) % n;
            let a = base + (i * 2) as u32;
            let b = base + (ni * 2) as u32;
            if up {
                indices.extend_from_slice(&[a, b, b + 1, a, b + 1, a + 1]);
            } else {
                indices.extend_from_slice(&[a, b + 1, b, a, a + 1, b + 1]);
            }
        }
    };
    add_cap(hy, true);
    add_cap(-hy, false);
    TriMesh {
        positions,
        normals,
        indices,
    }
}

/// 一体式圆角龙门拱架（对齐 stage.ts clothStand，无直角拼接缝）。
pub fn make_curved_arch_mesh(half_w: f32, height: f32, rail_w: f32, depth: f32, corner_r: f32) -> TriMesh {
    let segs = 8u32;
    let r_out = corner_r.min(half_w * 0.45).min(height * 0.35);
    let r_in = (r_out - rail_w).max(0.01);
    let mut outer = vec![[-half_w, 0.0f32], [-half_w, height - r_out]];
    for s in 1..=segs {
        let a = PI - (s as f32 / segs as f32) * (PI * 0.5);
        outer.push([-half_w + r_out + a.cos() * r_out, height - r_out + a.sin() * r_out]);
    }
    outer.push([half_w - r_out, height]);
    for s in 1..=segs {
        let a = PI * 0.5 - (s as f32 / segs as f32) * (PI * 0.5);
        outer.push([half_w - r_out + a.cos() * r_out, height - r_out + a.sin() * r_out]);
    }
    outer.push([half_w, 0.0]);

    let iw = half_w - rail_w;
    let ih = height - rail_w;
    let mut inner = vec![[-iw, 0.0f32], [-iw, ih - r_in]];
    for s in 1..=segs {
        let a = PI - (s as f32 / segs as f32) * (PI * 0.5);
        inner.push([-iw + r_in + a.cos() * r_in, ih - r_in + a.sin() * r_in]);
    }
    inner.push([iw - r_in, ih]);
    for s in 1..=segs {
        let a = PI * 0.5 - (s as f32 / segs as f32) * (PI * 0.5);
        inner.push([iw - r_in + a.cos() * r_in, ih - r_in + a.sin() * r_in]);
    }
    inner.push([iw, 0.0]);

    let hz = depth * 0.5;
    let m = outer.len();
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    // 前后正背面
    for (z, nz) in [(hz, 1.0f32), (-hz, -1.0f32)] {
        let base = positions.len() as u32;
        for i in 0..m {
            positions.push([outer[i][0], outer[i][1], z]);
            normals.push([0.0, 0.0, nz]);
            positions.push([inner[i][0], inner[i][1], z]);
            normals.push([0.0, 0.0, nz]);
        }
        for i in 0..(m - 1) {
            let a = base + (i * 2) as u32;
            let b = a + 2;
            if nz > 0.0 {
                indices.extend_from_slice(&[a, a + 1, b + 1, a, b + 1, b]);
            } else {
                indices.extend_from_slice(&[a, b + 1, a + 1, a, b, b + 1]);
            }
        }
    }
    // 外/内侧沿轮廓扫掠
    let mut add_strip = |pts: &[[f32; 2]], flip: bool| {
        let base = positions.len() as u32;
        for i in 0..m {
            let p = pts[i];
            let next = pts[(i + 1).min(m - 1)];
            let prev = pts[i.saturating_sub(1)];
            let tx = next[0] - prev[0];
            let ty = next[1] - prev[1];
            let tl = (tx * tx + ty * ty).sqrt().max(1e-6);
            let (mut nx, mut ny) = (-ty / tl, tx / tl);
            if flip {
                nx = -nx;
                ny = -ny;
            }
            positions.push([p[0], p[1], -hz]);
            normals.push([nx, ny, 0.0]);
            positions.push([p[0], p[1], hz]);
            normals.push([nx, ny, 0.0]);
        }
        for i in 0..(m - 1) {
            let a = base + (i * 2) as u32;
            let b = a + 2;
            if flip {
                indices.extend_from_slice(&[a, a + 1, b + 1, a, b + 1, b]);
            } else {
                indices.extend_from_slice(&[a, b + 1, a + 1, a, b, b + 1]);
            }
        }
    };
    add_strip(&outer, false);
    add_strip(&inner, true);
    TriMesh {
        positions,
        normals,
        indices,
    }
}

/// 圆柱网格（用于支撑脚、转轴枢纽、金属喷嘴与篷布圆立柱）。
pub fn make_cylinder_mesh(r_top: f32, r_bot: f32, height: f32, segs: u32) -> TriMesh {
    let hy = height * 0.5;
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut indices = Vec::new();
    let slope_y = (r_bot - r_top) / height.max(1e-5);
    let n_len = (1.0 + slope_y * slope_y).sqrt();
    let base = 0u32;
    for i in 0..=segs {
        let th = i as f32 / segs as f32 * 2.0 * PI;
        let (s, c) = th.sin_cos();
        positions.push([c * r_bot, -hy, s * r_bot]);
        normals.push([c / n_len, slope_y / n_len, s / n_len]);
        positions.push([c * r_top, hy, s * r_top]);
        normals.push([c / n_len, slope_y / n_len, s / n_len]);
    }
    for i in 0..segs {
        let a = base + i * 2;
        indices.push(a);
        indices.push(a + 1);
        indices.push(a + 3);
        indices.push(a);
        indices.push(a + 3);
        indices.push(a + 2);
    }
    // 顶/底圆盖
    let top_c = positions.len() as u32;
    positions.push([0.0, hy, 0.0]);
    normals.push([0.0, 1.0, 0.0]);
    for i in 0..=segs {
        let th = i as f32 / segs as f32 * 2.0 * PI;
        positions.push([th.cos() * r_top, hy, th.sin() * r_top]);
        normals.push([0.0, 1.0, 0.0]);
    }
    for i in 0..segs {
        indices.push(top_c);
        indices.push(top_c + 1 + i + 1);
        indices.push(top_c + 1 + i);
    }
    let bot_c = positions.len() as u32;
    positions.push([0.0, -hy, 0.0]);
    normals.push([0.0, -1.0, 0.0]);
    for i in 0..=segs {
        let th = i as f32 / segs as f32 * 2.0 * PI;
        positions.push([th.cos() * r_bot, -hy, th.sin() * r_bot]);
        normals.push([0.0, -1.0, 0.0]);
    }
    for i in 0..segs {
        indices.push(bot_c);
        indices.push(bot_c + 1 + i);
        indices.push(bot_c + 1 + i + 1);
    }
    TriMesh {
        positions,
        normals,
        indices,
    }
}

pub fn make_box_mesh(hx: f32, hy: f32, hz: f32) -> TriMesh {
    let faces = [
        ([0.0, 0.0, 1.0], [[-hx, -hy, hz], [hx, -hy, hz], [hx, hy, hz], [-hx, hy, hz]]),
        ([0.0, 0.0, -1.0], [[hx, -hy, -hz], [-hx, -hy, -hz], [-hx, hy, -hz], [hx, hy, -hz]]),
        ([1.0, 0.0, 0.0], [[hx, -hy, hz], [hx, -hy, -hz], [hx, hy, -hz], [hx, hy, hz]]),
        ([-1.0, 0.0, 0.0], [[-hx, -hy, -hz], [-hx, -hy, hz], [-hx, hy, hz], [-hx, hy, -hz]]),
        ([0.0, 1.0, 0.0], [[-hx, hy, hz], [hx, hy, hz], [hx, hy, -hz], [-hx, hy, -hz]]),
        ([0.0, -1.0, 0.0], [[-hx, -hy, -hz], [hx, -hy, -hz], [hx, -hy, hz], [-hx, -hy, hz]]),
    ];
    let mut positions = Vec::with_capacity(24);
    let mut normals = Vec::with_capacity(24);
    let mut indices = Vec::with_capacity(36);
    for (n, verts) in faces {
        let base = positions.len() as u32;
        for v in verts {
            positions.push(v);
            normals.push(n);
        }
        indices.extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    TriMesh {
        positions,
        normals,
        indices,
    }
}

pub fn make_torus_mesh(major: f32, minor: f32, seg_u: u32, seg_v: u32) -> TriMesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    for i in 0..=seg_u {
        let u = (i as f32 / seg_u as f32) * 2.0 * PI;
        let (su, cu) = u.sin_cos();
        for j in 0..=seg_v {
            let v = (j as f32 / seg_v as f32) * 2.0 * PI;
            let (sv, cv) = v.sin_cos();
            let r = major + minor * cv;
            positions.push([r * cu, minor * sv, r * su]);
        }
    }
    let stride = seg_v + 1;
    for i in 0..seg_u {
        for j in 0..seg_v {
            let a = i * stride + j;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut m = TriMesh {
        positions,
        normals,
        indices,
    };
    m.recompute_normals();
    m
}

pub fn make_banana_mesh() -> TriMesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let segs = 14u32;
    let ring = 10u32;
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let ang = (t - 0.5) * 1.45;
        let cx = ang.sin() * 0.42;
        let cy = (1.0 - ang.cos()) * 0.38;
        let r = (0.085 * (t * PI).sin().powf(0.55)).max(0.012);
        let tx = ang.cos();
        let ty = ang.sin();
        let nx = -ty;
        let ny = tx;
        for j in 0..=ring {
            let phi = (j as f32 / ring as f32) * 2.0 * PI;
            let (sp, cp) = phi.sin_cos();
            positions.push([cx + nx * r * cp, cy + ny * r * cp, r * sp]);
        }
    }
    let stride = ring + 1;
    for i in 0..segs {
        for j in 0..ring {
            let a = i * stride + j;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut m = TriMesh {
        positions,
        normals,
        indices,
    };
    m.recompute_normals();
    m
}

pub fn make_croissant_mesh() -> TriMesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    let segs = 16u32;
    let ring = 10u32;
    for i in 0..=segs {
        let t = i as f32 / segs as f32;
        let ang = (t - 0.5) * 2.3;
        let cx = ang.sin() * 0.28;
        let cz = -ang.cos() * 0.24;
        let r = (0.11 * (t * PI).sin().powf(0.65)).max(0.015);
        for j in 0..=ring {
            let phi = (j as f32 / ring as f32) * 2.0 * PI;
            let (sp, cp) = phi.sin_cos();
            positions.push([
                cx + ang.sin() * r * cp,
                r * sp,
                cz - ang.cos() * r * cp,
            ]);
        }
    }
    let stride = ring + 1;
    for i in 0..segs {
        for j in 0..ring {
            let a = i * stride + j;
            let b = a + stride;
            indices.extend_from_slice(&[a, b, a + 1, a + 1, b, b + 1]);
        }
    }
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut m = TriMesh {
        positions,
        normals,
        indices,
    };
    m.recompute_normals();
    m
}

pub fn make_gingerbread_mesh() -> TriMesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    // 躯干、头、双臂、双腿
    append_ellipsoid(&mut positions, &mut indices, [0.0, 0.0, 0.0], [0.16, 0.20, 0.07], 0.0, 10, 14);
    append_ellipsoid(&mut positions, &mut indices, [0.0, 0.28, 0.0], [0.12, 0.12, 0.08], 0.0, 10, 14);
    append_ellipsoid(&mut positions, &mut indices, [-0.22, 0.08, 0.0], [0.14, 0.06, 0.06], 0.25, 8, 12);
    append_ellipsoid(&mut positions, &mut indices, [0.22, 0.08, 0.0], [0.14, 0.06, 0.06], -0.25, 8, 12);
    append_ellipsoid(&mut positions, &mut indices, [-0.10, -0.26, 0.0], [0.07, 0.15, 0.06], -0.15, 8, 12);
    append_ellipsoid(&mut positions, &mut indices, [0.10, -0.26, 0.0], [0.07, 0.15, 0.06], 0.15, 8, 12);
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut m = TriMesh {
        positions,
        normals,
        indices,
    };
    m.recompute_normals();
    m
}

pub fn make_duck_mesh() -> TriMesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    // 身体、头、嘴、尾
    append_ellipsoid(&mut positions, &mut indices, [0.0, 0.0, 0.0], [0.24, 0.16, 0.18], 0.0, 12, 16);
    append_ellipsoid(&mut positions, &mut indices, [0.16, 0.20, 0.0], [0.12, 0.12, 0.11], 0.0, 10, 14);
    append_ellipsoid(&mut positions, &mut indices, [0.29, 0.19, 0.0], [0.08, 0.035, 0.06], 0.0, 8, 10);
    append_ellipsoid(&mut positions, &mut indices, [-0.22, 0.11, 0.0], [0.09, 0.06, 0.07], 0.45, 8, 10);
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut m = TriMesh {
        positions,
        normals,
        indices,
    };
    m.recompute_normals();
    m
}

pub fn make_bunny_mesh() -> TriMesh {
    let mut positions = Vec::new();
    let mut indices = Vec::new();
    // 身体、胸、头、两只长耳、尾巴
    append_ellipsoid(&mut positions, &mut indices, [0.0, 0.22, 0.0], [0.26, 0.22, 0.20], -0.15, 14, 18);
    append_ellipsoid(&mut positions, &mut indices, [0.16, 0.42, 0.0], [0.15, 0.14, 0.14], 0.0, 12, 16);
    append_ellipsoid(&mut positions, &mut indices, [0.10, 0.63, -0.06], [0.055, 0.17, 0.04], 0.28, 10, 12);
    append_ellipsoid(&mut positions, &mut indices, [0.10, 0.63, 0.06], [0.055, 0.17, 0.04], 0.22, 10, 12);
    append_ellipsoid(&mut positions, &mut indices, [-0.25, 0.18, 0.0], [0.08, 0.08, 0.08], 0.0, 8, 10);
    let normals = vec![[0.0, 1.0, 0.0]; positions.len()];
    let mut m = TriMesh {
        positions,
        normals,
        indices,
    };
    m.recompute_normals();
    m
}

#[derive(Clone, Debug)]
pub struct SdfData {
    pub data: Vec<f32>,
    pub resolution: [u32; 3],
    pub origin: [f32; 3],
    pub voxel_size: [f32; 3],
}

/// CPU 点到三角形最近距离平方。
fn point_triangle_dist_sq(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    let sub = |u: [f32; 3], v: [f32; 3]| [u[0] - v[0], u[1] - v[1], u[2] - v[2]];
    let dot = |u: [f32; 3], v: [f32; 3]| u[0] * v[0] + u[1] * v[1] + u[2] * v[2];
    let ab = sub(b, a);
    let ac = sub(c, a);
    let ap = sub(p, a);

    let d1 = dot(ab, ap);
    let d2 = dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return dot(ap, ap);
    }

    let bp = sub(p, b);
    let d3 = dot(ab, bp);
    let d4 = dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return dot(bp, bp);
    }

    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [a[0] + v * ab[0], a[1] + v * ab[1], a[2] + v * ab[2]];
        let d = sub(p, q);
        return dot(d, d);
    }

    let cp = sub(p, c);
    let d5 = dot(ab, cp);
    let d6 = dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return dot(cp, cp);
    }

    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [a[0] + w * ac[0], a[1] + w * ac[1], a[2] + w * ac[2]];
        let d = sub(p, q);
        return dot(d, d);
    }

    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let bc = sub(c, b);
        let q = [b[0] + w * bc[0], b[1] + w * bc[1], b[2] + w * bc[2]];
        let d = sub(p, q);
        return dot(d, d);
    }

    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    let d = sub(p, q);
    dot(d, d)
}

/// 射线 (+X) 与三角形相交测试（用于奇偶性内外判定）。
pub fn ray_x_intersects_triangle(p: [f32; 3], a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> bool {
    let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
    // dir = (1, 0, 0) => h = dir x e2 = (0, -e2.z, e2.y)
    let h = [0.0, -e2[2], e2[1]];
    let det = e1[1] * h[1] + e1[2] * h[2];
    if det.abs() < 1e-9 {
        return false;
    }
    let inv_det = 1.0 / det;
    let s = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let u = inv_det * (s[1] * h[1] + s[2] * h[2]);
    if !(0.0..=1.0).contains(&u) {
        return false;
    }
    let q = [
        s[1] * e1[2] - s[2] * e1[1],
        s[2] * e1[0] - s[0] * e1[2],
        s[0] * e1[1] - s[1] * e1[0],
    ];
    let v = inv_det * q[0];
    if v < 0.0 || u + v > 1.0 {
        return false;
    }
    let t = inv_det * (e2[0] * q[0] + e2[1] * q[1] + e2[2] * q[2]);
    t > 1e-6
}

/// CPU 烘焙网格到均匀体素 SDF（内部为负，外部为正）。
pub fn bake_mesh_to_sdf(mesh: &TriMesh, max_res: u32, padding: f32) -> SdfData {
    let (bmin, bmax) = mesh.bounds();
    let origin = [bmin[0] - padding, bmin[1] - padding, bmin[2] - padding];
    let extent = [
        (bmax[0] - bmin[0] + 2.0 * padding).max(1e-4),
        (bmax[1] - bmin[1] + 2.0 * padding).max(1e-4),
        (bmax[2] - bmin[2] + 2.0 * padding).max(1e-4),
    ];
    let max_ext = extent[0].max(extent[1]).max(extent[2]);
    let res_max = max_res.clamp(8, 48);
    let h = max_ext / res_max as f32;
    let nx = ((extent[0] / h).ceil() as u32).clamp(6, res_max);
    let ny = ((extent[1] / h).ceil() as u32).clamp(6, res_max);
    let nz = ((extent[2] / h).ceil() as u32).clamp(6, res_max);
    let voxel_size = [extent[0] / nx as f32, extent[1] / ny as f32, extent[2] / nz as f32];

    let tris: Vec<([f32; 3], [f32; 3], [f32; 3], [f32; 3], [f32; 3])> = mesh
        .indices
        .chunks_exact(3)
        .map(|tri| {
            let a = mesh.positions[tri[0] as usize];
            let b = mesh.positions[tri[1] as usize];
            let c = mesh.positions[tri[2] as usize];
            let tmin = [
                a[0].min(b[0]).min(c[0]),
                a[1].min(b[1]).min(c[1]),
                a[2].min(b[2]).min(c[2]),
            ];
            let tmax = [
                a[0].max(b[0]).max(c[0]),
                a[1].max(b[1]).max(c[1]),
                a[2].max(b[2]).max(c[2]),
            ];
            (a, b, c, tmin, tmax)
        })
        .collect();

    let mut data = vec![0.0f32; (nx * ny * nz) as usize];
    for iz in 0..nz {
        let pz = origin[2] + (iz as f32 + 0.5) * voxel_size[2];
        for iy in 0..ny {
            let py = origin[1] + (iy as f32 + 0.5) * voxel_size[1];
            // 轻微偏移 y/z 避免射线正好打在三角形顶点或边上
            let ray_y = py + 1.37e-5;
            let ray_z = pz + 2.11e-5;
            for ix in 0..nx {
                let px = origin[0] + (ix as f32 + 0.5) * voxel_size[0];
                let p = [px, py, pz];
                let mut best_d2 = f32::INFINITY;
                let mut hits = 0u32;
                for &(a, b, c, tmin, tmax) in &tris {
                    // 射线相交快速过滤
                    if ray_y >= tmin[1]
                        && ray_y <= tmax[1]
                        && ray_z >= tmin[2]
                        && ray_z <= tmax[2]
                        && tmax[0] >= px
                        && ray_x_intersects_triangle([px, ray_y, ray_z], a, b, c)
                    {
                        hits += 1;
                    }
                    // 包围盒下界剪枝
                    let dx = (tmin[0] - px).max(0.0).max(px - tmax[0]);
                    let dy = (tmin[1] - py).max(0.0).max(py - tmax[1]);
                    let dz = (tmin[2] - pz).max(0.0).max(pz - tmax[2]);
                    if dx * dx + dy * dy + dz * dz >= best_d2 {
                        continue;
                    }
                    let d2 = point_triangle_dist_sq(p, a, b, c);
                    if d2 < best_d2 {
                        best_d2 = d2;
                    }
                }
                let dist = best_d2.sqrt();
                let sign = if hits % 2 == 1 { -1.0 } else { 1.0 };
                data[((iz * ny + iy) * nx + ix) as usize] = sign * dist;
            }
        }
    }

    SdfData {
        data,
        resolution: [nx, ny, nz],
        origin,
        voxel_size,
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct SdfUniform {
    count: u32,
    nx: u32,
    ny: u32,
    nz: u32,
    origin: [f32; 4],
    voxel_size: [f32; 4],
    position: [f32; 4],
    rot_row0: [f32; 4],
    rot_row1: [f32; 4],
    rot_row2: [f32; 4],
}

pub struct SdfCollider {
    pub sdf: SdfData,
    pub position: [f32; 3],
    pub scale: f32,
    pub thickness: f32,
    pub mu_s: f32,
    pub mu_k: f32,
    pub rot_rows: [[f32; 3]; 3],
    uniform_buf: wgpu::Buffer,
    _grid_buf: wgpu::Buffer,
    bg: wgpu::BindGroup,
    pipeline: wgpu::ComputePipeline,
}

impl SdfCollider {
    pub fn new(
        particles: &ParticleSystem,
        queue: &wgpu::Queue,
        sdf: SdfData,
        position: [f32; 3],
        scale: f32,
        thickness: f32,
        mu_s: f32,
        mu_k: f32,
    ) -> Self {
        let device = &particles.device;
        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sdf.uniform"),
            size: std::mem::size_of::<SdfUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let grid_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sdf.grid"),
            size: (sdf.data.len().max(1) * 4) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&grid_buf, 0, bytemuck::cast_slice(&sdf.data));

        let u_ent = |b: u32| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let s_ent = |b: u32, ro: bool| wgpu::BindGroupLayoutEntry {
            binding: b,
            visibility: wgpu::ShaderStages::COMPUTE,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Storage { read_only: ro },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sdf.bgl"),
            entries: &[
                u_ent(0),
                s_ent(1, true),
                s_ent(2, true),
                s_ent(3, false),
                s_ent(4, false),
                s_ent(5, true),
            ],
        });
        let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sdf.bg"),
            layout: &bgl,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: uniform_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: grid_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: particles.positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: particles.predicted_positions.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 4, resource: particles.velocities.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 5, resource: particles.inv_mass.as_entire_binding() },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("sdf.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("../../shaders/sdf_collide.wgsl").into()),
        });
        let pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("sdf.pl"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("sdf.solve"),
            layout: Some(&pl),
            module: &shader,
            entry_point: Some("solve_sdf"),
            compilation_options: Default::default(),
            cache: None,
        });

        Self {
            sdf,
            position,
            scale: scale.max(1e-4),
            thickness,
            mu_s,
            mu_k,
            rot_rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            uniform_buf,
            _grid_buf: grid_buf,
            bg,
            pipeline,
        }
    }

    pub fn encode_solve(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        particles: &ParticleSystem,
        dt: f32,
    ) {
        let u = SdfUniform {
            count: particles.capacity,
            nx: self.sdf.resolution[0],
            ny: self.sdf.resolution[1],
            nz: self.sdf.resolution[2],
            origin: [self.sdf.origin[0], self.sdf.origin[1], self.sdf.origin[2], self.scale],
            voxel_size: [
                self.sdf.voxel_size[0],
                self.sdf.voxel_size[1],
                self.sdf.voxel_size[2],
                1.0 / self.scale,
            ],
            position: [
                self.position[0],
                self.position[1],
                self.position[2],
                particles.particle_radius + self.thickness,
            ],
            rot_row0: [self.rot_rows[0][0], self.rot_rows[0][1], self.rot_rows[0][2], self.mu_s],
            rot_row1: [self.rot_rows[1][0], self.rot_rows[1][1], self.rot_rows[1][2], self.mu_k],
            rot_row2: [self.rot_rows[2][0], self.rot_rows[2][1], self.rot_rows[2][2], dt],
        };
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&u));
        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("sdf.solve"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.bg, &[]);
        pass.dispatch_workgroups(particles.capacity.div_ceil(64), 1, 1);
    }
}
