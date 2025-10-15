use std::collections::HashMap;
use std::fmt::Write as FmtWrite;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::core::{Vec2, Vec3, Vec4};
use crate::mesh3d::{Material, Mesh3d, SubMesh, Texture, Vertex3d};

#[derive(Debug, Clone)]
pub struct GltfDocument {
    pub json: String,
    pub bin: Vec<u8>,
}

impl Mesh3d {
    pub fn from_obj_str(data: &str) -> io::Result<Self> {
        parse_obj(data, None)
    }

    pub fn from_obj_file<P: AsRef<Path>>(path: P) -> io::Result<Self> {
        let path = path.as_ref();
        let raw = fs::read_to_string(path)?;
        let mut mesh = parse_obj(&raw, path.parent())?;
        if mesh.name.is_empty() {
            if let Some(stem) = path.file_stem().and_then(|s| s.to_str()) {
                mesh.name = stem.to_owned();
            }
        }
        Ok(mesh)
    }

    pub fn to_obj_string(&self) -> String {
        self.to_obj_with_mtl(None)
    }

    pub fn write_obj<P: AsRef<Path>>(&self, path: P) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mtl_path = if self.materials.is_empty() {
            None
        } else {
            Some(path.with_extension("mtl"))
        };
        let mtl_name = mtl_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str());
        let obj = self.to_obj_with_mtl(mtl_name);
        fs::write(path, obj)?;
        if let Some(mtl_path) = mtl_path {
            self.write_mtl(&mtl_path)?;
        }
        Ok(())
    }

    pub fn to_gltf_document(&self, bin_uri: impl Into<String>) -> io::Result<GltfDocument> {
        if self.vertices.is_empty() {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Mesh3d requires at least one vertex",
            ));
        }
        if self.submeshes.iter().all(|s| s.indices.is_empty()) {
            return Err(io::Error::new(
                ErrorKind::InvalidInput,
                "Mesh3d requires at least one triangle",
            ));
        }

        let bin_uri = bin_uri.into();
        let mut buffer = Vec::new();
        let mut buffer_views = Vec::new();
        let mut accessors = Vec::new();

        // Positions
        align_buffer(&mut buffer);
        let position_offset = buffer.len();
        let mut min = [f32::INFINITY; 3];
        let mut max = [f32::NEG_INFINITY; 3];
        for vertex in &self.vertices {
            let position = vertex.position;
            min[0] = min[0].min(position.x);
            min[1] = min[1].min(position.y);
            min[2] = min[2].min(position.z);
            max[0] = max[0].max(position.x);
            max[1] = max[1].max(position.y);
            max[2] = max[2].max(position.z);
            buffer.extend_from_slice(&position.x.to_le_bytes());
            buffer.extend_from_slice(&position.y.to_le_bytes());
            buffer.extend_from_slice(&position.z.to_le_bytes());
        }
        let position_length = buffer.len() - position_offset;
        let position_view = buffer_views.len();
        buffer_views.push(json!({
            "buffer": 0,
            "byteOffset": position_offset,
            "byteLength": position_length,
            "target": 34962,
        }));
        let position_accessor = accessors.len();
        accessors.push(json!({
            "bufferView": position_view,
            "componentType": 5126,
            "count": self.vertices.len(),
            "type": "VEC3",
            "min": min,
            "max": max,
        }));

        // Normals
        let normal_accessor = if self.has_normals() {
            align_buffer(&mut buffer);
            let offset = buffer.len();
            for vertex in &self.vertices {
                let normal = vertex.normal;
                buffer.extend_from_slice(&normal.x.to_le_bytes());
                buffer.extend_from_slice(&normal.y.to_le_bytes());
                buffer.extend_from_slice(&normal.z.to_le_bytes());
            }
            let length = buffer.len() - offset;
            let view_index = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": length,
                "target": 34962,
            }));
            let accessor_index = accessors.len();
            accessors.push(json!({
                "bufferView": view_index,
                "componentType": 5126,
                "count": self.vertices.len(),
                "type": "VEC3",
            }));
            Some(accessor_index)
        } else {
            None
        };

        // Tangents
        let tangent_accessor = if self.has_tangents() {
            align_buffer(&mut buffer);
            let offset = buffer.len();
            for vertex in &self.vertices {
                let tangent = vertex.tangent;
                buffer.extend_from_slice(&tangent.x.to_le_bytes());
                buffer.extend_from_slice(&tangent.y.to_le_bytes());
                buffer.extend_from_slice(&tangent.z.to_le_bytes());
                buffer.extend_from_slice(&tangent.w.to_le_bytes());
            }
            let length = buffer.len() - offset;
            let view_index = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": length,
                "target": 34962,
            }));
            let accessor_index = accessors.len();
            accessors.push(json!({
                "bufferView": view_index,
                "componentType": 5126,
                "count": self.vertices.len(),
                "type": "VEC4",
            }));
            Some(accessor_index)
        } else {
            None
        };

        // UVs
        let uv_accessor = if self.has_uv0() {
            align_buffer(&mut buffer);
            let offset = buffer.len();
            for vertex in &self.vertices {
                let uv = vertex.uv0;
                buffer.extend_from_slice(&uv.x.to_le_bytes());
                buffer.extend_from_slice(&uv.y.to_le_bytes());
            }
            let length = buffer.len() - offset;
            let view_index = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": length,
                "target": 34962,
            }));
            let accessor_index = accessors.len();
            accessors.push(json!({
                "bufferView": view_index,
                "componentType": 5126,
                "count": self.vertices.len(),
                "type": "VEC2",
            }));
            Some(accessor_index)
        } else {
            None
        };

        // Colors
        let color_accessor = if self.has_vertex_colors() {
            align_buffer(&mut buffer);
            let offset = buffer.len();
            for vertex in &self.vertices {
                let color = vertex.color;
                buffer.extend_from_slice(&color.x.to_le_bytes());
                buffer.extend_from_slice(&color.y.to_le_bytes());
                buffer.extend_from_slice(&color.z.to_le_bytes());
                buffer.extend_from_slice(&color.w.to_le_bytes());
            }
            let length = buffer.len() - offset;
            let view_index = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": length,
                "target": 34962,
            }));
            let accessor_index = accessors.len();
            accessors.push(json!({
                "bufferView": view_index,
                "componentType": 5126,
                "count": self.vertices.len(),
                "type": "VEC4",
            }));
            Some(accessor_index)
        } else {
            None
        };

        let mut primitives = Vec::new();
        for submesh in &self.submeshes {
            if submesh.indices.is_empty() {
                continue;
            }
            align_buffer(&mut buffer);
            let offset = buffer.len();
            let mut min_index = u32::MAX;
            let mut max_index = 0u32;
            for &index in &submesh.indices {
                min_index = min_index.min(index);
                max_index = max_index.max(index);
                buffer.extend_from_slice(&index.to_le_bytes());
            }
            let length = buffer.len() - offset;
            let view_index = buffer_views.len();
            buffer_views.push(json!({
                "buffer": 0,
                "byteOffset": offset,
                "byteLength": length,
                "target": 34963,
            }));
            let accessor_index = accessors.len();
            accessors.push(json!({
                "bufferView": view_index,
                "componentType": 5125,
                "count": submesh.indices.len(),
                "type": "SCALAR",
                "min": [min_index],
                "max": [max_index],
            }));

            let mut attributes = Map::new();
            attributes.insert("POSITION".to_string(), json!(position_accessor));
            if let Some(normal) = normal_accessor {
                attributes.insert("NORMAL".to_string(), json!(normal));
            }
            if let Some(tangent) = tangent_accessor {
                attributes.insert("TANGENT".to_string(), json!(tangent));
            }
            if let Some(uv) = uv_accessor {
                attributes.insert("TEXCOORD_0".to_string(), json!(uv));
            }
            if let Some(color) = color_accessor {
                attributes.insert("COLOR_0".to_string(), json!(color));
            }

            let mut primitive = Map::new();
            primitive.insert("attributes".to_string(), Value::Object(attributes));
            primitive.insert("indices".to_string(), json!(accessor_index));
            primitive.insert("mode".to_string(), json!(4));
            if let Some(material_index) = submesh.material {
                if material_index < self.materials.len() {
                    primitive.insert("material".to_string(), json!(material_index));
                }
            }
            primitives.push(Value::Object(primitive));
        }

        let mesh_name = if self.name.is_empty() {
            "Mesh3d".to_string()
        } else {
            self.name.clone()
        };
        let meshes = vec![json!({
            "name": mesh_name,
            "primitives": primitives,
        })];

        let nodes = vec![json!({
            "mesh": 0,
            "name": mesh_name,
        })];

        let scenes = vec![json!({
            "name": "Scene",
            "nodes": [0],
        })];

        let mut materials = Vec::new();
        for material in &self.materials {
            let mut pbr = Map::new();
            pbr.insert(
                "baseColorFactor".to_string(),
                json!([
                    material.base_color.x,
                    material.base_color.y,
                    material.base_color.z,
                    material.base_color.w
                ]),
            );
            pbr.insert("metallicFactor".to_string(), json!(material.metallic));
            pbr.insert("roughnessFactor".to_string(), json!(material.roughness));
            if let Some(texture_index) = material.base_color_texture {
                if texture_index < self.textures.len() {
                    pbr.insert(
                        "baseColorTexture".to_string(),
                        json!({ "index": texture_index }),
                    );
                }
            }

            let mut material_object = Map::new();
            material_object.insert("name".to_string(), json!(material.name.clone()));
            material_object.insert("pbrMetallicRoughness".to_string(), Value::Object(pbr));
            materials.push(Value::Object(material_object));
        }

        let mut images = Vec::new();
        let mut textures = Vec::new();
        if !self.textures.is_empty() {
            for (index, texture) in self.textures.iter().enumerate() {
                images.push(json!({
                    "name": texture.name,
                    "uri": texture.uri,
                }));
                textures.push(json!({
                    "sampler": 0,
                    "source": index,
                }));
            }
        }

        let mut root = Map::new();
        root.insert(
            "asset".to_string(),
            json!({ "generator": "math::Mesh3d", "version": "2.0" }),
        );
        root.insert(
            "buffers".to_string(),
            json!([{ "byteLength": buffer.len(), "uri": bin_uri }]),
        );
        root.insert("bufferViews".to_string(), Value::Array(buffer_views));
        root.insert("accessors".to_string(), Value::Array(accessors));
        root.insert("meshes".to_string(), Value::Array(meshes));
        root.insert("nodes".to_string(), Value::Array(nodes));
        root.insert("scenes".to_string(), Value::Array(scenes));
        root.insert("scene".to_string(), json!(0));
        if !materials.is_empty() {
            root.insert("materials".to_string(), Value::Array(materials));
        }
        if !textures.is_empty() {
            root.insert("textures".to_string(), Value::Array(textures));
            root.insert(
                "samplers".to_string(),
                Value::Array(vec![json!({
                    "magFilter": 9729,
                    "minFilter": 9729,
                    "wrapS": 10497,
                    "wrapT": 10497,
                })]),
            );
            root.insert("images".to_string(), Value::Array(images));
        }

        let json = serde_json::to_string_pretty(&Value::Object(root))
            .map_err(|err| io::Error::new(ErrorKind::InvalidData, err))?;

        Ok(GltfDocument { json, bin: buffer })
    }

    pub fn write_gltf<P: AsRef<Path>>(&self, path: P) -> io::Result<()> {
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let bin_path = path.with_extension("bin");
        let bin_file_name = bin_path
            .file_name()
            .and_then(|s| s.to_str())
            .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "Invalid GLTF file name"))?;
        let document = self.to_gltf_document(bin_file_name)?;
        fs::write(&bin_path, document.bin)?;
        fs::write(path, document.json)?;
        Ok(())
    }

    fn to_obj_with_mtl(&self, mtl_name: Option<&str>) -> String {
        let mut output = String::new();
        writeln!(output, "# Generated by math::Mesh3d").ok();
        if !self.name.is_empty() {
            writeln!(output, "o {}", self.name).ok();
        }
        if let Some(mtl) = mtl_name {
            writeln!(output, "mtllib {}", mtl).ok();
        }

        for vertex in &self.vertices {
            writeln!(
                output,
                "v {} {} {}",
                vertex.position.x, vertex.position.y, vertex.position.z
            )
            .ok();
        }
        let has_uv = self.has_uv0();
        if has_uv {
            for vertex in &self.vertices {
                writeln!(output, "vt {} {}", vertex.uv0.x, vertex.uv0.y).ok();
            }
        }
        let has_normals = self.has_normals();
        if has_normals {
            for vertex in &self.vertices {
                writeln!(
                    output,
                    "vn {} {} {}",
                    vertex.normal.x, vertex.normal.y, vertex.normal.z
                )
                .ok();
            }
        }

        for submesh in &self.submeshes {
            if submesh.indices.is_empty() {
                continue;
            }
            if !submesh.name.is_empty() {
                writeln!(output, "g {}", submesh.name).ok();
            }
            if let Some(material_index) = submesh.material {
                if let Some(material) = self.materials.get(material_index) {
                    writeln!(output, "usemtl {}", material.name).ok();
                }
            }
            for face in submesh.indices.chunks(3) {
                if face.len() < 3 {
                    continue;
                }
                let a = face[0] + 1;
                let b = face[1] + 1;
                let c = face[2] + 1;
                let face_line = match (has_uv, has_normals) {
                    (true, true) => format!("{a}/{a}/{a} {b}/{b}/{b} {c}/{c}/{c}"),
                    (true, false) => format!("{a}/{a} {b}/{b} {c}/{c}"),
                    (false, true) => format!("{a}//{a} {b}//{b} {c}//{c}"),
                    (false, false) => format!("{a} {b} {c}"),
                };
                writeln!(output, "f {}", face_line).ok();
            }
        }

        output
    }

    fn write_mtl<P: AsRef<Path>>(&self, path: P) -> io::Result<()> {
        if self.materials.is_empty() {
            return Ok(());
        }
        let path = path.as_ref();
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output = String::new();
        for material in &self.materials {
            writeln!(output, "newmtl {}", material.name).ok();
            writeln!(
                output,
                "Kd {} {} {}",
                material.base_color.x, material.base_color.y, material.base_color.z
            )
            .ok();
            writeln!(output, "d {}", material.base_color.w).ok();
            let shininess = (1.0 - material.roughness).clamp(0.0, 1.0) * 1000.0;
            writeln!(output, "Ns {}", shininess).ok();
            if let Some(texture_index) = material.base_color_texture {
                if let Some(texture) = self.textures.get(texture_index) {
                    writeln!(output, "map_Kd {}", texture.uri).ok();
                }
            }
            output.push('\n');
        }
        fs::write(path, output)
    }
}

#[derive(Hash, PartialEq, Eq)]
struct VertexKey {
    position: usize,
    texcoord: Option<usize>,
    normal: Option<usize>,
}

fn parse_obj(data: &str, base_dir: Option<&Path>) -> io::Result<Mesh3d> {
    let mut positions = Vec::new();
    let mut normals = Vec::new();
    let mut texcoords = Vec::new();

    let mut mesh = Mesh3d::default();
    let mut vertex_lookup: HashMap<VertexKey, u32> = HashMap::new();
    let mut material_lookup: HashMap<String, usize> = HashMap::new();
    let mut texture_lookup: HashMap<String, usize> = HashMap::new();

    let mut current_submesh_index = mesh.add_submesh(SubMesh::new("Default", None));
    let mut current_material: Option<usize> = None;

    for line in data.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        match keyword {
            "v" => {
                let x: f32 = parse_f32(parts.next(), "vertex x")?;
                let y: f32 = parse_f32(parts.next(), "vertex y")?;
                let z: f32 = parse_f32(parts.next(), "vertex z")?;
                positions.push(Vec3::new(x, y, z));
            }
            "vt" => {
                let u: f32 = parse_f32(parts.next(), "uv u")?;
                let v: f32 = parse_f32(parts.next(), "uv v")?;
                texcoords.push(Vec2::new(u, v));
            }
            "vn" => {
                let x: f32 = parse_f32(parts.next(), "normal x")?;
                let y: f32 = parse_f32(parts.next(), "normal y")?;
                let z: f32 = parse_f32(parts.next(), "normal z")?;
                normals.push(Vec3::new(x, y, z));
            }
            "o" | "g" => {
                let name = parts.collect::<Vec<_>>().join(" ");
                if !name.is_empty() {
                    if mesh.name.is_empty() {
                        mesh.name = name.clone();
                    }
                    let current = &mut mesh.submeshes[current_submesh_index];
                    if current.indices.is_empty() {
                        current.name = name;
                    } else {
                        current_submesh_index =
                            mesh.add_submesh(SubMesh::new(name, current_material));
                    }
                }
            }
            "mtllib" => {
                if let Some(base_dir) = base_dir {
                    for lib in parts {
                        let mtl_path = base_dir.join(lib);
                        match parse_mtl_file(&mtl_path, &mut mesh.textures, &mut texture_lookup) {
                            Ok(materials) => {
                                for material in materials {
                                    let index = mesh.materials.len();
                                    material_lookup.insert(material.name.clone(), index);
                                    mesh.materials.push(material);
                                }
                            }
                            Err(err) => return Err(err),
                        }
                    }
                }
            }
            "usemtl" => {
                let name = parts.collect::<Vec<_>>().join(" ");
                let material_index = material_lookup.get(&name).copied();
                let current = &mut mesh.submeshes[current_submesh_index];
                if current.indices.is_empty() {
                    current.material = material_index;
                    if current.name.is_empty() && !name.is_empty() {
                        current.name = name.clone();
                    }
                } else if current.material != material_index {
                    current_submesh_index =
                        mesh.add_submesh(SubMesh::new(name.clone(), material_index));
                }
                current_material = material_index;
            }
            "f" => {
                let mut indices = Vec::new();
                for token in parts {
                    let (position, texcoord, normal) =
                        parse_face_vertex(token, positions.len(), texcoords.len(), normals.len())?;
                    let key = VertexKey {
                        position,
                        texcoord,
                        normal,
                    };
                    let entry = vertex_lookup.entry(key).or_insert_with(|| {
                        let mut vertex = Vertex3d::default();
                        vertex.position = positions[position];
                        if let Some(tex) = texcoord {
                            vertex.uv0 = texcoords[tex];
                        }
                        if let Some(norm) = normal {
                            vertex.normal = normals[norm];
                        }
                        mesh.add_vertex(vertex)
                    });
                    indices.push(*entry);
                }
                if indices.len() >= 3 {
                    for tri in 1..(indices.len() - 1) {
                        let a = indices[0];
                        let b = indices[tri];
                        let c = indices[tri + 1];
                        mesh.submeshes[current_submesh_index].push_triangle(a, b, c);
                    }
                }
            }
            _ => {}
        }
    }

    mesh.submeshes.retain(|s| !s.indices.is_empty());
    if mesh.submeshes.is_empty() {
        mesh.submeshes.push(SubMesh::new("Default", None));
    }

    Ok(mesh)
}

fn parse_face_vertex(
    token: &str,
    position_count: usize,
    texcoord_count: usize,
    normal_count: usize,
) -> io::Result<(usize, Option<usize>, Option<usize>)> {
    let parts: Vec<&str> = token.split('/').collect();
    if parts.is_empty() {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "Face definition is empty",
        ));
    }
    let position = parse_index(parts[0], position_count)?;
    let texcoord = if parts.len() > 1 && !parts[1].is_empty() {
        Some(parse_index(parts[1], texcoord_count)?)
    } else {
        None
    };
    let normal = if parts.len() > 2 && !parts[2].is_empty() {
        Some(parse_index(parts[2], normal_count)?)
    } else {
        None
    };
    Ok((position, texcoord, normal))
}

fn parse_index(value: &str, count: usize) -> io::Result<usize> {
    let raw: i32 = value
        .parse()
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, format!("Invalid index: {value}")))?;
    let index = if raw < 0 {
        (count as i32 + raw) as usize
    } else {
        (raw - 1) as usize
    };
    if index >= count {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("Index {value} out of range"),
        ));
    }
    Ok(index)
}

fn parse_f32(value: Option<&str>, label: &str) -> io::Result<f32> {
    let Some(raw) = value else {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            format!("Missing component for {label}"),
        ));
    };
    raw.parse().map_err(|_| {
        io::Error::new(
            ErrorKind::InvalidData,
            format!("Invalid float value for {label}: {raw}"),
        )
    })
}

fn parse_mtl_file(
    path: &Path,
    textures: &mut Vec<Texture>,
    texture_lookup: &mut HashMap<String, usize>,
) -> io::Result<Vec<Material>> {
    let data = fs::read_to_string(path)?;
    let mut materials = Vec::new();
    let mut current: Option<Material> = None;
    for line in data.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(keyword) = parts.next() else {
            continue;
        };
        match keyword {
            "newmtl" => {
                if let Some(material) = current.take() {
                    materials.push(material);
                }
                let name = parts.collect::<Vec<_>>().join(" ");
                current = Some(Material::new(if name.is_empty() {
                    "Material"
                } else {
                    &name
                }));
                if let Some(current_material) = current.as_mut() {
                    if !name.is_empty() {
                        current_material.name = name;
                    }
                }
            }
            "Kd" => {
                if let Some(material) = current.as_mut() {
                    let r: f32 = parse_f32(parts.next(), "Kd r")?;
                    let g: f32 = parse_f32(parts.next(), "Kd g")?;
                    let b: f32 = parse_f32(parts.next(), "Kd b")?;
                    material.base_color = Vec4::new(r, g, b, material.base_color.w);
                }
            }
            "d" => {
                if let Some(material) = current.as_mut() {
                    let alpha: f32 = parse_f32(parts.next(), "alpha")?;
                    material.base_color.w = alpha;
                }
            }
            "Ns" => {
                if let Some(material) = current.as_mut() {
                    let shininess: f32 = parse_f32(parts.next(), "shininess")?;
                    material.roughness = (1.0 - (shininess / 1000.0)).clamp(0.0, 1.0);
                }
            }
            "map_Kd" => {
                if let Some(material) = current.as_mut() {
                    if let Some(path_str) = parts.next() {
                        let texture_index =
                            get_or_insert_texture(path_str, textures, texture_lookup);
                        material.base_color_texture = Some(texture_index);
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(material) = current {
        materials.push(material);
    }
    Ok(materials)
}

fn get_or_insert_texture(
    uri: &str,
    textures: &mut Vec<Texture>,
    texture_lookup: &mut HashMap<String, usize>,
) -> usize {
    if let Some(index) = texture_lookup.get(uri) {
        *index
    } else {
        let name = Path::new(uri)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(uri)
            .to_string();
        textures.push(Texture::new(name, uri.to_string()));
        let index = textures.len() - 1;
        texture_lookup.insert(uri.to_string(), index);
        index
    }
}

fn align_buffer(buffer: &mut Vec<u8>) {
    while buffer.len() % 4 != 0 {
        buffer.push(0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::{Vec2, Vec3};
    use serde_json::Value;

    #[test]
    fn parse_basic_obj() {
        let obj = r#"
v 0.0 0.0 0.0
v 1.0 0.0 0.0
v 0.0 1.0 0.0
vt 0.0 0.0
vt 1.0 0.0
vt 0.0 1.0
vn 0.0 0.0 1.0
usemtl Default
f 1/1/1 2/2/1 3/3/1
"#;

        let mesh = Mesh3d::from_obj_str(obj).expect("parse obj");
        assert_eq!(mesh.vertices.len(), 3);
        assert_eq!(mesh.submeshes.len(), 1);
        assert_eq!(mesh.submeshes[0].indices.len(), 3);
        assert!(mesh.has_normals());
        assert!(mesh.has_uv0());
    }

    #[test]
    fn obj_export_contains_faces() {
        let mut mesh = Mesh3d::new("Tri");
        let a = mesh.add_vertex(Vertex3d::new(Vec3::new(0.0, 0.0, 0.0)));
        let b = mesh.add_vertex(Vertex3d::new(Vec3::new(1.0, 0.0, 0.0)));
        let c = mesh.add_vertex(Vertex3d::new(Vec3::new(0.0, 1.0, 0.0)));
        let submesh_index = mesh.add_submesh(SubMesh::new("Main", None));
        mesh.submeshes[submesh_index].push_triangle(a, b, c);

        let obj = mesh.to_obj_string();
        assert!(obj.contains("o Tri"));
        assert!(obj.contains("f 1 2 3"));
    }

    #[test]
    fn gltf_document_has_expected_structure() {
        let mut mesh = Mesh3d::new("Tri");
        let mut v0 = Vertex3d::new(Vec3::new(0.0, 0.0, 0.0));
        v0.normal = Vec3::new(0.0, 0.0, 1.0);
        v0.uv0 = Vec2::new(0.0, 0.0);
        let mut v1 = Vertex3d::new(Vec3::new(1.0, 0.0, 0.0));
        v1.normal = Vec3::new(0.0, 0.0, 1.0);
        v1.uv0 = Vec2::new(1.0, 0.0);
        let mut v2 = Vertex3d::new(Vec3::new(0.0, 1.0, 0.0));
        v2.normal = Vec3::new(0.0, 0.0, 1.0);
        v2.uv0 = Vec2::new(0.0, 1.0);

        let i0 = mesh.add_vertex(v0);
        let i1 = mesh.add_vertex(v1);
        let i2 = mesh.add_vertex(v2);

        let texture_index = mesh.add_texture(Texture::new("Albedo", "albedo.png"));
        let material_index =
            mesh.add_material(Material::new("Mat").with_base_color_texture(texture_index));

        let submesh_index = mesh.add_submesh(SubMesh::new("Main", Some(material_index)));
        mesh.submeshes[submesh_index].push_triangle(i0, i1, i2);

        let document = mesh
            .to_gltf_document("tri.bin")
            .expect("gltf document generation");
        assert_eq!(document.bin.len(), 108);

        let json: Value = serde_json::from_str(&document.json).expect("parse gltf json");
        assert_eq!(json["buffers"][0]["uri"], "tri.bin");
        assert_eq!(json["meshes"][0]["primitives"].as_array().unwrap().len(), 1);
        assert_eq!(json["materials"].as_array().unwrap().len(), 1);
        assert_eq!(json["textures"].as_array().unwrap().len(), 1);
        assert_eq!(json["images"].as_array().unwrap()[0]["uri"], "albedo.png");
    }
}
