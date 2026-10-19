//! Type-only imports use the same verified frozen catalog as executable calls.
//! Candidate construction does not grant execution or write author documents.
use crate::prepared::PreparedPlayerInput as PreparedRunInput;
use blueprint::{
    LibraryCallError, LibraryCallErrorKind, LibraryTypePublication, LibraryTypeSource, TypeSource,
};
use cell_blueprint_function::{ImplementationRef, LibraryCatalogEntry};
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

pub fn candidates(input: &PreparedRunInput) -> Result<Vec<LibraryTypeClosureCandidate>, String> {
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

pub fn authorize(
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
            let key = crate::prepared::FrozenAssetKey {
                asset: db::AssetId::from_raw(source.asset),
                pinned: Some(db::AssetRevisionId::from_raw(source.revision)),
            };
            let asset = input
                .frozen
                .assets
                .get(&key)
                .ok_or("库类型函数包不在确切冻结闭包")?;
            if asset.kind != db::AssetKind::Custom("blueprint_function_package".into())
                || asset.key.asset.into_raw() != source.asset
                || asset.key.pinned.map(db::AssetRevisionId::into_raw) != Some(source.revision)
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
