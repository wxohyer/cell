//! Bounded widget projection and typed Draft edits, without Project writes.
use super::*;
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
const EXT: [(&str, &str); 30] = [
    ("ior", "折射率 IOR（0 或 ≥1）"),
    ("specular-weight", "高光权重"),
    ("specular-r", "高光颜色 R · Linear"),
    ("specular-g", "高光颜色 G · Linear"),
    ("specular-b", "高光颜色 B · Linear"),
    ("anisotropy-strength", "各向异性强度"),
    ("anisotropy-rotation", "方向旋转（弧度 −π 至 π）"),
    ("transmission-factor", "透射混合量"),
    ("volume-r", "体积透过色 R · Linear"),
    ("volume-g", "体积透过色 G · Linear"),
    ("volume-b", "体积透过色 B · Linear"),
    ("volume-distance", "体积衰减距离 · 世界单位"),
    ("clearcoat-weight", "清漆权重"),
    ("clearcoat-roughness", "清漆粗糙度"),
    ("clearcoat-ior", "清漆 IOR（0 或 ≥1）"),
    ("clearcoat-tint-r", "清漆染色 R · Linear"),
    ("clearcoat-tint-g", "清漆染色 G · Linear"),
    ("clearcoat-tint-b", "清漆染色 B · Linear"),
    ("sheen-weight", "布料光泽权重"),
    ("sheen-roughness", "纤维粗糙度"),
    ("sheen-tint-r", "纤维染色 R · Linear"),
    ("sheen-tint-g", "纤维染色 G · Linear"),
    ("sheen-tint-b", "纤维染色 B · Linear"),
    ("subsurface-weight", "次表面散射权重"),
    ("subsurface-radius-r", "平均自由程 R · 世界单位"),
    ("subsurface-radius-g", "平均自由程 G · 世界单位"),
    ("subsurface-radius-b", "平均自由程 B · 世界单位"),
    ("subsurface-scale", "散射距离倍率"),
    ("subsurface-anisotropy", "散射方向性 · -0.9 至 0.9"),
    ("cutoff", "Alpha 截断值"),
];
const UV: [(&str, &str); 6] = [
    ("uv", "UV 通道（0–3）"),
    ("offset-x", "偏移 U"),
    ("offset-y", "偏移 V"),
    ("scale-x", "缩放 U"),
    ("scale-y", "缩放 V"),
    ("rotation", "旋转（弧度）"),
];
const SELECTS: [(&str, &str); 6] = [
    ("source", "纹理来源 / 精确版本"),
    ("wrap-u", "U 寻址"),
    ("wrap-v", "V 寻址"),
    ("min", "缩小过滤"),
    ("mag", "放大过滤"),
    ("mip", "Mip 过滤"),
];
fn texture_name(role: &str, field: &str) -> String {
    format!("ma-texture-{role}-{field}")
}
pub(super) fn control_names() -> Vec<String> {
    let mut names = NUMBER_IDS.iter().map(|v| v.to_string()).collect::<Vec<_>>();
    names.extend(EXT.iter().map(|(key, _)| format!("ma-author-{key}")));
    names.extend(
        [
            "ma-author-alpha",
            "ma-author-transmission-profile",
            "ma-author-double-sided",
            "ma-author-apply",
            "ma-author-cancel",
        ]
        .map(str::to_string),
    );
    for (_, role, _) in ROLES {
        names.extend(
            UV.iter()
                .chain(SELECTS.iter())
                .map(|(key, _)| texture_name(role, key)),
        );
    }
    names
}
fn form() -> String {
    // Same base controls and f64 input behavior; one final Apply covers all fields.
    let mut out = FORM
        .split("<Label text=\"颜色为线性数值")
        .next()
        .expect("base form prefix")
        .to_string();
    for (key, label) in EXT {
        let limits = if key == "anisotropy-strength" {
            out += r#"<Label text="各向异性" class="ma-author-field"/><Label text="强度为 0 时关闭，并保留方向旋转。" class="ma-author-caption"/>"#;
            r#"min="0" max="1""#
        } else if key == "anisotropy-rotation" {
            r#"min="-3.141592653589793" max="3.141592653589793""#
        } else if key == "transmission-factor" {
            out += r#"<Label text="光学透射" class="ma-author-field"/><Label text="透射模型"/><HBox padding="0" spacing="0" slot-cross-align="stretch"><Select id="ma-author-transmission-profile" width="200" height="28"/></HBox><Label text="光栅提供实时折射预览。" class="ma-author-caption"/><Label text="光追按材质与几何计算透射。" class="ma-author-caption"/><Label text="参数可保存；0 表示关闭。" class="ma-author-caption"/><Label text="Alpha 控制表面覆盖率。" class="ma-author-caption"/>"#;
            r#"min="0" max="1""#
        } else if key == "volume-distance" {
            out += r#"<Label text="距离必须大于 0。" class="ma-author-caption"/><Label text="实体厚度由实际几何决定。" class="ma-author-caption"/><Label text="薄片不使用体积吸收。" class="ma-author-caption"/>"#;
            ""
        } else if key.starts_with("volume-") {
            if key == "volume-r" {
                out += r#"<Label text="体积吸收" class="ma-author-field"/><Label text="颜色表示衰减距离处的透过率。" class="ma-author-caption"/><Label text="白色表示无吸收。" class="ma-author-caption"/>"#;
            }
            r#"min="0" max="1""#
        } else if key.starts_with("sheen-") {
            if key == "sheen-weight" {
                out += r#"<Label text="布料光泽" class="ma-author-field"/><Label text="模拟表面微纤维的柔和光泽。" class="ma-author-caption"/><Label text="权重 0 关闭，并保留纤维参数。" class="ma-author-caption"/>"#;
            }
            r#"min="0" max="1""#
        } else if key == "subsurface-weight" {
            out += r#"<Label text="次表面散射" class="ma-author-field"/><Label text="基色表示单次散射反照率。" class="ma-author-caption"/><Label text="权重为 0 时关闭，并保留散射参数。" class="ma-author-caption"/><Label text="暂不叠加透射、清漆、金属与贴图。" class="ma-author-caption"/><Label text="自由程乘倍率；光追需要闭合双面网格。" class="ma-author-caption"/><Label text="光栅提供包裹漫反射近似。" class="ma-author-caption"/>"#;
            r#"min="0" max="1""#
        } else if key == "subsurface-anisotropy" {
            r#"min="-0.9" max="0.9""#
        } else if key == "clearcoat-weight" {
            out += r#"<Label text="清漆" class="ma-author-field"/><Label text="光栅预览包含清漆高光与环境反射。" class="ma-author-caption"/><Label text="权重为 0 时关闭，并保留其它清漆参数。" class="ma-author-caption"/>"#;
            r#"min="0" max="1""#
        } else if key.starts_with("clearcoat-") && key != "clearcoat-ior" {
            r#"min="0" max="1""#
        } else {
            ""
        };
        out += &format!(
            r##"<Label text="{label}"/><InputNumber id="ma-author-{key}" class="ma-author-number" slot-cross-align="stretch" format="#.###############" value="0" step="0.01" {limits}/>"##
        );
    }
    out += r#"<Label text="透明方式"/><Select id="ma-author-alpha" width="200" height="28"/><Checkbox id="ma-author-double-sided" text="双面材质"/>"#;
    for (_, role, label) in ROLES {
        out += &format!(r#"<Label text="{label}" class="ma-author-field"/>"#);
        for (field, label) in SELECTS {
            out += &format!(
                r#"<Label text="{label}" class="ma-author-caption"/><Select id="{}" width="200" height="28"/>"#,
                texture_name(role, field)
            );
        }
        for (field, label) in UV {
            out += &format!(
                r##"<Label text="{label}" class="ma-author-caption"/><InputNumber id="{}" class="ma-author-number" slot-cross-align="stretch" format="#.###############" value="0" step="0.01"/>"##,
                texture_name(role, field)
            );
        }
    }
    out += r#"<Label text="颜色采用线性值；预览来源与可用效果见视口说明。应用确认修改，取消丢弃草稿。" class="ma-author-caption"/><HBox padding="0" spacing="6"><Button id="ma-author-apply" text="应用材质" on-click="material-apply" slot-grow="1"/><Button id="ma-author-cancel" text="取消草稿" on-click="material-cancel" slot-grow="1"/></HBox></VBox>"#;
    out
}
thread_local! {pub(super) static PARSED:ParsedTemplate=ParsedTemplate::parse("asset-preview","material-definition-form",1,&form(),INSPECTOR_STYLES).expect("valid complete Material form");}

pub(super) fn instantiate(
    theme: &eui::Theme,
) -> Result<editor_ui_shared::TemplateInstance, DeclarativeError> {
    let mut template = PARSED.with(|p| p.instantiate(&eui::WidgetFactoryRegistry::new(), theme))?;
    template
        .with_unmounted_root_mut(|root| {
            fn configure(widget: &mut dyn eui::Widget) -> bool {
                if let Some(rows) = widget.as_any_mut().downcast_mut::<eui::VBox>() {
                    rows.set_viewport_culling(true);
                    return true;
                }
                let mut found = false;
                widget.visit_children_mut(&mut |child| {
                    if !found {
                        found = configure(child);
                    }
                });
                found
            }
            assert!(
                configure(root),
                "complete Material form must have a retained VBox root"
            );
        })
        .expect("new template has an unmounted root");
    Ok(template)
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
                // These transient validation identities never enter commands.
                // Avoid collision with any legitimate source-assigned LocalId.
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
fn field(key: &str) -> Option<(TextureUsage, &str)> {
    for (usage, role, _) in ROLES {
        if let Some(field) = key.strip_prefix(&format!("ma-texture-{role}-")) {
            return Some((usage, field));
        }
    }
    None
}
pub(super) fn is_number(key: &str) -> bool {
    NUMBER_IDS.contains(&key)
        || EXT
            .iter()
            .any(|(name, _)| key == format!("ma-author-{name}"))
        || field(key).is_some_and(|(_, field)| UV.iter().any(|(key, _)| *key == field))
}
pub(super) fn is_select(key: &str) -> bool {
    key == "ma-author-alpha"
        || key == "ma-author-transmission-profile"
        || field(key).is_some_and(|(_, field)| SELECTS.iter().any(|(key, _)| *key == field))
}
fn number(edit: &MaterialDefinitionEdit, key: &str) -> Option<f64> {
    if let Some(index) = NUMBER_IDS.iter().position(|candidate| *candidate == key) {
        return Some(base_values(&edit.base)[index]);
    }
    Some(match key {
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
        "ma-author-sheen-tint-r" => edit.extensions.sheen.tint[0],
        "ma-author-sheen-tint-g" => edit.extensions.sheen.tint[1],
        "ma-author-sheen-tint-b" => edit.extensions.sheen.tint[2],
        "ma-author-volume-r" => edit.extensions.volume.attenuation_color[0],
        "ma-author-volume-g" => edit.extensions.volume.attenuation_color[1],
        "ma-author-volume-b" => edit.extensions.volume.attenuation_color[2],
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
        "ma-author-clearcoat-tint-r" => edit.extensions.clearcoat.tint[0],
        "ma-author-clearcoat-tint-g" => edit.extensions.clearcoat.tint[1],
        "ma-author-clearcoat-tint-b" => edit.extensions.clearcoat.tint[2],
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
    number(edit, key).is_some()
        && (key != "ma-author-cutoff" || matches!(edit.alpha, AlphaMode::Mask { .. }))
}
fn set_number(edit: &mut MaterialDefinitionEdit, key: &str, value: f64) -> Result<(), ()> {
    if !value.is_finite() {
        return Err(());
    }
    if let Some(index) = NUMBER_IDS.iter().position(|candidate| *candidate == key) {
        let mut values = base_values(&edit.base);
        values[index] = value;
        edit.base = model(values);
        return Ok(());
    }
    match key {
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
        "ma-author-sheen-tint-r" => edit.extensions.sheen.tint[0] = value,
        "ma-author-sheen-tint-g" => edit.extensions.sheen.tint[1] = value,
        "ma-author-sheen-tint-b" => edit.extensions.sheen.tint[2] = value,
        "ma-author-volume-r" => edit.extensions.volume.attenuation_color[0] = value,
        "ma-author-volume-g" => edit.extensions.volume.attenuation_color[1] = value,
        "ma-author-volume-b" => edit.extensions.volume.attenuation_color[2] = value,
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
        "ma-author-clearcoat-tint-r" => edit.extensions.clearcoat.tint[0] = value,
        "ma-author-clearcoat-tint-g" => edit.extensions.clearcoat.tint[1] = value,
        "ma-author-clearcoat-tint-b" => edit.extensions.clearcoat.tint[2] = value,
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
fn options(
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
    if is_number(key) {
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
pub(super) fn sync_widgets(
    ui: &mut DeclarativeUi,
    container: WidgetId,
    ids: &BTreeMap<String, WidgetId>,
    edit: &MaterialDefinitionEdit,
    textures: &[MaterialTextureOption],
    enabled: bool,
    has_draft: bool,
    segment: Option<&str>,
) {
    // One scoped tree visit. Looking up every control from the whole Workbench
    // multiplies the cost of the full advanced form by all mounted editor trees.
    let keys: BTreeMap<_, _> = ids.iter().map(|(key, id)| (*id, key.as_str())).collect();
    fn visit(
        widget: &mut dyn eui::Widget,
        keys: &BTreeMap<WidgetId, &str>,
        edit: &MaterialDefinitionEdit,
        textures: &[MaterialTextureOption],
        enabled: bool,
        has_draft: bool,
        segment: Option<&str>,
    ) {
        if let Some(key) = keys.get(&widget.id()).copied() {
            if is_number(key) {
                let value = number(edit, key);
                let allowed = value.is_some()
                    && (key != "ma-author-cutoff" || matches!(edit.alpha, AlphaMode::Mask { .. }));
                let input = widget
                    .as_any_mut()
                    .downcast_mut::<eui::InputNumber>()
                    .unwrap();
                if key == "ma-author-anisotropy-rotation" {
                    input.set_bounds(Some(-std::f64::consts::PI), Some(std::f64::consts::PI));
                }
                input.set_enabled(enabled && allowed);
                if segment != Some(key) {
                    input.set_value(value.unwrap_or(0.));
                }
            } else if is_select(key) {
                let (options, value, allowed) = options(edit, key, textures);
                let select = widget.as_any_mut().downcast_mut::<eui::Select>().unwrap();
                if select.options() != options.as_slice() {
                    select.set_option_items(options);
                }
                select.set_value(Some(&value));
                select.set_enabled(enabled && allowed);
            } else if key == "ma-author-double-sided" {
                let checkbox = widget.as_any_mut().downcast_mut::<eui::Checkbox>().unwrap();
                checkbox.set_checked(edit.double_sided);
                checkbox.set_enabled(enabled);
            } else {
                widget
                    .as_any_mut()
                    .downcast_mut::<eui::Button>()
                    .unwrap()
                    .set_enabled(enabled && (key != "ma-author-cancel" || has_draft));
            }
        }
        widget.visit_all_children_mut(&mut |child| {
            visit(child, keys, edit, textures, enabled, has_draft, segment)
        });
    }
    ui.runtime_mut()
        .scene_mut()
        .with_widget_mut_preserving_structure(container, |root| {
            visit(root, &keys, edit, textures, enabled, has_draft, segment);
        });
}

#[cfg(test)]
mod clearcoat_form_tests {
    use super::*;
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
        let ids = control_names();
        let mut unique = std::collections::BTreeSet::new();
        for id in &ids {
            assert!(unique.insert(id));
        }
        let baseline = accepted();
        let mut draft = baseline.clone();
        for (key, value) in [
            ("ma-author-sheen-weight", 0.),
            ("ma-author-sheen-roughness", 0.123456789012345),
            ("ma-author-sheen-tint-r", 0.25),
            ("ma-author-sheen-tint-g", 0.5),
            ("ma-author-sheen-tint-b", 0.75),
        ] {
            assert!(ids.iter().any(|id| id == key));
            assert!(is_number(key));
            set_number(&mut draft, key, value).unwrap();
            assert_eq!(number(&draft, key), Some(value));
        }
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
        let ids = control_names();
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
            ("ma-author-clearcoat-tint-r", 0.25),
            ("ma-author-clearcoat-tint-g", 0.5),
            ("ma-author-clearcoat-tint-b", 0.75),
        ] {
            assert!(ids.iter().any(|id| id == key));
            assert!(is_number(key));
            set_number(&mut draft, key, value).unwrap();
            assert_eq!(number(&draft, key), Some(value));
        }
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
        assert!(form().contains("光栅预览包含清漆高光与环境反射"));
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
        set_number(&mut draft, "ma-author-clearcoat-tint-r", 0.25).unwrap();
        view.accepted = Some(baseline.clone());
        view.segment = Some(("ma-author-clearcoat-weight".into(), baseline.clone()));
        view.draft = Some(draft);
        assert!(view.cancel_draft(&mut ui));
        assert!(view.draft.is_none() && view.segment.is_none() && view.submitted.is_none());
        assert_eq!(view.accepted.as_ref(), Some(&baseline));
        assert!(!view.cancel_draft(&mut ui));
    }
}
