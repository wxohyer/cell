//! Read-only implementation metadata shared by compilation, publishing and execution.
use crate::*;
use blueprint_definition::LibraryPackageSource;
use std::sync::Arc;

/// The composition root supplies this catalog from verified implementations.
/// An author snapshot alone cannot populate the executable catalog.
#[derive(Clone, Debug, PartialEq)]
pub struct LibraryCatalogEntry {
    pub library: Arc<LibrarySpec>,
    pub reference: ExactCallableRef,
    pub package_source: Option<LibraryPackageSource>,
}

impl LibraryCatalogEntry {
    /// Structural consistency only. The composition root verifies the actual
    /// implementation and digest before publishing an executable catalog.
    pub fn validate(&self) -> Result<(), String> {
        if self.package_source.is_some()
            && matches!(
                self.reference.implementation,
                ImplementationRef::Builtin { .. }
            )
        {
            return Err("Builtin callable cannot have a package source".into());
        }
        self.reference
            .validate_against_library(
                &self.library,
                &self.reference.identity.contract_digest,
                Default::default(),
            )
            .map_err(|error| error.to_string())
    }
}
