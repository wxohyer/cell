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
    pub icons: Option<crate::SharedIconResources>,
}

impl DeclarativeUiResources {
    pub fn new(font: SharedFontAtlas, images: SharedImageAtlas) -> Self {
        Self {
            font,
            images,
            icons: None,
        }
    }
    pub fn with_icons(mut self, icons: crate::SharedIconResources) -> Self {
        self.icons = Some(icons);
        self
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

    pub fn set_theme(&mut self, theme: Theme) -> Result<(), DeclarativeError> {
        self.set_theme_with_mounted_outputs(theme, &mut [])
    }

    /// Rebind the Workbench and all declarative documents mounted in its one
    /// UiScene. All token/style patches are prepared before the scene changes.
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

    /// Builds a declarative tree against the selected theme before the first
    /// rendered frame. The root canvas and CSS `token(...)` values use the same
    /// theme, so callers do not need a separate background color argument.
    pub fn new_with_theme(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        theme: Theme,
        font: FontAtlas,
    ) -> Result<Self, DeclarativeError> {
        let (root, output) = build_root_with_theme(xml, css, factories, theme)?;
        let mut scene = UiScene::with_font(root, font);
        scene.set_theme(theme).map_err(theme_error)?;
        Ok(Self::finish_build(
            scene,
            output,
            view_model,
            &mut |_, _| {},
        ))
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

    pub fn with_shared_resources_and_theme(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        theme: Theme,
        resources: DeclarativeUiResources,
    ) -> Result<Self, DeclarativeError> {
        let (root, output) = build_root_with_theme(xml, css, factories, theme)?;
        let mut scene = UiScene::with_shared_resources(root, resources.font, resources.images);
        if let Some(icons) = resources.icons {
            scene.set_icon_resources(icons);
        }
        scene.set_theme(theme).map_err(theme_error)?;
        Ok(Self::finish_build(
            scene,
            output,
            view_model,
            &mut |_, _| {},
        ))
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
}
