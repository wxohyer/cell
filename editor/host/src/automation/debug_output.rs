//! Bounded kernel projections. Never serialize Debug impls or private payload strings.
use super::{DebugLease, DebugSource, DebugTaskRef, RuntimeInstanceRef};
use blueprint::*;
use cell_runtime::*;
use serde_json::{Value as Json, json};
#[path = "debug_inspection_output.rs"]
pub mod inspection;
pub fn resource(value: FrozenResourceRef) -> Json {
    let version = match value.version {
        ResourceVersion::Published { revision } => {
            json!({"kind":"published","revision":db::AssetRevisionId::from_raw(revision)})
        }
        ResourceVersion::Author {
            project_revision,
            document_revision,
            fingerprint,
        } => {
            json!({"kind":"author","project_revision":project_revision,"document_revision":document_revision,"fingerprint":fingerprint})
        }
    };
    json!({"project":db::ProjectId::from_raw(value.project),"asset":db::AssetId::from_raw(value.resource),"kind":value.kind,"version":version})
}
pub fn definition(value: DefinitionSourceKey) -> Json {
    json!({"resource":resource(value.resource),"definition":value.definition})
}
pub fn type_source(value: &TypeSource) -> Json {
    match value {
        TypeSource::Definition(value) => definition(*value),
        TypeSource::Library(value) => {
            let publication = match value.publication() {
                LibraryTypePublication::Builtin { release, targets } => {
                    json!({"kind":"builtin","release":release,"targets":targets})
                }
                LibraryTypePublication::Wasm { package_digest } => {
                    json!({"kind":"wasm","package_digest":package_digest})
                }
            };
            json!({"kind":"library","identity":value.identity(),"contract_version":value.contract_version(),"contract_digest":value.contract_digest(),"publication":publication,"package_source":value.package_source()})
        }
    }
}
pub fn value_type(value: ValueType) -> Json {
    match value {
        ValueType::Typed(key) => {
            json!({"kind":"nominal","source":type_source(&key.source),"type":key.id})
        }
        _ => {
            json!({"kind":match value{ValueType::None=>"null",ValueType::Float=>"number",ValueType::Int=>"integer",ValueType::Bool=>"boolean",ValueType::Str=>"string",ValueType::Text=>"text",ValueType::Name=>"name",ValueType::Color=>"color",ValueType::Vector=>"vector",ValueType::Object=>"object",ValueType::Handle=>"handle",ValueType::Resource=>"resource",ValueType::Bytes=>"bytes",ValueType::Any=>"any",ValueType::Typed(_)=>unreachable!()}})
        }
    }
}
/// Compound values stay opaque: not even a nested string, handle, field count or length leaks.
pub fn redacted(value: Option<&Value>) -> Json {
    match value {
        Some(Value::Bool(v)) => json!({"kind":"boolean","value":v}),
        Some(Value::Int(v)) => json!({"kind":"integer","value":v}),
        Some(Value::Float(v)) if v.is_finite() => json!({"kind":"number","value":v}),
        Some(Value::Vector(v)) if v.iter().all(|v| v.is_finite()) => {
            json!({"kind":"vector","value":v})
        }
        Some(Value::Color(v)) if v.iter().all(|v| v.is_finite()) => {
            json!({"kind":"color","value":v})
        }
        Some(Value::None) => json!({"kind":"null"}),
        _ => json!({"redacted":true}),
    }
}
pub fn state(value: &DebugTargetState) -> &'static str {
    match value {
        DebugTargetState::Queued => "queued",
        DebugTargetState::Active => "active",
        DebugTargetState::Yielded => "yielded",
        DebugTargetState::Waiting => "waiting",
        DebugTargetState::Paused => "paused",
        DebugTargetState::Completed => "completed",
        DebugTargetState::Cancelled => "cancelled",
        DebugTargetState::Faulted => "faulted",
    }
}
pub fn cursor(value: DebugCursor) -> Json {
    json!({"frame":value.frame,"source":DebugSource::from(value.source),"runtime_node":value.runtime_node,"ordinal":value.ordinal,"phase":format!("{:?}",value.phase).to_lowercase()})
}
pub fn target(value: DebugTarget) -> Json {
    json!({"task":DebugTaskRef::from(value.task),"instance":RuntimeInstanceRef::from(value.scope.instance),"invocation":value.scope.invocation,"code_source":value.code_source.map(definition),"endpoint_source":value.endpoint_source.map(resource),"state":state(&value.state),"cursor":value.cursor.map(cursor)})
}
fn row(value: DebugValueSnapshot) -> Json {
    json!({"name":value.name,"port":value.port,"type":value_type(value.ty),"value":redacted(value.value.as_ref()),"truncated":value.truncated})
}
pub fn frames(value: InvocationDebugSnapshot, lease: DebugTaskLease) -> Json {
    json!({"lease":DebugLease::from(lease),"code_source":value.definition_source.map(definition),"frames":value.frames.into_iter().map(frame).collect::<Vec<_>>(),"steps_used":value.steps_used,"charged_bytes":value.charged_bytes,"truncated":value.truncated,"author_history_changed":false})
}
pub fn frame(value: DebugFrameSnapshot) -> Json {
    json!({"frame":value.frame,"graph":value.graph,"entry":value.entry.map(entry),"source":value.source.map(DebugSource::from),"arguments":value.arguments.into_iter().map(row).collect::<Vec<_>>(),"outputs":value.outputs.into_iter().map(row).collect::<Vec<_>>(),"temporaries":value.temporaries.into_iter().map(row).collect::<Vec<_>>(),"locals":value.locals.into_iter().map(|v|json!({"id":v.id,"name":v.name,"type":value_type(v.ty),"value":redacted(v.value.as_ref()),"truncated":v.truncated})).collect::<Vec<_>>(),"local_epoch":value.local_epoch,"truncated":value.truncated})
}
fn entry(value: EntryKey) -> Json {
    match value {
        EntryKey::Handler(id) => json!({"kind":"handler","id":id}),
        EntryKey::Function(id) => json!({"kind":"function","id":id}),
        EntryKey::Task(id) => json!({"kind":"task","id":id}),
    }
}
pub fn variables(value: DebugVariablePage) -> Json {
    json!({"lease":DebugLease::from(value.lease),"values":value.values.into_iter().map(|v|json!({"id":v.id,"type":value_type(v.ty),"value":redacted(v.value.as_ref()),"truncated":v.truncated})).collect::<Vec<_>>(),"next_offset":value.next_offset,"bytes":value.bytes,"author_history_changed":false})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_payloads_and_live_refs_are_never_debug_formatted() {
        for value in [
            Value::Str("secret-test-only".into()),
            Value::Text("secret-test-only".into()),
            Value::Name("secret-test-only".into()),
            Value::Object("secret-test-only".into()),
        ] {
            let output = redacted(Some(&value)).to_string();
            assert!(!output.contains("secret-test-only"));
            assert_eq!(output, "{\"redacted\":true}");
        }
        assert_eq!(
            redacted(Some(&Value::Int(42))),
            json!({"kind":"integer","value":42})
        );
    }

    #[test]
    fn runtime_bytes_debug_output_keeps_payload_and_authority_opaque() {
        let mut run = RunSession::new(Default::default(), Default::default()).unwrap();
        let owner = run.create_owner(OwnerKind::Ui, None).unwrap();
        let value = Value::Bytes(run.bytes_input(owner, b"secret bytes body").unwrap());
        assert_eq!(redacted(Some(&value)), json!({"redacted": true}));
        assert_eq!(value_type(value.value_type()), json!({"kind": "bytes"}));
        let output = redacted(Some(&value)).to_string();
        assert!(!output.contains("secret"));
        assert!(!output.contains(&owner.run.to_string()));
    }
}

#[cfg(test)]
mod compound_redaction_tests {
    use super::*;
    use cell_id::{IdGeneratorExt, SystemIdGenerator};
    #[test]
    fn nested_text_in_typed_collections_is_opaque_without_size_or_handle_echo() {
        let raw = || SystemIdGenerator.generate::<OwnerId>().into_raw();
        let key = TypeKey {
            source: TypeSource::Definition(DefinitionSourceKey {
                resource: FrozenResourceRef {
                    project: raw(),
                    resource: raw(),
                    kind: ResourceKind::BlueprintLibrary,
                    version: ResourceVersion::Published { revision: raw() },
                },
                definition: SystemIdGenerator.generate(),
            }),
            id: SystemIdGenerator.generate(),
        };
        let table: TypeTable = [(
            key.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Str,
                max_items: 4,
            },
        )]
        .into();
        let value = Value::Array(
            TypedArrayValue::new(
                &table,
                key.clone(),
                vec![Value::Str("nested-test-only".into())],
            )
            .unwrap(),
        );
        assert_eq!(
            value_type(value.value_type()),
            json!({"kind":"nominal","source":definition(key.source.definition().unwrap()),"type":key.id})
        );
        assert_eq!(redacted(Some(&value)), json!({"redacted":true}));
        assert!(
            !redacted(Some(&value))
                .to_string()
                .contains("nested-test-only")
        );
    }

    #[test]
    fn library_nominal_projection_preserves_full_source_and_redacts_body() {
        use blueprint_editor::function_library::{LibraryIdentity, LibraryTarget};
        let source = LibraryTypeSource::new(
            LibraryIdentity {
                id: "org.cell.projection".into(),
                namespace: SystemIdGenerator.generate::<OwnerId>().into_raw(),
                version: "1.0.0".into(),
            },
            "1".into(),
            format!("sha256:{}", "a".repeat(64)),
            LibraryTypePublication::Builtin {
                release: "projection-1".into(),
                targets: vec![LibraryTarget::Web, LibraryTarget::Native],
            },
            None,
        )
        .unwrap();
        let key = TypeKey {
            source: TypeSource::Library(source.clone()),
            id: SystemIdGenerator.generate(),
        };
        let table: TypeTable = [(
            key.clone(),
            CompiledTypeDeclaration::Array {
                element_numeric: None,
                element: ValueType::Str,
                max_items: 1,
            },
        )]
        .into();
        let value = Value::Array(
            TypedArrayValue::new(
                &table,
                key.clone(),
                vec![Value::Str("hidden-library-body".into())],
            )
            .unwrap(),
        );
        assert_eq!(redacted(Some(&value)), json!({"redacted":true}));
        let projected = value_type(value.value_type());
        assert_eq!(projected["type"], json!(key.id));
        assert_eq!(projected["source"]["identity"], json!(source.identity()));
        assert_eq!(projected["source"]["contract_version"], "1");
        assert_eq!(
            projected["source"]["contract_digest"],
            source.contract_digest()
        );
        assert_eq!(
            projected["source"]["publication"],
            json!({"kind":"builtin","release":"projection-1","targets":["native","web"]})
        );
        assert!(projected["source"]["package_source"].is_null());
        assert!(projected["source"].get("resource").is_none());
        assert!(!projected.to_string().contains("hidden-library-body"));
    }
}
