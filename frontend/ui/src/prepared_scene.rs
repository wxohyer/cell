//! Author preparation adapter. The running instance and materializer live in Player.
pub use cell_player::ui::prepared_scene::PreparedUiNode;
use eui::layout::LayoutError;
use eui::{SharedFontAtlas, SharedImageAtlas, Theme, WidgetFactoryRegistry};
use ui_editor::layout_document::{LayoutBudget, LayoutDocument};
type RuntimePrepared =
    cell_player::ui::prepared_scene::PreparedUiDocument<cell_project::ProjectDomainAssetReference>;
#[derive(Clone)]
pub struct PreparedUiDocument(pub RuntimePrepared);
impl std::ops::Deref for PreparedUiDocument {
    type Target = RuntimePrepared;
    fn deref(&self) -> &Self::Target {
        &self.0
    }
}
impl std::ops::DerefMut for PreparedUiDocument {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
impl PreparedUiDocument {
    pub fn from_layout(
        document: &LayoutDocument,
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        let parts = document.builtin_ir_parts(registry, budget)?;
        RuntimePrepared::from_lowered_parts(
            document.root,
            &document.nodes,
            &document.stylesheet,
            &document.public_slots,
            &document.plot_curves,
            revision,
            document.attachment.as_ref().map(|a| a.slot_id.into_raw()),
            parts,
        )
        .map(Self)
    }
    pub fn decode(
        _asset: db::AssetId,
        bytes: &[u8],
        revision: u64,
        registry: &WidgetFactoryRegistry,
        budget: LayoutBudget,
    ) -> Result<Self, LayoutError> {
        let document = ui_editor::UiProjectAdapter::new()
            .decode_layout(bytes)
            .map_err(|e| LayoutError::new("runtime.document", e.to_string()))?;
        Self::from_layout(&document, revision, registry, budget)
    }
}
/// Constructor namespace which injects the author-only placeholder into the
/// shared materializer. It returns Player's scene rather than a second scene type.
pub(crate) struct PreparedUiScene;
impl PreparedUiScene {
    pub fn build(
        prepared: &RuntimePrepared,
        registry: &WidgetFactoryRegistry,
        font: SharedFontAtlas,
        images: SharedImageAtlas,
        theme: Theme,
        runtime: bool,
    ) -> Result<cell_player::ui::prepared_scene::PreparedUiScene, LayoutError> {
        cell_player::ui::prepared_scene::PreparedUiScene::build_with_author_visibility(
            prepared,
            registry,
            font,
            images,
            theme,
            runtime,
            !runtime,
            Some(
                &|node, reference: &cell_project::ProjectDomainAssetReference| {
                    crate::resource_proxy::UiResourcePlaceholder::new_widget(
                        &node.name,
                        reference.asset,
                        reference.pinned_revision,
                    )
                },
            ),
        )
    }
}
