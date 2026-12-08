//! 蓝图检查器基础字段规格、值效果与解析单元测试。

use super::*;
use crate::NodeTemplate;
use cell_id::{IdGeneratorExt, SystemIdGenerator};
use cell_semantics::SemanticValue;
use math::Vec2;
use std::collections::BTreeSet;

fn node(template: NodeTemplate) -> BlueprintNode {
    BlueprintNode::new(SystemIdGenerator.generate(), template, Vec2::ZERO)
}

#[test]
fn library_context_labels_are_readable_unambiguous_and_preserve_exact_binding_values() {
    use crate::{BindingDeclaration, BindingKind};
    let cases = [
        (
            vec![
                ("Slider", BindingKind::LocalTarget),
                ("Slider", BindingKind::Resource),
                ("Button", BindingKind::LocalTarget),
            ],
            vec!["未配置对象绑定", "Slider", "Button"],
        ),
        (
            vec![
                ("foo", BindingKind::LocalTarget),
                ("foo", BindingKind::LocalTarget),
                ("foo · 1", BindingKind::LocalTarget),
            ],
            vec!["未配置对象绑定", "1. foo", "2. foo", "3. foo · 1"],
        ),
        (
            vec![
                ("  A\n B  ", BindingKind::LocalTarget),
                ("A\tB", BindingKind::LocalTarget),
                ("1. A B", BindingKind::LocalTarget),
            ],
            vec!["未配置对象绑定", "1. A B", "2. A B", "3. 1. A B"],
        ),
        (
            vec![
                (" 未配置对象绑定 ", BindingKind::LocalTarget),
                ("Other", BindingKind::LocalTarget),
            ],
            vec!["未配置对象绑定", "1. 未配置对象绑定", "2. Other"],
        ),
        (
            vec![(" Bound \t Slider ", BindingKind::LocalTarget)],
            vec!["未配置对象绑定", "Bound Slider"],
        ),
    ];
    for (specifications, expected_labels) in cases {
        let declarations = specifications
            .into_iter()
            .map(|(name, kind)| BindingDeclaration {
                id: SystemIdGenerator.generate(),
                name: name.into(),
                kind,
            })
            .collect::<Vec<_>>();
        let original = declarations.clone();
        let choices = library_context_choices(&declarations);
        assert_eq!(
            choices
                .iter()
                .map(|choice| choice.label.as_str())
                .collect::<Vec<_>>(),
            expected_labels
        );
        assert_eq!(
            choices
                .iter()
                .map(|choice| choice.label.as_str())
                .collect::<BTreeSet<_>>()
                .len(),
            choices.len()
        );
        assert_eq!(choices[0].value, SemanticValue::Null);
        let expected_values = declarations
            .iter()
            .filter(|declaration| declaration.kind == BindingKind::LocalTarget)
            .map(|declaration| {
                SemanticValue::Object(std::collections::BTreeMap::from([(
                    "library.binding".parse().unwrap(),
                    SemanticValue::Text(declaration.id.to_string()),
                )]))
            })
            .collect::<Vec<_>>();
        assert_eq!(
            choices
                .iter()
                .skip(1)
                .map(|choice| choice.value.clone())
                .collect::<Vec<_>>(),
            expected_values
        );
        assert_eq!(declarations, original, "labels cannot mutate author data");
        for (choice, declaration) in choices.iter().skip(1).zip(
            declarations
                .iter()
                .filter(|d| d.kind == BindingKind::LocalTarget),
        ) {
            assert!(!choice.label.contains(&declaration.id.to_string()));
        }
    }
}

#[test]
fn all_node_families_have_unique_stable_inspector_row_keys() {
    for template in NodeTemplate::ALL {
        let node = node(template);
        let specs = fields(&node);
        let keys = specs
            .iter()
            .map(|spec| spec.key.clone())
            .collect::<BTreeSet<_>>();
        assert_eq!(keys.len(), specs.len(), "{template:?}");
        assert!(specs.iter().all(|spec| spec.key == spec.field.key()));
    }
}

#[test]
fn boolean_value_uses_checkbox_semantics_and_one_property_command() {
    let node = node(NodeTemplate::Boolean);
    assert_eq!(
        field_editor_kind(&node, Field::Value),
        FieldEditorKind::Boolean
    );
    assert!(fields(&node).iter().any(|spec| spec.field == Field::Value));
    assert!(matches!(
        parse_field(&node, Field::Value, "false"),
        Ok(BlueprintEditKind::SetProperty { node: id, name, value: SemanticValue::Bool(false) })
            if id == node.id && name == "blueprint.value"
    ));
    assert!(parse_field(&node, Field::Value, "maybe").is_err());
}

#[test]
fn format_text_argument_count_has_bounded_integer_semantics() {
    let node = node(NodeTemplate::FormatText);
    assert_eq!(
        field_editor_kind(&node, Field::Arguments),
        FieldEditorKind::Integer
    );
    assert!(
        fields(&node)
            .iter()
            .any(|spec| spec.field == Field::Arguments)
    );
    assert!(matches!(
        parse_field(&node, Field::Arguments, "8"),
        Ok(BlueprintEditKind::SetProperty { node: id, name, value: SemanticValue::Number(8.0) })
            if id == node.id && name == "blueprint.arguments"
    ));
    for value in ["0", "9", "2.5", "NaN"] {
        assert!(
            parse_field(&node, Field::Arguments, value).is_err(),
            "{value}"
        );
    }
}
