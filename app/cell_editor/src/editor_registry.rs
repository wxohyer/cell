use db::AssetKind;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[cfg_attr(target_arch = "wasm32", allow(dead_code))]
pub enum EditorKind {
    Blueprint,
    Ui,
    Scene,
    Prefab,
    Material,
    Model,
    Effect,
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
            EditorKind::Prefab => EditorDescriptor {
                kind,
                title: "Prefab Definition",
                summary: "单根定义、层级与组件；嵌套和 variant 不支持",
            },
            EditorKind::Asset => EditorDescriptor {
                kind,
                title: "Asset Inspector",
                summary: "通用资源预览与元数据",
            },
            EditorKind::Material => EditorDescriptor {
                kind,
                title: "材质预览器",
                summary: "球体、圆柱与项目模型的灯光材质预览",
            },
            EditorKind::Effect => EditorDescriptor {
                kind,
                title: "特效预览器",
                summary: "路径粒子、火花、烟雾与 UV 动画 · 可定位与逐帧回放",
            },
            EditorKind::Model => EditorDescriptor {
                kind,
                title: "模型预览器",
                summary: "PBR 模型、动画与 3D Gaussian 预览",
            },
        }
    }

    #[cfg_attr(target_arch = "wasm32", allow(dead_code))]
    pub fn route(&self, kind: &AssetKind) -> EditorDescriptor {
        let editor = match kind {
            AssetKind::Blueprint => EditorKind::Blueprint,
            AssetKind::Custom(value) if value == "ui" => EditorKind::Ui,
            AssetKind::Scene => EditorKind::Scene,
            AssetKind::Prefab => EditorKind::Prefab,
            AssetKind::Material => EditorKind::Material,
            AssetKind::Model => EditorKind::Model,
            AssetKind::Custom(value) if value == "cell.effect" => EditorKind::Effect,
            AssetKind::Custom(value) if value == "gaussian-splat" => EditorKind::Model,
            _ => EditorKind::Asset,
        };
        self.descriptor(editor)
    }

    /// Older raw Gaussian imports retain their Binary kind; never rewrite the Catalog.
    pub fn route_asset(&self, kind: &AssetKind, path: &str) -> EditorDescriptor {
        if *kind == AssetKind::Binary && gaussian_extension(path).is_some() {
            self.descriptor(EditorKind::Model)
        } else {
            self.route(kind)
        }
    }
}

pub(crate) fn gaussian_extension(path: &str) -> Option<&str> {
    let extension = path.rsplit_once('.')?.1;
    cell_3d_tools::gaussian::GaussianFormat::from_extension(extension).map(|_| extension)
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
}
