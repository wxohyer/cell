//! A deliberately small XML/CSS UI description layer.
//!
//! The MVP keeps behavior in Rust: XML owns the widget tree and layout, CSS
//! owns reusable visuals, while bindings and command names are emitted as
//! metadata for the application runtime.

mod builder;
mod document;
mod style_sheet;

pub use builder::{
    BindingProperty, BuildOutput, CommandMap, UiBinding, UiValue, WidgetFactoryRegistry,
};
pub use document::{DeclarativeError, UiDocument, UiElement};
pub use style_sheet::{ResolvedStyle, StyleSheet};
