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
    host_signatures, normalize_compiled_signature, trial_definition,
};

#[cfg(test)]
mod tests;
