//! 蓝图函数库字节数组字段的检查器约束与解析单元测试。

use super::*;
use crate::function_library_contract::{ScalarConstraints, ScalarType};
fn row_context() -> (blueprint_definition::LibraryImport, InspectorContext) {
    let mut ids = cell_id::SequenceIdGenerator::new(84_500_000);
    let asset: db::AssetId = ids.generate();
    let body = crate::behavior::deterministic_initial_behavior::<
        cell_project::ProjectDomainAssetReference,
        crate::NoLocalTarget,
    >(asset.into_raw());
    let graph = crate::GraphTarget::Definition {
        definition: body.definition.id,
        graph: body.definition.graphs[0].id,
    };
    let library = serde_json::from_str(include_str!(
        "../../../../blueprint_definition/fixtures/function_library/scalar-library.json"
    ))
    .unwrap();
    let import = blueprint_definition::LibraryImport {
        reference_owner: None,
        id: ids.generate(),
        library,
        callables: vec![],
        package_source: None,
    };
    (
        import,
        InspectorContext {
            document: asset.into_raw(),
            graph,
            definition: std::sync::Arc::new(body.definition),
            host_specs: vec![],
            library_bindings: None,
        },
    )
}
use cell_id::{IdGeneratorExt, SystemIdGenerator};

#[test]
fn bytes_input_row_is_read_only_and_cannot_accept_a_persistent_scalar_default() {
    let field = Field::LibraryInput(SystemIdGenerator.generate());
    let constraints = ScalarConstraints::Bytes { max_bytes: 1024 };
    let (import, context) = row_context();
    let row = library_row(
        field,
        LibraryField {
            name: "输入数据",
            value_type: ScalarType::Bytes,
            constraints: &constraints,
            value: None,
            is_override: false,
        },
        &import,
        &context,
    )
    .unwrap();
    assert_eq!(row.editor, FieldEditorKind::ReadOnly);
    assert_eq!(row.value, "仅连线输入");
    assert!(row.label.contains("1024"));
    assert!(
        library_row(
            field,
            LibraryField {
                name: "输入数据",
                value_type: ScalarType::Bytes,
                constraints: &constraints,
                value: Some(&blueprint_definition::AuthorValue::String(
                    "forged bytes".into()
                )),
                is_override: false,
            },
            &import,
            &context,
        )
        .is_err()
    );
}
