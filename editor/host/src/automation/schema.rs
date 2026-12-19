//! Public wire schemas. This module describes encoding, never applies domain edits.
//! Domain-specific validation and current target affordances remain in formal adapters.
use cell_id::TypedCellId;
use serde_json::{Map, Value, json};
fn reference(name: &str) -> Value {
    json!({"$ref":format!("#/$defs/{name}")})
}
pub(super) fn object(properties: Value, required: &[&str]) -> Value {
    json!({"type":"object","properties":properties,"required":required,"additionalProperties":false})
}
fn tagged(
    tag: &str,
    variant: &str,
    mut properties: Map<String, Value>,
    required: &[&str],
) -> Value {
    properties.insert(tag.into(), json!({"const":variant}));
    let mut all = vec![tag];
    all.extend_from_slice(required);
    object(Value::Object(properties), &all)
}
fn variant(tag: &str, kind: &str, properties: Value, required: &[&str]) -> Value {
    tagged(tag, kind, properties.as_object().unwrap().clone(), required)
}
fn array(item: Value) -> Value {
    json!({"type":"array","items":item})
}
fn nullable(value: Value) -> Value {
    json!({"oneOf":[value,{"type":"null"}]})
}
fn vector(item: Value, len: usize) -> Value {
    json!({"type":"array","items":item,"minItems":len,"maxItems":len})
}
pub(super) fn typed_id<T: TypedCellId>() -> Value {
    json!({"type":"string","pattern":format!("^{}:[0-9a-fA-F]{{8}}-[0-9a-fA-F]{{4}}-[0-9a-fA-F]{{4}}-[0-9a-fA-F]{{4}}-[0-9a-fA-F]{{12}}$",T::PREFIX),"not":{"const":format!("{}:00000000-0000-0000-0000-000000000000",T::PREFIX)},"description":format!("Canonical non-nil {}:<UUID>; retain exact type prefix, UUID version is not restricted.",T::PREFIX)})
}
fn scalar(kind: &str, value: Value) -> Value {
    variant("kind", kind, json!({"value":value}), &["value"])
}
fn command(tag: &str, properties: Value, required: &[&str]) -> Value {
    variant("command", tag, properties, required)
}
pub fn prepare_tags() -> &'static [&'static str] {
    &[
        "create_folder",
        "create_asset",
        "rename_entry",
        "move_entries",
        "duplicate_assets",
        "delete_entries",
        "restore_entries",
        "set_entrypoint",
        "update_project_settings",
        "apply_semantic_action",
        "extract_domain_artifact",
        "commit_working_copy",
        "save_all",
    ]
}

/// 仅投影Core的同一有界目录profile，不在Host另定义容量或扩大协议预算。
pub fn project_folders_limits() -> Value {
    json!({
        "max_count":cell_project::PROJECT_FOLDERS_MAX_COUNT,
        "max_path_utf8_bytes":cell_project::PROJECT_FOLDERS_MAX_PATH_BYTES,
        "max_total_path_utf8_bytes":cell_project::PROJECT_FOLDERS_MAX_TOTAL_PATH_BYTES,
        "max_depth":cell_project::PROJECT_FOLDERS_MAX_DEPTH,
        "max_create_name_utf8_bytes":cell_project::PROJECT_FOLDERS_MAX_CREATE_NAME_BYTES,
        "object_bytes":cell_project::PROJECT_FOLDERS_OBJECT_BYTES,
        "query_bytes":cell_project::PROJECT_FOLDERS_QUERY_MAX_BYTES,
        "coverage":"folders_only",
        "coverage_semantics":"active folders and folder paths of all archived Folder targets; no asset bodies or complete Saved Explorer",
        "count_scope":"active path occurrences plus all deleted subtree folder occurrences",
        "path_bytes_scope":"active and deleted folder path occurrences plus repeated deleted root metadata",
        "complete_saved_explorer":false,
    })
}
/// 协议识别范围不授予写权限；reference目录producer的参数限制由正式prepare重验。
pub fn project_folder_authoring_profile() -> Value {
    json!({
        "producer_scope":"bounded_resource_topology",
        "commands":["create_folder","rename_entry","move_entries","delete_entries","restore_entries"],
        "rename_entry_target":"existing_folder_subtree",
        "move_entries_targets":"existing_folder_subtrees",
        "move_entries_selection":"nonempty_nonoverlapping_original_subtrees",
        "move_entries_destination":"exact_project_root_or_existing_folder",
        "subtree_assets":"registered_reference_canonical_owners_only",
        "asset_targets_supported":true,
        "pure_folder_tombstones_supported":true,
        "asset_tombstones_supported":true,
        "trash_with_asset_working_copies_supported":true,
        "dependency_policy":"no_cross_asset_dependencies; unsupported relations reject atomically",
        "entrypoint_policy":"same resource transaction; current set_entrypoint grant required",
        "delete_entries_targets":"existing_assets_or_nonoverlapping_folder_subtree_roots",
        "restore_entries_targets":"exact_typed_targets_from_original_project_resource_archive_source",
        "restore_entries_selection":"nonempty_nonoverlapping_deleted_roots; nested trash must restore parent then child in separate commands",
        "restore_conflicts":"occupied original path or missing original parent is rejected atomically",
        "active_ancestor_rename_move":"does not rewrite original deleted subtree paths",
        "project_root_target_supported":false,
        "folder_identity":"project_relative_path",
        "default_folder_policy":"seed_only",
        "default_folder_semantics":"seeded at initialization; explicit active folder state and the single resource archive are authoritative",
        "diff_semantics":"root EntryRenamed or EntryMoved denotes the complete active subtree prefix rewrite; Delete removes selected roots and Restore creates every restored folder; exact active/trash endpoints and all operations are verified by Core",
        "no_op_semantics":"same name or same parent yields no author or history change; unchanged roots are omitted from mixed move batches",
        "admission":"original_checked_prepare_apply_required",
        "support_semantics":"recognized wire shapes include assets; current effective_authoring and formal prepare determine actual producer, current grants, scope, conflicts and budgets",
        "observation_only":true
    })
}
/// 路径producer与生命周期producer分开观察，正式准入仍走同一Core。
pub fn project_asset_path_authoring_profile() -> Value {
    json!({
        "producer_scope":"asset_and_folder_prefix_paths",
        "commands":["rename_entry","move_entries"],
        "rename_entry_target":"one_existing_asset",
        "move_entries_targets":"nonempty_original_nonoverlapping_asset_or_folder_selection",
        "move_entries_destination":"exact_project_root_or_existing_folder",
        "mixed_asset_folder_selection_supported":false,
        "folder_with_assets_supported":true,
        "lifecycle_support":"see project_asset_lifecycle_authoring and current effective_authoring",
        "path_fields":["path","display_name"],
        "identity":"original_asset_id_and_exact_entry_reference",
        "no_op_semantics":"same name or same parent has no author or history change; mixed changed/unchanged asset moves retain only actual changes",
        "save_selection":"SaveAll only; CommitWorkingCopy and SaveSettings retain asset path selection and physical paths",
        "undo_save":"logical selected paths only; does not rewrite author or Published paths",
        "source_method":"project_asset_paths_source",
        "coverage":"asset_paths_only",
        "admission":"original_checked_prepare_apply_required",
        "support_semantics":"current effective_authoring and formal Core prepare determine producer, exact identity, grants, conflicts and budgets",
        "observation_only":true
    })
}
/// 本批整合的真实producer边界，不根据静态schema打开未注册领域。
pub fn project_asset_lifecycle_authoring_profile() -> Value {
    json!({
        "commands":["create_asset","delete_entries","restore_entries","duplicate_assets"],
        "domain_profile":"currently_registered_reference_canonical_domains_only",
        "product_domains":["blueprint"],
        "ui_scene_library_enabled":false,
        "active_owner_limit":2,
        "known_identity_limit":2048,
        "known_identity_scope":"active_union_retired; accepted identities are permanent",
        "dependency_policy":"no_cross_asset_dependencies; unsupported relations reject atomically",
        "create":"registered deterministic empty document factory with conservative declared allocation bound",
        "copy":"formal recorded-time copier with frozen original allocation and exact content proofs; outputs start unsaved",
        "restore_discovery":"project_resource_archive_source; exact target from complete original metadata-only view",
        "archive_sources":["author","selected_saved","published"],
        "archive_identity_only_retired_orphans_public":false,
        "resource_metadata_save":"SaveAll",
        "first_document_save":"requires_SaveAll when owner is absent from selected or actual physical inventory",
        "settings_main_save":"requires_SaveAll when target is absent from actual physical Published inventory",
        "restore_after_saved_deletion":"active owner is unsaved when current selected Saved owner is absent",
        "legacy_saved_reads":"real Published source with current policy",
        "normal_project_ready":false,
        "admission":"original checked prepare/apply; current grants, source, capacity and target constraints rechecked",
        "observation_only":true
    })
}
/// The same strict view-intent shape is published through capabilities and MCP.
pub fn view_intent() -> Value {
    let asset = typed_id::<db::AssetId>();
    let ui_node = typed_id::<ui_editor::UiNodeId>();
    json!({"oneOf":[
        variant("intent", "activate_document", json!({"asset":asset}), &["asset"]),
        variant("intent", "set_mode", json!({"asset":asset,"mode":{"enum":["design","preview","logic"]}}), &["asset","mode"]),
        variant("intent", "fit", json!({"asset":asset}), &["asset"]),
        variant("intent", "set_zoom", json!({"asset":asset,"factor":{"type":"number","minimum":0.1,"maximum":8}}), &["asset","factor"]),
        variant("intent", "select_widgets", json!({"asset":asset,"nodes":{"type":"array","items":ui_node,"maxItems":256}}), &["asset","nodes"]),
        variant("intent", "set_layout_bounds", json!({"asset":asset,"enabled":{"type":"boolean"}}), &["asset","enabled"]),
        variant("intent", "set_canvas_size", json!({"asset":asset,"width":{"type":["integer","null"],"minimum":64,"maximum":16384},"height":{"type":["integer","null"],"minimum":64,"maximum":16384}}), &["asset","width","height"])
    ]})
}
fn defs() -> Map<String, Value> {
    let mut d = Map::new();
    d.insert("AssetId".into(), typed_id::<db::AssetId>());
    d.insert(
        "DefinitionId".into(),
        typed_id::<blueprint_editor::DefinitionId>(),
    );
    d.insert("GraphId".into(), typed_id::<blueprint_editor::GraphId>());
    d.insert(
        "BindingId".into(),
        typed_id::<blueprint_editor::BindingId>(),
    );
    d.insert(
        "VariableId".into(),
        typed_id::<blueprint_editor::VariableId>(),
    );
    d.insert("EventId".into(), typed_id::<blueprint_editor::EventId>());
    d.insert("ExportId".into(), typed_id::<blueprint_editor::ExportId>());
    d.insert("PortId".into(), typed_id::<blueprint_editor::PortId>());
    d.insert("TypeId".into(), typed_id::<blueprint_editor::TypeId>());
    d.insert("FieldId".into(), typed_id::<blueprint_editor::FieldId>());
    d.insert(
        "VariantId".into(),
        typed_id::<blueprint_editor::VariantId>(),
    );
    d.insert(
        "LocalVariableId".into(),
        typed_id::<blueprint_editor::LocalVariableId>(),
    );
    d.insert(
        "BehaviorSlotId".into(),
        typed_id::<blueprint_editor::BehaviorSlotId>(),
    );
    d.insert("UiSlotId".into(), typed_id::<ui_editor::UiPublicSlotId>());
    d.insert(
        "HandlerId".into(),
        typed_id::<blueprint_editor::HandlerId>(),
    );
    d.insert("GraphTarget".into(),object(json!({"Definition":object(json!({"definition":reference("DefinitionId"),"graph":reference("GraphId")}),&["definition","graph"])}),&["Definition"]));
    d.insert("GraphAddress".into(),object(json!({"project":reference("ProjectId"),"owner":reference("AssetId"),"target":reference("GraphTarget")}),&["project","owner","target"]));
    d.insert("UiNodeId".into(), typed_id::<ui_editor::UiNodeId>());
    d.insert(
        "BlueprintNodeId".into(),
        typed_id::<blueprint_editor::BlueprintNodeId>(),
    );
    d.insert(
        "BlueprintPinId".into(),
        typed_id::<blueprint_editor::BlueprintPinId>(),
    );
    d.insert("AssetRevisionId".into(), typed_id::<db::AssetRevisionId>());
    d.insert("ProjectId".into(), typed_id::<db::ProjectId>());
    d.insert(
        "ProjectCheckpointId".into(),
        typed_id::<db::ProjectCheckpointId>(),
    );
    d.insert(
        "SemanticRequestId".into(),
        typed_id::<cell_semantics::SemanticRequestId>(),
    );
    d.insert("RawCellId".into(),json!({"type":"string","format":"uuid","not":{"const":"00000000-0000-0000-0000-000000000000"},"description":"Raw non-nil UUID inside SemanticIdentity; no asset/project prefix."}));
    d.insert(
        "SemanticSessionId".into(),
        typed_id::<cell_semantics::SemanticSessionId>(),
    );
    d.insert("AuthorContext".into(), object(json!({
        "host_startup":{"type":"string","format":"uuid"},
        "session_generation":{"type":"integer","minimum":0,"maximum":u64::MAX},
        "project":typed_id::<db::ProjectId>(),
        "published_revision":{"type":"integer","minimum":0,"maximum":u64::MAX},
        "author_cursor":nullable(object(json!({"session":typed_id::<cell_project::ProjectEditSessionId>(),"seq":{"type":"integer","minimum":0,"maximum":u64::MAX}}), &["session","seq"]))
    }), &["host_startup","session_generation","project","published_revision","author_cursor"]));
    d.insert(
        "ProjectRevision".into(),
        json!({"type":"integer","minimum":0,"maximum":u64::MAX}),
    );
    d.insert(
        "SemanticName".into(),
        json!({"type":"string","pattern":"^[a-z][a-z0-9_]*(\\.[a-z][a-z0-9_]*)+$"}),
    );
    d.insert("AssetPath".into(),json!({"type":"string","minLength":1,"description":"Normalized project-relative AssetPath. No absolute path, parent traversal or OS file handles; formal AssetPath validator is authoritative."}));
    let entry = json!({"oneOf":[variant("entry","project",json!({"id":reference("ProjectId")}),&["id"]),variant("entry","folder",json!({"path":reference("AssetPath")}),&["path"]),variant("entry","asset",json!({"id":reference("AssetId")}),&["id"])]});
    d.insert("ProjectEntryRef".into(), entry);
    d.insert("AssetKind".into(),json!({"oneOf":[{"enum":["document","blueprint","scene","prefab","effect","model","material","texture","animation","audio","font","image","presentation","binary"]},object(json!({"custom":{"type":"string","minLength":1}}),&["custom"])]}));
    d.insert("SemanticRef".into(),object(json!({"kind":reference("SemanticName"),"identity":{"oneOf":[variant("identity","persistent",json!({"id":reference("RawCellId")}),&["id"]),variant("identity","runtime",json!({"session":reference("SemanticSessionId"),"local":{"type":"string"}}),&["session","local"]),variant("identity","document_path",json!({"document":reference("RawCellId"),"path":{"type":"string","minLength":1,"description":"Exact current SemanticPath; use the complete reference returned by query."}}),&["document","path"])]}}),&["kind","identity"]));
    d.insert("SemanticValue".into(),json!({"oneOf":[variant("kind","null",json!({}),&[]),scalar("bool",json!({"type":"boolean"})),scalar("integer",json!({"type":"integer","minimum":i64::MIN,"maximum":i64::MAX})),scalar("number",json!({"type":"number","description":"Finite f64; NaN and infinities are unavailable in JSON."})),scalar("text",json!({"type":"string"})),scalar("list",array(reference("SemanticValue"))),scalar("object",json!({"type":"object","propertyNames":reference("SemanticName"),"additionalProperties":reference("SemanticValue")})),scalar("reference",reference("SemanticRef"))]}));
    d.insert("SemanticActionRequest".into(),object(json!({"request_id":reference("SemanticRequestId"),"target":reference("SemanticRef"),"operation":reference("SemanticName"),"arguments":{"type":"object","propertyNames":reference("SemanticName"),"properties":{"ui.slot":reference("SlotValueStoredSlot")},"additionalProperties":reference("SemanticValue")},"expected_revision":nullable(reference("ProjectRevision")),"dry_run":{"type":"boolean"}}),&["request_id","target","operation","arguments","expected_revision","dry_run"]));
    d.insert("ProjectImportFile".into(),object(json!({"name":{"type":"string"},"bytes":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255},"description":"Encoded request still obeys the bridge 4 MiB limit."}}),&["name","bytes"]));
    d.insert(
        "ProjectSettings".into(),
        object(
            json!({
                "name":{"type":"string"},"author":{"type":"string"},
                "description":{"type":"string"},"version":{"type":"string"},
                "icon":{"type":"string"},"raytracing_enabled":{"type":"boolean"},"main":nullable(reference("AssetId"))
            }),
            &["name", "author", "description", "version", "icon", "raytracing_enabled", "main"],
        ),
    );
    let mut commands = vec![
        command(
            "update_project_settings",
            json!({"settings":reference("ProjectSettings"),"expected_manifest":{"type":"string","pattern":"^blob:[0-9a-fA-F]{64}$","description":"Exact manifest_hash from the original formal project.settings result. Complete settings replacement; no implicit save or fresh hash lookup."}}),
            &["settings", "expected_manifest"],
        ),
        command(
            "create_folder",
            json!({"parent":reference("ProjectEntryRef"),"name":{"type":"string"}}),
            &["parent", "name"],
        ),
        command(
            "create_asset",
            json!({"parent":reference("ProjectEntryRef"),"name":{"type":"string"},"kind":reference("AssetKind")}),
            &["parent", "name", "kind"],
        ),
        command(
            "rename_entry",
            json!({"target":reference("ProjectEntryRef"),"name":{"type":"string"}}),
            &["target", "name"],
        ),
        command(
            "move_entries",
            json!({"targets":array(reference("ProjectEntryRef")),"destination":reference("ProjectEntryRef")}),
            &["targets", "destination"],
        ),
        command(
            "duplicate_assets",
            json!({"assets":array(reference("AssetId")),"destination":reference("ProjectEntryRef")}),
            &["assets", "destination"],
        ),
        command(
            "delete_entries",
            json!({"targets":array(reference("ProjectEntryRef"))}),
            &["targets"],
        ),
        command(
            "restore_entries",
            json!({"targets":array(reference("ProjectEntryRef"))}),
            &["targets"],
        ),
        command(
            "import_resource_graph",
            json!({"destination":reference("ProjectEntryRef")}),
            &["destination"],
        ),
        command(
            "import_files",
            json!({"destination":reference("ProjectEntryRef"),"files":array(reference("ProjectImportFile"))}),
            &["destination", "files"],
        ),
        command(
            "replace_asset_content",
            json!({"asset":reference("AssetId"),"role":{"type":"string"},"bytes":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255}}}),
            &["asset", "role", "bytes"],
        ),
        command(
            "set_entrypoint",
            json!({"role":{"type":"string","pattern":"^[A-Za-z0-9_.-]{1,128}$","description":"main requires a registered runnable-kind policy; null asset clears the assignment."},"asset":nullable(reference("AssetId"))}),
            &["role", "asset"],
        ),
        command(
            "apply_semantic_action",
            json!({"asset":reference("AssetId"),"request":reference("SemanticActionRequest")}),
            &["asset", "request"],
        ),
        command(
            "extract_domain_artifact",
            json!({"asset":reference("AssetId"),"request":reference("SemanticActionRequest"),"destination":reference("ProjectEntryRef"),"name":{"type":"string","minLength":1},"pin_new_reference":{"type":"boolean"}}),
            &[
                "asset",
                "request",
                "destination",
                "name",
                "pin_new_reference",
            ],
        ),
        command(
            "commit_working_copy",
            json!({"asset":reference("AssetId"),"message":{"type":"string"}}),
            &["asset", "message"],
        ),
        command(
            "create_checkpoint",
            json!({"message":{"type":"string"}}),
            &["message"],
        ),
        command(
            "restore_checkpoint",
            json!({"checkpoint":reference("ProjectCheckpointId")}),
            &["checkpoint"],
        ),
    ];
    for tag in [
        "undo",
        "redo",
        "save_all",
        "reload_external_changes",
        "close_project",
    ] {
        commands.push(command(tag, json!({}), &[]));
    }
    let mut bridge_action = d["SemanticActionRequest"].clone();
    bridge_action["properties"]["expected_revision"] = reference("ProjectRevision");
    bridge_action["properties"]["dry_run"] = json!({"const":false});
    let mut extraction_action = bridge_action.clone();
    extraction_action["properties"]["operation"] = json!({"const":"behavior.extract_shared"});
    extraction_action["properties"]["arguments"] = object(json!({}), &[]);
    extraction_action["properties"]["target"]["description"] = json!(
        "Complete current behavior.attachment reference from query; caller never supplies Library body bytes."
    );
    d.insert("BridgeExtractionActionRequest".into(), extraction_action);
    d.insert("BridgeSemanticActionRequest".into(), bridge_action);
    let prepared: Vec<_> = commands
        .iter()
        .filter(|v| prepare_tags().contains(&v["properties"]["command"]["const"].as_str().unwrap()))
        .cloned()
        .map(|mut command| {
            if command["properties"]["command"]["const"] == "apply_semantic_action" {
                command["properties"]["request"] = reference("BridgeSemanticActionRequest");
            }
            if command["properties"]["command"]["const"] == "extract_domain_artifact" {
                command["properties"]["request"] = reference("BridgeExtractionActionRequest");
            }
            command
        })
        .collect();
    d.insert("ProjectCommand".into(), json!({"oneOf":commands}));
    d.insert("BridgePreparedCommand".into(), json!({"oneOf":prepared}));
    slots(&mut d);
    behavior_arguments(&mut d);
    d
}
fn behavior_object(properties: Value, required: &[&str]) -> Value {
    scalar("object", object(properties, required))
}
fn behavior_arguments(d: &mut Map<String, Value>) {
    d.insert("ImportId".into(), typed_id::<blueprint_editor::ImportId>());
    let named = behavior_object(
        json!({"behavior.named_type":scalar("text",reference("TypeId"))}),
        &["behavior.named_type"],
    );
    let imported = behavior_object(
        json!({"behavior.imported_type":behavior_object(json!({"behavior.import":scalar("text",reference("ImportId")),"behavior.type_id":scalar("text",reference("TypeId"))}),&["behavior.import","behavior.type_id"])}),
        &["behavior.imported_type"],
    );
    d.insert("BehaviorNominalTypeArgument".into(),json!({"oneOf":[named.clone(),imported.clone()],"description":"Namespaced PinType serialization from trusted formal query. Retain complete declaration/import ownership; don't invent IDs."}));
    d.insert("BehaviorTypeArgument".into(),json!({"oneOf":[scalar("text",json!({"enum":["boolean","integer","number","string","text","name","color","vector","object","handle","resource","any"]})),named,imported]}));
    let ty = reference("BehaviorTypeArgument");
    let kind = |name: &str| scalar("text", json!({"const":name}));
    let leaf = |name: &str, value: Value| {
        behavior_object(
            json!({"behavior.kind":kind(name),"behavior.value":value}),
            &["behavior.kind", "behavior.value"],
        )
    };
    let number = scalar("number", json!({"type":"number"}));
    d.insert("BehaviorAuthorValueArgument".into(),json!({"oneOf":[
        leaf("integer",scalar("integer",json!({"type":"integer","minimum":i64::MIN,"maximum":i64::MAX}))),
        leaf("number",number.clone()),leaf("boolean",scalar("bool",json!({"type":"boolean"}))),
        leaf("string",scalar("text",json!({"type":"string"}))),leaf("text",scalar("text",json!({"type":"string"}))),leaf("name",scalar("text",json!({"type":"string"}))),
        leaf("color",scalar("list",vector(number.clone(),4))),leaf("vector",scalar("list",vector(number,3))),
        leaf("array",behavior_object(json!({"behavior.type":reference("BehaviorNominalTypeArgument"),"behavior.items":scalar("list",json!({"type":"array","maxItems":4096,"items":reference("BehaviorAuthorValueArgument")}))}),&["behavior.type","behavior.items"])),
        leaf("struct",behavior_object(json!({"behavior.type":reference("BehaviorNominalTypeArgument"),"behavior.fields":scalar("list",json!({"type":"array","maxItems":256,"items":behavior_object(json!({"behavior.id":scalar("text",reference("FieldId")),"behavior.value":reference("BehaviorAuthorValueArgument")}),&["behavior.id","behavior.value"])}))}),&["behavior.type","behavior.fields"])),
        leaf("enum",behavior_object(json!({"behavior.type":reference("BehaviorNominalTypeArgument"),"behavior.variant":scalar("text",reference("VariantId"))}),&["behavior.type","behavior.variant"])),
        leaf("binding",scalar("text",reference("BindingId"))),behavior_object(json!({"behavior.kind":kind("none"),"behavior.value":variant("kind","null",json!({}),&[])}),&["behavior.kind"])
    ],"description":"Formal namespaced SemanticValue argument, not the raw internal AuthorValue kind/value serde DTO. Binding must already be declared in the same Definition."}));
    d.insert("BehaviorPortArguments".into(),scalar("list",json!({"type":"array","maxItems":256,"items":behavior_object(json!({"behavior.name":scalar("text",json!({"type":"string"})),"behavior.type":ty,"behavior.port":scalar("reference",reference("SemanticRef"))}),&["behavior.name","behavior.type"])})));
    d.insert("BehaviorResourceArgument".into(),behavior_object(json!({"behavior.asset":scalar("text",reference("AssetId")),"behavior.pinned_revision":scalar("text",reference("AssetRevisionId")),"behavior.expected_kind":scalar("text",json!({"type":"string","enum":["binary","blueprint","blueprint_library","ui","scene","prefab","animation","model","material","texture","cell.effect","gaussian-splat"]}))}),&["behavior.asset"]));
    for request in ["SemanticActionRequest", "BridgeSemanticActionRequest"] {
        for (argument, definition) in [
            ("behavior.value", "BehaviorAuthorValueArgument"),
            ("behavior.inputs", "BehaviorPortArguments"),
            ("behavior.outputs", "BehaviorPortArguments"),
            ("behavior.resource", "BehaviorResourceArgument"),
        ] {
            d.get_mut(request).expect("formal semantic request schema")["properties"]["arguments"]
                ["properties"][argument] = reference(definition);
        }
    }
}
fn slots(d: &mut Map<String, Value>) {
    let nonnegative = json!({"type":"number","minimum":0,"maximum":f32::MAX});
    let fraction = json!({"type":"number","minimum":0,"maximum":1,"description":"Normalized fraction; 0.5 means 50 percent."});
    let finite = json!({"type":"number","minimum":-f32::MAX,"maximum":f32::MAX});
    d.insert("StoredLength".into(),json!({"oneOf":[variant("unit","auto",json!({}),&[]),variant("unit","pixels",json!({"value":nonnegative}),&["value"]),variant("unit","percent",json!({"value":fraction}),&["value"])]}));
    d.insert(
        "StoredAlign".into(),
        json!({"type":"string","enum":["start","center","end","stretch"]}),
    );
    d.insert("StoredItemLayout".into(),object(json!({"width":reference("StoredLength"),"height":reference("StoredLength"),"min":vector(nonnegative.clone(),2),"max":vector(nullable(nonnegative.clone()),2),"margin":vector(nonnegative.clone(),4)}),&["width","height","min","max","margin"]));
    d.insert("StoredAnchorAxis".into(),json!({"oneOf":[variant("kind","point",json!({"at":fraction,"offset":finite}),&["at","offset"]),variant("kind","stretch",json!({"min":fraction,"max":fraction,"start_inset":nonnegative,"end_inset":nonnegative}),&["min","max","start_inset","end_inset"])]}));
    d.insert("StoredDockSize".into(),json!({"oneOf":[variant("unit","pixels",json!({"value":nonnegative}),&["value"]),variant("unit","fraction",json!({"value":fraction}),&["value"])]}));
    let slot = json!({"oneOf":[
        variant("kind","content",json!({}),&[]),
        variant("kind","anchor",json!({"item":reference("StoredItemLayout"),"x":reference("StoredAnchorAxis"),"y":reference("StoredAnchorAxis"),"pivot":vector(fraction.clone(),2)}),&["item","x","y","pivot"]),
        variant("kind","overlay",json!({"item":reference("StoredItemLayout"),"horizontal":reference("StoredAlign"),"vertical":reference("StoredAlign")}),&["item","horizontal","vertical"]),
        variant("kind","linear",json!({"item":reference("StoredItemLayout"),"grow":nonnegative,"cross_align":reference("StoredAlign")}),&["item","grow","cross_align"]),
        variant("kind","grid",json!({"row":{"type":"integer","minimum":0,"maximum":u16::MAX},"column":{"type":"integer","minimum":0,"maximum":u16::MAX},"item":reference("StoredItemLayout"),"horizontal":reference("StoredAlign"),"vertical":reference("StoredAlign")}),&["row","column","item","horizontal","vertical"]),
        variant("kind","wrap",json!({"item":reference("StoredItemLayout")}),&["item"]),
        variant("kind","dock",json!({"region":{"type":"string","enum":["top","bottom","left","right","center"]},"size":reference("StoredDockSize"),"min_size":nonnegative,"max_size":nullable(nonnegative),"resizable":{"type":"boolean"},"item":reference("StoredItemLayout"),"horizontal":reference("StoredAlign"),"vertical":reference("StoredAlign")}),&["region","size","min_size","max_size","resizable","item","horizontal","vertical"])
    ]});
    d.insert("StoredSlot".into(), slot);
    for name in [
        "StoredLength",
        "StoredAlign",
        "StoredItemLayout",
        "StoredAnchorAxis",
        "StoredDockSize",
        "StoredSlot",
    ] {
        let encoded = slot_value(&d[name]);
        d.insert(format!("SlotValue{name}"), encoded);
    }
}
/// The formal ui.slot argument is SemanticValue with each object key in the ui namespace.
/// It is not the raw StoredSlot JSON and is not a list of attribute key/value pairs.
fn slot_value(raw: &Value) -> Value {
    if let Some(name) = raw.get("$ref").and_then(Value::as_str) {
        return reference(&format!("SlotValue{}", name.trim_start_matches("#/$defs/")));
    }
    if let Some(items) = raw.get("oneOf").and_then(Value::as_array) {
        return json!({"oneOf":items.iter().map(slot_value).collect::<Vec<_>>()});
    }
    if raw["type"] == "object" {
        let properties: Map<String, Value> = raw["properties"]
            .as_object()
            .unwrap()
            .iter()
            .map(|(key, value)| (format!("ui.{key}"), slot_value(value)))
            .collect();
        let required: Vec<String> = raw["required"]
            .as_array()
            .unwrap()
            .iter()
            .map(|key| format!("ui.{}", key.as_str().unwrap()))
            .collect();
        return scalar(
            "object",
            json!({"type":"object","properties":properties,"required":required,"additionalProperties":false}),
        );
    }
    if raw["type"] == "array" {
        let mut value = raw.clone();
        value["items"] = slot_value(&raw["items"]);
        return scalar("list", value);
    }
    if raw["type"] == "null" {
        return variant("kind", "null", json!({}), &[]);
    }
    if raw["type"] == "boolean" {
        return scalar("bool", raw.clone());
    }
    if raw["type"] == "number" {
        let mut integer = raw.clone();
        integer["type"] = json!("integer");
        return json!({"oneOf":[scalar("number",raw.clone()),scalar("integer",integer)]});
    }
    if raw["type"] == "integer" {
        return scalar("integer", raw.clone());
    }
    scalar("text", raw.clone())
}
/// Declarative ABI inventory. Actual supported operations come from the runtime Host.
fn program_inventory() -> Value {
    use blueprint_editor::NodeTemplate;
    let specs = blueprint::builtin_operation_specs();
    let registry = blueprint_editor::BlueprintNodeRegistry::new();
    let templates: Vec<_> = registry.definitions().iter().map(|d| {
        let configuration = match d.template {
            NodeTemplate::GetVariable | NodeTemplate::SetVariable | NodeTemplate::GetLocal | NodeTemplate::SetLocal | NodeTemplate::EventParameter
            | NodeTemplate::GetBinding | NodeTemplate::EmitEvent | NodeTemplate::WaitEvent
            | NodeTemplate::CallFunction | NodeTemplate::CallTask => Some(json!({
                "property":"blueprint.symbol", "value_kind":"reference",
                "discovery":"Read the node blueprint.symbol_schema, query the referenced definition/entry graph and choose a matching complete SemanticRef. Never construct a choice from UUID text."})),
            NodeTemplate::PublicCall | NodeTemplate::GetPublicProperty | NodeTemplate::SetPublicProperty | NodeTemplate::SubscribePublicSignal => Some(json!({"property":"blueprint.symbol","value_kind":"reference","discovery":"Select a complete imported public interface reference from blueprint.symbol_schema. Host endpoint comes from the instance Slot binding; code declaration remains qualified to the Library. SubscribePublicSignal additionally selects blueprint.receiver_event from its formal choices."})),
            NodeTemplate::HostQuery | NodeTemplate::HostCommand | NodeTemplate::HostTask => Some(json!({
                "property":"blueprint.host_signature", "value_kind":"object",
                "discovery":"Read blueprint.host_signature_schema then the referenced behavior.host_operations catalog. Select matching kind and exact operation/version.",
                "example":{"kind":"object","value":{"blueprint.host_operation":{"kind":"text","value":"runtime.log"},"blueprint.host_version":{"kind":"integer","value":1}}}})),
            NodeTemplate::ArrayMake | NodeTemplate::ArrayGet | NodeTemplate::ArraySet | NodeTemplate::StructMake | NodeTemplate::StructGet | NodeTemplate::StructSet | NodeTemplate::EnumConst | NodeTemplate::EnumIs | NodeTemplate::ForEach => Some(json!({"properties":["blueprint.collection_type","blueprint.collection_field","blueprint.collection_variant","blueprint.collection_body","blueprint.collection_count"],"discovery":"Use the node's formal parameter affordance and complete type/field/variant/entry references returned by query; selected member IDs and stable pins belong to the frozen type/graph. Refresh query after configuration; no raw UUID strings."})),
            template if template.has_editable_flow_outputs() => Some(json!({
                "property": "blueprint.flow_outputs",
                "value_kind": "object",
                "actions": {
                    "add": {"flow.action": "add"},
                    "remove": {"flow.action": "remove", "flow.key": "integer"},
                    "rename": {"flow.action": "rename", "flow.key": "integer", "flow.value": "text (Switch on String)"},
                    "start_index": {"flow.action": "start_index", "flow.value": "integer (Switch on Int)"},
                    "has_default": {"flow.action": "has_default", "flow.value": "bool (Switch)"},
                    "case_sensitive": {"flow.action": "case_sensitive", "flow.value": "bool (Switch on String)"}
                },
                "discovery": "从当前节点 blueprint.value 的 JSON 文本读取 value.outputs[].key。删除按稳定键选中引脚，同时移除该引脚上的连线。"
            })),
            NodeTemplate::MathExpression => Some(json!({
                "property": "blueprint.math_expression",
                "value_kind": "text",
                "examples": ["y=ax^2+bx+c", "y=a(x-h)^2+k", "y=a(x-x_1)(x-x_2)"],
                "discovery": "单等号公式中左侧变量为输出标签（固定键 result），右侧按数学语法解析，支持隐式乘法、指数、数字下标、分数和根号。输入 x 优先，其余按首次出现排列。无赋值等号的程序表达式支持算术、比较、逻辑、向量与常用数学函数，使用 ** 乘方。修改后重新查询引脚，移除或变更类型的引脚会断开连线。"
            })),
            NodeTemplate::Convert => Some(json!({"property":"blueprint.conversion_type", "value_kind":"text", "choices_property":"blueprint.conversion_choices"})),
            NodeTemplate::Compare => Some(json!({"property":"blueprint.comparison", "value_kind":"text", "choices_property":"blueprint.comparison_choices"})),
            NodeTemplate::Return => Some(json!({"discovery":"Output pins derive from the current entry interface. Query current node pins after interface changes."})),
            _ => None,
        };
        json!({"template":d.template,"kind":d.kind,"label":d.label,"description":d.description,
            "intent":d.intent.label(),"category":d.category.label(),"aliases":d.aliases,
            "requires_definition_context":d.template.requires_definition_context(),
            "dynamic_signature":d.template.has_dynamic_signature(),"configuration":configuration,
            "ports":d.ports.iter().map(|p| json!({"key":p.key,"label":p.label,"type":p.data_type,"direction":p.direction})).collect::<Vec<_>>()})
    }).collect();
    let parameter = |p: &blueprint::HostParameter| {
        use blueprint::ValueType as T;
        let ty = match &p.ty {
            T::Int => "integer",
            T::Float => "number",
            T::Bool => "boolean",
            T::Str => "string",
            T::Text => "text",
            T::Color => "color",
            T::Name => "name",
            T::Vector => "vector",
            T::Object => "object",
            T::Handle => "handle",
            T::Resource => "resource",
            T::Bytes => "bytes",
            T::None => "none",
            T::Any => "any",
            T::Typed(_) => "nominal",
        };
        let kind = p.object_kind.map(blueprint::ObjectKind::identifier);
        let nominal = match &p.ty {
            T::Typed(key) => Some(match key.source.definition() {
                Some(source) => {
                    json!({"project":source.resource.project,"resource":source.resource.resource,"definition":source.definition,"type":key.id,"version":format!("{:?}",source.resource.version)})
                }
                None => {
                    json!({"source":super::debug_output::type_source(&key.source),"type":key.id})
                }
            }),
            _ => None,
        };
        json!({"name":p.name,"type":ty,"object_kind":kind,"nominal_type":nominal})
    };
    let budget = blueprint::ExecutionLimits::default();
    json!({
        "runtime_id_prefixes":{"run":blueprint::RunId::PREFIX,"owner":blueprint::OwnerId::PREFIX,"instance":blueprint::BehaviorInstanceId::PREFIX,"invocation":blueprint::InvocationId::PREFIX,"task":blueprint::TaskId::PREFIX,"frame":blueprint::FrameId::PREFIX,"host_task":blueprint::HostTaskId::PREFIX},
        "author_templates":templates,
        "builtin_function_libraries":crate::builtin_function_libraries::catalog().iter().map(|entry|json!({"library":entry.library.as_ref(),"reference":entry.reference})).collect::<Vec<_>>(),
        "function_library_authoring":{"operation":"blueprint.library_call_create","discovery":"Use exact library/reference from builtin_function_libraries and the current graph SemanticRef; submit through the same command.prepare/apply path as GUI. No direct author JSON writes.","production_effect":"compute_function_trusted_ui_number_function_and_exact_trusted_diagnostic_task"},
        "builtin_host_operation_specs":specs.iter().map(|s|json!({"operation":s.operation.identifier(),"version":s.version,"kind":s.kind,"inputs":s.inputs.iter().map(&parameter).collect::<Vec<_>>(),"outputs":s.outputs.iter().map(&parameter).collect::<Vec<_>>()})).collect::<Vec<_>>(),
        "host_author_inventory":blueprint_editor::behavior::host_operation_inventory(&specs).expect("formal built-in Host signatures"),
        "host_support":{"catalog_is_runtime_availability":false,"status":"registered_host_required", "requirement":"M4-M6 UI/Scene/Animator/AudioSource Hosts are installed by the application; compiler/runtime still validate exact operation/version/kind/signature against the selected registered Host. Use current document behavior.host_operations; a static ABI alone does not guarantee availability."},
        "author_route":{"create":"ApplySemanticAction / blueprint.node_create using the discovered graph affordance and template kind", "configure":"ApplySemanticAction / blueprint.property_set with blueprint.property_name: Text and blueprint.property_value: SemanticValue on the complete node reference", "refresh":"After successful configuration, query new pins and complete identities before blueprint.connect; dynamic signatures are authoritative and incompatible existing edges cause NeedsRebind, never silently removed.", "receipt":"prepare, review, apply then operation.ack for each determinate terminal receipt"},
        "formats":crate::format_registry::current_inventory(),
        "execution_budget":{"steps_per_invocation":budget.steps,"call_depth":budget.depth,"retained_bytes_per_invocation":budget.retained_bytes,"single_value_bytes":budget.value_bytes,"scope":"Shared across Yield, suspension, resume and child calls; scheduler slices never reset these limits."},
        "value_identity":"Live object handles carry run/owner/object category/generation; resource values carry frozen project/resource/version identity. Object or UUID strings are not live handles. Bindings resolve inside the registered instance.",
        "runtime_contract":"Effects require flow activation; query and variable reads invalidate on state epoch. Functions may Yield but cannot suspend; tasks/handlers may wait. Private variables and lifecycle events are owner scoped, cross-instance events require an exported interface. No runtime author document mutation."
    })
}
pub fn bundle() -> Value {
    let limits = blueprint_editor::DefinitionLimits::default();
    let mut bundle = json!({"$defs":defs(),"recognized_prepare_commands":prepare_tags(),"supported_prepare_commands":[],"prepare_support_semantics":"recognized wire shapes do not imply current Session producer or authorization","semantic_schema_version":cell_semantics::SEMANTIC_SCHEMA_VERSION,"asset_query_schema_version":cell_project::ASSET_QUERY_SCHEMA_VERSION,"slot_argument_definition":"SlotValueStoredSlot","typed_id_prefixes":{"project":db::ProjectId::PREFIX,"asset":db::AssetId::PREFIX,"asset_revision":db::AssetRevisionId::PREFIX,"ui_node":ui_editor::UiNodeId::PREFIX,"blueprint_node":blueprint_editor::BlueprintNodeId::PREFIX,"blueprint_pin":blueprint_editor::BlueprintPinId::PREFIX,"blueprint_definition":blueprint_editor::DefinitionId::PREFIX,"blueprint_graph":blueprint_editor::GraphId::PREFIX,"blueprint_binding":blueprint_editor::BindingId::PREFIX,"blueprint_variable":blueprint_editor::VariableId::PREFIX,"blueprint_event":blueprint_editor::EventId::PREFIX,"blueprint_export":blueprint_editor::ExportId::PREFIX,"blueprint_port":blueprint_editor::PortId::PREFIX,"blueprint_handler":blueprint_editor::HandlerId::PREFIX,"semantic_request":cell_semantics::SemanticRequestId::PREFIX,"semantic_session":cell_semantics::SemanticSessionId::PREFIX,"checkpoint":db::ProjectCheckpointId::PREFIX},"author_semantic_request":{"expected_revision":"required exact document revision, not null","dry_run":false},"slot_rules":{"units":"pixels use logical pixels; percent/fraction/anchor/pivot values are normalized 0..1","margin_order":["left","top","right","bottom"],"array_limits":"min/max are width,height pairs; null means no maximum","cross_fields":"max >= min; stretched anchor min < max and corresponding item length Auto; Dock Center uses pixels 0, min 0, max null, resizable false; Slot kind must match parent child policy"},"behavior_argument_definitions":{"behavior.value":"BehaviorAuthorValueArgument","behavior.inputs":"BehaviorPortArguments","behavior.outputs":"BehaviorPortArguments","behavior.resource":"BehaviorResourceArgument"},"behavior_budget":{"graphs":limits.graphs,"nodes":limits.nodes,"connections":limits.connections,"text_bytes":limits.text_bytes,"declarations":limits.declarations,"ports":limits.ports},"validation":"Wire shapes do not replace domain validation, authorization, policy, revision or layout compatibility."});
    bundle["project_folders_sources"] = json!({
        "method":"project_folders_source",
        "query":object(json!({
            "project":typed_id::<db::ProjectId>(),
            "expected_revision":{"type":"integer","minimum":0},
            "expected_cursor":object(json!({
                "session":typed_id::<cell_project::ProjectEditSessionId>(),
                "seq":{"type":"integer","minimum":0}
            }), &["session","seq"]),
            "source":{"enum":["author","selected_saved","published"]}
        }), &["project","expected_revision","expected_cursor","source"]),
        "coverage":"folders_only",
        "complete_saved_explorer":false,
        "source_identity":"source_token identifies the typed folder projection; folders_token and archive_token bind the actual roots without asserting durable CAS bytes",
        "deleted_subtrees":"all archived Folder targets projected to their original root and complete sorted folder paths, including entries containing assets; asset metadata is available through project_resource_archive_source",
        "trash_scope":"folder path projection only; formal Restore discovery uses project_resource_archive_source",
        "named_command":"project folders accepts query without source; --project --source saved selects selected_saved; published requires an explicit typed request",
        "observation_only":true
    });
    bundle["project_folders_sources"]["limits"] = project_folders_limits();
    bundle["project_folder_authoring"] = project_folder_authoring_profile();
    bundle["project_asset_paths_sources"] = json!({
        "method":"project_asset_paths_source",
        "query":object(json!({
            "project":typed_id::<db::ProjectId>(),
            "expected_revision":{"type":"integer","minimum":0},
            "expected_cursor":object(json!({
                "session":typed_id::<cell_project::ProjectEditSessionId>(),
                "seq":{"type":"integer","minimum":0}
            }), &["session","seq"]),
            "source":{"enum":["author","selected_saved","published"]}
        }), &["project","expected_revision","expected_cursor","source"]),
        "coverage":"asset_paths_only",
        "complete_saved_explorer":false,
        "complete_asset_lifecycle_inventory":false,
        "records":"complete bounded AssetId-sorted projection of asset/path/display_name for the exact source owner set",
        "source_identity":"source_token identifies only the typed sorted path projection; catalog_token binds the exact source raw Catalog and can differ while paths are equal",
        "explicit_root":"all integrated source inventories have required original Catalog roots; no selected-to-author fallback",
        "source_semantics":"selected_saved follows logical UndoSave selection; published follows the physical PublishedCommit; neither is inferred from legacy asset-list Saved",
        "legacy_asset_list_saved":"published",
        "named_command":"use the existing raw typed request command",
        "observation_only":true
    });
    bundle["project_asset_path_authoring"] = project_asset_path_authoring_profile();
    bundle["project_resource_archive_sources"] = json!({
        "method":"project_resource_archive_source",
        "query":object(json!({
            "project":typed_id::<db::ProjectId>(),
            "expected_revision":{"type":"integer","minimum":0},
            "expected_cursor":object(json!({
                "session":typed_id::<cell_project::ProjectEditSessionId>(),
                "seq":{"type":"integer","minimum":0}
            }), &["session","seq"]),
            "source":{"enum":["author","selected_saved","published"]}
        }), &["project","expected_revision","expected_cursor","source"]),
        "coverage":"metadata_only",
        "complete_archive":true,
        "complete_saved_explorer":false,
        "entries":"complete bounded typed targets, folder paths and AssetId/path/display_name summaries; no author body or revision pin",
        "authorization":"current project.view and every archived asset.view; any denial rejects the complete result, never filters it",
        "source_identity":"source_token identifies only the canonical typed projection; archive_token binds the actual Archive root",
        "restore_discovery":"use exact target from this original source; never inspect disk or CAS to guess graveyard contents",
        "retired_orphans":"identity-only retired records are excluded and cannot be restored through this query",
        "context":"exact project, Published revision, author cursor and source; Host returns original AuthorContext and rechecks read window",
        "named_command":"use the existing raw typed request command",
        "observation_only":true
    });
    bundle["project_asset_lifecycle_authoring"] = project_asset_lifecycle_authoring_profile();
    bundle["project_settings_sources"] = json!({
        "method":"project_settings_source",
        "query":object(json!({
            "project":typed_id::<db::ProjectId>(),
            "expected_revision":{"type":"integer","minimum":0},
            "expected_cursor":object(json!({
                "session":typed_id::<cell_project::ProjectEditSessionId>(),
                "seq":{"type":"integer","minimum":0}
            }), &["session","seq"]),
            "source":{"enum":["author","selected_saved","published"]}
        }), &["project","expected_revision","expected_cursor","source"]),
        "source_identity":"source_token is the exact Settings object digest; selected_saved follows UndoSave, published follows the physical PublishedCommit",
        "observation_only":true
    });
    bundle["view_intent"] = view_intent();
    bundle["model_preview"] = super::model_preview_protocol::bundle();
    bundle["function_packages"] = json!({"tools":super::import_protocol::inputs().into_iter().filter(|(name, ..)| !name.starts_with("resource.import3d.")).map(|(name,description,schema)|json!({"name":name,"description":description,"inputSchema":schema})).collect::<Vec<_>>()});
    bundle["import3d"] = json!({"tools":super::import_protocol::inputs().into_iter().filter(|(name, ..)| name.starts_with("resource.import3d.")).map(|(name,description,schema)|json!({"name":name,"description":description,"inputSchema":schema})).collect::<Vec<_>>()});
    bundle["editor_ui"] = json!({"tools":super::editor_ui_protocol::inputs().into_iter().map(|(name,description,schema,_)|json!({"name":name,"description":description,"inputSchema":schema})).collect::<Vec<_>>(),"limits":super::editor_ui_protocol::limits()});
    bundle["project_lifecycle"] = json!({"tools":super::lifecycle_protocol::inputs().into_iter().map(|(name,description,schema)|json!({"name":name,"description":description,"inputSchema":schema})).collect::<Vec<_>>()});
    bundle["runtime"] = super::runtime_schema::bundle();
    bundle["runtime"]["tools"].as_array_mut().unwrap().extend(
        debug_inspection_inputs().into_iter().map(|(name, description, schema, read_only)|
            json!({"name":name,"description":description,"inputSchema":schema,"read_only":read_only})),
    );
    bundle["runtime"]["debug_inspection"] = debug_inspection_bundle();
    bundle["project_breakpoints"] = json!({
        "tools":super::breakpoint_protocol::inputs().into_iter().map(|(name,description,schema,_)|json!({"name":name,"description":description,"inputSchema":schema})).collect::<Vec<_>>(),
        "reply_contract":"accepted acknowledges the Controller configuration only. persistence reports Controller phase, generation, saved_generation, writer_generation and error separately. Runtime binding reports preserve desired_config_generation and reported_config_generation; matching generations do not acknowledge installation. page_records.record_index references records in this response.",
        "pagination":"Start at offset 0; pass the returned config_generation as expected_config_generation on every continuation page. Session generation and project are always required."
    });
    bundle["strict_author_context"] = json!({"enabled":true,"request":{"method":"checked","required":["expected_context","request"],"nested_checked":false},"writes":["prepare","apply","save_all","save_document","history"],"query_results":["query","discover","catalog","entrypoint"],"context":"AuthorContext from this exact authorized read; missing or stale contexts are rejected. The context is response metadata, never author document content."});
    #[cfg(feature = "memory-authoring-test")]
    {
        bundle["session_result"] = session_result_input();
    }
    bundle["m7_authoring"] = m7_inventory();
    bundle["blueprint_program"] = program_inventory();
    bundle["behavior_operation_schema"] =
        serde_json::to_value(blueprint_editor::behavior::behavior_operation_schema())
            .expect("formal shared behavior schema");
    bundle
}
pub fn author_context_input() -> Value {
    defs()
        .remove("AuthorContext")
        .expect("author context schema")
}
/// Copy result_query from the original prepared review. Its PrincipalContext is
/// evidence to compare, never authority chosen by the caller.
#[cfg(feature = "memory-authoring-test")]
pub fn session_result_input() -> Value {
    let cursor = object(
        json!({"session":typed_id::<cell_project::ProjectEditSessionId>(),"seq":{"type":"integer","minimum":0}}),
        &["session", "seq"],
    );
    let request = object(
        json!({
            "command_id":typed_id::<cell_project::ProjectCommandId>(),
            "expected_revision":{"type":"integer","minimum":0},
            "principal":{"type":"object","description":"Exact original bound PrincipalContext copied from result_query; never grants caller authority"},
            "label":{"type":"string"},"merge_key":{"type":["string","null"]},"dry_run":{"type":"boolean"},
            "command":reference("ProjectCommand")
        }),
        &[
            "command_id",
            "expected_revision",
            "principal",
            "label",
            "merge_key",
            "dry_run",
            "command",
        ],
    );
    let binding = json!({"oneOf":[
        variant("kind","author",json!({"request":object(json!({"command":request,"expected":cursor}),&["command","expected"])}),&["request"]),
        variant("kind","save",json!({"request":request,"expected":cursor,"history":{"enum":["checkpoint","preserve"]}}),&["request","expected","history"])
    ]});
    let query = object(
        json!({"project":typed_id::<db::ProjectId>(),"original":binding,"max_bytes":{"type":"integer","minimum":1,"maximum":8*1024*1024}}),
        &["project", "original", "max_bytes"],
    );
    let mut input = object(
        json!({"method":{"const":"session_result"},"query":query}),
        &["method", "query"],
    );
    input["$defs"] = Value::Object(defs());
    input["description"] = json!(
        "Read the exact original Core result through the bound Session. Copy the original review.result_query; Unknown never means not executed, Expired retains a settled fact without a complete Diff. No Save, ACK or replay."
    );
    input
}

pub fn command_input() -> Value {
    let mut schema = object(
        json!({"command":reference("BridgePreparedCommand"),"label":{"type":"string","maxLength":1024},"expected_revision":reference("ProjectRevision"),"expected_context":reference("AuthorContext")}),
        &["command", "label", "expected_revision", "expected_context"],
    );
    schema["$defs"] = Value::Object(defs());
    schema
}

/// JSON Schema for local `--project --write` MCP `command.execute` tool arguments,
/// exposing the exact 7 `ProjectCommand` variants supported by terminal document projects.
pub fn local_command_execute_input() -> Value {
    const LOCAL_KINDS: [&str; 8] = [
        "create_asset",
        "create_folder",
        "rename_entry",
        "delete_entries",
        "set_entrypoint",
        "update_project_settings",
        "save_all",
        "apply_semantic_action",
    ];
    let mut definitions = defs();
    let local_variants: Vec<Value> = definitions
        .get("ProjectCommand")
        .and_then(|v| v.get("oneOf"))
        .and_then(Value::as_array)
        .map(|variants| {
            variants
                .iter()
                .filter(|variant| {
                    variant
                        .pointer("/properties/command/const")
                        .and_then(Value::as_str)
                        .is_some_and(|kind| LOCAL_KINDS.contains(&kind))
                })
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    definitions.insert(
        "LocalDocumentProjectCommand".into(),
        json!({"oneOf": local_variants}),
    );
    let mut schema = object(
        json!({
            "expected_revision": reference("ProjectRevision"),
            "command_id": reference("ProjectCommandId"),
            "command": reference("LocalDocumentProjectCommand")
        }),
        &["expected_revision", "command_id", "command"],
    );
    schema["$defs"] = Value::Object(definitions);
    schema
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    use cell_project::{ProjectCommand, ProjectEntryRef};
    fn resolve_references(value: &Value, definitions: &Map<String, Value>) {
        if let Some(path) = value.get("$ref").and_then(Value::as_str) {
            let name = path
                .strip_prefix("#/$defs/")
                .expect("local schema reference");
            assert!(definitions.contains_key(name), "missing {name}");
        }
        match value {
            Value::Array(values) => {
                for value in values {
                    resolve_references(value, definitions)
                }
            }
            Value::Object(values) => {
                for value in values.values() {
                    resolve_references(value, definitions)
                }
            }
            _ => {}
        }
    }
    #[test]
    fn complete_command_tags_prefixes_and_local_references_are_published() {
        let definitions = defs();
        resolve_references(&Value::Object(definitions.clone()), &definitions);
        let variants = definitions["ProjectCommand"]["oneOf"].as_array().unwrap();
        let names: std::collections::BTreeSet<_> = variants
            .iter()
            .map(|v| v["properties"]["command"]["const"].as_str().unwrap())
            .collect();
        assert_eq!(names.len(), 22);
        assert!(names.contains("update_project_settings"));
        assert!(names.contains("extract_domain_artifact"));
        assert_eq!(
            definitions["BridgePreparedCommand"]["oneOf"]
                .as_array()
                .unwrap()
                .len(),
            prepare_tags().len()
        );
        assert!(names.contains("set_entrypoint"));
        assert!(
            definitions["AssetId"]["pattern"]
                .as_str()
                .unwrap()
                .starts_with("^asset:")
        );
        assert!(
            definitions["SemanticRequestId"]["pattern"]
                .as_str()
                .unwrap()
                .starts_with("^semreq:")
        );
        assert_eq!(definitions["RawCellId"]["format"], "uuid");
    }
    #[test]
    fn each_formal_command_sample_roundtrips_and_matches_declared_required_fields() {
        let mut ids = cell_id::SystemIdGenerator;
        let asset = ids.generate::<db::AssetId>();
        let parent = ProjectEntryRef::Project { id: ids.generate() };
        let target = ProjectEntryRef::Asset { id: asset };
        let semantic = cell_semantics::SemanticActionRequest {
            request_id: ids.generate(),
            target: cell_semantics::SemanticRef::document_path(
                "ui.widget".parse().unwrap(),
                asset.into_raw(),
                cell_semantics::SemanticPath::new("ui/widget/uinode:example").unwrap(),
            ),
            operation: "ui.widget_create".parse().unwrap(),
            arguments: Default::default(),
            expected_revision: Some(0),
            dry_run: false,
        };
        let samples = vec![
            ProjectCommand::CreateFolder {
                parent: parent.clone(),
                name: "folder".into(),
            },
            ProjectCommand::CreateAsset {
                parent: parent.clone(),
                name: "UI".into(),
                kind: db::AssetKind::Custom("ui".into()),
            },
            ProjectCommand::RenameEntry {
                target: target.clone(),
                name: "renamed".into(),
            },
            ProjectCommand::MoveEntries {
                targets: vec![target.clone()],
                destination: parent.clone(),
            },
            ProjectCommand::DuplicateAssets {
                assets: vec![asset],
                destination: parent.clone(),
            },
            ProjectCommand::DeleteEntries {
                targets: vec![target.clone()],
            },
            ProjectCommand::RestoreEntries {
                targets: vec![target],
            },
            ProjectCommand::ImportResourceGraph {
                destination: parent.clone(),
            },
            ProjectCommand::ImportFiles {
                destination: parent.clone(),
                files: vec![cell_project::ProjectImportFile {
                    name: "bytes".into(),
                    bytes: vec![0, 255],
                }],
            },
            ProjectCommand::ReplaceAssetContent {
                asset,
                role: "source".into(),
                bytes: vec![1],
            },
            ProjectCommand::UpdateProjectSettings {
                settings: db::ProjectSettings {
                    raytracing_enabled: false,
                    name: "Formal settings".into(),
                    author: String::new(),
                    description: String::new(),
                    version: String::new(),
                    icon: "cube".into(),
                    main: Some(asset),
                },
                expected_manifest: db::BlobId::for_bytes(b"original manifest"),
            },
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(asset),
            },
            ProjectCommand::ApplySemanticAction {
                asset,
                request: semantic.clone(),
            },
            ProjectCommand::ExtractDomainArtifact {
                asset,
                request: cell_semantics::SemanticActionRequest {
                    operation: "behavior.extract_shared".parse().unwrap(),
                    ..semantic
                },
                destination: parent.clone(),
                name: "Shared Library".into(),
                pin_new_reference: true,
            },
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "save".into(),
            },
            ProjectCommand::Undo,
            ProjectCommand::Redo,
            ProjectCommand::CreateCheckpoint {
                message: "checkpoint".into(),
            },
            ProjectCommand::RestoreCheckpoint {
                checkpoint: ids.generate(),
            },
            ProjectCommand::SaveAll,
            ProjectCommand::ReloadExternalChanges,
            ProjectCommand::CloseProject,
        ];
        let definitions = defs();
        let variants = definitions["ProjectCommand"]["oneOf"].as_array().unwrap();
        for sample in samples {
            let encoded = serde_json::to_value(&sample).unwrap();
            let decoded: ProjectCommand = serde_json::from_value(encoded.clone()).unwrap();
            assert_eq!(decoded, sample);
            let shape = variants
                .iter()
                .find(|v| v["properties"]["command"]["const"] == encoded["command"])
                .unwrap();
            let keys = encoded.as_object().unwrap();
            assert!(
                keys.keys()
                    .all(|key| shape["properties"].get(key).is_some())
            );
            for required in shape["required"].as_array().unwrap() {
                assert!(keys.contains_key(required.as_str().unwrap()));
            }
        }
    }
    #[test]
    fn slot_wire_uses_semantic_objects_and_integer_grid_indices() {
        let definitions = defs();
        let raw = ui_editor::layout_document::StoredSlot::grid(0, 1);
        let semantic = ui_editor::UiProjectAdapter::slot_value(&raw).unwrap();
        let encoded = serde_json::to_value(semantic).unwrap();
        assert_eq!(encoded["kind"], "object");
        assert_eq!(
            encoded["value"]["ui.kind"],
            json!({"kind":"text","value":"grid"})
        );
        assert_eq!(encoded["value"]["ui.row"]["kind"], "integer");
        assert_eq!(
            definitions["SlotValueStoredSlot"]["oneOf"][4]["properties"]["value"]["properties"]["ui.row"]
                ["properties"]["kind"]["const"],
            "integer"
        );
        assert_eq!(
            definitions["SemanticActionRequest"]["properties"]["arguments"]["properties"]["ui.slot"]
                ["$ref"],
            "#/$defs/SlotValueStoredSlot"
        );
    }
    #[test]
    fn bridge_schema_preserves_exact_baselines_and_unsupported_variants_are_not_preparable() {
        let definitions = defs();
        assert_eq!(
            definitions["BridgeSemanticActionRequest"]["properties"]["dry_run"]["const"],
            false
        );
        assert_eq!(
            definitions["BridgeSemanticActionRequest"]["properties"]["expected_revision"]["$ref"],
            "#/$defs/ProjectRevision"
        );
        let prepared: Vec<_> = definitions["BridgePreparedCommand"]["oneOf"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v["properties"]["command"]["const"].as_str().unwrap())
            .collect();
        for tag in [
            "import_files",
            "replace_asset_content",
            "undo",
            "close_project",
        ] {
            assert!(!prepared.contains(&tag));
        }
    }
}

#[cfg(test)]
mod graph_address_tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    #[test]
    fn full_graph_address_and_embedded_ids_are_public_and_keep_formal_serde() {
        let mut ids = cell_id::SystemIdGenerator;
        let address = blueprint_editor::GraphAddress {
            project: ids.generate::<db::ProjectId>(),
            owner: ids.generate::<db::AssetId>(),
            target: blueprint_editor::GraphTarget::Definition {
                definition: ids.generate(),
                graph: ids.generate(),
            },
        };
        let encoded = serde_json::to_value(address).unwrap();
        let decoded: blueprint_editor::GraphAddress<db::ProjectId, db::AssetId> =
            serde_json::from_value(encoded.clone()).unwrap();
        assert_eq!(address, decoded);
        assert!(
            encoded["target"]["Definition"]["definition"]
                .as_str()
                .unwrap()
                .starts_with(blueprint_editor::DefinitionId::PREFIX)
        );
        let schema = bundle();
        assert_eq!(
            schema["typed_id_prefixes"]["blueprint_graph"],
            blueprint_editor::GraphId::PREFIX
        );
        assert_eq!(
            schema["$defs"]["GraphAddress"]["required"],
            json!(["project", "owner", "target"])
        );
        assert_eq!(
            schema["$defs"]["GraphTarget"]["required"],
            json!(["Definition"])
        );
    }
}

#[cfg(test)]
mod behavior_wire_tests {
    use super::*;
    #[test]
    fn author_values_and_ports_are_namespaced_semantic_values_not_raw_dtos() {
        let integer = json!({"kind":"object","value":{"behavior.kind":{"kind":"text","value":"integer"},"behavior.value":{"kind":"integer","value":0}}});
        let decoded: cell_semantics::SemanticValue = serde_json::from_value(integer).unwrap();
        assert!(matches!(decoded, cell_semantics::SemanticValue::Object(_)));
        let ports = json!({"kind":"list","value":[{"kind":"object","value":{"behavior.name":{"kind":"text","value":"count"},"behavior.type":{"kind":"text","value":"integer"}}}]});
        assert!(serde_json::from_value::<cell_semantics::SemanticValue>(ports).is_ok());
        let raw = json!({"kind":"object","value":{"kind":{"kind":"text","value":"integer"},"value":{"kind":"integer","value":0}}});
        assert!(serde_json::from_value::<cell_semantics::SemanticValue>(raw).is_err());
        let schema = bundle();
        assert_eq!(
            schema["typed_id_prefixes"]["blueprint_variable"],
            blueprint_editor::VariableId::PREFIX
        );
        assert_eq!(
            schema["behavior_budget"]["declarations"],
            blueprint_editor::DefinitionLimits::default().declarations
        );
        assert_eq!(
            schema["behavior_operation_schema"],
            serde_json::to_value(blueprint_editor::behavior::behavior_operation_schema()).unwrap()
        );
    }
}

#[cfg(test)]
mod program_inventory_tests {
    use super::*;
    #[test]
    fn formal_templates_and_abi_specs_are_complete_but_not_availability_claims() {
        let inventory = bundle()["blueprint_program"].clone();
        let registry = blueprint_editor::BlueprintNodeRegistry::new();
        let templates = inventory["author_templates"].as_array().unwrap();
        assert_eq!(templates.len(), registry.definitions().len());
        assert_eq!(templates.len(), blueprint_editor::NodeTemplate::ALL.len());
        for definition in registry.definitions() {
            let template = serde_json::to_value(definition.template).unwrap();
            let published = templates
                .iter()
                .find(|t| t["template"] == template)
                .unwrap();
            assert_eq!(published["kind"], json!(definition.kind));
            assert_eq!(
                published["dynamic_signature"],
                definition.template.has_dynamic_signature()
            );
            assert_eq!(
                published["requires_definition_context"],
                definition.template.requires_definition_context()
            );
            assert_eq!(
                published["ports"].as_array().unwrap().len(),
                definition.ports.len()
            );
        }
        let specs = blueprint::builtin_operation_specs();
        let published = inventory["builtin_host_operation_specs"]
            .as_array()
            .unwrap();
        assert_eq!(published.len(), specs.len());
        assert_eq!(published.len(), blueprint::HostOperation::ALL.len());
        for spec in &specs {
            let row = published
                .iter()
                .find(|r| r["operation"] == spec.operation.identifier())
                .unwrap();
            assert_eq!(row["version"], spec.version);
            assert_eq!(row["kind"], json!(spec.kind));
            assert_eq!(row["inputs"].as_array().unwrap().len(), spec.inputs.len());
            assert_eq!(row["outputs"].as_array().unwrap().len(), spec.outputs.len());
            for (input, formal) in row["inputs"].as_array().unwrap().iter().zip(&spec.inputs) {
                assert_eq!(input["name"], formal.name);
                assert_eq!(input["object_kind"], json!(formal.object_kind));
            }
        }
        assert_eq!(
            inventory["host_author_inventory"],
            serde_json::to_value(
                blueprint_editor::behavior::host_operation_inventory(&specs).unwrap()
            )
            .unwrap()
        );
        assert_eq!(
            inventory["host_support"]["catalog_is_runtime_availability"],
            false
        );
        assert_eq!(
            inventory["host_support"]["status"],
            "registered_host_required"
        );
        assert_eq!(
            inventory["runtime_id_prefixes"]["run"],
            blueprint::RunId::PREFIX
        );
        assert_eq!(
            inventory["runtime_id_prefixes"]["host_task"],
            blueprint::HostTaskId::PREFIX
        );
        assert_eq!(
            inventory["formats"],
            crate::format_registry::current_inventory()
        );
        assert!(inventory.get("compatibility").is_none());
        let budget = blueprint::ExecutionLimits::default();
        assert_eq!(
            inventory["execution_budget"]["steps_per_invocation"],
            budget.steps
        );
        assert_eq!(inventory["execution_budget"]["call_depth"], budget.depth);
        assert_eq!(
            inventory["execution_budget"]["retained_bytes_per_invocation"],
            budget.retained_bytes
        );
        assert_eq!(
            inventory["execution_budget"]["single_value_bytes"],
            budget.value_bytes
        );
    }
    #[test]
    fn dynamic_host_selection_is_a_namespaced_semantic_value_and_flow_mode_is_explicit() {
        let inventory = program_inventory();
        let templates = inventory["author_templates"].as_array().unwrap();
        let host = templates
            .iter()
            .find(|v| v["template"] == "host_command")
            .unwrap();
        let value: cell_semantics::SemanticValue =
            serde_json::from_value(host["configuration"]["example"].clone()).unwrap();
        assert!(matches!(value, cell_semantics::SemanticValue::Object(_)));
        assert_eq!(
            host["configuration"]["property"],
            "blueprint.host_signature"
        );
        let variable = templates
            .iter()
            .find(|v| v["template"] == "get_variable")
            .unwrap();
        assert_eq!(variable["configuration"]["value_kind"], "reference");
        assert!(
            variable["configuration"]["discovery"]
                .as_str()
                .unwrap()
                .contains("complete SemanticRef")
        );
        let specs = inventory["builtin_host_operation_specs"]
            .as_array()
            .unwrap();
        let transform = specs
            .iter()
            .find(|v| v["operation"] == "scene.set_transform")
            .unwrap();
        assert!(
            transform["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["name"] == "rotation_euler_degrees" && p["type"] == "vector")
        );
        let ui = specs
            .iter()
            .find(|v| v["operation"] == "ui.set_text")
            .unwrap();
        assert!(
            ui["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["type"] == "handle" && p["object_kind"] == "ui_widget")
        );
        let create = specs
            .iter()
            .find(|v| v["operation"] == "ui.create")
            .unwrap();
        assert_eq!(create["kind"], "task");
        assert!(
            create["inputs"]
                .as_array()
                .unwrap()
                .iter()
                .any(|p| p["type"] == "resource")
        );
    }
}

fn m7_inventory() -> Value {
    json!({
        "authority":"All listed edits use the current formal domain adapter, command.prepare original revisions, opaque apply and operation.ack; no body/source/clipboard/file-writing path. Per-asset document.discover schema and current node affordances decide availability, complete identities and literal constraints.",
        "library":{"create_kind":blueprint_editor::library_document::library_asset_kind(),"domain":"cell.blueprint_library","query":"Query the real Library definition before behavior.source_set; code Definition/Graph/Type IDs belong to Library, while BindingOwner/Slot/local objects belong to the concrete UI/Scene/Prefab host.","extraction":{"command":"extract_domain_artifact","request_operation":"behavior.extract_shared","request_target":"current behavior.attachment reference","request_arguments":{},"fields":["asset","request","destination","name","pin_new_reference"],"atomic":"Review complete source update plus new Library in one Project prepared Diff; ordinary apply_semantic_action cannot extract."}},
        "attachment_operation_schema":blueprint_editor::attachment_authoring::attachment_operation_schema(),
        "type_operation_schema":blueprint_editor::type_authoring::schema(),
        "local_operation_schema":blueprint_editor::local_authoring::schema(),
        "composition":{"domain":"cell.ui","discover":"Query source root and target Slot/public exports; ui.resource_instance_create/rebind and ui.layout_set use complete returned references. Discover the exact ui.resource schema, overrides and declared Public Slot capabilities. ResourceInstance is an opaque derived subtree; inherited children are not editable outer author nodes. Public runtime slot handles are declared capabilities, never private widget strings."},
        "typed_values":"Nominal array/struct/enum and local type members are selected using complete SemanticRef; imported types include qualified code source/version. Compound AuthorValue uses the namespaced behavior.kind/value formal schema. Use adapter discovery for current fields/variants and bounded literals; no Any↔nominal cast.",
        "public_tasks":"InterfaceKind task accepts multiple stable typed input/output ports; configure imports from trusted actual public_signature query and select code symbol separately from endpoint Slot. Cross-owner task executes on target FIFO with causal HostTask receipt, cancellation and bounded recursion; never embeds a foreign graph into caller VM.",
        "debug":"Private run.debug.* tools require independent explicit write/debug grant even for frames/variables. Full frozen closure permissions and exact run/session/lease are rechecked. Runtime reads never write author history."})
}

/// P4 extends the formal runtime inventory without changing the public observe shape.
pub fn runtime_inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    let mut tools = super::runtime_schema::inputs();
    tools.extend(debug_inspection_inputs());
    tools
}
pub fn debug_inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    let mut tools = super::debug_schema::inputs();
    tools.extend(debug_inspection_inputs());
    tools
}
fn debug_count(max: usize, zero: bool) -> Value {
    json!({"type":"integer","minimum":if zero {0} else {1},"maximum":max})
}
pub fn debug_scope() -> Value {
    object(
        json!({"run":typed_id::<blueprint::RunId>(),"owner":super::runtime_schema::owner(),"instance":super::runtime_schema::instance(),"invocation":typed_id::<blueprint::InvocationId>(),"task":typed_id::<blueprint::TaskId>()}),
        &["run", "owner", "instance", "invocation", "task"],
    )
}
pub fn debug_history_lease() -> Value {
    object(
        json!({"scope":debug_scope(),"generation":debug_count(u64::MAX as usize,false)}),
        &["scope", "generation"],
    )
}
pub fn debug_frame_lease() -> Value {
    object(
        json!({"task":super::debug_schema::lease(),"frame":typed_id::<blueprint::FrameId>()}),
        &["task", "frame"],
    )
}
fn debug_limits(zero: bool) -> Value {
    object(
        json!({"frames":debug_count(64,zero),"values":debug_count(4096,zero),"bytes":debug_count(1024*1024,zero)}),
        &["frames", "values", "bytes"],
    )
}
pub fn debug_inspection_inputs() -> Vec<(&'static str, &'static str, Value, bool)> {
    let run = typed_id::<blueprint::RunId>();
    let count = debug_count(4096, false);
    let bytes = debug_count(1024 * 1024, false);
    vec![
        (
            "run.debug.pins",
            "Private full pin catalog for the exact instance, including complete frozen code source, runtime node, pin name, direction and type. Explicit count and encoded byte bounds; insufficient budget rejects instead of silently truncating. Requires Host debug opt-in and project write access.",
            object(
                json!({"instance":super::runtime_schema::instance(),"limit":count,"bytes":bytes}),
                &["instance", "limit", "bytes"],
            ),
            false,
        ),
        (
            "run.debug.watch",
            "Read a cached real pin at the exact DebugFrameLease and complete pin_source. Never force evaluation. Cached/not_evaluated/unavailable/truncated are explicit; private text and compound contents remain hidden. Entire encoded result must fit limits.bytes.",
            object(
                json!({"lease":debug_frame_lease(),"pin_source":super::debug_schema::source(),"limits":debug_limits(false)}),
                &["lease", "pin_source", "limits"],
            ),
            false,
        ),
        (
            "run.debug.trace",
            "Read bounded captured execution cursors at the current exact task lease; no values, messages, execution or effect replay. Entire encoded result must fit bytes.",
            object(
                json!({"lease":super::debug_schema::lease(),"limit":count,"bytes":bytes}),
                &["lease", "limit", "bytes"],
            ),
            false,
        ),
        (
            "run.debug.capture",
            "Atomically configure this exact Run's diagnostic capture. Explicit trace and fault budgets; both trace capacities zero disables trace. Fault capture requires positive fault limits. Optional history_limits defaults to 32 records/2 MiB. Returns accepted and freshly queried lease; no author history change or implicit execution.",
            object(
                json!({"run":run,"trace_events":debug_count(4096,true),"trace_bytes":debug_count(1024*1024,true),"fault_limits":debug_limits(true),"capture_faults":{"type":"boolean"},"history_limits":object(json!({"records":debug_count(32,true),"bytes":debug_count(2*1024*1024,true)}), &["records","bytes"])}),
                &[
                    "run",
                    "trace_events",
                    "trace_bytes",
                    "fault_limits",
                    "capture_faults",
                ],
            ),
            false,
        ),
        (
            "run.debug.history",
            "Read at most 32 immutable terminal invocation summaries for the exact live Run; full scope/generation history lease, distinct code/endpoint versions, and redacted fault_message. No live Scheduler task is required. Encoded response capped at 64 KiB.",
            object(
                json!({"run":run,"limit":debug_count(32,false)}),
                &["run", "limit"],
            ),
            false,
        ),
        (
            "run.debug.history_fault",
            "Read immutable captured fault frames and pins using the original full scope/generation history lease. Fault message and private values are redacted. Instance variables are available through history_variables from the same saved context. Requires a live Run and current proof, not a live task.",
            object(
                json!({"lease":debug_history_lease(),"limits":debug_limits(false)}),
                &["lease", "limits"],
            ),
            false,
        ),
        (
            "run.debug.history_trace",
            "Read bounded terminal trace using the exact history lease returned by history. Kernel validates Run/Owner/Instance retirement and history generation. No task reconstruction or effect replay.",
            object(
                json!({"lease":debug_history_lease(),"limit":count,"bytes":bytes}),
                &["lease", "limit", "bytes"],
            ),
            false,
        ),
        (
            "run.debug.history_variables",
            "Read immutable fault-time instance variables with the same exact history lease; never substitutes current live variables. Offset/limit/encoded bytes are bounded, text/compound/object contents are redacted.",
            object(
                json!({"lease":debug_history_lease(),"offset":{"type":"integer","minimum":0},"limit":debug_count(256,false),"bytes":bytes}),
                &["lease", "offset", "limit", "bytes"],
            ),
            false,
        ),
    ]
}
pub fn debug_inspection_bundle() -> Value {
    json!({"scope":debug_scope(),"frame_lease":debug_frame_lease(),"history_lease":debug_history_lease(),"limits":{"pins":4096,"trace_events":4096,"trace_bytes":1024*1024,"frames":64,"values":4096,"snapshot_bytes":1024*1024,"variable_page":256,"history_records":32,"history_bytes":2*1024*1024,"summary_response_bytes":64*1024},"editor_defaults":{"trace_events":128,"trace_bytes":32768,"fault_limits":{"frames":16,"values":64,"bytes":16384},"capture_faults":true,"history_limits":{"records":32,"bytes":2*1024*1024}},"runtime_default":"disabled","encoding":"Entire encoded result including proof metadata is checked with encode_bounded; insufficient budgets reject. Full exact code and endpoint versions remain separate. Fault text and protected values never use Debug formatting.","native":"Generic versioned request with method=runtime, intent=debug and the same control action; named CLI shorthand remains the existing set."})
}
