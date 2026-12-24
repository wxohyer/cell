//! Frame 7 种官方视觉特效实时实验室（参考 `figma_7.html` 原型）。
//!
//! 全部 preview 均直接调用 Cell 正式渲染管线（`Renderer::draw_rounded_surface`、
//! `begin_filter_layer` / `end_filter_layer`、`SurfaceEffects`、`Shadow`），
//! 并支持拖拽卡片穿透高对比文字与色块、7 种特效总览对照、官方互斥规则与实时 XML 生成。

use std::any::Any;

use eui::{
    BackdropEffect, BlurEffect, EventContext, InnerShadow, NoiseEffect, NoiseMode,
    PointerEventKind, Renderer, Shadow, StrokeStyle, SurfaceEffects, TextureEffect, TextureKind,
    Theme, UiActionKind, UiActionValue, UiEvent, UiEventKind, UiEventPhase, UiValue, Widget,
    WidgetId, WidgetInvalidation,
};
use math::{Color32, CornerRadii, Rect, Vec2};
use uuid::Uuid;

fn rect_contains(rect: Rect, p: Vec2) -> bool {
    p.x >= rect.min.x && p.x <= rect.max.x && p.y >= rect.min.y && p.y <= rect.max.y
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectId {
    DropShadow,
    InnerShadow,
    LayerBlur,
    BackgroundBlur,
    Glass,
    Noise,
    Texture,
}

pub const EFFECT_ORDER: [EffectId; 7] = [
    EffectId::DropShadow,
    EffectId::InnerShadow,
    EffectId::LayerBlur,
    EffectId::BackgroundBlur,
    EffectId::Glass,
    EffectId::Noise,
    EffectId::Texture,
];

impl EffectId {
    pub fn key(self) -> &'static str {
        match self {
            Self::DropShadow => "drop_shadow",
            Self::InnerShadow => "inner_shadow",
            Self::LayerBlur => "layer_blur",
            Self::BackgroundBlur => "background_blur",
            Self::Glass => "glass",
            Self::Noise => "noise",
            Self::Texture => "texture",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "drop_shadow" | "dropShadow" => Some(Self::DropShadow),
            "inner_shadow" | "innerShadow" => Some(Self::InnerShadow),
            "layer_blur" | "layerBlur" => Some(Self::LayerBlur),
            "background_blur" | "backgroundBlur" => Some(Self::BackgroundBlur),
            "glass" => Some(Self::Glass),
            "noise" => Some(Self::Noise),
            "texture" => Some(Self::Texture),
            _ => None,
        }
    }

    pub fn name_zh(self) -> &'static str {
        match self {
            Self::DropShadow => "外阴影",
            Self::InnerShadow => "内阴影",
            Self::LayerBlur => "图层模糊",
            Self::BackgroundBlur => "背景模糊",
            Self::Glass => "玻璃",
            Self::Noise => "噪点",
            Self::Texture => "纹理",
        }
    }

    pub fn name_en(self) -> &'static str {
        match self {
            Self::DropShadow => "Drop shadow",
            Self::InnerShadow => "Inner shadow",
            Self::LayerBlur => "Layer blur",
            Self::BackgroundBlur => "Background blur",
            Self::Glass => "Glass",
            Self::Noise => "Noise",
            Self::Texture => "Texture",
        }
    }

    pub fn index(self) -> usize {
        match self {
            Self::DropShadow => 0,
            Self::InnerShadow => 1,
            Self::LayerBlur => 2,
            Self::BackgroundBlur => 3,
            Self::Glass => 4,
            Self::Noise => 5,
            Self::Texture => 6,
        }
    }

    pub fn cost_label(self) -> &'static str {
        match self {
            Self::DropShadow | Self::InnerShadow | Self::Noise => "GPU 低",
            Self::LayerBlur | Self::Texture => "GPU 中",
            Self::BackgroundBlur => "GPU 高",
            Self::Glass => "GPU 极高",
        }
    }

    pub fn cost_color(self) -> Color32 {
        match self {
            Self::DropShadow | Self::InnerShadow | Self::Noise => Color32::from_rgb(0x34, 0xd3, 0x99),
            Self::LayerBlur | Self::Texture => Color32::from_rgb(0xfb, 0xbf, 0x24),
            Self::BackgroundBlur => Color32::from_rgb(0xfb, 0x92, 0x3c),
            Self::Glass => Color32::from_rgb(0xf8, 0x71, 0x71),
        }
    }

    pub fn tip(self) -> &'static str {
        match self {
            Self::DropShadow => "4 角解析 SDF 直接计算，show-behind=false 在片元内精准挖空透明区域。",
            Self::InnerShadow => "形状内部反方向 SDF 距离衰减，单 Quad 完成，零离屏 Pass。",
            Self::LayerBlur => "子树离屏渲染 + Dual Kawase 模糊金字塔，Progressive 单 Pass 混合。",
            Self::BackgroundBlur => "局部包围盒抓取背景并降采样模糊，与 Glass 互斥。",
            Self::Glass => "SDF 凸透镜法线折射 + RGB 三通道色散 + 磨砂金字塔 + 菲涅尔高光，与背景模糊互斥。",
            Self::Noise => "片元 PCG 2D 整数哈希生成 Mono/Duo/Multi 颗粒，零纹理切换。",
            Self::Texture => "程序化磨砂纸 / 细布纹 / 点阵叠加，无贴图缩放失真。",
        }
    }

    pub fn mutex_with(self) -> Option<Self> {
        match self {
            Self::BackgroundBlur => Some(Self::Glass),
            Self::Glass => Some(Self::BackgroundBlur),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabScene {
    Prism,
    Aurora,
    Optics,
    Solid,
}

/// 设计常用纯色画布色卡（覆盖浅灰/纯白/暖纸/深灰/曜石蓝/品牌蓝）。
pub const BG_SOLID_SWATCHES: [(&str, [u8; 3]); 8] = [
    ("纯白画布", [0xFF, 0xFF, 0xFF]),
    ("Figma 浅灰", [0xF5, 0xF5, 0xF5]),
    ("雾灰白", [0xE2, 0xE8, 0xF0]),
    ("暖米纸", [0xF5, 0xF0, 0xE6]),
    ("Figma 深灰", [0x1E, 0x1E, 0x1E]),
    ("曜石深蓝", [0x0F, 0x17, 0x2A]),
    ("午夜靛蓝", [0x1E, 0x1B, 0x4B]),
    ("设计品牌蓝", [0x0D, 0x99, 0xFF]),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabShape {
    Card,
    Circle,
    Pill,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LabView {
    Single,
    Overview,
}

#[derive(Clone, Copy, Debug)]
pub struct DropShadowCfg {
    pub enabled: bool,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub opacity: f32,
    pub color: [u8; 3],
    pub show_behind: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct InnerShadowCfg {
    pub enabled: bool,
    pub x: f32,
    pub y: f32,
    pub blur: f32,
    pub spread: f32,
    pub opacity: f32,
    pub color: [u8; 3],
}

#[derive(Clone, Copy, Debug)]
pub struct BlurCfg {
    pub enabled: bool,
    pub progressive: bool,
    pub radius: f32,
    pub start: f32,
    pub end: f32,
    pub angle: f32,
    pub saturation: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct GlassCfg {
    pub enabled: bool,
    pub refraction: f32,
    pub depth: f32,
    pub dispersion: f32,
    pub frost: f32,
    pub angle: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct NoiseCfg {
    pub enabled: bool,
    pub mode: NoiseMode,
    pub size: f32,
    pub opacity: f32,
}

#[derive(Clone, Copy, Debug)]
pub struct TextureCfg {
    pub enabled: bool,
    pub kind: TextureKind,
    pub opacity: f32,
    pub scale: f32,
    pub roughness: f32,
}

pub const FILL_SWATCHES: [(&str, [u8; 3]); 5] = [
    ("净白", [255, 255, 255]),
    ("冰蓝", [125, 211, 252]),
    ("曜黑", [15, 23, 42]),
    ("电紫", [139, 92, 246]),
    ("珊瑚", [251, 113, 133]),
];

#[derive(Clone, Debug)]
pub struct FrameEffectsState {
    pub view: LabView,
    pub scene: LabScene,
    pub shape: LabShape,
    pub selected: EffectId,
    pub fill_rgb: [u8; 3],
    pub fill_opacity: f32,
    pub stroke: bool,
    pub dx: f32,
    pub dy: f32,
    pub drop_shadow: DropShadowCfg,
    pub inner_shadow: InnerShadowCfg,
    pub layer_blur: BlurCfg,
    pub background_blur: BlurCfg,
    pub glass: GlassCfg,
    pub noise: NoiseCfg,
    pub texture: TextureCfg,
    pub bg_solid_rgb: [u8; 3],
}

impl Default for FrameEffectsState {
    fn default() -> Self {
        Self {
            view: LabView::Single,
            scene: LabScene::Prism,
            shape: LabShape::Card,
            selected: EffectId::Glass,
            fill_rgb: [255, 255, 255],
            fill_opacity: 0.16,
            stroke: true,
            dx: 0.0,
            dy: 0.0,
            bg_solid_rgb: [0xF5, 0xF5, 0xF5],
            drop_shadow: DropShadowCfg {
                enabled: true,
                x: 0.0,
                y: 12.0,
                blur: 28.0,
                spread: 0.0,
                opacity: 0.30,
                color: [0, 0, 0],
                show_behind: false,
            },
            inner_shadow: InnerShadowCfg {
                enabled: false,
                x: 0.0,
                y: 4.0,
                blur: 12.0,
                spread: 0.0,
                opacity: 0.30,
                color: [0, 0, 0],
            },
            layer_blur: BlurCfg {
                enabled: false,
                progressive: false,
                radius: 10.0,
                start: 0.0,
                end: 26.0,
                angle: 180.0,
                saturation: 1.0,
            },
            background_blur: BlurCfg {
                enabled: false,
                progressive: false,
                radius: 26.0,
                start: 0.0,
                end: 42.0,
                angle: 180.0,
                saturation: 1.45,
            },
            glass: GlassCfg {
                enabled: true,
                refraction: 0.74,
                depth: 0.48,
                dispersion: 0.62,
                frost: 0.14,
                angle: 315.0,
            },
            noise: NoiseCfg {
                enabled: false,
                mode: NoiseMode::Mono,
                size: 2.0,
                opacity: 0.34,
            },
            texture: TextureCfg {
                enabled: false,
                kind: TextureKind::Paper,
                opacity: 0.52,
                scale: 1.0,
                roughness: 0.58,
            },
        }
    }
}

impl FrameEffectsState {
    pub fn is_enabled(&self, id: EffectId) -> bool {
        match id {
            EffectId::DropShadow => self.drop_shadow.enabled,
            EffectId::InnerShadow => self.inner_shadow.enabled,
            EffectId::LayerBlur => self.layer_blur.enabled,
            EffectId::BackgroundBlur => self.background_blur.enabled,
            EffectId::Glass => self.glass.enabled,
            EffectId::Noise => self.noise.enabled,
            EffectId::Texture => self.texture.enabled,
        }
    }

    pub fn active_count(&self) -> usize {
        EFFECT_ORDER.iter().filter(|id| self.is_enabled(**id)).count()
    }

    /// 切换指定特效开关，自动执行官方 Figma 规范：`Glass` 与 `BackgroundBlur` 互斥。
    pub fn set_enabled(&mut self, id: EffectId, next: bool) -> Option<String> {
        let mut toast = None;
        if next && let Some(other) = id.mutex_with() && self.is_enabled(other) {
            match other {
                EffectId::Glass => self.glass.enabled = false,
                EffectId::BackgroundBlur => self.background_blur.enabled = false,
                _ => {}
            }
            toast = Some(format!(
                "已自动关闭「{}」：{} 与 {} 互斥",
                other.name_zh(),
                id.name_en(),
                other.name_en()
            ));
        }
        match id {
            EffectId::DropShadow => self.drop_shadow.enabled = next,
            EffectId::InnerShadow => self.inner_shadow.enabled = next,
            EffectId::LayerBlur => self.layer_blur.enabled = next,
            EffectId::BackgroundBlur => self.background_blur.enabled = next,
            EffectId::Glass => self.glass.enabled = next,
            EffectId::Noise => self.noise.enabled = next,
            EffectId::Texture => self.texture.enabled = next,
        }
        toast
    }

    pub fn reset_current(&mut self) -> Option<String> {
        let defaults = Self::default();
        let id = self.selected;
        match id {
            EffectId::DropShadow => self.drop_shadow = defaults.drop_shadow,
            EffectId::InnerShadow => self.inner_shadow = defaults.inner_shadow,
            EffectId::LayerBlur => self.layer_blur = defaults.layer_blur,
            EffectId::BackgroundBlur => self.background_blur = defaults.background_blur,
            EffectId::Glass => self.glass = defaults.glass,
            EffectId::Noise => self.noise = defaults.noise,
            EffectId::Texture => self.texture = defaults.texture,
        }
        self.set_enabled(id, true)
    }

    pub fn apply_preset(&mut self, name: &str) -> bool {
        let base = Self {
            view: LabView::Single,
            scene: self.scene,
            bg_solid_rgb: self.bg_solid_rgb,
            shape: self.shape,
            dx: self.dx,
            dy: self.dy,
            ..Self::default()
        };
        *self = base;
        match name {
            "liquid" => {
                self.glass = GlassCfg {
                    enabled: true,
                    refraction: 0.78,
                    depth: 0.52,
                    dispersion: 0.68,
                    frost: 0.12,
                    angle: 315.0,
                };
                self.drop_shadow.show_behind = false;
                self.noise = NoiseCfg {
                    enabled: true,
                    mode: NoiseMode::Mono,
                    size: 1.0,
                    opacity: 0.14,
                };
                self.fill_rgb = [255, 255, 255];
                self.fill_opacity = 0.16;
                self.selected = EffectId::Glass;
            }
            "frosted" => {
                self.glass.enabled = false;
                self.background_blur = BlurCfg {
                    enabled: true,
                    progressive: false,
                    radius: 32.0,
                    start: 0.0,
                    end: 40.0,
                    angle: 180.0,
                    saturation: 1.65,
                };
                self.inner_shadow = InnerShadowCfg {
                    enabled: true,
                    x: 0.0,
                    y: 1.5,
                    blur: 10.0,
                    spread: 0.0,
                    opacity: 0.68,
                    color: [255, 255, 255],
                };
                self.drop_shadow.show_behind = false;
                self.noise = NoiseCfg {
                    enabled: true,
                    mode: NoiseMode::Mono,
                    size: 1.0,
                    opacity: 0.18,
                };
                self.fill_rgb = [255, 255, 255];
                self.fill_opacity = 0.20;
                self.selected = EffectId::BackgroundBlur;
            }
            "progressive" => {
                self.glass.enabled = false;
                self.background_blur = BlurCfg {
                    enabled: true,
                    progressive: true,
                    radius: 26.0,
                    start: 0.0,
                    end: 52.0,
                    angle: 180.0,
                    saturation: 1.4,
                };
                self.drop_shadow.show_behind = false;
                self.fill_rgb = [255, 255, 255];
                self.fill_opacity = 0.18;
                self.selected = EffectId::BackgroundBlur;
            }
            "paper" => {
                self.glass.enabled = false;
                self.texture = TextureCfg {
                    enabled: true,
                    kind: TextureKind::Paper,
                    opacity: 0.62,
                    scale: 1.1,
                    roughness: 0.72,
                };
                self.inner_shadow = InnerShadowCfg {
                    enabled: true,
                    x: 0.0,
                    y: 2.0,
                    blur: 12.0,
                    spread: 0.0,
                    opacity: 0.52,
                    color: [255, 255, 255],
                };
                self.noise = NoiseCfg {
                    enabled: true,
                    mode: NoiseMode::Duo,
                    size: 2.0,
                    opacity: 0.26,
                };
                self.fill_rgb = [15, 23, 42];
                self.fill_opacity = 0.84;
                self.selected = EffectId::Texture;
            }
            "neon" => {
                self.glass.enabled = false;
                self.drop_shadow = DropShadowCfg {
                    enabled: true,
                    x: 0.0,
                    y: 16.0,
                    blur: 48.0,
                    spread: 4.0,
                    opacity: 0.68,
                    color: [236, 72, 153],
                    show_behind: false,
                };
                self.inner_shadow = InnerShadowCfg {
                    enabled: true,
                    x: 0.0,
                    y: 2.0,
                    blur: 16.0,
                    spread: 0.0,
                    opacity: 0.72,
                    color: [56, 189, 248],
                };
                self.noise = NoiseCfg {
                    enabled: true,
                    mode: NoiseMode::MultiColor,
                    size: 2.0,
                    opacity: 0.24,
                };
                self.fill_rgb = [15, 23, 42];
                self.fill_opacity = 0.78;
                self.selected = EffectId::DropShadow;
            }
            _ => return false,
        }
        true
    }

    pub fn build_shadow(&self) -> Option<Shadow> {
        let d = self.drop_shadow;
        if !d.enabled {
            return None;
        }
        Some(Shadow {
            offset: Vec2::new(d.x, d.y),
            spread: d.spread,
            blur: d.blur.max(0.0),
            color: Color32::from_rgba_unmultiplied(
                d.color[0],
                d.color[1],
                d.color[2],
                (d.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
            ),
        })
    }

    pub fn build_surface_effects(&self) -> SurfaceEffects {
        let mut effects =
            SurfaceEffects::default().with_drop_shadow_show_behind(self.drop_shadow.show_behind);
        if self.inner_shadow.enabled {
            let s = self.inner_shadow;
            effects.inner_shadow = Some(InnerShadow {
                offset: Vec2::new(s.x, s.y),
                spread: s.spread,
                blur: s.blur.max(0.0),
                color: Color32::from_rgba_unmultiplied(
                    s.color[0],
                    s.color[1],
                    s.color[2],
                    (s.opacity.clamp(0.0, 1.0) * 255.0).round() as u8,
                ),
            });
        }
        if self.layer_blur.enabled {
            let b = self.layer_blur;
            effects.layer_blur = Some(if b.progressive {
                BlurEffect::Progressive {
                    start: b.start,
                    end: b.end,
                    angle_deg: b.angle,
                }
            } else {
                BlurEffect::Uniform { radius: b.radius }
            });
        }
        if self.glass.enabled {
            let g = self.glass;
            effects.backdrop = Some(BackdropEffect::Glass {
                refraction: g.refraction,
                depth: g.depth,
                dispersion: g.dispersion,
                frost: g.frost,
                angle_deg: g.angle,
            });
        } else if self.background_blur.enabled {
            let b = self.background_blur;
            effects.backdrop = Some(BackdropEffect::BackgroundBlur {
                blur: if b.progressive {
                    BlurEffect::Progressive {
                        start: b.start,
                        end: b.end,
                        angle_deg: b.angle,
                    }
                } else {
                    BlurEffect::Uniform { radius: b.radius }
                },
                saturation: b.saturation,
            });
        }
        if self.noise.enabled {
            let n = self.noise;
            effects.noise = Some(NoiseEffect {
                mode: n.mode,
                size: n.size,
                opacity: n.opacity,
            });
        }
        if self.texture.enabled {
            let t = self.texture;
            effects.texture = Some(TextureEffect {
                kind: t.kind,
                opacity: t.opacity,
                scale: t.scale,
                roughness: t.roughness,
            });
        }
        effects
    }

    /// 生成可直接粘贴进 `.eui.xml` 的声明式 `<Frame ...>` 代码片段。
    pub fn to_xml_snippet(&self) -> String {
        let mut attrs = Vec::new();
        let [r, g, b] = self.fill_rgb;
        let a = (self.fill_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        let corner = match self.shape {
            LabShape::Card => 26,
            LabShape::Circle => 98,
            LabShape::Pill => 55,
        };
        attrs.push(format!(r##"background="#{r:02X}{g:02X}{b:02X}{a:02X}""##));
        attrs.push(format!(r##"corner-radius="{corner}""##));
        if self.stroke {
            attrs.push(r#"border-width="1""#.to_owned());
            attrs.push(r##"border-color="#FFFFFF56""##.to_owned());
        }
        if self.drop_shadow.enabled {
            let d = self.drop_shadow;
            let da = (d.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            attrs.push(format!(r#"shadow-offset="{:.0},{:.0}""#, d.x, d.y));
            attrs.push(format!(r#"shadow-blur="{:.0}""#, d.blur));
            attrs.push(format!(r#"shadow-spread="{:.0}""#, d.spread));
            attrs.push(format!(
                r##"shadow-color="#{:02X}{:02X}{:02X}{da:02X}""##,
                d.color[0], d.color[1], d.color[2]
            ));
            attrs.push(format!(r#"shadow-show-behind="{}""#, d.show_behind));
        }
        if self.inner_shadow.enabled {
            let s = self.inner_shadow;
            let sa = (s.opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
            attrs.push(format!(r#"inner-shadow-offset="{:.0},{:.0}""#, s.x, s.y));
            attrs.push(format!(r#"inner-shadow-blur="{:.0}""#, s.blur));
            attrs.push(format!(r#"inner-shadow-spread="{:.0}""#, s.spread));
            attrs.push(format!(
                r##"inner-shadow-color="#{:02X}{:02X}{:02X}{sa:02X}""##,
                s.color[0], s.color[1], s.color[2]
            ));
        }
        if self.layer_blur.enabled {
            let lb = self.layer_blur;
            if lb.progressive {
                attrs.push(r#"layer-blur-mode="progressive""#.to_owned());
                attrs.push(format!(r#"layer-blur-start="{:.0}""#, lb.start));
                attrs.push(format!(r#"layer-blur-end="{:.0}""#, lb.end));
                attrs.push(format!(r#"layer-blur-angle="{:.0}""#, lb.angle));
            } else {
                attrs.push(r#"layer-blur-mode="uniform""#.to_owned());
                attrs.push(format!(r#"layer-blur-radius="{:.0}""#, lb.radius));
            }
        }
        if self.glass.enabled {
            let gs = self.glass;
            attrs.push(r#"glass-enabled="true""#.to_owned());
            attrs.push(format!(r#"glass-refraction="{:.2}""#, gs.refraction));
            attrs.push(format!(r#"glass-depth="{:.2}""#, gs.depth));
            attrs.push(format!(r#"glass-dispersion="{:.2}""#, gs.dispersion));
            attrs.push(format!(r#"glass-frost="{:.2}""#, gs.frost));
            attrs.push(format!(r#"glass-angle="{:.0}""#, gs.angle));
        } else if self.background_blur.enabled {
            let bb = self.background_blur;
            if bb.progressive {
                attrs.push(r#"backdrop-blur-mode="progressive""#.to_owned());
                attrs.push(format!(r#"backdrop-blur-start="{:.0}""#, bb.start));
                attrs.push(format!(r#"backdrop-blur-end="{:.0}""#, bb.end));
                attrs.push(format!(r#"backdrop-blur-angle="{:.0}""#, bb.angle));
            } else {
                attrs.push(r#"backdrop-blur-mode="uniform""#.to_owned());
                attrs.push(format!(r#"backdrop-blur-radius="{:.0}""#, bb.radius));
            }
            attrs.push(format!(r#"backdrop-blur-saturation="{:.2}""#, bb.saturation));
        }
        if self.noise.enabled {
            let mode = match self.noise.mode {
                NoiseMode::Mono => "mono",
                NoiseMode::Duo => "duo",
                NoiseMode::MultiColor => "multicolor",
            };
            attrs.push(format!(r#"noise-mode="{mode}""#));
            attrs.push(format!(r#"noise-size="{:.0}""#, self.noise.size));
            attrs.push(format!(r#"noise-opacity="{:.2}""#, self.noise.opacity));
        }
        if self.texture.enabled {
            let kind = match self.texture.kind {
                TextureKind::Paper => "paper",
                TextureKind::Linen => "linen",
                TextureKind::Dots => "dots",
            };
            attrs.push(format!(r#"texture-type="{kind}""#));
            attrs.push(format!(r#"texture-scale="{:.1}""#, self.texture.scale));
            attrs.push(format!(r#"texture-roughness="{:.2}""#, self.texture.roughness));
            attrs.push(format!(r#"texture-opacity="{:.2}""#, self.texture.opacity));
        }
        format!("<Frame\n  {}\n>\n  <!-- 子控件 -->\n</Frame>", attrs.join("\n  "))
    }

    /// 获取当前选中特效在右侧检查器里的 3 个动态滑块元数据 `(label, normalized_0_100, readout)`。
    pub fn inspector_sliders(&self) -> [(&'static str, f64, String); 3] {
        match self.selected {
            EffectId::DropShadow => {
                let d = self.drop_shadow;
                [
                    ("模糊 Blur (0..80)", (d.blur / 80.0 * 100.0) as f64, format!("{:.0} px", d.blur)),
                    ("Y 偏移 (-40..40)", ((d.y + 40.0) / 80.0 * 100.0) as f64, format!("{:.0} px", d.y)),
                    ("不透明度 (0..100%)", (d.opacity * 100.0) as f64, format!("{:.0}%", d.opacity * 100.0)),
                ]
            }
            EffectId::InnerShadow => {
                let s = self.inner_shadow;
                [
                    ("模糊 Blur (0..60)", (s.blur / 60.0 * 100.0) as f64, format!("{:.0} px", s.blur)),
                    ("Y 偏移 (-30..30)", ((s.y + 30.0) / 60.0 * 100.0) as f64, format!("{:.0} px", s.y)),
                    ("不透明度 (0..100%)", (s.opacity * 100.0) as f64, format!("{:.0}%", s.opacity * 100.0)),
                ]
            }
            EffectId::LayerBlur => {
                let b = self.layer_blur;
                if b.progressive {
                    [
                        ("起始模糊 (0..100)", b.start as f64, format!("{:.0} px", b.start)),
                        ("结束模糊 (0..100)", b.end as f64, format!("{:.0} px", b.end)),
                        ("渐进角度 (0..360°)", (b.angle / 360.0 * 100.0) as f64, format!("{:.0}°", b.angle)),
                    ]
                } else {
                    [
                        ("模糊半径 (0..100)", b.radius as f64, format!("{:.0} px", b.radius)),
                        ("起始备选 (0..100)", b.start as f64, format!("{:.0} px", b.start)),
                        ("结束备选 (0..100)", b.end as f64, format!("{:.0} px", b.end)),
                    ]
                }
            }
            EffectId::BackgroundBlur => {
                let b = self.background_blur;
                if b.progressive {
                    [
                        ("起始模糊 (0..100)", b.start as f64, format!("{:.0} px", b.start)),
                        ("结束模糊 (0..100)", b.end as f64, format!("{:.0} px", b.end)),
                        ("饱和度 (0..250%)", (b.saturation / 2.5 * 100.0) as f64, format!("{:.0}%", b.saturation * 100.0)),
                    ]
                } else {
                    [
                        ("模糊半径 (0..100)", b.radius as f64, format!("{:.0} px", b.radius)),
                        ("渐进角度 (0..360°)", (b.angle / 360.0 * 100.0) as f64, format!("{:.0}°", b.angle)),
                        ("饱和度 (0..250%)", (b.saturation / 2.5 * 100.0) as f64, format!("{:.0}%", b.saturation * 100.0)),
                    ]
                }
            }
            EffectId::Glass => {
                let g = self.glass;
                [
                    ("折射 Refraction", (g.refraction * 100.0) as f64, format!("{:.0}%", g.refraction * 100.0)),
                    ("色散 Dispersion", (g.dispersion * 100.0) as f64, format!("{:.0}%", g.dispersion * 100.0)),
                    ("磨砂 Frost", (g.frost * 100.0) as f64, format!("{:.0}%", g.frost * 100.0)),
                ]
            }
            EffectId::Noise => {
                let n = self.noise;
                [
                    ("噪点尺寸 (1..8px)", ((n.size - 1.0) / 7.0 * 100.0) as f64, format!("{:.0} px", n.size)),
                    ("不透明度 (0..100%)", (n.opacity * 100.0) as f64, format!("{:.0}%", n.opacity * 100.0)),
                    ("预留", 0.0, "—".into()),
                ]
            }
            EffectId::Texture => {
                let t = self.texture;
                [
                    ("强度 (0..100%)", (t.opacity * 100.0) as f64, format!("{:.0}%", t.opacity * 100.0)),
                    ("缩放 (0.4..3.0x)", ((t.scale - 0.4) / 2.6 * 100.0) as f64, format!("{:.1}x", t.scale)),
                    ("粗糙度 (0..100%)", (t.roughness * 100.0) as f64, format!("{:.0}%", t.roughness * 100.0)),
                ]
            }
        }
    }

    pub fn apply_inspector_sliders(&mut self, p1: f64, p2: f64, p3: f64) {
        let s1 = (p1.clamp(0.0, 100.0) / 100.0) as f32;
        let s2 = (p2.clamp(0.0, 100.0) / 100.0) as f32;
        let s3 = (p3.clamp(0.0, 100.0) / 100.0) as f32;
        match self.selected {
            EffectId::DropShadow => {
                self.drop_shadow.blur = (s1 * 80.0).round();
                self.drop_shadow.y = (s2 * 80.0 - 40.0).round();
                self.drop_shadow.opacity = s3;
            }
            EffectId::InnerShadow => {
                self.inner_shadow.blur = (s1 * 60.0).round();
                self.inner_shadow.y = (s2 * 60.0 - 30.0).round();
                self.inner_shadow.opacity = s3;
            }
            EffectId::LayerBlur => {
                if self.layer_blur.progressive {
                    self.layer_blur.start = (s1 * 100.0).round();
                    self.layer_blur.end = (s2 * 100.0).round();
                    self.layer_blur.angle = (s3 * 360.0).round();
                } else {
                    self.layer_blur.radius = (s1 * 100.0).round();
                    self.layer_blur.start = (s2 * 100.0).round();
                    self.layer_blur.end = (s3 * 100.0).round();
                }
            }
            EffectId::BackgroundBlur => {
                if self.background_blur.progressive {
                    self.background_blur.start = (s1 * 100.0).round();
                    self.background_blur.end = (s2 * 100.0).round();
                    self.background_blur.saturation = s3 * 2.5;
                } else {
                    self.background_blur.radius = (s1 * 100.0).round();
                    self.background_blur.angle = (s2 * 360.0).round();
                    self.background_blur.saturation = s3 * 2.5;
                }
            }
            EffectId::Glass => {
                self.glass.refraction = s1;
                self.glass.dispersion = s2;
                self.glass.frost = s3;
            }
            EffectId::Noise => {
                self.noise.size = (1.0 + s1 * 7.0).round();
                self.noise.opacity = s2;
            }
            EffectId::Texture => {
                self.texture.opacity = s1;
                self.texture.scale = 0.4 + s2 * 2.6;
                self.texture.roughness = s3;
            }
        }
    }

    /// 同步 ViewModel 给左侧开关、右侧 7 套独立参数面板、状态文字与实时 XML 代码框。
    pub fn sync_view_model(&self, vm: &mut std::collections::BTreeMap<String, UiValue>) {
        let sel = self.selected;
        vm.insert(
            "demo.fx.active_count".into(),
            UiValue::Text(format!("{} 开启", self.active_count())),
        );
        vm.insert("demo.fx.insp_title".into(), UiValue::Text(sel.name_zh().into()));
        vm.insert(
            "demo.fx.insp_sub".into(),
            UiValue::Text(match sel.mutex_with() {
                Some(other) => format!("{} · 与{}互斥", sel.name_en(), other.name_zh()),
                None => format!("{} · {}", sel.name_en(), sel.cost_label()),
            }),
        );
        vm.insert("demo.fx.insp_tip".into(), UiValue::Text(sel.tip().to_owned()));
        vm.insert("demo.fx.insp_enabled".into(), UiValue::Bool(self.is_enabled(sel)));

        // 7 个左侧栈行开关
        vm.insert("demo.fx.en_drop_shadow".into(), UiValue::Bool(self.drop_shadow.enabled));
        vm.insert("demo.fx.en_inner_shadow".into(), UiValue::Bool(self.inner_shadow.enabled));
        vm.insert("demo.fx.en_layer_blur".into(), UiValue::Bool(self.layer_blur.enabled));
        vm.insert(
            "demo.fx.en_background_blur".into(),
            UiValue::Bool(self.background_blur.enabled),
        );
        vm.insert("demo.fx.en_glass".into(), UiValue::Bool(self.glass.enabled));
        vm.insert("demo.fx.en_noise".into(), UiValue::Bool(self.noise.enabled));
        vm.insert("demo.fx.en_texture".into(), UiValue::Bool(self.texture.enabled));

        // 0: DropShadow
        let d = self.drop_shadow;
        vm.insert("demo.fx.ds_x".into(), UiValue::Number(d.x as f64));
        vm.insert("demo.fx.ds_x_val".into(), UiValue::Text(format!("{:.0}px", d.x)));
        vm.insert("demo.fx.ds_y".into(), UiValue::Number(d.y as f64));
        vm.insert("demo.fx.ds_y_val".into(), UiValue::Text(format!("{:.0}px", d.y)));
        vm.insert("demo.fx.ds_blur".into(), UiValue::Number(d.blur as f64));
        vm.insert("demo.fx.ds_blur_val".into(), UiValue::Text(format!("{:.0}px", d.blur)));
        vm.insert("demo.fx.ds_spread".into(), UiValue::Number(d.spread as f64));
        vm.insert("demo.fx.ds_spread_val".into(), UiValue::Text(format!("{:.0}px", d.spread)));
        vm.insert("demo.fx.ds_alpha".into(), UiValue::Number((d.opacity * 100.0).round() as f64));
        vm.insert(
            "demo.fx.ds_alpha_val".into(),
            UiValue::Text(format!("{:.0}%", d.opacity * 100.0)),
        );
        vm.insert("demo.fx.show_behind".into(), UiValue::Bool(d.show_behind));

        // 1: InnerShadow
        let s = self.inner_shadow;
        vm.insert("demo.fx.is_x".into(), UiValue::Number(s.x as f64));
        vm.insert("demo.fx.is_x_val".into(), UiValue::Text(format!("{:.0}px", s.x)));
        vm.insert("demo.fx.is_y".into(), UiValue::Number(s.y as f64));
        vm.insert("demo.fx.is_y_val".into(), UiValue::Text(format!("{:.0}px", s.y)));
        vm.insert("demo.fx.is_blur".into(), UiValue::Number(s.blur as f64));
        vm.insert("demo.fx.is_blur_val".into(), UiValue::Text(format!("{:.0}px", s.blur)));
        vm.insert("demo.fx.is_spread".into(), UiValue::Number(s.spread as f64));
        vm.insert("demo.fx.is_spread_val".into(), UiValue::Text(format!("{:.0}px", s.spread)));
        vm.insert("demo.fx.is_alpha".into(), UiValue::Number((s.opacity * 100.0).round() as f64));
        vm.insert(
            "demo.fx.is_alpha_val".into(),
            UiValue::Text(format!("{:.0}%", s.opacity * 100.0)),
        );

        // 2: LayerBlur
        let lb = self.layer_blur;
        vm.insert("demo.fx.lb_r".into(), UiValue::Number(lb.radius as f64));
        vm.insert("demo.fx.lb_r_val".into(), UiValue::Text(format!("{:.0}px", lb.radius)));
        vm.insert("demo.fx.lb_start".into(), UiValue::Number(lb.start as f64));
        vm.insert("demo.fx.lb_start_val".into(), UiValue::Text(format!("{:.0}px", lb.start)));
        vm.insert("demo.fx.lb_end".into(), UiValue::Number(lb.end as f64));
        vm.insert("demo.fx.lb_end_val".into(), UiValue::Text(format!("{:.0}px", lb.end)));
        vm.insert("demo.fx.lb_angle".into(), UiValue::Number(lb.angle as f64));
        vm.insert("demo.fx.lb_angle_val".into(), UiValue::Text(format!("{:.0}°", lb.angle)));

        // 3: BackgroundBlur
        let bb = self.background_blur;
        vm.insert("demo.fx.bb_r".into(), UiValue::Number(bb.radius as f64));
        vm.insert("demo.fx.bb_r_val".into(), UiValue::Text(format!("{:.0}px", bb.radius)));
        vm.insert("demo.fx.bb_start".into(), UiValue::Number(bb.start as f64));
        vm.insert("demo.fx.bb_start_val".into(), UiValue::Text(format!("{:.0}px", bb.start)));
        vm.insert("demo.fx.bb_end".into(), UiValue::Number(bb.end as f64));
        vm.insert("demo.fx.bb_end_val".into(), UiValue::Text(format!("{:.0}px", bb.end)));
        vm.insert("demo.fx.bb_angle".into(), UiValue::Number(bb.angle as f64));
        vm.insert("demo.fx.bb_angle_val".into(), UiValue::Text(format!("{:.0}°", bb.angle)));
        vm.insert("demo.fx.bb_sat".into(), UiValue::Number((bb.saturation * 100.0).round() as f64));
        vm.insert(
            "demo.fx.bb_sat_val".into(),
            UiValue::Text(format!("{:.0}%", bb.saturation * 100.0)),
        );

        // 4: Glass
        let gl = self.glass;
        vm.insert("demo.fx.gl_ref".into(), UiValue::Number((gl.refraction * 100.0).round() as f64));
        vm.insert("demo.fx.gl_ref_val".into(), UiValue::Text(format!("{:.0}%", gl.refraction * 100.0)));
        vm.insert("demo.fx.gl_dep".into(), UiValue::Number((gl.depth * 100.0).round() as f64));
        vm.insert("demo.fx.gl_dep_val".into(), UiValue::Text(format!("{:.0}%", gl.depth * 100.0)));
        vm.insert("demo.fx.gl_disp".into(), UiValue::Number((gl.dispersion * 100.0).round() as f64));
        vm.insert("demo.fx.gl_disp_val".into(), UiValue::Text(format!("{:.0}%", gl.dispersion * 100.0)));
        vm.insert("demo.fx.gl_frost".into(), UiValue::Number((gl.frost * 100.0).round() as f64));
        vm.insert("demo.fx.gl_frost_val".into(), UiValue::Text(format!("{:.0}%", gl.frost * 100.0)));
        vm.insert("demo.fx.gl_angle".into(), UiValue::Number(gl.angle as f64));
        vm.insert("demo.fx.gl_angle_val".into(), UiValue::Text(format!("{:.0}°", gl.angle)));

        // 5: Noise
        let ns = self.noise;
        vm.insert("demo.fx.ns_size".into(), UiValue::Number(ns.size as f64));
        vm.insert("demo.fx.ns_size_val".into(), UiValue::Text(format!("{:.0}px", ns.size)));
        vm.insert("demo.fx.ns_op".into(), UiValue::Number((ns.opacity * 100.0).round() as f64));
        vm.insert("demo.fx.ns_op_val".into(), UiValue::Text(format!("{:.0}%", ns.opacity * 100.0)));

        // 6: Texture
        let tx = self.texture;
        vm.insert("demo.fx.tx_scale".into(), UiValue::Number((tx.scale * 100.0).round() as f64));
        vm.insert("demo.fx.tx_scale_val".into(), UiValue::Text(format!("{:.0}%", tx.scale * 100.0)));
        vm.insert("demo.fx.tx_rough".into(), UiValue::Number((tx.roughness * 100.0).round() as f64));
        vm.insert(
            "demo.fx.tx_rough_val".into(),
            UiValue::Text(format!("{:.0}%", tx.roughness * 100.0)),
        );
        vm.insert("demo.fx.tx_op".into(), UiValue::Number((tx.opacity * 100.0).round() as f64));
        vm.insert("demo.fx.tx_op_val".into(), UiValue::Text(format!("{:.0}%", tx.opacity * 100.0)));

        // 外观与实时 XML
        vm.insert(
            "demo.fx.fill_opacity".into(),
            UiValue::Number((self.fill_opacity * 100.0).round() as f64),
        );
        vm.insert(
            "demo.fx.fill_opacity_val".into(),
            UiValue::Text(format!("{:.0}%", self.fill_opacity * 100.0)),
        );
        vm.insert("demo.fx.stroke".into(), UiValue::Bool(self.stroke));
        vm.insert("demo.fx.xml_snippet".into(), UiValue::Text(self.to_xml_snippet()));
    }

    /// 从 ViewModel 回读所有开关与滑块变动，返回 `(dirty, optional_mutex_warning)`。
    pub fn pull_from_view_model(
        &mut self,
        vm: &std::collections::BTreeMap<String, UiValue>,
    ) -> (bool, Option<String>) {
        let mut dirty = false;
        let mut warning = None;
        let get_bool = |k: &str| match vm.get(k) {
            Some(UiValue::Bool(v)) => Some(*v),
            _ => None,
        };
        let get_num = |k: &str| match vm.get(k) {
            Some(UiValue::Number(v)) => Some(*v as f32),
            _ => None,
        };

        // 检查左侧 7 个行内开关（先于右侧主开关，避免互相覆盖）
        let row_keys = [
            (EffectId::DropShadow, "demo.fx.en_drop_shadow"),
            (EffectId::InnerShadow, "demo.fx.en_inner_shadow"),
            (EffectId::LayerBlur, "demo.fx.en_layer_blur"),
            (EffectId::BackgroundBlur, "demo.fx.en_background_blur"),
            (EffectId::Glass, "demo.fx.en_glass"),
            (EffectId::Noise, "demo.fx.en_noise"),
            (EffectId::Texture, "demo.fx.en_texture"),
        ];
        let mut row_toggled_selected = false;
        for (id, key) in row_keys {
            if let Some(v) = get_bool(key)
                && v != self.is_enabled(id)
            {
                if id == self.selected {
                    row_toggled_selected = true;
                }
                if let Some(msg) = self.set_enabled(id, v) {
                    warning = Some(msg);
                }
                dirty = true;
            }
        }
        // 右侧主开关
        if !row_toggled_selected
            && let Some(v) = get_bool("demo.fx.insp_enabled")
            && v != self.is_enabled(self.selected)
        {
            if let Some(msg) = self.set_enabled(self.selected, v) {
                warning = Some(msg);
            }
            dirty = true;
        }

        // 各特效参数回读
        let sync_f = |target: &mut f32, val: Option<f32>, eps: f32| -> bool {
            if let Some(v) = val
                && (*target - v).abs() > eps
            {
                *target = v;
                return true;
            }
            false
        };
        dirty |= sync_f(&mut self.drop_shadow.x, get_num("demo.fx.ds_x"), 0.05);
        dirty |= sync_f(&mut self.drop_shadow.y, get_num("demo.fx.ds_y"), 0.05);
        dirty |= sync_f(&mut self.drop_shadow.blur, get_num("demo.fx.ds_blur"), 0.05);
        dirty |= sync_f(&mut self.drop_shadow.spread, get_num("demo.fx.ds_spread"), 0.05);
        dirty |= sync_f(
            &mut self.drop_shadow.opacity,
            get_num("demo.fx.ds_alpha").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );
        if let Some(sb) = get_bool("demo.fx.show_behind")
            && sb != self.drop_shadow.show_behind
        {
            self.drop_shadow.show_behind = sb;
            dirty = true;
        }

        dirty |= sync_f(&mut self.inner_shadow.x, get_num("demo.fx.is_x"), 0.05);
        dirty |= sync_f(&mut self.inner_shadow.y, get_num("demo.fx.is_y"), 0.05);
        dirty |= sync_f(&mut self.inner_shadow.blur, get_num("demo.fx.is_blur"), 0.05);
        dirty |= sync_f(&mut self.inner_shadow.spread, get_num("demo.fx.is_spread"), 0.05);
        dirty |= sync_f(
            &mut self.inner_shadow.opacity,
            get_num("demo.fx.is_alpha").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );

        dirty |= sync_f(&mut self.layer_blur.radius, get_num("demo.fx.lb_r"), 0.05);
        dirty |= sync_f(&mut self.layer_blur.start, get_num("demo.fx.lb_start"), 0.05);
        dirty |= sync_f(&mut self.layer_blur.end, get_num("demo.fx.lb_end"), 0.05);
        dirty |= sync_f(&mut self.layer_blur.angle, get_num("demo.fx.lb_angle"), 0.05);

        dirty |= sync_f(&mut self.background_blur.radius, get_num("demo.fx.bb_r"), 0.05);
        dirty |= sync_f(&mut self.background_blur.start, get_num("demo.fx.bb_start"), 0.05);
        dirty |= sync_f(&mut self.background_blur.end, get_num("demo.fx.bb_end"), 0.05);
        dirty |= sync_f(&mut self.background_blur.angle, get_num("demo.fx.bb_angle"), 0.05);
        dirty |= sync_f(
            &mut self.background_blur.saturation,
            get_num("demo.fx.bb_sat").map(|v| (v / 100.0).clamp(0.0, 2.5)),
            0.008,
        );

        dirty |= sync_f(
            &mut self.glass.refraction,
            get_num("demo.fx.gl_ref").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );
        dirty |= sync_f(
            &mut self.glass.depth,
            get_num("demo.fx.gl_dep").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );
        dirty |= sync_f(
            &mut self.glass.dispersion,
            get_num("demo.fx.gl_disp").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );
        dirty |= sync_f(
            &mut self.glass.frost,
            get_num("demo.fx.gl_frost").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );
        dirty |= sync_f(&mut self.glass.angle, get_num("demo.fx.gl_angle"), 0.05);

        dirty |= sync_f(&mut self.noise.size, get_num("demo.fx.ns_size"), 0.05);
        dirty |= sync_f(
            &mut self.noise.opacity,
            get_num("demo.fx.ns_op").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );

        dirty |= sync_f(
            &mut self.texture.scale,
            get_num("demo.fx.tx_scale").map(|v| (v / 100.0).clamp(0.4, 3.0)),
            0.008,
        );
        dirty |= sync_f(
            &mut self.texture.roughness,
            get_num("demo.fx.tx_rough").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );
        dirty |= sync_f(
            &mut self.texture.opacity,
            get_num("demo.fx.tx_op").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );

        dirty |= sync_f(
            &mut self.fill_opacity,
            get_num("demo.fx.fill_opacity").map(|v| (v / 100.0).clamp(0.0, 1.0)),
            0.004,
        );
        if let Some(st) = get_bool("demo.fx.stroke")
            && st != self.stroke
        {
            self.stroke = st;
            dirty = true;
        }
        (dirty, warning)
    }

    pub fn active_summary(&self) -> String {
        let mut names = Vec::new();
        for id in EFFECT_ORDER {
            if self.is_enabled(id) {
                names.push(id.name_en());
            }
        }
        if names.is_empty() {
            "No Active Effects".to_owned()
        } else {
            names.join(" + ")
        }
    }
}

/// 交互式光学舞台控件：可拖动卡片穿透高对比文字与色块，或切换 7 种特效总览网格。
pub struct StudioFrameEffectsStage {
    id: WidgetId,
    bounds: Rect,
    theme: Theme,
    state: FrameEffectsState,
    dragging: bool,
    drag_start: Vec2,
    drag_orig: Vec2,
    dirty: bool,
    layout_dirty: bool,
}

impl StudioFrameEffectsStage {
    pub fn new() -> Self {
        Self {
            id: Uuid::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            theme: Theme::default(),
            state: FrameEffectsState::default(),
            dragging: false,
            drag_start: Vec2::ZERO,
            drag_orig: Vec2::ZERO,
            dirty: true,
            layout_dirty: true,
        }
    }

    pub fn set_state(&mut self, state: FrameEffectsState) {
        self.state = state;
        self.dirty = true;
    }

    pub fn state(&self) -> &FrameEffectsState {
        &self.state
    }

    fn overview_card_rect(&self, index: usize) -> Rect {
        let pad = 22.0;
        let gap = 16.0;
        let cols = if self.bounds.width() >= 900.0 { 4usize } else { 3usize };
        let inner_w = (self.bounds.width() - pad * 2.0).max(200.0);
        let cw = ((inner_w - gap * (cols as f32 - 1.0)) / cols as f32).min(256.0);
        let grid_w = cw * cols as f32 + gap * (cols as f32 - 1.0);
        let start_x = self.bounds.min.x + (self.bounds.width() - grid_w) * 0.5;
        let ch = 146.0;
        let col = index % cols;
        let row = index / cols;
        let min = Vec2::new(
            start_x + col as f32 * (cw + gap),
            self.bounds.min.y + 62.0 + row as f32 * (ch + 52.0),
        );
        Rect::from_min_max(min, min + Vec2::new(cw, ch))
    }

    fn top_hud_scene_chip_rects(&self) -> [(LabScene, Rect); 4] {
        let y0 = self.bounds.min.y + 14.0;
        let h = 24.0;
        let x0 = self.bounds.min.x + 54.0;
        [
            (LabScene::Prism, Rect::from_min_max(Vec2::new(x0, y0), Vec2::new(x0 + 78.0, y0 + h))),
            (
                LabScene::Aurora,
                Rect::from_min_max(Vec2::new(x0 + 82.0, y0), Vec2::new(x0 + 168.0, y0 + h)),
            ),
            (
                LabScene::Optics,
                Rect::from_min_max(Vec2::new(x0 + 172.0, y0), Vec2::new(x0 + 258.0, y0 + h)),
            ),
            (
                LabScene::Solid,
                Rect::from_min_max(Vec2::new(x0 + 262.0, y0), Vec2::new(x0 + 322.0, y0 + h)),
            ),
        ]
    }

    fn top_hud_solid_swatch_rects(&self) -> [(usize, Rect); 8] {
        let y0 = self.bounds.min.y + 52.0;
        let x0 = self.bounds.min.x + 58.0;
        let mut out = [(0usize, Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)); 8];
        for (i, slot) in out.iter_mut().enumerate() {
            let cx = x0 + i as f32 * 24.0;
            *slot = (
                i,
                Rect::from_min_max(Vec2::new(cx, y0), Vec2::new(cx + 18.0, y0 + 18.0)),
            );
        }
        out
    }

    fn top_hud_center_rect(&self) -> Rect {
        let y0 = self.bounds.min.y + 14.0;
        let h = 24.0;
        let x1 = self.bounds.max.x - 18.0;
        Rect::from_min_max(Vec2::new(x1 - 48.0, y0), Vec2::new(x1, y0 + h))
    }

    fn draw_top_hud(&self, renderer: &mut Renderer, rect: Rect) {
        let pill_h = 32.0;
        let left_pill = Rect::from_min_max(
            Vec2::new(rect.min.x + 14.0, rect.min.y + 10.0),
            Vec2::new(rect.min.x + 384.0, rect.min.y + 10.0 + pill_h),
        );
        renderer.draw_rounded_rect(
            left_pill,
            CornerRadii::same(16.0),
            Some(Color32::from_rgba_unmultiplied(24, 24, 28, 214)),
            Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 34), 1.0)),
        );
        renderer.draw_text(
            Vec2::new(left_pill.min.x + 12.0, left_pill.min.y + 9.0),
            "背景",
            Color32::from_rgb(0xa1, 0xa1, 0xaa),
            11.0,
            None,
        );
        let solid_dot = Color32::from_rgb(
            self.state.bg_solid_rgb[0],
            self.state.bg_solid_rgb[1],
            self.state.bg_solid_rgb[2],
        );
        let swatches = [
            (LabScene::Prism, "棱镜霓虹", Color32::from_rgb(0xec, 0x48, 0x99)),
            (LabScene::Aurora, "极光亮网格", Color32::from_rgb(0x10, 0xb9, 0x81)),
            (LabScene::Optics, "赛博光学靶", Color32::from_rgb(0x3b, 0x82, 0xf6)),
            (LabScene::Solid, "纯色", solid_dot),
        ];
        for ((scene, chip_rect), (_, label, dot_col)) in
            self.top_hud_scene_chip_rects().into_iter().zip(swatches)
        {
            let active = self.state.scene == scene;
            if active {
                renderer.draw_rounded_rect(
                    chip_rect,
                    CornerRadii::same(12.0),
                    Some(Color32::from_rgba_unmultiplied(255, 255, 255, 44)),
                    None,
                );
            }
            renderer.draw_circle(
                Vec2::new(chip_rect.min.x + 11.0, chip_rect.min.y + 12.0),
                4.2,
                Some(dot_col),
                Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 110), 1.0)),
            );
            renderer.draw_text(
                Vec2::new(chip_rect.min.x + 20.0, chip_rect.min.y + 5.0),
                label,
                if active { Color32::white() } else { Color32::from_rgb(0xc4, 0xc4, 0xcc) },
                11.0,
                None,
            );
        }

        // 当选中「纯色」背景时，紧贴上方胶囊展开 8 个设计常用纯色色卡
        if self.state.scene == LabScene::Solid {
            let bar = Rect::from_min_max(
                Vec2::new(rect.min.x + 14.0, rect.min.y + 46.0),
                Vec2::new(rect.min.x + 318.0, rect.min.y + 76.0),
            );
            renderer.draw_rounded_rect(
                bar,
                CornerRadii::same(15.0),
                Some(Color32::from_rgba_unmultiplied(24, 24, 28, 214)),
                Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 34), 1.0)),
            );
            renderer.draw_text(
                Vec2::new(bar.min.x + 12.0, bar.min.y + 8.0),
                "色卡",
                Color32::from_rgb(0xa1, 0xa1, 0xaa),
                11.0,
                None,
            );
            for (idx, sw_rect) in self.top_hud_solid_swatch_rects() {
                let rgb = BG_SOLID_SWATCHES[idx].1;
                let selected = self.state.bg_solid_rgb == rgb;
                let center = (sw_rect.min + sw_rect.max) * 0.5;
                renderer.draw_circle(
                    center,
                    if selected { 8.0 } else { 7.0 },
                    Some(Color32::from_rgb(rgb[0], rgb[1], rgb[2])),
                    Some(StrokeStyle::new(
                        if selected {
                            Color32::from_rgb(0x0d, 0x99, 0xff)
                        } else {
                            Color32::from_rgba_unmultiplied(255, 255, 255, 110)
                        },
                        if selected { 2.0 } else { 1.0 },
                    )),
                );
            }
            let [r, g, b] = self.state.bg_solid_rgb;
            renderer.draw_text(
                Vec2::new(bar.max.x - 62.0, bar.min.y + 8.0),
                &format!("#{r:02X}{g:02X}{b:02X}"),
                Color32::from_rgb(0xe2, 0xe8, 0xf0),
                10.5,
                None,
            );
        }

        // Right floating quick pill (Opacity readout + Center button)
        let center_rect = self.top_hud_center_rect();
        let right_pill = Rect::from_min_max(
            Vec2::new(center_rect.min.x - 86.0, rect.min.y + 10.0),
            Vec2::new(rect.max.x - 14.0, rect.min.y + 10.0 + pill_h),
        );
        renderer.draw_rounded_rect(
            right_pill,
            CornerRadii::same(16.0),
            Some(Color32::from_rgba_unmultiplied(24, 24, 28, 214)),
            Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 34), 1.0)),
        );
        renderer.draw_text(
            Vec2::new(right_pill.min.x + 12.0, right_pill.min.y + 9.0),
            &format!("填充 {:.0}%", self.state.fill_opacity * 100.0),
            Color32::from_rgb(0xd4, 0xd4, 0xdc),
            11.0,
            None,
        );
        renderer.draw_rounded_rect(
            center_rect,
            CornerRadii::same(12.0),
            Some(Color32::from_rgba_unmultiplied(255, 255, 255, 26)),
            None,
        );
        renderer.draw_text(
            Vec2::new(center_rect.min.x + 12.0, center_rect.min.y + 5.0),
            "居中",
            Color32::white(),
            11.0,
            None,
        );
    }

    fn draw_background_scene(&self, renderer: &mut Renderer, rect: Rect) {
        let w = rect.width();
        let h = rect.height();
        let cx = rect.min.x + w * 0.5;
        let cy = rect.min.y + h * 0.5;

        match self.state.scene {
            LabScene::Prism => {
                // Gallery obsidian canvas + layered silk aurora orbs + architectural crosshair grid
                renderer.draw_rect(rect, Some(Color32::from_rgb(0x0a, 0x0b, 0x14)), None);
                // Layered atmospheric light blooms
                for (fx, fy, fr, col) in [
                    (0.22, 0.28, 0.44, Color32::from_rgba_unmultiplied(236, 72, 153, 105)),
                    (0.26, 0.32, 0.24, Color32::from_rgba_unmultiplied(244, 114, 182, 95)),
                    (0.76, 0.30, 0.40, Color32::from_rgba_unmultiplied(6, 182, 212, 115)),
                    (0.74, 0.34, 0.20, Color32::from_rgba_unmultiplied(56, 189, 248, 105)),
                    (0.48, 0.80, 0.42, Color32::from_rgba_unmultiplied(245, 158, 11, 95)),
                    (0.56, 0.22, 0.30, Color32::from_rgba_unmultiplied(124, 58, 237, 90)),
                ] {
                    renderer.draw_circle(
                        Vec2::new(rect.min.x + w * fx, rect.min.y + h * fy),
                        h * fr,
                        Some(col),
                        None,
                    );
                }
                // Sleek diagonal chromatic prism ribbons (soft halo + razor core)
                let ribbons = [
                    (0xff, 0x2e, 0x93),
                    (0xff, 0xb7, 0x03),
                    (0x00, 0xe5, 0xff),
                    (0xa8, 0x55, 0xf7),
                ];
                for (i, (r, g, b)) in ribbons.into_iter().enumerate() {
                    let y0 = rect.min.y + 42.0 + i as f32 * 52.0;
                    let halo = [
                        Vec2::new(rect.min.x - 40.0, y0 + 104.0),
                        Vec2::new(rect.max.x + 40.0, y0 - 82.0),
                        Vec2::new(rect.max.x + 40.0, y0 - 52.0),
                        Vec2::new(rect.min.x - 40.0, y0 + 134.0),
                    ];
                    renderer.draw_polygon(
                        &halo,
                        Some(Color32::from_rgba_unmultiplied(r, g, b, 58)),
                        None,
                    );
                    let core = [
                        Vec2::new(rect.min.x - 40.0, y0 + 112.0),
                        Vec2::new(rect.max.x + 40.0, y0 - 74.0),
                        Vec2::new(rect.max.x + 40.0, y0 - 60.0),
                        Vec2::new(rect.min.x - 40.0, y0 + 126.0),
                    ];
                    renderer.draw_polygon(
                        &core,
                        Some(Color32::from_rgba_unmultiplied(r, g, b, 215)),
                        None,
                    );
                }
                // Precision 32px architectural grid + 128px calibration crosshairs
                let grid_col = Color32::from_rgba_unmultiplied(255, 255, 255, 18);
                let step = 32.0;
                let mut x = rect.min.x;
                while x < rect.max.x {
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(x, rect.min.y), Vec2::new(x + 1.0, rect.max.y)),
                        Some(grid_col),
                        None,
                    );
                    x += step;
                }
                let mut y = rect.min.y;
                while y < rect.max.y {
                    renderer.draw_rect(
                        Rect::from_min_max(Vec2::new(rect.min.x, y), Vec2::new(rect.max.x, y + 1.0)),
                        Some(grid_col),
                        None,
                    );
                    y += step;
                }
                let cross_col = Color32::from_rgba_unmultiplied(255, 255, 255, 58);
                let mut gx = rect.min.x + 64.0;
                while gx < rect.max.x - 32.0 {
                    let mut gy = rect.min.y + 64.0;
                    while gy < rect.max.y - 32.0 {
                        renderer.draw_rect(
                            Rect::from_min_max(Vec2::new(gx - 4.0, gy), Vec2::new(gx + 5.0, gy + 1.0)),
                            Some(cross_col),
                            None,
                        );
                        renderer.draw_rect(
                            Rect::from_min_max(Vec2::new(gx, gy - 4.0), Vec2::new(gx + 1.0, gy + 5.0)),
                            Some(cross_col),
                            None,
                        );
                        gy += 128.0;
                    }
                    gx += 128.0;
                }
                // Sculptural geometric optical anchors
                renderer.draw_circle(
                    Vec2::new(rect.min.x + w * 0.20, rect.min.y + h * 0.64),
                    56.0,
                    None,
                    Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 140), 2.0)),
                );
                renderer.draw_circle(
                    Vec2::new(rect.min.x + w * 0.20, rect.min.y + h * 0.64),
                    36.0,
                    None,
                    Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 56), 1.0)),
                );
                renderer.draw_circle(
                    Vec2::new(rect.min.x + w * 0.80, rect.min.y + h * 0.66),
                    34.0,
                    Some(Color32::from_rgb(0x38, 0xbd, 0xf8)),
                    None,
                );
                renderer.draw_rounded_rect(
                    Rect::from_center_size(Vec2::new(rect.min.x + w * 0.68, rect.min.y + h * 0.22), Vec2::splat(48.0)),
                    CornerRadii::same(12.0),
                    Some(Color32::from_rgb(0xfa, 0xcc, 0x15)),
                    None,
                );
                // Swiss editorial typography behind the lens
                renderer.draw_text(
                    Vec2::new(cx - 178.0, cy - 68.0),
                    "CELL OPTICS",
                    Color32::from_rgba_unmultiplied(255, 255, 255, 238),
                    46.0,
                    None,
                );
                renderer.draw_text(
                    Vec2::new(cx - 156.0, cy - 8.0),
                    "光影 · 折射 · 层次与触感",
                    Color32::from_rgba_unmultiplied(255, 255, 255, 195),
                    22.0,
                    None,
                );
                renderer.draw_text(
                    Vec2::new(cx - 176.0, cy + 36.0),
                    "SDF / REFRACTION / KAWASE BLUR / GRAIN / TEXTURE",
                    Color32::from_rgba_unmultiplied(255, 255, 255, 125),
                    12.5,
                    None,
                );
            }
            LabScene::Aurora => {
                // Swiss gallery alabaster + architectural dot-matrix + watercolor pastel washes
                renderer.draw_rect(rect, Some(Color32::from_rgb(0xf6, 0xf7, 0xfb)), None);
                for (fx, fy, fr, col) in [
                    (0.24, 0.30, 0.38, Color32::from_rgba_unmultiplied(52, 211, 153, 95)),
                    (0.76, 0.34, 0.36, Color32::from_rgba_unmultiplied(251, 113, 133, 95)),
                    (0.54, 0.78, 0.36, Color32::from_rgba_unmultiplied(56, 189, 248, 95)),
                    (0.32, 0.74, 0.24, Color32::from_rgba_unmultiplied(251, 191, 36, 85)),
                ] {
                    renderer.draw_circle(
                        Vec2::new(rect.min.x + w * fx, rect.min.y + h * fy),
                        h * fr,
                        Some(col),
                        None,
                    );
                }
                // Refined dot-matrix architectural grid (replaces heavy checkerboard)
                let dot_col = Color32::from_rgba_unmultiplied(15, 23, 42, 34);
                let mut gy = rect.min.y + 20.0;
                while gy < rect.max.y {
                    let mut gx = rect.min.x + 20.0;
                    while gx < rect.max.x {
                        renderer.draw_rect(
                            Rect::from_min_max(Vec2::new(gx, gy), Vec2::new(gx + 2.0, gy + 2.0)),
                            Some(dot_col),
                            None,
                        );
                        gx += 24.0;
                    }
                    gy += 24.0;
                }
                // High-contrast Bauhaus color calibration strips
                let bars = [
                    Color32::from_rgb(0x0f, 0x17, 0x2a),
                    Color32::from_rgb(0xef, 0x44, 0x44),
                    Color32::from_rgb(0x10, 0xb9, 0x81),
                    Color32::from_rgb(0x25, 0x63, 0xeb),
                ];
                for (i, col) in bars.iter().enumerate() {
                    let by = rect.min.y + h * 0.22 + i as f32 * h * 0.17;
                    renderer.draw_rounded_rect(
                        Rect::from_min_max(
                            Vec2::new(rect.min.x + w * 0.12, by),
                            Vec2::new(rect.max.x - w * 0.12, by + 12.0),
                        ),
                        CornerRadii::same(6.0),
                        Some(*col),
                        None,
                    );
                }
                renderer.draw_text(
                    Vec2::new(cx - 150.0, cy - 38.0),
                    "光影与磨砂测试",
                    Color32::from_rgb(0x0f, 0x17, 0x2a),
                    42.0,
                    None,
                );
                renderer.draw_text(
                    Vec2::new(cx - 134.0, cy + 20.0),
                    "SWISS GALLERY · SATURATION & SHADOW",
                    Color32::from_rgba_unmultiplied(15, 23, 42, 130),
                    12.0,
                    None,
                );
            }
            LabScene::Optics => {
                // Leica/Zeiss precision darkroom optical calibration reticle
                renderer.draw_rect(rect, Some(Color32::from_rgb(0x06, 0x07, 0x0b)), None);
                let beams = [
                    (-64.0, Color32::from_rgb(0xff, 0x1f, 0x5a)),
                    (0.0, Color32::from_rgb(0x00, 0xf5, 0xa0)),
                    (64.0, Color32::from_rgb(0x00, 0x99, 0xff)),
                ];
                for (off, col) in beams {
                    let halo = [
                        Vec2::new(cx - 268.0 + off, rect.max.y),
                        Vec2::new(cx + 152.0 + off, rect.min.y),
                        Vec2::new(cx + 194.0 + off, rect.min.y),
                        Vec2::new(cx - 226.0 + off, rect.max.y),
                    ];
                    renderer.draw_polygon(
                        &halo,
                        Some(Color32::from_rgba_unmultiplied(col.r(), col.g(), col.b(), 46)),
                        None,
                    );
                    let pts = [
                        Vec2::new(cx - 256.0 + off, rect.max.y),
                        Vec2::new(cx + 164.0 + off, rect.min.y),
                        Vec2::new(cx + 182.0 + off, rect.min.y),
                        Vec2::new(cx - 238.0 + off, rect.max.y),
                    ];
                    renderer.draw_polygon(&pts, Some(col), None);
                }
                // Crosshair axes
                let axis_col = Color32::from_rgba_unmultiplied(255, 255, 255, 42);
                renderer.draw_rect(
                    Rect::from_min_max(Vec2::new(rect.min.x, cy), Vec2::new(rect.max.x, cy + 1.0)),
                    Some(axis_col),
                    None,
                );
                renderer.draw_rect(
                    Rect::from_min_max(Vec2::new(cx, rect.min.y), Vec2::new(cx + 1.0, rect.max.y)),
                    Some(axis_col),
                    None,
                );
                // Concentric calibration rings
                let mut r = 40.0;
                let mut ring_idx = 0usize;
                while r < w.max(h) * 0.55 {
                    let alpha = if ring_idx % 2 == 0 { 72 } else { 32 };
                    renderer.draw_circle(
                        Vec2::new(cx, cy),
                        r,
                        None,
                        Some(StrokeStyle::new(
                            Color32::from_rgba_unmultiplied(255, 255, 255, alpha),
                            if ring_idx % 2 == 0 { 1.25 } else { 1.0 },
                        )),
                    );
                    r += 40.0;
                    ring_idx += 1;
                }
                let mut ty = rect.min.y + 62.0;
                while ty < rect.max.y - 54.0 {
                    renderer.draw_text(
                        Vec2::new(rect.min.x + 28.0, ty),
                        "IOR 1.52   ·   R/G/B CHROMATIC DISPERSION   ·   OPTICAL RETICLE   ·   CELL RENDER",
                        Color32::from_rgba_unmultiplied(255, 255, 255, 145),
                        12.0,
                        Some(w - 56.0),
                    );
                    ty += 48.0;
                }
            }
            LabScene::Solid => {
                // Pure unobstructed studio solid canvas for accurate shadow & surface inspection
                let [r, g, b] = self.state.bg_solid_rgb;
                renderer.draw_rect(rect, Some(Color32::from_rgb(r, g, b)), None);
                let mark_col = if self.is_light_bg() {
                    Color32::from_rgba_unmultiplied(15, 23, 42, 56)
                } else {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 52)
                };
                renderer.draw_text(
                    Vec2::new(rect.min.x + 18.0, rect.max.y - 70.0),
                    &format!("STUDIO SOLID  ·  #{r:02X}{g:02X}{b:02X}"),
                    mark_col,
                    10.5,
                    None,
                );
            }
        }
    }

    fn is_light_bg(&self) -> bool {
        match self.state.scene {
            LabScene::Aurora => true,
            LabScene::Solid => {
                let [r, g, b] = self.state.bg_solid_rgb;
                (0.299 * r as f32 + 0.587 * g as f32 + 0.114 * b as f32) > 158.0
            }
            LabScene::Prism | LabScene::Optics => false,
        }
    }

    fn draw_single_stage(&self, renderer: &mut Renderer, rect: Rect) {
        let s = &self.state;
        let card_size = match s.shape {
            LabShape::Card => Vec2::new(328.0, 208.0),
            LabShape::Circle => Vec2::splat(208.0),
            LabShape::Pill => Vec2::new(316.0, 116.0),
        };
        let radius = match s.shape {
            LabShape::Card => 28.0,
            LabShape::Circle => 104.0,
            LabShape::Pill => 58.0,
        };
        let center = (rect.min + rect.max) * 0.5 + Vec2::new(s.dx, s.dy);
        let card = Rect::from_center_size(center, card_size);

        let fill_alpha = (s.fill_opacity.clamp(0.0, 1.0) * 255.0).round() as u8;
        let fill = Color32::from_rgba_unmultiplied(
            s.fill_rgb[0],
            s.fill_rgb[1],
            s.fill_rgb[2],
            fill_alpha,
        );
        let light_card = s.fill_opacity >= 0.55
            && (0.299 * s.fill_rgb[0] as f32
                + 0.587 * s.fill_rgb[1] as f32
                + 0.114 * s.fill_rgb[2] as f32)
                > 158.0;
        let text_col = if light_card || (self.is_light_bg() && s.fill_opacity < 0.55) {
            Color32::from_rgb(0x0f, 0x17, 0x2a)
        } else {
            Color32::white()
        };
        let stroke = s.stroke.then(|| {
            StrokeStyle::new(
                if text_col == Color32::white() {
                    Color32::from_rgba_unmultiplied(255, 255, 255, 92)
                } else {
                    Color32::from_rgba_unmultiplied(15, 23, 42, 60)
                },
                1.0,
            )
        });
        let shadow = s.build_shadow();
        let effects = s.build_surface_effects();

        // Outer DropShadow drawn BEFORE LayerBlur so it stays crisp
        if let Some(sh) = shadow {
            renderer.draw_rounded_surface(
                card,
                CornerRadii::same(radius),
                None,
                None,
                Some(sh),
                Some(SurfaceEffects::default().with_drop_shadow_show_behind(effects.drop_shadow_show_behind)),
            );
        }

        let filter_id = effects
            .layer_blur
            .and_then(|lb| renderer.begin_filter_layer(card, lb));
        let inner_effects = SurfaceEffects {
            drop_shadow_show_behind: true,
            layer_blur: None,
            ..effects
        };
        renderer.draw_rounded_surface(
            card,
            CornerRadii::same(radius),
            Some(fill),
            stroke,
            None,
            Some(inner_effects),
        );

        // Artistic & practical gallery card interior
        let (title, badge_text, accent_dot) = if s.glass.enabled {
            ("Liquid Glass", "OPTICS · IOR 1.52", Color32::from_rgb(0x38, 0xbd, 0xf8))
        } else if s.background_blur.enabled {
            ("Frosted Veil", "KAWASE · BLUR", Color32::from_rgb(0xf4, 0x72, 0xb6))
        } else if s.inner_shadow.enabled || s.drop_shadow.enabled {
            ("Sculpted Form", "ELEVATION · SDF", Color32::from_rgb(0xfb, 0xbf, 0x24))
        } else if s.noise.enabled || s.texture.enabled {
            ("Tactile Grain", "SURFACE · MATTER", Color32::from_rgb(0xa7, 0x8b, 0xfa))
        } else {
            ("Pure Surface", "FRAME · STUDIO", Color32::from_rgb(0x34, 0xd3, 0x99))
        };
        let is_dark_text = text_col != Color32::white();
        let subtle_ring = if is_dark_text {
            Color32::from_rgba_unmultiplied(15, 23, 42, 34)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 48)
        };
        let emblem_bg = if is_dark_text {
            Color32::from_rgba_unmultiplied(15, 23, 42, 22)
        } else {
            Color32::from_rgba_unmultiplied(255, 255, 255, 230)
        };
        let emblem_fg = if is_dark_text {
            Color32::from_rgb(0x0f, 0x17, 0x2a)
        } else {
            Color32::from_rgb(0x0f, 0x17, 0x2a)
        };

        let draw_star = |renderer: &mut Renderer, ec: Vec2, r_out: f32, col: Color32| {
            let r_in = r_out * 0.30;
            let star = [
                ec + Vec2::new(0.0, -r_out),
                ec + Vec2::new(r_in, -r_in),
                ec + Vec2::new(r_out, 0.0),
                ec + Vec2::new(r_in, r_in),
                ec + Vec2::new(0.0, r_out),
                ec + Vec2::new(-r_in, r_in),
                ec + Vec2::new(-r_out, 0.0),
                ec + Vec2::new(-r_in, -r_in),
            ];
            renderer.draw_polygon(&star, Some(col), None);
        };

        match s.shape {
            LabShape::Circle => {
                // Sculptural watch-dial medallion: concentric inner ring + 4 cardinal ticks + star
                renderer.draw_circle(
                    center,
                    88.0,
                    None,
                    Some(StrokeStyle::new(subtle_ring, 1.0)),
                );
                for (dx, dy, tw, th) in [
                    (0.0, -94.0, 1.5, 6.0),
                    (0.0, 88.0, 1.5, 6.0),
                    (-94.0, 0.0, 6.0, 1.5),
                    (88.0, 0.0, 6.0, 1.5),
                ] {
                    renderer.draw_rect(
                        Rect::from_min_max(
                            center + Vec2::new(dx, dy),
                            center + Vec2::new(dx + tw, dy + th),
                        ),
                        Some(subtle_ring),
                        None,
                    );
                }
                let ec = center + Vec2::new(0.0, -34.0);
                renderer.draw_circle(
                    ec,
                    16.0,
                    Some(emblem_bg),
                    Some(StrokeStyle::new(subtle_ring, 1.0)),
                );
                draw_star(renderer, ec, 8.5, emblem_fg);
                renderer.draw_circle(ec, 2.2, Some(accent_dot), None);

                let short_title = title.split_whitespace().next().unwrap_or("Optics");
                renderer.draw_text(
                    center + Vec2::new(-38.0, -4.0),
                    short_title,
                    text_col,
                    22.0,
                    None,
                );
                renderer.draw_text(
                    center + Vec2::new(-44.0, 26.0),
                    "DRAG · 拖动体验",
                    Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 175),
                    10.5,
                    None,
                );
            }
            LabShape::Pill => {
                // Sleek spatial capsule: circular optical emblem on left + editorial title & active summary
                let ec = Vec2::new(card.min.x + 56.0, center.y);
                renderer.draw_circle(
                    ec,
                    24.0,
                    Some(emblem_bg),
                    Some(StrokeStyle::new(subtle_ring, 1.0)),
                );
                draw_star(renderer, ec, 10.5, emblem_fg);
                renderer.draw_circle(ec, 2.6, Some(accent_dot), None);

                renderer.draw_text(
                    Vec2::new(card.min.x + 96.0, center.y - 22.0),
                    title,
                    text_col,
                    21.0,
                    None,
                );
                renderer.draw_text(
                    Vec2::new(card.min.x + 96.0, center.y + 8.0),
                    &s.active_summary(),
                    Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 185),
                    11.0,
                    Some(card.width() - 122.0),
                );
            }
            LabShape::Card => {
                // Top-left sculpted dual-ring aperture emblem (42x42)
                let emblem = Rect::from_min_max(
                    card.min + Vec2::new(24.0, 22.0),
                    card.min + Vec2::new(66.0, 64.0),
                );
                renderer.draw_rounded_rect(
                    emblem,
                    CornerRadii::same(13.0),
                    Some(emblem_bg),
                    Some(StrokeStyle::new(subtle_ring, 1.0)),
                );
                let ec = (emblem.min + emblem.max) * 0.5;
                draw_star(renderer, ec, 10.5, emblem_fg);
                renderer.draw_circle(ec, 2.6, Some(accent_dot), None);

                // Top-right minimalist edition pill with luminous status dot
                let tag_rect = Rect::from_min_max(
                    Vec2::new(card.max.x - 142.0, card.min.y + 28.0),
                    Vec2::new(card.max.x - 24.0, card.min.y + 52.0),
                );
                renderer.draw_rounded_rect(
                    tag_rect,
                    CornerRadii::same(12.0),
                    Some(if is_dark_text {
                        Color32::from_rgba_unmultiplied(15, 23, 42, 16)
                    } else {
                        Color32::from_rgba_unmultiplied(255, 255, 255, 34)
                    }),
                    Some(StrokeStyle::new(subtle_ring, 1.0)),
                );
                renderer.draw_circle(
                    Vec2::new(tag_rect.min.x + 12.0, tag_rect.min.y + 12.0),
                    3.2,
                    Some(accent_dot),
                    None,
                );
                renderer.draw_text(
                    tag_rect.min + Vec2::new(21.0, 6.0),
                    badge_text,
                    text_col,
                    9.5,
                    None,
                );

                // Editorial typography hierarchy
                renderer.draw_text(
                    card.min + Vec2::new(24.0, 76.0),
                    "CELL OPTICAL SURFACE",
                    Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 145),
                    9.5,
                    None,
                );
                renderer.draw_text(
                    card.min + Vec2::new(24.0, 92.0),
                    title,
                    text_col,
                    24.0,
                    None,
                );
                renderer.draw_text(
                    card.min + Vec2::new(24.0, 126.0),
                    "光影穿过曲面，拖拽实时检验折射、阴影与层次。",
                    Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 205),
                    11.5,
                    Some(card.width() - 48.0),
                );

                // Bottom hairline divider + live active summary & position stamp
                let div_y = card.max.y - 40.0;
                renderer.draw_rect(
                    Rect::from_min_max(
                        Vec2::new(card.min.x + 24.0, div_y),
                        Vec2::new(card.max.x - 24.0, div_y + 1.0),
                    ),
                    Some(subtle_ring),
                    None,
                );
                renderer.draw_circle(
                    Vec2::new(card.min.x + 28.0, div_y + 17.0),
                    3.0,
                    Some(accent_dot),
                    None,
                );
                let summary = s.active_summary();
                renderer.draw_text(
                    Vec2::new(card.min.x + 38.0, div_y + 11.0),
                    &summary,
                    Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 205),
                    10.5,
                    Some(card.width() - 138.0),
                );
                let stamp = if s.dx.abs() > 1.0 || s.dy.abs() > 1.0 {
                    format!("{:+.0}, {:+.0}", s.dx, s.dy)
                } else {
                    format!("{:02} / 07", s.active_count())
                };
                renderer.draw_text(
                    Vec2::new(card.max.x - 74.0, div_y + 11.0),
                    &stamp,
                    Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 165),
                    10.5,
                    None,
                );
            }
        }
        if let Some(id) = filter_id {
            renderer.end_filter_layer(id);
        }

        // Progressive blur axis overlay indicator
        let prog_angle = if s.selected == EffectId::LayerBlur
            && s.layer_blur.enabled
            && s.layer_blur.progressive
        {
            Some(s.layer_blur.angle)
        } else if s.selected == EffectId::BackgroundBlur
            && s.background_blur.enabled
            && s.background_blur.progressive
        {
            Some(s.background_blur.angle)
        } else {
            None
        };
        if let Some(deg) = prog_angle {
            let rad = deg.to_radians();
            let dir = Vec2::new(rad.sin(), -rad.cos()) * 56.0;
            let p0 = center - dir;
            let p1 = center + dir;
            renderer.draw_polyline_aa(&[p0, p1], StrokeStyle::new(Color32::from_rgb(0x0d, 0x99, 0xff), 2.0));
            renderer.draw_circle(p0, 5.0, Some(Color32::from_rgb(0x0d, 0x99, 0xff)), Some(StrokeStyle::new(Color32::white(), 1.5)));
            renderer.draw_circle(p1, 5.0, Some(Color32::from_rgb(0xec, 0x48, 0x99)), Some(StrokeStyle::new(Color32::white(), 1.5)));
        }
    }

    fn draw_overview_stage(&self, renderer: &mut Renderer, rect: Rect) {
        let light_bg = self.is_light_bg();
        let text_col = if light_bg {
            Color32::from_rgb(0x0f, 0x17, 0x2a)
        } else {
            Color32::white()
        };

        for (idx, id) in EFFECT_ORDER.iter().copied().enumerate() {
            let card = self.overview_card_rect(idx);
            let mut eff = SurfaceEffects::default();
            let mut shadow = None;
            let fill;
            let mut filter_id = None;
            match id {
                EffectId::DropShadow => {
                    shadow = Some(Shadow {
                        offset: Vec2::new(0.0, 14.0),
                        spread: -1.0,
                        blur: 28.0,
                        color: Color32::from_rgba_unmultiplied(0, 0, 0, 180),
                    });
                    eff = eff.with_drop_shadow_show_behind(false);
                    fill = Color32::from_rgba_unmultiplied(24, 24, 32, 225);
                }
                EffectId::InnerShadow => {
                    fill = Color32::from_rgba_unmultiplied(30, 41, 59, 195);
                    eff.inner_shadow = Some(InnerShadow {
                        offset: Vec2::new(0.0, 5.0),
                        spread: 0.0,
                        blur: 16.0,
                        color: Color32::from_rgba_unmultiplied(255, 255, 255, 165),
                    });
                }
                EffectId::LayerBlur => {
                    fill = Color32::from_rgba_unmultiplied(255, 255, 255, 70);
                    filter_id = renderer.begin_filter_layer(card, BlurEffect::Uniform { radius: 4.5 });
                }
                EffectId::BackgroundBlur => {
                    fill = Color32::from_rgba_unmultiplied(255, 255, 255, 42);
                    eff.backdrop = Some(BackdropEffect::BackgroundBlur {
                        blur: BlurEffect::Uniform { radius: 24.0 },
                        saturation: 1.6,
                    });
                }
                EffectId::Glass => {
                    fill = Color32::from_rgba_unmultiplied(255, 255, 255, 28);
                    eff.backdrop = Some(BackdropEffect::Glass {
                        refraction: 0.76,
                        depth: 0.52,
                        dispersion: 0.66,
                        frost: 0.12,
                        angle_deg: 315.0,
                    });
                }
                EffectId::Noise => {
                    fill = Color32::from_rgba_unmultiplied(24, 28, 42, 190);
                    eff.noise = Some(NoiseEffect {
                        mode: NoiseMode::MultiColor,
                        size: 2.0,
                        opacity: 0.36,
                    });
                }
                EffectId::Texture => {
                    fill = Color32::from_rgba_unmultiplied(15, 23, 42, 215);
                    eff.texture = Some(TextureEffect {
                        kind: TextureKind::Linen,
                        opacity: 0.68,
                        scale: 1.0,
                        roughness: 0.7,
                    });
                }
            }

            renderer.draw_rounded_surface(
                card,
                CornerRadii::same(16.0),
                Some(fill),
                Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 70), 1.0)),
                shadow,
                Some(eff),
            );
            renderer.draw_text(
                card.min + Vec2::new(14.0, 14.0),
                id.name_en(),
                Color32::from_rgba_unmultiplied(text_col.r(), text_col.g(), text_col.b(), 190),
                11.0,
                None,
            );
            renderer.draw_text(
                card.min + Vec2::new(14.0, 92.0),
                id.name_zh(),
                if id == EffectId::InnerShadow || id == EffectId::Noise || id == EffectId::Texture {
                    Color32::white()
                } else {
                    text_col
                },
                18.0,
                None,
            );
            if let Some(fid) = filter_id {
                renderer.end_filter_layer(fid);
            }

            // Footer pill below each card
            let info_rect = Rect::from_min_max(
                Vec2::new(card.min.x, card.max.y + 6.0),
                Vec2::new(card.max.x, card.max.y + 34.0),
            );
            renderer.draw_rounded_rect(
                info_rect,
                CornerRadii::same(8.0),
                Some(Color32::from_rgba_unmultiplied(20, 20, 26, 215)),
                Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 28), 1.0)),
            );
            renderer.draw_text(
                info_rect.min + Vec2::new(10.0, 7.0),
                "点击细调",
                Color32::from_rgb(0xe2, 0xe8, 0xf0),
                11.0,
                None,
            );
            renderer.draw_text(
                Vec2::new(info_rect.max.x - 56.0, info_rect.min.y + 7.0),
                id.cost_label(),
                id.cost_color(),
                10.0,
                None,
            );
        }
        let _ = rect;
    }
}

impl Default for StudioFrameEffectsStage {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for StudioFrameEffectsStage {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        Vec2::new(640.0, 460.0)
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x.max(320.0);
        let height = if max_size.y.is_finite() && max_size.y > 160.0 {
            max_size.y
        } else {
            640.0
        };
        let rect = Rect::from_min_max(origin, origin + Vec2::new(width, height));
        if self.bounds != rect {
            self.bounds = rect;
            self.dirty = true;
        }
        self.layout_dirty = false;
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let rect = self.bounds;
        renderer.push_clip(rect);
        self.draw_background_scene(renderer, rect);
        match self.state.view {
            LabView::Single => self.draw_single_stage(renderer, rect),
            LabView::Overview => self.draw_overview_stage(renderer, rect),
        }
        // Top floating Scene & Quick Action HUD
        self.draw_top_hud(renderer, rect);

        // Bottom HUD: GPU Cost Badge Card (left) + Drag Hint Pill (right)
        let hud_y1 = rect.max.y - 12.0;
        let hud_y0 = hud_y1 - 36.0;
        let hint_w = if self.state.view == LabView::Overview { 176.0 } else { 190.0 };
        let hint_rect = Rect::from_min_max(
            Vec2::new(rect.max.x - 14.0 - hint_w, hud_y0 + 3.0),
            Vec2::new(rect.max.x - 14.0, hud_y1 - 3.0),
        );
        let gpu_max_x = (hint_rect.min.x - 10.0).max(rect.min.x + 200.0);
        let gpu_rect = Rect::from_min_max(
            Vec2::new(rect.min.x + 14.0, hud_y0),
            Vec2::new(gpu_max_x.min(rect.min.x + 580.0), hud_y1),
        );
        renderer.draw_rounded_rect(
            gpu_rect,
            CornerRadii::same(10.0),
            Some(Color32::from_rgba_unmultiplied(20, 20, 24, 220)),
            Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 34), 1.0)),
        );
        let sel = self.state.selected;
        let cost_col = sel.cost_color();
        let pill_rect = Rect::from_min_max(
            gpu_rect.min + Vec2::new(8.0, 7.0),
            gpu_rect.min + Vec2::new(66.0, 29.0),
        );
        renderer.draw_rounded_rect(
            pill_rect,
            CornerRadii::same(11.0),
            Some(Color32::from_rgba_unmultiplied(cost_col.r(), cost_col.g(), cost_col.b(), 38)),
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(cost_col.r(), cost_col.g(), cost_col.b(), 98),
                1.0,
            )),
        );
        renderer.draw_text(
            pill_rect.min + Vec2::new(9.0, 4.0),
            sel.cost_label(),
            cost_col,
            10.5,
            None,
        );
        renderer.draw_text(
            gpu_rect.min + Vec2::new(76.0, 11.0),
            if self.state.view == LabView::Overview {
                "7 种官方特效实时同屏对照 · 点击任意卡片进入单卡调参"
            } else {
                sel.tip()
            },
            Color32::from_rgb(0xd4, 0xd4, 0xdc),
            11.0,
            Some((gpu_rect.width() - 86.0).max(40.0)),
        );

        if hint_rect.min.x > gpu_rect.max.x + 4.0 {
            renderer.draw_rounded_rect(
                hint_rect,
                CornerRadii::same(15.0),
                Some(Color32::from_rgba_unmultiplied(20, 20, 24, 198)),
                Some(StrokeStyle::new(Color32::from_rgba_unmultiplied(255, 255, 255, 30), 1.0)),
            );
            renderer.draw_text(
                hint_rect.min + Vec2::new(14.0, 8.0),
                if self.state.view == LabView::Overview {
                    "点击卡片进入单卡调参"
                } else {
                    "拖动卡片实时对比背景穿透"
                },
                Color32::from_rgba_unmultiplied(255, 255, 255, 210),
                11.0,
                None,
            );
        }
        renderer.pop_clip();
    }

    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if ctx.phase() != UiEventPhase::Target {
            return;
        }
        let UiEventKind::Pointer(pointer) = &event.kind else {
            return;
        };
        let position = pointer.position;
        match pointer.kind {
            PointerEventKind::Down if rect_contains(self.bounds, position) => {
                // 1. Check floating Top HUD Scene chips
                for (scene, chip_rect) in self.top_hud_scene_chip_rects() {
                    if rect_contains(chip_rect, position) {
                        let cmd = match scene {
                            LabScene::Prism => "scene:prism",
                            LabScene::Aurora => "scene:aurora",
                            LabScene::Optics => "scene:optics",
                            LabScene::Solid => "scene:solid",
                        };
                        ctx.emit_action_value(
                            UiActionKind::Activated,
                            UiActionValue::Text(cmd.to_owned()),
                        );
                        return;
                    }
                }
                // 1b. Check floating Solid Color Swatches when Solid scene is active
                if self.state.scene == LabScene::Solid {
                    for (idx, sw_rect) in self.top_hud_solid_swatch_rects() {
                        if rect_contains(sw_rect, position) {
                            ctx.emit_action_value(
                                UiActionKind::Activated,
                                UiActionValue::Text(format!("bg-solid:{idx}")),
                            );
                            return;
                        }
                    }
                }
                // 2. Check floating Top HUD Center button
                if rect_contains(self.top_hud_center_rect(), position) {
                    ctx.emit_action_value(
                        UiActionKind::Activated,
                        UiActionValue::Text("center".to_owned()),
                    );
                    return;
                }
                if self.state.view == LabView::Overview {
                    for (idx, id) in EFFECT_ORDER.iter().copied().enumerate() {
                        let card = self.overview_card_rect(idx);
                        let hit =
                            Rect::from_min_max(card.min, Vec2::new(card.max.x, card.max.y + 36.0));
                        if rect_contains(hit, position) {
                            ctx.emit_action_value(
                                UiActionKind::Activated,
                                UiActionValue::Text(id.key().to_owned()),
                            );
                            return;
                        }
                    }
                    return;
                }
                self.dragging = true;
                self.drag_start = position;
                self.drag_orig = Vec2::new(self.state.dx, self.state.dy);
                ctx.capture_pointer();
            }
            PointerEventKind::Move if self.dragging => {
                let max_x = (self.bounds.width() * 0.36).max(60.0);
                let max_y = (self.bounds.height() * 0.30).max(50.0);
                self.state.dx =
                    (self.drag_orig.x + (position.x - self.drag_start.x)).clamp(-max_x, max_x);
                self.state.dy =
                    (self.drag_orig.y + (position.y - self.drag_start.y)).clamp(-max_y, max_y);
                self.dirty = true;
                ctx.request_paint();
            }
            PointerEventKind::Up | PointerEventKind::Cancel if self.dragging => {
                self.dragging = false;
                ctx.release_pointer();
                ctx.emit_action_value(
                    UiActionKind::ValueChanged,
                    UiActionValue::Text(format!("{:.1},{:.1}", self.state.dx, self.state.dy)),
                );
            }
            _ => {}
        }
    }

    fn invalidation(&self) -> WidgetInvalidation {
        if self.layout_dirty {
            WidgetInvalidation::Layout
        } else if self.dirty {
            WidgetInvalidation::Paint
        } else {
            WidgetInvalidation::Clean
        }
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
        self.layout_dirty = false;
    }

    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        self.dirty = true;
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }

    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }

    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }

    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for StudioFrameEffectsStage {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        let mut size = self.preferred_size();
        size.x = input.known_outer_size[0].unwrap_or(size.x);
        size.y = input.known_outer_size[1].unwrap_or(size.y);
        input.constraints.constrain(size)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
}
