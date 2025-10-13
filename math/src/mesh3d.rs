use crate::core::{Vec2, Vec3, Vec4};

/// 3D 网格的单个顶点，参考 Unity `Mesh` 的顶点结构。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex3d {
    pub position: Vec3,
    pub normal: Vec3,
    pub tangent: Vec4,
    pub uv0: Vec2,
    pub color: Vec4,
}

impl Vertex3d {
    pub fn new(position: Vec3) -> Self {
        Self {
            position,
            normal: Vec3::ZERO,
            tangent: Vec4::new(1.0, 0.0, 0.0, 1.0),
            uv0: Vec2::ZERO,
            color: Vec4::new(1.0, 1.0, 1.0, 1.0),
        }
    }

    pub fn with_normal(mut self, normal: Vec3) -> Self {
        self.normal = normal;
        self
    }

    pub fn with_tangent(mut self, tangent: Vec4) -> Self {
        self.tangent = tangent;
        self
    }

    pub fn with_uv(mut self, uv: Vec2) -> Self {
        self.uv0 = uv;
        self
    }

    pub fn with_color(mut self, color: Vec4) -> Self {
        self.color = color;
        self
    }
}

impl Default for Vertex3d {
    fn default() -> Self {
        Self::new(Vec3::ZERO)
    }
}

/// 网格中的一个子网格，对应 Unity 中的 sub-mesh。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SubMesh {
    pub name: String,
    pub material: Option<usize>,
    pub indices: Vec<u32>,
}

impl SubMesh {
    pub fn new(name: impl Into<String>, material: Option<usize>) -> Self {
        Self {
            name: name.into(),
            material,
            indices: Vec::new(),
        }
    }

    pub fn push_triangle(&mut self, a: u32, b: u32, c: u32) {
        self.indices.extend_from_slice(&[a, b, c]);
    }
}

/// 表示一个与材质相关的纹理资源。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Texture {
    pub name: String,
    pub uri: String,
}

impl Texture {
    pub fn new(name: impl Into<String>, uri: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            uri: uri.into(),
        }
    }
}

/// PBR 材质定义，参考 Unity 的标准材质。
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub name: String,
    pub base_color: Vec4,
    pub metallic: f32,
    pub roughness: f32,
    pub base_color_texture: Option<usize>,
}

impl Material {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            base_color: Vec4::new(1.0, 1.0, 1.0, 1.0),
            metallic: 0.0,
            roughness: 1.0,
            base_color_texture: None,
        }
    }

    pub fn with_base_color(mut self, color: Vec4) -> Self {
        self.base_color = color;
        self
    }

    pub fn with_metallic(mut self, metallic: f32) -> Self {
        self.metallic = metallic;
        self
    }

    pub fn with_roughness(mut self, roughness: f32) -> Self {
        self.roughness = roughness;
        self
    }

    pub fn with_base_color_texture(mut self, texture_index: usize) -> Self {
        self.base_color_texture = Some(texture_index);
        self
    }
}

impl Default for Material {
    fn default() -> Self {
        Self::new("Material")
    }
}

/// Unity 风格的 3D 网格容器。
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh3d {
    pub name: String,
    pub vertices: Vec<Vertex3d>,
    pub submeshes: Vec<SubMesh>,
    pub materials: Vec<Material>,
    pub textures: Vec<Texture>,
}

impl Mesh3d {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    pub fn with_capacity(
        name: impl Into<String>,
        vertex_capacity: usize,
        submesh_capacity: usize,
    ) -> Self {
        Self {
            name: name.into(),
            vertices: Vec::with_capacity(vertex_capacity),
            submeshes: Vec::with_capacity(submesh_capacity),
            materials: Vec::new(),
            textures: Vec::new(),
        }
    }

    pub fn add_vertex(&mut self, vertex: Vertex3d) -> u32 {
        let index = self.vertices.len() as u32;
        self.vertices.push(vertex);
        index
    }

    pub fn add_submesh(&mut self, submesh: SubMesh) -> usize {
        self.submeshes.push(submesh);
        self.submeshes.len() - 1
    }

    pub fn ensure_submesh(&mut self, index: usize) {
        if self.submeshes.len() <= index {
            self.submeshes.resize_with(index + 1, Default::default);
        }
    }

    pub fn add_material(&mut self, material: Material) -> usize {
        self.materials.push(material);
        self.materials.len() - 1
    }

    pub fn add_texture(&mut self, texture: Texture) -> usize {
        self.textures.push(texture);
        self.textures.len() - 1
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    pub fn triangle_count(&self) -> usize {
        self.submeshes
            .iter()
            .map(|submesh| submesh.indices.len() / 3)
            .sum()
    }

    pub fn has_normals(&self) -> bool {
        self.vertices.iter().any(|v| v.normal != Vec3::ZERO)
    }

    pub fn has_tangents(&self) -> bool {
        let default = Vec4::new(1.0, 0.0, 0.0, 1.0);
        self.vertices.iter().any(|v| v.tangent != default)
    }

    pub fn has_uv0(&self) -> bool {
        self.vertices.iter().any(|v| v.uv0 != Vec2::ZERO)
    }

    pub fn has_vertex_colors(&self) -> bool {
        self.vertices
            .iter()
            .any(|v| v.color != Vec4::new(1.0, 1.0, 1.0, 1.0))
    }
}
