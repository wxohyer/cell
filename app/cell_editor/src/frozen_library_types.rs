//! Type-only imports use the same verified frozen catalog as executable calls.
//! Candidate construction does not grant execution or write author documents.
use crate::run_compile::PreparedRunInput;
#[cfg(test)]
use blueprint::{LibraryCallError, LibraryCallErrorKind};
use blueprint::{LibraryTypePublication, LibraryTypeSource, TypeSource};
use blueprint_editor::{LibraryCatalogEntry, function_library::ImplementationRef};
use cell_runtime::LibraryTypeClosureCandidate;
use std::{collections::BTreeMap, sync::Arc};

const MAX_TYPE_SOURCES: usize = 64;

fn source_from_entry(entry: &LibraryCatalogEntry) -> Result<Arc<LibraryTypeSource>, String> {
    entry.validate()?;
    let digest = cell_blueprint_function::library_type_contract_digest(&entry.library)
        .map_err(|error| error.to_string())?;
    let publication = match &entry.reference.implementation {
        ImplementationRef::Builtin {
            implementation_release,
            targets,
        } => {
            let mut targets = targets.clone();
            targets.sort();
            LibraryTypePublication::Builtin {
                release: implementation_release.clone(),
                targets,
            }
        }
        ImplementationRef::Wasm { package_digest, .. } => LibraryTypePublication::Wasm {
            package_digest: package_digest.clone(),
        },
    };
    LibraryTypeSource::new(
        entry.library.identity(),
        "1".into(),
        digest,
        publication,
        entry.package_source,
    )
}

fn same_publication(source: &LibraryTypeSource, entry: &LibraryCatalogEntry) -> bool {
    if source.identity() != &entry.library.identity()
        || source.package_source() != entry.package_source
    {
        return false;
    }
    match (source.publication(), &entry.reference.implementation) {
        (
            LibraryTypePublication::Builtin { release, targets },
            ImplementationRef::Builtin {
                implementation_release,
                targets: actual,
            },
        ) => {
            let mut actual = actual.clone();
            actual.sort();
            release == implementation_release && targets == &actual
        }
        (
            LibraryTypePublication::Wasm { package_digest },
            ImplementationRef::Wasm {
                package_digest: actual,
                ..
            },
        ) => package_digest == actual,
        _ => false,
    }
}

fn matching_entry<'a>(
    input: &'a PreparedRunInput,
    source: &LibraryTypeSource,
) -> Result<&'a LibraryCatalogEntry, String> {
    // Every callable of one publication must refer to the same complete frozen
    // contract. A type-only graph cannot resolve an ambiguous catalog by order.
    let mut matches = input
        .library_catalog
        .iter()
        .filter(|entry| same_publication(source, entry));
    let entry = matches.next().ok_or("库类型来源不在已授权的冻结目录中")?;
    if matches.any(|other| other.library.as_ref() != entry.library.as_ref()) {
        return Err("同一库类型发布含冲突的冻结声明".into());
    }
    if source_from_entry(entry)?.as_ref() != source {
        return Err("库类型合同与冻结目录的完整来源不一致".into());
    }
    Ok(entry)
}

pub(crate) fn candidates(
    input: &PreparedRunInput,
) -> Result<Vec<LibraryTypeClosureCandidate>, String> {
    let mut sources = BTreeMap::new();
    for program in input.programs.values() {
        for key in program.types.keys() {
            let TypeSource::Library(source) = &key.source else {
                continue;
            };
            if !sources.contains_key(source) {
                if sources.len() >= MAX_TYPE_SOURCES {
                    return Err("冻结库类型来源超过本次运行上限".into());
                }
                let entry = matching_entry(input, source)?;
                sources.insert(source.clone(), entry.library.clone());
            }
        }
    }
    Ok(sources
        .into_iter()
        .map(|(source, library)| LibraryTypeClosureCandidate { source, library })
        .collect())
}

#[cfg(test)]
pub(crate) fn authorize(
    input: &PreparedRunInput,
    candidate: &LibraryTypeClosureCandidate,
) -> Result<(), LibraryCallError> {
    let result = (|| {
        let entry = matching_entry(input, &candidate.source)?;
        if entry.library.as_ref() != candidate.library.as_ref() {
            return Err("库类型声明与实际冻结目录不一致".into());
        }
        // WASM provenance must still refer to the exact authorized Project
        // resource, even when this graph only constructs a value.
        if let Some(source) = candidate.source.package_source() {
            if source.project != input.frozen.project.into_raw() {
                return Err("库类型来源属于另一项目".into());
            }
            let key = crate::run_input::FrozenAssetKey {
                asset: db::AssetId::from_raw(source.asset),
                pinned: Some(db::AssetRevisionId::from_raw(source.revision)),
            };
            let asset = input
                .frozen
                .assets
                .get(&key)
                .ok_or("库类型函数包不在确切冻结闭包")?;
            if asset.kind != blueprint_editor::function_package_kind()
                || asset.saved_revision != key.pinned
                || asset.dirty
            {
                return Err("库类型函数包的冻结身份不一致".into());
            }
        }
        Ok(())
    })();
    result.map_err(|message: String| {
        LibraryCallError::new(
            LibraryCallErrorKind::Permission,
            "cell.library.type_permission",
            message,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use blueprint_editor::function_library::{
        CallableIdentity, ExactCallableRef, LibrarySpec, LibraryTarget,
    };
    use blueprint_editor::{PinType, TypeDeclaration, TypeDeclarationKind};
    use cell_id::{IdGeneratorExt, SequenceIdGenerator};

    fn fixture() -> PreparedRunInput {
        let mut ids = SequenceIdGenerator::new(940_000);
        let project = ids.generate::<db::ProjectId>();
        let asset = ids.generate::<db::AssetId>();
        let definition = ids.generate::<blueprint_editor::DefinitionId>();
        let mut library: LibrarySpec = serde_json::from_str(include_str!(
            "../../../blueprint_definition/fixtures/function_library/scalar-library.json"
        ))
        .unwrap();
        library.types.push(TypeDeclaration {
            id: blueprint_editor::function_library::derive_type_id(library.namespace, "samples")
                .unwrap(),
            name: "Samples".into(),
            body: TypeDeclarationKind::Array {
                element_numeric: None,
                element: PinType::Number,
                max_items: 4,
            },
        });
        let reference = ExactCallableRef {
            identity: CallableIdentity {
                library: library.identity(),
                function_id: "lerp".into(),
                contract_version: library.functions[0].version.clone(),
                contract_digest: cell_blueprint_function::contract_digest(&library, "lerp")
                    .unwrap(),
            },
            implementation: ImplementationRef::Builtin {
                implementation_release: "type-only-boundary-test-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
        };
        let entry = LibraryCatalogEntry {
            library: Arc::new(library),
            reference,
            package_source: None,
        };
        let source = source_from_entry(&entry).unwrap();
        let mut program = blueprint::CompiledProgram::new(blueprint::SourceOwner {
            project: project.into_raw(),
            resource: asset.into_raw(),
            definition,
        });
        program.types =
            blueprint::compile_library_type_table(&source, &entry.library.types).unwrap();
        let key = crate::run_input::FrozenAssetKey {
            asset,
            pinned: None,
        };
        PreparedRunInput {
            compiled: cell_publish::compile::CompiledRunInput {
                library_catalog: Arc::new(vec![entry]),
                frozen: Arc::new(crate::run_input::FrozenRunInput {
                    project,
                    project_revision: cell_project::ProjectRevision::new(1),
                    root: key,
                    policy: crate::run_input::RunReadPolicy::ConfirmedAuthor,
                    assets: BTreeMap::new(),
                    fingerprint: db::BlobId::for_bytes(b"type-only"),
                    floating: BTreeMap::new(),
                    payload_bytes_limit: 1024 * 1024,
                    author_cursor: None,
                }),
                entry: crate::run_compile::RunEntryKind::Blueprint,
                programs: BTreeMap::from([(key, Arc::new(program))]),
                binding_plans: BTreeMap::new(),
                resources: vec![],
                compiler_fingerprint: db::BlobId::for_bytes(b"type-only"),
            },
            function_libraries: Arc::default(),
            sync_functions: Default::default(),
            scenes: BTreeMap::new(),
            trial_graph: None,
        }
    }

    #[test]
    fn type_only_catalog_authorization_requires_complete_actual_contract_and_publication() {
        let input = fixture();
        assert!(
            input
                .programs
                .values()
                .all(|program| program.required_library_calls.is_empty())
        );
        let candidate = candidates(&input).unwrap().pop().unwrap();
        authorize(&input, &candidate).unwrap();
        let mut changed = candidate.library.as_ref().clone();
        changed.types[0].name = "Untrusted replacement".into();
        assert!(
            authorize(
                &input,
                &LibraryTypeClosureCandidate {
                    source: candidate.source.clone(),
                    library: Arc::new(changed),
                }
            )
            .is_err()
        );
        let wrong_digest = LibraryTypeSource::new(
            candidate.source.identity().clone(),
            "1".into(),
            format!("sha256:{}", "0".repeat(64)),
            candidate.source.publication().clone(),
            None,
        )
        .unwrap();
        assert!(
            authorize(
                &input,
                &LibraryTypeClosureCandidate {
                    source: wrong_digest,
                    library: candidate.library.clone(),
                }
            )
            .is_err()
        );
        let wrong_release = LibraryTypeSource::new(
            candidate.source.identity().clone(),
            "1".into(),
            candidate.source.contract_digest().into(),
            LibraryTypePublication::Builtin {
                release: "another-release-1".into(),
                targets: vec![LibraryTarget::Native, LibraryTarget::Web],
            },
            None,
        )
        .unwrap();
        assert!(
            authorize(
                &input,
                &LibraryTypeClosureCandidate {
                    source: wrong_release,
                    library: candidate.library,
                }
            )
            .is_err()
        );
    }

    #[test]
    fn type_only_catalog_cannot_choose_conflicting_snapshot_by_entry_order() {
        let mut input = fixture();
        let mut other = input.library_catalog[0].clone();
        let mut library = other.library.as_ref().clone();
        library.types[0].name = "Conflicting declaration".into();
        other.library = Arc::new(library);
        Arc::make_mut(&mut input.library_catalog).push(other);
        assert!(candidates(&input).unwrap_err().contains("冲突"));
    }

    #[test]
    fn application_bootstrap_installs_type_only_values_through_the_actual_frozen_host() {
        let mut input = fixture();
        let key = input.frozen.root;
        let source = blueprint::DefinitionSourceKey {
            resource: blueprint::FrozenResourceRef {
                project: input.frozen.project.into_raw(),
                resource: key.asset.into_raw(),
                kind: blueprint::ResourceKind::Blueprint,
                version: blueprint::ResourceVersion::Author {
                    project_revision: 1,
                    document_revision: 1,
                    fingerprint: *db::BlobId::for_bytes(b"type-only").as_bytes(),
                },
            },
            definition: input.programs[&key].owner.definition,
        };
        let mut ids = SequenceIdGenerator::new(950_000);
        let variable = ids.generate();
        let mut program = input.programs[&key].as_ref().clone();
        program.definition_source = Some(source);
        let ty = program.types.keys().next().unwrap().clone();
        program.variables.insert(
            variable,
            (
                blueprint::ValueType::Typed(ty.clone()),
                blueprint::Value::Array(
                    blueprint::TypedArrayValue::new(
                        &program.types,
                        ty,
                        vec![blueprint::Value::Float(2.5)],
                    )
                    .unwrap(),
                ),
            ),
        );
        input.programs.insert(key, Arc::new(program));
        let binding_owner = blueprint::BindingOwner {
            project: source.resource.project,
            asset: source.resource.resource,
            slot: ids.generate(),
        };
        input.binding_plans.insert(
            key,
            blueprint::InstanceBindingPlan {
                binding_owner,
                endpoint_source: source.resource,
                definition_source: source,
                bindings: BTreeMap::new(),
                initial_values: BTreeMap::new(),
                variable_bindings: BTreeMap::new(),
                imports: BTreeMap::new(),
            },
        );
        input.resources.push(source.resource);
        let frozen = Arc::make_mut(&mut input.frozen);
        frozen.assets.insert(
            key,
            crate::run_input::FrozenRunAsset {
                key,
                path: db::AssetPath::new("Blueprints/TypeOnly.bp").unwrap(),
                kind: db::AssetKind::Blueprint,
                domain: "cell.blueprint".into(),
                saved_revision: None,
                author_revision: Some(1),
                dirty: true,
                bytes: Arc::new(vec![]),
                fingerprint: db::BlobId::for_bytes(b"type-only"),
                references: vec![],
                blobs: BTreeMap::new(),
            },
        );
        let input = Arc::new(input);
        let ui = crate::runtime_ui_host::RuntimeUiHost::new(
            input.clone(),
            eui::WidgetFactoryRegistry::default(),
            eui::FontAtlas::default_shared(),
            eui::UiTextureAtlas::default_shared(),
            eui::Theme::default(),
        );
        let mut host =
            crate::application_runtime_host::ApplicationRuntimeHost::new(input.clone(), ui)
                .unwrap();
        let mut run =
            crate::application_run::ApplicationRun::start(input.clone(), &mut host).unwrap();
        let value = run
            .session()
            .variable(run.root_instance().unwrap(), variable)
            .unwrap();
        let blueprint::Value::Array(values) = value else {
            panic!("nominal array")
        };
        assert_eq!(values.items(), &[blueprint::Value::Float(2.5)]);
        let canonical = input.programs[&key]
            .types
            .keys()
            .next()
            .unwrap()
            .source
            .library()
            .unwrap();
        assert!(Arc::ptr_eq(
            values.ty().source.library().unwrap(),
            canonical
        ));
        assert!(input.programs[&key].required_library_calls.is_empty());
        run.stop(&mut host);
    }
}
