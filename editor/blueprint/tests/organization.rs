//! Independent reducer gate against the production API, without unrelated lib-test modules.
use blueprint_editor::organization::*;
pub use blueprint_editor::{
    BlueprintEditor, CollapsedGroup, CommentBox, GraphData, NodeData, NodeId, NodePresentation,
    NodeTemplate, PresentationId, WireRoute,
};

#[path = "../src/organization_tests.rs"]
mod tests;
