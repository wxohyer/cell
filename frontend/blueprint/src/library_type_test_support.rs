//! Readonly descriptor fixtures. These are deliberately uninstalled publications.
use blueprint_editor::function_library_contract::*;
use blueprint_editor::*;
use cell_id::{IdGenerator, IdGeneratorExt, SequenceIdGenerator};

pub(crate) struct LibraryTypes {
    pub library: LibraryImport,
    pub root: TypeId,
    pub list: TypeId,
    pub row: TypeId,
    pub mode: TypeId,
    pub rows: FieldId,
    pub state: FieldId,
    pub label: FieldId,
    pub count: FieldId,
    pub row_mode: FieldId,
    pub first: VariantId,
    pub second: VariantId,
}
impl LibraryTypes {
    pub fn new(seed: u128) -> Self {
        let mut ids = SequenceIdGenerator::new(seed);
        let root = ids.generate();
        let list = ids.generate();
        let row = ids.generate();
        let mode = ids.generate();
        let rows = ids.generate();
        let state = ids.generate();
        let label = ids.generate();
        let count = ids.generate();
        let row_mode = ids.generate();
        let first = ids.generate();
        let second = ids.generate();
        let spec = LibrarySpec {
            schema_id: FUNCTION_LIBRARY_SCHEMA_ID.into(),
            schema_version: 1,
            id: "org.example.readonly-types".into(),
            namespace: ids.next_raw(),
            version: "1.0.0".into(),
            name: "只读类型库".into(),
            description: "metadata does not prove installation".into(),
            types: vec![
                TypeDeclaration {
                    id: root,
                    name: "Envelope".into(),
                    body: TypeDeclarationKind::Struct {
                        fields: vec![
                            StructFieldDeclaration {
                                numeric: None,
                                id: rows,
                                name: "rows".into(),
                                data_type: PinType::NamedType(list),
                            },
                            StructFieldDeclaration {
                                numeric: None,
                                id: state,
                                name: "state".into(),
                                data_type: PinType::NamedType(mode),
                            },
                            StructFieldDeclaration {
                                numeric: None,
                                id: label,
                                name: "label".into(),
                                data_type: PinType::String,
                            },
                        ],
                    },
                },
                TypeDeclaration {
                    id: list,
                    name: "Rows".into(),
                    body: TypeDeclarationKind::Array {
                        element_numeric: None,
                        element: PinType::NamedType(row),
                        max_items: 2,
                    },
                },
                TypeDeclaration {
                    id: row,
                    name: "Row".into(),
                    body: TypeDeclarationKind::Struct {
                        fields: vec![
                            StructFieldDeclaration {
                                numeric: None,
                                id: count,
                                name: "count".into(),
                                data_type: PinType::Integer,
                            },
                            StructFieldDeclaration {
                                numeric: None,
                                id: row_mode,
                                name: "mode".into(),
                                data_type: PinType::NamedType(mode),
                            },
                        ],
                    },
                },
                TypeDeclaration {
                    id: mode,
                    name: "Mode".into(),
                    body: TypeDeclarationKind::Enum {
                        variants: vec![
                            EnumVariantDeclaration {
                                id: first,
                                name: "Closed".into(),
                            },
                            EnumVariantDeclaration {
                                id: second,
                                name: "Open".into(),
                            },
                        ],
                    },
                },
            ],
            functions: vec![CallableSpec {
                host_context: None,
                id: "metadata_anchor".into(),
                version: "1.0.0".into(),
                name: "Descriptor anchor".into(),
                category: "Tests".into(),
                description: "".into(),
                effect: CallableEffect::Compute,
                call_kind: CallableKind::Function,
                determinism: CallableDeterminism::InputDeterministic,
                query_epoch: QueryEpoch::None,
                state_model: CallableStateModel::Invocation,
                inputs: vec![],
                parameters: vec![],
                outputs: vec![],
                capabilities: vec![],
                errors: vec![],
            }],
        };
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: spec.identity(),
                function_id: "metadata_anchor".into(),
                contract_version: "1.0.0".into(),
                contract_digest: format!("sha256:{}", "f".repeat(64)),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "uninstalled-types-test-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        let library = LibraryImport {
            reference_owner: None,
            id: ids.generate(),
            library: spec,
            callables: vec![reference],
            package_source: None,
        };
        library.validate(Default::default()).unwrap();
        Self {
            library,
            root,
            list,
            row,
            mode,
            rows,
            state,
            label,
            count,
            row_mode,
            first,
            second,
        }
    }
    pub fn direct(&self, type_id: TypeId) -> PinType {
        PinType::LibraryType {
            import: self.library.id,
            type_id,
        }
    }
    pub fn imported(&self, outer: ImportId, type_id: TypeId) -> PinType {
        PinType::ImportedLibraryType {
            import: outer,
            library: self.library.id,
            type_id,
        }
    }
    pub fn signature(&self, seed: u128) -> PublicInterfaceSignature {
        let mut ids = SequenceIdGenerator::new(seed);
        let mut definition = BlueprintDefinition::new(ids.generate());
        definition.library_imports.push(self.library.clone());
        let ty = self.direct(self.root);
        let value = crate::slot_inspector::default_value(
            &crate::slot_inspector::SlotTypes::from_definition(&definition).unwrap(),
            ty,
            0,
        )
        .unwrap();
        let variable = ids.generate();
        definition.variables.push(VariableDeclaration {
            id: variable,
            name: "envelope".into(),
            data_type: ty,
            default: value,
        });
        let export = ids.generate();
        definition.interfaces.push(InterfaceDeclaration {
            id: export,
            name: "Envelope property".into(),
            kind: InterfaceKind::Property,
            purity: FunctionPurity::Impure,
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
        let project = ids.next_raw();
        let asset = ids.next_raw();
        public_interface_signature_with_source(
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
        .unwrap()
    }
    pub fn receiver(
        &self,
        outer: ImportId,
        signature: PublicInterfaceSignature,
        seed: u128,
    ) -> BlueprintDefinition {
        let mut ids = SequenceIdGenerator::new(seed);
        let mut definition = BlueprintDefinition::new(ids.generate());
        let binding = ids.generate();
        definition.bindings.push(BindingDeclaration {
            id: binding,
            name: "public_target".into(),
            kind: BindingKind::Resource,
        });
        definition.imports.push(InterfaceImport {
            id: outer,
            name: "Forwarded contract".into(),
            binding,
            signature,
        });
        definition.validate(Default::default()).unwrap();
        definition
    }
}
