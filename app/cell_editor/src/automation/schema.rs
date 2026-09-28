//! Public wire schemas. This module describes encoding, never applies domain edits.
//! Domain-specific validation and current target affordances remain in formal adapters.
use cell_id::TypedCellId;
use serde_json::{Map, Value, json};
fn reference(name: &str) -> Value {
    json!({"$ref":format!("#/$defs/{name}")})
}
fn object(properties: Value, required: &[&str]) -> Value {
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
fn typed_id<T: TypedCellId>() -> Value {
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
        "set_entrypoint",
        "apply_semantic_action",
        "commit_working_copy",
        "save_all",
    ]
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
    d.insert(
        "HandlerId".into(),
        typed_id::<blueprint_editor::HandlerId>(),
    );
    d.insert("GraphTarget".into(),json!({"oneOf":[{"const":"LegacyMain"},object(json!({"Definition":object(json!({"definition":reference("DefinitionId"),"graph":reference("GraphId")}),&["definition","graph"])}),&["Definition"])],"description":"LegacyMain is schema-2 standalone compatibility only; embedded hosts require the full Definition/Graph identity."}));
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
    d.insert("AssetKind".into(),json!({"oneOf":[{"enum":["document","blueprint","scene","prefab","model","material","texture","animation","audio","font","image","presentation","binary"]},object(json!({"custom":{"type":"string","minLength":1}}),&["custom"])]}));
    d.insert("SemanticRef".into(),object(json!({"kind":reference("SemanticName"),"identity":{"oneOf":[variant("identity","persistent",json!({"id":reference("RawCellId")}),&["id"]),variant("identity","runtime",json!({"session":reference("SemanticSessionId"),"local":{"type":"string"}}),&["session","local"]),variant("identity","document_path",json!({"document":reference("RawCellId"),"path":{"type":"string","minLength":1,"description":"Exact current SemanticPath; use the complete reference returned by query."}}),&["document","path"])]}}),&["kind","identity"]));
    d.insert("SemanticValue".into(),json!({"oneOf":[variant("kind","null",json!({}),&[]),scalar("bool",json!({"type":"boolean"})),scalar("integer",json!({"type":"integer","minimum":i64::MIN,"maximum":i64::MAX})),scalar("number",json!({"type":"number","description":"Finite f64; NaN and infinities are unavailable in JSON."})),scalar("text",json!({"type":"string"})),scalar("list",array(reference("SemanticValue"))),scalar("object",json!({"type":"object","propertyNames":reference("SemanticName"),"additionalProperties":reference("SemanticValue")})),scalar("reference",reference("SemanticRef"))]}));
    d.insert("SemanticActionRequest".into(),object(json!({"request_id":reference("SemanticRequestId"),"target":reference("SemanticRef"),"operation":reference("SemanticName"),"arguments":{"type":"object","propertyNames":reference("SemanticName"),"properties":{"ui.slot":reference("SlotValueStoredSlot")},"additionalProperties":reference("SemanticValue")},"expected_revision":nullable(reference("ProjectRevision")),"dry_run":{"type":"boolean"}}),&["request_id","target","operation","arguments","expected_revision","dry_run"]));
    d.insert("ProjectImportFile".into(),object(json!({"name":{"type":"string"},"bytes":{"type":"array","items":{"type":"integer","minimum":0,"maximum":255},"description":"Encoded request still obeys the bridge 4 MiB limit."}}),&["name","bytes"]));
    let mut commands = vec![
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
            "commit_working_copy",
            json!({"asset":reference("AssetId"),"message":{"type":"string"}}),
            &["asset", "message"],
        ),
        command(
            "migrate_domains",
            json!({"assets":array(reference("AssetId"))}),
            &["assets"],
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
    d.insert("BridgeSemanticActionRequest".into(), bridge_action);
    let prepared: Vec<_> = commands
        .iter()
        .filter(|v| prepare_tags().contains(&v["properties"]["command"]["const"].as_str().unwrap()))
        .cloned()
        .map(|mut command| {
            if command["properties"]["command"]["const"] == "apply_semantic_action" {
                command["properties"]["request"] = reference("BridgeSemanticActionRequest");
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
    let ty = scalar(
        "text",
        json!({"type":"string","enum":["boolean","integer","number","string","text","name","color","vector","object","any"]}),
    );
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
        leaf("binding",scalar("text",reference("BindingId"))),behavior_object(json!({"behavior.kind":kind("none"),"behavior.value":variant("kind","null",json!({}),&[])}),&["behavior.kind"])
    ],"description":"Formal namespaced SemanticValue argument, not the raw internal AuthorValue kind/value serde DTO. Binding must already be declared in the same Definition."}));
    d.insert("BehaviorPortArguments".into(),scalar("list",json!({"type":"array","maxItems":256,"items":behavior_object(json!({"behavior.name":scalar("text",json!({"type":"string"})),"behavior.type":ty}),&["behavior.name","behavior.type"])})));
    d.insert("BehaviorResourceArgument".into(),behavior_object(json!({"behavior.asset":scalar("text",reference("AssetId")),"behavior.pinned_revision":scalar("text",reference("AssetRevisionId")),"behavior.expected_kind":scalar("text",json!({"type":"string","enum":["binary","blueprint","ui","scene","prefab","animation","model","material","texture","cell.effect","gaussian-splat"]}))}),&["behavior.asset"]));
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
pub fn bundle() -> Value {
    let limits = blueprint_editor::DefinitionLimits::default();
    let mut bundle = json!({"$defs":defs(),"supported_prepare_commands":prepare_tags(),"semantic_schema_version":cell_semantics::SEMANTIC_SCHEMA_VERSION,"asset_query_schema_version":cell_project::ASSET_QUERY_SCHEMA_VERSION,"slot_argument_definition":"SlotValueStoredSlot","typed_id_prefixes":{"project":db::ProjectId::PREFIX,"asset":db::AssetId::PREFIX,"asset_revision":db::AssetRevisionId::PREFIX,"ui_node":ui_editor::UiNodeId::PREFIX,"blueprint_node":blueprint_editor::BlueprintNodeId::PREFIX,"blueprint_pin":blueprint_editor::BlueprintPinId::PREFIX,"blueprint_definition":blueprint_editor::DefinitionId::PREFIX,"blueprint_graph":blueprint_editor::GraphId::PREFIX,"blueprint_binding":blueprint_editor::BindingId::PREFIX,"blueprint_variable":blueprint_editor::VariableId::PREFIX,"blueprint_event":blueprint_editor::EventId::PREFIX,"blueprint_export":blueprint_editor::ExportId::PREFIX,"blueprint_port":blueprint_editor::PortId::PREFIX,"blueprint_handler":blueprint_editor::HandlerId::PREFIX,"semantic_request":cell_semantics::SemanticRequestId::PREFIX,"semantic_session":cell_semantics::SemanticSessionId::PREFIX,"checkpoint":db::ProjectCheckpointId::PREFIX},"author_semantic_request":{"expected_revision":"required exact document revision, not null","dry_run":false},"slot_rules":{"units":"pixels use logical pixels; percent/fraction/anchor/pivot values are normalized 0..1","margin_order":["left","top","right","bottom"],"array_limits":"min/max are width,height pairs; null means no maximum","cross_fields":"max >= min; stretched anchor min < max and corresponding item length Auto; Dock Center uses pixels 0, min 0, max null, resizable false; Slot kind must match parent child policy"},"behavior_argument_definitions":{"behavior.value":"BehaviorAuthorValueArgument","behavior.inputs":"BehaviorPortArguments","behavior.outputs":"BehaviorPortArguments","behavior.resource":"BehaviorResourceArgument"},"behavior_budget":{"graphs":limits.graphs,"nodes":limits.nodes,"connections":limits.connections,"text_bytes":limits.text_bytes,"declarations":limits.declarations,"ports":limits.ports},"validation":"Wire shapes do not replace domain validation, authorization, policy, revision or layout compatibility."});
    bundle["behavior_operation_schema"] =
        serde_json::to_value(blueprint_editor::behavior::behavior_operation_schema())
            .expect("formal shared behavior schema");
    bundle
}
pub fn command_input() -> Value {
    let mut schema = object(
        json!({"command":reference("BridgePreparedCommand"),"label":{"type":"string","maxLength":1024},"expected_revision":reference("ProjectRevision")}),
        &["command", "label", "expected_revision"],
    );
    schema["$defs"] = Value::Object(defs());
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
        assert_eq!(names.len(), 21);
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
                destination: parent,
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
            ProjectCommand::SetEntrypoint {
                role: "main".into(),
                asset: Some(asset),
            },
            ProjectCommand::ApplySemanticAction {
                asset,
                request: semantic,
            },
            ProjectCommand::CommitWorkingCopy {
                asset,
                message: "save".into(),
            },
            ProjectCommand::MigrateDomains {
                assets: vec![asset],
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
            schema["$defs"]["GraphTarget"]["oneOf"][0]["const"],
            "LegacyMain"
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
