//! 向 Cell Editor 注册资源文档视图及对应的作者面板。
use db::AssetKind;
use editor_ui_shared::{EditorDescriptor, EditorKind, EditorModuleRegistration};

pub fn gaussian_extension(path: &str) -> Option<&str> {
    let extension = path.rsplit_once('.')?.1;
    cell_3d_tools::gaussian::GaussianFormat::from_extension(extension).map(|_| extension)
}

pub const PREFAB: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: EditorDescriptor {
        kind: EditorKind::Prefab,
        title: "Prefab Definition",
        summary: "单根定义、层级与组件；嵌套和 variant 不支持",
    },
    accepts: |kind, _| matches!(kind, AssetKind::Prefab),
    inspector: None,
    sidebar: None,
};
pub const MATERIAL: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: EditorDescriptor {
        kind: EditorKind::Material,
        title: "材质预览器",
        summary: "球体、圆柱与项目模型的灯光材质预览",
    },
    accepts: |kind, _| matches!(kind, AssetKind::Material),
    inspector: Some(editor_ui_shared::EditorInspectorContribution {
        xml: crate::material_inspector::DEFINITION_INSPECTOR_TEMPLATE,
        css: crate::material_inspector::INSPECTOR_STYLES,
    }),
    sidebar: None,
};
pub const MODEL: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: EditorDescriptor {
        kind: EditorKind::Model,
        title: "模型预览器",
        summary: "PBR 模型、动画与 3D Gaussian 预览",
    },
    accepts: |kind, path| {
        matches!(kind, AssetKind::Model)
            || matches!(kind,AssetKind::Custom(value) if value == "gaussian-splat")
            || (*kind == AssetKind::Binary && gaussian_extension(path).is_some())
    },
    inspector: None,
    sidebar: Some(editor_ui_shared::EditorSidebarContribution {
        hierarchy: r#"<OverlayPanel id="model-hierarchy"/>"#,
        library: None,
    }),
};
pub const EFFECT: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: EditorDescriptor {
        kind: EditorKind::Effect,
        title: "特效预览器",
        summary: "路径粒子、火花、烟雾与 UV 动画 · 可定位与逐帧回放",
    },
    accepts: |kind, _| {
        matches!(kind, AssetKind::Effect)
            || matches!(kind, AssetKind::Custom(value) if value == "cell.effect")
    },
    inspector: None,
    sidebar: None,
};
pub const RENDER_RECIPE: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: EditorDescriptor {
        kind: EditorKind::RenderRecipe,
        title: "渲染配方",
        summary: "模型、环境、固定相机、展示与输出参数",
    },
    accepts: |kind, _| matches!(kind, AssetKind::Custom(value) if value == cell_3d::render_recipe::RENDER_RECIPE_SCHEMA),
    inspector: Some(editor_ui_shared::EditorInspectorContribution {
        xml: crate::render_recipe_inspector::INSPECTOR_TEMPLATE,
        css: crate::render_recipe_inspector::INSPECTOR_STYLES,
    }),
    sidebar: None,
};
pub const ASSET: EditorModuleRegistration = EditorModuleRegistration {
    descriptor: EditorDescriptor {
        kind: EditorKind::Asset,
        title: "Asset Inspector",
        summary: "通用资源预览与元数据",
    },
    accepts: |_, _| true,
    inspector: None,
    sidebar: None,
};
