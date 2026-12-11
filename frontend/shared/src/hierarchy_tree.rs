//! 编辑器层级树门面：定义层级领域枚举、命令/动作协议与共享协调句柄，并聚合视图接口、控件逻辑与 trait 实现子模块。

//! 保留式 TreeView 适配；领域修改由接入 ProjectSession 的控制器执行。
use eui::WidgetSurface;
use crate::input_intent as editor_input;
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};
use eui::widgets::ScrollView;
use eui::{
    ContextMenu, DeclarativeError, EventContext, MenuItem, MenuItemId, Renderer, TextInput,
    TreeNode, TreeNodeIcon, TreeView, TreeViewStyle, UiAction, UiActionKind, UiActionValue,
    UiEvent, UiEventPhase, Widget, WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
};
use math::{Color32, Rect, Vec2};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    rc::Rc,
};

fn menu_item_enabled(items: &[MenuItem], id: MenuItemId) -> bool {
    items.iter().any(|item| {
        (item.id == id && item.enabled) || (item.enabled && menu_item_enabled(&item.children, id))
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchyKind {
    Scene,
    Ui,
    Blueprint,
}
/// 层级操作绑定的项目、资产及精确修订上下文，供 Host 和正式命令重新核验。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HierarchyContext {
    pub project: ProjectId,
    pub asset: AssetId,
    /// 可选的嵌套文档身份（容器、子项），仅作为视图租约使用。
    pub subdocument: Option<(cell_id::CellId, cell_id::CellId)>,
    pub project_revision: ProjectRevision,
    pub document_revision: u64,
}
/// Host 提供的可丢弃层级展示及编辑能力投影，不是第二份作者树。
pub struct HierarchyFrame {
    pub kind: HierarchyKind,
    pub context: Option<HierarchyContext>,
    pub roots: Vec<TreeNode>,
    pub writable: bool,
    pub paste_targets: BTreeSet<String>,
}
/// 组合根提供的目标视图几何与租约，用于跨视图控件引用，不持久化到作品。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HierarchyReferenceTarget {
    pub context: HierarchyContext,
    pub widget: WidgetId,
    pub bounds: Rect,
    pub origin: Vec2,
    pub scale: f32,
    pub lease: u64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UiControlReferenceOperation {
    Reference,
    GetValue,
    GetText,
}
pub use crate::hierarchy_intent::HierarchyPlacement;
use crate::scene_create_kind::SceneCreateKind;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchyCommand {
    CreateSceneObject(SceneCreateKind),
    Cut,
    Copy,
    Paste,
    Duplicate,
    Delete,
    Rename,
}
#[derive(Clone, Debug)]
pub enum HierarchyAction {
    UiControlReference {
        context: HierarchyContext,
        key: String,
        target: HierarchyReferenceTarget,
        point: Option<Vec2>,
        operation: UiControlReferenceOperation,
    },
    #[allow(dead_code)]
    Select {
        kind: HierarchyKind,
        context: HierarchyContext,
        key: Option<String>,
    },
    SelectMany {
        kind: HierarchyKind,
        context: HierarchyContext,
        keys: Vec<String>,
        primary: Option<String>,
    },
    TreeDrop {
        kind: HierarchyKind,
        context: HierarchyContext,
        source: String,
        target: String,
        placement: HierarchyPlacement,
        #[allow(dead_code)]
        point: Vec2,
    },
    LocateCanvas {
        context: HierarchyContext,
        key: String,
        point: Vec2,
    },
    ContextCommand {
        kind: HierarchyKind,
        context: HierarchyContext,
        key: String,
        keys: Vec<String>,
        command: HierarchyCommand,
    },
    Rename {
        kind: HierarchyKind,
        context: HierarchyContext,
        key: String,
        name: String,
    },
    ToggleVisibility {
        kind: HierarchyKind,
        context: HierarchyContext,
        key: String,
    },
    Activate {
        kind: HierarchyKind,
        context: HierarchyContext,
        key: String,
    },
}
/// 多个层级控件共用的视图登记、待消费动作与取消标记。
#[derive(Default)]
struct Shared {
    views: Vec<(HierarchyKind, WidgetId, WidgetId, WidgetId)>,
    actions: Vec<HierarchyAction>,
    cancel_requested: bool,
}
/// 层级控件的共享协调句柄；克隆时共用动作队列，作者文档仍由 Host 提供。
#[derive(Clone, Default)]
pub struct HierarchyViews {
    shared: Rc<RefCell<Shared>>,
}

mod views_api;
mod widget;
mod widget_impl;

use widget::{
    Hierarchy, contains, node_by_key, rename_style, same_roots, same_selection, search_style,
};
#[cfg(test)]
use widget::same_icon;

#[cfg(test)]
mod tests;
