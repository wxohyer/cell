//! Width-aware display is presentation only; author candidates retain full bits.
use super::*;
use crate::library_type_test_support::LibraryTypes;
use blueprint_editor::function_library_contract::{ScalarConstraints, ScalarType};
use blueprint_editor::{NumericContract, StructFieldDeclaration, TypeId};
use cell_id::{IdGeneratorExt, SequenceIdGenerator};

#[cfg(target_arch = "wasm32")]
wasm_bindgen_test::wasm_bindgen_test_configure!(run_in_browser);

const WIDE: f64 = 0.10000000000000003;
const VECTOR: [f64; 3] = [WIDE, 1.0000000000000002, -0.12345678901234568];

struct Fixture {
    definition: BlueprintDefinition,
    form: SlotInspector,
    original: AuthorValue,
    narrow: FieldId,
    wide: FieldId,
    plain: FieldId,
    vector: FieldId,
    items: FieldId,
}
fn fixture(library: bool) -> Fixture {
    let mut ids = SequenceIdGenerator::new(94_600_000);
    let root: TypeId = ids.generate();
    let list: TypeId = ids.generate();
    let narrow: FieldId = ids.generate();
    let wide: FieldId = ids.generate();
    let plain: FieldId = ids.generate();
    let vector: FieldId = ids.generate();
    let items: FieldId = ids.generate();
    let number = |value_type| {
        Some(NumericContract {
            value_type,
            constraints: ScalarConstraints::None,
        })
    };
    let declarations = vec![
        TypeDeclaration {
            id: root,
            name: "Measurements".into(),
            body: TypeDeclarationKind::Struct {
                fields: vec![
                    StructFieldDeclaration {
                        id: narrow,
                        name: "narrow".into(),
                        data_type: PinType::Number,
                        numeric: number(ScalarType::Number32),
                    },
                    StructFieldDeclaration {
                        id: wide,
                        name: "wide".into(),
                        data_type: PinType::Number,
                        numeric: number(ScalarType::Number),
                    },
                    StructFieldDeclaration {
                        id: plain,
                        name: "plain".into(),
                        data_type: PinType::Number,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: vector,
                        name: "vector".into(),
                        data_type: PinType::Vector,
                        numeric: None,
                    },
                    StructFieldDeclaration {
                        id: items,
                        name: "items".into(),
                        data_type: PinType::NamedType(list),
                        numeric: None,
                    },
                ],
            },
        },
        TypeDeclaration {
            id: list,
            name: "Binary32Measurements".into(),
            body: TypeDeclarationKind::Array {
                element: PinType::Number,
                max_items: 4,
                element_numeric: number(ScalarType::Number32),
            },
        },
    ];
    let mut definition = BlueprintDefinition::new(ids.generate());
    let import = if library {
        // Reuse the existing readonly, uninstalled descriptor fixture. Only its
        // type closure changes; this test never grants execution or VM source.
        let mut types = LibraryTypes::new(94_700_000);
        types.library.library.types = declarations;
        types.library.validate(Default::default()).unwrap();
        let import = types.library.id;
        definition.library_imports.push(types.library);
        Some(import)
    } else {
        definition.types = declarations;
        None
    };
    let ty = |id| match import {
        Some(import) => PinType::LibraryType {
            import,
            type_id: id,
        },
        None => PinType::NamedType(id),
    };
    let mut original = AuthorValue::Struct {
        ty: ty(root),
        fields: [
            (narrow, AuthorValue::Number(0.1)),
            (wide, AuthorValue::Number(WIDE)),
            (plain, AuthorValue::Number(WIDE)),
            (vector, AuthorValue::Vector(VECTOR)),
            (
                items,
                AuthorValue::Array {
                    ty: ty(list),
                    items: vec![AuthorValue::Number(0.1)],
                },
            ),
        ]
        .into(),
    };
    definition
        .normalize_author_value(&mut original, ty(root), Default::default())
        .unwrap();
    definition
        .validate_author_value(&original, ty(root), Default::default())
        .unwrap();
    let types = SlotTypes::from_definition(&definition).unwrap();
    let asset: db::AssetId = ids.generate();
    let target = blueprint_editor::attachment_authoring::slot_member_ref(
        asset.into_raw(),
        ids.generate(),
        "variables",
        ids.generate::<blueprint_editor::VariableId>(),
    );
    let (_, form) = SlotInspector::new(
        vec![SlotEntry {
            target,
            label: "Measurements".into(),
            editor: SlotEditorKind::Value {
                ty: ty(root),
                value: original.clone(),
                types,
            },
        }],
        &Theme::default(),
    )
    .unwrap();
    Fixture {
        definition,
        form,
        original,
        narrow,
        wide,
        plain,
        vector,
        items,
    }
}
fn select_path(form: &mut SlotInspector, label: &str) {
    let index = form
        .paths
        .iter()
        .position(|path| path.label == label)
        .expect("path from actual metadata");
    let path_id = form.output_mut().id("slot-path").unwrap();
    let result = form
        .action(
            &UiAction::new(path_id, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index,
                    key: Some(UiSelectionKey::Text(index.to_string())),
                },
            ),
        )
        .unwrap();
    assert!(
        matches!(result, Some(None)),
        "path selection never emits a Command request"
    );
    form.take_rebuild(&Theme::default());
}
fn fields(value: &AuthorValue) -> &BTreeMap<FieldId, AuthorValue> {
    let AuthorValue::Struct { fields, .. } = value else {
        panic!("Measurements record")
    };
    fields
}
fn number_bits(value: &AuthorValue) -> u64 {
    let AuthorValue::Number(value) = value else {
        panic!("Number leaf")
    };
    value.to_bits()
}
macro_rules! presentation_test { ($name:ident,$body:block) => { #[cfg_attr(target_arch="wasm32",wasm_bindgen_test::wasm_bindgen_test)] #[cfg_attr(not(target_arch="wasm32"),test)] fn $name() $body }; }

presentation_test!(
    number32_record_and_array_show_short_text_without_replacing_canonical_bits,
    {
        for library in [false, true] {
            let mut f = fixture(library);
            let expected = f64::from(0.1f32).to_bits();
            assert_ne!(
                expected,
                0.1f64.to_bits(),
                "the canonical transport really differs from decimal binary64"
            );
            select_path(&mut f.form, "值.narrow");
            assert_eq!(
                f.form.current_numeric().unwrap().value_type,
                ScalarType::Number32
            );
            assert_eq!(f.form.input, "0.1");
            let candidate = f.form.value_candidate().unwrap();
            assert_eq!(number_bits(&fields(&candidate)[&f.narrow]), expected);
            select_path(&mut f.form, "值.items[0]");
            assert_eq!(
                f.form.current_numeric().unwrap().value_type,
                ScalarType::Number32
            );
            assert_eq!(f.form.input, "0.1");
            let candidate = f.form.value_candidate().unwrap();
            let AuthorValue::Array { items, .. } = &fields(&candidate)[&f.items] else {
                panic!("bounded list")
            };
            assert_eq!(number_bits(&items[0]), expected);
            assert_eq!(
                candidate, f.original,
                "display shortening never rewrites author candidate"
            );
        }
    }
);

presentation_test!(
    ordinary_binary64_and_vector_never_inherit_number32_display_rounding,
    {
        for library in [false, true] {
            let mut f = fixture(library);
            select_path(&mut f.form, "值.narrow");
            assert_eq!(f.form.input, "0.1");
            select_path(&mut f.form, "值.wide");
            assert_eq!(
                f.form.current_numeric().unwrap().value_type,
                ScalarType::Number
            );
            assert_eq!(f.form.input, "0.10000000000000003");
            select_path(&mut f.form, "值.plain");
            assert!(f.form.current_numeric().is_none());
            assert_eq!(f.form.input, "0.10000000000000003");
            select_path(&mut f.form, "值.vector");
            assert!(f.form.current_numeric().is_none());
            assert_eq!(
                f.form.input,
                "0.10000000000000003, 1.0000000000000002, -0.12345678901234568"
            );
            let candidate = f.form.value_candidate().unwrap();
            assert_eq!(number_bits(&fields(&candidate)[&f.wide]), WIDE.to_bits());
            assert_eq!(number_bits(&fields(&candidate)[&f.plain]), WIDE.to_bits());
            let AuthorValue::Vector(value) = &fields(&candidate)[&f.vector] else {
                panic!("Vector")
            };
            assert_eq!(value.map(f64::to_bits), VECTOR.map(f64::to_bits));
            assert_eq!(candidate, f.original);
        }
    }
);

presentation_test!(
    repeated_width_aware_path_selection_is_readonly_and_never_emits_a_request,
    {
        let mut f = fixture(true);
        let before = f.definition.clone();
        for _ in 0..16 {
            for label in ["值.narrow", "值.wide", "值.items[0]", "值.vector"] {
                select_path(&mut f.form, label);
            }
            assert!(!f.form.dirty);
            assert_eq!(f.form.value_candidate().unwrap(), f.original);
        }
        let SlotEditorKind::Value { value, .. } = &f.form.entries[0].editor else {
            unreachable!()
        };
        assert_eq!(
            value, &f.original,
            "readonly entry never becomes a display copy"
        );
        assert_eq!(f.definition, before);
    }
);

presentation_test!(
    typing_number32_text_only_stages_a_draft_and_cancel_restores_original_bits,
    {
        let mut f = fixture(true);
        let before = f.definition.clone();
        select_path(&mut f.form, "值.narrow");
        let value_id = f.form.output_mut().id("slot-value").unwrap();
        for text in ["0.2", "0.25"] {
            let result = f
                .form
                .action(
                    &UiAction::new(value_id, UiActionKind::ValueChanged)
                        .with_value(UiActionValue::Text(text.into())),
                )
                .unwrap();
            assert!(
                matches!(result, Some(None)),
                "text input is Draft-only, not a SlotRequest/Command"
            );
        }
        assert!(f.form.dirty);
        assert_eq!(f.form.input, "0.25");
        assert_eq!(
            number_bits(&fields(&f.form.value_candidate().unwrap())[&f.narrow]),
            0.25f64.to_bits()
        );
        let SlotEditorKind::Value { value, .. } = &f.form.entries[0].editor else {
            unreachable!()
        };
        assert_eq!(value, &f.original);
        assert_eq!(f.definition, before);
        let cancel_id = f.form.output_mut().id("slot-cancel").unwrap();
        assert!(matches!(
            f.form
                .action(&UiAction::new(cancel_id, UiActionKind::Activated))
                .unwrap(),
            Some(None)
        ));
        f.form.take_rebuild(&Theme::default());
        select_path(&mut f.form, "值.narrow");
        assert!(!f.form.dirty);
        assert_eq!(f.form.input, "0.1");
        assert_eq!(
            number_bits(&fields(&f.form.value_candidate().unwrap())[&f.narrow]),
            f64::from(0.1f32).to_bits()
        );
        assert_eq!(f.definition, before);
    }
);
