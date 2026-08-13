//! Visual authoring application for EUI documents.

mod bridge;
mod model;
mod runtime;
mod ui;

pub use bridge::{BlueprintUiBridge, UiBridgeEvent};
pub use model::{ComponentTemplate, EditorDocument, EditorModel, NodeId, WidgetKind};

pub fn run() -> anyhow::Result<()> {
    runtime::run()
}
