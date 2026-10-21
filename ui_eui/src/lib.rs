//! One EUI semantic adapter shared by authoring, publication and Player.
pub mod lowering;
pub mod plot;
pub mod slot;
pub use slot::{EuiLayoutConvert, EuiSlot, EuiSlotExt, IntoStoredSlot};

/// Code-owned product registry shared by authoring, publication and execution.
/// Components remain custom descriptors; only widgets with a pure author contract
/// can enter an authored UI document.
pub fn widget_registry() -> Result<eui::WidgetFactoryRegistry, eui::DeclarativeError> {
    let mut registry = eui::WidgetFactoryRegistry::new();
    eui_components::register_declarative_factories(&mut registry)?;
    Ok(registry)
}

/// Static registrations are maintained together in this crate. This convenience
/// entry is for adapters whose existing construction API cannot return a Result.
pub fn author_registry() -> eui::WidgetFactoryRegistry {
    widget_registry().expect("valid code-owned widget registrations")
}
