//! Metadata is not approval. Only the existing trusted Host can approve a full
//! frozen closure. Runtime retains weak proof/canonical references, not another
//! author or executable TypeTable.
use crate::*;
use blueprint::*;
use blueprint_definition::{PinType, TypeDeclarationKind, TypeId, function_library::LibrarySpec};
use std::{
    collections::BTreeSet,
    sync::{Arc, Weak},
};
#[derive(Clone, Debug)]
pub struct LibraryTypeClosureCandidate {
    pub source: Arc<LibraryTypeSource>,
    pub library: Arc<LibrarySpec>,
}
struct ApprovedClosure {
    source: Weak<LibraryTypeSource>,
    library: Weak<LibrarySpec>,
    types: BTreeSet<TypeId>,
}
#[derive(Default)]
pub(crate) struct LibraryTypeManifest {
    entries: Vec<ApprovedClosure>,
    pub bytes: usize,
    pub frozen: bool,
}
const MAX_SOURCES: usize = 64;
fn invalid(message: &str) -> RuntimeError {
    RuntimeError::new(RuntimeErrorKind::InvalidHandle, message)
}
impl LibraryTypeManifest {
    fn lookup(
        &self,
        source: &Arc<LibraryTypeSource>,
    ) -> RuntimeResult<(Arc<LibraryTypeSource>, Arc<LibrarySpec>, &BTreeSet<TypeId>)> {
        if !self.frozen {
            return Err(invalid(
                "library type source has no trusted Runtime manifest",
            ));
        }
        for entry in &self.entries {
            let (Some(canonical), Some(library)) =
                (entry.source.upgrade(), entry.library.upgrade())
            else {
                continue;
            };
            if &canonical == source {
                return Ok((canonical, library, &entry.types));
            }
        }
        Err(invalid(
            "library type source is absent or its frozen proof expired",
        ))
    }
    pub(crate) fn validate_source(&self, source: &Arc<LibraryTypeSource>) -> RuntimeResult<()> {
        self.lookup(source).map(|_| ())
    }
    pub(crate) fn validate_key(&self, key: &TypeKey) -> RuntimeResult<()> {
        let TypeSource::Library(source) = &key.source else {
            return Ok(());
        };
        let (_, _, types) = self.lookup(source)?;
        if !types.contains(&key.id) {
            return Err(invalid(
                "library TypeId is not in its approved frozen closure",
            ));
        }
        Ok(())
    }
    pub(crate) fn validate_layout(
        &self,
        key: &TypeKey,
        declaration: &CompiledTypeDeclaration,
    ) -> RuntimeResult<()> {
        let TypeSource::Library(source) = &key.source else {
            return Ok(());
        };
        let (canonical, library, types) = self.lookup(source)?;
        if !types.contains(&key.id) {
            return Err(invalid(
                "library TypeId is not in its approved frozen closure",
            ));
        }
        let raw = library
            .types
            .iter()
            .find(|d| d.id == key.id)
            .ok_or_else(|| invalid("approved library declaration missing"))?;
        let same = match (&raw.body, declaration) {
            (
                TypeDeclarationKind::Array {
                    element,
                    max_items,
                    element_numeric,
                },
                CompiledTypeDeclaration::Array {
                    element_numeric: actual_numeric,
                    element: actual,
                    max_items: bound,
                },
            ) => {
                bound == max_items
                    && element_numeric == actual_numeric
                    && matches_leaf(*element, actual, &canonical)
            }
            (
                TypeDeclarationKind::Struct { fields },
                CompiledTypeDeclaration::Struct { fields: actual },
            ) => {
                fields.len() == actual.len()
                    && fields.iter().all(|field| {
                        actual.get(&field.id).is_some_and(|a| {
                            a.name == field.name
                                && a.numeric == field.numeric
                                && matches_leaf(field.data_type, &a.data_type, &canonical)
                        })
                    })
            }
            (
                TypeDeclarationKind::Enum { variants },
                CompiledTypeDeclaration::Enum { variants: actual },
            ) => {
                variants.len() == actual.len()
                    && variants
                        .iter()
                        .all(|variant| actual.get(&variant.id) == Some(&variant.name))
            }
            _ => false,
        };
        if !same {
            return Err(invalid(
                "library compiled layout differs from approved declaration",
            ));
        }
        Ok(())
    }
    pub(crate) fn validate_value_source(&self, key: &TypeKey) -> RuntimeResult<()> {
        self.validate_key(key)
    }
    pub(crate) fn validate_receiver_source(
        &self,
        key: &TypeKey,
        table: &TypeTable,
    ) -> RuntimeResult<()> {
        self.validate_key(key)?;
        if let TypeSource::Library(source) = &key.source {
            let (canonical, declaration) = table
                .get_key_value(key)
                .ok_or_else(|| invalid("library type is absent from receiving Program table"))?;
            self.validate_layout(canonical, declaration)?;
            let TypeSource::Library(expected) = &canonical.source else {
                return Err(invalid("receiving type source kind differs"));
            };
            if !Arc::ptr_eq(source, expected) {
                return Err(invalid(
                    "library value source is not canonical to receiving Program table",
                ));
            }
        }
        Ok(())
    }
    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.bytes = 0;
        self.frozen = false;
    }
}
fn matches_leaf(expected: PinType, actual: &ValueType, source: &Arc<LibraryTypeSource>) -> bool {
    match (expected, actual) {
        (PinType::Integer, ValueType::Int)
        | (PinType::Number, ValueType::Float)
        | (PinType::Boolean, ValueType::Bool)
        | (PinType::String, ValueType::Str)
        | (PinType::Text, ValueType::Text)
        | (PinType::Name, ValueType::Name)
        | (PinType::Color, ValueType::Color)
        | (PinType::Vector, ValueType::Vector) => true,
        (PinType::NamedType(id), ValueType::Typed(key)) => {
            key.id == id && key.source == TypeSource::Library(source.clone())
        }
        _ => false,
    }
}
impl RunSession {
    /// Freeze once before owners/instances. A metadata candidate does not carry
    /// trust: the formal Host must match its complete verified catalog record.
    pub fn freeze_library_types(
        &mut self,
        candidates: Vec<LibraryTypeClosureCandidate>,
        host: &dyn HostDispatcher,
    ) -> RuntimeResult<()> {
        if self.state != RunState::Preparing
            || !self.owners.records.is_empty()
            || self.library_types.frozen
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Protocol,
                "library types must freeze once before owner preparation",
            ));
        }
        if candidates.len() > MAX_SOURCES {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "library type source count exceeded",
            ));
        }
        // The finite dry pass borrows candidates. No proof tree or manifest
        // vector is allocated until its complete persistent control fee fits.
        let mut bytes = std::mem::size_of::<LibraryTypeManifest>()
            + candidates.len() * std::mem::size_of::<ApprovedClosure>();
        for (index, candidate) in candidates.iter().enumerate() {
            candidate
                .library
                .validate(Default::default())
                .map_err(|e| RuntimeError::new(RuntimeErrorKind::Protocol, e.to_string()))?;
            if candidate.library.identity() != *candidate.source.identity() {
                return Err(invalid(
                    "library source identity differs from full frozen spec",
                ));
            }
            host.authorize_library_type_closure(self.run, candidate)
                .map_err(|e| {
                    let mut error = RuntimeError::new(RuntimeErrorKind::Host, e.to_string());
                    error.library_error = Some(Box::new(e));
                    error
                })?;
            if let Some(previous) = candidates[..index]
                .iter()
                .find(|previous| previous.source == candidate.source)
            {
                if previous.library != candidate.library {
                    return Err(invalid("duplicate source carries conflicting frozen spec"));
                }
                continue;
            }
            let fee = std::mem::size_of::<ApprovedClosure>()
                + std::mem::size_of::<LibraryTypeSource>()
                + std::mem::size_of::<LibrarySpec>()
                + 128
                + candidate.library.types.len() * (std::mem::size_of::<TypeId>() + 64);
            bytes = bytes
                .checked_add(fee)
                .filter(|b| *b <= 1024 * 1024)
                .ok_or_else(|| {
                    RuntimeError::new(
                        RuntimeErrorKind::Budget,
                        "library type manifest control budget exceeded",
                    )
                })?;
        }
        if self
            .bytes_budget_live()
            .checked_add(bytes)
            .is_none_or(|b| b > self.limits.live_bytes)
        {
            return Err(RuntimeError::new(
                RuntimeErrorKind::Budget,
                "library type manifest exceeds session storage",
            ));
        }
        // &mut RunSession serializes this reservation with every other Run
        // allocation. No fallible admission remains after building the proof.
        let mut entries: Vec<ApprovedClosure> = Vec::with_capacity(candidates.len());
        for (index, candidate) in candidates.iter().enumerate() {
            if candidates[..index]
                .iter()
                .any(|previous| previous.source == candidate.source)
            {
                continue;
            }
            entries.push(ApprovedClosure {
                source: Arc::downgrade(&candidate.source),
                library: Arc::downgrade(&candidate.library),
                types: candidate.library.types.iter().map(|d| d.id).collect(),
            });
        }
        self.library_types = LibraryTypeManifest {
            entries,
            bytes,
            frozen: true,
        };
        Ok(())
    }
    pub(crate) fn validate_type_key(&self, key: &TypeKey) -> RuntimeResult<()> {
        match &key.source {
            TypeSource::Definition(source) => self.validate_resource(source.resource),
            TypeSource::Library(_) => self.library_types.validate_value_source(key),
        }
    }
}
