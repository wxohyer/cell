use std::{collections::BTreeMap, time::Duration, time::Instant};

use math::{Color32, Vec2};

use crate::{
    FontAtlas, Panel, SharedFontAtlas, SharedImageAtlas, SizeBox, UiFrame, UiRuntime, UiScene,
    WidgetId, style::Theme,
};

use super::{
    BuildOutput, DeclarativeError, StyleSheet, UiDocument, UiValue, WidgetFactoryRegistry,
};

/// Reusable runtime state for an XML/CSS EUI document.
///
/// It keeps the widget runtime, declarative metadata and ViewModel together,
/// and owns the repeated root `SizeBox` resize and binding synchronization.
pub struct DeclarativeUi {
    runtime: UiRuntime,
    output: BuildOutput,
    view_model: BTreeMap<String, UiValue>,
    root_id: WidgetId,
    size: Vec2,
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

    #[allow(clippy::too_many_arguments)]
    pub fn new(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        root_name: &str,
        error_tag: &str,
        size: Vec2,
        background: Color32,
        font: FontAtlas,
    ) -> Result<Self, DeclarativeError> {
        Self::new_profiled(
            xml,
            css,
            factories,
            view_model,
            root_name,
            error_tag,
            size,
            background,
            font,
            |_, _| {},
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn new_profiled(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        root_name: &str,
        error_tag: &str,
        size: Vec2,
        background: Color32,
        font: FontAtlas,
        observe: impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Result<Self, DeclarativeError> {
        Self::build_profiled(
            xml,
            css,
            factories,
            view_model,
            root_name,
            error_tag,
            size,
            background,
            move |root| UiScene::with_font(root, font),
            observe,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_shared_resources(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        root_name: &str,
        error_tag: &str,
        size: Vec2,
        background: Color32,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
    ) -> Result<Self, DeclarativeError> {
        Self::with_shared_resources_profiled(
            xml,
            css,
            factories,
            view_model,
            root_name,
            error_tag,
            size,
            background,
            font,
            images,
            |_, _| {},
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn with_shared_resources_profiled(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        root_name: &str,
        error_tag: &str,
        size: Vec2,
        background: Color32,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        observe: impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Result<Self, DeclarativeError> {
        Self::build_profiled(
            xml,
            css,
            factories,
            view_model,
            root_name,
            error_tag,
            size,
            background,
            move |root| UiScene::with_shared_resources(root, font, images),
            observe,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn build_profiled(
        xml: &str,
        css: &str,
        factories: &WidgetFactoryRegistry,
        view_model: BTreeMap<String, UiValue>,
        root_name: &str,
        error_tag: &str,
        size: Vec2,
        background: Color32,
        make_scene: impl FnOnce(Panel) -> UiScene,
        mut observe: impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Result<Self, DeclarativeError> {
        let (root, output, root_id) = build_root_profiled(
            xml,
            css,
            factories,
            root_name,
            error_tag,
            background,
            &mut observe,
        )?;
        let started = Instant::now();
        let scene = make_scene(root);
        observe(DeclarativeBuildStage::ResourceSetup, started.elapsed());
        Ok(Self::finish_build(
            scene,
            output,
            view_model,
            root_id,
            size,
            &mut observe,
        ))
    }

    fn finish_build(
        mut scene: UiScene,
        output: BuildOutput,
        view_model: BTreeMap<String, UiValue>,
        root_id: WidgetId,
        size: Vec2,
        observe: &mut impl FnMut(DeclarativeBuildStage, Duration),
    ) -> Self {
        let started = Instant::now();
        output.apply_bindings(&mut scene, &view_model);
        observe(DeclarativeBuildStage::SceneBindings, started.elapsed());
        let mut declarative = Self {
            runtime: UiRuntime::new(scene),
            output,
            view_model,
            root_id,
            size: Vec2::new(f32::NAN, f32::NAN),
        };
        declarative.resize(size);
        declarative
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

    pub fn resize(&mut self, size: Vec2) -> bool {
        if (size - self.size).length_squared() <= f32::EPSILON {
            return false;
        }
        self.size = size;
        self.runtime
            .scene_mut()
            .with_widget_mut(self.root_id, |widget| {
                if let Some(root) = widget.as_any_mut().downcast_mut::<SizeBox>() {
                    root.set_width(Some(size.x));
                    root.set_height(Some(size.y));
                }
            });
        true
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
    root_name: &str,
    error_tag: &str,
    background: Color32,
    observe: &mut impl FnMut(DeclarativeBuildStage, Duration),
) -> Result<(Panel, BuildOutput, WidgetId), DeclarativeError> {
    let started = Instant::now();
    let document = UiDocument::parse(xml)?;
    observe(DeclarativeBuildStage::XmlParse, started.elapsed());
    let started = Instant::now();
    let styles = StyleSheet::parse(css)?;
    observe(DeclarativeBuildStage::CssParse, started.elapsed());
    let started = Instant::now();
    let mut output = document.build(&styles, factories)?;
    observe(DeclarativeBuildStage::WidgetBuild, started.elapsed());
    let root_id = output
        .id(root_name)
        .ok_or_else(|| DeclarativeError::Build {
            tag: error_tag.into(),
            message: format!("required id '{root_name}' is missing"),
        })?;
    let started = Instant::now();
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(0.0);
    root.style_mut().background = Some(background);
    root.add_child(output.take_root());
    observe(DeclarativeBuildStage::RootSetup, started.elapsed());
    Ok((root, output, root_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_resizes_and_synchronizes_bindings() {
        let mut ui = DeclarativeUi::new(
            r#"<SizeBox id="root"><Label bind="message"/></SizeBox>"#,
            "",
            &WidgetFactoryRegistry::new(),
            BTreeMap::from([("message".into(), UiValue::Text("hello".into()))]),
            "root",
            "DeclarativeUiTest",
            Vec2::new(320.0, 200.0),
            Color32::from_rgb(0, 0, 0),
            FontAtlas::default(),
        )
        .unwrap();
        let root = ui
            .runtime()
            .scene()
            .widget(ui.root_id)
            .unwrap()
            .as_any()
            .downcast_ref::<SizeBox>()
            .unwrap();
        assert_eq!(root.width(), Some(320.0));
        assert!(ui.resize(Vec2::new(640.0, 480.0)));
        assert!(!ui.resize(Vec2::new(640.0, 480.0)));
        ui.view_model_mut()
            .insert("message".into(), UiValue::Text("updated".into()));
        assert!(ui.apply_bindings());
    }
}
