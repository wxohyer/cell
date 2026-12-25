//! Non-blocking semantic lints computed during validate/publish without altering
//! the fixed-schema scalar `PublicationReport` embedded in `.cellapp` outputs.

use std::collections::BTreeSet;

use blueprint_editor::{BlueprintDefinition, NodeProperty, NodeTemplate};
use db::AssetKind;
use serde::Serialize;

use crate::compile::CompiledRunInput;

/// One non-blocking semantic warning reported alongside `validate` / `publish`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct SemanticLintIssue {
    pub severity: &'static str,
    pub code: &'static str,
    pub asset: db::AssetId,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    pub message: String,
}

fn inline_definition<R>(
    attachment: &blueprint_editor::BehaviorAttachment<R, cell_ui::UiBehaviorTarget>,
) -> Option<&BlueprintDefinition> {
    match &attachment.source {
        blueprint_editor::BehaviorSource::Inline { definition } => Some(definition),
        blueprint_editor::BehaviorSource::Shared { .. } => None,
    }
}

/// Inspects the compiled frozen closure and emits non-blocking author-facing warnings.
pub fn lint_compiled_input(compiled: &CompiledRunInput) -> Vec<SemanticLintIssue> {
    let mut issues = Vec::new();
    for (key, asset) in &compiled.frozen.assets {
        match &asset.kind {
            AssetKind::Custom(name) if name == "ui" => {
                let adapter = ui_editor::UiProjectAdapter::new();
                let Ok(doc) = adapter.decode_layout(&asset.bytes) else {
                    continue;
                };
                let curve_targets: BTreeSet<_> = doc.plot_curves.iter().map(|c| c.target).collect();
                let def = doc.attachment.as_ref().and_then(inline_definition);
                let handler_targets: BTreeSet<_> = doc
                    .attachment
                    .as_ref()
                    .zip(def)
                    .map(|(att, def)| {
                        def.handlers
                            .iter()
                            .filter_map(|h| h.target)
                            .filter_map(|binding_id| att.slot.targets.get(&binding_id))
                            .map(|t| t.node())
                            .collect()
                    })
                    .unwrap_or_default();
                let has_plot_ops = def.is_some_and(|def| {
                    def.graphs.iter().any(|g| {
                        g.data.nodes.iter().any(|n| {
                            matches!(n.template, NodeTemplate::HostCommand)
                                && n.title.contains("plot")
                        })
                    })
                });
                for (node_id, node) in &doc.nodes {
                    let target_label = if node.name.is_empty() {
                        node_id.to_string()
                    } else {
                        format!("{} ({node_id})", node.name)
                    };
                    if node.tag == "Plot" && !curve_targets.contains(node_id) && !has_plot_ops {
                        issues.push(SemanticLintIssue {
                            severity: "warning",
                            code: "plot_without_curves",
                            asset: key.asset,
                            target: Some(node_id.to_string()),
                            message: format!("Plot `{target_label}` has no bound curves"),
                        });
                    } else if node.tag == "Slider" && !handler_targets.contains(node_id) {
                        issues.push(SemanticLintIssue {
                            severity: "warning",
                            code: "slider_without_handler",
                            asset: key.asset,
                            target: Some(node_id.to_string()),
                            message: format!(
                                "Slider `{target_label}` has no attached event handler"
                            ),
                        });
                    }
                }
                if let Some(def) = def {
                    collect_unconnected_nodes(key.asset, def, &mut issues);
                    collect_unbound_symbol_nodes(key.asset, def, &mut issues);
                    collect_empty_event_handlers(key.asset, def, &mut issues);
                }
            }
            AssetKind::Blueprint => {
                if let Ok(doc) = blueprint_editor::decode_program(&asset.bytes) {
                    if let blueprint_editor::BehaviorSource::Inline { definition } =
                        &doc.attachment.source
                    {
                        collect_unconnected_nodes(key.asset, definition, &mut issues);
                        collect_unbound_symbol_nodes(key.asset, definition, &mut issues);
                        collect_empty_event_handlers(key.asset, definition, &mut issues);
                    }
                }
            }
            _ => {}
        }
    }
    issues
}

fn collect_unconnected_nodes(
    asset: db::AssetId,
    definition: &BlueprintDefinition,
    issues: &mut Vec<SemanticLintIssue>,
) {
    for graph in &definition.graphs {
        let mut connected = BTreeSet::new();
        for conn in &graph.data.connections {
            connected.insert(conn.from_node);
            connected.insert(conn.to_node);
        }
        let isolated: Vec<String> = graph
            .data
            .nodes
            .iter()
            .filter(|node| !connected.contains(&node.id) && !node.template.is_event_entry())
            .map(|node| node.id.to_string())
            .collect();
        if !isolated.is_empty() {
            let preview = if isolated.len() > 8 {
                format!(
                    "{} (+{} more)",
                    isolated[..8].join(", "),
                    isolated.len() - 8
                )
            } else {
                isolated.join(", ")
            };
            issues.push(SemanticLintIssue {
                severity: "warning",
                code: "unconnected_blueprint_nodes",
                asset,
                target: Some(graph.id.to_string()),
                message: format!(
                    "Graph `{}` has {} unconnected node(s): {preview}",
                    graph.name,
                    isolated.len()
                ),
            });
        }
    }
}

fn collect_unbound_symbol_nodes(
    asset: db::AssetId,
    definition: &BlueprintDefinition,
    issues: &mut Vec<SemanticLintIssue>,
) {
    for graph in &definition.graphs {
        let mut unbound: Vec<String> = Vec::new();
        for node in &graph.data.nodes {
            let missing_symbol = matches!(
                (node.template, &node.property),
                (
                    NodeTemplate::GetVariable | NodeTemplate::SetVariable,
                    NodeProperty::Variable(None)
                ) | (
                    NodeTemplate::GetLocal | NodeTemplate::SetLocal,
                    NodeProperty::Local(None)
                ) | (
                    NodeTemplate::CallFunction | NodeTemplate::CallTask,
                    NodeProperty::Export(None)
                )
            );
            if missing_symbol {
                unbound.push(format!("{} ({:?})", node.id, node.template));
            }
        }
        if !unbound.is_empty() {
            let preview = if unbound.len() > 8 {
                format!("{} (+{} more)", unbound[..8].join(", "), unbound.len() - 8)
            } else {
                unbound.join(", ")
            };
            issues.push(SemanticLintIssue {
                severity: "warning",
                code: "unbound_blueprint_symbol",
                asset,
                target: Some(graph.id.to_string()),
                message: format!(
                    "Graph `{}` has {} node(s) missing a bound symbol: {preview}",
                    graph.name,
                    unbound.len()
                ),
            });
        }
    }
}

fn collect_empty_event_handlers(
    asset: db::AssetId,
    definition: &BlueprintDefinition,
    issues: &mut Vec<SemanticLintIssue>,
) {
    for handler in &definition.handlers {
        let Some(graph) = definition.graphs.iter().find(|g| g.id == handler.graph) else {
            continue;
        };
        let has_outgoing = graph
            .data
            .connections
            .iter()
            .any(|conn| conn.from_node == handler.entry);
        if !has_outgoing {
            issues.push(SemanticLintIssue {
                severity: "warning",
                code: "empty_event_handler",
                asset,
                target: Some(handler.id.to_string()),
                message: format!(
                    "Event handler `{}` ({}) has no outgoing connections from entry node {}",
                    handler.host_event, handler.id, handler.entry
                ),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    #[test]
    fn collect_unconnected_nodes_flags_isolated_non_entry_nodes() {
        let mut def = BlueprintDefinition::new(SystemIdGenerator.generate());
        let asset: db::AssetId = SystemIdGenerator.generate();
        let mut data = blueprint_editor::GraphData::default();
        let entry =
            blueprint_editor::NodeData::new(SystemIdGenerator.generate(), NodeTemplate::BeginPlay);
        let isolated =
            blueprint_editor::NodeData::new(SystemIdGenerator.generate(), NodeTemplate::Add);
        let isolated_id = isolated.id;
        data.push_node(entry, [0.0, 0.0]);
        data.push_node(isolated, [200.0, 0.0]);
        def.graphs.push(blueprint_editor::GraphDefinition {
            locals: Vec::new(),
            id: SystemIdGenerator.generate(),
            name: "Main".into(),
            data,
        });

        let mut issues = Vec::new();
        collect_unconnected_nodes(asset, &def, &mut issues);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].severity, "warning");
        assert_eq!(issues[0].code, "unconnected_blueprint_nodes");
        assert!(issues[0].message.contains(&isolated_id.to_string()));
    }

    #[test]
    fn collect_unbound_symbol_nodes_flags_missing_variable_local_or_export() {
        let mut def = BlueprintDefinition::new(SystemIdGenerator.generate());
        let asset: db::AssetId = SystemIdGenerator.generate();
        let mut data = blueprint_editor::GraphData::default();
        let unbound_var = blueprint_editor::NodeData::new(
            SystemIdGenerator.generate(),
            NodeTemplate::GetVariable,
        );
        let unbound_local =
            blueprint_editor::NodeData::new(SystemIdGenerator.generate(), NodeTemplate::SetLocal);
        let unbound_id = unbound_var.id;
        data.push_node(unbound_var, [0.0, 0.0]);
        data.push_node(unbound_local, [200.0, 0.0]);
        def.graphs.push(blueprint_editor::GraphDefinition {
            locals: Vec::new(),
            id: SystemIdGenerator.generate(),
            name: "Main".into(),
            data,
        });

        let mut issues = Vec::new();
        collect_unbound_symbol_nodes(asset, &def, &mut issues);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].severity, "warning");
        assert_eq!(issues[0].code, "unbound_blueprint_symbol");
        assert!(issues[0].message.contains(&unbound_id.to_string()));
    }

    #[test]
    fn collect_empty_event_handlers_flags_handler_with_no_outgoing_edges() {
        let mut def = BlueprintDefinition::new(SystemIdGenerator.generate());
        let asset: db::AssetId = SystemIdGenerator.generate();
        let graph_id = SystemIdGenerator.generate();
        let entry =
            blueprint_editor::NodeData::new(SystemIdGenerator.generate(), NodeTemplate::BeginPlay);
        let entry_id = entry.id;
        let mut data = blueprint_editor::GraphData::default();
        data.push_node(entry, [0.0, 0.0]);
        def.graphs.push(blueprint_editor::GraphDefinition {
            locals: Vec::new(),
            id: graph_id,
            name: "Main".into(),
            data,
        });
        let handler_id = SystemIdGenerator.generate();
        def.handlers.push(blueprint_editor::EventHandlerDeclaration {
            id: handler_id,
            event: SystemIdGenerator.generate(),
            graph: graph_id,
            entry: entry_id,
            target: None,
            host_event: "ui.clicked".into(),
        });

        let mut issues = Vec::new();
        collect_empty_event_handlers(asset, &def, &mut issues);
        assert_eq!(issues.len(), 1);
        assert_eq!(issues[0].severity, "warning");
        assert_eq!(issues[0].code, "empty_event_handler");
        assert_eq!(issues[0].target.as_deref(), Some(handler_id.to_string().as_str()));
        assert!(issues[0].message.contains("ui.clicked"));
    }
}
