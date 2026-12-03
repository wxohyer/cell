//! Compile-time editor contributions; the app only composes and routes them.
pub(crate) use asset_preview::registration::gaussian_extension;
use db::AssetKind;
pub use editor_ui_shared::{EditorDescriptor, EditorKind};
use editor_ui_shared::{EditorModuleRegistration, EditorSidebarContribution};

const REGISTRATIONS: [EditorModuleRegistration; 9] = [
    blueprint_editor_frontend::REGISTRATION,
    ui_editor_frontend::REGISTRATION,
    scene_editor_frontend::REGISTRATION,
    PREFAB_AUTHOR,
    asset_preview::registration::MATERIAL,
    asset_preview::registration::MODEL,
    asset_preview::registration::EFFECT,
    asset_preview::registration::RENDER_RECIPE,
    asset_preview::registration::ASSET,
];

const PREFAB_AUTHOR: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: EditorDescriptor {
        kind: EditorKind::Prefab,
        title: "Prefab 编辑器",
        summary: "定义资源空间预览与所属资源逻辑",
    },
    accepts: |kind, _| matches!(kind, AssetKind::Prefab),
    inspector: None,
    sidebar: None,
};

#[derive(Default)]
pub struct EditorRegistry;
impl EditorRegistry {
    pub const fn new() -> Self {
        Self
    }
    pub fn inspector_markup(&self) -> String {
        REGISTRATIONS
            .iter()
            .filter_map(|registration| registration.inspector.map(|inspector| inspector.xml))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn inspector_styles(&self) -> String {
        // 单独挂载属性页时需要完整样式。工作台把这些页装到同一棵树，只安装一份公共规则。
        let base = eui_components::inspector::BASE_STYLES;
        let mut styles = base.to_owned();
        for panel in REGISTRATIONS.iter().filter_map(|entry| entry.inspector) {
            let local = panel.css.strip_prefix(base).unwrap_or(panel.css);
            styles.push('\n');
            styles.push_str(local);
        }
        styles
    }
    fn sidebar(&self, kind: EditorKind) -> Option<EditorSidebarContribution> {
        REGISTRATIONS
            .iter()
            .find(|registration| registration.descriptor.kind == kind)
            .and_then(|registration| registration.sidebar)
    }
    pub fn hierarchy_markup(&self, kind: EditorKind) -> &'static str {
        self.sidebar(kind).map_or("", |sidebar| sidebar.hierarchy)
    }
    pub fn library_markup(&self, kind: EditorKind) -> &'static str {
        self.sidebar(kind)
            .and_then(|sidebar| sidebar.library)
            .unwrap_or("")
    }
    pub fn descriptor(&self, kind: EditorKind) -> EditorDescriptor {
        REGISTRATIONS
            .iter()
            .find(|registration| registration.descriptor.kind == kind)
            .map_or(
                asset_preview::registration::ASSET.descriptor,
                |registration| registration.descriptor,
            )
    }
    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn route(&self, kind: &AssetKind) -> EditorDescriptor {
        self.route_asset(kind, "")
    }
    pub fn route_asset(&self, kind: &AssetKind, path: &str) -> EditorDescriptor {
        REGISTRATIONS
            .iter()
            .find(|registration| (registration.accepts)(kind, path))
            .expect("Asset fallback registration")
            .descriptor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_domain_assets_without_reopening_the_project() {
        let registry = EditorRegistry::new();
        assert_eq!(
            registry
                .route(&scene_editor::render_recipe_asset_kind())
                .kind,
            EditorKind::RenderRecipe
        );
        assert_eq!(
            registry.route(&AssetKind::Blueprint).kind,
            EditorKind::Blueprint
        );
        assert_eq!(
            registry.route(&AssetKind::Custom("ui".into())).kind,
            EditorKind::Ui
        );
        assert_eq!(registry.route(&AssetKind::Scene).kind, EditorKind::Scene);
        assert_eq!(registry.route(&AssetKind::Prefab).kind, EditorKind::Prefab);
        assert!(scene_editor::PrefabProjectAdapter::new().supports(&AssetKind::Prefab));
        use cell_project::ProjectDomainAdapter;
        assert!(!scene_editor::SceneProjectAdapter::new().supports(&AssetKind::Prefab));
        assert_eq!(registry.route(&AssetKind::Texture).kind, EditorKind::Asset);
        assert_eq!(registry.route(&AssetKind::Model).kind, EditorKind::Model);
        assert_eq!(
            registry
                .route(&AssetKind::Custom("gaussian-splat".into()))
                .kind,
            EditorKind::Model
        );
        assert_eq!(
            registry
                .route_asset(&AssetKind::Binary, "old/cloud.PLY")
                .kind,
            EditorKind::Model
        );
        assert_eq!(
            registry
                .route_asset(&AssetKind::Binary, "old/cloud.KSPLAT")
                .kind,
            EditorKind::Model
        );
        assert_eq!(
            registry
                .route_asset(&AssetKind::Binary, "old/data.bin")
                .kind,
            EditorKind::Asset
        );
        assert_eq!(
            registry.route_asset(&AssetKind::Image, "image.ply").kind,
            EditorKind::Asset
        );
    }

    #[test]
    fn registered_inspector_slots_are_unique_and_complete() {
        let registry = EditorRegistry::new();
        let xml = registry.inspector_markup();
        for key in ["blueprint", "ui", "scene"] {
            assert_eq!(xml.matches(&format!("key=\"{key}\"")).count(), 1);
        }
        assert_eq!(
            registry
                .inspector_styles()
                .matches(".inspector-scroll {")
                .count(),
            1
        );
    }

    #[test]
    fn registered_sidebar_contributions_have_the_live_widget_ids() {
        let registry = EditorRegistry::new();
        for (kind, id) in [
            (EditorKind::Scene, "scene-hierarchy"),
            (EditorKind::Ui, "ui-author-hierarchy"),
            (EditorKind::Blueprint, "blueprint-hierarchy"),
        ] {
            assert!(
                registry
                    .hierarchy_markup(kind)
                    .contains(&format!("id=\"{id}\""))
            );
        }
        assert!(
            registry
                .library_markup(EditorKind::Ui)
                .contains("id=\"ui-author-palette\"")
        );
        assert!(
            registry
                .library_markup(EditorKind::Blueprint)
                .contains("id=\"blueprint-node-library\"")
        );
        assert!(registry.library_markup(EditorKind::Scene).is_empty());
        assert!(registry.hierarchy_markup(EditorKind::Model).is_empty());
    }
}
