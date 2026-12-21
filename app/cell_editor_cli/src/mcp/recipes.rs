//! Authoring quickstart recipes exposed via the `cell://recipes/quickstart` MCP resource.

use cell_editor_protocol::mcp::McpResourceSpec;
use serde_json::{Value, json};

pub(super) const RECIPES_RESOURCE_URI: &str = "cell://recipes/quickstart";

pub(super) fn recipes_resource_spec() -> McpResourceSpec {
    McpResourceSpec {
        uri: RECIPES_RESOURCE_URI.into(),
        name: "Authoring Quickstart Recipes".into(),
        description: Some(
            "Minimal runnable JSON recipes for UI assets, lightweight queries, slider attributes, behavior values, plot curves, transactional event-handler graph wiring, and headless CPU UI preview."
                .into(),
        ),
        mime_type: Some("application/json".into()),
    }
}

pub(super) fn quickstart_recipes_value() -> Value {
    json!({
        "schema_version": 1,
        "summary": "Minimal runnable JSON recipes for common Cell local/session MCP authoring tasks.",
        "recipes": {
            "create_ui_asset": {
                "notes": "Use kind {\"custom\": \"ui\"} (not \"document\"). Prefix command_id with projectcmd:<uuid>. Chain project_revision/document_revision directly from the command.execute reply.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 0,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000001",
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": "project:<uuid>"},
                        "name": "MainUI",
                        "kind": {"custom": "ui"}
                    }
                }
            },
            "lightweight_query": {
                "notes": "Prefer agent.query over document.query/capabilities.discover for node inspection; default projection omits the ~250KB operation schema.",
                "tool": "agent.query",
                "arguments": {
                    "asset": "asset:<uuid>",
                    "query": {
                        "scope": null,
                        "kinds": [],
                        "include_descendants": true,
                        "cursor": null,
                        "limit": 64
                    }
                }
            },
            "slider_attributes": {
                "notes": "All ui.properties_set attribute.<key> entries (including min/max/step/value) MUST use {\"kind\": \"text\", \"value\": \"...\"} or {\"kind\": \"null\"}, never numeric literals.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 1,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000002",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 1,
                            "operation": "ui.properties_set",
                            "arguments": {
                                "ui.node": "node:<uuid>",
                                "ui.updates": {
                                    "attribute.min": {"kind": "text", "value": "-3"},
                                    "attribute.max": {"kind": "text", "value": "3"},
                                    "attribute.step": {"kind": "text", "value": "0.1"},
                                    "attribute.value": {"kind": "text", "value": "1"}
                                }
                            }
                        }
                    }
                }
            },
            "variable_initial_value": {
                "notes": "Behavior initial/default values use namespaced object syntax {\"behavior.kind\": \"number\", \"behavior.value\": 1} (or boolean/string/integer/null).",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 2,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000003",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 2,
                            "operation": "behavior.slot_initial_set",
                            "arguments": {
                                "behavior.slot": "var:<uuid>",
                                "behavior.value": {
                                    "behavior.kind": "number",
                                    "behavior.value": 1.0
                                }
                            }
                        }
                    }
                }
            },
            "plot_curve_with_parameters": {
                "notes": "Deterministic plot curves only sample pure scalar function closures (no GetVariable/SetVariable). Declare dynamic coefficients as function input parameters and map them in ui.plot_curve_create via ui.parameters.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 3,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000004",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 3,
                            "operation": "ui.plot_curve_create",
                            "arguments": {
                                "ui.plot": "node:<plot-uuid>",
                                "ui.function": "func:<uuid>",
                                "ui.input": "x",
                                "ui.output": "y",
                                "ui.parameters": {
                                    "a": "var:<a-uuid>",
                                    "b": "var:<b-uuid>",
                                    "c": "var:<c-uuid>"
                                }
                            }
                        }
                    }
                }
            },
            "event_handler_and_graph_actions": {
                "notes": "Runtime UI data binding (ui.binding_set / bind-property) is disabled in RuntimeUiInstance. For reactive updates, ensure an event handler via behavior.event_handler_ensure, then batch node creation and pin wiring in one transactional behavior.graph_actions call targeting the blueprint.graph ref. Bind existing nodes in behavior.aliases, tag newly created nodes with behavior.alias, and connect pins using {\"behavior.node_alias\": ..., \"behavior.pin_key\": ...}.",
                "tool": "command.execute",
                "arguments": {
                    "expected_revision": 4,
                    "command_id": "projectcmd:00000000-0000-4000-8000-000000000005",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "schema_version": cell_semantics::SEMANTIC_SCHEMA_VERSION,
                            "expected_revision": 4,
                            "target": "<blueprint.graph SemanticRef from agent.query>",
                            "operation": "behavior.graph_actions",
                            "arguments": {
                                "behavior.aliases": [
                                    {
                                        "behavior.alias": "handler",
                                        "behavior.reference": "<event handler blueprint.node SemanticRef>"
                                    }
                                ],
                                "behavior.actions": [
                                    {
                                        "behavior.operation": "behavior.local_reference_create",
                                        "behavior.alias": "set_var",
                                        "behavior.arguments": {
                                            "behavior.local_kind": "variable_set",
                                            "behavior.target": "<variable SemanticRef>"
                                        }
                                    },
                                    {
                                        "behavior.operation": "blueprint.pin_connect",
                                        "behavior.arguments": {
                                            "blueprint.from": {
                                                "behavior.node_alias": "handler",
                                                "behavior.pin_key": "exec"
                                            },
                                            "blueprint.to": {
                                                "behavior.node_alias": "set_var",
                                                "behavior.pin_key": "exec"
                                            }
                                        }
                                    }
                                ]
                            }
                        }
                    }
                }
            },
            "headless_ui_preview": {
                "notes": "Render any {\"custom\": \"ui\"} asset completely offscreen via CPU rasterizer (no GUI/GPU required). Returns an MCP image/png content block, optional PNG file at output_path, and per-widget layout bounds.",
                "tool": "preview.screenshot",
                "arguments": {
                    "asset": "asset:<uuid>",
                    "width": 1280,
                    "height": 720,
                    "theme": "dark",
                    "output_path": "/tmp/cell-ui-preview.png",
                    "include_widgets": true
                }
            }
        }
    })
}
