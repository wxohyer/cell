use std::collections::BTreeMap;

use math::Color32;
use web_time::{Duration, Instant};

use crate::{
    FontAtlas, Frame, FrameContainer, SharedFontAtlas, SharedImageAtlas, UiFrame, UiRuntime,
    UiScene, WidgetId, style::Theme,
};

use super::{
    BuildOutput, DeclarativeError, StyleSheet, UiDocument, UiValue, WidgetFactoryRegistry,
};

/// XML/CSS 文档的运行组合入口，持有 Widget 运行时、声明式索引与 ViewModel。
/// 视口布局和绑定同步沿同一 Scene 执行，不保存作品正文或项目历史。
pub struct DeclarativeUi {
    runtime: UiRuntime,
    output: BuildOutput,
    view_model: BTreeMap<String, UiValue>,
}

/// 声明式场景复用的字体、图片与图标资源，避免构建时重复创建图集。
#[derive(Clone)]
pub struct DeclarativeUiResources {
    pub font: SharedFontAtlas,
    pub images: SharedImageAtlas,
    pub icons: Option<crate::SharedIconResources>,
}

impl DeclarativeUiResources {
    /// 组合共享字体与图片图集句柄；图标上下文可另行附加，不在此分配资源。
    pub fn new(font: SharedFontAtlas, images: SharedImageAtlas) -> Self {
        Self {
            font,
            images,
            icons: None,
        }
    }
    /// 附加共享图标资源上下文；调用方负责先注册所需图标包。
    pub fn with_icons(mut self, icons: crate::SharedIconResources) -> Self {
        self.icons = Some(icons);
        self
    }
}

/// 声明式构建的分段计时标签，不改变构建执行顺序。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeclarativeBuildStage {
    XmlParse,
    CssParse,
    WidgetBuild,
    RootSetup,
    ResourceSetup,
    SceneBindings,
}

impl DeclarativeBuildStage {
    /// 返回稳定构建阶段名称，供诊断和计时输出使用。
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::XmlParse => "xml_parse",
            Self::CssParse => "css_parse",
            Self::WidgetBuild => "widget_build",
            Self::RootSetup => "root_setup",
            Self::ResourceSetup => "resource_setup",
            Self::SceneBindings => "scene_bindings",
        }
    }
}

impl DeclarativeUi {
    /// 读取当前运行场景的主题副本。
    pub fn theme(&self) -> Theme {
        self.runtime.theme()
    }

    /// 为自身构建结果准备主题补丁，全部成功后切换 Scene 主题并应用；准备失败保留旧界面。
    pub fn set_theme(&mut self, theme: Theme) -> Result<(), DeclarativeError> {
        self.set_theme_with_mounted_outputs(theme, &mut [])
    }

    /// 先为同一 UiScene 中的工作台与所有已挂载文档准备主题补丁，全部成功后再切换场景。
    pub fn set_theme_with_mounted_outputs(
        &mut self,
        theme: Theme,
        mounted: &mut [&mut BuildOutput],
    ) -> Result<(), DeclarativeError> {
        theme.validate().map_err(theme_error)?;
        let prepared = self
            .output
            .prepare_theme_update(self.runtime.scene(), &theme)?;
        let children = mounted
            .iter()
            .map(|output| output.prepare_theme_update(self.runtime.scene(), &theme))
            .collect::<Result<Vec<_>, _>>()?;
        self.runtime.set_theme(theme).map_err(theme_error)?;
        self.output
            .apply_theme_update(self.runtime.scene_mut(), prepared);
        for (output, prepared) in mounted.iter_mut().zip(children) {
            output.apply_theme_update(self.runtime.scene_mut(), prepared);
        }
        Ok(())
    }

    /// 使用独占字体图集和指定背景构建运行界面，并在首帧前投影初始 ViewModel。
    /// XML、CSS 或构建错误直接返回，不向调用方发布部分运行时。
    pub fn new(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        background: Color32,
        font: FontAtlas,
    ) -> Result<Self, DeclarativeError> {
        Self::new_profiled(xml, css, factories, view_model, background, font, |_, _| {})
    }

    /// 首帧前按指定主题构建控件树；根画布与 CSS `token(...)` 读取同一主题。
    pub fn new_with_theme(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        theme: Theme,
        font: FontAtlas,
    ) -> Result<Self, DeclarativeError> {
        let (root, mut output) = build_root_with_theme(xml, css, factories, theme)?;
        let mut scene = UiScene::with_font(root, font);
        let prepared = output.prepare_theme_update(&scene, &theme)?;
        scene.set_theme(theme).map_err(theme_error)?;
        output.apply_theme_update(&mut scene, prepared);
        Ok(Self::finish_build(
            scene,
            output,
            view_model,
            &mut |_, _| {},
        ))
    }

    /// 沿普通构建路径逐阶段回报耗时；观察回调不代替校验，失败阶段不发布部分运行时。
    pub fn new_profiled(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        background: Color32,
        font: FontAtlas,
        observe: impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Result<Self, DeclarativeError> {
        Self::build_profiled(
            xml,
            css,
            factories,
            view_model,
            background,
            move |root| UiScene::with_font(root, font),
            observe,
        )
    }

    /// 复用已有字体、图片和可选图标资源构建界面；初始模型在 Scene 创建后同步。
    pub fn with_shared_resources(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        background: Color32,
        resources: DeclarativeUiResources,
    ) -> Result<Self, DeclarativeError> {
        Self::with_shared_resources_profiled(
            xml,
            css,
            factories,
            view_model,
            background,
            resources,
            |_, _| {},
        )
    }

    /// 以指定主题和共享资源构建界面，使令牌、默认外观与根画布从首帧一致。
    /// 构建或主题校验失败不返回部分 DeclarativeUi。
    pub fn with_shared_resources_and_theme(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        theme: Theme,
        resources: DeclarativeUiResources,
    ) -> Result<Self, DeclarativeError> {
        let document = UiDocument::parse(xml)?;
        Self::with_document_and_resources_and_theme(
            document, css, factories, view_model, theme, resources,
        )
    }

    /// 从已解析（含 `<Include>` 展开）的 `UiDocument`、主题与共享资源构建界面。
    pub fn with_document_and_resources_and_theme(
        document: UiDocument,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        theme: Theme,
        resources: DeclarativeUiResources,
    ) -> Result<Self, DeclarativeError> {
        theme.validate().map_err(theme_error)?;
        let styles = StyleSheet::parse(css)?;
        let mut output = document.build_with_theme(&styles, factories, &theme)?;
        let root = FrameContainer::themed(crate::FrameRole::Canvas, output.take_root());
        let mut scene = UiScene::with_shared_resources(root, resources.font, resources.images);
        if let Some(icons) = resources.icons {
            scene.set_icon_resources(icons);
        }
        let prepared = output.prepare_theme_update(&scene, &theme)?;
        scene.set_theme(theme).map_err(theme_error)?;
        output.apply_theme_update(&mut scene, prepared);
        Ok(Self::finish_build(
            scene,
            output,
            view_model,
            &mut |_, _| {},
        ))
    }

    /// 复用共享资源并记录解析、构建、资源挂载与绑定耗时；不创建第二套绑定路径。
    pub fn with_shared_resources_profiled(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        background: Color32,
        resources: DeclarativeUiResources,
        observe: impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Result<Self, DeclarativeError> {
        Self::build_profiled(
            xml,
            css,
            factories,
            view_model,
            background,
            move |root| {
                let mut scene =
                    UiScene::with_shared_resources(root, resources.font, resources.images);
                if let Some(icons) = resources.icons {
                    scene.set_icon_resources(icons);
                }
                scene
            },
            observe,
        )
    }

    /// 先完成文档和根装饰构建，再创建资源场景并同步初始绑定，按阶段报告耗时。
    fn build_profiled(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        background: Color32,
        make_scene: impl FnOnce(FrameContainer) -> UiScene,
        mut observe: impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Result<Self, DeclarativeError> {
        let (root, output) = build_root_profiled(xml, css, factories, background, &mut observe)?;
        let started = Instant::now();
        let scene = make_scene(root);
        observe(DeclarativeBuildStage::ResourceSetup, started.elapsed());
        Ok(Self::finish_build(scene, output, view_model, &mut observe))
    }

    /// 向新 Scene 投影初始模型后组合运行时；绑定诊断保留在 BuildOutput，不转成作品命令。
    fn finish_build(
        mut scene: UiScene,
        output: BuildOutput,
        view_model: BTreeMap<String, UiValue>,
        observe: &mut impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Self {
        let started = Instant::now();
        output.sync_test_ids(&mut scene);
        output.apply_surface_policies(&mut scene);
        output.apply_bindings(&mut scene, &view_model);
        observe(DeclarativeBuildStage::SceneBindings, started.elapsed());
        Self {
            runtime: UiRuntime::new(scene),
            output,
            view_model,
        }
    }

    /// 借用正式 UiRuntime，供调用方推进输入帧或绘制。
    pub fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    /// 可变借用正式运行时；修改须保持 BuildOutput 索引引用的控件身份有效。
    pub fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    /// 借用当前树的声明式身份、样式、绑定与命令索引。
    pub fn output(&self) -> &BuildOutput {
        &self.output
    }

    /// 借用运行 ViewModel；它是界面同步数据，不是项目作品权威。
    pub fn view_model(&self) -> &BTreeMap<String, UiValue> {
        &self.view_model
    }

    /// 可变借用模型；修改后须显式 apply_bindings 才投影到控件。
    pub fn view_model_mut(&mut self) -> &mut BTreeMap<String, UiValue> {
        &mut self.view_model
    }

    /// 按本帧有序 Action 回收受支持字段到 ViewModel，返回模型是否变化；不执行作品命令。
    pub fn capture_bindings(&mut self, frame: &UiFrame) -> bool {
        self.output
            .capture_bindings(self.runtime.scene(), frame, &mut self.view_model)
    }

    /// 把当前模型静默投影到仍存在的绑定控件，返回控件是否变化；非法值保留诊断。
    pub fn apply_bindings(&mut self) -> bool {
        self.output
            .apply_bindings(self.runtime.scene_mut(), &self.view_model)
    }

    /// 查询控件对应的应用命令名称；实际派发与授权由调用方负责。
    pub fn command_for(&self, widget: WidgetId) -> Option<&str> {
        self.output.commands().command_for(widget)
    }
}

/// 顺序解析 XML、CSS、构建控件并添加背景 Frame；原根身份由 BuildOutput 持续索引。
fn build_root_profiled(
    xml: &str,
    css: &str,
    factories: &WidgetFactoryRegistry,
    background: Color32,
    observe: &mut impl FnMut(DeclarativeBuildStage, Duration),
) -> Result<(FrameContainer, BuildOutput), DeclarativeError> {
    let started = Instant::now();
    let document = UiDocument::parse(xml)?;
    observe(DeclarativeBuildStage::XmlParse, started.elapsed());
    let started = Instant::now();
    let styles = StyleSheet::parse(css)?;
    observe(DeclarativeBuildStage::CssParse, started.elapsed());
    let started = Instant::now();
    let mut output = document.build(&styles, factories)?;
    observe(DeclarativeBuildStage::WidgetBuild, started.elapsed());
    let started = Instant::now();
    let root = FrameContainer::new(Frame::none().with_fill(background), output.take_root());
    observe(DeclarativeBuildStage::RootSetup, started.elapsed());
    Ok((root, output))
}

/// 先校验主题，再按同一主题解析令牌和构建 Canvas 装饰；不要求特定 XML 根类型。
fn build_root_with_theme(
    xml: &str,
    css: &str,
    factories: &WidgetFactoryRegistry,
    theme: Theme,
) -> Result<(FrameContainer, BuildOutput), DeclarativeError> {
    theme.validate().map_err(theme_error)?;
    let document = UiDocument::parse(xml)?;
    let styles = StyleSheet::parse(css)?;
    let mut output = document.build_with_theme(&styles, factories, &theme)?;
    let root = FrameContainer::themed(crate::FrameRole::Canvas, output.take_root());
    Ok((root, output))
}

fn theme_error(error: crate::style::ThemeValidationError) -> DeclarativeError {
    DeclarativeError::Build {
        tag: "Theme".into(),
        message: error.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_any_root_fills_viewport_and_synchronizes_bindings() {
        let mut ui = DeclarativeUi::new(
            r#"<Label bind="message"/>"#,
            "",
            &WidgetFactoryRegistry::new(),
            BTreeMap::from([("message".into(), UiValue::Text("hello".into()))]),
            Color32::from_rgb(0, 0, 0),
            FontAtlas::default(),
        )
        .unwrap();
        ui.runtime_mut()
            .scene_mut()
            .render(math::Vec2::new(640.0, 480.0));
        assert_eq!(
            ui.runtime().scene().root().bounds().size(),
            math::Vec2::new(640.0, 480.0)
        );
        ui.view_model_mut()
            .insert("message".into(), UiValue::Text("updated".into()));
        assert!(ui.apply_bindings());
    }

    #[test]
    fn themed_build_resolves_tokens_and_canvas_before_first_frame() {
        let light = Theme::light();
        let mut ui = DeclarativeUi::new_with_theme(
            r#"<Label id="label">Light</Label>"#,
            "Label { color: token(color.text); }",
            &WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            light,
            FontAtlas::default(),
        )
        .unwrap();
        let label_id = ui.output().id("label").unwrap();
        let color = ui
            .runtime()
            .scene()
            .with_widget(label_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<crate::Label>()
                    .unwrap()
                    .style()
                    .text_color
            })
            .unwrap();
        assert_eq!(color, light.palette.text);
        ui.runtime_mut()
            .scene_mut()
            .render(math::Vec2::new(320.0, 180.0));
        assert_eq!(ui.theme().mode, crate::ThemeMode::Light);
    }

    #[test]
    fn themed_build_preserves_css_override_over_default_theme() {
        let light = Theme::light();
        assert_ne!(light.palette.accent, light.palette.text);
        let ui = DeclarativeUi::new_with_theme(
            r#"<Label id="accent-label">Accent</Label>"#,
            "Label { color: token(color.accent); }",
            &WidgetFactoryRegistry::new(),
            BTreeMap::new(),
            light,
            FontAtlas::default(),
        )
        .unwrap();
        let label_id = ui.output().id("accent-label").unwrap();
        let color = ui
            .runtime()
            .scene()
            .with_widget(label_id, |widget| {
                widget
                    .as_any()
                    .downcast_ref::<crate::Label>()
                    .unwrap()
                    .style()
                    .text_color
            })
            .unwrap();
        assert_eq!(
            color, light.palette.accent,
            "new_with_theme must not overwrite CSS token overrides with default widget theme"
        );
    }
}
