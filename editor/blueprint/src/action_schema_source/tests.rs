//! `action_schema_source` 计量与序列化等价性单元测试。

use super::*;
use std::sync::atomic::{AtomicUsize, Ordering};

#[inline(never)]
fn source_at_first_call_site(flavor: ActionSchemaFlavor) -> ActionSchemaSource<'static> {
    current_source(flavor)
}
#[inline(never)]
fn source_at_second_call_site(flavor: ActionSchemaFlavor) -> ActionSchemaSource<'static> {
    current_source(flavor)
}

#[test]
fn current_schema_source_storage_is_stable_across_call_sites() {
    for flavor in [
        ActionSchemaFlavor::Project,
        ActionSchemaFlavor::BehaviorBase,
        ActionSchemaFlavor::Behavior,
        ActionSchemaFlavor::Attachment,
        ActionSchemaFlavor::CurrentProject,
        ActionSchemaFlavor::Local,
        ActionSchemaFlavor::Types,
        ActionSchemaFlavor::Library,
        ActionSchemaFlavor::Custom,
    ] {
        let first = source_at_first_call_site(flavor);
        for _ in 0..8 {
            let next = source_at_second_call_site(flavor);
            assert_eq!(first.identity, next.identity, "{flavor:?}");
            assert_eq!(first.flavor, next.flavor);
            assert_eq!(first.domain, next.domain);
            assert_eq!(first.segments.len(), next.segments.len());
            if !first.segments.is_empty() {
                assert!(
                    std::ptr::eq(first.segments, next.segments),
                    "{flavor:?} must use the same static group inventory"
                );
            }
            for (left, right) in first.segments.iter().zip(next.segments) {
                assert!(
                    std::ptr::eq(*left, *right),
                    "{flavor:?} changed an operation group's storage"
                );
            }
        }
    }
}

fn layout(n: usize, k: usize, v: usize, max: usize) -> Result<SchemaMapLayout, &'static str> {
    // 测试提供通用 BTree 节点上界；生产接原统一布局实现。
    Ok(SchemaMapLayout {
        native_bytes: (n * (16 + 11 * (k + v) + 12 * size_of::<usize>())) as u64,
        work_units: (n * (max + 1) * 8) as u64,
        temporary_bytes: 0,
    })
}
fn measure(source: &ActionSchemaSource<'_>) -> ActionSchemaMetrics {
    measure_action_schema(source, &layout, |_| Ok::<_, ()>(()))
        .unwrap()
        .metrics()
}
fn prepared(source: &ActionSchemaSource<'_>) -> ProjectDomainSchema {
    let measured = measure_action_schema(source, &layout, |_| Ok::<_, ()>(())).unwrap();
    materialize_action_schema(measured, |_| Ok::<_, ()>(())).unwrap()
}
#[test]
fn borrowed_current_descriptions_match_original_utility_factories() {
    // 迁移时在旧 getter 尚未替换的窗口独立执行；不作为正式环境预付证明。
    for (flavor, old) in [
        (
            ActionSchemaFlavor::Project,
            crate::semantics::project_operation_schema(),
        ),
        (
            ActionSchemaFlavor::BehaviorBase,
            crate::behavior::behavior_operation_schema_base_ref().clone(),
        ),
        (
            ActionSchemaFlavor::Behavior,
            crate::behavior::behavior_operation_schema(),
        ),
        (ActionSchemaFlavor::Local, crate::local_authoring::schema()),
        (ActionSchemaFlavor::Types, crate::type_authoring::schema()),
        (
            ActionSchemaFlavor::Library,
            crate::library_authoring::schema(),
        ),
        (
            ActionSchemaFlavor::Attachment,
            crate::attachment_authoring::attachment_operation_schema(),
        ),
    ] {
        let source = current_source(flavor);
        let actual = prepared(&source);
        assert_eq!(actual, old, "{flavor:?}");
        assert_eq!(
            measure(&source).json_bytes,
            serde_json::to_vec(&actual).unwrap().len() as u64
        );
    }
    let source = current_source(ActionSchemaFlavor::CurrentProject);
    let mut old = crate::attachment_authoring::attachment_operation_schema();
    old.operations
        .retain(|op| op.action.operation.as_str() != "behavior.remove");
    let mut current = prepared(&source);
    assert_eq!(
        measure(&source).json_bytes,
        serde_json::to_vec(&current).unwrap().len() as u64,
    );
    let program_only = [
        (crate::INPUT_EVENT_CREATE_ACTION, "blueprint.graph"),
        ("blueprint.key_event_create", "blueprint.graph"),
        ("blueprint.key_event_set_input", "blueprint.node"),
        (crate::KEY_EVENT_SET_MODIFIERS_ACTION, "blueprint.node"),
    ];
    for (name, target) in program_only {
        let index = current
            .operations
            .iter()
            .position(|operation| operation.action.operation.as_str() == name)
            .expect("Program input operation is in the current schema");
        let operation = current.operations.remove(index);
        assert_eq!(
            operation.target_kinds,
            BTreeSet::from([target.parse::<SemanticName>().unwrap()]),
        );
    }
    assert_eq!(current, old);
}
#[test]
fn labels_and_nested_constraints_change_the_measured_real_schema() {
    let number = ValueSchemaSource {
        minimum: Some(-7.),
        maximum: Some(12.),
        ..ValueSchemaSource::kind(SemanticValueKind::Number)
    };
    let list = ValueSchemaSource {
        item: Some(&number),
        ..ValueSchemaSource::kind(SemanticValueKind::List)
    };
    let values = [SchemaValueSource::Object(&[(
        "test.key",
        SchemaValueSource::List(&[
            SchemaValueSource::Null,
            SchemaValueSource::Bool(true),
            SchemaValueSource::Integer(-9),
            SchemaValueSource::Number(1.25),
            SchemaValueSource::Text("引号\"与换行\n"),
        ]),
    )])];
    let parameters = [ParameterSource {
        name: "test.value",
        label: "值",
        description: Some("current type contract"),
        schema: ValueSchemaSource {
            allowed: &values,
            item: Some(&list),
            ..ValueSchemaSource::empty()
        },
    }];
    let operation = OperationSource {
        target_kinds: &["test.node"],
        action: ActionSource {
            operation: "test.edit",
            label: "Edit",
            description: None,
            parameters: &parameters,
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    };
    let operations = [operation];
    let segments = [operations.as_slice()];
    let source = ActionSchemaSource {
        flavor: ActionSchemaFlavor::Custom,
        identity: SchemaSourceIdentity {
            namespace: "test.schema",
            generation: 1,
            schema: 1,
            rules: 1,
        },
        domain: "test.domain",
        segments: &segments,
    };
    let metrics = measure(&source);
    let actual = prepared(&source);
    assert_eq!(
        metrics.json_bytes,
        serde_json::to_vec(&actual).unwrap().len() as u64
    );
    assert!(
        metrics.native_bytes
            >= (size_of::<ProjectDomainSchema>()
                + size_of::<ProjectDomainOperation>()
                + size_of::<SemanticParameter>()) as u64
    );
    let wide_label = "更长的实际界面字段".repeat(700);
    let changed = [OperationSource {
        action: ActionSource {
            label: &wide_label,
            ..operation.action
        },
        ..operation
    }];
    let changed_segments = [changed.as_slice()];
    let changed_source = ActionSchemaSource {
        segments: &changed_segments,
        ..source
    };
    let changed_metrics = measure(&changed_source);
    assert_eq!(
        changed_metrics.native_bytes - metrics.native_bytes,
        wide_label.len() as u64 - operation.action.label.len() as u64
    );
    assert_eq!(
        prepared(&changed_source).operations[0].action.label,
        wide_label
    );
}
struct CountingValues {
    reads: AtomicUsize,
}
impl sealed::AllowedValues for CountingValues {}
impl SchemaAllowedValues for CountingValues {
    fn len(&self) -> usize {
        1
    }
    fn value(&self, index: usize) -> Option<SchemaValueSource<'_>> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        (index == 0).then_some(SchemaValueSource::Text("actual declaration"))
    }
}
#[test]
fn reservation_errors_are_preserved_before_measure_scan_and_first_owning_emit() {
    let values = CountingValues {
        reads: AtomicUsize::new(0),
    };
    let parameters = [ParameterSource {
        name: "test.value",
        label: "Value",
        description: None,
        schema: ValueSchemaSource {
            allowed: &values,
            ..ValueSchemaSource::empty()
        },
    }];
    let operations = [OperationSource {
        target_kinds: &["test.node"],
        action: ActionSource {
            operation: "test.edit",
            label: "Edit",
            description: None,
            parameters: &parameters,
            permission: None,
            risk: ActionRisk::Reversible,
            reversible: true,
        },
    }];
    let segments = [operations.as_slice()];
    let source = ActionSchemaSource {
        flavor: ActionSchemaFlavor::Custom,
        identity: SchemaSourceIdentity {
            namespace: "test.schema",
            generation: 1,
            schema: 1,
            rules: 1,
        },
        domain: "test.domain",
        segments: &segments,
    };
    let result = measure_action_schema(&source, &layout, |_| Err(91u16));
    assert!(matches!(result, Err(SchemaBuildError::Reservation(91))));
    assert_eq!(values.reads.load(Ordering::Relaxed), 0);
    let measured = measure_action_schema(&source, &layout, |_| Ok::<_, u16>(())).unwrap();
    let reads = values.reads.load(Ordering::Relaxed);
    let result = materialize_action_schema(measured, |_| Err(92u16));
    assert!(matches!(result, Err(SchemaBuildError::Reservation(92))));
    assert_eq!(values.reads.load(Ordering::Relaxed), reads);
}
#[test]
fn row_affordance_cost_comes_from_actual_action_labels_parameters_and_choices() {
    let source = current_source(ActionSchemaFlavor::Behavior);
    let action = source.action("blueprint.property_set").unwrap();
    let before = measure_action(&action, &layout, |_| Ok::<_, ()>(())).unwrap();
    let changed = ActionSource {
        description: Some("new contract text which must be included in the actual row"),
        ..action
    };
    let after = measure_action(&changed, &layout, |_| Ok::<_, ()>(())).unwrap();
    assert_ne!(before.native_bytes, after.native_bytes);
    assert_eq!(
        after.json_bytes,
        serde_json::to_vec(&changed.emit().unwrap()).unwrap().len() as u64
    );
    assert_eq!(
        source.action("behavior.local_create").unwrap().label,
        "behavior.variable_create"
    );
    assert!(
        source.action("blueprint.node_create").unwrap().parameters[0]
            .schema
            .allowed
            .len()
            > 0
    );
}
#[test]
fn source_flavors_keep_attachment_targets_and_current_project_remove_policy() {
    let attachment = current_source(ActionSchemaFlavor::Attachment);
    assert_eq!(
        attachment
            .action("behavior.source_set")
            .unwrap()
            .parameters
            .len(),
        6
    );
    assert!(
        attachment
            .operations()
            .find(|op| op.action.operation == "behavior.remove")
            .unwrap()
            .target_kinds
            .contains(&"behavior.attachment")
    );
    let current = current_source(ActionSchemaFlavor::CurrentProject);
    assert!(current.action("behavior.remove").is_none());
    let library = current_source(ActionSchemaFlavor::Library);
    assert_eq!(library.domain, "cell.blueprint_library");
    assert!(library.action("blueprint.property_set").is_none());
}
