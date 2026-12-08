//! 内置操作目录与类型映射单元测试。

use super::*;

#[cfg(test)]
mod stock_catalog_tests {
    use super::*;
    #[test]
    fn audio_transport_has_frozen_typed_seconds_and_distinct_observation_outputs() {
        let specs = builtin_operation_specs();
        let seek = specs
            .iter()
            .find(|s| s.operation == HostOperation::AudioSeek)
            .unwrap();
        assert_eq!(seek.kind, HostOperationKind::Command);
        assert_eq!(
            seek.inputs
                .iter()
                .map(|p| (p.name.as_str(), p.ty.clone()))
                .collect::<Vec<_>>(),
            vec![("target", ValueType::Handle), ("time", ValueType::Float)]
        );
        assert!(seek.outputs.is_empty());
        let query = specs
            .iter()
            .find(|s| s.operation == HostOperation::AudioGetPosition)
            .unwrap();
        assert_eq!(query.kind, HostOperationKind::Query);
        assert_eq!(
            query
                .outputs
                .iter()
                .map(|p| (p.name.as_str(), p.ty.clone()))
                .collect::<Vec<_>>(),
            vec![
                ("seconds", ValueType::Float),
                ("valid", ValueType::Bool),
                ("playing", ValueType::Bool)
            ]
        );
        assert_eq!(query.inputs[0].object_kind, Some(ObjectKind::AudioSource));
        assert_eq!(seek.inputs[0].object_kind, Some(ObjectKind::AudioSource));
        for operation in [HostOperation::AudioSeek, HostOperation::AudioGetPosition] {
            assert_eq!(
                operation.identifier().parse::<HostOperation>().unwrap(),
                operation
            );
        }
    }
    #[test]
    fn complete_stock_catalog_has_unique_pin_names_across_both_directions() {
        let specs = builtin_operation_specs();
        assert_eq!(specs.len(), HostOperation::ALL.len());
        for spec in &specs {
            spec.validate().unwrap();
            let mut names = std::collections::BTreeSet::new();
            for port in spec.inputs.iter().chain(&spec.outputs) {
                assert!(
                    names.insert(&port.name),
                    "duplicate stock pin {:?} {}",
                    spec.operation,
                    port.name
                );
            }
        }
        let spec = specs
            .iter()
            .find(|spec| spec.operation == HostOperation::UiGetSlot)
            .unwrap();
        assert_eq!(spec.inputs[1].name, "slot");
        assert_eq!(spec.outputs[0].name, "slot_handle");
    }
}
