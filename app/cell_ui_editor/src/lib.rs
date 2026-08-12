//! Visual authoring application for EUI documents.

mod layout;
mod model;
mod runtime;
mod ui;

pub use model::{ComponentTemplate, EditorDocument, EditorModel, NodeId, WidgetKind};

pub fn run() -> anyhow::Result<()> {
    runtime::run()
}
