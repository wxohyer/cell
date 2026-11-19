//! Pure Blueprint author-definition to executable-program compilation.
//!
//! Inputs are frozen definitions, exact source contracts and immutable host/library
//! catalogs. Compilation never reads Project, storage, Widgets or editor state.
pub use blueprint_definition::*;
pub mod function_library;
pub mod node_lowering;
pub mod program_compiler;
pub mod typed_compiler;
pub use function_library::LibraryCatalogEntry;
pub use program_compiler::{
    CompileDefinitionInput, CompileModuleKind, ProgramCompileError, compile_definition,
    compile_definition_with_types, compiled_import_sources, compiled_library_sources,
    host_signatures, host_signatures_for_definition, host_signatures_with_context,
    normalize_compiled_signature, trial_definition,
};

#[cfg(test)]
mod tests;

/// Qualify a compiled numerical Function over the caller's exact shared execution index.
/// Author UI, publication and runtime all delegate eligibility to the same Core validator.
pub fn compile_numeric_function_plan(
    prepared: std::sync::Arc<blueprint::PreparedProgram>,
    selector: blueprint::NumericFunctionSelector,
) -> Result<blueprint::CheckedNumericFunction, ProgramCompileError> {
    blueprint::checked_numeric_function(prepared, selector).map_err(|error| ProgramCompileError {
        graph: error.source.as_ref().map(|source| source.graph),
        node: error.source.as_ref().and_then(|source| source.node),
        message: error.message,
    })
}

#[cfg(test)]
mod host_operation_selection_tests;
