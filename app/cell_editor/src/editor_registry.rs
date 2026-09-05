use db::AssetKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum EditorKind {
    Blueprint,
    Ui,
    Scene,
    Asset,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct EditorDescriptor {
    pub kind: EditorKind,
    pub title: &'static str,
    pub summary: &'static str,
}

#[derive(Default)]
pub struct EditorRegistry;

impl EditorRegistry {
    pub const fn new() -> Self {
        Self
    }

    pub fn descriptor(&self, kind: EditorKind) -> EditorDescriptor {
        match kind {
            EditorKind::Blueprint => EditorDescriptor {
                kind,
                title: "Blueprint Editor",
                summary: "节点、连线、属性与运行图",
            },
            EditorKind::Ui => EditorDescriptor {
                kind,
                title: "UI Editor",
                summary: "层级、布局、属性与绑定",
            },
            EditorKind::Scene => EditorDescriptor {
                kind,
                title: "Scene Editor",
                summary: "Hierarchy、Component、Prefab 与 Transform",
            },
            EditorKind::Asset => EditorDescriptor {
                kind,
                title: "Asset Inspector",
                summary: "通用资源预览与元数据",
            },
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn route(&self, kind: &AssetKind) -> EditorDescriptor {
        if *kind == AssetKind::Prefab {
            return EditorDescriptor {
                kind: EditorKind::Asset,
                title: "Prefab Inspector（只读）",
                summary: "资源元数据；Prefab Definition 编辑尚未接入",
            };
        }
        let editor = match kind {
            AssetKind::Blueprint => EditorKind::Blueprint,
            AssetKind::Custom(value) if value == "ui" => EditorKind::Ui,
            AssetKind::Scene => EditorKind::Scene,
            _ => EditorKind::Asset,
        };
        self.descriptor(editor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_domain_assets_without_reopening_the_project() {
        let registry = EditorRegistry::new();
        assert_eq!(
            registry.route(&AssetKind::Blueprint).kind,
            EditorKind::Blueprint
        );
        assert_eq!(
            registry.route(&AssetKind::Custom("ui".into())).kind,
            EditorKind::Ui
        );
        assert_eq!(registry.route(&AssetKind::Scene).kind, EditorKind::Scene);
        assert_eq!(registry.route(&AssetKind::Prefab).kind, EditorKind::Asset);
        assert!(registry.route(&AssetKind::Prefab).title.contains("只读"));
        use cell_project::ProjectDomainAdapter;
        assert!(!scene_editor::SceneProjectAdapter::new().supports(&AssetKind::Prefab));
        assert_eq!(registry.route(&AssetKind::Texture).kind, EditorKind::Asset);
    }
}
