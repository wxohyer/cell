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
    let create_ui_asset = json!({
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
    });

    let lightweight_query = json!({
        "notes": "Prefer agent.query over document.query/capabilities.discover for node inspection; default projection omits the ~250KB operation schema. Pass next_cursor back in query.cursor to paginate.",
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
    });

    let sv_text = |s: &str| json!({"kind": "text", "value": s});
    let sv_num = |n: f64| json!({"kind": "number", "value": n});
    let sv_list = |items: Vec<Value>| json!({"kind": "list", "value": items});
    let sv_obj = |obj: Value| json!({"kind": "object", "value": obj});
    let sem_ref = |kind: &str, uuid: &str| {
        json!({
            "kind": kind,
            "identity": {"identity": "persistent", "id": uuid}
        })
    };
    let sv_ref = |kind: &str, uuid: &str| {
        json!({"kind": "reference", "value": sem_ref(kind, uuid)})
    };

    let slider_edits = sv_list(vec![
        sv_obj(json!({"ui.key": sv_text("attribute.min"), "ui.value": sv_text("-3")})),
        sv_obj(json!({"ui.key": sv_text("attribute.max"), "ui.value": sv_text("3")})),
        sv_obj(json!({"ui.key": sv_text("attribute.step"), "ui.value": sv_text("0.1")})),
        sv_obj(json!({"ui.key": sv_text("attribute.value"), "ui.value": sv_text("1")})),
    ]);
    let slider_attributes = json!({
        "notes": "Target the Slider's ui.widget.layout SemanticRef. All ui.properties_set ui.edits entries for attribute.<key> (including min/max/step/value) MUST use {\"kind\": \"text\", \"value\": \"...\"} or {\"kind\": \"null\"}, never numeric literals. Note: Frame is single-child — use ui.widget_replace_content instead of ui.widget_create when replacing a Frame's child.",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 1,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000002",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000002",
                    "target": sem_ref("ui.widget.layout", "00000000-0000-4000-8000-000000000010"),
                    "operation": "ui.properties_set",
                    "arguments": {
                        "ui.edits": slider_edits
                    },
                    "expected_revision": 1,
                    "dry_run": false
                }
            }
        }
    });

    let variable_initial_value = json!({
        "notes": "Target the behavior.variable SemanticRef (or create via behavior.variable_create on the behavior.definition ref). Behavior default values use SemanticValue object {\"behavior.kind\": {\"kind\": \"text\", \"value\": \"number\"}, \"behavior.value\": {\"kind\": \"number\", \"value\": 1.0}} (or boolean/string/integer/null).",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 2,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000003",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000003",
                    "target": sem_ref("behavior.variable", "00000000-0000-4000-8000-000000000020"),
                    "operation": "behavior.variable_set",
                    "arguments": {
                        "behavior.name": sv_text("param_a"),
                        "behavior.type": sv_text("float"),
                        "behavior.initial_value": sv_obj(json!({
                            "behavior.kind": sv_text("number"),
                            "behavior.value": sv_num(1.0)
                        }))
                    },
                    "expected_revision": 2,
                    "dry_run": false
                }
            }
        }
    });

    let plot_params = sv_list(vec![
        sv_obj(json!({
            "ui.port": sv_text("bpport:<a-port-uuid>"),
            "ui.variable": sv_text("bpvariable:<a-var-uuid>")
        })),
        sv_obj(json!({
            "ui.port": sv_text("bpport:<b-port-uuid>"),
            "ui.variable": sv_text("bpvariable:<b-var-uuid>")
        })),
    ]);
    let plot_curve_obj = sv_obj(json!({
        "ui.version": json!({"kind": "integer", "value": 1}),
        "ui.target": sv_text("uinode:<plot-node-uuid>"),
        "ui.behavior_slot": sv_text("bhslot:<slot-uuid>"),
        "ui.definition": sv_text("bpdef:<def-uuid>"),
        "ui.function": sv_text("bpexport:<func-uuid>"),
        "ui.x": sv_text("bpport:<x-port-uuid>"),
        "ui.y": sv_text("bpport:<y-port-uuid>"),
        "ui.valid": json!({"kind": "null"}),
        "ui.parameters": plot_params,
        "ui.label": sv_text("y = ax^2 + bx + c"),
        "ui.color": sv_list(vec![sv_num(0.22), sv_num(0.74), sv_num(0.97), sv_num(1.0)]),
        "ui.domain": json!({"kind": "null"})
    }));
    let plot_curve_with_parameters = json!({
        "notes": "Deterministic plot curves only sample pure scalar function closures (no GetVariable/SetVariable). Declare dynamic coefficients as function input ports and bind them in ui.plot_curve_create via ui.curve.ui.parameters as a SemanticValue list of {ui.port, ui.variable} objects (or {ui.map_entries: [{ui.key, ui.value}]} or empty object).",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 3,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000004",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000004",
                    "target": sem_ref("ui.widget.layout", "00000000-0000-4000-8000-000000000030"),
                    "operation": "ui.plot_curve_create",
                    "arguments": {
                        "ui.curve": plot_curve_obj
                    },
                    "expected_revision": 3,
                    "dry_run": false
                }
            }
        }
    });

    let graph_aliases = sv_list(vec![sv_obj(json!({
        "behavior.alias": sv_text("handler"),
        "behavior.reference": sv_ref("blueprint.node", "00000000-0000-4000-8000-000000000041")
    }))]);
    let graph_actions = sv_list(vec![
        sv_obj(json!({
            "behavior.operation": sv_text("behavior.local_reference_create"),
            "behavior.alias": sv_text("set_var"),
            "behavior.arguments": sv_obj(json!({
                "behavior.local_kind": sv_text("variable_set"),
                "behavior.target": sv_ref("behavior.variable", "00000000-0000-4000-8000-000000000020")
            }))
        })),
        sv_obj(json!({
            "behavior.operation": sv_text("blueprint.pin_connect"),
            "behavior.arguments": sv_obj(json!({
                "blueprint.from": sv_obj(json!({
                    "behavior.node_alias": sv_text("handler"),
                    "behavior.pin_key": sv_text("exec")
                })),
                "blueprint.to": sv_obj(json!({
                    "behavior.node_alias": sv_text("set_var"),
                    "behavior.pin_key": sv_text("exec")
                }))
            }))
        })),
    ]);
    let event_handler_and_graph_actions = json!({
        "notes": "For reactive updates, ensure an event handler via behavior.event_handler_ensure, then batch node creation and pin wiring in one transactional behavior.graph_actions call targeting the blueprint.graph ref. Bind existing nodes in behavior.aliases, tag newly created nodes with behavior.alias, and connect pins using {\"behavior.node_alias\": ..., \"behavior.pin_key\": ...}.",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 4,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000005",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000005",
                    "target": sem_ref("blueprint.graph", "00000000-0000-4000-8000-000000000040"),
                    "operation": "behavior.graph_actions",
                    "arguments": {
                        "behavior.aliases": graph_aliases,
                        "behavior.actions": graph_actions
                    },
                    "expected_revision": 4,
                    "dry_run": false
                }
            }
        }
    });

    let headless_ui_preview = json!({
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
    });

    let ui_apply_tree = json!({
        "notes": "Declaratively build an entire nested UI widget hierarchy + plain-value properties + optional CSS stylesheet in ONE MCP call. Single-child containers like Frame automatically use ui.widget_replace_content when given 1 child. Returns aliases map {id -> {id, ref}}.",
        "tool": "ui.apply_tree",
        "arguments": {
            "asset": "asset:<uuid>",
            "expected_revision": 1,
            "tree": {
                "id": "main_split",
                "widget": "HBox",
                "children": [
                    {
                        "id": "controls_card",
                        "widget": "Frame",
                        "children": [
                            {
                                "id": "controls",
                                "widget": "VBox",
                                "children": [
                                    {
                                        "id": "title",
                                        "widget": "Typography",
                                        "text": "Quadratic Explorer"
                                    },
                                    {
                                        "id": "formula",
                                        "widget": "MathFormula",
                                        "properties": {
                                            "attribute.latex": "y = ax^2 + bx + c"
                                        }
                                    },
                                    {
                                        "id": "slider_a",
                                        "widget": "Slider",
                                        "properties": {
                                            "attribute.min": -3,
                                            "attribute.max": 3,
                                            "attribute.step": 0.1,
                                            "attribute.value": 1
                                        }
                                    }
                                ]
                            }
                        ]
                    },
                    {
                        "id": "curve_plot",
                        "widget": "Plot"
                    }
                ]
            }
        }
    });

    let command_batch = json!({
        "notes": "Execute 1..=64 commands in one session with automatic project_revision/document_revision chaining and auto-generated command_id/request_id. Reference earlier step outputs via {\"$ref\": \"<step_id>\", \"$path\": \"/created_by_kind/<kind>/0/ref\"} or string interpolation \"${<step_id>:/created_asset}\".",
        "tool": "command.batch",
        "arguments": {
            "expected_revision": 0,
            "steps": [
                {
                    "id": "ui",
                    "command": {
                        "command": "create_asset",
                        "parent": {"entry": "project", "id": "project:<uuid>"},
                        "name": "CoursewareUI",
                        "kind": {"custom": "ui"}
                    }
                },
                {
                    "id": "save",
                    "command": {
                        "command": "save_all"
                    }
                }
            ]
        }
    });

    json!({
        "schema_version": 1,
        "summary": "Minimal runnable JSON recipes for common Cell local/session MCP authoring tasks. Prefer ui.apply_tree for building UI trees and command.batch for chaining multiple commands. All SemanticActionRequest values use internally-tagged SemanticValue wrappers (kind: text|number|bool|null|list|object|reference, value: ...).",
        "recipes": {
            "create_ui_asset": create_ui_asset,
            "ui_apply_tree": ui_apply_tree,
            "command_batch": command_batch,
            "lightweight_query": lightweight_query,
            "slider_attributes": slider_attributes,
            "variable_initial_value": variable_initial_value,
            "plot_curve_with_parameters": plot_curve_with_parameters,
            "event_handler_and_graph_actions": event_handler_and_graph_actions,
            "headless_ui_preview": headless_ui_preview
        }
    })
}
