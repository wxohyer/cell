//! 整节点与单个引脚重绘使用同一套可见性和布局。调用方提供当前连接状态。
use crate::blueprint_theme::CanvasColors;
use blueprint_editor::{BlueprintEditor, BlueprintNode, NodeTemplate};
use eui::{Renderer, Shadow, StrokeStyle};
use math::{Color32, Rect, Vec2};

use super::{BlueprintPaint, HEADER_HEIGHT, default_header_icon, draw_zoomed_text};

#[derive(Clone, Copy, Default)]
pub(crate) struct NodeHeader<'a> {
    pub icon: Option<&'a eui::IconRef>,
    pub title: Option<&'a str>,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Card {
    Standard,
    Compact,
    Get,
    Method,
}

/// 只借用本帧节点。Get 的裁剪仍取作者矩形，名称只改变胶囊左边缘。
pub(super) struct VisibleNode<'a> {
    pub node: &'a BlueprintNode,
    pub position: Vec2,
    pub origin: Vec2,
    pub scale: f32,
    pub rect: Rect,
    pub card: Card,
}

impl<'a> VisibleNode<'a> {
    pub(super) fn new(
        viewport: Rect,
        node: &'a BlueprintNode,
        position: Vec2,
        (origin, scale): (Vec2, f32),
    ) -> Option<Self> {
        let compact = BlueprintPaint::compact_size(node);
        let min = origin + position * scale;
        let size = compact.unwrap_or_else(|| BlueprintPaint::projected_size(node)) * scale;
        let rect = Rect::from_min_max(min, min + size);
        if !BlueprintPaint::node_paint_visible(rect, viewport, scale) {
            return None;
        }
        let card = if compact.is_some() {
            Card::Compact
        } else if BlueprintPaint::is_get(node) {
            Card::Get
        } else if BlueprintPaint::is_method_boundary(node.template) {
            Card::Method
        } else {
            Card::Standard
        };
        Some(Self {
            node,
            position,
            origin,
            scale,
            rect,
            card,
        })
    }
}

impl BlueprintPaint {
    /// 视口粗筛须包含卡片边界外的阴影和端口，否则平移时动态绘制会提前消失。
    pub(crate) fn node_paint_visible(rect: Rect, viewport: Rect, scale: f32) -> bool {
        let margin = 24. * scale + 1.;
        rect.max.x + margin >= viewport.min.x
            && rect.max.y + margin >= viewport.min.y
            && rect.min.x - margin <= viewport.max.x
            && rect.min.y - margin <= viewport.max.y
    }

    pub fn draw_node(
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
    ) {
        Self::draw_node_with_header(
            CanvasColors::default(),
            renderer,
            editor,
            viewport,
            node,
            selected,
            position,
            transform,
            NodeHeader::default(),
        );
    }

    pub(crate) fn draw_node_with_header(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        editor: &BlueprintEditor,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        header: NodeHeader<'_>,
    ) {
        Self::draw_node_with_connectivity(
            colors,
            renderer,
            |pin| {
                editor.connections.iter().any(|edge| {
                    (edge.from_node == node.id && edge.from_pin == pin)
                        || (edge.to_node == node.id && edge.to_pin == pin)
                })
            },
            viewport,
            node,
            selected,
            position,
            transform,
            header,
            None,
            None,
            |_, _| {},
        );
    }

    pub fn draw_node_with_pin_state(
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
    ) {
        Self::draw_node_with_pin_state_and_header(
            CanvasColors::default(),
            renderer,
            connected,
            viewport,
            node,
            selected,
            position,
            transform,
            NodeHeader::default(),
        );
    }

    pub(crate) fn draw_node_with_pin_state_and_header(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        header: NodeHeader<'_>,
    ) {
        Self::draw_node_with_pin_state_and_header_skipping(
            colors, renderer, connected, viewport, node, selected, position, transform, header,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_node_with_pin_state_and_header_skipping(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        header: NodeHeader<'_>,
        skip_pins: Option<&std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>>,
    ) {
        Self::draw_node_with_pin_state_layers(
            colors,
            renderer,
            connected,
            viewport,
            node,
            selected,
            position,
            transform,
            header,
            skip_pins,
            None,
            |_, _| {},
        );
    }

    /// 节点局部的反馈在卡片和引脚之间绘制，不提升整个节点的层次。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_node_with_pin_state_layers(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        connected: &std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        header: NodeHeader<'_>,
        skip_pins: Option<&std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>>,
        formulas: Option<&super::FormulaCache>,
        before_pins: impl FnOnce(&mut Renderer<'_>, Rect),
    ) {
        Self::draw_node_with_connectivity(
            colors,
            renderer,
            |pin| connected.contains(&(node.id, pin)),
            viewport,
            node,
            selected,
            position,
            transform,
            header,
            skip_pins,
            formulas,
            before_pins,
        );
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_node_with_connectivity(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        is_connected: impl Fn(usize) -> bool,
        viewport: Rect,
        node: &BlueprintNode,
        selected: bool,
        position: Vec2,
        transform: (Vec2, f32),
        heading: NodeHeader<'_>,
        skip_pins: Option<&std::collections::BTreeSet<(blueprint_editor::NodeId, usize)>>,
        formulas: Option<&super::FormulaCache>,
        before_pins: impl FnOnce(&mut Renderer<'_>, Rect),
    ) {
        let Some(view) = VisibleNode::new(viewport, node, position, transform) else {
            return;
        };
        let VisibleNode {
            rect, scale, card, ..
        } = view;
        // Get 的作者矩形只用于粗筛；卡片和引脚前的抓握描边共用可见胶囊。
        let rect = if card == Card::Get {
            Self::get_rect(node, heading.title, rect.min, scale)
        } else {
            rect
        };
        match card {
            Card::Compact => {
                Self::draw_compact(colors, renderer, node, rect, heading.title, selected, scale)
            }
            Card::Get => {
                Self::draw_get(colors, renderer, node, rect, heading.title, selected, scale)
            }
            Card::Method => Self::draw_method_card(colors, renderer, node, rect, selected, scale),
            Card::Standard => Self::draw_standard_card(
                colors,
                renderer,
                &view,
                selected,
                heading,
                &is_connected,
                formulas,
            ),
        }
        before_pins(renderer, rect);
        view.draw_pins(colors, renderer, is_connected, skip_pins);

        // 普通卡片的禁用提示位于引脚上方。
        if card == Card::Standard && !node.enabled {
            draw_zoomed_text(
                renderer,
                Vec2::new(rect.max.x - 58.0 * scale, rect.min.y + 10.0 * scale),
                "禁用",
                colors.palette.muted,
                11.0,
                scale,
                Some(48.0 * scale),
            );
        }
    }

    /// 在静态连线与静态节点卡片之间插入唯一一次共享背景快照（`O(1)` Pass 数，
    /// 无论画布上有 10 个还是 300 个节点均复用同一份模糊金字塔）。
    #[allow(dead_code)]
    pub(crate) fn push_shared_node_backdrop(
        renderer: &mut Renderer<'_>,
        bounds: Rect,
        scale: f32,
    ) -> Option<u32> {
        if scale < 0.45 {
            return None;
        }
        let max_blur = (12.0 * scale).clamp(4.0, 24.0);
        let expanded = Rect::from_min_max(
            bounds.min - Vec2::splat(max_blur),
            bounds.max + Vec2::splat(max_blur),
        );
        renderer.push_backdrop_snapshot(1, expanded, max_blur, false)
    }

    /// 供顶层拖拽抬起态节点、搜索面板或右键菜单使用液态玻璃折射叠加（默认仅少量浮层开启）。
    #[allow(dead_code)]
    pub(crate) fn draw_glass_overlay_surface(
        renderer: &mut Renderer<'_>,
        rect: Rect,
        radius: f32,
        fill: Color32,
        stroke: StrokeStyle,
        shadow: Shadow,
        frost: f32,
    ) {
        let effects = eui::SurfaceEffects::default()
            .with_drop_shadow_show_behind(false)
            .with_backdrop(Some(eui::BackdropEffect::Glass {
                refraction: 0.72,
                depth: 0.46,
                dispersion: 0.58,
                frost: frost.clamp(0.0, 1.0),
                angle_deg: 315.0,
            }));
        renderer.draw_rounded_surface(
            rect,
            radius,
            Some(fill),
            Some(stroke),
            Some(shadow),
            Some(effects),
        );
    }

    /// 返回节点外轮廓圆角半径，供选区描边与按压抬起微反馈共享。
    pub(crate) fn node_corner_radius(node: &BlueprintNode, rect: Rect, scale: f32) -> f32 {
        if Self::is_get(node) {
            rect.height() * 0.5
        } else if Self::constant_width(node.template).is_some() {
            5. * scale
        } else if Self::compact_size(node).is_some() {
            (if Self::is_set(node) { 9.0 } else { 12.0 }) * scale
        } else {
            7.0 * scale
        }
    }

    /// 判断节点是否为带标准标题栏的常规卡片（用于按压抓握时的标题栏高光反馈）。
    pub(crate) fn has_standard_header(node: &BlueprintNode) -> bool {
        !Self::headerless_formula(node) && !Self::is_get(node) && Self::compact_size(node).is_none()
    }

    /// 在静态底图缓存上方绘制单节点选中高亮描边，与各卡片圆角和线宽保持一致。
    pub(crate) fn draw_selection_outline(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        node: &BlueprintNode,
        rect: Rect,
        scale: f32,
    ) {
        let radius = Self::node_corner_radius(node, rect, scale);
        if Self::constant_width(node.template).is_some() {
            Self::constant_glow(colors, renderer, rect, scale);
        }
        renderer.draw_rounded_rect(
            rect,
            radius,
            None,
            Some(StrokeStyle::new(colors.palette.accent, 2.0 * scale)),
        );
    }

    fn draw_standard_card(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        view: &VisibleNode<'_>,
        selected: bool,
        heading: NodeHeader<'_>,
        is_connected: &impl Fn(usize) -> bool,
        formulas: Option<&super::FormulaCache>,
    ) {
        let VisibleNode {
            node,
            position,
            origin,
            scale,
            rect,
            ..
        } = *view;
        let stroke_color = if selected {
            colors.palette.accent
        } else if !node.enabled {
            colors.palette.border
        } else {
            colors.outline()
        };
        let border_width = (if selected { 2.0 } else { 1.2 }) * scale;
        let card_effects = if scale >= 0.45 {
            // Zoom LOD: 正常阅读倍率启用透明挖空外阴影 + 顶部微高光内阴影 + 细微单色噪点；
            // 缩小到鸟瞰倍率 (< 0.45) 时自动退回轻量解析路径，确保大图缩放丝滑。
            let highlight_alpha = if colors.mode == eui::ThemeMode::Light {
                70
            } else {
                26
            };
            let mut effects = eui::SurfaceEffects::default()
                .with_drop_shadow_show_behind(false)
                .with_inner_shadow(Some(eui::InnerShadow {
                    offset: Vec2::new(0.0, 1.0) * scale,
                    spread: 0.0,
                    blur: 3.0 * scale,
                    color: Color32::from_rgba_unmultiplied(255, 255, 255, highlight_alpha),
                }));
            if scale >= 0.75 {
                effects = effects.with_noise(Some(eui::NoiseEffect {
                    mode: eui::NoiseMode::Mono,
                    size: 1.5,
                    opacity: if colors.mode == eui::ThemeMode::Light {
                        0.03
                    } else {
                        0.035
                    },
                }));
            }
            Some(effects)
        } else {
            None
        };
        renderer.draw_rounded_surface(
            rect,
            7.0 * scale,
            Some(if node.enabled {
                colors.palette.surface
            } else {
                colors.palette.field
            }),
            Some(StrokeStyle::new(stroke_color, border_width)),
            Some(Shadow {
                offset: Vec2::new(0.0, 3.0) * scale,
                spread: 0.0,
                blur: 6.0 * scale,
                color: colors.shadow(90),
            }),
            card_effects,
        );

        if !Self::headerless_formula(node) {
            Self::draw_standard_header(colors, renderer, view, heading, border_width);
        }

        if node.template == NodeTemplate::PrintString
            && !Self::PRINT_ADVANCED.clone().any(is_connected)
        {
            Self::draw_print_toggle(colors, renderer, rect, scale, node);
        }
        let label = match &node.property {
            blueprint_editor::NodeProperty::Text(source) => {
                std::borrow::Cow::Borrowed(source.as_str())
            }
            _ => std::borrow::Cow::Owned(node.property.display_value()),
        };
        Self::draw_value_label(
            colors,
            renderer,
            node,
            position,
            origin,
            scale,
            &label,
            is_connected,
            formulas,
        );

        Self::draw_flow_add_pin_button(colors, renderer, node, position, origin, scale);
    }

    fn draw_standard_header(
        colors: CanvasColors,
        renderer: &mut Renderer<'_>,
        view: &VisibleNode<'_>,
        heading: NodeHeader<'_>,
        border_width: f32,
    ) {
        let VisibleNode {
            node, rect, scale, ..
        } = *view;
        let header = Rect::from_min_max(
            rect.min,
            Vec2::new(rect.max.x, rect.min.y + HEADER_HEIGHT * scale),
        );
        Self::draw_header_fill(
            renderer,
            header,
            7.0 * scale,
            border_width,
            colors.header(node.template, node.enabled),
        );

        let icon_slot = if let Some(icon) = heading
            .icon
            .cloned()
            .or_else(|| default_header_icon(node.template))
        {
            let min = rect.min + Vec2::new(11.0, 7.0) * scale;
            renderer.draw_icon(
                &icon,
                Rect::from_min_max(min, min + Vec2::new(16.0, 16.0) * scale),
                if node.enabled {
                    colors.palette.text
                } else {
                    colors.palette.muted
                },
            );
            22.0 * scale
        } else {
            0.0
        };
        draw_zoomed_text(
            renderer,
            Vec2::new(
                rect.min.x + 13.0 * scale + icon_slot,
                rect.min.y + 6.0 * scale,
            ),
            heading.title.unwrap_or_else(|| {
                if let blueprint_editor::NodeProperty::HostCall(call) = &node.property
                    && let Some(op) = call.operation
                    && (op.is_legacy_effect_audio()
                        || (op.is_effect_audio()
                            && (node.title.is_empty()
                                || node.title == node.template.title()
                                || node.title == op.identifier())))
                {
                    return crate::blueprint_surface::host_operation_label(op);
                }
                &node.title
            }),
            if node.enabled {
                colors.palette.text
            } else {
                colors.palette.muted
            },
            14.5,
            scale,
            Some((rect.width() - 26.0 * scale - icon_slot).max(0.0)),
        );
    }

    pub(super) fn draw_header_fill(
        renderer: &mut Renderer,
        header: Rect,
        radius: f32,
        border_width: f32,
        color: Color32,
    ) {
        // EUI 描边以轮廓为中心，填充边缘贴合描边的内沿。
        let inset = border_width * 0.5;
        let inner = Rect::from_min_max(
            header.min + Vec2::splat(inset),
            header.max - Vec2::new(inset, 0.0),
        );
        if inner.width() > 0.0 && inner.height() > 0.0 {
            let radius = (radius - inset).max(0.0);
            renderer.draw_rounded_rect(inner, radius, Some(color), None);
            // 用同宽的色块展平底角，避免缓存网格携带额外的局部裁剪。
            if inner.height() >= 2.0 * radius {
                let bottom =
                    Rect::from_min_max(Vec2::new(inner.min.x, inner.max.y - radius), inner.max);
                renderer.draw_rect(bottom, Some(color), None);
            }
        }
    }
}
