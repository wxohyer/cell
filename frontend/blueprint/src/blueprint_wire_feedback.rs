//! 唯一的身份绑定待处理连线意图；它是绘制投影，不是作者图。
use super::*;
use blueprint_editor::{BlueprintConnection, PinType};

/// 索引只针对本次绘制保留的作者快照解析。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WirePreview {
    Connect(BlueprintConnection),
    Disconnect {
        node: NodeId,
        pin: usize,
        direction: PinDirection,
    },
}
impl WirePreview {
    pub(super) fn resolve(
        document: &BlueprintEditor,
        kind: &BlueprintEditKind,
        definition: Option<&blueprint_editor::BlueprintDefinition>,
    ) -> Option<Self> {
        match *kind {
            BlueprintEditKind::Connect {
                from_node,
                from_pin,
                to_node,
                to_pin,
            } => {
                let from = document.node(from_node)?;
                let to = document.node(to_node)?;
                let fp = from.pin_index(from_pin)?;
                let tp = to.pin_index(to_pin)?;
                let a = from.pin(fp)?;
                let b = to.pin(tp)?;
                (from_node != to_node
                    && a.direction == PinDirection::Output
                    && b.direction == PinDirection::Input
                    && pin_types_compatible(definition, b.data_type, a.data_type))
                .then_some(Self::Connect(BlueprintConnection {
                    from_node,
                    from_pin: fp,
                    to_node,
                    to_pin: tp,
                    data_type: a.data_type,
                }))
            }
            BlueprintEditKind::Disconnect { node, pin } => {
                let owner = document.node(node)?;
                let pin = owner.pin_index(pin)?;
                Some(Self::Disconnect {
                    node,
                    pin,
                    direction: owner.pin(pin)?.direction,
                })
            }
            _ => None,
        }
    }
    pub(crate) fn hides(self, edge: &BlueprintConnection) -> bool {
        match self {
            // 采用与作者 reducer 相同的执行流/数据流替换规则。
            Self::Connect(new) => edge.is_replaced_by(&new),
            Self::Disconnect {
                node,
                pin,
                direction: PinDirection::Input,
            } => edge.to_node == node && edge.to_pin == pin,
            Self::Disconnect {
                node,
                pin,
                direction: PinDirection::Output,
            } => edge.from_node == node && edge.from_pin == pin,
        }
    }
    pub(crate) fn added(self) -> Option<BlueprintConnection> {
        match self {
            Self::Connect(edge) => Some(edge),
            Self::Disconnect { .. } => None,
        }
    }
}
/// 带来源的库类型兼容规则归 Definition；缺少已授权声明元数据时，不能仅凭 TypeId 相同推断兼容。
pub(super) fn pin_types_compatible(
    definition: Option<&blueprint_editor::BlueprintDefinition>,
    target: PinType,
    source: PinType,
) -> bool {
    if let Some(definition) = definition {
        return definition.pin_types_compatible(target, source);
    }
    if matches!(
        target,
        PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
    ) || matches!(
        source,
        PinType::LibraryType { .. } | PinType::ImportedLibraryType { .. }
    ) {
        return false;
    }
    target.accepts(source)
}
/// 缓存绘制、回退绘制及已连接 Pin 标记共用此规则。
pub(crate) fn presented_edges(
    document: &BlueprintEditor,
    preview: Option<WirePreview>,
) -> impl Iterator<Item = BlueprintConnection> + '_ {
    document
        .connections
        .iter()
        .copied()
        .filter(move |e| !preview.is_some_and(|p| p.hides(e)))
        .chain(preview.and_then(WirePreview::added))
}

/// 唯一待处理连线意图的展示覆盖，保留冻结上下文及接受状态直到结果匹配。
pub(super) struct PendingWire {
    pub context: BlueprintEditContext,
    pub kind: BlueprintEditKind,
    pub accepted: bool,
}
impl PendingWire {
    fn matches(&self, action: &BlueprintEditAction) -> bool {
        self.context == action.context && self.kind == action.kind
    }
}
impl State {
    pub(super) fn stage_wire(&mut self, context: BlueprintEditContext, kind: &BlueprintEditKind) {
        if self.pending.pending_wire.is_none()
            && self.author.context == Some(context)
            && !self.read_only
            && !self.busy
            && self
                .author
                .document
                .as_ref()
                .and_then(|d| {
                    WirePreview::resolve(
                        d,
                        kind,
                        self.inspector
                            .inspector_metadata
                            .as_ref()
                            .map(|metadata| metadata.definition.as_ref()),
                    )
                })
                .is_some()
        {
            self.pending.pending_wire = Some(PendingWire {
                context,
                kind: kind.clone(),
                accepted: false,
            });
            self.epoch = self.epoch.wrapping_add(1);
        }
    }
    pub(super) fn wire_submission_result(&mut self, action: &BlueprintEditAction, accepted: bool) {
        // 键盘与菜单断开操作和指针确认使用同一反馈路径。
        if accepted && self.pending.pending_wire.is_none() {
            self.stage_wire(action.context, &action.kind);
        }
        if self
            .pending
            .pending_wire
            .as_ref()
            .is_some_and(|p| p.matches(action))
        {
            if accepted {
                self.pending.pending_wire.as_mut().unwrap().accepted = true;
            } else {
                self.pending.pending_wire = None;
                self.epoch = self.epoch.wrapping_add(1);
            }
        }
    }
}
impl View {
    pub(super) fn wire_preview(&self, document: &BlueprintEditor) -> Option<WirePreview> {
        if let Some(pending) = &self.state.borrow().pending.pending_wire {
            let state = self.state.borrow();
            return WirePreview::resolve(
                document,
                &pending.kind,
                state
                    .inspector
                    .inspector_metadata
                    .as_ref()
                    .map(|metadata| metadata.definition.as_ref()),
            );
        }
        // 按下反馈可逆，不能发布作者编辑；既有捕获手势仍核验所属来源、选择、几何及释放目标。
        match self.interaction.gesture.as_ref()? {
            Gesture::Wire {
                transfer:
                    Some(wire_gestures::Transfer {
                        endpoint: (node, pin),
                        ..
                    }),
                ..
            }
            | Gesture::Disconnect { node, pin, .. }
            | Gesture::DisconnectWire { node, pin, .. }
                if self.gesture_at_presented_bounds() =>
            {
                Some(WirePreview::Disconnect {
                    node: *node,
                    pin: *pin,
                    direction: document.node(*node)?.pin(*pin)?.direction,
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
#[path = "blueprint_wire_feedback_tests.rs"]
mod tests;
