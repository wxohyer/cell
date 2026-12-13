//! Auxiliary projection models, transient leases, paint cache, and pin hover tracking
//! for the Blueprint canvas surface.

use super::{CanvasGeometry, State};
use crate::blueprint_actions::{BlueprintEditAction, BlueprintEditContext};
use crate::blueprint_debug::BlueprintDebugContext;
use crate::blueprint_surface::wire_feedback::{WirePreview, presented_edges};
use blueprint_editor::inspector_schema::Field;
use blueprint_editor::{BlueprintEditKind, BlueprintEditor, BlueprintNode, BlueprintPinId, NodeId};
use cell_graphics::UiMesh;
use eui::WidgetId;
use math::{Rect, Vec2};

/// 已完成校验的弱引用备忘，不是活动作者/来源租约；最后一个文档关闭时仍释放不可变来源。
pub(super) struct InspectorValidation {
    pub(super) context: BlueprintEditContext,
    pub(super) definition: std::sync::Weak<blueprint_editor::BlueprintDefinition>,
    pub(super) host_specs: Vec<blueprint::HostOperationSpec>,
    pub(super) bindings: Option<blueprint_editor::inspector_schema::LibraryBindingContext>,
}

/// 只读执行意图，不进入作者编辑队列。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EventOnceRequest {
    pub context: BlueprintEditContext,
    pub node: NodeId,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetGetterOperation {
    Value,
    Text,
}

/// UI 控件引用节点的获取值/文本请求，携带原作者上下文及画布租约。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WidgetGetterRequest {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub operation: WidgetGetterOperation,
    pub geometry: CanvasGeometry,
}

/// 一次事件菜单打开时的请求、几何和菜单项身份，防止迟到选择复用新上下文。
#[derive(Clone, Copy)]
pub(super) struct EventOnceMenuLease {
    pub(super) request: EventOnceRequest,
    pub(super) geometry: CanvasGeometry,
    pub(super) menu: WidgetId,
    pub(super) item: eui::MenuItemId,
    pub(super) get_value: Option<eui::MenuItemId>,
    pub(super) get_text: Option<eui::MenuItemId>,
}

/// 只读节点调试菜单的来源、标记代际与屏幕几何租约。
#[derive(Clone, Copy)]
pub(super) struct DebugMenuLease {
    pub(super) context: BlueprintDebugContext,
    pub(super) node: NodeId,
    pub(super) epoch: u64,
    pub(super) menu: WidgetId,
    pub(super) toggle_or_remove: eui::MenuItemId,
    pub(super) enabled: Option<(eui::MenuItemId, bool)>,
    pub(super) remove: bool,
    pub(super) bounds: Rect,
    pub(super) origin: Vec2,
    pub(super) scale: f32,
}

impl DebugMenuLease {
    pub(super) fn valid(self, state: &State) -> bool {
        self.epoch == state.debug_surface.debug.epoch
            && state.debug_surface.debug.accepts(self.context, self.node)
            && state.author.document.as_ref().is_some_and(|document| {
                crate::organization_view::node_visible(document, state.org.group_scope, self.node)
            })
    }
}

impl EventOnceMenuLease {
    pub(super) fn valid(self, state: &State) -> bool {
        state.author.context == Some(self.request.context)
            && !state.busy
            && state.viewport.geometry == Some(self.geometry)
            && state.author.document.as_ref().is_some_and(|document| {
                document.node(self.request.node).is_some_and(|node| {
                    node.template == blueprint_editor::NodeTemplate::BeginPlay
                        || (node.template == blueprint_editor::NodeTemplate::GetBinding
                            && state.widget_refs.widget_reference_context == Some(self.request.context)
                            && state.widget_refs.widget_reference_capabilities.contains_key(&node.id))
                })
            })
    }
}

/// 属性面板只读投影，包含目标节点、字段、待处理反馈、可编辑能力与选项。
#[derive(Clone)]
pub struct BlueprintInspectorSnapshot {
    pub context: BlueprintEditContext,
    pub node: NodeId,
    pub fields: Vec<blueprint_editor::inspector_schema::FieldSpec>,
    pub pending: Option<(Field, String)>,
    /// 普通属性的确认能力，包括节点宽高。
    pub editable: bool,
    /// X/Y 的确认能力。
    pub position_editable: bool,
    /// 绑定版本、图和节点的不透明选择键；值保持类型化直到 Command 规划。
    pub choices: Vec<(Field, Vec<BlueprintInspectorChoice>)>,
}

/// 将不透明选择键与标签关联到真实类型化语义值的属性选项。
#[derive(Clone, Debug)]
pub struct BlueprintInspectorChoice {
    pub key: String,
    pub label: String,
    pub value: cell_semantics::SemanticValue,
}

pub(super) fn library_field_has_override(node: &BlueprintNode, field: Field) -> bool {
    let blueprint_editor::NodeProperty::LibraryCall(call) = &node.property else {
        return false;
    };
    match field {
        Field::LibraryContext => call.context_target.is_some(),
        Field::LibraryInput(port) => call.input_overrides.contains_key(&port),
        Field::LibraryParameter(parameter) => call.parameter_overrides.contains_key(&parameter),
        _ => false,
    }
}

/// 仅冻结展示；手势捕获与作者图相互独立。
#[derive(Clone)]
pub(super) struct PendingMove {
    pub(super) context: BlueprintEditContext,
    pub(super) node: NodeId,
    pub(super) position: Vec2,
    pub(super) others: std::collections::BTreeMap<NodeId, Vec2>,
    pub(super) accepted: bool,
}

impl PendingMove {
    pub(super) fn from_kind(
        context: BlueprintEditContext,
        kind: &BlueprintEditKind,
    ) -> Option<Self> {
        let (node, position, others) = match kind {
            BlueprintEditKind::Move { node, position } => (*node, *position, Default::default()),
            BlueprintEditKind::MoveMany { positions } => {
                let &(node, position) = positions.first()?;
                (node, position, positions.iter().skip(1).copied().collect())
            }
            _ => return None,
        };
        Some(Self {
            context,
            node,
            position,
            others,
            accepted: false,
        })
    }

    pub(super) fn matches(&self, action: &BlueprintEditAction) -> bool {
        self.context == action.context
            && match &action.kind {
                BlueprintEditKind::Move { node, position } => {
                    self.others.is_empty() && self.node == *node && self.position == *position
                }
                BlueprintEditKind::MoveMany { positions } => {
                    positions.len() == self.others.len() + 1
                        && positions.first() == Some(&(self.node, self.position))
                        && positions
                            .iter()
                            .skip(1)
                            .all(|(id, p)| self.others.get(id) == Some(p))
                }
                _ => false,
            }
    }

    pub(super) fn position_for(&self, id: NodeId) -> Option<Vec2> {
        if id == self.node {
            Some(self.position)
        } else {
            self.others.get(&id).copied()
        }
    }
}

pub(super) fn node_move_kind(
    node: NodeId,
    position: Vec2,
    others: std::collections::BTreeMap<NodeId, Vec2>,
) -> BlueprintEditKind {
    if others.is_empty() {
        BlueprintEditKind::Move { node, position }
    } else {
        BlueprintEditKind::MoveMany {
            positions: std::iter::once((node, position)).chain(others).collect(),
        }
    }
}

/// 某节点由草稿表示时捕获的静态画布切片，不含作者数据；展示基线变化即丢弃。
#[derive(Clone, PartialEq)]
pub(super) struct CanvasPaintCacheKey {
    pub(super) document: usize,
    pub(super) epoch: u64,
    pub(super) bounds: Rect,
    pub(super) origin: Vec2,
    pub(super) scale: f32,
    pub(super) selected: Option<NodeId>,
    pub(super) moving: Vec<NodeId>,
}

/// 移动节点前后静态节点和连线 Mesh 的可丢弃缓存及命中计数。
#[derive(Default)]
pub(super) struct CanvasPaintCache {
    pub(super) key: Option<CanvasPaintCacheKey>,
    pub(super) static_wires: UiMesh,
    pub(super) nodes_before_moving: UiMesh,
    pub(super) nodes_after_moving: UiMesh,
    #[cfg(test)]
    pub(super) rebuilds: u64,
    #[cfg(test)]
    pub(super) hits: u64,
}

/// 当前指针附近的连线目标及其距离、位置、数据类型和兼容性展示结果。
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct WireCandidate {
    pub contour: crate::blueprint_paint::Contact,
    pub(super) node: NodeId,
    pub(super) pin: usize,
    pub(super) position: Vec2,
    pub(super) distance: f32,
    pub(super) data_type: blueprint_editor::PinType,
    pub(super) compatible: bool,
}

pub(super) type PinEndpoint = (NodeId, BlueprintPinId);

#[derive(Default)]
pub(super) struct PinHover {
    pub(super) target: Option<PinEndpoint>,
    pub(super) sampled_target: Option<PinEndpoint>,
    pub(super) tracks: Vec<(PinEndpoint, eui::InteractionMotion)>,
}

impl PinHover {
    pub(super) fn needs_frame(&self) -> bool {
        self.target != self.sampled_target
            || self.tracks.iter().any(|(_, motion)| motion.is_active())
    }

    pub(super) fn update(&mut self, delta: f32, theme: eui::MotionTheme) -> bool {
        let theme = eui::MotionTheme {
            hover_out: theme.hover_in,
            ..theme
        };
        self.sampled_target = self.target;
        if let Some(target) = self.target
            && !self.tracks.iter().any(|(pin, _)| *pin == target)
        {
            self.tracks
                .push((target, eui::InteractionMotion::default()));
        }
        let mut changed = false;
        self.tracks.retain_mut(|(pin, motion)| {
            let active = Some(*pin) == self.target;
            if theme.enabled && !theme.reduced_motion {
                changed |= motion.update(active, false, false, delta, theme);
            } else {
                let before = motion.hover();
                motion.snap_to(active, false, false);
                changed |= before != motion.hover();
            }
            active || motion.hover() > 0.
        });
        changed
    }

    pub(super) fn strength(&self, node: &BlueprintNode, pin: usize) -> f32 {
        node.pin_id(pin)
            .and_then(|id| self.tracks.iter().find(|(pin, _)| *pin == (node.id, id)))
            .map_or(0., |(_, motion)| motion.hover())
    }

    pub(super) fn is_visible(&self) -> bool {
        self.tracks.iter().any(|(_, motion)| motion.hover() > 0.)
    }

    pub(super) fn has_connected_wire(
        &self,
        document: &BlueprintEditor,
        preview: Option<WirePreview>,
    ) -> bool {
        self.tracks.iter().any(|((node, pin), motion)| {
            motion.hover() > 0.
                && document
                    .node(*node)
                    .and_then(|node| node.pin_index(*pin))
                    .is_some_and(|index| {
                        presented_edges(document, preview)
                            .any(|edge| edge_touches_pin(&edge, (*node, index)))
                    })
        })
    }
}

pub(super) fn edge_touches_pin(
    edge: &blueprint_editor::BlueprintConnection,
    pin: (NodeId, usize),
) -> bool {
    (edge.from_node, edge.from_pin) == pin || (edge.to_node, edge.to_pin) == pin
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum WirePaint {
    Base,
    PinHover,
}

/// 原点无关的缩放后节点空间索引缓存键；平移、选区与悬停变化均不会使其失效。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct NodeSpatialKey {
    pub(super) scale_bits: u32,
    pub(super) group_scope: Option<blueprint_editor::PresentationId>,
    pub(super) variable_titles: Option<usize>,
    pub(super) print_effects_override: bool,
    pub(super) expanded_print_revision: u64,
}

/// 节点命中与引脚遮挡检测的持久化空间索引缓存（存储 `origin = Vec2::ZERO` 下的缩放矩形）。
#[derive(Default)]
pub(super) struct NodeSpatialCache {
    pub(super) document: Option<std::sync::Weak<BlueprintEditor>>,
    pub(super) key: Option<NodeSpatialKey>,
    pub(super) visible_indices: Vec<usize>,
    pub(super) index: Option<crate::spatial_index::CanvasSpatialIndex>,
    #[cfg(test)]
    pub(super) rebuilds: u64,
    #[cfg(test)]
    pub(super) hits: u64,
}

impl NodeSpatialCache {
    pub(super) fn prepare<F>(
        &mut self,
        document: &std::sync::Arc<BlueprintEditor>,
        key: NodeSpatialKey,
        build: F,
    ) where
        F: FnOnce() -> (Vec<usize>, Vec<Rect>),
    {
        let weak = std::sync::Arc::downgrade(document);
        if self
            .document
            .as_ref()
            .is_some_and(|cached| std::sync::Weak::ptr_eq(cached, &weak))
            && self.key == Some(key)
            && self.index.is_some()
        {
            #[cfg(test)]
            {
                self.hits += 1;
            }
            return;
        }
        let (visible_indices, rects) = build();
        self.document = Some(weak);
        self.visible_indices = visible_indices;
        self.index = Some(crate::spatial_index::CanvasSpatialIndex::build(rects));
        self.key = Some(key);
        #[cfg(test)]
        {
            self.rebuilds += 1;
        }
    }

    pub(super) fn hit_test_topmost(&self, local_point: Vec2) -> Option<usize> {
        let hit = self.index.as_ref()?.hit_test_topmost(local_point)?;
        self.visible_indices.get(hit).copied()
    }

    pub(super) fn query_rect(&self, local_rect: Rect) -> Vec<usize> {
        let Some(index) = self.index.as_ref() else {
            return Vec::new();
        };
        index
            .query_rect(local_rect)
            .into_iter()
            .filter_map(|hit| self.visible_indices.get(hit).copied())
            .collect()
    }
}
