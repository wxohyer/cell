use super::*;
use blueprint_editor::{PinType, author_commands::ConnectedBinding};

impl View {
    /// None means a normal canvas drop. The exact hit endpoint wins over the release position.
    pub(super) fn drop_on_pin(
        &self,
        drop: &BlueprintVariableDrop,
    ) -> Option<Result<(), &'static str>> {
        let document = self.state.borrow().author.document.clone()?;
        let CanvasGeometry { origin, scale, .. } = drop.geometry;
        let (id, index) = self.hit_pin(&document, drop.point, origin, scale)?;
        let node = document.node(id)?;
        let pin = node.pin(index)?;
        let get = pin.direction == PinDirection::Input;
        if pin.data_type == PinType::Flow {
            return Some(Err("请把变量拖到数据引脚，执行引脚不能直接接收变量"));
        }
        if !self.state.borrow().can_create_connected() || !self.editable(drop.context) {
            return Some(Err("当前画布无法创建并连接变量节点"));
        }
        if get
            && document
                .connections
                .iter()
                .any(|e| e.to_node == id && e.to_pin == index)
        {
            return Some(Err("此输入已有连线。请先断开原连线，再拖入变量"));
        }
        if matches!(
            (drop.mode, get),
            (BlueprintVariableDropMode::Get, false) | (BlueprintVariableDropMode::Set, true)
        ) {
            return Some(Err(
                "输入引脚需要 Get，输出引脚需要 Set。松开修饰键可自动选择",
            ));
        }
        let Some(choice) = self
            .state
            .borrow()
            .variable_choices(
                "",
                Some((pin.direction, pin.data_type)),
                Some(&drop.variable),
            )
            .pop()
        else {
            return Some(Err("变量与引脚类型不兼容，或变量已不在当前作用域"));
        };
        let Some(endpoint) = node.pin_id(index) else {
            return Some(Err("引脚已变化，请重新拖入变量"));
        };
        let template = choice.template;
        let anchor = (self.pin_position(node, index, origin, scale) - origin) / scale;
        let desired = anchor + Vec2::new(if get { -88. } else { 88. }, 0.)
            - BlueprintPaint::variable_data_offset(template);
        let position = self.free_node_position(&document, desired, template);
        let mut state = self.state.borrow_mut();
        state.edits.push(BlueprintEditAction {
            context: drop.context,
            kind: BlueprintEditKind::CreateConnected {
                template,
                node: id,
                pin: endpoint,
                position,
                binding: ConnectedBinding::Variable(choice.reference),
            },
        });
        if !get {
            state
                .ui_feedback
                .push("已选择 Set，请连接执行引脚以写入变量".into());
        }
        Some(Ok(()))
    }
}
