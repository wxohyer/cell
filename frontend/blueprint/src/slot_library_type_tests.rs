use super::*;
use crate::library_type_test_support::LibraryTypes;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

fn activate(form: &mut SlotInspector, id: &str) -> Result<Option<Option<SlotRequest>>, String> {
    form.action(&UiAction::new(
        form.template.id(id).unwrap(),
        UiActionKind::Activated,
    ))
}
fn select(
    form: &mut SlotInspector,
    id: &str,
    index: usize,
) -> Result<Option<Option<SlotRequest>>, String> {
    form.action(
        &UiAction::new(
            form.template.id(id).unwrap(),
            UiActionKind::SelectionChanged,
        )
        .with_value(UiActionValue::Selection {
            index,
            key: Some(UiSelectionKey::Text(index.to_string())),
        }),
    )
}
fn path(form: &mut SlotInspector, label: &str) {
    let index = form
        .paths
        .iter()
        .position(|path| path.label == label)
        .unwrap();
    assert!(matches!(
        select(form, "slot-path", index).unwrap(),
        Some(None)
    ));
    form.take_rebuild(&Theme::default());
}

#[test]
fn direct_and_forwarded_library_nested_drafts_keep_real_ids_until_one_confirm() {
    let fixture = LibraryTypes::new(81_000_000);
    let mut ids = SequenceIdGenerator::new(81_001_000);
    for imported in [false, true] {
        let outer = ids.generate();
        let mut definition = BlueprintDefinition::new(ids.generate());
        let ty = if imported {
            definition = fixture.receiver(outer, fixture.signature(81_002_000), 81_003_000);
            fixture.imported(outer, fixture.root)
        } else {
            definition.library_imports.push(fixture.library.clone());
            fixture.direct(fixture.root)
        };
        let types = SlotTypes::from_definition(&definition).unwrap();
        let original = default_value(&types, ty, 0).unwrap();
        definition
            .validate_author_value(&original, ty, Default::default())
            .unwrap();
        let before = definition.clone();
        let asset: db::AssetId = ids.generate();
        let target = blueprint_editor::attachment_authoring::slot_member_ref(
            asset.into_raw(),
            ids.generate(),
            "variables",
            ids.generate::<blueprint_editor::VariableId>(),
        );
        let (_, mut form) = SlotInspector::new(
            vec![SlotEntry {
                target: target.clone(),
                label: "Envelope".into(),
                editor: SlotEditorKind::Value {
                    ty,
                    value: original.clone(),
                    types,
                },
            }],
            &Theme::default(),
        )
        .unwrap();
        for cancel in [true, false] {
            path(&mut form, "值.rows");
            assert!(matches!(
                activate(&mut form, "slot-add").unwrap(),
                Some(None)
            ));
            form.take_rebuild(&Theme::default());
            path(&mut form, "值.rows[0].count");
            assert!(matches!(
                form.action(
                    &UiAction::new(
                        form.template.id("slot-value").unwrap(),
                        UiActionKind::ValueChanged
                    )
                    .with_value(UiActionValue::Text("12".into()))
                )
                .unwrap(),
                Some(None)
            ));
            // Add and remove another complete row. The first row's edit and the
            // fields following the array must keep their positions and identities.
            path(&mut form, "值.rows");
            let before_resize = form.value_candidate().unwrap();
            for action in ["slot-add", "slot-remove"] {
                assert!(matches!(activate(&mut form, action).unwrap(), Some(None)));
                form.take_rebuild(&Theme::default());
                let SlotEditorKind::Value { types, .. } = &form.entries[0].editor else {
                    panic!()
                };
                let draft = form.draft.as_ref().unwrap();
                let expected = ValuePath::root(draft, types).unwrap();
                assert_eq!(form.paths.len(), expected.len());
                for (actual, expected) in form.paths.iter().zip(expected) {
                    assert_eq!(actual.label, expected.label);
                    assert_eq!(at(draft, &actual.parts), at(draft, &expected.parts));
                }
                assert_eq!(form.paths[form.path].label, "值.rows");
            }
            assert_eq!(form.value_candidate().unwrap(), before_resize);
            path(&mut form, "值.rows[0].mode");
            assert_eq!(
                form.choices()
                    .iter()
                    .map(|(label, _)| label.as_str())
                    .collect::<Vec<_>>(),
                vec!["Closed", "Open"]
            );
            assert!(select(&mut form, "slot-choice", 99).is_err());
            assert!(matches!(
                select(&mut form, "slot-choice", 1).unwrap(),
                Some(None)
            ));
            assert_eq!(
                definition, before,
                "Draft must not mutate the author definition"
            );
            let SlotEditorKind::Value { value, .. } = &form.entries[0].editor else {
                panic!()
            };
            assert_eq!(
                value, &original,
                "Draft must not replace the readonly entry value"
            );
            if cancel {
                assert!(matches!(
                    activate(&mut form, "slot-cancel").unwrap(),
                    Some(None)
                ));
                assert_eq!(form.draft, Some(original.clone()));
                assert!(!form.dirty);
                form.take_rebuild(&Theme::default());
                continue;
            }
            let request = activate(&mut form, "slot-apply")
                .unwrap()
                .flatten()
                .unwrap();
            assert_eq!(request.operation.as_str(), "behavior.slot_initial_set");
            assert_eq!(request.target, target);
            let candidate = blueprint_editor::behavior::parse_author_value(
                &request.arguments[&name("behavior.value").unwrap()],
            )
            .unwrap();
            definition
                .validate_author_value(&candidate, ty, Default::default())
                .unwrap();
            let AuthorValue::Struct { fields, ty: actual } = candidate else {
                panic!()
            };
            assert_eq!(actual, ty);
            let qualify = |id| {
                if imported {
                    fixture.imported(outer, id)
                } else {
                    fixture.direct(id)
                }
            };
            let AuthorValue::Array { ty: list_ty, items } = &fields[&fixture.rows] else {
                panic!()
            };
            assert_eq!(*list_ty, qualify(fixture.list));
            let AuthorValue::Struct {
                ty: row_ty,
                fields: row,
            } = &items[0]
            else {
                panic!()
            };
            assert_eq!(*row_ty, qualify(fixture.row));
            assert_eq!(row[&fixture.count], AuthorValue::Integer(12));
            assert_eq!(
                row[&fixture.row_mode],
                AuthorValue::Enum {
                    ty: qualify(fixture.mode),
                    variant: fixture.second
                }
            );
            assert_eq!(
                fields[&fixture.state],
                AuthorValue::Enum {
                    ty: qualify(fixture.mode),
                    variant: fixture.first
                }
            );
            assert_eq!(fields[&fixture.label], AuthorValue::String("".into()));
            assert_eq!(
                definition, before,
                "Confirm produces a request, never a Widget author write"
            );
        }
    }
}

#[test]
fn public_constructor_factory_and_duplicate_type_ids_never_flatten_library_context() {
    let fixture = LibraryTypes::new(81_010_000);
    let signature = fixture.signature(81_011_000);
    let types = SlotTypes::from_public_signature(&signature).unwrap();
    let value = default_value(&types, signature.inputs[0].data_type, 0).unwrap();
    assert_eq!(value.data_type(), Some(fixture.direct(fixture.root)));
    let mut other = fixture.library.clone();
    let mut ids = SequenceIdGenerator::new(81_012_000);
    other.id = ids.generate();
    other.library.version = "2.0.0".into();
    for reference in &mut other.callables {
        reference.identity.library = other.library.identity();
    }
    other.validate(Default::default()).unwrap();
    let mut types = types;
    types.libraries.push(other.clone());
    let other_ty = PinType::LibraryType {
        import: other.id,
        type_id: fixture.root,
    };
    assert_ne!(default_value(&types, other_ty, 0).unwrap(), value);
    let foreign = PinType::LibraryType {
        import: ids.generate(),
        type_id: fixture.root,
    };
    assert!(default_value(&types, foreign, 0).is_err());
    types.libraries.push(fixture.library.clone());
    assert!(
        default_value(&types, fixture.direct(fixture.root), 0).is_err(),
        "ambiguous descriptors must not choose the first source"
    );
}

#[test]
fn actual_forwarded_public_property_constructor_draft_keeps_its_inner_library_contract() {
    use blueprint_editor::{
        DeclarationSource, InterfaceDeclaration, InterfaceKind, InterfaceVisibility,
        PortDeclaration, QualifiedInterface, VariableDeclaration,
        public_interface_signature_with_source,
    };
    let fixture = LibraryTypes::new(81_013_000);
    let mut ids = SequenceIdGenerator::new(81_014_000);
    let outer = ids.generate();
    let provider = fixture.signature(81_018_000);
    let project = provider.qualified.project;
    let mut definition = fixture.receiver(outer, provider, 81_019_000);
    let ty = fixture.imported(outer, fixture.list);
    let initial = default_value(&SlotTypes::from_definition(&definition).unwrap(), ty, 0).unwrap();
    let variable = ids.generate();
    let export = ids.generate();
    definition.variables.push(VariableDeclaration {
        id: variable,
        name: "rows".into(),
        data_type: ty,
        default: initial.clone(),
    });
    definition.interfaces.push(InterfaceDeclaration {
        id: export,
        name: "Rows property".into(),
        kind: InterfaceKind::Property,
        purity: blueprint_editor::FunctionPurity::Impure,
        visibility: InterfaceVisibility::Public,
        inputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: ty,
        }],
        outputs: vec![PortDeclaration {
            id: ids.generate(),
            name: "value".into(),
            data_type: ty,
        }],
        graph: None,
        variable: Some(variable),
        event: None,
    });
    let asset = ids.next_raw();
    let signature = public_interface_signature_with_source(
        &definition,
        QualifiedInterface {
            project,
            owner_asset: asset,
            definition: definition.id,
            export,
        },
        DeclarationSource {
            project,
            asset,
            definition: definition.id,
            pinned_revision: None,
        },
    )
    .unwrap();
    assert_eq!(signature.inputs[0].data_type, ty);
    let types = SlotTypes::from_public_signature(&signature).unwrap();
    assert_eq!(
        types.imported_libraries[&outer],
        signature.required_library_types
    );
    assert_eq!(
        types.imported_libraries[&outer].len(),
        1,
        "input/output reuse must not duplicate the contract"
    );
    assert_eq!(default_value(&types, ty, 0).unwrap(), initial);
    let fake_outer = ids.generate();
    let fake_library = ids.generate();
    for wrong in [
        fixture.imported(fake_outer, fixture.list),
        PinType::ImportedLibraryType {
            import: outer,
            library: fake_library,
            type_id: fixture.list,
        },
    ] {
        assert!(default_value(&types, wrong, 0).is_err());
    }
    let before = definition.clone();
    let target = blueprint_editor::attachment_authoring::slot_member_ref(
        asset,
        ids.generate(),
        "variables",
        variable,
    );
    let (_, mut form) = SlotInspector::new(
        vec![SlotEntry {
            target: target.clone(),
            label: "Rows".into(),
            editor: SlotEditorKind::Value {
                ty,
                value: initial.clone(),
                types,
            },
        }],
        &Theme::default(),
    )
    .unwrap();
    for cancel in [true, false] {
        activate(&mut form, "slot-add").unwrap();
        form.take_rebuild(&Theme::default());
        path(&mut form, "值[0].count");
        form.action(
            &UiAction::new(
                form.template.id("slot-value").unwrap(),
                UiActionKind::ValueChanged,
            )
            .with_value(UiActionValue::Text("23".into())),
        )
        .unwrap();
        path(&mut form, "值[0].mode");
        let prior = form.draft.clone();
        assert!(select(&mut form, "slot-choice", 2).is_err());
        assert_eq!(form.draft, prior, "unlisted variant must not modify Draft");
        select(&mut form, "slot-choice", 1).unwrap();
        assert_eq!(definition, before);
        if cancel {
            activate(&mut form, "slot-cancel").unwrap();
            assert_eq!(form.draft, Some(initial.clone()));
            assert!(!form.dirty);
            form.take_rebuild(&Theme::default());
            continue;
        }
        let request = activate(&mut form, "slot-apply")
            .unwrap()
            .flatten()
            .unwrap();
        assert_eq!(request.target, target);
        assert_eq!(request.operation.as_str(), "behavior.slot_initial_set");
        let candidate = blueprint_editor::behavior::parse_author_value(
            &request.arguments[&name("behavior.value").unwrap()],
        )
        .unwrap();
        let expected = AuthorValue::Array {
            ty,
            items: vec![AuthorValue::Struct {
                ty: fixture.imported(outer, fixture.row),
                fields: std::collections::BTreeMap::from([
                    (fixture.count, AuthorValue::Integer(23)),
                    (
                        fixture.row_mode,
                        AuthorValue::Enum {
                            ty: fixture.imported(outer, fixture.mode),
                            variant: fixture.second,
                        },
                    ),
                ]),
            }],
        };
        assert_eq!(candidate, expected);
        definition
            .validate_author_value(&candidate, ty, Default::default())
            .unwrap();
        assert_eq!(
            definition, before,
            "confirmation only returns the existing author Command request"
        );
    }
}

#[test]
fn legacy_definition_forwarding_keeps_disjoint_types_and_rejects_same_id_origins() {
    use blueprint_editor::{DeclarationSource, ImportedTypeContract};
    let fixture = LibraryTypes::new(81_015_000);
    let mut ids = SequenceIdGenerator::new(81_016_000);
    let mut signature = fixture.signature(81_017_000);
    signature.required_library_types.clear();
    let import = ids.generate();
    let first = ids.generate();
    let second = ids.generate();
    for (id, label) in [(first, "FirstCounts"), (second, "SecondCounts")] {
        signature.required_import_types.push(ImportedTypeContract {
            import,
            source: DeclarationSource {
                project: signature.qualified.project,
                asset: ids.next_raw(),
                definition: ids.generate(),
                pinned_revision: None,
            },
            types: vec![TypeDeclaration {
                id,
                name: label.into(),
                body: TypeDeclarationKind::Array {
                    element_numeric: None,
                    element: PinType::Integer,
                    max_items: 2,
                },
            }],
        });
    }
    let first_ty = PinType::ImportedType {
        import,
        type_id: first,
    };
    signature.inputs[0].data_type = first_ty;
    signature.outputs[0].data_type = first_ty;
    signature.validate().unwrap();
    let types = SlotTypes::from_public_signature(&signature).unwrap();
    for id in [first, second] {
        let ty = PinType::ImportedType {
            import,
            type_id: id,
        };
        assert_eq!(
            default_value(&types, ty, 0).unwrap(),
            AuthorValue::Array { ty, items: vec![] }
        );
    }
    signature.required_import_types[1].types[0].id = first;
    assert!(signature.validate().is_err());
    assert!(
        SlotTypes::from_public_signature(&signature).is_err(),
        "same TypeId from two real sources must not pick the first table"
    );
}

#[test]
fn library_array_capacity_path_and_text_budgets_reject_without_author_writes() {
    let fixture = LibraryTypes::new(81_020_000);
    let mut ids = SequenceIdGenerator::new(81_021_000);
    let types = SlotTypes {
        libraries: vec![fixture.library.clone()],
        ..Default::default()
    };
    let ty = fixture.direct(fixture.list);
    let original = default_value(&types, ty, 0).unwrap();
    let target = blueprint_editor::attachment_authoring::slot_member_ref(
        ids.next_raw(),
        ids.generate(),
        "variables",
        ids.generate::<blueprint_editor::VariableId>(),
    );
    let (_, mut form) = SlotInspector::new(
        vec![SlotEntry {
            target,
            label: "Rows".into(),
            editor: SlotEditorKind::Value {
                ty,
                value: original.clone(),
                types,
            },
        }],
        &Theme::default(),
    )
    .unwrap();
    for _ in 0..2 {
        activate(&mut form, "slot-add").unwrap();
        form.take_rebuild(&Theme::default());
    }
    let before = form.draft.clone();
    path(&mut form, "值[0].count");
    assert!(
        form.action(
            &UiAction::new(
                form.template.id("slot-value").unwrap(),
                UiActionKind::ValueChanged
            )
            .with_value(UiActionValue::Text("1".repeat(16385)))
        )
        .is_err()
    );
    assert_eq!(form.draft, before);
    path(&mut form, "值");
    assert!(
        activate(&mut form, "slot-add")
            .err()
            .unwrap()
            .contains("容量")
    );
    assert_eq!(form.draft, before);
    assert!(matches!(
        activate(&mut form, "slot-cancel").unwrap(),
        Some(None)
    ));
    assert_eq!(form.draft, Some(original));
    let mut wide = fixture.library.clone();
    wide.library.types = vec![TypeDeclaration {
        id: fixture.list,
        name: "Wide".into(),
        body: TypeDeclarationKind::Array {
            element_numeric: None,
            element: PinType::Integer,
            max_items: 4096,
        },
    }];
    wide.validate(Default::default()).unwrap();
    let target = blueprint_editor::attachment_authoring::slot_member_ref(
        ids.next_raw(),
        ids.generate(),
        "variables",
        ids.generate::<blueprint_editor::VariableId>(),
    );
    assert!(
        SlotInspector::new(
            vec![SlotEntry {
                target,
                label: "Wide".into(),
                editor: SlotEditorKind::Value {
                    ty,
                    value: AuthorValue::Array {
                        ty,
                        items: vec![AuthorValue::Integer(0); 4096]
                    },
                    types: SlotTypes {
                        libraries: vec![wide],
                        ..Default::default()
                    }
                }
            }],
            &Theme::default()
        )
        .is_err()
    );
}
#[test]
fn numeric_defaults_and_array_add_use_the_declared_legal_range() {
    use blueprint_editor::{
        NumericContract,
        function_library_contract::{ScalarConstraints, ScalarType},
    };
    let mut ids = SequenceIdGenerator::new(407_000_000);
    let array = ids.generate();
    let types = SlotTypes {
        local: vec![TypeDeclaration {
            id: array,
            name: "Positive".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Number,
                max_items: 2,
                element_numeric: Some(NumericContract {
                    value_type: ScalarType::Number32,
                    constraints: ScalarConstraints::Number {
                        min: Some(0.1),
                        max: Some(0.2),
                    },
                }),
            },
        }],
        ..Default::default()
    };
    let target = blueprint_editor::attachment_authoring::slot_member_ref(
        ids.next_raw(),
        ids.generate(),
        "variables",
        ids.generate::<blueprint_editor::VariableId>(),
    );
    let initial = AuthorValue::Array {
        ty: PinType::NamedType(array),
        items: vec![],
    };
    let (_, mut form) = SlotInspector::new(
        vec![SlotEntry {
            target,
            label: "positive".into(),
            editor: SlotEditorKind::Value {
                ty: PinType::NamedType(array),
                value: initial.clone(),
                types: types.clone(),
            },
        }],
        &Theme::default(),
    )
    .unwrap();
    assert!(matches!(
        activate(&mut form, "slot-add").unwrap(),
        Some(None)
    ));
    let AuthorValue::Array { items, .. } = form.draft.as_ref().unwrap() else {
        unreachable!()
    };
    assert_eq!(items[0], AuthorValue::Number(f64::from(0.1f32)));
    assert!(matches!(
        activate(&mut form, "slot-cancel").unwrap(),
        Some(None)
    ));
    assert_eq!(form.draft.as_ref().unwrap(), &initial);
    let mut impossible = types;
    let TypeDeclarationKind::Array {
        element_numeric, ..
    } = &mut impossible.local[0].body
    else {
        unreachable!()
    };
    element_numeric.as_mut().unwrap().constraints = ScalarConstraints::Number {
        min: Some(0.1),
        max: Some(0.1),
    };
    if let SlotEditorKind::Value { types, .. } = &mut form.entries[0].editor {
        *types = impossible;
    }
    assert!(activate(&mut form, "slot-add").is_err());
    assert_eq!(form.draft.as_ref().unwrap(), &initial);
}
