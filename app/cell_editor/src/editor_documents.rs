//! 编辑器多文档标签页（`EditorDocuments`）门面：整合同步观测、表面查询、预览预算、场景交互与播放动作子模块。

//! Real document views in the shared Workbench grid. ProjectSession owns all edits.
use eui::WidgetSurface;
use crate::{
    blueprint_actions::BlueprintPresentationState,
    blueprint_surface::BlueprintViews,
    editor_registry::EditorKind,
    project_controller::{ProjectController, ProjectControllerOutcome},
    ui_author_view::UiAuthorViews,
};
use asset_preview::{document::PreviewDocument, model_controls::ControlTab};
use cell_3d::document::SceneEntityId;
use cell_3d::projection::ProjectedEntityId;
use cell_graphics::paint_image::ExternalImageId;
use db::{AssetId, ProjectId};
use eui::{
    DeclarativeUi, TabView, UiAction, UiActionKind, UiActionValue, UiSelectionKey, Widget,
    WidgetId, WidgetRef,
};
use eui_components::{ImageViewportAction, ViewportIntent, WorkbenchView, WorkbenchViewGrid};
use math::Vec2;
#[cfg(test)]
use scene_editor_frontend::scene_display;
use scene_editor_frontend::scene_document_view::{SceneDocumentView, SceneViewFrame};
#[cfg(test)]
use scene_editor_frontend::scene_preview::ScenePreview;
use std::{collections::BTreeMap, sync::Arc};
use ui_editor_frontend::author_view::UiAuthorSurface;

#[cfg(test)]
#[path = "editor_document_clock_tests.rs"]
mod clock_tests;

#[cfg(test)]
type SceneHighlightState = (Option<SceneEntityId>, Option<(Vec2, math::Rect)>);

struct Record {
    document_view: Option<cell_project::ProjectDocumentBaseline>,
    asset: AssetId,
    kind: EditorKind,
    root: WidgetId,
    title: String,
    surface: Surface,
    spatial: Option<crate::spatial_author_document::SpatialAuthorView>,
    blueprint_metadata_context: Option<crate::blueprint_actions::BlueprintEditContext>,
    blueprint_metadata_definition: Option<std::sync::Weak<blueprint_editor::BlueprintDefinition>>,
    /// Only stamped after the existing UI document installation actually returns.
    ui_observation: Option<crate::authoring_diagnostics::Trace>,
}
fn same_metadata_definition(
    old: &Option<std::sync::Weak<blueprint_editor::BlueprintDefinition>>,
    new: &Option<Arc<blueprint_editor::BlueprintDefinition>>,
) -> bool {
    match (old, new) {
        (Some(old), Some(new)) => std::sync::Weak::ptr_eq(old, &Arc::downgrade(new)),
        (None, None) => true,
        _ => false,
    }
}
pub use scene_editor_frontend::scene_document_view::SceneCanvasIds;

enum Surface {
    Preview(Box<asset_preview::document::PreviewDocument>),
    Scene(Box<SceneDocumentView>),
    Ui(Box<crate::ui_editor_document::UiEditorDocument>),
    Blueprint(Box<blueprint_editor_frontend::document::BlueprintDocument>),
}
impl Surface {
    fn scene(&self) -> Option<&SceneDocumentView> {
        match self {
            Self::Scene(document) => Some(document),
            _ => None,
        }
    }

    fn scene_mut(&mut self) -> Option<&mut SceneDocumentView> {
        match self {
            Self::Scene(document) => Some(document),
            _ => None,
        }
    }
}
impl Record {
    fn spatial_logic_active(&self) -> bool {
        self.spatial.as_ref().is_some_and(|view| {
            view.surface.get() == crate::spatial_author_document::SceneAuthorSurface::Logic
        })
    }
}

/// 只影响可见编辑视图的帧调度，作者数据与运行实例保持独立。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct RealtimeRendering {
    pub ui: bool,
    pub scene: bool,
}

impl RealtimeRendering {
    pub fn enabled(self) -> bool {
        self.ui || self.scene
    }
}

pub struct EditorDocuments {
    /// The real editor grid; retained name avoids changing unrelated application IDs.
    pub tabs: WidgetId,
    project: Option<ProjectId>,
    active: Option<String>,
    /// One disposable image tab. Pinning is owned by the controller's document view session.
    preview_image: Option<String>,
    records: BTreeMap<String, Record>,
    closing: BTreeMap<String, cell_project::ProjectDocumentBaseline>,
    material_images: std::collections::BTreeSet<ExternalImageId>,
    scene_camera_inertia_active: bool,
    effect_bindings: Option<crate::effect_binding_dialog::EffectBindingDialog>,
    #[cfg(feature = "pathtrace")]
    recipe_trace_waker: Option<eui_winit::HostWaker>,
}

mod playback_and_actions;
mod preview_and_budgets;
mod scene_interaction;
mod surfaces_and_queries;
mod sync_and_observation;

fn sync_navigation(ui: &mut DeclarativeUi, id: WidgetId, orbit: &render::three_d::OrbitCamera) {
    ui.runtime_mut().scene_mut().with_widget_mut(id, |w| {
        w.as_any_mut()
            .downcast_mut::<eui_components::ViewNavigation>()
            .unwrap()
            .set_model(crate::scene_tools::navigation_model(orbit));
    });
}

#[cfg(test)]
#[test]
fn scene_viewport_scroll_zooms_in_the_reversed_direction() {
    use cell_id::{IdGeneratorExt, SystemIdGenerator};

    let mut ui = DeclarativeUi::new_with_theme(
        "<Frame><Label text=\"Scene\"/></Frame>",
        "",
        &eui::WidgetFactoryRegistry::new(),
        Default::default(),
        eui::Theme::default(),
        eui::FontAtlas::default(),
    )
    .unwrap();
    let (root, document) = SceneDocumentView::new_with_theme(&ui.theme());
    let viewport = document.ids.viewport;
    let root_id = root.id();
    let mut grid = WorkbenchViewGrid::new();
    grid.add_group("main");
    grid.add_view("main", WorkbenchView::new("scene", "Scene", root));
    let mut documents = EditorDocuments::new(grid.id());
    documents.active = Some("scene".into());
    documents.records.insert(
        "scene".into(),
        Record {
            document_view: None,
            asset: SystemIdGenerator.generate(),
            kind: EditorKind::Scene,
            root: root_id,
            title: "Scene".into(),
            surface: Surface::Scene(Box::new(document)),
            spatial: None,
            blueprint_metadata_context: None,
            blueprint_metadata_definition: None,
            ui_observation: None,
        },
    );
    let scene = ui.runtime_mut().scene_mut();
    let host = scene.root().id();
    scene
        .with_widget_mut(host, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<eui::FrameContainer>()
                .unwrap()
                .set_content(Box::new(grid));
        })
        .unwrap();
    scene.update(Vec2::new(1200., 800.), eui::UiInput::default());

    for (dy, zooms_in) in [(40., false), (-40., true)] {
        let before = documents.scene_camera_for_test().distance();
        let wheel = ImageViewportAction::Wheel(Vec2::new(0., dy)).to_ui(viewport);
        documents.camera_action(&mut ui, &wheel).unwrap().unwrap();
        let after = documents.scene_camera_for_test().distance();
        assert_ne!(after, before);
        assert_eq!(after < before, zooms_in);
    }
}
