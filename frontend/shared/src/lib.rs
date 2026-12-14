//! 各编辑器前端与 Cell 外壳共用的展示合同。
//!
//! 本包不拥有作者状态、ProjectSession 或渲染设备，也不提供万能领域控制器。
//! 各领域前端贡献自己的视图，外壳通过本包的注册与模板合同装配。

pub mod canvas_overscroll;
pub mod color_editor;
pub mod field_rows;
pub mod hierarchy_intent;
pub mod hierarchy_tree;
pub mod input_intent;
pub mod inspector;
pub mod scene_create_kind;

use std::collections::BTreeMap;

use eui::{
    BuildOutput, DeclarativeError, StyleSheet, UiDocument, UiFrame, UiScene, UiValue,
    WidgetFactoryRegistry, WidgetId, WidgetRef,
};

/// 设计器和蓝图共用的次线、主线墨色。浅色主题的边框与底色更接近，
/// 在线性空间合成时需要更高的不透明度；轴线和画板底色由各自的画布决定。
pub fn canvas_grid_inks(
    mode: eui::ThemeMode,
    palette: eui::ThemePalette,
) -> (math::Color32, math::Color32) {
    let (minor, major) = match mode {
        eui::ThemeMode::Dark => (64, 132),
        eui::ThemeMode::Light => (104, 168),
    };
    (
        palette.border.with_alpha(minor),
        palette.border.with_alpha(major),
    )
}

/// 同一前端模板各实例共用的已解析 XML/CSS。
/// 此处版本仅表示模板结构版本，独立于项目和作者修订，不持有运行状态。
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

/// 保存动态挂载视图的命令、绑定元数据及展示值。
/// 根控件由外壳安装到共用 UiScene；本类型不另建运行器或 ProjectSession。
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

    /// 外壳将此构建结果与根文档及其他已挂载模板纳入同一次主题事务。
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

/// 编辑器的静态标识和展示文案，不承载文档实例或作者状态。
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EditorDescriptor {
    pub kind: EditorKind,
    pub title: &'static str,
    pub summary: &'static str,
}

/// 前端贡献的属性面板模板与样式，由 Workbench 负责装配和挂载。
#[derive(Clone, Copy)]
pub struct EditorInspectorContribution {
    pub xml: &'static str,
    pub css: &'static str,
}

/// 前端贡献到 Workbench 共用侧栏页的领域内容。
/// 停靠布局归 Workbench；层级与组件库的界面结构归各前端。
#[derive(Clone, Copy)]
pub struct EditorSidebarContribution {
    pub hierarchy: &'static str,
    pub library: Option<&'static str>,
}

/// 编译期注册的前端贡献；资源匹配只读取 Catalog 元数据。
/// 打开资产仍须经外壳已授权的 ProjectSession，注册本身不授予作品访问权限。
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
