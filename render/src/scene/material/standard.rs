use gldf_rs::gldf::ColorInformation;
use gltf::json::Value as JsonValue;
use gltf::texture::Info as TextureInfo;
use math::{Vec3, Vec4};

/// Physically based material definition compatible with both glTF and GLDF assets.
#[derive(Clone, Debug)]
pub struct StandardMaterial {
    pub base_color: Vec4,
    pub emissive: Vec3,
    pub emissive_strength: f32,
    pub metallic: f32,
    pub roughness: f32,
    pub normal_scale: f32,
    pub occlusion_strength: f32,
    pub transmission: f32,
    pub index_of_refraction: f32,
    pub alpha_cutoff: Option<f32>,
    pub double_sided: bool,
    pub clearcoat: ClearcoatProperties,
    pub sheen: SheenProperties,
    pub textures: StandardMaterialTextures,
}

#[derive(Clone, Debug)]
pub struct ClearcoatProperties {
    pub factor: f32,
    pub roughness: f32,
    pub normal_scale: f32,
}

impl Default for ClearcoatProperties {
    fn default() -> Self {
        Self {
            factor: 0.0,
            roughness: 0.0,
            normal_scale: 1.0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SheenProperties {
    pub color: Vec3,
    pub roughness: f32,
}

impl Default for SheenProperties {
    fn default() -> Self {
        Self {
            color: Vec3::ZERO,
            roughness: 0.0,
        }
    }
}

impl Default for StandardMaterial {
    fn default() -> Self {
        Self {
            base_color: Vec4::new(1.0, 1.0, 1.0, 1.0),
            emissive: Vec3::ZERO,
            emissive_strength: 1.0,
            metallic: 0.0,
            roughness: 0.5,
            normal_scale: 1.0,
            occlusion_strength: 1.0,
            transmission: 0.0,
            index_of_refraction: 1.5,
            alpha_cutoff: None,
            double_sided: false,
            clearcoat: ClearcoatProperties::default(),
            sheen: SheenProperties::default(),
            textures: StandardMaterialTextures::default(),
        }
    }
}

impl StandardMaterial {
    pub fn from_gltf(material: &gltf::Material) -> Self {
        let mut result = Self::default();
        let pbr = material.pbr_metallic_roughness();
        let base_factor = pbr.base_color_factor();
        result.base_color = Vec4::new(
            base_factor[0],
            base_factor[1],
            base_factor[2],
            base_factor[3],
        );
        let emissive = material.emissive_factor();
        result.emissive = Vec3::new(emissive[0], emissive[1], emissive[2]);
        result.metallic = pbr.metallic_factor();
        result.roughness = pbr.roughness_factor();
        result.normal_scale = material.normal_texture().map(|t| t.scale()).unwrap_or(1.0);
        result.occlusion_strength = material
            .occlusion_texture()
            .map(|t| t.strength())
            .unwrap_or(1.0);
        result.alpha_cutoff = material.alpha_cutoff();
        result.double_sided = material.double_sided();

        if let Some(info) = pbr.base_color_texture() {
            result.textures.base_color = Some(TextureSlot {
                reference: TextureReference::GltfImage(info.texture().source().index()),
                srgb: true,
            });
        }
        if let Some(info) = material.normal_texture() {
            result.textures.normal = Some(TextureSlot {
                reference: TextureReference::GltfImage(info.texture().source().index()),
                srgb: false,
            });
        }
        if let Some(info) = pbr.metallic_roughness_texture() {
            result.textures.metallic_roughness = Some(TextureSlot {
                reference: TextureReference::GltfImage(info.texture().source().index()),
                srgb: false,
            });
        }
        if let Some(info) = material.occlusion_texture() {
            result.textures.occlusion = Some(TextureSlot {
                reference: TextureReference::GltfImage(info.texture().source().index()),
                srgb: false,
            });
        }
        if let Some(info) = material.emissive_texture() {
            result.textures.emissive = Some(TextureSlot {
                reference: TextureReference::GltfImage(info.texture().source().index()),
                srgb: true,
            });
        }

        if let Some(transmission) = material.transmission() {
            result.transmission = transmission.transmission_factor();
            if let Some(info) = transmission.transmission_texture() {
                result.textures.transmission = Some(TextureSlot::from_texture_info(&info, false));
            }
        }

        if let Some(ior) = material.ior() {
            result.index_of_refraction = ior;
        }

        if let Some(strength) = material.emissive_strength() {
            result.emissive_strength = strength;
        }

        if let Some(clearcoat) = material.extension_value("KHR_materials_clearcoat") {
            parse_clearcoat_extension(&mut result, clearcoat);
        }

        if let Some(sheen) = material.extension_value("KHR_materials_sheen") {
            parse_sheen_extension(&mut result, sheen);
        }

        result
    }

    pub fn from_gldf_color(color: &ColorInformation) -> Self {
        let mut material = Self::default();

        if let Some(cie) = &color.cie1931_color_appearance {
            if let (Some(x), Some(y), Some(z)) = (cie.x, cie.y, cie.z) {
                let rgb = xyz_to_linear_rgb(x as f32, y as f32, z as f32);
                material.base_color = Vec4::new(rgb.x, rgb.y, rgb.z, 1.0);
                material.emissive = rgb;
            }
        } else if let Some(chroma) = &color.rated_chromacity_coordinate_values {
            let rgb = xy_to_linear_rgb(chroma.x as f32, chroma.y as f32, 1.0);
            material.base_color = Vec4::new(rgb.x, rgb.y, rgb.z, 1.0);
            material.emissive = rgb;
        } else if let Some(temp) = color.correlated_color_temperature {
            let rgb = color_temperature_to_rgb(temp as f32);
            material.base_color = Vec4::new(rgb.x, rgb.y, rgb.z, 1.0);
            material.emissive = rgb;
        }

        material.double_sided = true;
        material.transmission = 1.0;
        material.index_of_refraction = 1.0;
        material.roughness = 0.2;
        material.metallic = 0.0;
        material
    }

    pub fn to_uniform(&self) -> StandardMaterialUniform {
        StandardMaterialUniform::from(self)
    }
}

fn parse_clearcoat_extension(material: &mut StandardMaterial, value: &JsonValue) {
    let Some(object) = value.as_object() else {
        return;
    };

    if let Some(factor) = object.get("clearcoatFactor").and_then(JsonValue::as_f64) {
        material.clearcoat.factor = factor as f32;
    }

    if let Some(roughness) = object
        .get("clearcoatRoughnessFactor")
        .and_then(JsonValue::as_f64)
    {
        material.clearcoat.roughness = roughness as f32;
    }

    if let Some(slot_value) = object.get("clearcoatTexture") {
        if let Some(slot) = texture_slot_from_json(slot_value, false) {
            material.textures.clearcoat = Some(slot);
        }
    }

    if let Some(slot_value) = object.get("clearcoatRoughnessTexture") {
        if let Some(slot) = texture_slot_from_json(slot_value, false) {
            material.textures.clearcoat_roughness = Some(slot);
        }
    }

    if let Some(normal_value) = object.get("clearcoatNormalTexture") {
        if let Some(normal_object) = normal_value.as_object() {
            if let Some(scale) = normal_object.get("scale").and_then(JsonValue::as_f64) {
                material.clearcoat.normal_scale = scale as f32;
            }
        }
        if let Some(slot) = texture_slot_from_json(normal_value, false) {
            material.textures.clearcoat_normal = Some(slot);
        }
    }
}

fn parse_sheen_extension(material: &mut StandardMaterial, value: &JsonValue) {
    let Some(object) = value.as_object() else {
        return;
    };

    if let Some(color) = object.get("sheenColorFactor").and_then(json_value_to_vec3) {
        material.sheen.color = color;
    }

    if let Some(roughness) = object
        .get("sheenRoughnessFactor")
        .and_then(JsonValue::as_f64)
    {
        material.sheen.roughness = roughness as f32;
    }

    if let Some(slot_value) = object.get("sheenColorTexture") {
        if let Some(slot) = texture_slot_from_json(slot_value, true) {
            material.textures.sheen_color = Some(slot);
        }
    }

    if let Some(slot_value) = object.get("sheenRoughnessTexture") {
        if let Some(slot) = texture_slot_from_json(slot_value, false) {
            material.textures.sheen_roughness = Some(slot);
        }
    }
}

fn texture_slot_from_json(value: &JsonValue, srgb: bool) -> Option<TextureSlot> {
    let object = value.as_object()?;
    let index = object.get("index")?.as_u64()? as usize;
    Some(TextureSlot::from_texture_index(index, srgb))
}

fn json_value_to_vec3(value: &JsonValue) -> Option<Vec3> {
    let array = value.as_array()?;
    if array.len() < 3 {
        return None;
    }
    let x = array.get(0)?.as_f64()? as f32;
    let y = array.get(1)?.as_f64()? as f32;
    let z = array.get(2)?.as_f64()? as f32;
    Some(Vec3::new(x, y, z))
}

#[derive(Clone, Debug, Default)]
pub struct StandardMaterialTextures {
    pub base_color: Option<TextureSlot>,
    pub normal: Option<TextureSlot>,
    pub metallic_roughness: Option<TextureSlot>,
    pub occlusion: Option<TextureSlot>,
    pub emissive: Option<TextureSlot>,
    pub clearcoat: Option<TextureSlot>,
    pub clearcoat_roughness: Option<TextureSlot>,
    pub clearcoat_normal: Option<TextureSlot>,
    pub sheen_color: Option<TextureSlot>,
    pub sheen_roughness: Option<TextureSlot>,
    pub transmission: Option<TextureSlot>,
}

#[derive(Clone, Debug)]
pub struct TextureSlot {
    pub reference: TextureReference,
    pub srgb: bool,
}

impl TextureSlot {
    pub fn from_texture_info(info: &TextureInfo, srgb: bool) -> Self {
        Self {
            reference: TextureReference::GltfImage(info.texture().source().index()),
            srgb,
        }
    }

    pub fn from_texture_index(index: usize, srgb: bool) -> Self {
        Self {
            reference: TextureReference::GltfImage(index),
            srgb,
        }
    }
}

#[derive(Clone, Debug)]
pub enum TextureReference {
    GltfImage(usize),
    GldfFile(String),
}

#[repr(C)]
#[derive(Clone, Copy, Debug, bytemuck::Pod, bytemuck::Zeroable)]
pub struct StandardMaterialUniform {
    pub base_color_factor: [f32; 4],
    pub emissive_factor: [f32; 4],
    /// x: metallic, y: roughness, z: normal scale, w: occlusion strength
    pub surface_params: [f32; 4],
    /// x: transmission, y: index of refraction, z: alpha cutoff, w: double sided flag
    pub transmission_params: [f32; 4],
    /// x: clearcoat factor, y: roughness, z: normal scale, w reserved
    pub clearcoat_params: [f32; 4],
    /// xyz: sheen color, w unused
    pub sheen_color: [f32; 4],
    /// x: sheen roughness, remaining components unused
    pub sheen_params: [f32; 4],
    pub texture_flags: [u32; 4],
}

impl StandardMaterialUniform {
    pub const BASE_COLOR_TEXTURE_BIT: u32 = 1 << 0;
    pub const NORMAL_TEXTURE_BIT: u32 = 1 << 1;
    pub const METALLIC_ROUGHNESS_TEXTURE_BIT: u32 = 1 << 2;
    pub const OCCLUSION_TEXTURE_BIT: u32 = 1 << 3;
    pub const EMISSIVE_TEXTURE_BIT: u32 = 1 << 4;
    pub const CLEARCOAT_TEXTURE_BIT: u32 = 1 << 5;
    pub const CLEARCOAT_ROUGHNESS_TEXTURE_BIT: u32 = 1 << 6;
    pub const CLEARCOAT_NORMAL_TEXTURE_BIT: u32 = 1 << 7;
    pub const SHEEN_COLOR_TEXTURE_BIT: u32 = 1 << 8;
    pub const SHEEN_ROUGHNESS_TEXTURE_BIT: u32 = 1 << 9;
    pub const TRANSMISSION_TEXTURE_BIT: u32 = 1 << 10;

    fn set_flag(&mut self, bit: u32, enabled: bool) {
        if enabled {
            self.texture_flags[0] |= bit;
        } else {
            self.texture_flags[0] &= !bit;
        }
    }

    pub fn set_base_color_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::BASE_COLOR_TEXTURE_BIT, enabled);
    }

    pub fn set_normal_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::NORMAL_TEXTURE_BIT, enabled);
    }

    pub fn set_metallic_roughness_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::METALLIC_ROUGHNESS_TEXTURE_BIT, enabled);
    }

    pub fn set_occlusion_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::OCCLUSION_TEXTURE_BIT, enabled);
    }

    pub fn set_emissive_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::EMISSIVE_TEXTURE_BIT, enabled);
    }

    pub fn set_clearcoat_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::CLEARCOAT_TEXTURE_BIT, enabled);
    }

    pub fn set_clearcoat_roughness_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::CLEARCOAT_ROUGHNESS_TEXTURE_BIT, enabled);
    }

    pub fn set_clearcoat_normal_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::CLEARCOAT_NORMAL_TEXTURE_BIT, enabled);
    }

    pub fn set_sheen_color_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::SHEEN_COLOR_TEXTURE_BIT, enabled);
    }

    pub fn set_sheen_roughness_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::SHEEN_ROUGHNESS_TEXTURE_BIT, enabled);
    }

    pub fn set_transmission_texture_enabled(&mut self, enabled: bool) {
        self.set_flag(Self::TRANSMISSION_TEXTURE_BIT, enabled);
    }
}

impl From<&StandardMaterial> for StandardMaterialUniform {
    fn from(material: &StandardMaterial) -> Self {
        let base_color: [f32; 4] = material.base_color.into();
        let emissive: [f32; 3] = (material.emissive * material.emissive_strength).into();
        let mut uniform = Self {
            base_color_factor: base_color,
            emissive_factor: [emissive[0], emissive[1], emissive[2], 1.0],
            surface_params: [
                material.metallic,
                material.roughness.max(0.04),
                material.normal_scale,
                material.occlusion_strength,
            ],
            transmission_params: [
                material.transmission,
                material.index_of_refraction,
                material.alpha_cutoff.unwrap_or(-1.0),
                if material.double_sided { 1.0 } else { 0.0 },
            ],
            clearcoat_params: [
                material.clearcoat.factor,
                material.clearcoat.roughness.max(0.0),
                material.clearcoat.normal_scale,
                0.0,
            ],
            sheen_color: [
                material.sheen.color.x,
                material.sheen.color.y,
                material.sheen.color.z,
                0.0,
            ],
            sheen_params: [material.sheen.roughness.clamp(0.0, 1.0), 0.0, 0.0, 0.0],
            texture_flags: [0, 0, 0, 0],
        };

        uniform.set_base_color_texture_enabled(material.textures.base_color.is_some());
        uniform.set_normal_texture_enabled(material.textures.normal.is_some());
        uniform
            .set_metallic_roughness_texture_enabled(material.textures.metallic_roughness.is_some());
        uniform.set_occlusion_texture_enabled(material.textures.occlusion.is_some());
        uniform.set_emissive_texture_enabled(material.textures.emissive.is_some());
        uniform.set_clearcoat_texture_enabled(material.textures.clearcoat.is_some());
        uniform.set_clearcoat_roughness_texture_enabled(
            material.textures.clearcoat_roughness.is_some(),
        );
        uniform.set_clearcoat_normal_texture_enabled(material.textures.clearcoat_normal.is_some());
        uniform.set_sheen_color_texture_enabled(material.textures.sheen_color.is_some());
        uniform.set_sheen_roughness_texture_enabled(material.textures.sheen_roughness.is_some());
        uniform.set_transmission_texture_enabled(material.textures.transmission.is_some());

        uniform
    }
}

fn xyz_to_linear_rgb(x: f32, y: f32, z: f32) -> Vec3 {
    let r = 3.2406 * x - 1.5372 * y - 0.4986 * z;
    let g = -0.9689 * x + 1.8758 * y + 0.0415 * z;
    let b = 0.0557 * x - 0.2040 * y + 1.0570 * z;
    Vec3::new(r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0))
}

fn xy_to_linear_rgb(x: f32, y: f32, luminance: f32) -> Vec3 {
    if y <= 0.0 {
        return Vec3::splat(luminance);
    }
    let z_component = 1.0 - x - y;
    let luminance_y = luminance;
    let x_component = (luminance_y / y) * x;
    let z_component_rgb = (luminance_y / y) * z_component;
    xyz_to_linear_rgb(x_component, luminance_y, z_component_rgb)
}

fn color_temperature_to_rgb(kelvin: f32) -> Vec3 {
    let temperature = (kelvin / 100.0).clamp(1.0, 400.0);
    let red: f32;
    let green: f32;
    let blue: f32;

    if temperature <= 66.0 {
        red = 1.0;
        green = (0.39008158 * temperature.ln() - 0.63184144).clamp(0.0, 1.0);
        blue = if temperature <= 19.0 {
            0.0
        } else {
            (0.54320679 * (temperature - 10.0).ln() - 1.19625409).clamp(0.0, 1.0)
        };
    } else {
        red = (1.2929362 * (temperature - 60.0).powf(-0.13320476)).clamp(0.0, 1.0);
        green = (1.1298909 * (temperature - 60.0).powf(-0.07551485)).clamp(0.0, 1.0);
        blue = 1.0;
    }

    Vec3::new(red, green, blue)
}
