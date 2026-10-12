//! Presentation contracts shared by editor frontends and the Cell shell.
//!
//! This crate does not own author state, ProjectSession, rendering devices, or
//! a universal domain controller. Domain frontends contribute their own views.

pub mod color_editor;
pub mod field_rows;
pub mod hierarchy_intent;
pub mod hierarchy_tree;
pub mod input_intent;
pub mod scene_create_kind;

use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, StyleSheet, UiDocument, UiFrame, UiScene, UiValue,
    WidgetFactoryRegistry, WidgetId, WidgetRef,
};

/// Parsed XML/CSS shared by instances of one frontend template. Its version is
/// a template/schema version, independent of project and author revisions.
pub struct ParsedTemplate {
    module: &'static str,
    name: &'static str,
    version: u32,
    document: UiDocument,
    styles: StyleSheet,
}

impl ParsedTemplate {
    pub fn parse(
        module: &'static str,
        name: &'static str,
        version: u32,
        xml: &str,
        css: &str,
    ) -> Result<Self, DeclarativeError> {
        Ok(Self {
            module,
            name,
            version,
            document: UiDocument::parse(xml)?,
            styles: StyleSheet::parse(css)?,
        })
    }

    pub fn identity(&self) -> (&'static str, &'static str, u32) {
        (self.module, self.name, self.version)
    }

    pub fn instantiate(
        &self,
        factories: &WidgetFactoryRegistry,
        theme: &eui::Theme,
    ) -> Result<TemplateInstance, DeclarativeError> {
        TemplateInstance::build(&self.document, &self.styles, factories, theme)
    }
}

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
        theme: &eui::Theme,
    ) -> Result<Self, DeclarativeError> {
        Ok(Self {
            output: document.build_with_theme(styles, factories, theme)?,
            values: BTreeMap::new(),
        })
    }

    /// The shell includes this output in a single theme transaction together
    /// with the root document and all other mounted frontend templates.
    pub fn output_mut(&mut self) -> &mut BuildOutput {
        &mut self.output
    }

    pub fn output(&self) -> &BuildOutput {
        &self.output
    }

    pub fn take_root(&mut self) -> WidgetRef {
        self.output.take_root()
    }

    pub fn with_unmounted_root_mut<T>(
        &mut self,
        update: impl FnOnce(&mut dyn eui::Widget) -> T,
    ) -> Option<T> {
        self.output.with_unmounted_root_mut(update)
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
    RenderRecipe,
    Asset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EditorDescriptor {
    pub kind: EditorKind,
    pub title: &'static str,
    pub summary: &'static str,
}

#[derive(Clone, Copy)]
pub struct EditorInspectorContribution {
    pub xml: &'static str,
    pub css: &'static str,
}

/// Domain-owned content inside the Workbench's shared sidebar pages. The
/// Workbench owns docking; each frontend owns the hierarchy/library structure.
#[derive(Clone, Copy)]
pub struct EditorSidebarContribution {
    pub hierarchy: &'static str,
    pub library: Option<&'static str>,
}

/// A compile-time frontend contribution. Matching reads Catalog metadata only;
/// opening an asset still requires the Shell's authorized ProjectSession.
#[derive(Clone, Copy)]
pub struct EditorModuleRegistration {
    pub descriptor: EditorDescriptor,
    pub accepts: fn(&db::AssetKind, &str) -> bool,
    pub inspector: Option<EditorInspectorContribution>,
    pub sidebar: Option<EditorSidebarContribution>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{DeclarativeUi, FontAtlas, Label, TextInput, Theme, VBox};

    #[test]
    fn dynamic_template_keeps_command_after_root_is_mounted() {
        let document =
            UiDocument::parse(r#"<Button id="save" text="Save" on-click="save-document"/>"#)
                .unwrap();
        let mut template = TemplateInstance::build(
            &document,
            &StyleSheet::default(),
            &WidgetFactoryRegistry::new(),
            &eui::Theme::default(),
        )
        .unwrap();
        let id = template.id("save").unwrap();
        let root = template.take_root();
        assert_eq!(root.id(), id);
        assert_eq!(template.command_for(id), Some("save-document"));
    }

    #[test]
    fn two_mounted_instances_keep_local_ids_commands_and_theme() {
        let template = ParsedTemplate::parse(
            "scene",
            "toolbar",
            1,
            r#"<VBox><Label id="title" text="Scene"/><Button id="save" text="保存" on-click="scene-save"/></VBox>"#,
            "Label { color: token(color.text); }",
        )
        .unwrap();
        assert_eq!(template.identity(), ("scene", "toolbar", 1));
        let factories = WidgetFactoryRegistry::new();
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<VBox id="host"/>"#,
            "",
            &factories,
            BTreeMap::new(),
            Theme::dark(),
            FontAtlas::default(),
        )
        .unwrap();
        let mut first = template.instantiate(&factories, &ui.theme()).unwrap();
        let mut second = template.instantiate(&factories, &ui.theme()).unwrap();
        let title = first.id("title").unwrap();
        let first_save = first.id("save").unwrap();
        let second_save = second.id("save").unwrap();
        assert_ne!(first_save, second_save);
        assert_eq!(first.command_for(first_save), Some("scene-save"));
        assert_eq!(first.command_for(second_save), None);
        let host = ui.output().id("host").unwrap();
        ui.runtime_mut()
            .scene_mut()
            .with_widget_mut(host, |widget| {
                let host = widget.as_any_mut().downcast_mut::<VBox>().unwrap();
                host.add_child(first.take_root());
                host.add_child(second.take_root());
            })
            .unwrap();
        let label_color = |ui: &DeclarativeUi| {
            ui.runtime()
                .scene()
                .with_widget(title, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Label>()
                        .unwrap()
                        .style()
                        .text_color
                })
                .unwrap()
        };
        assert_eq!(label_color(&ui), Theme::dark().palette.text);
        ui.set_theme_with_mounted_outputs(
            Theme::light(),
            &mut [first.output_mut(), second.output_mut()],
        )
        .unwrap();
        assert_eq!(label_color(&ui), Theme::light().palette.text);
        assert_eq!(first.command_for(first_save), Some("scene-save"));
    }

    #[test]
    fn same_value_binding_keeps_text_cursor_in_mounted_template() {
        let template = ParsedTemplate::parse(
            "blueprint",
            "property",
            1,
            r#"<TextInput id="field" text="hello" bind="node.title"/>"#,
            "",
        )
        .unwrap();
        let factories = WidgetFactoryRegistry::new();
        let mut instance = template.instantiate(&factories, &Theme::dark()).unwrap();
        let id = instance.id("field").unwrap();
        let mut scene = UiScene::from_boxed(instance.take_root());
        scene.with_widget_mut(id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<TextInput>()
                .unwrap()
                .set_cursor(2);
        });
        instance
            .values_mut()
            .insert("node.title".into(), UiValue::Text("hello".into()));
        assert!(!instance.apply_bindings(&mut scene));
        assert_eq!(
            scene.with_widget(id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<TextInput>()
                    .unwrap()
                    .cursor()
            }),
            Some(2)
        );
    }
}
