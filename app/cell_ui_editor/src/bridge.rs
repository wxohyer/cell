//! Stable integration boundary between authored EUI metadata and Cell Blueprint.

use std::collections::VecDeque;

use blueprint::{ExecutionContext, Value};

use crate::NodeId;

#[derive(Clone, Debug, PartialEq)]
pub enum UiBridgeEvent {
    Command {
        widget: NodeId,
        name: String,
    },
    BindingChanged {
        widget: NodeId,
        path: String,
        value: Value,
    },
}

/// Queues UI events independently from a concrete Blueprint graph.
///
/// Hosts may drain the queue themselves or forward it into an
/// [`ExecutionContext`]. Command events use the `ui.command.<name>` namespace;
/// binding changes use `ui.binding.<path>`.
#[derive(Default)]
pub struct BlueprintUiBridge {
    pending: VecDeque<UiBridgeEvent>,
}

impl BlueprintUiBridge {
    pub fn emit_command(&mut self, widget: NodeId, name: impl Into<String>) {
        self.pending.push_back(UiBridgeEvent::Command {
            widget,
            name: name.into(),
        });
    }

    pub fn emit_binding_changed(&mut self, widget: NodeId, path: impl Into<String>, value: Value) {
        self.pending.push_back(UiBridgeEvent::BindingChanged {
            widget,
            path: path.into(),
            value,
        });
    }

    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn drain(&mut self) -> impl Iterator<Item = UiBridgeEvent> + '_ {
        self.pending.drain(..)
    }

    pub fn flush_into(&mut self, context: &mut ExecutionContext) -> usize {
        let mut count = 0;
        for event in self.pending.drain(..) {
            match event {
                UiBridgeEvent::Command { widget, name } => {
                    context.push_event(
                        format!("ui.command.{name}"),
                        Value::Name(widget.to_string()),
                    );
                }
                UiBridgeEvent::BindingChanged {
                    widget,
                    path,
                    value,
                } => {
                    context.push_event(format!("ui.binding.{path}"), value.clone());
                    context
                        .inputs
                        .insert(format!("ui.widget.{}.{}", widget.0, path), value);
                }
            }
            count += 1;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_commands_and_bindings_to_blueprint_context() {
        let mut bridge = BlueprintUiBridge::default();
        bridge.emit_command(NodeId(7), "save");
        bridge.emit_binding_changed(NodeId(9), "profile.name", Value::Text("Ada".into()));
        let mut context = ExecutionContext::default();
        assert_eq!(bridge.flush_into(&mut context), 2);
        assert_eq!(
            context.event_inbox.get("ui.command.save"),
            Some(&Value::Name("7".into()))
        );
        assert_eq!(
            context.event_inbox.get("ui.binding.profile.name"),
            Some(&Value::Text("Ada".into()))
        );
    }
}
