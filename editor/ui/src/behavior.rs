//! UI-owned targets and event capabilities for the shared embedded author definition.
use crate::{UiNodeId, layout_document::LayoutDocument};
use blueprint_definition::{EmbeddedBehavior, EventParameterSpec, PinType};
use blueprint_editor::behavior::BehaviorHost;
use cell_project::{ProjectCommandError, ProjectDomainAssetReference, ProjectErrorCode};
use cell_semantics::{SemanticRef, SemanticValue};
use db::AssetId;
use eui::UiActionKind;
use std::collections::BTreeMap;

/// Domain-owned, closed host event vocabulary. Supported payloads are checked
/// against each real WidgetDescriptor below; this is not a free-form bridge list.
pub const UI_HOST_EVENTS: [&str; 6] = [
    "ui.mount",
    "ui.unmount",
    "ui.activate",
    "ui.value_changed",
    "ui.submitted",
    "plot.viewport_changed",
];

pub type UiBehaviorResource = ProjectDomainAssetReference;
pub type UiEmbeddedBehavior = EmbeddedBehavior<UiBehaviorResource, UiBehaviorTarget>;

/// Read-only lookup shared by author presentation and event navigation.
pub fn event_handler_graph(
    document: &LayoutDocument,
    host_event: &str,
    target: Option<UiNodeId>,
) -> Option<blueprint_editor::GraphTarget> {
    event_handler_entry(document, host_event, target).map(|entry| entry.0)
}

/// Exact event entry within a shared event canvas; navigation is read-only.
pub fn event_handler_entry(
    document: &LayoutDocument,
    host_event: &str,
    target: Option<UiNodeId>,
) -> Option<(blueprint_editor::GraphTarget, blueprint_editor::NodeId)> {
    let attachment = document.attachment.as_ref()?;
    let (definition, slot) = (attachment.inline_definition()?, &attachment.slot);
    entry_from_parts(definition, slot, host_event, target)
}
pub fn event_handler_entry_resolved(
    document: &LayoutDocument,
    definition: &blueprint_editor::BlueprintDefinition,
    host_event: &str,
    target: Option<UiNodeId>,
) -> Option<(blueprint_editor::GraphTarget, blueprint_editor::NodeId)> {
    let attachment = document.attachment.as_ref()?;
    if attachment.source.definition_id() != definition.id {
        return None;
    }
    entry_from_parts(definition, &attachment.slot, host_event, target)
}
fn entry_from_parts(
    definition: &blueprint_editor::BlueprintDefinition,
    slot: &blueprint_editor::BehaviorSlot<UiBehaviorResource, UiBehaviorTarget>,
    host_event: &str,
    target: Option<UiNodeId>,
) -> Option<(blueprint_editor::GraphTarget, blueprint_editor::NodeId)> {
    let handler = definition.handlers.iter().find(|handler| {
        handler.host_event == host_event
            && match (handler.target, target) {
                (None, None) => true,
                (Some(binding), Some(node)) => slot
                    .targets
                    .get(&binding)
                    .is_some_and(|target| target.node() == node),
                _ => false,
            }
            && definition
                .graphs
                .iter()
                .any(|graph| graph.id == handler.graph)
    })?;
    Some((
        blueprint_editor::GraphTarget::Definition {
            definition: definition.id,
            graph: handler.graph,
        },
        handler.entry,
    ))
}

/// Existing same-event entries exposed as stable relative identities; the Host
/// supplies the actual authorized owner asset when constructing a complete Ref.
pub fn event_reuse_paths(
    document: &LayoutDocument,
    host_event: &str,
    target: Option<UiNodeId>,
) -> Vec<(
    String,
    cell_semantics::SemanticPath,
    Option<cell_semantics::SemanticPath>,
)> {
    let Some(definition) = document
        .attachment
        .as_ref()
        .and_then(|a| a.inline_definition())
    else {
        return Vec::new();
    };
    let target = target.map(|node| UiBehaviorTarget::Widget { node });
    let Ok(specs) = (UiBehaviorHost {
        asset: None,
        document,
    })
    .event_schema(host_event, target.as_ref()) else {
        return Vec::new();
    };
    let compatible = |event: &blueprint_definition::EventDeclaration| {
        event.parameters.len() == specs.len()
            && event
                .parameters
                .iter()
                .zip(&specs)
                .all(|(port, spec)| port.name == spec.name && port.data_type == spec.data_type)
    };
    let mut candidates: Vec<_> = definition
        .handlers
        .iter()
        .filter(|h| {
            h.host_event == host_event
                && definition
                    .events
                    .iter()
                    .find(|e| e.id == h.event)
                    .is_some_and(compatible)
        })
        .map(|h| {
            (
                definition
                    .events
                    .iter()
                    .find(|e| e.id == h.event)
                    .map(|e| e.name.clone())
                    .unwrap_or_else(|| host_event.into()),
                cell_semantics::SemanticPath::new(format!(
                    "behavior/{}/handlers/{}",
                    definition.id, h.id
                ))
                .unwrap(),
                None,
            )
        })
        .collect();
    if let Some(graph) = definition.main_event_graph {
        for event in definition.events.iter().filter(|event| {
            event.host_event.as_deref() == Some(host_event)
                && compatible(event)
                && !definition
                    .handlers
                    .iter()
                    .any(|handler| handler.event == event.id)
        }) {
            if let Some(entry) = event.entry {
                candidates.push((
                    format!("{} · 未绑定", event.name),
                    cell_semantics::SemanticPath::new(
                        blueprint_editor::GraphTarget::Definition {
                            definition: definition.id,
                            graph,
                        }
                        .node_path(entry),
                    )
                    .unwrap(),
                    Some(
                        cell_semantics::SemanticPath::new(format!(
                            "behavior/{}/events/{}",
                            definition.id, event.id
                        ))
                        .unwrap(),
                    ),
                ));
            }
        }
    }
    candidates
}
pub use cell_ui::UiBehaviorTarget;

/// Capabilities of builtin values captured by the runtime UI driver.
pub fn widget_getter_supported(
    node: &crate::layout_document::UiLayoutNode,
    operation: blueprint_definition::HostOperation,
) -> bool {
    if (node.tag == "MathFormula" && !cfg!(feature = "math-formula"))
        || node.resource_instance.is_some()
        || (node.tag == "TextInput"
            && node.attributes.get("password").is_some_and(|v| {
                matches!(v.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes")
            }))
    {
        return false;
    }
    match operation {
        blueprint_definition::HostOperation::UiPlotGetViewport => node.tag == "Plot",
        blueprint_definition::HostOperation::UiGetText => matches!(
            node.tag.as_str(),
            "Label" | "Button" | "TextInput" | "Checkbox" | "MathFormula"
        ),
        blueprint_definition::HostOperation::UiGetValue => matches!(
            node.tag.as_str(),
            "Label"
                | "MathFormula"
                | "Button"
                | "TextInput"
                | "Checkbox"
                | "Switch"
                | "Slider"
                | "InputNumber"
                | "ProgressBar"
        ),
        _ => false,
    }
}

fn widget_event_payload_type(tag: &str) -> Option<PinType> {
    match tag {
        "TextInput" => Some(PinType::String),
        "Slider" | "InputNumber" | "ProgressBar" => Some(PinType::Number),
        "Checkbox" | "Switch" => Some(PinType::Boolean),
        _ => None,
    }
}

pub(crate) struct UiBehaviorHost<'a> {
    pub asset: Option<AssetId>,
    pub document: &'a LayoutDocument,
}
fn invalid(message: impl Into<String>) -> ProjectCommandError {
    ProjectCommandError::new(ProjectErrorCode::InvalidRequest, message)
}
impl BehaviorHost<UiBehaviorResource, UiBehaviorTarget> for UiBehaviorHost<'_> {
    fn validate_local_query(
        &self,
        target: &UiBehaviorTarget,
        operation: blueprint_definition::HostOperation,
    ) -> Result<(), ProjectCommandError> {
        self.validate_local(target)?;
        if !widget_getter_supported(&self.document.nodes[&target.node()], operation) {
            return Err(invalid(
                "selected widget does not expose this readable value",
            ));
        }
        Ok(())
    }
    fn local_object_kind(
        &self,
        target: &UiBehaviorTarget,
    ) -> Result<blueprint_definition::ObjectKind, ProjectCommandError> {
        self.validate_local(target)?;
        if self.document.nodes[&target.node()]
            .resource_instance
            .is_some()
        {
            return Err(invalid(
                "resource instance anchor is not a private builtin Widget target",
            ));
        }
        Ok(blueprint_definition::ObjectKind::UiWidget)
    }
    fn local_from_reference(
        &self,
        reference: &SemanticRef,
    ) -> Result<UiBehaviorTarget, ProjectCommandError> {
        let asset = self
            .asset
            .ok_or_else(|| invalid("UI target resolution requires the owning asset"))?;
        let node = crate::project_adapter::reference_widget(reference)?;
        if *reference != crate::project_adapter::widget_ref(asset, node) {
            return Err(invalid(
                "UI behavior target must be a full reference into the owning asset",
            ));
        }
        let target = UiBehaviorTarget::Widget { node };
        self.validate_local(&target)?;
        // A full Widget Ref does not confer access to a resource instance's private tree.
        self.local_object_kind(&target)?;
        Ok(target)
    }
    fn local_matches_reference(
        &self,
        local: &UiBehaviorTarget,
        reference: &SemanticRef,
    ) -> Result<bool, ProjectCommandError> {
        Ok(self.local_from_reference(reference)? == *local)
    }
    fn event_schema(
        &self,
        event: &str,
        target: Option<&UiBehaviorTarget>,
    ) -> Result<Vec<EventParameterSpec>, ProjectCommandError> {
        if matches!(event, "ui.mount" | "ui.unmount") && target.is_none() {
            return Ok(Vec::new());
        }
        let target =
            target.ok_or_else(|| invalid("UI control events require an explicit widget target"))?;
        self.validate_local(target)?;
        let node = &self.document.nodes[&target.node()];
        if event == "plot.viewport_changed" {
            if node.tag != "Plot" {
                return Err(invalid("Plot event requires Plot target"));
            }
            return Ok(plot_event_parameters());
        }
        let registry = cell_ui_eui::author_registry();
        let descriptor = registry
            .descriptor(&node.tag)
            .ok_or_else(|| invalid("UI event target widget is not registered"))?;
        let action = match event {
            "ui.activate" => UiActionKind::Activated,
            "ui.value_changed" => UiActionKind::ValueChanged,
            "ui.submitted" => UiActionKind::Submitted,
            _ => return Err(invalid("UI host event is unsupported")),
        };
        if !descriptor.actions.contains(&action) {
            return Err(invalid("UI widget does not declare this event capability"));
        }
        if action == UiActionKind::Activated {
            return Ok(Vec::new());
        }
        let data_type = widget_event_payload_type(&node.tag)
            .ok_or_else(|| invalid("UI event payload schema is unsupported for this widget"))?;
        Ok(vec![EventParameterSpec {
            name: "value".into(),
            data_type,
        }])
    }
    fn validate_unbound_event(
        &self,
        event: &str,
        parameters: &[blueprint_definition::PortDeclaration],
    ) -> Result<(), ProjectCommandError> {
        if event == "plot.viewport_changed" {
            let expected = plot_event_parameters();
            if parameters.len() == expected.len()
                && parameters
                    .iter()
                    .zip(expected)
                    .all(|(a, b)| a.name == b.name && a.data_type == b.data_type)
            {
                return Ok(());
            }
            return Err(invalid("invalid Plot event schema"));
        }
        // The deleted control no longer has a descriptor. Validate the closed
        // union of real builtin event shapes, never a free-form event signature.
        let action = match event {
            "ui.activate" => UiActionKind::Activated,
            "ui.value_changed" => UiActionKind::ValueChanged,
            "ui.submitted" => UiActionKind::Submitted,
            _ => return Err(invalid("unbound UI host event name is unsupported")),
        };
        let valid = cell_ui_eui::author_registry()
            .descriptors()
            .iter()
            .any(|descriptor| {
                descriptor.actions.contains(&action)
                    && if action == UiActionKind::Activated {
                        parameters.is_empty()
                    } else {
                        parameters.len() == 1
                            && parameters[0].name == "value"
                            && widget_event_payload_type(&descriptor.tag)
                                == Some(parameters[0].data_type)
                    }
            });
        if !valid {
            return Err(invalid(
                "unbound UI host event has an unsupported name or parameter schema",
            ));
        }
        Ok(())
    }
    fn is_ui_resource_binding(
        &self,
        _: blueprint_editor::BindingId,
        resource: Option<&UiBehaviorResource>,
    ) -> bool {
        resource.is_some_and(|resource| matches!(&resource.expected_kind, Some(db::AssetKind::Custom(kind)) if kind == "ui"))
    }
    fn resource_from_value(
        &self,
        value: &SemanticValue,
    ) -> Result<UiBehaviorResource, ProjectCommandError> {
        blueprint_editor::behavior::parse_resource_reference(value)
    }
    fn validate_resource(&self, reference: &UiBehaviorResource) -> Result<(), ProjectCommandError> {
        if reference
            .expected_kind
            .as_ref()
            .is_some_and(|kind| matches!(kind, db::AssetKind::Custom(name) if name.is_empty()))
        {
            return Err(invalid("UI resource binding kind must not be empty"));
        }
        Ok(())
    }
    fn validate_local(&self, target: &UiBehaviorTarget) -> Result<(), ProjectCommandError> {
        if !self.document.nodes.contains_key(&target.node()) {
            return Err(invalid(
                "UI behavior mapping references a deleted or foreign widget; clear or rebind the mapping",
            ));
        }
        Ok(())
    }
}

/// Discoverable host capabilities, with the same validator used by commands.
pub fn event_capabilities(document: &LayoutDocument, target: Option<UiNodeId>) -> SemanticValue {
    let host = UiBehaviorHost {
        asset: None,
        document,
    };
    // TextInput's actual builtin uses the declared boolean attribute (not CSS or
    // text contents). Keep the author String ports intact for old handlers, while
    // advertising that protected value events have no safe runtime bridge yet.
    let registry = cell_ui_eui::author_registry();
    let protected = target
        .and_then(|id| document.nodes.get(&id))
        .is_some_and(|node| {
            node.tag == "TextInput"
                && registry.descriptor(&node.tag).is_some_and(|descriptor| {
                    descriptor.properties.iter().any(|name| name == "password")
                })
                && node.attributes.get("password").is_some_and(|flag| {
                    matches!(
                        flag.trim().to_ascii_lowercase().as_str(),
                        "true" | "1" | "yes"
                    )
                })
        });
    let target = target.map(|node| UiBehaviorTarget::Widget { node });
    SemanticValue::List(
        UI_HOST_EVENTS
            .iter()
            .filter_map(|event| {
                let parameters = host.event_schema(event, target.as_ref()).ok()?;
                let runtime_supported =
                    !(protected && matches!(*event, "ui.value_changed" | "ui.submitted"));
                Some(SemanticValue::Object(BTreeMap::from([
                    (
                        "behavior.host_event".parse().unwrap(),
                        SemanticValue::Text((*event).into()),
                    ),
                    (
                        "behavior.requires_target".parse().unwrap(),
                        SemanticValue::Bool(target.is_some()),
                    ),
                    (
                        "behavior.runtime_supported".parse().unwrap(),
                        SemanticValue::Bool(runtime_supported),
                    ),
                    (
                        "behavior.runtime_note".parse().unwrap(),
                        SemanticValue::Text(if runtime_supported {
                            String::new()
                        } else {
                            "密码值事件的安全宿主尚未接通，不向蓝图传递受保护值".into()
                        }),
                    ),
                    (
                        "behavior.inputs".parse().unwrap(),
                        SemanticValue::List(
                            parameters
                                .into_iter()
                                .map(|parameter| {
                                    SemanticValue::Object(BTreeMap::from([
                                        (
                                            "behavior.name".parse().unwrap(),
                                            SemanticValue::Text(parameter.name),
                                        ),
                                        (
                                            "behavior.type".parse().unwrap(),
                                            SemanticValue::Text(
                                                blueprint_editor::behavior::data_type_name(
                                                    parameter.data_type,
                                                )
                                                .into(),
                                            ),
                                        ),
                                    ]))
                                })
                                .collect(),
                        ),
                    ),
                ])))
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests;

/// Exact UI Resource imports for the read-only Blueprint Inspector projection.
/// The owner must retain the original project/asset/author revision lease.
pub fn library_binding_context(
    document: &crate::layout_document::LayoutDocument,
) -> blueprint_editor::inspector_schema::LibraryBindingContext {
    let public_ui_imports = document.attachment.as_ref().and_then(|attachment| attachment.inline_definition().map(|definition| (attachment, definition)))
        .map(|(attachment, definition)| definition.imports.iter().filter(|import|
            attachment.slot.resources.get(&import.binding).is_some_and(|resource|
                matches!(&resource.expected_kind, Some(db::AssetKind::Custom(kind)) if kind == "ui")))
            .map(|import| import.id).collect()).unwrap_or_default();
    let bindings = document
        .attachment
        .as_ref()
        .and_then(|attachment| {
            attachment
                .inline_definition()
                .map(|definition| (attachment, definition))
        })
        .map(|(attachment, definition)| {
            definition
                .bindings
                .iter()
                .filter(|binding| {
                    binding.kind == blueprint_definition::BindingKind::LocalTarget
                        && attachment
                            .slot
                            .targets
                            .get(&binding.id)
                            .map_or(true, |target| {
                                document
                                    .nodes
                                    .get(&target.node())
                                    .is_some_and(|node| node.resource_instance.is_none())
                            })
                })
                .map(|binding| (binding.id, blueprint_definition::ObjectKind::UiWidget))
                .collect()
        })
        .unwrap_or_default();
    blueprint_editor::inspector_schema::LibraryBindingContext {
        host_kind: blueprint_editor::LibraryHostKind::Ui,
        bindings,
        public_ui_imports,
    }
}

fn plot_event_parameters() -> Vec<EventParameterSpec> {
    [
        ("x_min", PinType::Number),
        ("x_max", PinType::Number),
        ("y_min", PinType::Number),
        ("y_max", PinType::Number),
        ("revision", PinType::Integer),
        ("reason", PinType::Name),
        ("interaction", PinType::Integer),
    ]
    .into_iter()
    .map(|(name, data_type)| EventParameterSpec {
        name: name.into(),
        data_type,
    })
    .collect()
}
