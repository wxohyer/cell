//! 有界控件投影与类型化 Draft 编辑，不执行 Project 写入。
use super::*;
use editor_ui_shared::color_editor::{linear_to_srgb, srgb_to_linear};
use eui::widgets::action::UiColorSource;
use scene_editor::MaterialTextureBindingEdit;

pub(super) const ROLES: [(TextureUsage, &str, &str); 7] = [
    (
        TextureUsage::BaseColor,
        "base_color",
        "基础颜色 · sRGB / RGBA",
    ),
    (
        TextureUsage::MetallicRoughness,
        "metallic_roughness",
        "金属/粗糙度 · Linear / G粗糙B金属",
    ),
    (TextureUsage::Normal, "normal", "法线 · Linear / RGB +Y"),
    (TextureUsage::Occlusion, "occlusion", "遮蔽 · Linear / R"),
    (TextureUsage::Emissive, "emissive", "自发光 · sRGB / RGB"),
    (
        TextureUsage::SpecularWeight,
        "specular_weight",
        "高光权重 · Linear / A",
    ),
    (
        TextureUsage::SpecularColor,
        "specular_color",
        "高光颜色 · sRGB / RGB",
    ),
];
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ColorField {
    Base,
    Emissive,
    Specular,
    ClearcoatTint,
    SheenTint,
    VolumeAttenuation,
}

impl ColorField {
    pub fn shows_alpha(self) -> bool {
        self == Self::Base
    }

    pub fn exact_channels(self) -> &'static [&'static str] {
        match self {
            Self::Emissive => &[
                "ma-author-emissive-r",
                "ma-author-emissive-g",
                "ma-author-emissive-b",
            ],
            Self::Specular => &[
                "ma-author-specular-r",
                "ma-author-specular-g",
                "ma-author-specular-b",
            ],
            _ => &[],
        }
    }

    fn rgba(self, edit: &MaterialDefinitionEdit) -> [f64; 4] {
        let [r, g, b] = match self {
            Self::Base => return edit.base.base_color,
            Self::Emissive => edit.base.emissive,
            Self::Specular => edit.extensions.specular_color,
            Self::ClearcoatTint => edit.extensions.clearcoat.tint,
            Self::SheenTint => edit.extensions.sheen.tint,
            Self::VolumeAttenuation => edit.extensions.volume.attenuation_color,
        };
        [r, g, b, 1.]
    }

    fn set_rgba(self, edit: &mut MaterialDefinitionEdit, rgba: [f64; 4]) {
        let [r, g, b, _] = rgba;
        match self {
            Self::Base => edit.base.base_color = rgba,
            Self::Emissive => edit.base.emissive = [r, g, b],
            Self::Specular => edit.extensions.specular_color = [r, g, b],
            Self::ClearcoatTint => edit.extensions.clearcoat.tint = [r, g, b],
            Self::SheenTint => edit.extensions.sheen.tint = [r, g, b],
            Self::VolumeAttenuation => edit.extensions.volume.attenuation_color = [r, g, b],
        }
    }

    fn display_scale(self, [r, g, b, _]: [f64; 4]) -> f64 {
        if self.exact_channels().is_empty() {
            1.
        } else {
            r.max(g).max(b).max(1.)
        }
    }

    pub fn swatch(self, edit: &MaterialDefinitionEdit) -> math::Color32 {
        let rgba = self.rgba(edit);
        let [r, g, b, a] = Self::display_bytes(rgba, self.display_scale(rgba));
        math::Color32::from_rgba_unmultiplied(r, g, b, a)
    }

    fn display_bytes([r, g, b, a]: [f64; 4], scale: f64) -> [u8; 4] {
        let [r, g, b] = [r, g, b].map(|channel| linear_to_srgb(channel / scale));
        [r, g, b, byte(a)]
    }

    /// Interpret every sample against one exact edit baseline. The byte swatch is a
    /// view of the author's linear values; it never replaces untouched components.
    pub fn edit_sample(
        self,
        candidate: &mut MaterialDefinitionEdit,
        baseline: &MaterialDefinitionEdit,
        rgba: [u8; 4],
        source: Option<UiColorSource>,
    ) {
        let exact = self.rgba(baseline);
        let scale = self.display_scale(exact);
        let display = Self::display_bytes(exact, scale);
        let mut next = exact;
        for (index, (new, old)) in rgba.into_iter().zip(display).enumerate() {
            if new == old {
                continue;
            }
            let normalized = f64::from(new) / 255.;
            if index < 3 {
                if source != Some(UiColorSource::Alpha) {
                    next[index] = srgb_to_linear(new) * scale;
                }
            } else if self.shows_alpha()
                && !matches!(
                    source,
                    Some(UiColorSource::Palette | UiColorSource::Hue | UiColorSource::Preset(_))
                )
            {
                next[3] = normalized;
            }
        }
        self.set_rgba(candidate, next);
    }
}

fn byte(normalized: f64) -> u8 {
    (normalized.clamp(0., 1.) * 255.).round() as u8
}

pub(super) fn same_nonbase(a: &MaterialDefinitionEdit, b: &MaterialDefinitionEdit) -> bool {
    a.extensions == b.extensions
        && a.alpha == b.alpha
        && a.double_sided == b.double_sided
        && a.textures == b.textures
}
pub(super) fn validate(edit: &MaterialDefinitionEdit) -> Result<(), ()> {
    let mut material = MaterialAsset {
        model: MaterialModel::Pbr {
            base_color: edit.base.base_color,
            metallic: edit.base.metallic,
            roughness: edit.base.roughness,
            emissive: edit.base.emissive,
            normal_scale: edit.base.normal_scale,
            occlusion_strength: edit.base.occlusion_strength,
            extensions: edit.extensions,
        },
        alpha: edit.alpha.clone(),
        double_sided: edit.double_sided,
        textures: vec![],
    };
    if edit.textures.len() > 7 {
        return Err(());
    }
    for (index, binding) in edit.textures.iter().enumerate() {
        material.textures.push(TextureBinding {
            id: binding.existing_id.clone().unwrap_or_else(|| {
                // 这些临时校验身份不进入命令，须避免与合法来源分配的 LocalId 冲突。
                (0..=7)
                    .map(|suffix| {
                        LocalId::new(format!("draft-{index}-{suffix}"))
                            .expect("bounded temporary identity")
                    })
                    .find(|id| {
                        !edit
                            .textures
                            .iter()
                            .any(|binding| binding.existing_id.as_ref() == Some(id))
                    })
                    .expect("seven bindings cannot occupy eight candidates")
            }),
            texture: binding.texture,
            usage: binding.usage,
            color_space: binding.color_space,
            channels: binding.channels,
            uv_set: binding.uv_set,
            transform: binding.transform,
            sampler: binding.sampler,
        });
    }
    material.validate().map_err(|_| ())
}
pub(super) fn field(key: &str) -> Option<(TextureUsage, &str)> {
    let key = key.strip_prefix("ma-texture-")?;
    ROLES.iter().find_map(|(usage, role, _)| {
        let field = key.strip_prefix(role)?.strip_prefix('-')?;
        Some((*usage, field))
    })
}
pub(super) fn number(edit: &MaterialDefinitionEdit, key: &str) -> Option<f64> {
    Some(match key {
        "ma-author-metallic" => edit.base.metallic,
        "ma-author-roughness" => edit.base.roughness,
        "ma-author-emissive-r" => edit.base.emissive[0],
        "ma-author-emissive-g" => edit.base.emissive[1],
        "ma-author-emissive-b" => edit.base.emissive[2],
        "ma-author-normal-scale" => edit.base.normal_scale,
        "ma-author-occlusion" => edit.base.occlusion_strength,
        "ma-author-ior" => edit.extensions.ior,
        "ma-author-specular-weight" => edit.extensions.specular_weight,
        "ma-author-specular-r" => edit.extensions.specular_color[0],
        "ma-author-specular-g" => edit.extensions.specular_color[1],
        "ma-author-specular-b" => edit.extensions.specular_color[2],
        "ma-author-anisotropy-strength" => edit.extensions.anisotropy.strength,
        "ma-author-anisotropy-rotation" => edit.extensions.anisotropy.rotation,
        "ma-author-transmission-factor" => edit.extensions.transmission.factor,
        "ma-author-sheen-weight" => edit.extensions.sheen.weight,
        "ma-author-sheen-roughness" => edit.extensions.sheen.roughness,

        "ma-author-volume-distance" => edit.extensions.volume.attenuation_distance,
        "ma-author-subsurface-weight" => edit.extensions.subsurface.weight,
        "ma-author-subsurface-radius-r" => edit.extensions.subsurface.radius[0],
        "ma-author-subsurface-radius-g" => edit.extensions.subsurface.radius[1],
        "ma-author-subsurface-radius-b" => edit.extensions.subsurface.radius[2],
        "ma-author-subsurface-scale" => edit.extensions.subsurface.scale,
        "ma-author-subsurface-anisotropy" => edit.extensions.subsurface.anisotropy,
        "ma-author-clearcoat-weight" => edit.extensions.clearcoat.weight,
        "ma-author-clearcoat-roughness" => edit.extensions.clearcoat.roughness,
        "ma-author-clearcoat-ior" => edit.extensions.clearcoat.ior,

        "ma-author-cutoff" => match edit.alpha {
            AlphaMode::Mask { cutoff } => cutoff,
            _ => 0.5,
        },
        _ => {
            let (usage, field) = field(key)?;
            let binding = edit
                .textures
                .iter()
                .find(|binding| binding.usage == usage)?;
            match field {
                "uv" => binding.uv_set as f64,
                "offset-x" => binding.transform.offset[0],
                "offset-y" => binding.transform.offset[1],
                "scale-x" => binding.transform.scale[0],
                "scale-y" => binding.transform.scale[1],
                "rotation" => binding.transform.rotation,
                _ => return None,
            }
        }
    })
}
pub(super) fn number_enabled(edit: &MaterialDefinitionEdit, key: &str) -> bool {
    if key == "ma-author-cutoff" {
        return matches!(edit.alpha, AlphaMode::Mask { .. });
    }
    field(key).is_none_or(|(usage, _)| edit.textures.iter().any(|binding| binding.usage == usage))
}
fn set_number(edit: &mut MaterialDefinitionEdit, key: &str, value: f64) -> Result<(), ()> {
    if !value.is_finite() {
        return Err(());
    }
    match key {
        "ma-author-metallic" => edit.base.metallic = value,
        "ma-author-roughness" => edit.base.roughness = value,
        "ma-author-emissive-r" => edit.base.emissive[0] = value,
        "ma-author-emissive-g" => edit.base.emissive[1] = value,
        "ma-author-emissive-b" => edit.base.emissive[2] = value,
        "ma-author-normal-scale" => edit.base.normal_scale = value,
        "ma-author-occlusion" => edit.base.occlusion_strength = value,
        "ma-author-ior" => edit.extensions.ior = value,
        "ma-author-specular-weight" => edit.extensions.specular_weight = value,
        "ma-author-specular-r" => edit.extensions.specular_color[0] = value,
        "ma-author-specular-g" => edit.extensions.specular_color[1] = value,
        "ma-author-specular-b" => edit.extensions.specular_color[2] = value,
        "ma-author-anisotropy-strength" => edit.extensions.anisotropy.strength = value,
        "ma-author-anisotropy-rotation" => edit.extensions.anisotropy.rotation = value,
        "ma-author-transmission-factor" => edit.extensions.transmission.factor = value,
        "ma-author-sheen-weight" => edit.extensions.sheen.weight = value,
        "ma-author-sheen-roughness" => edit.extensions.sheen.roughness = value,

        "ma-author-volume-distance" => edit.extensions.volume.attenuation_distance = value,
        "ma-author-subsurface-weight" => edit.extensions.subsurface.weight = value,
        "ma-author-subsurface-radius-r" => edit.extensions.subsurface.radius[0] = value,
        "ma-author-subsurface-radius-g" => edit.extensions.subsurface.radius[1] = value,
        "ma-author-subsurface-radius-b" => edit.extensions.subsurface.radius[2] = value,
        "ma-author-subsurface-scale" => edit.extensions.subsurface.scale = value,
        "ma-author-subsurface-anisotropy" => edit.extensions.subsurface.anisotropy = value,
        "ma-author-clearcoat-weight" => edit.extensions.clearcoat.weight = value,
        "ma-author-clearcoat-roughness" => edit.extensions.clearcoat.roughness = value,
        "ma-author-clearcoat-ior" => edit.extensions.clearcoat.ior = value,

        "ma-author-cutoff" => match &mut edit.alpha {
            AlphaMode::Mask { cutoff } => *cutoff = value,
            _ => return Err(()),
        },
        _ => {
            let (usage, field) = field(key).ok_or(())?;
            let binding = edit
                .textures
                .iter_mut()
                .find(|binding| binding.usage == usage)
                .ok_or(())?;
            match field {
                "uv" => {
                    if !(0.0..=3.0).contains(&value) || value.fract() != 0.0 {
                        return Err(());
                    }
                    binding.uv_set = value as u8;
                }
                "offset-x" => binding.transform.offset[0] = value,
                "offset-y" => binding.transform.offset[1] = value,
                "scale-x" => binding.transform.scale[0] = value,
                "scale-y" => binding.transform.scale[1] = value,
                "rotation" => binding.transform.rotation = value,
                _ => return Err(()),
            }
        }
    }
    Ok(())
}
fn wrap(value: WrapMode) -> &'static str {
    match value {
        WrapMode::Repeat => "repeat",
        WrapMode::ClampToEdge => "clamp",
        WrapMode::MirroredRepeat => "mirror",
    }
}
fn parse_wrap(value: &str) -> Result<WrapMode, ()> {
    match value {
        "repeat" => Ok(WrapMode::Repeat),
        "clamp" => Ok(WrapMode::ClampToEdge),
        "mirror" => Ok(WrapMode::MirroredRepeat),
        _ => Err(()),
    }
}
fn filter(value: FilterMode) -> &'static str {
    match value {
        FilterMode::Linear => "linear",
        FilterMode::Nearest => "nearest",
    }
}
fn parse_filter(value: &str) -> Result<FilterMode, ()> {
    match value {
        "linear" => Ok(FilterMode::Linear),
        "nearest" => Ok(FilterMode::Nearest),
        _ => Err(()),
    }
}
pub(super) fn options(
    edit: &MaterialDefinitionEdit,
    key: &str,
    textures: &[MaterialTextureOption],
) -> (Vec<eui::SelectOption>, String, bool) {
    let items = |values: &[(&str, &str)]| {
        values
            .iter()
            .map(|(key, label)| eui::SelectOption::new(*key, *label))
            .collect()
    };
    if key == "ma-author-transmission-profile" {
        return (
            items(&[("thin_sheet", "薄片"), ("solid", "实体玻璃")]),
            match edit.extensions.transmission.profile {
                PbrTransmissionProfile::ThinSheet => "thin_sheet",
                PbrTransmissionProfile::Solid => "solid",
            }
            .into(),
            true,
        );
    }
    if key == "ma-author-alpha" {
        return (
            items(&[("opaque", "不透明"), ("mask", "截断"), ("blend", "混合")]),
            match edit.alpha {
                AlphaMode::Opaque => "opaque",
                AlphaMode::Mask { .. } => "mask",
                AlphaMode::Blend => "blend",
            }
            .into(),
            true,
        );
    }
    let Some((usage, field)) = field(key) else {
        return (vec![], String::new(), false);
    };
    let binding = edit.textures.iter().find(|binding| binding.usage == usage);
    if field == "source" {
        let mut options = vec![eui::SelectOption::new("none", "无贴图")];
        options.extend(textures.iter().enumerate().map(|(i, texture)| {
            eui::SelectOption::new(
                format!("texture-{i}"),
                format!(
                    "{} · {}",
                    texture.label,
                    texture
                        .reference
                        .revision
                        .map(|pin| format!("固定 {pin}"))
                        .unwrap_or_else(|| "浮动".into())
                ),
            )
        }));
        let selected = binding
            .map(|binding| {
                textures
                    .iter()
                    .position(|texture| texture.reference == binding.texture)
                    .map(|i| format!("texture-{i}"))
                    .unwrap_or_else(|| {
                        options.push(eui::SelectOption::new(
                            "unavailable",
                            "当前引用不可用（保留）",
                        ));
                        "unavailable".into()
                    })
            })
            .unwrap_or_else(|| "none".into());
        return (options, selected, true);
    }
    let Some(binding) = binding else {
        return (vec![], String::new(), false);
    };
    match field {
        "wrap-u" | "wrap-v" => (
            items(&[
                ("repeat", "重复"),
                ("clamp", "夹紧边缘"),
                ("mirror", "镜像重复"),
            ]),
            wrap(if field == "wrap-u" {
                binding.sampler.wrap_u
            } else {
                binding.sampler.wrap_v
            })
            .into(),
            true,
        ),
        "min" | "mag" => (
            items(&[("linear", "线性"), ("nearest", "最近邻")]),
            filter(if field == "min" {
                binding.sampler.min
            } else {
                binding.sampler.mag
            })
            .into(),
            true,
        ),
        "mip" => (
            items(&[
                ("none", "无 Mip"),
                ("linear", "线性"),
                ("nearest", "最近邻"),
            ]),
            binding.sampler.mip.map(filter).unwrap_or("none").into(),
            true,
        ),
        _ => (vec![], String::new(), false),
    }
}
fn fresh(reference: AssetRef, usage: TextureUsage) -> MaterialTextureBindingEdit {
    let (color_space, channels) = match usage {
        TextureUsage::BaseColor => (ColorSpace::Srgb, TextureChannels::Rgba),
        TextureUsage::MetallicRoughness => (
            ColorSpace::Linear,
            TextureChannels::RoughnessGreenMetallicBlue,
        ),
        TextureUsage::Normal => (ColorSpace::Linear, TextureChannels::NormalRgbPositiveY),
        TextureUsage::Occlusion => (ColorSpace::Linear, TextureChannels::Red),
        TextureUsage::SpecularWeight => (ColorSpace::Linear, TextureChannels::Alpha),
        TextureUsage::SpecularColor | TextureUsage::Emissive => {
            (ColorSpace::Srgb, TextureChannels::Rgb)
        }
        TextureUsage::MatCap => unreachable!(),
    };
    MaterialTextureBindingEdit {
        existing_id: None,
        texture: reference,
        usage,
        color_space,
        channels,
        uv_set: 0,
        transform: TextureTransform {
            offset: [0.; 2],
            scale: [1.; 2],
            rotation: 0.,
        },
        sampler: Sampler {
            wrap_u: WrapMode::Repeat,
            wrap_v: WrapMode::Repeat,
            min: FilterMode::Linear,
            mag: FilterMode::Linear,
            mip: None,
        },
    }
}
pub(super) fn edit(
    edit: &mut MaterialDefinitionEdit,
    key: &str,
    action: &UiAction,
    textures: &[MaterialTextureOption],
) -> Result<(), ()> {
    if matches!(action.value, UiActionValue::Number(_)) {
        if !matches!(
            action.kind,
            UiActionKind::ValueChanged | UiActionKind::EditConfirmed
        ) {
            return Err(());
        }
        let UiActionValue::Number(value) = action.value else {
            return Err(());
        };
        return set_number(edit, key, value);
    }
    if key == "ma-author-double-sided" {
        if action.kind != UiActionKind::ValueChanged {
            return Err(());
        }
        let UiActionValue::Bool(value) = action.value else {
            return Err(());
        };
        edit.double_sided = value;
        return Ok(());
    }
    let UiActionValue::Selection {
        key: Some(eui::UiSelectionKey::Text(value)),
        ..
    } = &action.value
    else {
        return Err(());
    };
    if action.kind != UiActionKind::SelectionChanged {
        return Err(());
    }
    if key == "ma-author-transmission-profile" {
        edit.extensions.transmission.profile = match value.as_str() {
            "thin_sheet" => PbrTransmissionProfile::ThinSheet,
            "solid" => PbrTransmissionProfile::Solid,
            _ => return Err(()),
        };
        return Ok(());
    }
    if key == "ma-author-alpha" {
        edit.alpha = match value.as_str() {
            "opaque" => AlphaMode::Opaque,
            "blend" => AlphaMode::Blend,
            "mask" => AlphaMode::Mask {
                cutoff: match edit.alpha {
                    AlphaMode::Mask { cutoff } => cutoff,
                    _ => 0.5,
                },
            },
            _ => return Err(()),
        };
        return Ok(());
    }
    let (usage, field) = field(key).ok_or(())?;
    if field == "source" {
        if value == "none" {
            edit.textures.retain(|binding| binding.usage != usage);
            return Ok(());
        }
        let index = value
            .strip_prefix("texture-")
            .and_then(|value| value.parse::<usize>().ok())
            .ok_or(())?;
        let reference = textures.get(index).ok_or(())?.reference;
        if let Some(binding) = edit
            .textures
            .iter_mut()
            .find(|binding| binding.usage == usage)
        {
            binding.texture = reference;
        } else {
            edit.textures.push(fresh(reference, usage));
        }
        return Ok(());
    }
    let binding = edit
        .textures
        .iter_mut()
        .find(|binding| binding.usage == usage)
        .ok_or(())?;
    match field {
        "wrap-u" => binding.sampler.wrap_u = parse_wrap(value)?,
        "wrap-v" => binding.sampler.wrap_v = parse_wrap(value)?,
        "min" => binding.sampler.min = parse_filter(value)?,
        "mag" => binding.sampler.mag = parse_filter(value)?,
        "mip" => {
            binding.sampler.mip = if value == "none" {
                None
            } else {
                Some(parse_filter(value)?)
            }
        }
        _ => return Err(()),
    }
    Ok(())
}
#[cfg(test)]
mod clearcoat_form_tests {
    use super::*;
    use crate::material_inspector::INSPECTOR_STYLES;
    use std::collections::BTreeMap;
    fn accepted() -> MaterialDefinitionEdit {
        MaterialDefinitionEdit {
            base: cell_3d::asset::PbrBaseParameters {
                base_color: [1.; 4],
                metallic: 0.,
                roughness: 0.5,
                emissive: [0.; 3],
                normal_scale: 1.,
                occlusion_strength: 1.,
            },
            extensions: cell_3d::asset::PbrExtensions::NEUTRAL,
            alpha: AlphaMode::Opaque,
            double_sided: false,
            textures: vec![],
        }
    }
    #[test]
    fn sheen_controls_are_unique_complete_f64_draft_fields() {
        let ids = super::super::rows::field_names();
        let mut unique = std::collections::BTreeSet::new();
        for id in &ids {
            assert!(unique.insert(id));
        }
        let baseline = accepted();
        let mut draft = baseline.clone();
        for (key, value) in [
            ("ma-author-sheen-weight", 0.),
            ("ma-author-sheen-roughness", 0.123456789012345),
        ] {
            assert!(ids.iter().any(|id| id == key));
            assert!(number(&draft, key).is_some());
            set_number(&mut draft, key, value).unwrap();
            assert_eq!(number(&draft, key), Some(value));
        }
        assert!(ids.iter().any(|id| id == "ma-author-sheen-tint"));
        ColorField::SheenTint.set_rgba(&mut draft, [0.25, 0.5, 0.75, 1.]);
        assert_eq!(ColorField::SheenTint.rgba(&draft), [0.25, 0.5, 0.75, 1.]);
        validate(&draft).unwrap();
        assert_eq!(baseline.extensions.sheen, cell_3d::asset::PbrSheen::NEUTRAL);
        assert_eq!(draft.extensions.sheen.weight, 0.);
        assert!(!draft.extensions.sheen.is_neutral());
        assert!(!same_nonbase(&draft, &baseline));
        assert_eq!(draft.base, baseline.base);
        assert_eq!(
            draft.extensions.transmission,
            baseline.extensions.transmission
        );
        assert!(set_number(&mut draft, "ma-author-sheen-weight", f64::NAN).is_err());
    }
    #[test]
    fn clearcoat_controls_are_unique_complete_f64_draft_fields() {
        let ids = super::super::rows::field_names();
        let mut unique = std::collections::BTreeSet::new();
        for id in &ids {
            assert!(unique.insert(id));
        }
        let baseline = accepted();
        let mut draft = baseline.clone();
        for (key, value) in [
            ("ma-author-clearcoat-weight", 0.),
            ("ma-author-clearcoat-roughness", 0.123456789012345),
            ("ma-author-clearcoat-ior", 0.),
        ] {
            assert!(ids.iter().any(|id| id == key));
            assert!(number(&draft, key).is_some());
            set_number(&mut draft, key, value).unwrap();
            assert_eq!(number(&draft, key), Some(value));
        }
        assert!(ids.iter().any(|id| id == "ma-author-clearcoat-tint"));
        ColorField::ClearcoatTint.set_rgba(&mut draft, [0.25, 0.5, 0.75, 1.]);
        assert_eq!(
            ColorField::ClearcoatTint.rgba(&draft),
            [0.25, 0.5, 0.75, 1.]
        );
        validate(&draft).unwrap();
        assert_eq!(
            baseline.extensions.clearcoat,
            cell_3d::asset::PbrClearcoat::NEUTRAL
        );
        assert_eq!(draft.extensions.clearcoat.weight, 0.);
        assert!(!draft.extensions.clearcoat.is_neutral());
        assert!(!same_nonbase(&draft, &baseline));
        assert_eq!(draft.base, baseline.base);
        assert_eq!(
            draft.extensions.transmission,
            baseline.extensions.transmission
        );
        assert!(set_number(&mut draft, "ma-author-clearcoat-ior", f64::NAN).is_err());
    }
    #[test]
    fn clearcoat_draft_cancel_uses_existing_inspector_and_preserves_accepted_value() {
        let mut ui = DeclarativeUi::new_with_theme(
            &format!("<TabView>{DEFINITION_INSPECTOR_TEMPLATE}</TabView>"),
            INSPECTOR_STYLES,
            &eui::WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            eui::Theme::default(),
            eui::FontAtlas::default(),
        )
        .unwrap();
        let mut view = MaterialDefinitionInspector::new(ui.output()).unwrap();
        let baseline = accepted();
        let mut draft = baseline.clone();
        set_number(&mut draft, "ma-author-clearcoat-weight", 0.6).unwrap();
        ColorField::ClearcoatTint.set_rgba(&mut draft, [0.25, 0.5, 0.75, 1.]);
        view.accepted = Some(baseline.clone());
        view.segment = Some(EditSegment {
            field: "ma-author-clearcoat-weight".into(),
            prior: baseline.clone(),
            color_source: None,
        });
        view.draft = Some(draft);
        assert!(view.cancel_draft(&mut ui));
        assert!(view.draft.is_none() && view.segment.is_none() && view.submitted.is_none());
        assert_eq!(view.accepted.as_ref(), Some(&baseline));
        assert!(!view.cancel_draft(&mut ui));
    }
}
