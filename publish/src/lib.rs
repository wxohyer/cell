//! Authoring-side immutable compilation and runtime publication services.
//! This crate never executes Player code or manufactures execution authorization.
pub mod build;
pub mod catalog;
pub mod compile;
pub mod dynamic;
pub mod input;
pub mod lint;

pub mod legacy_release;

/// A read-only view of the actual registered builtin implementations.
/// The publisher never depends on Player in order to discover capabilities.
#[derive(Clone, Copy)]
pub struct PublishContracts<'a> {
    pub builtin_catalog: &'a [cell_blueprint_function::LibraryCatalogEntry],
    pub supports_function_profile: fn(cell_blueprint_function::LibraryTarget, &str) -> bool,
    pub authorize_builtin: fn(
        &[cell_blueprint_function::LibraryCatalogEntry],
        &blueprint::CompiledLibraryCall,
    ) -> Result<(), String>,
}
