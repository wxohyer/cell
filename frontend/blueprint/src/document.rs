//! 保留式蓝图文档画布，不拥有作者状态。
use editor_ui_shared::{ParsedTemplate, TemplateInstance};
use eui::{Theme, WidgetRef};

use crate::blueprint_surface::BlueprintViews;

thread_local! {
    static DOCUMENT_TEMPLATE: ParsedTemplate = ParsedTemplate::parse(
        "blueprint", "document", 1,
        include_str!("../ui/document.eui.xml"),
        include_str!("../ui/document.eui.css"),
    ).expect("valid Blueprint document template");
}

/// 蓝图文档的画布模板与视图句柄，委托真实画布管理展示来源生命周期。
pub struct BlueprintDocument {
    pub views: BlueprintViews,
    template: TemplateInstance,
}

impl BlueprintDocument {
    pub fn new() -> (WidgetRef, Self) {
        Self::new_with_theme(&Theme::default())
    }

    pub fn new_with_theme(theme: &Theme) -> (WidgetRef, Self) {
        let views = BlueprintViews::new();
        views.bind_document_lifetime();
        let mut factories = eui::WidgetFactoryRegistry::new();
        views
            .register_factories(&mut factories)
            .expect("Blueprint canvas factory");
        let mut template = DOCUMENT_TEMPLATE.with(|parsed| {
            parsed
                .instantiate(&factories, theme)
                .expect("Blueprint document build")
        });
        // 动态挂载发生在 Scene 初始化之后，自定义工厂创建的控件也需取得首帧主题。
        let mut root = template.take_root();
        theme.apply_to_subtree(root.as_mut());
        assert_eq!(template.id("blueprint-canvas"), Some(root.id()));
        (root, Self { views, template })
    }

    pub fn template_output_mut(&mut self) -> &mut eui::BuildOutput {
        self.template.output_mut()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn document_canvas_ids_are_local_to_each_document() {
        let (left_root, left) = BlueprintDocument::new();
        let (right_root, right) = BlueprintDocument::new();
        assert_ne!(left_root.id(), right_root.id());
        assert_eq!(left.template.id("blueprint-canvas"), Some(left_root.id()));
        assert_eq!(right.template.id("blueprint-canvas"), Some(right_root.id()));
        assert_ne!(
            left.template.id("blueprint-canvas"),
            right.template.id("blueprint-canvas")
        );
    }

    #[test]
    fn document_is_a_canvas_without_local_tool_controls() {
        let (root, document) = BlueprintDocument::new();
        assert_eq!(root.semantics().label.as_deref(), Some("Blueprint 画布"));
        for name in [
            "blueprint-document",
            "blueprint-toolbar",
            "blueprint-main-tools",
            "blueprint-tool-layer",
            "blueprint-save",
            "blueprint-undo",
            "blueprint-redo",
            "blueprint-fit",
            "blueprint-run",
            "blueprint-stop",
            "blueprint-run-status",
        ] {
            assert_eq!(document.template.id(name), None);
        }
    }
}
