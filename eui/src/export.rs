//! 带控件归属的 UI 网格快照与 glTF 2.0 导出。

use std::collections::HashMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use cell_graphics::{GlyphQuad, UiMesh, UiMeshBuilder, Vertex};
use image::{ImageBuffer, ImageFormat, Rgba};
use math::{Color32, Vec2, gamma_u8_from_linear_f32, linear_f32_from_gamma_u8};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::renderer::CapturedWidgetSpan;

/// 导出时拥有的图集像素副本，独立于活动 Scene 的资源借用。
#[derive(Clone, Debug)]
pub struct UiAtlasPixels {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// 诊断捕获中的一个控件节点，拥有其独立网格与父身份和绘制顺序。
#[derive(Clone, Debug)]
pub struct UiMeshNode {
    pub id: Uuid,
    pub widget_type: String,
    pub parent: Option<Uuid>,
    pub mesh: UiMesh,
    pub paint_order: usize,
}

/// 显式导出快照中的单段连续绘制区间（保持三角与字形的控件级绘制顺序）。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PaintRun {
    pub index_start: usize,
    pub index_end: usize,
    pub glyph_start: usize,
    pub glyph_end: usize,
}

/// 显式导出快照，拥有组合网格、控件层级及图集像素副本；不参与普通帧缓存。
#[derive(Clone, Debug)]
pub struct UiMeshSnapshot {
    pub viewport_size: Vec2,
    pub combined_mesh: UiMesh,
    pub nodes: Vec<UiMeshNode>,
    pub font_atlas: UiAtlasPixels,
    pub image_atlas: UiAtlasPixels,
    pub(crate) paint_runs: Vec<PaintRun>,
}

/// 一次 glTF 导出的产物路径与数量回执，不承担场景或资源生命周期。
#[derive(Clone, Debug)]
pub struct UiGltfExport {
    pub gltf_path: PathBuf,
    pub binary_path: PathBuf,
    pub baked_texture_path: PathBuf,
    pub font_atlas_path: PathBuf,
    pub image_atlas_path: PathBuf,
    pub node_count: usize,
    pub mesh_count: usize,
}

impl UiMeshSnapshot {
    pub(crate) fn from_capture(
        viewport_size: Vec2,
        combined_mesh: UiMesh,
        spans: Vec<CapturedWidgetSpan>,
        font_dimensions: (u32, u32),
        font_pixels: Vec<u8>,
        image_dimensions: (u32, u32),
        image_pixels: Vec<u8>,
    ) -> Self {
        let mut nodes = Vec::<UiMeshNode>::new();
        let mut node_by_id = HashMap::<Uuid, usize>::new();

        for (span_index, span) in spans.iter().enumerate() {
            let child_spans = spans
                .iter()
                .filter(|candidate| candidate.parent == Some(span_index))
                .collect::<Vec<_>>();
            let own_mesh = extract_owned_mesh(&combined_mesh, span, &child_spans);
            let parent = span.parent.map(|parent| spans[parent].id);
            if let Some(&node_index) = node_by_id.get(&span.id) {
                let node = &mut nodes[node_index];
                append_mesh(&mut node.mesh, &own_mesh);
                if node.parent.is_none() {
                    node.parent = parent;
                }
            } else {
                node_by_id.insert(span.id, nodes.len());
                nodes.push(UiMeshNode {
                    id: span.id,
                    widget_type: short_type_name(span.widget_type).to_owned(),
                    parent,
                    mesh: own_mesh,
                    paint_order: span_index,
                });
            }
        }

        let paint_runs = build_paint_runs(
            &spans,
            combined_mesh.indices.len(),
            combined_mesh.glyphs.len(),
        );

        Self {
            viewport_size,
            combined_mesh,
            nodes,
            font_atlas: UiAtlasPixels {
                width: font_dimensions.0,
                height: font_dimensions.1,
                pixels: font_pixels,
            },
            image_atlas: UiAtlasPixels {
                width: image_dimensions.0,
                height: image_dimensions.1,
                pixels: image_pixels,
            },
            paint_runs,
        }
    }

    /// 使用内置 CPU 软件光栅化器将当前快照渲染为 RGBA8 像素缓冲区（宽、高、RGBA 字节）。
    /// `background` 为 sRGB 预合成底色 `[r, g, b, a]`（例如 `[18, 22, 30, 255]` 或透明 `[0, 0, 0, 0]`）。
    pub fn rasterize_rgba(&self, background: [u8; 4]) -> (u32, u32, Vec<u8>) {
        let baked = bake_ui_with_background(self, background);
        let width = baked.width();
        let height = baked.height();
        (width, height, baked.into_raw())
    }

    /// 使用内置 CPU 软件光栅化器将当前快照直接保存为 PNG 文件，并返回图像尺寸 `(width, height)`。
    pub fn write_png(&self, path: impl AsRef<Path>, background: [u8; 4]) -> io::Result<(u32, u32)> {
        let (width, height, rgba) = self.rasterize_rgba(background);
        save_rgba_png(path, width, height, &rgba)?;
        Ok((width, height))
    }

    /// 写出适合 Blender 的 glTF 场景。每个控件对应一个节点；
    /// 有绘制输出的控件拥有一个 mesh，仅布局控件保留为空节点。
    pub fn write_gltf(&self, path: impl AsRef<Path>) -> io::Result<UiGltfExport> {
        if !self.combined_mesh.paint_images.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "GPU-prepared vector/raster images require an explicit baked snapshot before glTF export",
            ));
        }
        let gltf_path = path.as_ref();
        if let Some(parent) = gltf_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let stem = gltf_path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("current-ui");
        let parent = gltf_path.parent().unwrap_or_else(|| Path::new("."));
        let binary_path = parent.join(format!("{stem}.bin"));
        let baked_texture_path = parent.join(format!("{stem}-baked.png"));
        let font_atlas_path = parent.join(format!("{stem}-font-atlas.png"));
        let image_atlas_path = parent.join(format!("{stem}-image-atlas.png"));

        let baked = bake_ui(self);
        save_rgba(
            &baked_texture_path,
            baked.width(),
            baked.height(),
            baked.as_raw(),
        )?;
        save_font_atlas(&font_atlas_path, &self.font_atlas)?;
        save_rgba(
            &image_atlas_path,
            self.image_atlas.width,
            self.image_atlas.height,
            &self.image_atlas.pixels,
        )?;

        let mut binary = BinaryDocument::default();
        let mut meshes = Vec::<Value>::new();
        let mut mesh_for_node = vec![None; self.nodes.len()];
        for (node_index, node) in self.nodes.iter().enumerate() {
            let geometry = export_geometry(node, self.viewport_size);
            if geometry.indices.is_empty() {
                continue;
            }
            let positions = binary.push_f32_vec3(&geometry.positions, Some(34962), true);
            let baked_uvs = binary.push_f32_vec2(&geometry.baked_uvs, Some(34962));
            let source_uvs = binary.push_f32_vec2(&geometry.source_uvs, Some(34962));
            let colors = binary.push_f32_vec4(&geometry.colors, Some(34962));
            let modes = binary.push_f32_scalar(&geometry.modes, Some(34962));
            let data = binary.push_f32_vec4(&geometry.data, Some(34962));
            let clips_min = binary.push_f32_vec2(&geometry.clips_min, Some(34962));
            let clips_max = binary.push_f32_vec2(&geometry.clips_max, Some(34962));
            let indices = binary.push_u32_scalar(&geometry.indices, Some(34963));
            let mesh_index = meshes.len();
            mesh_for_node[node_index] = Some(mesh_index);
            meshes.push(json!({
                "name": node_name(node),
                "primitives": [{
                    "attributes": {
                        "POSITION": positions,
                        "TEXCOORD_0": baked_uvs,
                        "TEXCOORD_1": source_uvs,
                        "_EUI_COLOR": colors,
                        "_EUI_MODE": modes,
                        "_EUI_DATA": data,
                        "_EUI_CLIP_MIN": clips_min,
                        "_EUI_CLIP_MAX": clips_max
                    },
                    "indices": indices,
                    "material": 0,
                    "mode": 4
                }]
            }));
        }

        let index_by_id = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| (node.id, index))
            .collect::<HashMap<_, _>>();
        let mut children = vec![Vec::<usize>::new(); self.nodes.len()];
        let mut roots = Vec::<usize>::new();
        for (index, node) in self.nodes.iter().enumerate() {
            if let Some(parent) = node
                .parent
                .and_then(|parent| index_by_id.get(&parent).copied())
            {
                children[parent].push(index);
            } else {
                roots.push(index);
            }
        }
        let nodes = self
            .nodes
            .iter()
            .enumerate()
            .map(|(index, node)| {
                let mut value = json!({
                    "name": node_name(node),
                    "extras": {
                        "eui_type": node.widget_type,
                        "eui_id": node.id.to_string(),
                        "eui_paint_order": node.paint_order,
                        "eui_has_mesh": mesh_for_node[index].is_some()
                    }
                });
                if let Some(mesh) = mesh_for_node[index] {
                    value["mesh"] = json!(mesh);
                }
                if !children[index].is_empty() {
                    value["children"] = json!(children[index]);
                }
                value
            })
            .collect::<Vec<_>>();

        fs::write(&binary_path, &binary.bytes)?;
        let document = json!({
            "asset": { "version": "2.0", "generator": "Cell EUI" },
            "extensionsUsed": ["KHR_materials_unlit"],
            "scene": 0,
            "scenes": [{ "name": "EUI", "nodes": roots }],
            "nodes": nodes,
            "meshes": meshes,
            "materials": [{
                "name": "EUI Baked Appearance",
                "doubleSided": true,
                "alphaMode": "BLEND",
                "pbrMetallicRoughness": {
                    "baseColorTexture": { "index": 0, "texCoord": 0 },
                    "metallicFactor": 0.0,
                    "roughnessFactor": 1.0
                },
                "extensions": { "KHR_materials_unlit": {} }
            }],
            "samplers": [{ "magFilter": 9729, "minFilter": 9729, "wrapS": 33071, "wrapT": 33071 }],
            "textures": [{ "sampler": 0, "source": 0 }],
            "images": [{ "name": "EUI Baked Appearance", "uri": file_name(&baked_texture_path) }],
            "buffers": [{ "byteLength": binary.bytes.len(), "uri": file_name(&binary_path) }],
            "bufferViews": binary.views,
            "accessors": binary.accessors,
            "extras": {
                "eui_viewport": [self.viewport_size.x, self.viewport_size.y],
                "eui_coordinate_system": "screen pixels, +X right, source +Y down; glTF positions use -Y",
                "eui_font_atlas": file_name(&font_atlas_path),
                "eui_image_atlas": file_name(&image_atlas_path),
                "eui_source_uv_attribute": "TEXCOORD_1",
                "eui_shader_attributes": ["_EUI_COLOR", "_EUI_MODE", "_EUI_DATA", "_EUI_CLIP_MIN", "_EUI_CLIP_MAX"]
            }
        });
        let json = serde_json::to_vec_pretty(&document).map_err(io::Error::other)?;
        fs::write(gltf_path, json)?;

        Ok(UiGltfExport {
            gltf_path: gltf_path.to_owned(),
            binary_path,
            baked_texture_path,
            font_atlas_path,
            image_atlas_path,
            node_count: self.nodes.len(),
            mesh_count: mesh_for_node.iter().filter(|mesh| mesh.is_some()).count(),
        })
    }
}

fn extract_owned_mesh(
    mesh: &UiMesh,
    span: &CapturedWidgetSpan,
    children: &[&CapturedWidgetSpan],
) -> UiMesh {
    let mut output = UiMesh {
        font_mapping: mesh.font_mapping,
        image_mapping: mesh.image_mapping,
        ..UiMesh::default()
    };
    let mut vertices = HashMap::<u32, u32>::new();
    for face_start in (span.index_start..span.index_end).step_by(3) {
        if children
            .iter()
            .any(|child| face_start >= child.index_start && face_start < child.index_end)
        {
            continue;
        }
        let face = &mesh.indices[face_start..face_start + 3];
        for &source in face {
            let target = *vertices.entry(source).or_insert_with(|| {
                let target = output.vertices.len() as u32;
                output.vertices.push(mesh.vertices[source as usize]);
                target
            });
            output.indices.push(target);
        }
    }
    for (glyph_index, glyph) in mesh
        .glyphs
        .iter()
        .enumerate()
        .take(span.glyph_end)
        .skip(span.glyph_start)
    {
        if children
            .iter()
            .any(|child| glyph_index >= child.glyph_start && glyph_index < child.glyph_end)
        {
            continue;
        }
        output.glyphs.push(*glyph);
    }
    output.paint_images = mesh.paint_images.clone();
    output.compact_paint_images();
    output
}

fn append_mesh(target: &mut UiMesh, source: &UiMesh) {
    let mut builder = UiMeshBuilder::new();
    builder.append_mesh(target);
    builder.append_mesh(source);
    *target = builder.finish();
}

fn short_type_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

fn node_name(node: &UiMeshNode) -> String {
    format!("{}_{}", node.widget_type, node.id)
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default()
        .to_owned()
}

/// 单控件导出的临时属性数组，保留源 UV/Shader 数据并生成烘焙 UV。
#[derive(Default)]
struct ExportGeometry {
    positions: Vec<[f32; 3]>,
    baked_uvs: Vec<[f32; 2]>,
    source_uvs: Vec<[f32; 2]>,
    colors: Vec<[f32; 4]>,
    modes: Vec<f32>,
    data: Vec<[f32; 4]>,
    clips_min: Vec<[f32; 2]>,
    clips_max: Vec<[f32; 2]>,
    indices: Vec<u32>,
}

fn export_geometry(node: &UiMeshNode, viewport: Vec2) -> ExportGeometry {
    let mut geometry = ExportGeometry::default();
    for vertex in &node.mesh.vertices {
        push_export_vertex(&mut geometry, *vertex, node.paint_order, viewport);
    }
    geometry.indices.extend_from_slice(&node.mesh.indices);
    for glyph in &node.mesh.glyphs {
        let base = geometry.positions.len() as u32;
        for (position, uv) in [
            (glyph.min, glyph.uv_min),
            (
                Vec2::new(glyph.max.x, glyph.min.y),
                Vec2::new(glyph.uv_max.x, glyph.uv_min.y),
            ),
            (glyph.max, glyph.uv_max),
            (
                Vec2::new(glyph.min.x, glyph.max.y),
                Vec2::new(glyph.uv_min.x, glyph.uv_max.y),
            ),
        ] {
            push_export_vertex(
                &mut geometry,
                Vertex {
                    pos: position,
                    color: glyph.color,
                    uv,
                    mode: 1.0,
                    clip_min: glyph.clip_min,
                    clip_max: glyph.clip_max,
                    clip_radius: glyph.clip_radius,
                    data: [0.0; 4],
                },
                node.paint_order,
                viewport,
            );
        }
        geometry
            .indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    geometry
}

fn push_export_vertex(
    geometry: &mut ExportGeometry,
    vertex: Vertex,
    paint_order: usize,
    viewport: Vec2,
) {
    let color = color_f32(vertex.color);
    geometry
        .positions
        .push([vertex.pos.x, -vertex.pos.y, paint_order as f32 * 0.001]);
    geometry.baked_uvs.push([
        vertex.pos.x / viewport.x.max(1.0),
        vertex.pos.y / viewport.y.max(1.0),
    ]);
    geometry.source_uvs.push([vertex.uv.x, vertex.uv.y]);
    geometry.colors.push(color);
    geometry.modes.push(vertex.mode);
    geometry.data.push(vertex.data);
    geometry
        .clips_min
        .push([vertex.clip_min.x, vertex.clip_min.y]);
    geometry
        .clips_max
        .push([vertex.clip_max.x, vertex.clip_max.y]);
}

/// glTF 二进制缓冲、bufferView 和 accessor 的构建状态，统一维护四字节对齐。
#[derive(Default)]
struct BinaryDocument {
    bytes: Vec<u8>,
    views: Vec<Value>,
    accessors: Vec<Value>,
}

impl BinaryDocument {
    fn push_bytes(&mut self, bytes: &[u8], target: Option<u32>) -> usize {
        while !self.bytes.len().is_multiple_of(4) {
            self.bytes.push(0);
        }
        let offset = self.bytes.len();
        self.bytes.extend_from_slice(bytes);
        let mut view = json!({
            "buffer": 0,
            "byteOffset": offset,
            "byteLength": bytes.len()
        });
        if let Some(target) = target {
            view["target"] = json!(target);
        }
        let index = self.views.len();
        self.views.push(view);
        index
    }

    fn push_accessor(
        &mut self,
        bytes: Vec<u8>,
        target: Option<u32>,
        component_type: u32,
        count: usize,
        kind: &str,
        bounds: Option<(Vec<f32>, Vec<f32>)>,
    ) -> usize {
        let view = self.push_bytes(&bytes, target);
        let mut accessor = json!({
            "bufferView": view,
            "componentType": component_type,
            "count": count,
            "type": kind
        });
        if let Some((min, max)) = bounds {
            accessor["min"] = json!(min);
            accessor["max"] = json!(max);
        }
        let index = self.accessors.len();
        self.accessors.push(accessor);
        index
    }

    fn push_f32_vec2(&mut self, values: &[[f32; 2]], target: Option<u32>) -> usize {
        self.push_accessor(
            f32_bytes(values.iter().flatten().copied()),
            target,
            5126,
            values.len(),
            "VEC2",
            None,
        )
    }

    fn push_f32_vec3(
        &mut self,
        values: &[[f32; 3]],
        target: Option<u32>,
        include_bounds: bool,
    ) -> usize {
        let bounds = include_bounds.then(|| {
            let mut min = vec![f32::INFINITY; 3];
            let mut max = vec![f32::NEG_INFINITY; 3];
            for value in values {
                for axis in 0..3 {
                    min[axis] = min[axis].min(value[axis]);
                    max[axis] = max[axis].max(value[axis]);
                }
            }
            (min, max)
        });
        self.push_accessor(
            f32_bytes(values.iter().flatten().copied()),
            target,
            5126,
            values.len(),
            "VEC3",
            bounds,
        )
    }

    fn push_f32_vec4(&mut self, values: &[[f32; 4]], target: Option<u32>) -> usize {
        self.push_accessor(
            f32_bytes(values.iter().flatten().copied()),
            target,
            5126,
            values.len(),
            "VEC4",
            None,
        )
    }

    fn push_f32_scalar(&mut self, values: &[f32], target: Option<u32>) -> usize {
        self.push_accessor(
            f32_bytes(values.iter().copied()),
            target,
            5126,
            values.len(),
            "SCALAR",
            None,
        )
    }

    fn push_u32_scalar(&mut self, values: &[u32], target: Option<u32>) -> usize {
        let bytes = values
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        self.push_accessor(bytes, target, 5125, values.len(), "SCALAR", None)
    }
}

fn f32_bytes(values: impl Iterator<Item = f32>) -> Vec<u8> {
    values.flat_map(f32::to_le_bytes).collect()
}

fn save_rgba(path: &Path, width: u32, height: u32, pixels: &[u8]) -> io::Result<()> {
    image::save_buffer_with_format(
        path,
        pixels,
        width,
        height,
        image::ColorType::Rgba8,
        ImageFormat::Png,
    )
    .map_err(io::Error::other)
}

fn save_font_atlas(path: &Path, atlas: &UiAtlasPixels) -> io::Result<()> {
    let mut rgba = Vec::with_capacity(atlas.pixels.len() * 4);
    for coverage in &atlas.pixels {
        rgba.extend_from_slice(&[255, 255, 255, *coverage]);
    }
    save_rgba(path, atlas.width, atlas.height, &rgba)
}

fn build_paint_runs(
    spans: &[CapturedWidgetSpan],
    total_indices: usize,
    total_glyphs: usize,
) -> Vec<PaintRun> {
    if spans.is_empty() {
        return Vec::new();
    }
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); spans.len()];
    let mut roots = Vec::new();
    for (idx, span) in spans.iter().enumerate() {
        if let Some(parent) = span.parent {
            if let Some(list) = children.get_mut(parent) {
                list.push(idx);
            } else {
                roots.push(idx);
            }
        } else {
            roots.push(idx);
        }
    }

    fn push_run(
        runs: &mut Vec<PaintRun>,
        index_start: usize,
        index_end: usize,
        glyph_start: usize,
        glyph_end: usize,
    ) {
        if index_end > index_start || glyph_end > glyph_start {
            runs.push(PaintRun {
                index_start,
                index_end,
                glyph_start,
                glyph_end,
            });
        }
    }

    fn walk(
        span_idx: usize,
        spans: &[CapturedWidgetSpan],
        children: &[Vec<usize>],
        total_indices: usize,
        total_glyphs: usize,
        runs: &mut Vec<PaintRun>,
    ) {
        let span = &spans[span_idx];
        let mut idx_cursor = span.index_start.min(total_indices);
        let idx_limit = span.index_end.min(total_indices).max(idx_cursor);
        let mut glyph_cursor = span.glyph_start.min(total_glyphs);
        let glyph_limit = span.glyph_end.min(total_glyphs).max(glyph_cursor);

        for &child_idx in &children[span_idx] {
            let child = &spans[child_idx];
            let child_idx_start = child.index_start.min(idx_limit).max(idx_cursor);
            let child_glyph_start = child.glyph_start.min(glyph_limit).max(glyph_cursor);
            push_run(runs, idx_cursor, child_idx_start, glyph_cursor, child_glyph_start);
            walk(child_idx, spans, children, total_indices, total_glyphs, runs);
            idx_cursor = child.index_end.min(idx_limit).max(idx_cursor);
            glyph_cursor = child.glyph_end.min(glyph_limit).max(glyph_cursor);
        }
        push_run(runs, idx_cursor, idx_limit, glyph_cursor, glyph_limit);
    }

    let mut runs = Vec::new();
    let mut idx_cursor = 0;
    let mut glyph_cursor = 0;
    for root_idx in roots {
        let root = &spans[root_idx];
        let root_idx_start = root.index_start.min(total_indices).max(idx_cursor);
        let root_glyph_start = root.glyph_start.min(total_glyphs).max(glyph_cursor);
        push_run(&mut runs, idx_cursor, root_idx_start, glyph_cursor, root_glyph_start);
        walk(root_idx, spans, &children, total_indices, total_glyphs, &mut runs);
        idx_cursor = root.index_end.min(total_indices).max(idx_cursor);
        glyph_cursor = root.glyph_end.min(total_glyphs).max(glyph_cursor);
    }
    push_run(&mut runs, idx_cursor, total_indices, glyph_cursor, total_glyphs);
    runs
}

fn bake_ui(snapshot: &UiMeshSnapshot) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    bake_ui_with_background(snapshot, [0, 0, 0, 0])
}

fn bake_ui_with_background(
    snapshot: &UiMeshSnapshot,
    background: [u8; 4],
) -> ImageBuffer<Rgba<u8>, Vec<u8>> {
    let width = snapshot.viewport_size.x.ceil().max(1.0) as u32;
    let height = snapshot.viewport_size.y.ceil().max(1.0) as u32;
    let bg_alpha = background[3] as f32 / 255.0;
    let init_pixel = if bg_alpha > 0.0 {
        [
            linear_f32_from_gamma_u8(background[0]) * bg_alpha,
            linear_f32_from_gamma_u8(background[1]) * bg_alpha,
            linear_f32_from_gamma_u8(background[2]) * bg_alpha,
            bg_alpha,
        ]
    } else {
        [0.0_f32; 4]
    };
    let mut pixels = vec![init_pixel; (width * height) as usize];
    if snapshot.paint_runs.is_empty() {
        for face in snapshot.combined_mesh.indices.as_chunks::<3>().0 {
            let vertices = [
                snapshot.combined_mesh.vertices[face[0] as usize],
                snapshot.combined_mesh.vertices[face[1] as usize],
                snapshot.combined_mesh.vertices[face[2] as usize],
            ];
            raster_triangle(
                &mut pixels,
                width,
                height,
                vertices,
                &snapshot.image_atlas,
                &snapshot.combined_mesh.effect_params,
                None,
            );
        }
        for glyph in &snapshot.combined_mesh.glyphs {
            raster_glyph(&mut pixels, width, height, *glyph, &snapshot.font_atlas);
        }
    } else {
        for run in &snapshot.paint_runs {
            let idx_end = run.index_end.min(snapshot.combined_mesh.indices.len());
            let idx_start = run.index_start.min(idx_end);
            for face in snapshot.combined_mesh.indices[idx_start..idx_end]
                .as_chunks::<3>()
                .0
            {
                let vertices = [
                    snapshot.combined_mesh.vertices[face[0] as usize],
                    snapshot.combined_mesh.vertices[face[1] as usize],
                    snapshot.combined_mesh.vertices[face[2] as usize],
                ];
                raster_triangle(
                    &mut pixels,
                    width,
                    height,
                    vertices,
                    &snapshot.image_atlas,
                    &snapshot.combined_mesh.effect_params,
                    None,
                );
            }
            let glyph_end = run.glyph_end.min(snapshot.combined_mesh.glyphs.len());
            let glyph_start = run.glyph_start.min(glyph_end);
            for glyph in &snapshot.combined_mesh.glyphs[glyph_start..glyph_end] {
                raster_glyph(&mut pixels, width, height, *glyph, &snapshot.font_atlas);
            }
        }
    }
    let bytes = pixels
        .into_iter()
        .flat_map(|pixel| {
            let alpha = pixel[3];
            let rgb = if alpha > 0.0 {
                [pixel[0] / alpha, pixel[1] / alpha, pixel[2] / alpha]
            } else {
                [0.0; 3]
            };
            [
                gamma_u8_from_linear_f32(rgb[0]),
                gamma_u8_from_linear_f32(rgb[1]),
                gamma_u8_from_linear_f32(rgb[2]),
                to_u8(alpha),
            ]
        })
        .collect::<Vec<_>>();
    ImageBuffer::from_raw(width, height, bytes).expect("baked image dimensions match")
}

fn raster_glyph(
    pixels: &mut [[f32; 4]],
    width: u32,
    height: u32,
    glyph: GlyphQuad,
    atlas: &UiAtlasPixels,
) {
    let vertices = [
        glyph_vertex(glyph.min, glyph.uv_min, glyph),
        glyph_vertex(
            Vec2::new(glyph.max.x, glyph.min.y),
            Vec2::new(glyph.uv_max.x, glyph.uv_min.y),
            glyph,
        ),
        glyph_vertex(glyph.max, glyph.uv_max, glyph),
        glyph_vertex(
            Vec2::new(glyph.min.x, glyph.max.y),
            Vec2::new(glyph.uv_min.x, glyph.uv_max.y),
            glyph,
        ),
    ];
    raster_triangle(
        pixels,
        width,
        height,
        [vertices[0], vertices[1], vertices[2]],
        atlas,
        &[],
        Some(true),
    );
    raster_triangle(
        pixels,
        width,
        height,
        [vertices[0], vertices[2], vertices[3]],
        atlas,
        &[],
        Some(true),
    );
}

fn glyph_vertex(position: Vec2, uv: Vec2, glyph: GlyphQuad) -> Vertex {
    Vertex {
        pos: position,
        color: glyph.color,
        uv,
        mode: 1.0,
        clip_min: glyph.clip_min,
        clip_max: glyph.clip_max,
        clip_radius: glyph.clip_radius,
        data: [0.0; 4],
    }
}

fn raster_triangle(
    pixels: &mut [[f32; 4]],
    width: u32,
    height: u32,
    vertices: [Vertex; 3],
    atlas: &UiAtlasPixels,
    effect_params: &[cell_graphics::UiEffectParam],
    glyph: Option<bool>,
) {
    let min_x = vertices
        .iter()
        .map(|v| v.pos.x)
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.0) as u32;
    let max_x = vertices
        .iter()
        .map(|v| v.pos.x)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .min(width as f32) as u32;
    let min_y = vertices
        .iter()
        .map(|v| v.pos.y)
        .fold(f32::INFINITY, f32::min)
        .floor()
        .max(0.0) as u32;
    let max_y = vertices
        .iter()
        .map(|v| v.pos.y)
        .fold(f32::NEG_INFINITY, f32::max)
        .ceil()
        .min(height as f32) as u32;
    let area = edge(vertices[0].pos, vertices[1].pos, vertices[2].pos);
    if area.abs() <= f32::EPSILON {
        return;
    }
    for y in min_y..max_y {
        for x in min_x..max_x {
            let point = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let weights = [
                edge(vertices[1].pos, vertices[2].pos, point) / area,
                edge(vertices[2].pos, vertices[0].pos, point) / area,
                edge(vertices[0].pos, vertices[1].pos, point) / area,
            ];
            if vertices[0].mode > 11.5 {
                // 程序化半透明绘制的共享边只能覆盖一次，
                // 与 GPU 三角形栅格化一致；旧导出路径保留原覆盖策略。
                let covered = [(1, 2), (2, 0), (0, 1)].into_iter().all(|(a, b)| {
                    let (a, b) = if area > 0.0 { (a, b) } else { (b, a) };
                    let start = vertices[a].pos;
                    let end = vertices[b].pos;
                    let distance = edge(start, end, point);
                    let top_left = end.y > start.y || (end.y == start.y && end.x < start.x);
                    distance > 0.0 || (distance == 0.0 && top_left)
                });
                if !covered {
                    continue;
                }
            } else if weights.iter().any(|weight| *weight < -0.0001) {
                continue;
            }
            let clip_min = interpolate_vec2(vertices.map(|v| v.clip_min), weights);
            let clip_max = interpolate_vec2(vertices.map(|v| v.clip_max), weights);
            if point.x < clip_min.x
                || point.x > clip_max.x
                || point.y < clip_min.y
                || point.y > clip_max.y
            {
                continue;
            }
            let uv = interpolate_vec2(vertices.map(|v| v.uv), weights);
            let color = interpolate_color(vertices.map(|v| v.color), weights);
            let data = interpolate_vec4(vertices.map(|v| v.data), weights);
            let mode = vertices
                .iter()
                .zip(weights)
                .map(|(v, w)| v.mode * w)
                .sum::<f32>();
            let source = if glyph.is_some() || mode > 0.5 && mode < 1.5 {
                let coverage = sample_atlas(atlas, uv)[0].clamp(0.0, 1.0).powf(0.72);
                [color[0], color[1], color[2], color[3] * coverage]
            } else if cell_graphics::is_effect_param_mode(mode) {
                raster_effect_primitive(mode, uv, color, data, effect_params)
            } else if mode < -3.5 {
                let fusion_softness = (-mode - 4.0).max(0.0001);
                let fusion_source = uv.length() - data[2].max(0.0);
                let fusion_target = (uv - Vec2::new(data[0], data[1])).length() - data[3].max(0.0);
                let fusion_blend =
                    (0.5 + 0.5 * (fusion_target - fusion_source) / fusion_softness).clamp(0.0, 1.0);
                let fusion_distance = fusion_target * (1.0 - fusion_blend)
                    + fusion_source * fusion_blend
                    - fusion_softness * fusion_blend * (1.0 - fusion_blend);
                let fusion_aa = 1.0;
                let coverage = 1.0 - smoothstep(-fusion_aa, fusion_aa, fusion_distance);
                let radius = data[2].max(0.0).min(data[3].max(0.0));
                let rim_width = (radius * 0.12).clamp(0.5, 0.9);
                let glow_extent = (radius * 0.42).clamp(1.5, 4.5);
                let rim = 1.0
                    - smoothstep(
                        rim_width,
                        rim_width + fusion_aa * 0.65,
                        fusion_distance.abs(),
                    );
                let glow = (1.0 - smoothstep(0.0, glow_extent, fusion_distance)) * (1.0 - coverage);
                let mix_t = rim * 0.8;
                [
                    color[0] * (1.0 - mix_t) + mix_t,
                    color[1] * (1.0 - mix_t) + mix_t,
                    color[2] * (1.0 - mix_t) + mix_t,
                    color[3] * coverage.max((rim * 0.85).max(glow * 0.22)),
                ]
            } else if mode < -0.5 {
                let analytic_aa = 1.0;
                let half_size = Vec2::new(data[0], data[1]);
                let radius = data[2].max(0.0);
                let inner = Vec2::new(
                    (half_size.x - radius).max(0.0),
                    (half_size.y - radius).max(0.0),
                );
                let q = Vec2::new(uv.x.abs(), uv.y.abs()) - inner;
                let analytic_distance =
                    Vec2::new(q.x.max(0.0), q.y.max(0.0)).length() + q.x.max(q.y).min(0.0) - radius;
                let coverage = if mode < -2.5 {
                    let blur = data[3].max(analytic_aa);
                    1.0 - smoothstep(-blur, blur, analytic_distance)
                } else if mode < -1.5 {
                    let half_stroke = (data[3] * 0.5).max(0.0);
                    1.0 - smoothstep(
                        (half_stroke - analytic_aa).max(0.0),
                        half_stroke + analytic_aa,
                        analytic_distance.abs(),
                    )
                } else {
                    1.0 - smoothstep(-analytic_aa, analytic_aa, analytic_distance)
                };
                [color[0], color[1], color[2], color[3] * coverage]
            } else if mode > 12.5 {
                let alpha = data[3].clamp(0.0, 1.0);
                let divisor = alpha.max(0.000001);
                [
                    math::linear_from_gamma(data[0] / divisor),
                    math::linear_from_gamma(data[1] / divisor),
                    math::linear_from_gamma(data[2] / divisor),
                    alpha,
                ]
            } else if mode > 11.5 {
                let parity = (uv.x.floor() + uv.y.floor()).rem_euclid(2.0);
                if parity > 0.5 { data } else { color }
            } else if mode > 5.5 {
                let sampled = sample_atlas(atlas, uv);
                let distance = (sampled[3] - 0.5) * 2.0 * data[0].max(0.0001);
                let aa = 1.0;
                let coverage = if mode > 7.5 {
                    let width = data[1].max(aa);
                    smoothstep(-aa, aa, distance)
                        * (1.0 - smoothstep(0.0, width, distance.max(0.0)))
                } else if mode > 6.5 {
                    let half_stroke = (data[1] * 0.5).max(0.0);
                    1.0 - smoothstep(
                        (half_stroke - aa).max(0.0),
                        half_stroke + aa,
                        distance.abs(),
                    )
                } else {
                    1.0 - smoothstep(-aa, aa, distance)
                };
                [color[0], color[1], color[2], color[3] * coverage]
            } else if mode > 4.5 {
                let sampled = sample_atlas(atlas, uv);
                [
                    sampled[0] * color[0],
                    sampled[1] * color[1],
                    sampled[2] * color[2],
                    sampled[3] * color[3],
                ]
            } else if mode > 3.5 {
                let rgb = hsv_to_rgb(data[0], data[1], data[2]);
                [rgb[0], rgb[1], rgb[2], uv.x.clamp(0.0, 1.0)]
            } else if mode > 2.5 {
                let rgb = hsv_to_rgb(uv.x.clamp(0.0, 1.0), 1.0, 1.0);
                [rgb[0], rgb[1], rgb[2], data[0].clamp(0.0, 1.0)]
            } else if mode > 1.5 {
                let rgb = hsv_to_rgb(data[0], uv.x.clamp(0.0, 1.0), (1.0 - uv.y).clamp(0.0, 1.0));
                [rgb[0], rgb[1], rgb[2], data[1].clamp(0.0, 1.0)]
            } else {
                color
            };
            blend(&mut pixels[(y * width + x) as usize], source);
        }
    }
}

fn edge(a: Vec2, b: Vec2, point: Vec2) -> f32 {
    (point.x - a.x) * (b.y - a.y) - (point.y - a.y) * (b.x - a.x)
}

fn pcg2d_cpu(x: u32, y: u32) -> (u32, u32) {
    let mut vx = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let mut vy = y.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    vx = vx.wrapping_add(vy.wrapping_mul(1_664_525));
    vy = vy.wrapping_add(vx.wrapping_mul(1_664_525));
    vx ^= vx >> 16;
    vy ^= vy >> 16;
    vx = vx.wrapping_add(vy.wrapping_mul(1_664_525));
    vy = vy.wrapping_add(vx.wrapping_mul(1_664_525));
    vx ^= vx >> 16;
    vy ^= vy >> 16;
    (vx, vy)
}

fn hash21_cpu(cx: i32, cy: i32, seed: u32) -> f32 {
    let (h, _) = pcg2d_cpu((cx as u32) ^ seed, (cy as u32) ^ seed.wrapping_mul(2_654_435_761));
    (h & 0x00ff_ffff) as f32 / 16_777_215.0
}

fn value_noise_cpu(px: f32, py: f32, seed: u32) -> f32 {
    let ix = px.floor() as i32;
    let iy = py.floor() as i32;
    let fx = px - px.floor();
    let fy = py - py.floor();
    let ux = fx * fx * (3.0 - 2.0 * fx);
    let uy = fy * fy * (3.0 - 2.0 * fy);
    let a = hash21_cpu(ix, iy, seed);
    let b = hash21_cpu(ix + 1, iy, seed);
    let c = hash21_cpu(ix, iy + 1, seed);
    let d = hash21_cpu(ix + 1, iy + 1, seed);
    let top = a + (b - a) * ux;
    let bot = c + (d - c) * ux;
    top + (bot - top) * uy
}

fn raster_effect_primitive(
    mode: f32,
    uv: Vec2,
    color: [f32; 4],
    data: [f32; 4],
    effect_params: &[cell_graphics::UiEffectParam],
) -> [f32; 4] {
    let idx = data[0].max(0.0).round() as usize;
    let Some(param) = effect_params.get(idx) else {
        return [0.0; 4];
    };
    let half = Vec2::new(param.p0[0].max(0.0), param.p0[1].max(0.0));
    let radii = param.p1;
    let aa = 1.0_f32;
    if mode > -10000.5 {
        let d = cell_graphics::sd_rounded_box(uv, half, radii);
        let cov = 1.0 - smoothstep(-aa, aa, d);
        return [color[0], color[1], color[2], color[3] * cov];
    }
    if mode > -10001.5 {
        let d = cell_graphics::sd_rounded_box(uv, half, radii);
        let half_stroke = (data[1] * 0.5).max(0.0);
        let cov = 1.0 - smoothstep((half_stroke - aa).max(0.0), half_stroke + aa, d.abs());
        return [color[0], color[1], color[2], color[3] * cov];
    }
    if mode > -10002.5 {
        let offset = Vec2::new(param.p2[0], param.p2[1]);
        let blur = data[1].max(aa);
        let spread = data[2];
        let show_behind = data[3];
        let s_half = Vec2::new((half.x + spread).max(0.0), (half.y + spread).max(0.0));
        let s_radii = cell_graphics::normalize_radii(
            s_half,
            math::CornerRadii::new(
                (radii[0] + spread).max(0.0),
                (radii[1] + spread).max(0.0),
                (radii[2] + spread).max(0.0),
                (radii[3] + spread).max(0.0),
            ),
        );
        let sd = cell_graphics::sd_rounded_box(uv - offset, s_half, s_radii);
        let mut cov = 1.0 - smoothstep(-blur, blur, sd);
        if show_behind < 0.5 {
            let hd = cell_graphics::sd_rounded_box(uv, half, radii);
            cov *= smoothstep(-aa, aa, hd);
        }
        return [color[0], color[1], color[2], color[3] * cov];
    }
    if mode > -10003.5 {
        let offset = Vec2::new(param.p2[0], param.p2[1]);
        let blur = data[1].max(aa);
        let spread = data[2];
        let hd = cell_graphics::sd_rounded_box(uv, half, radii);
        let inside = 1.0 - smoothstep(-aa, aa, hd);
        let h_half = Vec2::new((half.x - spread).max(0.0), (half.y - spread).max(0.0));
        let h_radii = cell_graphics::normalize_radii(
            h_half,
            math::CornerRadii::new(
                (radii[0] - spread).max(0.0),
                (radii[1] - spread).max(0.0),
                (radii[2] - spread).max(0.0),
                (radii[3] - spread).max(0.0),
            ),
        );
        let sd = cell_graphics::sd_rounded_box(uv - offset, h_half, h_radii);
        let shadow_cov = smoothstep(-blur, blur, sd);
        return [color[0], color[1], color[2], color[3] * inside * shadow_cov];
    }
    if mode > -10004.5 {
        let hd = cell_graphics::sd_rounded_box(uv, half, radii);
        let inside = 1.0 - smoothstep(-aa, aa, hd);
        let grain = data[1].max(1.0);
        let noise_mode = data[2];
        let opacity = data[3].clamp(0.0, 1.0);
        let cx = ((uv.x + half.x) / grain).floor() as i32;
        let cy = ((uv.y + half.y) / grain).floor() as i32;
        let h_a = hash21_cpu(cx, cy, 1337);
        let srgb = if noise_mode > 1.5 {
            [h_a, hash21_cpu(cx, cy, 7919), hash21_cpu(cx, cy, 104_729)]
        } else if noise_mode > 0.5 {
            if h_a > 0.5 {
                [1.0, 0.98, 0.94]
            } else {
                [0.086, 0.11, 0.188]
            }
        } else {
            [h_a, h_a, h_a]
        };
        let a_grain = 0.6 + 0.4 * hash21_cpu(cx, cy, 4201);
        return [
            math::linear_from_gamma(srgb[0]),
            math::linear_from_gamma(srgb[1]),
            math::linear_from_gamma(srgb[2]),
            inside * opacity * a_grain,
        ];
    }
    if mode > -10005.5 {
        let hd = cell_graphics::sd_rounded_box(uv, half, radii);
        let inside = 1.0 - smoothstep(-aa, aa, hd);
        let scale = data[1].max(0.4);
        let kind = data[2];
        let opacity = data[3].clamp(0.0, 1.0);
        let roughness = param.p3[0].clamp(0.0, 1.0);
        let lx = (uv.x + half.x) / scale;
        let ly = (uv.y + half.y) / scale;
        if kind > 1.5 {
            let step_px = 12.0;
            let px = (lx / step_px).rem_euclid(1.0) * step_px - step_px * 0.5;
            let py = (ly / step_px).rem_euclid(1.0) * step_px - step_px * 0.5;
            let dot_r = 1.6 + roughness * 2.6;
            let main_cov = (1.0 - smoothstep(-0.7, 0.7, (px * px + py * py).sqrt() - dot_r)) * 0.72;
            let shadow_cov = (1.0
                - smoothstep(
                    -0.7,
                    0.7,
                    ((px - 0.8).powi(2) + (py - 0.8).powi(2)).sqrt() - dot_r * 0.65,
                ))
                * 0.45;
            let tone = main_cov / (main_cov + shadow_cov).max(0.001);
            let lin = math::linear_from_gamma(tone);
            return [
                lin,
                lin,
                lin,
                inside * opacity * (main_cov + shadow_cov * 0.6).clamp(0.0, 1.0),
            ];
        }
        if kind > 0.5 {
            let step_px = 6.0;
            let cx = (lx / step_px).floor();
            let cy = (ly / step_px).floor();
            let sx = (lx / step_px).rem_euclid(1.0);
            let sy = (ly / step_px).rem_euclid(1.0);
            let odd = (cx + cy).rem_euclid(2.0) > 0.5;
            let thread = if odd {
                sy > 0.16 && sy < 0.84 && sx < 0.84
            } else {
                sx > 0.16 && sx < 0.84 && sy < 0.84
            };
            let base_a = 0.2 + roughness * 0.55;
            let a = if thread {
                if odd { base_a } else { base_a * 0.85 }
            } else {
                0.0
            };
            let lin = if odd { 1.0 } else { 0.0 };
            return [lin, lin, lin, inside * opacity * a];
        }
        let fine = hash21_cpu(lx.floor() as i32, ly.floor() as i32, 4201);
        let coarse = value_noise_cpu(lx * 0.14, ly * 0.14, 9137);
        let fa = value_noise_cpu(lx * 0.45 + ly * 0.12, ly * 0.06, 3119);
        let fb = value_noise_cpu(lx * 0.06, ly * 0.45 - lx * 0.12, 6197);
        let fiber = smoothstep(0.72, 0.92, fa.max(fb)) * (0.15 + roughness * 0.35);
        let tone = (0.5 + (fine - 0.5) * (0.35 + roughness * 0.55) + (coarse - 0.5) * 0.25 + fiber)
            .clamp(0.0, 1.0);
        let alpha = ((0.35 + roughness * 0.5) + fiber * 0.4).clamp(0.0, 1.0);
        return [
            math::linear_from_gamma(tone),
            math::linear_from_gamma(tone),
            math::linear_from_gamma((tone + 0.02).min(1.0)),
            inside * opacity * alpha,
        ];
    }
    // -16 / -17: CPU 软件导出对 BackdropBlur / Glass 退化为柔和半透明磨砂底
    let hd = cell_graphics::sd_rounded_box(uv, half, radii);
    let inside = 1.0 - smoothstep(-aa, aa, hd);
    let alpha = if mode > -10006.5 { 0.18 } else { 0.14 };
    [0.85, 0.9, 1.0, inside * alpha]
}

fn smoothstep(edge0: f32, edge1: f32, value: f32) -> f32 {
    if edge1 <= edge0 {
        return if value < edge0 { 0.0 } else { 1.0 };
    }
    let t = ((value - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn interpolate_vec2(values: [Vec2; 3], weights: [f32; 3]) -> Vec2 {
    values[0] * weights[0] + values[1] * weights[1] + values[2] * weights[2]
}

fn interpolate_vec4(values: [[f32; 4]; 3], weights: [f32; 3]) -> [f32; 4] {
    std::array::from_fn(|axis| {
        values[0][axis] * weights[0] + values[1][axis] * weights[1] + values[2][axis] * weights[2]
    })
}

fn interpolate_color(values: [Color32; 3], weights: [f32; 3]) -> [f32; 4] {
    interpolate_vec4(values.map(color_f32), weights)
}

fn color_f32(color: Color32) -> [f32; 4] {
    let [r, g, b, a] = color.to_rgba();
    [
        linear_f32_from_gamma_u8(r),
        linear_f32_from_gamma_u8(g),
        linear_f32_from_gamma_u8(b),
        a as f32 / 255.0,
    ]
}

fn sample_atlas(atlas: &UiAtlasPixels, uv: Vec2) -> [f32; 4] {
    if atlas.width == 0 || atlas.height == 0 || atlas.pixels.is_empty() {
        return [1.0; 4];
    }
    let channels = atlas.pixels.len() / (atlas.width * atlas.height) as usize;
    if channels == 0 {
        return [1.0; 4];
    }
    let max_x = atlas.width.saturating_sub(1) as f32;
    let max_y = atlas.height.saturating_sub(1) as f32;
    // Standard GPU texel-center bilinear sampling: texel i has center at (i + 0.5) / N.
    let fx = (uv.x.clamp(0.0, 1.0) * atlas.width as f32 - 0.5).clamp(0.0, max_x);
    let fy = (uv.y.clamp(0.0, 1.0) * atlas.height as f32 - 0.5).clamp(0.0, max_y);
    let x0 = fx.floor() as u32;
    let y0 = fy.floor() as u32;
    let x1 = (x0 + 1).min(atlas.width - 1);
    let y1 = (y0 + 1).min(atlas.height - 1);
    let tx = fx - x0 as f32;
    let ty = fy - y0 as f32;

    let fetch = |x: u32, y: u32| -> [f32; 4] {
        let index = ((y * atlas.width + x) as usize) * channels;
        if channels == 1 {
            let coverage = atlas.pixels[index] as f32 / 255.0;
            [coverage, coverage, coverage, coverage]
        } else {
            [
                atlas.pixels[index] as f32 / 255.0,
                atlas.pixels[index + 1] as f32 / 255.0,
                atlas.pixels[index + 2] as f32 / 255.0,
                atlas.pixels[index + 3] as f32 / 255.0,
            ]
        }
    };

    let c00 = fetch(x0, y0);
    let c10 = fetch(x1, y0);
    let c01 = fetch(x0, y1);
    let c11 = fetch(x1, y1);
    let mut out = [0.0f32; 4];
    for i in 0..4 {
        let top = c00[i] * (1.0 - tx) + c10[i] * tx;
        let bot = c01[i] * (1.0 - tx) + c11[i] * tx;
        out[i] = top * (1.0 - ty) + bot * ty;
    }
    out
}

fn blend(destination: &mut [f32; 4], source: [f32; 4]) {
    let alpha = source[3].clamp(0.0, 1.0);
    let inverse = 1.0 - alpha;
    destination[0] = source[0] * alpha + destination[0] * inverse;
    destination[1] = source[1] * alpha + destination[1] * inverse;
    destination[2] = source[2] * alpha + destination[2] * inverse;
    destination[3] = alpha + destination[3] * inverse;
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let hue = h.rem_euclid(1.0) * 6.0;
    let chroma = v * s;
    let x = chroma * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
    let rgb = match hue as u32 {
        0 => [chroma, x, 0.0],
        1 => [x, chroma, 0.0],
        2 => [0.0, chroma, x],
        3 => [0.0, x, chroma],
        4 => [x, 0.0, chroma],
        _ => [chroma, 0.0, x],
    };
    let m = v - chroma;
    [rgb[0] + m, rgb[1] + m, rgb[2] + m]
}

fn to_u8(value: f32) -> u8 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u8
}

/// 两幅 RGBA8 图像的逐像素差异报告与可视化差异图，供无头视觉回归与 Agent 审阅使用。
#[derive(Clone, Debug, PartialEq)]
pub struct UiVisualDiff {
    pub width: u32,
    pub height: u32,
    pub different_pixels: u64,
    pub total_pixels: u64,
    pub diff_ratio: f64,
    pub max_channel_delta: u8,
    /// 差异像素的外接矩形 `[x, y, width, height]`；完全一致时为 `None`。
    pub dirty_rect: Option<[u32; 4]>,
    /// RGBA8 差异图：未变化像素压暗灰度显示，差异像素以洋红色高亮。
    pub diff_rgba: Vec<u8>,
}

impl UiVisualDiff {
    pub fn is_exact_match(&self) -> bool {
        self.different_pixels == 0
    }

    pub fn matches(&self, max_channel_delta: u8, max_diff_ratio: f64) -> bool {
        self.max_channel_delta <= max_channel_delta && self.diff_ratio <= max_diff_ratio
    }

    pub fn write_diff_png(&self, path: impl AsRef<Path>) -> io::Result<()> {
        save_rgba_png(path, self.width, self.height, &self.diff_rgba)
    }
}

/// 将 RGBA8 像素缓冲区编码并保存为 PNG 文件（自动创建父目录）。
pub fn save_rgba_png(
    path: impl AsRef<Path>,
    width: u32,
    height: u32,
    pixels: &[u8],
) -> io::Result<()> {
    let path = path.as_ref();
    if let Some(parent) = path.parent()
        && !parent.as_os_str().is_empty()
    {
        fs::create_dir_all(parent)?;
    }
    save_rgba(path, width, height, pixels)
}

/// 从 PNG 文件读取 RGBA8 像素缓冲区，返回 `(width, height, rgba_bytes)`。
pub fn load_rgba_png(path: impl AsRef<Path>) -> io::Result<(u32, u32, Vec<u8>)> {
    let image = image::open(path.as_ref())
        .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?
        .into_rgba8();
    Ok((image.width(), image.height(), image.into_raw()))
}

/// 逐像素对比两幅 RGBA8 图像，`channel_tolerance` 为单通道允许误差（0 表示严格一致）。
pub fn compare_rgba_images(
    actual_width: u32,
    actual_height: u32,
    actual: &[u8],
    expected_width: u32,
    expected_height: u32,
    expected: &[u8],
    channel_tolerance: u8,
) -> io::Result<UiVisualDiff> {
    if (actual_width, actual_height) != (expected_width, expected_height) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "image dimensions mismatch: actual {actual_width}x{actual_height}, expected {expected_width}x{expected_height}"
            ),
        ));
    }
    let expected_len = (actual_width as usize)
        .checked_mul(actual_height as usize)
        .and_then(|n| n.checked_mul(4))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "image dimensions overflow"))?;
    if actual.len() != expected_len || expected.len() != expected_len {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "RGBA buffer length mismatch: expected {expected_len}, got actual {} and expected {}",
                actual.len(),
                expected.len()
            ),
        ));
    }

    let mut diff_rgba = vec![0u8; expected_len];
    let mut different_pixels = 0u64;
    let mut max_channel_delta = 0u8;
    let mut min_x = u32::MAX;
    let mut min_y = u32::MAX;
    let mut max_x = 0u32;
    let mut max_y = 0u32;

    for y in 0..actual_height {
        for x in 0..actual_width {
            let offset = ((y * actual_width + x) * 4) as usize;
            let a = &actual[offset..offset + 4];
            let e = &expected[offset..offset + 4];
            let delta = a
                .iter()
                .zip(e.iter())
                .map(|(av, ev)| av.abs_diff(*ev))
                .max()
                .unwrap_or(0);
            if delta > max_channel_delta {
                max_channel_delta = delta;
            }
            if delta > channel_tolerance {
                different_pixels += 1;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                diff_rgba[offset] = 255;
                diff_rgba[offset + 1] = 32;
                diff_rgba[offset + 2] = 160;
                diff_rgba[offset + 3] = 255;
            } else {
                let luma = ((u16::from(e[0]) * 77 + u16::from(e[1]) * 150 + u16::from(e[2]) * 29)
                    >> 8) as u8;
                let dimmed = luma / 3;
                diff_rgba[offset] = dimmed;
                diff_rgba[offset + 1] = dimmed;
                diff_rgba[offset + 2] = dimmed;
                diff_rgba[offset + 3] = 255;
            }
        }
    }

    let total_pixels = u64::from(actual_width) * u64::from(actual_height);
    let diff_ratio = if total_pixels == 0 {
        0.0
    } else {
        different_pixels as f64 / total_pixels as f64
    };
    let dirty_rect = (different_pixels > 0).then(|| {
        [
            min_x,
            min_y,
            max_x - min_x + 1,
            max_y - min_y + 1,
        ]
    });

    Ok(UiVisualDiff {
        width: actual_width,
        height: actual_height,
        different_pixels,
        total_pixels,
        diff_ratio,
        max_channel_delta,
        dirty_rect,
        diff_rgba,
    })
}

/// 读取两幅 PNG 文件并返回逐像素差异报告。
pub fn compare_png_files(
    actual_path: impl AsRef<Path>,
    expected_path: impl AsRef<Path>,
    channel_tolerance: u8,
) -> io::Result<UiVisualDiff> {
    let (aw, ah, a) = load_rgba_png(actual_path)?;
    let (ew, eh, e) = load_rgba_png(expected_path)?;
    compare_rgba_images(aw, ah, &a, ew, eh, &e, channel_tolerance)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Panel, SizeBox, Text, TextStyle, UiScene, Widget};

    fn raster_color_paint(mesh: UiMesh, width: u32, height: u32) -> Vec<[f32; 4]> {
        let mut pixels = vec![[0.0; 4]; (width * height) as usize];
        let atlas = UiAtlasPixels {
            width: 0,
            height: 0,
            pixels: Vec::new(),
        };
        for triangle in mesh.indices.chunks_exact(3) {
            raster_triangle(
                &mut pixels,
                width,
                height,
                std::array::from_fn(|i| mesh.vertices[triangle[i] as usize]),
                &atlas,
                &mesh.effect_params,
                None,
            );
        }
        pixels
    }

    #[test]
    fn color_paint_gradient_transparent_stop_keeps_hue_and_no_triangle_seams() {
        let mut font = crate::FontAtlas::default();
        let mut renderer = crate::Renderer::new(&mut font, None);
        renderer.draw_color_picker_gradient(
            math::Rect::from_min_max(Vec2::ZERO, Vec2::splat(4.0)),
            &[
                (0.0, Color32::from_rgba_unmultiplied(255, 0, 0, 0)),
                (1.0, Color32::from_rgba_unmultiplied(0, 0, 255, 255)),
            ],
            90.0,
        );
        let pixels = raster_color_paint(renderer.into_mesh(), 4, 4);
        for y in 0..4 {
            for x in 0..4 {
                let pixel = pixels[y * 4 + x];
                let alpha = (x as f32 + 0.5) / 4.0;
                assert!(
                    pixel[0].abs() < 0.00001,
                    "transparent red must not contaminate blue"
                );
                assert!((pixel[2] - alpha).abs() < 0.00001);
                assert!(
                    (pixel[3] - alpha).abs() < 0.00001,
                    "a fan diagonal must blend exactly once"
                );
            }
        }
    }

    #[test]
    fn color_paint_gradient_low_alpha_and_coincident_stops_match_premultiplied_srgb() {
        let mut font = crate::FontAtlas::default();
        let mut renderer = crate::Renderer::new(&mut font, None);
        let red = Color32::from_rgba_unmultiplied(255, 0, 0, 1);
        let blue = Color32::from_rgba_unmultiplied(0, 0, 255, 3);
        renderer.draw_color_picker_gradient(
            math::Rect::from_min_max(Vec2::ZERO, Vec2::new(4.0, 1.0)),
            &[(0.0, red), (0.375, red), (0.375, blue), (1.0, blue)],
            90.0,
        );
        let pixels = raster_color_paint(renderer.into_mesh(), 4, 1);
        assert!((pixels[0][0] - 1.0 / 255.0).abs() < 0.00001);
        for pixel in &pixels[1..] {
            assert!((pixel[2] - 3.0 / 255.0).abs() < 0.00001);
            assert!((pixel[3] - 3.0 / 255.0).abs() < 0.00001);
            assert!(pixel[0].abs() < 0.00001);
        }

        let mut renderer = crate::Renderer::new(&mut font, None);
        renderer.draw_color_picker_gradient(
            math::Rect::from_min_max(Vec2::ZERO, Vec2::splat(1.0)),
            &[(0.0, red), (1.0, blue)],
            90.0,
        );
        let pixel = raster_color_paint(renderer.into_mesh(), 1, 1)[0];
        let alpha = 2.0 / 255.0;
        assert!((pixel[0] - math::linear_from_gamma(0.25) * alpha).abs() < 0.00001);
        assert!((pixel[2] - math::linear_from_gamma(0.75) * alpha).abs() < 0.00001);
        assert!((pixel[3] - alpha).abs() < 0.00001);
    }

    #[test]
    fn color_paint_checkerboard_uses_local_origin_linear_colors_and_clip() {
        let mut font = crate::FontAtlas::default();
        let mut renderer = crate::Renderer::new(&mut font, None);
        renderer.push_clip(math::Rect::from_min_max(
            Vec2::new(2.0, 1.0),
            Vec2::new(4.0, 3.0),
        ));
        let light = Color32::from_rgba_unmultiplied(200, 200, 200, 128);
        let dark = Color32::from_rgba_unmultiplied(100, 100, 100, 64);
        renderer.draw_color_picker_checkerboard(
            math::Rect::from_min_max(Vec2::new(1.0, 1.0), Vec2::new(5.0, 3.0)),
            1.0,
            light,
            dark,
        );
        let pixels = raster_color_paint(renderer.into_mesh(), 6, 4);
        assert_eq!(pixels[1 * 6 + 1], [0.0; 4]);
        assert_eq!(pixels[1 * 6 + 4], [0.0; 4]);
        for (x, y, color) in [(2, 1, dark), (3, 1, light), (2, 2, light), (3, 2, dark)] {
            let pixel = pixels[y * 6 + x];
            let expected = color_f32(color);
            assert!((pixel[0] - expected[0] * expected[3]).abs() < 0.00001);
            assert!((pixel[3] - expected[3]).abs() < 0.00001);
        }
    }

    #[test]
    fn empty_layout_nodes_are_retained_and_named() {
        let layout = UiMeshNode {
            id: Uuid::nil(),
            widget_type: "VBox".to_owned(),
            parent: None,
            mesh: UiMesh::default(),
            paint_order: 0,
        };
        assert_eq!(node_name(&layout), format!("VBox_{}", Uuid::nil()));
        assert!(layout.mesh.is_empty());
    }

    #[test]
    fn scene_snapshot_assigns_leaf_mesh_to_layout_hierarchy() {
        let text = Text::new("mesh", TextStyle::default());
        let text_id = text.id();
        let size_box = SizeBox::new().with_child(text);
        let size_box_id = size_box.id();
        let mut root = Panel::new();
        let root_id = root.id();
        root.push(size_box);

        let snapshot = UiScene::new(root).mesh_snapshot(Vec2::new(320.0, 180.0));
        let size_box = snapshot
            .nodes
            .iter()
            .find(|node| node.id == size_box_id)
            .expect("layout node should be retained");
        assert_eq!(size_box.parent, Some(root_id));
        assert!(size_box.mesh.is_empty());
        let text = snapshot
            .nodes
            .iter()
            .find(|node| node.id == text_id)
            .expect("leaf node should be retained");
        assert_eq!(text.parent, Some(size_box_id));
        assert!(!text.mesh.is_empty());
    }

    #[test]
    fn hsv_primary_colors_match_ui_shader() {
        assert_eq!(hsv_to_rgb(0.0, 1.0, 1.0), [1.0, 0.0, 0.0]);
        assert_eq!(hsv_to_rgb(1.0 / 3.0, 1.0, 1.0), [0.0, 1.0, 0.0]);
        assert_eq!(hsv_to_rgb(2.0 / 3.0, 1.0, 1.0), [0.0, 0.0, 1.0]);
    }

    #[test]
    fn sample_atlas_preserves_one_pixel_tall_glyphs_with_texel_center_bilinear() {
        // 8x8 1-channel atlas with a single 1px-tall horizontal bar at row y=2, x=2..6
        let mut pixels = vec![0u8; 64];
        for x in 2..6 {
            pixels[2 * 8 + x] = 255;
        }
        let atlas = UiAtlasPixels {
            width: 8,
            height: 8,
            pixels,
        };
        // Center of texel (3, 2) is UV ((3.5)/8, (2.5)/8)
        let sampled = sample_atlas(&atlas, Vec2::new(3.5 / 8.0, 2.5 / 8.0));
        assert!(
            sampled[3] > 0.99,
            "1px-tall glyph at texel center should sample full coverage, got {}",
            sampled[3]
        );
    }

    #[test]
    fn rasterize_rgba_composites_text_over_background() {
        let text = Text::new("Preview", TextStyle::default());
        let root = SizeBox::new().with_child(text);
        let snapshot = UiScene::new(root).mesh_snapshot(Vec2::new(160.0, 80.0));
        let bg = [18, 22, 30, 255];
        let (w, h, rgba) = snapshot.rasterize_rgba(bg);
        assert_eq!((w, h), (160, 80));
        assert_eq!(rgba.len(), (w * h * 4) as usize);
        let last = rgba.len() - 4;
        assert_eq!(&rgba[last..], &bg);
        let non_bg = rgba.chunks_exact(4).filter(|px| *px != bg).count();
        assert!(non_bg > 0, "expected rendered text pixels over background");
    }

    #[test]
    fn rasterize_rgba_occludes_earlier_glyphs_with_later_opaque_shape() {
        use crate::{
            Frame, FrameContainer, ItemLayout, LayoutLength, LayoutSize, OverlayPanel, OverlaySlot,
        };

        let mut root = OverlayPanel::new();
        let text = Text::new(
            "UNDERLAY",
            TextStyle {
                color: Color32::from_rgb(255, 64, 64),
                font_size: 28.0,
                ..TextStyle::default()
            },
        );
        let cover = FrameContainer::new(
            Frame::none().with_fill(Color32::from_rgb(16, 180, 96)),
            Box::new(SizeBox::new()),
        );
        root.add_child(Box::new(text), OverlaySlot::default())
            .unwrap();
        root.add_child(
            Box::new(cover),
            OverlaySlot {
                item: ItemLayout {
                    size: LayoutSize {
                        width: LayoutLength::Percent(1.0),
                        height: LayoutLength::Percent(1.0),
                    },
                    ..ItemLayout::default()
                },
                ..OverlaySlot::default()
            },
        )
        .unwrap();
        let snapshot = UiScene::new(root).mesh_snapshot(Vec2::new(180.0, 60.0));
        let (_, _, rgba) = snapshot.rasterize_rgba([10, 12, 16, 255]);
        let green = rgba
            .chunks_exact(4)
            .filter(|px| px[1] > 140 && px[0] < 80)
            .count();
        assert!(green > 1000, "cover frame must actually render green fill");
        let leaked_red = rgba
            .chunks_exact(4)
            .filter(|px| px[0] > 120 && px[1] < 120)
            .count();
        assert_eq!(
            leaked_red, 0,
            "later opaque frame must fully occlude earlier underlay glyphs"
        );
    }

    #[test]
    fn rasterize_rgba_renders_analytic_rounded_border_as_outline_not_solid_fill() {
        use crate::{Frame, FrameContainer};
        use math::{CornerRadii, Stroke};

        let style = Frame::none()
            .with_fill(Color32::from_rgb(20, 30, 50))
            .with_stroke(Stroke::new(2.0, Color32::from_rgb(240, 80, 60)))
            .with_rounding(CornerRadii::same(16.0));
        let root = FrameContainer::new(
            style,
            Box::new(SizeBox::new().with_child(Text::new("", TextStyle::default()))),
        );
        let snapshot = UiScene::new(root).mesh_snapshot(Vec2::new(120.0, 80.0));
        let bg = [10, 12, 16, 255];
        let (w, h, rgba) = snapshot.rasterize_rgba(bg);
        let px = |x: u32, y: u32| -> [u8; 4] {
            let idx = ((y * w + x) * 4) as usize;
            [rgba[idx], rgba[idx + 1], rgba[idx + 2], rgba[idx + 3]]
        };
        // Center pixel must show the dark blue fill, NOT the red border color.
        let center = px(w / 2, h / 2);
        assert!(
            center[2] > center[0] && center[0] < 60,
            "expected dark blue interior, got {center:?}"
        );
        // Top-left corner (0, 0) outside radius 16 must remain background (clipped).
        assert_eq!(px(0, 0), bg, "expected rounded corner to clip (0, 0)");
        // Border pixel along top edge center (y=1 is the 2px stroke center) must show strong red.
        let top_edge = px(w / 2, 1);
        assert!(
            top_edge[0] > 150 && top_edge[0] > top_edge[2] * 2,
            "expected visible red border along top edge, got {top_edge:?}"
        );
    }

    #[test]
    fn write_png_and_compare_rgba_images_detect_exact_match_and_dirty_rect() {
        let dir = std::env::temp_dir().join(format!("eui_visual_diff_{}", Uuid::new_v4()));
        let png_a = dir.join("a.png");
        let png_b = dir.join("b.png");
        let diff_png = dir.join("diff.png");

        let root = Text::new("Hi", TextStyle::default());
        let snapshot = UiScene::new(root).mesh_snapshot(Vec2::new(64.0, 32.0));
        let (w, h) = snapshot.write_png(&png_a, [16, 20, 28, 255]).unwrap();
        assert_eq!((w, h), (64, 32));

        let (lw, lh, loaded) = load_rgba_png(&png_a).unwrap();
        assert_eq!((lw, lh), (64, 32));
        let exact = compare_rgba_images(lw, lh, &loaded, lw, lh, &loaded, 0).unwrap();
        assert!(exact.is_exact_match());
        assert_eq!(exact.dirty_rect, None);

        let mut modified = loaded.clone();
        let idx = ((10 * 64 + 12) * 4) as usize;
        modified[idx] = modified[idx].saturating_add(40);
        let idx2 = ((14 * 64 + 20) * 4) as usize;
        modified[idx2] = modified[idx2].saturating_add(40);
        save_rgba_png(&png_b, lw, lh, &modified).unwrap();

        let diff = compare_png_files(&png_b, &png_a, 0).unwrap();
        assert_eq!(diff.different_pixels, 2);
        assert_eq!(diff.dirty_rect, Some([12, 10, 9, 5]));
        assert!(diff.matches(40, 0.01));
        assert!(!diff.matches(39, 0.01));
        diff.write_diff_png(&diff_png).unwrap();
        assert!(diff_png.exists());

        let _ = fs::remove_dir_all(&dir);
    }
}
