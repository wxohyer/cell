//! Canvas geometry snapshots, transient gesture states, and inline field helpers.

use super::contains;
use crate::blueprint_actions::BlueprintEditContext;
use blueprint_editor::inspector_schema::{Field, FieldEditorKind};
use blueprint_editor::{BlueprintEditor, NodeId};
use eui::WidgetId;
use math::{Rect, Vec2};

/// 最近实际绘制的画布来源和相机，作为新手势捕获的屏幕基线。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct PaintedCanvas {
    pub(super) context: Option<BlueprintEditContext>,
    pub(super) widget: WidgetId,
    pub(super) bounds: Rect,
    pub(super) origin: Vec2,
    pub(super) scale: f32,
}

/// 绑定作者上下文与展示租约的画布边界、原点和缩放快照。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CanvasGeometry {
    pub widget: WidgetId,
    pub bounds: Rect,
    pub origin: Vec2,
    pub scale: f32,
    pub context: BlueprintEditContext,
    pub lease: u64,
}

impl CanvasGeometry {
    /// Center the compact GetBinding capsule on the hierarchy drop.
    pub fn binding_drop_origin(self, point: Vec2, label: &str) -> Option<Vec2> {
        self.screen_to_document(point).map(|point| {
            crate::blueprint_paint::BlueprintPaint::variable_drop_origin(
                blueprint_editor::NodeTemplate::GetBinding,
                label,
                point,
            )
        })
    }

    pub fn screen_to_document(self, point: Vec2) -> Option<Vec2> {
        (self.bounds.width() > 0.
            && self.bounds.height() > 0.
            && contains(self.bounds, point)
            && self.scale.is_finite()
            && self.scale > 0.)
            .then(|| (point - self.origin) / self.scale)
            .filter(|p| p.x.is_finite() && p.y.is_finite())
    }
}

/// 释放反馈仅用于展示，不拥有或重复执行 Command。
#[derive(Clone, Copy)]
pub(super) struct ReleasedFusion {
    pub(super) context: BlueprintEditContext,
    pub(super) node: NodeId,
    pub(super) pin: blueprint_editor::BlueprintPinId,
    pub(super) pointer: Vec2,
    pub(super) endpoint: Vec2,
    pub(super) origin: Vec2,
    pub(super) scale: f32,
    pub(super) bounds: Rect,
    pub(super) elapsed: f32,
    pub(super) data_type: blueprint_editor::PinType,
    pub(super) target_type: blueprint_editor::PinType,
    pub(super) edge: (
        NodeId,
        blueprint_editor::BlueprintPinId,
        NodeId,
        blueprint_editor::BlueprintPinId,
    ),
    pub(super) fixed: Vec2,
    pub(super) output_drag: bool,
}

impl ReleasedFusion {
    pub(super) const MERGE: f32 = 0.22;
    pub(super) const HOLD: f32 = 0.06;
    pub(super) const FADE: f32 = 0.08;

    pub(super) fn matches_edge(
        self,
        document: &BlueprintEditor,
        connection: &blueprint_editor::BlueprintConnection,
    ) -> bool {
        connection.from_node == self.edge.0
            && connection.to_node == self.edge.2
            && document
                .node(connection.from_node)
                .and_then(|n| n.pin_id(connection.from_pin))
                == Some(self.edge.1)
            && document
                .node(connection.to_node)
                .and_then(|n| n.pin_id(connection.to_pin))
                == Some(self.edge.3)
    }

    pub(super) fn wire_ends(self) -> (Vec2, Vec2) {
        if self.output_drag {
            (self.fixed, self.position())
        } else {
            (self.position(), self.fixed)
        }
    }

    pub(super) fn position(self) -> Vec2 {
        let t = (self.elapsed / Self::MERGE).clamp(0., 1.);
        self.pointer.lerp(self.endpoint, 1. - (1. - t).powi(3))
    }

    pub(super) fn opacity(self) -> f32 {
        1. - ((self.elapsed - Self::MERGE - Self::HOLD) / Self::FADE).clamp(0., 1.)
    }
}

/// 双击近引脚连线删除时的 0.5s 收回动画（最后 0.2s 叠加淡出，纯展示效果，不持有或重放作者命令）。
#[derive(Clone)]
pub(super) struct RetractingWire {
    pub(super) context: BlueprintEditContext,
    /// 删除瞬间的可见连线折线集合（屏幕坐标，起点为输出引脚，终点为输入引脚）。
    pub(super) paths: Vec<Vec<Vec2>>,
    pub(super) data_type: blueprint_editor::PinType,
    pub(super) origin: Vec2,
    pub(super) scale: f32,
    pub(super) bounds: Rect,
    /// `true` 表示从输出端（起点）收回到输入端（终点）；`false` 表示从输入端（终点）收回到输出端（起点）。
    pub(super) retract_from_start: bool,
    pub(super) elapsed: f32,
}

impl RetractingWire {
    pub(super) const DURATION: f32 = 0.5;
    pub(super) const FADE_DURATION: f32 = 0.2;

    pub(super) fn progress(&self) -> f32 {
        let t = (self.elapsed / Self::DURATION).clamp(0.0, 1.0);
        // 二次缓出：双击瞬间立刻响应并顺滑缩回对侧引脚。
        1.0 - (1.0 - t).powi(2)
    }

    pub(super) fn opacity(&self) -> f32 {
        let fade_start = (Self::DURATION - Self::FADE_DURATION).max(0.0);
        if self.elapsed <= fade_start {
            1.0
        } else {
            (1.0 - (self.elapsed - fade_start) / Self::FADE_DURATION).clamp(0.0, 1.0)
        }
    }

    /// 按当前收回进度沿折线弧长裁剪，返回仍需绘制的剩余连线段。
    pub(super) fn retracted_paths(&self) -> Vec<Vec<Vec2>> {
        let progress = self.progress();
        self.paths
            .iter()
            .filter_map(|path| {
                let trimmed = trim_polyline_by_fraction(path, progress, self.retract_from_start);
                (trimmed.len() >= 2).then_some(trimmed)
            })
            .collect()
    }
}

/// 沿折线弧长按比例 `progress`（0.0 ~ 1.0）从起点或终点向另一端裁剪。
fn trim_polyline_by_fraction(points: &[Vec2], progress: f32, from_start: bool) -> Vec<Vec2> {
    if points.len() < 2 || !progress.is_finite() || progress >= 1.0 {
        return Vec::new();
    }
    if progress <= 0.0 {
        return points.to_vec();
    }
    let mut total_len = 0.0_f32;
    for pair in points.windows(2) {
        total_len += pair[0].distance(pair[1]);
    }
    if total_len <= 0.001 {
        return Vec::new();
    }
    if from_start {
        let cut = total_len * progress;
        let mut acc = 0.0_f32;
        for i in 0..points.len() - 1 {
            let a = points[i];
            let b = points[i + 1];
            let seg = a.distance(b);
            if acc + seg >= cut {
                let frac = if seg > 0.0001 {
                    ((cut - acc) / seg).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                let mut out = Vec::with_capacity(points.len() - i);
                out.push(a.lerp(b, frac));
                out.extend_from_slice(&points[i + 1..]);
                return out;
            }
            acc += seg;
        }
        Vec::new()
    } else {
        let keep = total_len * (1.0 - progress);
        let mut acc = 0.0_f32;
        let mut out = Vec::with_capacity(points.len());
        out.push(points[0]);
        for i in 0..points.len() - 1 {
            let a = points[i];
            let b = points[i + 1];
            let seg = a.distance(b);
            if acc + seg >= keep {
                let frac = if seg > 0.0001 {
                    ((keep - acc) / seg).clamp(0.0, 1.0)
                } else {
                    0.0
                };
                out.push(a.lerp(b, frac));
                return out;
            }
            acc += seg;
            out.push(b);
        }
        out
    }
}

/// 值点击在释放时判定，使快速第二次按下仍可转为拖动。
#[derive(Clone, Copy, Debug)]
pub(super) struct NodeValueClick {
    pub(super) input: Option<usize>,
    pub(super) anchor: Rect,
    pub(super) activate: bool,
}

#[derive(Clone, Debug)]
pub(super) enum Gesture {
    BooleanSwitch {
        context: BlueprintEditContext,
        node: NodeId,
        track: Rect,
        start: Vec2,
        dragged: bool,
    },
    Node {
        duplicate: bool,
        context: BlueprintEditContext,
        node: NodeId,
        start: Vec2,
        position: Vec2,
        others: std::collections::BTreeMap<NodeId, Vec2>,
        pointer: Vec2,
        origin: Vec2,
        scale: f32,
        dragging: bool,
        value_click: Option<NodeValueClick>,
    },
    Wire {
        transfer: Option<super::wire_gestures::Transfer>,
        context: BlueprintEditContext,
        node: NodeId,
        pin: usize,
        pointer: Vec2,
        origin: Vec2,
        scale: f32,
    },
    Disconnect {
        context: BlueprintEditContext,
        node: NodeId,
        pin: usize,
    },
    SpawnNode {
        template: blueprint_editor::NodeTemplate,
        context: BlueprintEditContext,
        start: Vec2,
        position: Vec2,
        dragged: bool,
    },
    DisconnectWire {
        context: BlueprintEditContext,
        node: NodeId,
        pin: usize,
    },
}

impl Gesture {
    pub(super) fn context(&self) -> BlueprintEditContext {
        match self {
            Self::Node { context, .. }
            | Self::BooleanSwitch { context, .. }
            | Self::Wire { context, .. }
            | Self::Disconnect { context, .. }
            | Self::DisconnectWire { context, .. }
            | Self::SpawnNode { context, .. } => *context,
        }
    }
}

/// 单个行内属性编辑冻结的图、节点和字段身份。
#[derive(Clone, Copy)]
pub(super) struct FieldLease {
    pub(super) context: BlueprintEditContext,
    pub(super) node: NodeId,
    pub(super) field: Field,
}

pub(super) fn field_editor_label(kind: FieldEditorKind) -> &'static str {
    match kind {
        FieldEditorKind::Text => "文本",
        FieldEditorKind::Integer => "整数",
        FieldEditorKind::Decimal => "浮点数",
        FieldEditorKind::NumericList => "数值列表",
        FieldEditorKind::Color => "颜色 RGBA",
        FieldEditorKind::Choice => "选择",
        FieldEditorKind::Boolean => "布尔值",
        FieldEditorKind::Reference => "声明引用",
        FieldEditorKind::ReadOnly => "只读",
        FieldEditorKind::AuthorValue => "结构化值",
        FieldEditorKind::Action => "操作",
    }
}

pub(super) fn sanitize_field_text(kind: FieldEditorKind, source: &str) -> String {
    match kind {
        FieldEditorKind::Action
        | FieldEditorKind::ReadOnly
        | FieldEditorKind::Reference
        | FieldEditorKind::AuthorValue => String::new(),
        FieldEditorKind::Text | FieldEditorKind::Choice | FieldEditorKind::Boolean => {
            source.to_owned()
        }
        FieldEditorKind::Integer => source
            .chars()
            .enumerate()
            .filter(|(index, character)| {
                character.is_ascii_digit() || *index == 0 && *character == '-'
            })
            .map(|(_, character)| character)
            .collect(),
        FieldEditorKind::Decimal => {
            let mut decimal = false;
            source
                .chars()
                .enumerate()
                .filter(|(index, character)| {
                    if *character == '.' && !decimal {
                        decimal = true;
                        true
                    } else {
                        character.is_ascii_digit() || *index == 0 && *character == '-'
                    }
                })
                .map(|(_, character)| character)
                .collect()
        }
        FieldEditorKind::NumericList | FieldEditorKind::Color => source
            .chars()
            .filter(|character| {
                character.is_ascii_digit()
                    || matches!(character, '-' | '+' | '.' | ',' | ' ' | '\t')
            })
            .collect(),
    }
}
