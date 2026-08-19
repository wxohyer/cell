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

/// Reusable runtime state for an XML/CSS EUI document.
///
/// It keeps the widget runtime, declarative metadata and ViewModel together,
/// while the scene itself owns viewport layout and binding synchronization.
pub struct DeclarativeUi {
    runtime: UiRuntime,
    output: BuildOutput,
    view_model: BTreeMap<String, UiValue>,
}

/// Shared atlases used to construct a declarative scene without duplicating resources.
#[derive(Clone)]
pub struct DeclarativeUiResources {
    pub font: SharedFontAtlas,
    pub images: SharedImageAtlas,
}

impl DeclarativeUiResources {
    pub fn new(font: SharedFontAtlas, images: SharedImageAtlas) -> Self {
        Self { font, images }
    }
}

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
    pub fn theme(&self) -> Theme {
        self.runtime.theme()
    }

    pub fn set_theme(&mut self, theme: Theme) -> Result<(), crate::style::ThemeValidationError> {
        self.runtime.set_theme(theme)
    }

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
            move |root| UiScene::with_shared_resources(root, resources.font, resources.images),
            observe,
        )
    }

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

    fn finish_build(
        mut scene: UiScene,
        output: BuildOutput,
        view_model: BTreeMap<String, UiValue>,
        observe: &mut impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Self {
        let started = Instant::now();
        output.apply_bindings(&mut scene, &view_model);
        observe(DeclarativeBuildStage::SceneBindings, started.elapsed());
        Self {
            runtime: UiRuntime::new(scene),
            output,
            view_model,
        }
    }

    pub fn runtime(&self) -> &UiRuntime {
        &self.runtime
    }

    pub fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }

    pub fn output(&self) -> &BuildOutput {
        &self.output
    }

    pub fn view_model(&self) -> &BTreeMap<String, UiValue> {
        &self.view_model
    }

    pub fn view_model_mut(&mut self) -> &mut BTreeMap<String, UiValue> {
        &mut self.view_model
    }

    pub fn capture_bindings(&mut self, frame: &UiFrame) -> bool {
        self.output
            .capture_bindings(self.runtime.scene(), frame, &mut self.view_model)
    }

    pub fn apply_bindings(&mut self) -> bool {
        self.output
            .apply_bindings(self.runtime.scene_mut(), &self.view_model)
    }

    pub fn command_for(&self, widget: WidgetId) -> Option<&str> {
        self.output.commands().command_for(widget)
    }
}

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
}
