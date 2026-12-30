//! Authoring quickstart recipes exposed via the `cell://recipes/quickstart` MCP resource.

use cell_editor_protocol::mcp::McpResourceSpec;
use serde_json::{Value, json};

pub(super) const RECIPES_RESOURCE_URI: &str = "cell://recipes/quickstart";
pub(super) const CATALOG_MATH_FUNCTIONS_URI: &str = "cell://catalog/math-functions";
pub(super) const CATALOG_BLUEPRINT_NODES_URI: &str = "cell://catalog/blueprint-nodes";
pub(super) const CATALOG_UI_WIDGETS_URI: &str = "cell://catalog/ui-widgets";
pub(super) const CATALOG_UI_WIDGETS_FULL_URI: &str = "cell://catalog/ui-widgets/full";
pub(super) const CATALOG_UI_WIDGETS_PREFIX: &str = "cell://catalog/ui-widgets/";
pub(super) const STATIC_RESOURCE_TTL_MS: u64 = 60_000;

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

pub(super) fn math_functions_catalog_resource_spec() -> McpResourceSpec {
    McpResourceSpec {
        uri: CATALOG_MATH_FUNCTIONS_URI.into(),
        name: "MathExpression Built-in Functions Catalog".into(),
        description: Some(
            "Auto-generated catalog of all built-in functions, aliases, arities, and syntax modes supported by MathExpression nodes."
                .into(),
        ),
        mime_type: Some("application/json".into()),
    }
}

pub(super) fn blueprint_nodes_catalog_resource_spec() -> McpResourceSpec {
    McpResourceSpec {
        uri: CATALOG_BLUEPRINT_NODES_URI.into(),
        name: "Blueprint Node Templates Catalog".into(),
        description: Some(
            "Auto-generated catalog of all Blueprint NodeTemplate definitions, categories, and static pin signatures with explicit input/output directions."
                .into(),
        ),
        mime_type: Some("application/json".into()),
    }
}

pub(super) fn ui_widgets_catalog_resource_spec() -> McpResourceSpec {
    McpResourceSpec {
        uri: CATALOG_UI_WIDGETS_URI.into(),
        name: "UI Author Widgets Catalog (Compact Index)".into(),
        description: Some(
            "Compact index of all registered UI author widgets aligned with ui.widget_kind (`supported: true|false`), plus eui1227 Surface/BorderBeam/SoftUiDualShadow/Motion/tnum capability metadata. Fetch `cell://catalog/ui-widgets/<WidgetTag>` for one widget's full attribute schema or `cell://catalog/ui-widgets/full` for all."
                .into(),
        ),
        mime_type: Some("application/json".into()),
    }
}

pub(super) fn ui_widgets_catalog_full_resource_spec() -> McpResourceSpec {
    McpResourceSpec {
        uri: CATALOG_UI_WIDGETS_FULL_URI.into(),
        name: "UI Author Widgets Catalog (Full)".into(),
        description: Some(
            "Full deduplicated catalog of all registered UI author widgets, child policies, allowed attribute.<key> contracts, and eui1227 capability metadata."
                .into(),
        ),
        mime_type: Some("application/json".into()),
    }
}

pub(super) fn math_functions_catalog_value() -> Value {
    cell_editor_host::automation::agent_discovery::math_functions_catalog_value()
}

pub(super) fn blueprint_nodes_catalog_value() -> Value {
    cell_editor_host::automation::agent_discovery::blueprint_nodes_catalog_value()
}

pub(super) fn ui_widgets_catalog_value() -> Value {
    cell_editor_host::automation::agent_discovery::ui_widgets_catalog_compact_value()
}

pub(super) fn ui_widgets_catalog_full_value() -> Value {
    cell_editor_host::automation::agent_discovery::ui_widgets_catalog_value()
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
        "notes": "Prefer agent.query over document.query/capabilities.discover for node inspection; default projection omits the ~250KB operation schema. Use query.scope (e.g. a blueprint.graph or blueprint.node SemanticRef) and query.kinds to avoid full-document pagination scans. Pass next_cursor back in query.cursor to paginate.",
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
    let doc_ref = |kind: &str, doc_uuid: &str, path: &str| {
        json!({
            "kind": kind,
            "identity": {
                "identity": "document_path",
                "document": doc_uuid,
                "path": path
            }
        })
    };
    let sv_doc_ref = |kind: &str, doc_uuid: &str, path: &str| {
        json!({"kind": "reference", "value": doc_ref(kind, doc_uuid, path)})
    };
    let sample_doc = "00000000-0000-4000-8000-000000000001";

    let slider_ref = sv_doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<slider-uuid>");
    let slider_edits = sv_list(vec![
        sv_obj(json!({
            "ui.node": slider_ref.clone(),
            "ui.property_name": sv_text("attribute.min"),
            "ui.property_value": sv_text("-3")
        })),
        sv_obj(json!({
            "ui.node": slider_ref.clone(),
            "ui.property_name": sv_text("attribute.max"),
            "ui.property_value": sv_text("3")
        })),
        sv_obj(json!({
            "ui.node": slider_ref.clone(),
            "ui.property_name": sv_text("attribute.step"),
            "ui.property_value": sv_text("0.1")
        })),
        sv_obj(json!({
            "ui.node": slider_ref,
            "ui.property_name": sv_text("attribute.value"),
            "ui.property_value": sv_text("1")
        })),
    ]);
    let slider_attributes = json!({
        "notes": "Target the UI root widget ref for batch `ui.properties_set`, passing each edit entry with `ui.node` (widget SemanticRef), `ui.property_name` (`attribute.<key>`), and `ui.property_value` (always {\"kind\": \"text\", \"value\": \"...\"} or {\"kind\": \"null\"}, never numeric literals). Note: Frame is single-child — use ui.widget_replace_content instead of ui.widget_create when replacing a Frame's child.",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 1,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000002",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000002",
                    "target": doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<root-uuid>"),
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

    let numeric_label_format = json!({
        "notes": "Pure numeric-bound Label widgets MUST specify `attribute.format` (e.g. \"%.2f\") or author decimal text (e.g. \"1.00\") so runtime Blueprint numeric updates preserve decimal places instead of truncating or dropping trailing zeros.",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 1,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000006",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000006",
                    "target": doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<label-uuid>"),
                    "operation": "ui.property_set",
                    "arguments": {
                        "ui.property_name": sv_text("attribute.format"),
                        "ui.property_value": sv_text("%.2f")
                    },
                    "expected_revision": 1,
                    "dry_run": false
                }
            }
        }
    });

    let document_diff = json!({
        "notes": "Read only incremental changes since a known document revision watermark (256 revisions / 32 MiB rolling window persisted across native MCP reconnects). If `since_revision` falls outside `[earliest..=current]`, `revision_too_old` returns the available range and recovery step (`document.tree_summary`). Optionally pass `intent` (wiring|layout|rendering|inspect) and `projection` (minimal|standard|bounds).",
        "tool": "document.diff",
        "arguments": {
            "asset": "asset:<uuid>",
            "since_revision": 0,
            "intent": "wiring"
        }
    });

    let node_create_and_bind_variable = json!({
        "notes": "For UI-embedded Blueprints, create the node and bind it in ONE atomic command.batch using `blueprint.property_set` with `blueprint.property_name=\"blueprint.symbol\"` — updated pins are echoed directly in `affected[].pins` (no follow-up agent.query needed). Standalone `kind: \"blueprint\"` assets additionally accept `blueprint.variable` directly on `blueprint.node_create`.",
        "tool": "command.batch",
        "arguments": {
            "expected_revision": 3,
            "steps": [
                {
                    "id": "node",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "request_id": "semreq:00000000-0000-4000-8000-000000000007",
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "blueprint.node_create",
                            "arguments": {
                                "blueprint.node_kind": sv_text("blueprint.program.get_variable"),
                                "blueprint.position_x": sv_num(120.0),
                                "blueprint.position_y": sv_num(120.0)
                            },
                            "expected_revision": 3,
                            "dry_run": false
                        }
                    }
                },
                {
                    "id": "bind",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "request_id": "semreq:00000000-0000-4000-8000-000000000008",
                            "target": {"$ref": "node", "$path": "/created_by_kind/blueprint.node/0/ref"},
                            "operation": "blueprint.property_set",
                            "arguments": {
                                "blueprint.property_name": sv_text("blueprint.symbol"),
                                "blueprint.property_value": sv_doc_ref("blueprint.variable", sample_doc, "behavior/bpdefinition:<def-uuid>/variables/bpvariable:<var-uuid>")
                            },
                            "dry_run": false
                        }
                    }
                }
            ]
        }
    });

    let variable_initial_value = json!({
        "notes": "Target the blueprint.variable SemanticRef (document_path identity `behavior/bpdefinition:<def>/variables/bpvariable:<var>`, created via behavior.variable_create on the blueprint.definition ref). Use \"behavior.type\": \"number\" (not \"float\"), \"boolean\", \"integer\", \"string\", \"text\", etc., and pass default values via \"behavior.value\" (not \"behavior.initial_value\") as {\"behavior.kind\": {\"kind\": \"text\", \"value\": \"number\"}, \"behavior.value\": {\"kind\": \"number\", \"value\": 1.0}}.",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 2,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000003",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000003",
                    "target": doc_ref("blueprint.variable", sample_doc, "behavior/bpdefinition:<def-uuid>/variables/bpvariable:<var-uuid>"),
                    "operation": "behavior.variable_set",
                    "arguments": {
                        "behavior.name": sv_text("param_a"),
                        "behavior.type": sv_text("number"),
                        "behavior.value": sv_obj(json!({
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
        "ui.behavior_slot": sv_text("bpslot:<slot-uuid>"),
        "ui.definition": sv_text("bpdefinition:<def-uuid>"),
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
        "notes": "Deterministic plot curves only sample pure scalar function closures (no GetVariable/SetVariable). Use ui.behavior_slot with bpslot:<slot-uuid> (from attachment_record), ui.color as RGBA float list [r,g,b,a], and bind dynamic coefficients via ui.curve.ui.parameters as a SemanticValue list of {ui.port, ui.variable} objects. For Button click events use ui.activate (not ui.clicked); for ui.property_set use bare field names like text/visible (not ui.text).",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 3,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000004",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000004",
                    "target": doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<plot-node-uuid>"),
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
        "behavior.reference": sv_doc_ref("blueprint.node", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>/nodes/bpnode:<entry-node-uuid>")
    }))]);
    let graph_actions = sv_list(vec![
        sv_obj(json!({
            "behavior.operation": sv_text("behavior.local_reference_create"),
            "behavior.alias": sv_text("target_ref"),
            "behavior.arguments": sv_obj(json!({
                "behavior.name": sv_text("SliderTarget"),
                "behavior.target": sv_doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<slider-uuid>"),
                "blueprint.position_x": sv_num(240.0),
                "blueprint.position_y": sv_num(120.0)
            }))
        })),
        sv_obj(json!({
            "behavior.operation": sv_text("blueprint.node_create"),
            "behavior.alias": sv_text("print_node"),
            "behavior.arguments": sv_obj(json!({
                "blueprint.node_kind": sv_text("blueprint.output.print_string"),
                "blueprint.position_x": sv_num(480.0),
                "blueprint.position_y": sv_num(120.0)
            }))
        })),
        sv_obj(json!({
            "behavior.operation": sv_text("blueprint.pin_connect"),
            "behavior.target": sv_obj(json!({
                "behavior.node_alias": sv_text("handler"),
                "behavior.pin_key": sv_text("then")
            })),
            "behavior.arguments": sv_obj(json!({
                "blueprint.target_pin": sv_obj(json!({
                    "behavior.node_alias": sv_text("print_node"),
                    "behavior.pin_key": sv_text("exec")
                }))
            }))
        })),
    ]);
    let event_handler_and_graph_actions = json!({
        "notes": "For reactive updates, ensure an event handler via behavior.event_handler_ensure, then batch node creation and pin wiring in one transactional behavior.graph_actions call targeting the blueprint.graph ref. Use behavior.local_reference_create with behavior.name + blueprint.position_x/y (+ optional host local behavior.target) to bind a UI widget/Scene entity; use blueprint.node_create with blueprint.node_kind (see cell://catalog/blueprint-nodes) for variables/math/flow nodes. Note: pure nodes (e.g. get_variable) are NOT snapshots across sequential set_variable steps — use SetLocal/GetLocal frame locals when you need swap/alias safety.",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 4,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000005",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000005",
                    "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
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
        "notes": "Render any {\"custom\": \"ui\"} asset completely offscreen via CPU rasterizer (no GUI/GPU required). Returns an MCP image/png content block, optional PNG file at output_path, and per-widget layout bounds. Note: full headless runtime stress tests (`session serve` / `run start`) require building `cell_editor_cli` with `--features runtime`.",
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
        "notes": "Declaratively build an entire nested UI widget hierarchy + plain-value properties + optional CSS stylesheet in ONE MCP call. Single-child containers like Frame automatically use ui.widget_replace_content when given 1 child. Note: HBox, VBox, and Panel default to padding: 12.0 and spacing: 8.0 — set \"attribute.padding\": 0 explicitly on tight nested containers. Returns aliases map {id -> {id, ref}}.",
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
                                    },
                                    {
                                        "id": "value_a",
                                        "widget": "Label",
                                        "text": "1.00",
                                        "properties": {
                                            "attribute.format": "%.2f"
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
        "notes": "Execute 1..=64 commands in one session with automatic project_revision/document_revision chaining, atomic rollback on failure (default atomic: true), and auto-generated command_id/request_id. Reference earlier step outputs via {\"$ref\": \"<step_id>\", \"$path\": \"/created_by_kind/<kind>/0/ref\"} or string interpolation \"${<step_id>:/created_asset}\".",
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

    let select_zero_guard = json!({
        "notes": "Select (`blueprint.flow.select`), SelectInt (`blueprint.flow.select_int`), And (`blueprint.logic.and`), and Or (`blueprint.logic.or`) truly short-circuit in the VM: `condition`/`index`/`lhs` is evaluated first and unselected branches are NEVER evaluated, so `Select(NearlyEqual(a, 0, 1e-4), 0.0, -b / (2*a))` will NOT fault on division by zero when `a == 0`. Unconnected `NearlyEqual.tolerance` defaults to `1e-4`, and unconnected `Clamp.min`/`max` default to `0.0`/`1.0`.",
        "tool": "command.batch",
        "arguments": {
            "expected_revision": 5,
            "steps": [
                {
                    "id": "near_zero",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "blueprint.node_create",
                            "arguments": {"blueprint.node_kind": sv_text("blueprint.math.nearly_equal")}
                        }
                    }
                },
                {
                    "id": "safe_select",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "blueprint.node_create",
                            "arguments": {"blueprint.node_kind": sv_text("blueprint.flow.select")}
                        }
                    }
                }
            ]
        }
    });

    let ui_style_class_switching = json!({
        "notes": "Switch visual themes, active tabs, or challenge-completed badges at runtime using `ui.set_class` (replace class list) or `ui.toggle_class` (add/remove one class token). Define matching selectors in `ui.apply_tree.stylesheet` (e.g. `.tab { background: #1e293b; } .tab.active { background: #0284c7; color: #ffffff; }`). Both operations are silent and non-reentrant.",
        "tool": "command.batch",
        "arguments": {
            "expected_revision": 6,
            "steps": [
                {
                    "id": "set_cls_node",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "behavior.host_node_create",
                            "arguments": {
                                "behavior.operation": sv_text("ui.set_class")
                            }
                        }
                    }
                },
                {
                    "id": "toggle_cls_node",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "behavior.host_node_create",
                            "arguments": {
                                "behavior.operation": sv_text("ui.toggle_class")
                            }
                        }
                    }
                }
            ]
        }
    });

    let ui_edit_confirmed_coupled_sliders = json!({
        "notes": "For coupled sliders (e.g. a/b/c <-> h/k <-> x1/x2), `ui.set_value` is silent (never re-emits `ui.value_changed`), so defensive `var_syncing` locks are NOT needed. Moreover, during an active pointer drag on a Slider, programmatic `ui.set_value` writes to that same dragged Slider are deferred until pointer release, preventing drag drift. Bind `ui.value_changed` for live recalculation and `ui.edit_confirmed` (emitted on pointer release / commit) to snap or normalize values cleanly. Test in headless preview with `preview.interact` `pointer_drag` (which emits `ui.value_changed` during drag and `ui.edit_confirmed` on release).",
        "tool": "command.execute",
        "arguments": {
            "expected_revision": 7,
            "command_id": "projectcmd:00000000-0000-4000-8000-000000000007",
            "command": {
                "command": "apply_semantic_action",
                "asset": "asset:<uuid>",
                "request": {
                    "request_id": "semreq:00000000-0000-4000-8000-000000000007",
                    "target": doc_ref("behavior.owner", sample_doc, "behavior"),
                    "operation": "behavior.event_handler_ensure",
                    "arguments": {
                        "behavior.target": sv_doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<slider-uuid>"),
                        "behavior.host_event": sv_text("ui.edit_confirmed")
                    },
                    "expected_revision": 7,
                    "dry_run": false
                }
            }
        }
    });

    let ui_property_binding = json!({
        "notes": "Declarative one-way UI property bindings (`UiPropertyBinding`) bind a widget's `text`, `value`, `visible`, `enabled`, or `class` directly to an inline Blueprint variable (`kind: \"variable\"`) or zero-argument pure function (`kind: \"pure_function\"`, which may read variables for multi-value derived text without breaking Plot curves). For `pure_function`, `output` MUST be the interface port id `bpport:<uuid>` (from `document.tree_summary` `blueprint.interface_port`, NOT the Return node pin `bppin:<uuid>`). Works via BOTH `ui.apply_tree` inline `bindings: [...]` AND `command.batch` / `command.execute` `ui.property_binding_set` (plain JSON keys or `ui.*`-prefixed keys both accepted; `version`, `id`, `target`, `behavior_slot`, and `definition` are auto-filled; full `${step:/created/0/id}` paths are auto-trimmed; note `command.execute` requires `request.expected_revision` set to the document revision, whereas `command.batch` auto-chains it). `format` supports printf numeric templates with optional literal prefix/suffix and `%%` escapes (e.g. `\"%.2f\"`, `\"%+.2f\"`, `\"v=%.2f\"`, `\"y = %+.1f m\"`). Remove with `ui.property_binding_remove` passing `ui.binding: \"text\"` or `\"uibind:...\"`.",
        "tool": "command.batch",
        "arguments": {
            "expected_revision": 8,
            "steps": [
                {
                    "id": "bind_text",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<label-uuid>"),
                            "operation": "ui.property_binding_set",
                            "arguments": {
                                "ui.binding": {
                                    "property": "text",
                                    "source": {
                                        "kind": "variable",
                                        "variable": "bpvariable:<var-uuid>"
                                    },
                                    "format": "%.2f"
                                }
                            }
                        }
                    }
                },
                {
                    "id": "bind_class_fn",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("ui.widget", sample_doc, "ui/widget/uinode:<badge-uuid>"),
                            "operation": "ui.property_binding_set",
                            "arguments": {
                                "ui.binding": {
                                    "property": "class",
                                    "source": {
                                        "kind": "pure_function",
                                        "function": "bpexport:<pure-fn-uuid>",
                                        "output": "bpport:<out-port-uuid>"
                                    }
                                }
                            }
                        }
                    }
                }
            ]
        }
    });

    let plot_dynamic_annotations = json!({
        "notes": "Plot supports dynamic named annotations via flat Blueprint HostCommands (`plot.upsert_point`, `plot.upsert_line`, `plot.remove_annotation`, `plot.clear_annotations`, up to 64 per Plot) without constructing JSON strings. Multiple annotations coexist by `id`, render in both GUI and headless `preview.screenshot`/`preview.interact`, and are echoed in `affected[].annotations_count` & `annotation_ids`. To populate annotations on the cold-start first frame (both in `preview.screenshot` and runtime), attach a `ui.mount` startup handler (`behavior.event_handler_ensure` with `behavior.host_event: \"ui.mount\"`, no target). To disable translucent under-curve area shading on a Plot, set widget property `attribute.show-area-fill: \"false\"` (note `ui.property_set` uses `ui.property_name` and `ui.property_value`).",
        "tool": "command.batch",
        "arguments": {
            "expected_revision": 9,
            "steps": [
                {
                    "id": "upsert_pt",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "behavior.host_node_create",
                            "arguments": {"behavior.operation": sv_text("plot.upsert_point")}
                        }
                    }
                },
                {
                    "id": "upsert_ln",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "behavior.host_node_create",
                            "arguments": {"behavior.operation": sv_text("plot.upsert_line")}
                        }
                    }
                },
                {
                    "id": "rm_ann",
                    "command": {
                        "command": "apply_semantic_action",
                        "asset": "asset:<uuid>",
                        "request": {
                            "target": doc_ref("blueprint.graph", sample_doc, "behavior/bpdefinition:<def-uuid>/graphs/bpgraph:<graph-uuid>"),
                            "operation": "behavior.host_node_create",
                            "arguments": {"behavior.operation": sv_text("plot.remove_annotation")}
                        }
                    }
                }
            ]
        }
    });

    json!({
        "schema_version": 1,
        "summary": "Minimal runnable JSON recipes for common Cell local/session MCP authoring tasks. Read cell://catalog/blueprint-nodes for all Blueprint NodeTemplates & pin directions, cell://catalog/ui-widgets for all UI widgets & attribute.<key> contracts, and cell://catalog/math-functions for all MathExpression built-in functions. Prefer ui.apply_tree (plain-JSON properties, slot, & inline bindings) for UI trees, command.batch (atomic by default, supports return_projection: minimal) for chaining edits, `blueprint.pin_disconnect` with `target` pin and empty `arguments: {}` (no `blueprint.target_pin`), UiPropertyBinding (`pure_function.output` must be `bpport:<uuid>` from `blueprint.interface_port`, not `bppin:<uuid>`) for zero-boilerplate label/class/value refresh, short-circuit Select/SelectInt/And/Or for divide-by-zero guards, and CLI `publish --output <abs.cellapp> --overwrite` when updating an existing .cellapp. Document-scoped nodes (ui.widget, blueprint.*) use document_path SemanticRef identities.",
        "recipes": {
            "create_ui_asset": create_ui_asset,
            "ui_apply_tree": ui_apply_tree,
            "command_batch": command_batch,
            "lightweight_query": lightweight_query,
            "document_diff": document_diff,
            "slider_attributes": slider_attributes,
            "numeric_label_format": numeric_label_format,
            "variable_initial_value": variable_initial_value,
            "node_create_and_bind_variable": node_create_and_bind_variable,
            "plot_curve_with_parameters": plot_curve_with_parameters,
            "event_handler_and_graph_actions": event_handler_and_graph_actions,
            "headless_ui_preview": headless_ui_preview,
            "select_zero_guard": select_zero_guard,
            "ui_style_class_switching": ui_style_class_switching,
            "ui_edit_confirmed_coupled_sliders": ui_edit_confirmed_coupled_sliders,
            "ui_property_binding": ui_property_binding,
            "plot_dynamic_annotations": plot_dynamic_annotations
        }
    })
}

pub(super) fn is_static_resource(uri: &str) -> bool {
    matches!(
        uri,
        RECIPES_RESOURCE_URI
            | CATALOG_MATH_FUNCTIONS_URI
            | CATALOG_BLUEPRINT_NODES_URI
            | CATALOG_UI_WIDGETS_URI
            | CATALOG_UI_WIDGETS_FULL_URI
    ) || uri.starts_with(CATALOG_UI_WIDGETS_PREFIX)
}

pub(super) fn static_resource_specs() -> Vec<McpResourceSpec> {
    vec![
        recipes_resource_spec(),
        math_functions_catalog_resource_spec(),
        blueprint_nodes_catalog_resource_spec(),
        ui_widgets_catalog_resource_spec(),
        ui_widgets_catalog_full_resource_spec(),
    ]
}

pub(super) fn read_static_resource(uri: &str) -> Option<Value> {
    match uri {
        RECIPES_RESOURCE_URI => Some(quickstart_recipes_value()),
        CATALOG_MATH_FUNCTIONS_URI => Some(math_functions_catalog_value()),
        CATALOG_BLUEPRINT_NODES_URI => Some(blueprint_nodes_catalog_value()),
        CATALOG_UI_WIDGETS_URI => Some(ui_widgets_catalog_value()),
        CATALOG_UI_WIDGETS_FULL_URI => Some(ui_widgets_catalog_full_value()),
        _ => uri
            .strip_prefix(CATALOG_UI_WIDGETS_PREFIX)
            .filter(|tag| !tag.is_empty())
            .and_then(cell_editor_host::automation::agent_discovery::ui_widget_detail_value),
    }
}
