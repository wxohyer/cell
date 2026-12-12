//! Input chips share the existing canvas editor. Only confirmed text creates a literal.
use super::*;
use blueprint_editor::{NodeProperty, NodeTemplate, PinType};

impl View {
    pub(super) fn input_chip(
        &self,
        document: &BlueprintEditor,
        node: &BlueprintNode,
        index: usize,
        origin: Vec2,
        scale: f32,
    ) -> Option<Rect> {
        let pin = node.pin(index)?;
        if pin.direction != PinDirection::Input
            || !matches!(pin.data_type, PinType::Number | PinType::Integer)
            || self.hidden_pin(node, index)
            || document
                .connections
                .iter()
                .any(|e| e.to_node == node.id && e.to_pin == index)
        {
            return None;
        }
        let state = self.state.borrow();
        if state.read_only || state.busy || state.author.context.is_none() {
            return None;
        }
        let (x, width) = if node.template == NodeTemplate::PrintString && pin.id == "duration" {
            (node.size.x - 84., 68.)
        } else if BlueprintPaint::compact_size(node).is_some() && state.can_create_connected() {
            if BlueprintPaint::is_set(node) {
                (82., 66.)
            } else if node.title == node.template.title() {
                (15., 28.)
            } else {
                return None;
            }
        } else {
            return None;
        };
        let at = self.pin_position(node, index, origin, scale);
        Some(Rect::from_min_max(
            at + Vec2::new(x, -9.) * scale,
            at + Vec2::new(x + width, 9.) * scale,
        ))
    }

    pub(super) fn draw_input_chips(
        &self,
        renderer: &mut Renderer,
        document: &BlueprintEditor,
        state: &State,
        origin: Vec2,
        scale: f32,
    ) {
        let Some(id) = self.hover.hovered_node.or(state.selection.selected) else {
            return;
        };
        let Some(order) = document.nodes.iter().position(|n| n.id == id) else {
            return;
        };
        let node = &document.nodes[order];
        if self.inline_editor.field.is_some()
            || !crate::organization_view::node_visible(document, state.org.group_scope, id)
            || (node.template != NodeTemplate::PrintString
                && BlueprintPaint::compact_size(node).is_none())
        {
            return;
        }
        for i in 0..node.pin_count() {
            let Some(rect) = self.input_chip(document, node, i, origin, scale) else {
                continue;
            };
            if document.nodes[order + 1..]
                .iter()
                .any(|other| rects_overlap(rect, self.node_rect(other, origin, scale)))
            {
                continue;
            }
            renderer.draw_rounded_rect(
                rect,
                4. * scale,
                Some(Color32::from_rgb(16, 22, 29)),
                Some(stroke(Color32::from_rgb(75, 99, 119), scale)),
            );
            let NodeProperty::PrintString(settings) = &node.property else {
                let center = (rect.min + rect.max) * 0.5;
                for dx in [-4., 0., 4.] {
                    renderer.draw_circle(
                        center + Vec2::new(dx * scale, 0.),
                        1.05 * scale,
                        Some(Color32::from_rgb(158, 188, 210)),
                        None,
                    );
                }
                continue;
            };
            let value = settings.duration.to_string();
            crate::blueprint_paint::draw_zoomed_text(
                renderer,
                rect.min + Vec2::new(7., 1.) * scale,
                &value,
                Color32::from_rgb(180, 205, 224),
                11.,
                scale,
                Some(rect.width() - 10. * scale),
            );
        }
    }

    pub(super) fn begin_numeric_input(
        &mut self,
        node: &BlueprintNode,
        index: usize,
        context: BlueprintEditContext,
        anchor: Rect,
        ctx: &mut EventContext<'_>,
    ) {
        let mut lease = FieldLease {
            node: node.id,
            context,
            field: Field::Value,
        };
        if let NodeProperty::PrintString(settings) = &node.property {
            lease.field = Field::PrintDuration;
            self.begin_field_at(lease, settings.duration.to_string(), anchor, ctx);
        } else if let Some(pin) = node.pin_id(index) {
            self.activate_field(lease, String::new(), anchor);
            self.inline_editor.literal_pin = Some(pin);
            self.inline_editor
                .field_input
                .set_placeholder("输入数值，回车创建常量");
            self.arrange_field();
            ctx.request_layout();
            ctx.request_focus_for(self.inline_editor.field_input.id());
        }
    }

    pub(super) fn literal_template(
        &self,
        lease: FieldLease,
        pin: BlueprintPinId,
        value: &str,
    ) -> Option<NodeTemplate> {
        let state = self.state.borrow();
        let node = state.author.document.as_ref()?.node(lease.node)?;
        match node.pin(node.pin_index(pin)?)?.data_type {
            PinType::Integer if value.trim().parse::<i64>().is_ok() => Some(NodeTemplate::Integer),
            PinType::Number if value.trim().parse::<f64>().is_ok_and(f64::is_finite) => {
                Some(NodeTemplate::Float)
            }
            _ => None,
        }
    }

    pub(super) fn literal_edit(
        &self,
        lease: FieldLease,
        pin: BlueprintPinId,
        value: &str,
    ) -> Result<BlueprintEditKind, String> {
        let state = self.state.borrow();
        let missing = || "输入引脚已变化".to_string();
        let document = state.author.document.as_ref().ok_or_else(missing)?;
        let node = document.node(lease.node).ok_or_else(missing)?;
        let index = node.pin_index(pin).ok_or_else(missing)?;
        if !state.can_create_connected()
            || document
                .connections
                .iter()
                .any(|e| e.to_node == node.id && e.to_pin == index)
        {
            return Err(missing());
        }
        let value = value.trim();
        let template = self
            .literal_template(lease, pin, value)
            .ok_or("请输入有效数值")?;
        let [w, h] = template.default_size_array();
        let mut position =
            node.position + Vec2::new(-w - 48., if index == 0 { -h - 4. } else { 12. });
        // 跳过已有节点占用的纵向区间，两个输入生成的常量也不会互相叠放。
        let mut spans: Vec<_> = document
            .nodes
            .iter()
            .filter(|n| {
                n.position.x < position.x + w + 12. && n.position.x + n.size.x > position.x - 12.
            })
            .map(|n| (n.position.y, n.position.y + n.size.y))
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (top, bottom) in spans {
            if position.y + h + 12. > top && position.y < bottom + 12. {
                position.y = bottom + 12.;
            }
        }
        Ok(BlueprintEditKind::CreateConnected {
            template,
            node: node.id,
            pin,
            position,
            binding: blueprint_editor::author_commands::ConnectedBinding::Literal(value.to_owned()),
        })
    }
}
