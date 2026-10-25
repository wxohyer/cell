//! Isolated pure-codec suite. In wasm this avoids compiling unrelated native-only
//! lib unit tests; it exercises the same nine cases through the PUBLIC API.
use cell_project::ProjectEditSessionId;
use cell_project::history_objects::*;
use db::{BlobId, ProjectId};

#[path = "../src/history_objects_tests.rs"]
mod tests;
