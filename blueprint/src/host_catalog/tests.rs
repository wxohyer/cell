use super::*;
use std::{cell::Cell, sync::Arc};

fn raw(byte: u8) -> CellId {
    CellId::from_bytes([byte; 16]).unwrap()
}
fn declared_source<'a>(version: &'a str) -> LibraryTypeSourceView<'a> {
    LibraryTypeSourceView {
        id: "test.unregistered.catalog",
        namespace: raw(7),
        version,
        contract_version: "1",
        contract_digest: "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
        publication: LibraryTypePublicationView::Builtin {
            release: "test-1",
            targets: &[LibraryTarget::Native, LibraryTarget::Web],
        },
        package_source: None,
    }
}
struct TestCatalog<'a> {
    operations: &'a [HostOperationView<'a>],
    emitted: Cell<usize>,
}
impl HostCatalogSource for TestCatalog<'_> {
    fn identity(&self) -> HostCatalogIdentity<'_> {
        HostCatalogIdentity {
            namespace: "test.unknown",
            generation: 3,
            schema: 1,
            rules: 1,
        }
    }
    fn visit(&self, sink: &mut dyn HostCatalogVisitor) -> Result<(), String> {
        for operation in self.operations {
            sink.before_operation()?;
            self.emitted.set(self.emitted.get() + 1);
            sink.operation(*operation)?;
        }
        Ok(())
    }
}
fn operation<'a>(ports: &'a [HostParameterView<'a>]) -> HostOperationView<'a> {
    HostOperationView {
        operation: HostOperation::RuntimeLog,
        version: 1,
        kind: HostOperationKind::Command,
        inputs: HostParametersView::Declared(ports),
        outputs: HostParametersView::Declared(&[]),
    }
}
#[test]
fn rejection_precedes_provider_metadata_and_owning_construction() {
    let operations = [operation(&[])];
    let catalog = TestCatalog {
        operations: &operations,
        emitted: Cell::new(0),
    };
    assert!(materialize_host_catalog(&catalog, |_| Err("metadata denied".into())).is_err());
    assert_eq!(catalog.emitted.get(), 0);
    let mut allocation_requests = 0;
    assert!(
        materialize_host_catalog(&catalog, |cost| {
            if cost.staged_bytes > 0 {
                allocation_requests += 1;
                return Err("allocation denied".into());
            }
            Ok(())
        })
        .is_err()
    );
    assert_eq!(allocation_requests, 1);
    assert_eq!(catalog.emitted.get(), 1);
}
#[test]
fn metrics_follow_unknown_shape_and_complete_sources_without_owned_dtos() {
    let ports = [
        HostParameterView {
            name: "a",
            ty: HostValueTypeView::DeclaredTyped {
                source: TypeSourceView::Library(declared_source("1.0.0")),
                id: TypeId::from_raw(raw(2)),
            },
            object_kind: None,
        },
        HostParameterView {
            name: "a_much_longer_port",
            ty: HostValueTypeView::DeclaredTyped {
                source: TypeSourceView::Library(declared_source("20.30.40")),
                id: TypeId::from_raw(raw(2)),
            },
            object_kind: None,
        },
    ];
    let operations = [operation(&ports)];
    let catalog = TestCatalog {
        operations: &operations,
        emitted: Cell::new(0),
    };
    let mut metadata = 0;
    let metrics = measure_host_catalog(&catalog, |cost| {
        assert_eq!(cost.staged_bytes, 0);
        metadata += cost.work_units;
        Ok(())
    })
    .unwrap();
    assert_eq!(metrics.operations, 1);
    assert_eq!(metrics.ports, 2);
    assert_eq!(
        metrics.max_port_name_bytes,
        "a_much_longer_port".len() as u64
    );
    assert_eq!(metrics.library_source_occurrences, 2);
    assert_eq!(metrics.source_targets, 4);
    assert_eq!(metadata, metrics.metadata_work().unwrap());
    let specs = materialize_host_catalog(&catalog, |_| Ok(())).unwrap();
    let source = |index: usize| {
        let ValueType::Typed(key) = &specs[0].inputs[index].ty else {
            panic!("nominal type")
        };
        key.source.library().unwrap()
    };
    assert_ne!(source(0), source(1));
    assert_eq!(source(0).identity().version, "1.0.0");
    assert_eq!(source(1).identity().version, "20.30.40");
    assert!(
        metrics.new_source_bytes
            >= (source(0).retained_bytes() + source(1).retained_bytes()) as u64
    );
}
#[test]
fn owned_catalog_reuses_existing_source_allocation() {
    let source = TypeSourceView::Library(declared_source("1.0.0"))
        .materialize()
        .unwrap();
    let specs = [HostOperationSpec {
        operation: HostOperation::RuntimeLog,
        version: 1,
        kind: HostOperationKind::Command,
        inputs: vec![HostParameter {
            name: "input".into(),
            ty: ValueType::Typed(TypeKey {
                source: source.clone(),
                id: TypeId::from_raw(raw(2)),
            }),
            object_kind: None,
        }],
        outputs: vec![],
    }];
    let catalog = HostCatalogView {
        identity: HostCatalogIdentity {
            namespace: "test.existing",
            generation: 1,
            schema: 1,
            rules: 1,
        },
        specs: &specs,
    };
    let metrics = measure_host_catalog(&catalog, |_| Ok(())).unwrap();
    assert_eq!(metrics.library_source_occurrences, 1);
    assert_eq!(metrics.new_source_bytes, 0);
    assert_eq!(
        metrics.retained_source_bytes,
        source.library().unwrap().retained_bytes() as u64
    );
    assert!(
        metrics.retained_specs_upper_bound().unwrap() > metrics.owned_specs_upper_bound().unwrap()
    );
    let copied = materialize_host_catalog(&catalog, |_| Ok(())).unwrap();
    let ValueType::Typed(key) = &copied[0].inputs[0].ty else {
        panic!("nominal type")
    };
    assert!(Arc::ptr_eq(
        source.library().unwrap(),
        key.source.library().unwrap()
    ));
}
#[test]
fn builtin_borrowed_nominal_key_matches_sdk_protocol() {
    let catalog = materialize_host_catalog(&BuiltinHostCatalog, |_| Ok(())).unwrap();
    let nominal = catalog
        .iter()
        .flat_map(|spec| &spec.inputs)
        .find_map(|port| {
            if let ValueType::Typed(key) = &port.ty {
                Some(key)
            } else {
                None
            }
        })
        .unwrap();
    let source = nominal.source.library().unwrap();
    assert_eq!(
        nominal.id,
        blueprint_definition::function_library::derive_type_id(
            source.identity().namespace,
            "annotations"
        )
        .unwrap()
    );
    assert_eq!(
        nominal.source,
        TypeSource::Library(crate::plot_protocol::source())
    );
}

#[test]
fn malformed_provider_cannot_skip_reservation_or_mix_catalog_generations() {
    struct Unstable {
        omit_preflight: bool,
        generation: Cell<u64>,
    }
    impl HostCatalogSource for Unstable {
        fn identity(&self) -> HostCatalogIdentity<'_> {
            HostCatalogIdentity {
                namespace: "test.unstable",
                generation: self.generation.get(),
                schema: 1,
                rules: 1,
            }
        }
        fn visit(&self, sink: &mut dyn HostCatalogVisitor) -> Result<(), String> {
            if !self.omit_preflight {
                sink.before_operation()?;
            }
            sink.operation(operation(&[]))?;
            self.generation.set(self.generation.get() + 1);
            Ok(())
        }
    }
    let unpaid = Unstable {
        omit_preflight: true,
        generation: Cell::new(1),
    };
    assert!(
        materialize_host_catalog(&unpaid, |_| Ok(()))
            .unwrap_err()
            .contains("not prepaid")
    );
    assert!(
        measure_host_catalog(&unpaid, |_| Ok(()))
            .unwrap_err()
            .contains("not prepaid")
    );
    let changed = Unstable {
        omit_preflight: false,
        generation: Cell::new(1),
    };
    assert!(
        materialize_host_catalog(&changed, |_| Ok(()))
            .unwrap_err()
            .contains("identity changed")
    );
    assert!(
        measure_host_catalog(&changed, |_| Ok(()))
            .unwrap_err()
            .contains("identity changed")
    );
}

#[test]
fn caller_reservation_error_survives_preparation_unchanged() {
    #[derive(Clone, Debug, Eq, PartialEq)]
    struct AdmissionError {
        code: u32,
        requested: u64,
    }
    let original = AdmissionError {
        code: 17,
        requested: 93,
    };
    let result = try_materialize_host_catalog(&BuiltinHostCatalog, |_| Err(original.clone()));
    assert_eq!(
        result.unwrap_err(),
        CatalogBuildError::Reservation(original.clone())
    );
    let result = try_measure_host_catalog(&BuiltinHostCatalog, |_| Err(original.clone()));
    assert_eq!(
        result.unwrap_err(),
        CatalogBuildError::Reservation(original)
    );
}

#[test]
fn effect_appearance_operations_are_typed_and_emitter_scoped() {
    use crate::{ValueType, builtin_operation_specs};
    let specs = builtin_operation_specs();
    for (operation, id, pin, ty) in [
        (
            HostOperation::EffectSetEmitterSize,
            "effect.set_emitter_size",
            "size_multiplier",
            ValueType::Float,
        ),
        (
            HostOperation::EffectSetEmitterTint,
            "effect.set_emitter_tint",
            "tint",
            ValueType::Color,
        ),
    ] {
        assert_eq!(operation.identifier(), id);
        assert_eq!(id.parse(), Ok(operation));
        let spec = specs.iter().find(|spec| spec.operation == operation).unwrap();
        assert_eq!(spec.inputs[0].object_kind, Some(crate::ObjectKind::EffectEmitter));
        assert_eq!((spec.inputs[1].name.as_str(), &spec.inputs[1].ty), (pin, &ty));
        assert!(spec.validate().is_ok());
    }
}

#[test]
fn fire_emitter_path_progress_is_a_typed_command() {
    let operation = HostOperation::EffectSetFireEmitterPathProgress;
    let id = "effect.set_fire_emitter_path_progress";
    assert_eq!(operation.identifier(), id);
    assert_eq!(id.parse(), Ok(operation));
    let spec = crate::builtin_operation_specs()
        .into_iter()
        .find(|spec| spec.operation == operation)
        .unwrap();
    assert_eq!(spec.kind, crate::HostOperationKind::Command);
    assert_eq!(spec.inputs.len(), 2);
    assert_eq!(spec.inputs[0].name, "target");
    assert_eq!(
        spec.inputs[0].object_kind,
        Some(crate::ObjectKind::EffectFireEmitter)
    );
    assert_eq!(spec.inputs[1].name, "value");
    assert_eq!(spec.inputs[1].ty, crate::ValueType::Float);
    assert!(spec.outputs.is_empty());
    spec.validate().unwrap();
}

#[test]
fn effect_audio_commands_require_a_typed_target_and_preserve_readable_legacy_signatures() {
    use crate::{ObjectKind, ValueType, builtin_operation_specs};
    use HostOperation::*;
    let specs = builtin_operation_specs();
    for (op, old, value) in [
        (EffectSoundPlay, EffectPlayAudio, None),
        (EffectSoundPause, EffectPauseAudio, None),
        (EffectSoundStop, EffectStopAudio, None),
        (EffectSoundSeek, EffectSeekAudio, Some(ValueType::Float)),
        (
            EffectSoundSetVolume,
            EffectSetAudioVolume,
            Some(ValueType::Float),
        ),
        (
            EffectSoundSetLooping,
            EffectSetAudioLooping,
            Some(ValueType::Bool),
        ),
    ] {
        assert!(op.is_effect_audio() && !op.is_legacy_effect_audio());
        assert!(!old.is_effect_audio() && old.is_legacy_effect_audio());
        assert_eq!(op.identifier().parse(), Ok(op));
        assert_eq!(old.identifier().parse(), Ok(old));
        let spec = specs.iter().find(|spec| spec.operation == op).unwrap();
        let legacy = specs.iter().find(|spec| spec.operation == old).unwrap();
        assert_eq!(spec.kind, crate::HostOperationKind::Command);
        assert!(spec.outputs.is_empty());
        assert_eq!(spec.inputs.len(), 1 + usize::from(value.is_some()));
        assert_eq!(spec.inputs[0].name, "target");
        assert_eq!(spec.inputs[0].ty, ValueType::Handle);
        assert_eq!(spec.inputs[0].object_kind, Some(ObjectKind::EffectSound));
        assert_eq!(&spec.inputs[1..], legacy.inputs.as_slice());
        if let Some(ty) = value {
            assert_eq!(spec.inputs[1].name, "value");
            assert_eq!(spec.inputs[1].ty, ty);
        }
        spec.validate().unwrap();
        legacy.validate().unwrap();
    }
}
