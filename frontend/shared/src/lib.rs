//! Presentation contracts shared by editor frontends and the Cell shell.
//!
//! This crate does not own author state, ProjectSession, rendering devices, or
//! a universal domain controller. Domain frontends contribute their own views.

pub mod input_intent;

use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, StyleSheet, UiDocument, UiFrame, UiScene, UiValue,
    WidgetFactoryRegistry, WidgetId, WidgetRef,
};

/// Keeps command and binding metadata with a dynamically mounted editor view.
/// The shell installs the root into its one UiScene; this value never owns a
/// second runtime or ProjectSession.
pub struct TemplateInstance {
    output: BuildOutput,
    values: BTreeMap<String, UiValue>,
}

impl TemplateInstance {
    pub fn build(
        document: &UiDocument,
        styles: &StyleSheet,
        factories: &WidgetFactoryRegistry,
    ) -> Result<Self, DeclarativeError> {
        Ok(Self {
            output: document.build(styles, factories)?,
            values: BTreeMap::new(),
        })
    }

    pub fn take_root(&mut self) -> WidgetRef {
        self.output.take_root()
    }

    pub fn id(&self, name: &str) -> Option<WidgetId> {
        self.output.id(name)
    }

    pub fn command_for(&self, widget: WidgetId) -> Option<&str> {
        self.output.commands().command_for(widget)
    }

    pub fn values_mut(&mut self) -> &mut BTreeMap<String, UiValue> {
        &mut self.values
    }

    pub fn apply_bindings(&self, scene: &mut UiScene) -> bool {
        self.output.apply_bindings(scene, &self.values)
    }

    pub fn capture_bindings(&mut self, scene: &UiScene, frame: &UiFrame) -> bool {
        self.output.capture_bindings(scene, frame, &mut self.values)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EditorKind {
    Blueprint,
    Ui,
    Scene,
    Prefab,
    Material,
    Model,
    Effect,
    Asset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EditorDescriptor {
    pub kind: EditorKind,
    pub title: &'static str,
    pub summary: &'static str,
}

/// A compile-time frontend contribution. Matching reads Catalog metadata only;
/// opening an asset still requires the Shell's authorized ProjectSession.
#[derive(Clone, Copy)]
pub struct EditorModuleRegistration {
    pub descriptor: EditorDescriptor,
    pub accepts: fn(&db::AssetKind, &str) -> bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dynamic_template_keeps_command_after_root_is_mounted() {
        let document =
            UiDocument::parse(r#"<Button id="save" text="Save" on-click="save-document"/>"#)
                .unwrap();
        let mut template = TemplateInstance::build(
            &document,
            &StyleSheet::default(),
            &WidgetFactoryRegistry::new(),
        )
        .unwrap();
        let id = template.id("save").unwrap();
        let root = template.take_root();
        assert_eq!(root.id(), id);
        assert_eq!(template.command_for(id), Some("save-document"));
    }
}
