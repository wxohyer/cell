//! 保留式 TreeView 适配；领域修改由接入 ProjectSession 的控制器执行。
use crate::input_intent as editor_input;
use cell_project::ProjectRevision;
use db::{AssetId, ProjectId};
use eui::widgets::ScrollView;
use eui::{
    ContextMenu, DeclarativeError, EventContext, MenuItem, MenuItemId, Renderer, TextInput,
    TreeNode, TreeNodeIcon, TreeView, UiAction, UiActionKind, UiActionValue, UiEvent, UiEventPhase,
    Widget, WidgetDescriptor, WidgetFactoryRegistry, WidgetId,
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
impl HierarchyViews {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn has_pending_control_reference_actions(&self) -> bool {
        self.shared
            .borrow()
            .actions
            .iter()
            .any(|action| matches!(action, HierarchyAction::UiControlReference { .. }))
    }
    pub fn register_factories(
        &self,
        registry: &mut WidgetFactoryRegistry,
    ) -> Result<(), DeclarativeError> {
        for (tag, kind) in [
            ("SceneHierarchyTree", HierarchyKind::Scene),
            ("UiHierarchyTree", HierarchyKind::Ui),
            ("BlueprintHierarchyTree", HierarchyKind::Blueprint),
        ] {
            let shared = self.shared.clone();
            registry
                .register_composite_descriptor(WidgetDescriptor::custom(tag), move |_, _, _| {
                    Ok(Box::new(Hierarchy::new(kind, shared.clone())))
                })?;
            registry.register_layout_descriptor(
                tag,
                eui::WidgetLayoutDescriptor {
                    capability: eui::WidgetLayoutCapability::Slot,
                    ..Default::default()
                },
            )?;
        }
        Ok(())
    }
    pub fn tree_id(&self, kind: HierarchyKind) -> Option<WidgetId> {
        self.shared
            .borrow()
            .views
            .iter()
            .find(|(k, _, _, _)| *k == kind)
            .map(|(_, _, tree, _)| *tree)
    }
    /// 仅投影作者能力；目标 Command 仍校验同一完整身份。
    pub fn set_control_reference_target(
        &self,
        scene: &mut eui::UiScene,
        source: Option<HierarchyContext>,
        target: Option<HierarchyReferenceTarget>,
        capabilities: BTreeMap<String, (bool, bool)>,
    ) {
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(kind, ..)| *kind == HierarchyKind::Ui)
            .map(|(_, id, ..)| *id)
            .collect();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>() else {
                    return;
                };
                let target = (view.context == source && view.writable)
                    .then_some(target)
                    .flatten();
                let capabilities = if target.is_some() {
                    capabilities.clone()
                } else {
                    BTreeMap::new()
                };
                if view.control_reference_target != target
                    || view.control_reference_capabilities != capabilities
                {
                    view.cancel();
                    view.control_reference_target = target;
                    view.control_reference_capabilities = capabilities;
                    view.dirty = true;
                }
            });
        }
    }
    /// 外壳为精确文档提供的只读编辑能力提示。
    /// 此信息仅影响菜单，Project Command 仍逐次校验实际执行。
    pub fn set_duplicate_disabled_reasons(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        context: Option<HierarchyContext>,
        reasons: BTreeMap<String, String>,
    ) {
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(k, _, _, _)| *k == kind)
            .map(|(_, id, _, _)| *id)
            .collect();
        for id in ids {
            let changed = scene
                .with_widget(id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<Hierarchy>()
                        .is_some_and(|view| {
                            view.context == context && view.duplicate_disabled_reasons != reasons
                        })
                })
                .unwrap_or(false);
            if !changed {
                continue;
            }
            scene.with_widget_mut_preserving_structure(id, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>()
                    && view.context == context
                    && view.duplicate_disabled_reasons != reasons
                {
                    view.duplicate_disabled_reasons = reasons.clone();
                    if view.context_menu.is_visible() {
                        view.rebuild_context_menu(
                            view.paste_targets
                                .contains(view.context_key.as_deref().unwrap_or_default()),
                        );
                    }
                    view.dirty = true;
                }
            });
        }
    }
    /// 只有作者树是层级快捷键目标；重命名输入框与上下文菜单保留各自的键盘处理。
    pub fn focused_kind(&self, focused: Option<WidgetId>) -> Option<HierarchyKind> {
        let focused = focused?;
        self.shared
            .borrow()
            .views
            .iter()
            .find(|(_, root, tree, _)| *root == focused || *tree == focused)
            .map(|(kind, _, _, _)| *kind)
    }
    #[allow(dead_code)]
    pub fn widget(&self, kind: HierarchyKind) -> eui::WidgetRef {
        Box::new(Hierarchy::new(kind, self.shared.clone()))
    }
    #[allow(dead_code)]
    pub fn sync(
        &self,
        scene: &mut eui::UiScene,
        frame: HierarchyFrame,
        selected_key: Option<&str>,
    ) {
        let keys = selected_key
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        self.sync_selection(scene, frame, &keys, selected_key);
    }

    pub fn sync_selection(
        &self,
        scene: &mut eui::UiScene,
        frame: HierarchyFrame,
        selected_keys: &[String],
        primary: Option<&str>,
    ) {
        let HierarchyFrame {
            kind,
            context,
            roots,
            writable,
            paste_targets,
        } = frame;
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(k, _, _, _)| *k == kind)
            .map(|(_, id, _, _)| *id)
            .collect();
        for id in ids {
            let changed = scene
                .with_widget(id, |w| {
                    w.as_any().downcast_ref::<Hierarchy>().is_some_and(|v| {
                        v.context != context
                            || v.writable != writable
                            || v.paste_targets != paste_targets
                            || !same_roots(v.tree().roots(), &roots)
                            || !same_selection(v.tree(), selected_keys, primary)
                    })
                })
                .unwrap_or(false);
            if !changed {
                continue;
            }
            scene.with_widget_mut_preserving_structure(id, |w| {
                if let Some(view) = w.as_any_mut().downcast_mut::<Hierarchy>() {
                    view.sync_selection(
                        context,
                        &roots,
                        selected_keys,
                        primary,
                        writable,
                        paste_targets.clone(),
                    );
                }
            });
        }
    }

    /// 同步视图选择，不改变拓扑、滚动或展开状态，
    /// 也不为调用方自身的意图重复发出应用动作。
    pub fn set_selection(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        keys: &[String],
        primary: Option<&str>,
    ) {
        let roots = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(candidate, _, _, _)| *candidate == kind)
            .map(|(_, root, _, _)| *root)
            .collect::<Vec<_>>();
        for root in roots {
            scene.with_widget_mut_preserving_structure(root, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>()
                    && !same_selection(view.tree(), keys, primary)
                {
                    view.tree_mut().set_selected_keys(keys, primary);
                    view.dirty = true;
                }
            });
        }
    }

    #[allow(dead_code)]
    pub fn clear_selection(&self, scene: &mut eui::UiScene, kind: HierarchyKind) {
        self.set_selection(scene, kind, &[], None);
    }
    pub fn handle_action(&self, action: &UiAction, scene: &eui::UiScene) -> bool {
        if !matches!(
            action.kind,
            UiActionKind::SelectionChanged
                | UiActionKind::Activated
                | UiActionKind::Dismissed
                | UiActionKind::Submitted
        ) {
            return false;
        }
        if action.kind == UiActionKind::Submitted {
            let rename = self
                .shared
                .borrow()
                .views
                .iter()
                .find_map(|(kind, root, _, _)| {
                    scene
                        .with_widget(*root, |w| {
                            let view = w.as_any().downcast_ref::<Hierarchy>()?;
                            (view.rename_input.id() == action.source)
                                .then(|| {
                                    Some((*kind, view.rename_context?, view.rename_key.clone()?))
                                })
                                .flatten()
                        })
                        .flatten()
                });
            let Some((kind, context, key)) = rename else {
                return false;
            };
            let UiActionValue::Text(name) = &action.value else {
                return true;
            };
            self.shared
                .borrow_mut()
                .actions
                .push(HierarchyAction::Rename {
                    kind,
                    context,
                    key,
                    name: name.trim().into(),
                });
            return true;
        }
        let item = self
            .shared
            .borrow()
            .views
            .iter()
            .find(|(_, _, tree, menu)| *tree == action.source || *menu == action.source)
            .copied();
        let Some((kind, root, tree, menu)) = item else {
            return false;
        };
        if action.source == menu {
            let UiActionValue::Selection {
                key: Some(eui::UiSelectionKey::StableId(id)),
                ..
            } = &action.value
            else {
                return true;
            };
            let reference = scene
                .with_widget(root, |w| {
                    let view = w.as_any().downcast_ref::<Hierarchy>()?;
                    let context = view.context_menu_context?;
                    let key = view.context_key.clone()?;
                    let operation = *view.control_menu_items.get(id)?;
                    if !menu_item_enabled(view.context_menu.items(), *id) {
                        return None;
                    }
                    (view.context == Some(context)).then_some((
                        context,
                        key,
                        view.control_reference_target?,
                        operation,
                    ))
                })
                .flatten();
            if let Some((context, key, target, operation)) = reference {
                self.shared
                    .borrow_mut()
                    .actions
                    .push(HierarchyAction::UiControlReference {
                        context,
                        key,
                        target,
                        point: None,
                        operation,
                    });
                return true;
            }
            let Some(menu_context) = scene
                .with_widget(root, |w| {
                    let view = w.as_any().downcast_ref::<Hierarchy>()?;
                    let key = view.context_key.clone()?;
                    let context = view.context_menu_context?;
                    let command = *view.context_menu_items.get(id)?;
                    if !menu_item_enabled(view.context_menu.items(), *id) {
                        return None;
                    }
                    (view.context == Some(context)).then_some((
                        context,
                        key,
                        view.context_keys.clone(),
                        command,
                    ))
                })
                .flatten()
            else {
                return true;
            };
            self.shared
                .borrow_mut()
                .actions
                .push(HierarchyAction::ContextCommand {
                    kind,
                    context: menu_context.0,
                    key: menu_context.1,
                    keys: menu_context.2,
                    command: menu_context.3,
                });
            return true;
        }
        if action.source != tree {
            return true;
        }
        let (keys, primary) = match &action.value {
            UiActionValue::SelectionSet { keys, primary } => {
                let Some(keys) = keys
                    .iter()
                    .map(|key| match key {
                        eui::UiSelectionKey::Text(key) => Some(key.clone()),
                        _ => None,
                    })
                    .collect::<Option<Vec<_>>>()
                else {
                    return false;
                };
                let primary = match primary {
                    Some(eui::UiSelectionKey::Text(key)) => Some(key.clone()),
                    None => None,
                    _ => return false,
                };
                (keys, primary)
            }
            UiActionValue::Selection { key, .. } => {
                let primary = match key {
                    Some(eui::UiSelectionKey::Text(key)) => Some(key.clone()),
                    None => None,
                    _ => return false,
                };
                // 激活不能收缩已有多选集合；兼容或辅助功能入口的
                // SelectionChanged 动作仍表示单次替换选择。
                let keys = if action.kind == UiActionKind::Activated {
                    scene
                        .with_widget(tree, |widget| {
                            widget
                                .as_any()
                                .downcast_ref::<TreeView>()
                                .map(TreeView::selected_keys)
                        })
                        .flatten()
                        .unwrap_or_else(|| primary.iter().cloned().collect())
                } else {
                    primary.iter().cloned().collect()
                };
                (keys, primary)
            }
            _ => return false,
        };
        if let Some(Some(context)) = scene.with_widget(root, |w| {
            w.as_any().downcast_ref::<Hierarchy>().and_then(|v| {
                v.context.filter(|context| {
                    v.event_context.is_none_or(|input| input == *context)
                        && keys
                            .iter()
                            .all(|key| node_by_key(v.tree().roots(), key).is_some())
                        && primary.as_ref().is_none_or(|key| keys.contains(key))
                })
            })
        }) {
            self.shared
                .borrow_mut()
                .actions
                .push(HierarchyAction::SelectMany {
                    kind,
                    context,
                    keys,
                    primary,
                });
        }
        true
    }
    pub fn take_actions(&self) -> Vec<HierarchyAction> {
        std::mem::take(&mut self.shared.borrow_mut().actions)
    }
    pub fn set_cancel_requested(&self, requested: bool) {
        self.shared.borrow_mut().cancel_requested = requested;
    }
    pub fn cancel(&self, scene: &mut eui::UiScene) {
        let ids: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .map(|(_, id, _, _)| *id)
            .collect();
        self.shared.borrow_mut().actions.clear();
        for id in ids {
            scene.with_widget_mut_preserving_structure(id, |w| {
                if let Some(v) = w.as_any_mut().downcast_mut::<Hierarchy>() {
                    v.cancel();
                }
            });
        }
    }

    pub fn begin_rename(
        &self,
        scene: &mut eui::UiScene,
        kind: HierarchyKind,
        context: HierarchyContext,
        key: &str,
    ) -> bool {
        let root = self
            .shared
            .borrow()
            .views
            .iter()
            .find(|(candidate, _, _, _)| *candidate == kind)
            .map(|(_, root, _, _)| *root);
        let Some(root) = root else {
            return false;
        };
        let input = scene
            .with_widget_mut_preserving_structure(root, |widget| {
                let view = widget.as_any_mut().downcast_mut::<Hierarchy>()?;
                view.begin_rename(context, key)
            })
            .flatten();
        if let Some(input) = input {
            scene.request_focus(input);
            true
        } else {
            false
        }
    }

    pub fn finish_rename(&self, scene: &mut eui::UiScene, kind: HierarchyKind) {
        let roots: Vec<_> = self
            .shared
            .borrow()
            .views
            .iter()
            .filter(|(candidate, _, _, _)| *candidate == kind)
            .map(|(_, root, _, _)| *root)
            .collect();
        for root in roots {
            scene.with_widget_mut_preserving_structure(root, |widget| {
                if let Some(view) = widget.as_any_mut().downcast_mut::<Hierarchy>() {
                    view.cancel_rename();
                    view.dirty = true;
                }
            });
        }
    }
}
fn zero() -> Rect {
    Rect::from_min_max(Vec2::ZERO, Vec2::ZERO)
}
fn contains(rect: Rect, p: Vec2) -> bool {
    p.x >= rect.min.x && p.x <= rect.max.x && p.y >= rect.min.y && p.y <= rect.max.y
}
fn node_by_key<'a>(roots: &'a [TreeNode], key: &str) -> Option<&'a TreeNode> {
    for node in roots {
        if node.key == key {
            return Some(node);
        }
        if let Some(n) = node_by_key(&node.children, key) {
            return Some(n);
        }
    }
    None
}
fn collect_ancestor_keys(roots: &[TreeNode], key: &str, expanded: &mut Vec<String>) -> bool {
    for node in roots {
        if node.key == key {
            return true;
        }
        if collect_ancestor_keys(&node.children, key, expanded) {
            expanded.push(node.key.clone());
            return true;
        }
    }
    false
}
fn same_selection(tree: &TreeView, keys: &[String], primary: Option<&str>) -> bool {
    let selected = tree.selected_keys().into_iter().collect::<BTreeSet<_>>();
    let expected = keys
        .iter()
        .filter(|key| node_by_key(tree.roots(), key).is_some_and(|node| node.enabled))
        .cloned()
        .collect::<BTreeSet<_>>();
    selected == expected
        && if expected.is_empty() {
            tree.primary_key().is_none()
        } else {
            primary
                .filter(|key| expected.contains(*key))
                .is_none_or(|primary| tree.primary_key() == Some(primary))
        }
}
fn same_icon(a: &Option<TreeNodeIcon>, b: &Option<TreeNodeIcon>) -> bool {
    match (a, b) {
        (None, None) => true,
        (None, Some(_)) | (Some(_), None) => false,
        (Some(TreeNodeIcon::Ref(a)), Some(TreeNodeIcon::Ref(b))) => a == b,
        (Some(TreeNodeIcon::Glyph(a)), Some(TreeNodeIcon::Glyph(b))) => a == b,
        // 保留既有 SVG/Stroke 比较方式，包括浮点 Debug 语义；
        // 其他及未来变体继续使用相同回退逻辑。
        _ => format!("{:?}", a) == format!("{:?}", b),
    }
}
fn same_roots(a: &[TreeNode], b: &[TreeNode]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(a, b)| {
            a.key == b.key
                && a.label == b.label
                && a.secondary == b.secondary
                && a.badge == b.badge
                && a.tooltip == b.tooltip
                && a.enabled == b.enabled
                && same_icon(&a.icon, &b.icon)
                && same_roots(&a.children, &b.children)
        })
}
fn stable_ids(roots: &mut [TreeNode], ids: &mut BTreeMap<String, WidgetId>) {
    for n in roots {
        n.id = *ids.entry(n.key.clone()).or_insert_with(WidgetId::new_v4);
        stable_ids(&mut n.children, ids);
    }
}
/// 一次层级拖动的临时状态，冻结来源上下文并记录可选跨视图目标。
#[derive(Clone)]
struct Drag {
    context: HierarchyContext,
    key: String,
    start: Vec2,
    active: bool,
    reference_target: Option<HierarchyReferenceTarget>,
}
/// 当前拖放提示的节点、放置位置和命中区域，不代表已接受的移动。
#[derive(Clone)]
struct Target {
    key: String,
    placement: HierarchyPlacement,
    bounds: Rect,
}
/// 组合树、滚动、重命名和上下文菜单的保留式层级控件，仅向共享队列报告意图。
struct Hierarchy {
    id: WidgetId,
    kind: HierarchyKind,
    scroll: ScrollView,
    bounds: Rect,
    context: Option<HierarchyContext>,
    event_context: Option<HierarchyContext>,
    writable: bool,
    ids: BTreeMap<String, WidgetId>,
    shared: Rc<RefCell<Shared>>,
    context_menu: ContextMenu,
    context_menu_items: BTreeMap<MenuItemId, HierarchyCommand>,
    control_menu_items: BTreeMap<MenuItemId, UiControlReferenceOperation>,
    control_reference_target: Option<HierarchyReferenceTarget>,
    control_reference_capabilities: BTreeMap<String, (bool, bool)>,
    context_menu_context: Option<HierarchyContext>,
    context_key: Option<String>,
    context_keys: Vec<String>,
    drag: Option<Drag>,
    target: Option<Target>,
    release_pending: bool,
    pressed: bool,
    suppress_pointer: bool,
    paste_targets: std::collections::BTreeSet<String>,
    duplicate_disabled_reasons: BTreeMap<String, String>,
    rename_input: TextInput,
    rename_key: Option<String>,
    rename_context: Option<HierarchyContext>,
    rename_bounds: Rect,
    rename_focus_pending: bool,
    dirty: bool,
}

const UI_HIERARCHY_ROW_HEIGHT: f32 = 22.;
const UI_HIERARCHY_FONT_SIZE: f32 = 13.;

fn ui_rename_style(theme: &eui::Theme) -> eui::TextInputStyle {
    eui::TextInputStyle {
        font_size: UI_HIERARCHY_FONT_SIZE,
        min_size: Vec2::new(0., UI_HIERARCHY_ROW_HEIGHT - 2.),
        padding: Vec2::new(2., 0.),
        focus_ring_width: 0.,
        ..eui::TextInputStyle::from_theme(theme)
    }
}

impl Hierarchy {
    fn new(kind: HierarchyKind, shared: Rc<RefCell<Shared>>) -> Self {
        let compact = kind == HierarchyKind::Ui;
        let mut tree = TreeView::new();
        tree.set_multi_select(true);
        {
            let s = tree.style_mut();
            s.background = None;
            s.border_color = None;
            s.border_width = 0.;
            s.padding = Vec2::new(if compact { 12. } else { 6. }, 6.);
            s.row_spacing = 0.;
            s.secondary_font_size = 10.;
            if compact {
                s.row_height = UI_HIERARCHY_ROW_HEIGHT;
                s.font_size = UI_HIERARCHY_FONT_SIZE;
                s.indent = 8.;
                s.toggle_size = 16.;
                s.icon_size = 16.;
                s.icon_gap = 4.;
                s.compact_indicators = true;
            } else {
                s.row_height = 28.;
                s.font_size = 12.;
            }
        }
        let id = WidgetId::new_v4();
        let mut context_menu = ContextMenu::themed();
        context_menu.set_visible(false);
        let menu_id = context_menu.id();
        shared
            .borrow_mut()
            .views
            .push((kind, id, tree.id(), menu_id));
        let mut scroll = ScrollView::with_content(Box::new(tree));
        scroll.set_padding(Vec2::ZERO);
        scroll.set_allow_horizontal_scroll(false);
        let style = scroll.style_mut();
        style.background = None;
        style.border_color = None;
        style.border_width = 0.;
        style.shadow = None;
        if compact {
            // 滚动条使用行外的右侧留白，行背景保持对称。
            style.scrollbar.overlay = true;
        }
        Self {
            id,
            kind,
            scroll,
            bounds: zero(),
            context: None,
            event_context: None,
            writable: false,
            ids: BTreeMap::new(),
            shared,
            context_menu,
            context_menu_items: BTreeMap::new(),
            control_menu_items: BTreeMap::new(),
            control_reference_target: None,
            control_reference_capabilities: BTreeMap::new(),
            context_menu_context: None,
            context_key: None,
            context_keys: Vec::new(),
            drag: None,
            target: None,
            release_pending: false,
            pressed: false,
            suppress_pointer: false,
            paste_targets: std::collections::BTreeSet::new(),
            duplicate_disabled_reasons: BTreeMap::new(),
            rename_input: {
                let mut input = TextInput::new();
                if compact {
                    *input.style_mut() = ui_rename_style(&eui::Theme::default());
                }
                input.set_enabled(false);
                input
            },
            rename_key: None,
            rename_context: None,
            rename_bounds: zero(),
            rename_focus_pending: false,
            dirty: true,
        }
    }
    fn tree(&self) -> &TreeView {
        self.scroll
            .content()
            .unwrap()
            .as_any()
            .downcast_ref::<TreeView>()
            .unwrap()
    }
    fn tree_mut(&mut self) -> &mut TreeView {
        self.scroll
            .content_mut_preserving_layout()
            .unwrap()
            .as_any_mut()
            .downcast_mut::<TreeView>()
            .unwrap()
    }
    fn cancel(&mut self) {
        self.suppress_pointer |= self.pressed;
        // TreeView owns the press before the drag crosses its activation threshold.
        self.release_pending |= self.drag.take().is_some_and(|drag| drag.active);
        self.target = None;
        self.context_key = None;
        self.context_keys.clear();
        self.context_menu_context = None;
        self.context_menu.set_visible(false);
        self.cancel_rename();
        self.tree_mut().cancel_pointer_interaction();
        self.dirty = true;
    }
    fn release_cancelled_drag(&mut self, ctx: &mut EventContext<'_>) {
        if std::mem::take(&mut self.release_pending) {
            ctx.release_pointer();
        }
    }
    fn cancel_requested(&self, event: &UiEvent) -> bool {
        if self.shared.borrow().cancel_requested {
            return true;
        }
        #[cfg(test)]
        {
            matches!(
                event.kind,
                eui::UiEventKind::Key(eui::UiKeyEvent {
                    key: eui::UiKey::Escape,
                    ..
                })
            )
        }
        #[cfg(not(test))]
        {
            let _ = event;
            false
        }
    }
    #[allow(dead_code)]
    fn sync(
        &mut self,
        context: Option<HierarchyContext>,
        roots: &[TreeNode],
        selected: Option<&str>,
        writable: bool,
        paste_targets: std::collections::BTreeSet<String>,
    ) {
        let keys = selected.into_iter().map(str::to_owned).collect::<Vec<_>>();
        self.sync_selection(context, roots, &keys, selected, writable, paste_targets);
    }

    fn sync_selection(
        &mut self,
        context: Option<HierarchyContext>,
        roots: &[TreeNode],
        selected: &[String],
        primary: Option<&str>,
        writable: bool,
        paste_targets: BTreeSet<String>,
    ) {
        let same_document = self.context.is_none() && context.is_none()
            || matches!((self.context,context),(Some(a),Some(b)) if a.project==b.project&&a.asset==b.asset);
        if self.context != context || self.writable != writable {
            self.cancel();
        }
        if self.context != context {
            self.duplicate_disabled_reasons.clear();
        }
        let changed = !same_document || !same_roots(self.tree().roots(), roots);
        if changed {
            self.cancel();
            let mut state = self.tree().state();
            if self.kind == HierarchyKind::Ui
                && same_document
                && let Some(key) = primary
                && node_by_key(self.tree().roots(), key).is_none()
            {
                collect_ancestor_keys(roots, key, &mut state.expanded_keys);
            }
            if !same_document {
                self.ids.clear();
                self.scroll.set_scroll_offset(Vec2::ZERO);
            }
            let mut roots = roots.to_vec();
            stable_ids(&mut roots, &mut self.ids);
            self.tree_mut().set_roots(roots);
            if same_document {
                self.tree_mut().restore_state(&state);
            }
            self.scroll.invalidate_content_layout();
            self.dirty = true;
        }
        if !same_selection(self.tree(), selected, primary) {
            self.tree_mut().set_selected_keys(selected, primary);
            self.dirty = true;
        }
        self.context = context;
        self.writable = writable;
        self.paste_targets = paste_targets;
    }

    fn rebuild_context_menu(&mut self, show_paste: bool) {
        self.context_menu.clear_items();
        self.context_menu_items.clear();
        self.control_menu_items.clear();
        if self.kind == HierarchyKind::Scene {
            for group in SceneCreateKind::GROUPS {
                let children = group
                    .kinds
                    .iter()
                    .copied()
                    .map(|kind| {
                        let mut item = MenuItem::new(kind.menu_label())
                            .with_icon_ref(eui::IconRef::from_static(kind.icon()));
                        item.enabled = self.writable;
                        self.context_menu_items
                            .insert(item.id, HierarchyCommand::CreateSceneObject(kind));
                        item
                    })
                    .collect::<Vec<_>>();
                let mut parent = MenuItem::new(group.label)
                    .with_icon_ref(eui::IconRef::from_static(group.icon))
                    .with_children(children);
                parent.enabled = self.writable;
                self.context_menu.add_item(parent);
            }
            let mut camera = MenuItem::new(SceneCreateKind::Camera.menu_label())
                .with_icon_ref(eui::IconRef::from_static(SceneCreateKind::Camera.icon()));
            camera.enabled = self.writable;
            self.context_menu_items.insert(
                camera.id,
                HierarchyCommand::CreateSceneObject(SceneCreateKind::Camera),
            );
            self.context_menu.add_item(camera);
        }

        if self.kind == HierarchyKind::Ui
            && self.control_reference_target.is_some()
            && self.context_keys.len() == 1
            && let Some((value, text)) = self
                .context_key
                .as_ref()
                .and_then(|key| self.control_reference_capabilities.get(key))
                .copied()
        {
            for (label, operation, enabled) in [
                ("添加到蓝图", UiControlReferenceOperation::Reference, true),
                ("获取值", UiControlReferenceOperation::GetValue, value),
                ("获取文本", UiControlReferenceOperation::GetText, text),
            ] {
                let mut item = MenuItem::new(label);
                item.enabled = self.writable && enabled;
                let id = self.context_menu.add_item(item);
                self.control_menu_items.insert(id, operation);
            }
        }
        for (label, command) in [
            ("剪切", HierarchyCommand::Cut),
            ("复制", HierarchyCommand::Copy),
        ]
        .into_iter()
        .chain(show_paste.then_some(("粘贴", HierarchyCommand::Paste)))
        .chain([
            ("生成副本", HierarchyCommand::Duplicate),
            ("删除", HierarchyCommand::Delete),
            ("重命名", HierarchyCommand::Rename),
        ]) {
            let mut item = MenuItem::new(label);
            item.enabled = self.context.is_some()
                && !self.context_keys.is_empty()
                && (command == HierarchyCommand::Copy || self.writable);
            if command == HierarchyCommand::Duplicate
                && let Some(reason) = self
                    .context_keys
                    .iter()
                    .find_map(|key| self.duplicate_disabled_reasons.get(key))
            {
                item.enabled = false;
                item.label = format!("{label}（{reason}）");
            }
            let id = self.context_menu.add_item(item);
            self.context_menu_items.insert(id, command);
        }
    }

    fn begin_rename(&mut self, context: HierarchyContext, key: &str) -> Option<WidgetId> {
        if self.context != Some(context) || !self.writable {
            return None;
        }
        let label = node_by_key(self.tree().roots(), key)?.label.clone();
        self.rename_bounds = if self.kind == HierarchyKind::Ui {
            let slot = self.tree().label_bounds_for_key(key)?;
            if slot.width() <= 0. {
                return None;
            }
            self.tree_mut().set_inline_edit_key(Some(key));
            slot
        } else {
            let row = self.tree().row_bounds_for_key(key)?;
            let offset = self.scroll.scroll_offset();
            Rect::from_min_max(
                row.min - offset + Vec2::new(30., 2.),
                row.max - offset - Vec2::new(6., 2.),
            )
        };
        self.rename_input.set_text(label);
        self.rename_input.select_all();
        self.rename_input.set_enabled(true);
        self.rename_key = Some(key.into());
        self.layout_rename_input();
        self.rename_context = Some(context);
        self.rename_focus_pending = true;
        self.context_menu.set_visible(false);
        self.dirty = true;
        Some(self.rename_input.id())
    }

    fn rename_input_slot(&self) -> Rect {
        let offset = self.scroll.scroll_offset();
        Rect::from_min_max(
            self.rename_bounds.min - offset,
            self.rename_bounds.max - offset,
        )
    }

    fn rename_slot_changed(&self) -> bool {
        self.kind == HierarchyKind::Ui
            && self.rename_key.is_some()
            && self.rename_input.bounds() != self.rename_input_slot()
    }

    fn layout_rename_input(&mut self) {
        let Some(key) = &self.rename_key else {
            return;
        };
        if self.kind != HierarchyKind::Ui {
            self.rename_input
                .layout(self.rename_bounds.min, self.rename_bounds.size());
        } else if let Some(bounds) = self.tree().label_bounds_for_key(key) {
            self.rename_bounds = bounds;
            self.rename_input.arrange_in_slot(self.rename_input_slot());
        } else {
            self.cancel_rename();
        }
    }

    fn cancel_rename(&mut self) {
        if self.rename_key.is_some() && self.kind == HierarchyKind::Ui {
            self.tree_mut().set_inline_edit_key(None);
        }
        self.rename_key = None;
        self.rename_context = None;
        self.rename_focus_pending = false;
        self.rename_input.set_enabled(false);
        self.rename_input.set_text("");
        self.rename_input.layout(self.bounds.min, Vec2::ZERO);
    }
    fn tree_point(&self, point: Vec2) -> Vec2 {
        point + self.scroll.scroll_offset()
    }
    fn layout_context_menu(&mut self) {
        if self.context_menu.is_visible() && !self.context_menu.fit_to_viewport(self.bounds) {
            self.context_menu.set_visible(false);
            self.context_menu_context = None;
            self.context_keys.clear();
            self.context_key = None;
        }
    }
    fn target_at(&self, point: Vec2, source: &str) -> Option<Target> {
        if !contains(self.scroll.viewport_rect(), point) {
            return None;
        }
        let local = self.tree_point(point);
        let key = self.tree().key_at(local)?;
        // 领域控制器仍会重新校验拓扑；此处先排除明显的自身或循环放置提示。
        let source_node = node_by_key(self.tree().roots(), source)?;
        if key == source || node_by_key(&source_node.children, key).is_some() {
            return None;
        }
        let row = self.tree().row_bounds_for_key(key)?;
        let relative = (local.y - row.min.y) / row.height().max(1.);
        let placement = if relative < 0.25 {
            HierarchyPlacement::Before
        } else if relative > 0.75 {
            HierarchyPlacement::After
        } else {
            HierarchyPlacement::Inside
        };
        Some(Target {
            key: key.to_owned(),
            placement,
            bounds: Rect::from_min_max(
                row.min - self.scroll.scroll_offset(),
                row.max - self.scroll.scroll_offset(),
            ),
        })
    }

    fn emit_selection(&self, context: HierarchyContext) {
        self.shared
            .borrow_mut()
            .actions
            .push(HierarchyAction::SelectMany {
                kind: self.kind,
                context,
                keys: self.tree().selected_keys(),
                primary: self.tree().primary_key().map(str::to_owned),
            });
    }

    fn select_context_target(&mut self, context: HierarchyContext, key: &str) {
        if !self
            .tree()
            .selected_keys()
            .iter()
            .any(|selected| selected == key)
        {
            self.tree_mut().set_selected_keys(&[key.into()], Some(key));
            self.emit_selection(context);
            self.dirty = true;
        }
    }

    fn pointer(&mut self, ctx: &mut EventContext<'_>, pointer: editor_input::PointerIntent) {
        let point = pointer.position;
        use editor_input::PointerPhase;
        if pointer.button != eui::PointerButton::Primary
            || ctx.target() == self.context_menu.id()
            || (self.kind == HierarchyKind::Ui && ctx.target() == self.rename_input.id())
            || matches!(pointer.phase, PointerPhase::Enter | PointerPhase::Leave)
        {
            return;
        }
        if pointer.phase == PointerPhase::Begin {
            // A previous release may have been delivered outside this hierarchy.
            self.suppress_pointer = false;
            self.release_pending = false;
            if ctx.target() == self.scroll.id()
                && self.scroll.captures_pointer_before_children(point)
            {
                self.pressed = false;
                return;
            }
        } else if ctx.target() == self.id {
            self.release_cancelled_drag(ctx);
        }
        if self.suppress_pointer {
            if matches!(pointer.phase, PointerPhase::End | PointerPhase::Cancel) || !pointer.pressed
            {
                self.suppress_pointer = false;
                self.pressed = false;
            }
            ctx.stop_propagation();
            return;
        }
        match pointer.phase {
            editor_input::PointerPhase::Begin => self.pressed = true,
            editor_input::PointerPhase::End | editor_input::PointerPhase::Cancel => {
                self.pressed = false
            }
            _ => {}
        }
        match pointer.phase {
            editor_input::PointerPhase::Begin if pointer.button == eui::PointerButton::Primary => {
                if contains(self.scroll.viewport_rect(), point)
                    && self.tree().key_at(self.tree_point(point)).is_none()
                    && let Some(context) = self.context
                {
                    if !self.tree().selected_keys().is_empty() {
                        self.tree_mut().clear_selection();
                        self.emit_selection(context);
                        self.dirty = true;
                        ctx.request_paint();
                    }
                    ctx.request_focus_for(self.tree().id());
                    ctx.stop_propagation();
                    return;
                }
                if let Some(context) = self.context
                    && (self.writable || self.kind == HierarchyKind::Blueprint)
                    && contains(self.scroll.viewport_rect(), point)
                    && let Some(key) = self
                        .tree()
                        .key_at(self.tree_point(point))
                        .map(str::to_owned)
                {
                    let reference_target = self
                        .control_reference_target
                        .filter(|_| self.control_reference_capabilities.contains_key(&key));
                    self.drag = Some(Drag {
                        context,
                        key,
                        start: point,
                        active: false,
                        reference_target,
                    });
                }
            }
            editor_input::PointerPhase::Update => {
                let Some(mut drag) = self.drag.clone() else {
                    return;
                };
                if self.context != Some(drag.context) {
                    self.cancel();
                    self.release_cancelled_drag(ctx);
                    return;
                }
                if !drag.active && (point - drag.start).length_squared() > 16. {
                    drag.active = true;
                    self.tree_mut().cancel_pointer_interaction();
                    ctx.capture_pointer();
                    self.select_context_target(drag.context, &drag.key);
                }
                if drag.active {
                    self.target = if self.kind == HierarchyKind::Blueprint {
                        None
                    } else {
                        self.target_at(point, &drag.key)
                    };
                    self.dirty = true;
                    ctx.request_paint();
                    ctx.stop_propagation();
                }
                self.drag = Some(drag);
            }
            editor_input::PointerPhase::End => {
                let Some(drag) = self.drag.take() else {
                    return;
                };
                if drag.active {
                    if self.context == Some(drag.context) {
                        if self.kind == HierarchyKind::Blueprint {
                            self.shared
                                .borrow_mut()
                                .actions
                                .push(HierarchyAction::LocateCanvas {
                                    context: drag.context,
                                    key: drag.key,
                                    point,
                                });
                        } else if self.kind == HierarchyKind::Ui
                            && self.writable
                            && !contains(self.scroll.viewport_rect(), point)
                            && let Some(target) = drag
                                .reference_target
                                .filter(|target| contains(target.bounds, point))
                        {
                            self.shared.borrow_mut().actions.push(
                                HierarchyAction::UiControlReference {
                                    context: drag.context,
                                    key: drag.key,
                                    target,
                                    point: Some(point),
                                    operation: UiControlReferenceOperation::Reference,
                                },
                            );
                        } else if self.writable
                            && let Some(target) = self.target_at(point, &drag.key)
                        {
                            self.shared
                                .borrow_mut()
                                .actions
                                .push(HierarchyAction::TreeDrop {
                                    kind: self.kind,
                                    context: drag.context,
                                    source: drag.key,
                                    target: target.key,
                                    placement: target.placement,
                                    point,
                                });
                        }
                    }
                    self.tree_mut().cancel_pointer_interaction();
                    ctx.release_pointer();
                    ctx.stop_propagation();
                }
                self.target = None;
                self.dirty = true;
                ctx.request_paint();
            }
            editor_input::PointerPhase::Cancel => {
                self.cancel();
                self.release_cancelled_drag(ctx);
            }
            _ => {}
        }
    }
}
impl Drop for Hierarchy {
    fn drop(&mut self) {
        self.shared
            .borrow_mut()
            .views
            .retain(|(_, id, _, _)| *id != self.id);
    }
}
impl Widget for Hierarchy {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn preferred_size(&self) -> Vec2 {
        Vec2::new(250., 480.)
    }
    fn layout_support(&self) -> eui::layout::LayoutSupport {
        eui::layout::LayoutSupport::Slot
    }
    fn layout(&mut self, p: Vec2, size: Vec2) {
        self.arrange_in_slot(Rect::from_min_max(p, p + size));
    }
    fn arrange_in_slot(&mut self, r: Rect) {
        if self.bounds != r {
            self.cancel();
            self.bounds = r;
        }
        self.scroll.arrange_in_slot(r);
        self.layout_rename_input();
        self.layout_context_menu();
        self.dirty = true;
    }
    fn visit_children(&self, v: &mut dyn FnMut(&dyn Widget)) {
        v(&self.scroll);
        v(&self.context_menu);
        v(&self.rename_input);
    }
    fn visit_children_mut(&mut self, v: &mut dyn FnMut(&mut dyn Widget)) {
        v(&mut self.scroll);
        v(&mut self.context_menu);
        v(&mut self.rename_input);
    }
    fn hit_test_children_clip(&self) -> Option<Rect> {
        Some(self.bounds)
    }
    fn is_dirty(&self) -> bool {
        self.dirty || self.rename_slot_changed()
    }
    fn update_frame(&mut self, _: f32, _: eui::MotionTheme) -> eui::WidgetUpdate {
        // ScrollView 的实际偏移可在本帧输入后改变，名称编辑器需要随同更新。
        eui::WidgetUpdate {
            layout_requested: self.rename_slot_changed(),
            ..Default::default()
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn as_any(&self) -> &dyn std::any::Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
    fn apply_theme(&mut self, theme: &eui::Theme) {
        if self.kind == HierarchyKind::Ui {
            *self.rename_input.style_mut() = ui_rename_style(theme);
        }
    }
    fn render(&self, r: &mut Renderer) {
        self.scroll.render(r);
        if let Some(target) = &self.target {
            r.push_clip(self.scroll.viewport_rect());
            let blue = Color32::from_rgb(76, 151, 240);
            match target.placement {
                HierarchyPlacement::Inside => r.draw_rect(
                    target.bounds,
                    Some(Color32::from_rgba_unmultiplied(76, 151, 240, 35)),
                    Some(eui::StrokeStyle::new(blue, 1.)),
                ),
                side => {
                    let y = if side == HierarchyPlacement::Before {
                        target.bounds.min.y
                    } else {
                        target.bounds.max.y
                    };
                    r.draw_polyline(
                        &[
                            Vec2::new(target.bounds.min.x, y),
                            Vec2::new(target.bounds.max.x, y),
                        ],
                        eui::StrokeStyle::new(blue, 2.),
                        false,
                    );
                }
            }
            r.pop_clip();
        }
        if self.rename_key.is_some() {
            r.push_clip(self.scroll.viewport_rect());
            r.render_widget(&self.rename_input);
            r.pop_clip();
        }
    }
    fn handle_event(&mut self, ctx: &mut EventContext<'_>, event: &UiEvent) {
        if self.rename_focus_pending {
            self.rename_focus_pending = false;
            ctx.request_focus_for(self.rename_input.id());
        }
        if ctx.phase() == UiEventPhase::Capture
            && let Some(pointer) = editor_input::pointer(event)
            && pointer.phase == editor_input::PointerPhase::Begin
            && pointer.button == eui::PointerButton::Secondary
            && contains(self.scroll.viewport_rect(), pointer.position)
            && let Some(context) = self.context
        {
            let key = self
                .tree()
                .key_at(self.tree_point(pointer.position))
                .map(str::to_owned);
            if self.kind != HierarchyKind::Scene && key.is_none() {
                return;
            }
            if let Some(key) = &key {
                self.select_context_target(context, key);
            }
            self.context_menu_context = Some(context);
            self.context_keys = key
                .as_ref()
                .map_or_else(Vec::new, |_| self.tree().selected_keys());
            self.context_key = Some(key.unwrap_or_default());
            self.rebuild_context_menu(
                self.paste_targets
                    .contains(self.context_key.as_deref().unwrap()),
            );
            if !self.context_menu.open_at(pointer.position, self.bounds) {
                self.context_menu_context = None;
                self.context_keys.clear();
                self.context_key = None;
            }
            self.dirty = true;
            ctx.request_focus_for(self.tree().id());
            ctx.request_layout();
            ctx.request_paint();
        }
        if ctx.phase() == UiEventPhase::Bubble {
            return;
        }
        self.event_context = self.context;
        if let Some(pointer) = editor_input::pointer(event) {
            self.pointer(ctx, pointer);
        } else if (editor_input::is_key_event(event) && self.cancel_requested(event))
            || (editor_input::is_focus_out(event) && self.drag.as_ref().is_some_and(|d| d.active))
        {
            self.cancel();
            self.release_cancelled_drag(ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cell_id::IdGeneratorExt;
    fn context() -> HierarchyContext {
        HierarchyContext {
            subdocument: None,
            project: cell_id::SystemIdGenerator.generate(),
            asset: cell_id::SystemIdGenerator.generate(),
            project_revision: ProjectRevision::new(1),
            document_revision: 1,
        }
    }
    fn roots() -> Vec<TreeNode> {
        let mut a = TreeNode::new("A").with_key("a");
        a.children.push(TreeNode::new("Child").with_key("child"));
        vec![
            a,
            TreeNode::new("B").with_key("b"),
            TreeNode::new("C").with_key("c"),
        ]
    }
    #[test]
    fn borrowed_icon_comparison_matches_legacy_debug_equality() {
        use std::sync::Arc;

        const SVG: &str = r#"<svg viewBox="0 0 8 8"><path d="M0 0L8 8"/></svg>"#;
        const OTHER_SVG: &str = r#"<svg viewBox="0 0 8 8"><path d="M0 8L8 0"/></svg>"#;
        let first = TreeNodeIcon::Svg(Arc::new(SVG.parse().unwrap()));
        let equal = TreeNodeIcon::Svg(Arc::new(SVG.parse().unwrap()));
        let TreeNodeIcon::Svg(first_svg) = &first else {
            unreachable!()
        };
        let TreeNodeIcon::Svg(equal_svg) = &equal else {
            unreachable!()
        };
        assert!(!Arc::ptr_eq(first_svg, equal_svg));
        assert_eq!(format!("{first:?}"), format!("{equal:?}"));

        let mut icons = vec![
            None,
            Some(TreeNodeIcon::reference(eui::IconRef::from_static(
                "cell/widgets/label",
            ))),
            Some(TreeNodeIcon::reference(
                eui::IconRef::parse("cell/widgets/label").unwrap(),
            )),
            Some(TreeNodeIcon::reference(eui::IconRef::from_static(
                "cell/widgets/button",
            ))),
            Some(first.clone()),
            Some(equal.clone()),
            Some(TreeNodeIcon::Svg(Arc::new(OTHER_SVG.parse().unwrap()))),
            Some(TreeNodeIcon::SvgStroke {
                icon: Arc::clone(equal_svg),
                width: 1.0,
            }),
        ];
        for glyph in [
            "", "A", "中文", "🙂", "\n", "\\n", "\t\0", "\"\\", "é", "e\u{301}",
        ] {
            icons.push(Some(TreeNodeIcon::glyph(glyph)));
        }
        // 直接构造公开变体；svg_stroke() 会限制宽度，
        // 从而掩盖既有 NaN 和有符号零的比较用例。
        for width in [
            1.0,
            2.0,
            f32::NAN,
            f32::from_bits(0x7fc0_0001),
            0.0,
            -0.0,
            f32::INFINITY,
            f32::NEG_INFINITY,
        ] {
            icons.push(Some(TreeNodeIcon::SvgStroke {
                icon: Arc::clone(first_svg),
                width,
            }));
        }
        for a in &icons {
            for b in &icons {
                assert_eq!(
                    same_icon(a, b),
                    format!("{a:?}") == format!("{b:?}"),
                    "legacy comparison differs for {a:?} and {b:?}"
                );
            }
        }
    }
    #[test]
    fn blueprint_hierarchy_scroll_viewport_stays_in_slot_and_keeps_all_rows() {
        let views = HierarchyViews::new();
        let mut widget = Hierarchy::new(HierarchyKind::Blueprint, views.shared.clone());
        let context = context();
        let nodes: Vec<_> = (0..200)
            .map(|index| TreeNode::new("Print String").with_key(format!("node-{index}")))
            .collect();
        widget.sync(Some(context), &nodes, None, false, Default::default());
        let mut scene = eui::UiScene::new(widget);
        let widget = scene
            .root_mut()
            .as_any_mut()
            .downcast_mut::<Hierarchy>()
            .unwrap();

        // 这些分组内容槽有意小于首选高度；
        // 调整尺寸时不能让视口随行数继续增长。
        for slot in [
            Rect::from_min_max(Vec2::new(32., 96.), Vec2::new(272., 416.)),
            Rect::from_min_max(Vec2::new(32., 128.), Vec2::new(272., 272.)),
        ] {
            widget.scroll.set_scroll_offset(Vec2::ZERO);
            widget.arrange_in_slot(slot);
            let viewport = widget.scroll.viewport_rect();
            assert_eq!(widget.bounds(), slot);
            assert_eq!(widget.scroll.bounds(), slot);
            assert!(viewport.width() > 0. && viewport.height() > 0.);
            assert!(contains(slot, viewport.min) && contains(slot, viewport.max));
            assert!(same_roots(widget.tree().roots(), &nodes));
            assert_eq!(widget.tree().roots().len(), 200);
            let content_bounds = widget.tree().bounds();
            assert!(content_bounds.height() > viewport.height());
            let last = widget.tree().row_bounds_for_key("node-199").unwrap();
            assert!(last.max.y > viewport.max.y);

            widget
                .scroll
                .set_scroll_offset(Vec2::new(0., content_bounds.height()));
            let offset = widget.scroll.scroll_offset();
            assert!(offset.y > 0.);
            assert_eq!(widget.scroll.viewport_rect(), viewport);
            assert_eq!(widget.tree().bounds(), content_bounds);
            assert!(last.min.y - offset.y >= viewport.min.y);
            assert!(last.max.y - offset.y <= viewport.max.y);
            assert_eq!(widget.context, Some(context));
            assert!(views.take_actions().is_empty());
        }
    }
    #[test]
    fn ui_hierarchy_row_insets_stay_equal_when_the_scrollbar_appears() {
        let views = HierarchyViews::new();
        let mut widget = Hierarchy::new(HierarchyKind::Ui, views.shared.clone());
        let nodes: Vec<_> = (0..8)
            .map(|index| TreeNode::new("Button").with_key(format!("node-{index}")))
            .collect();
        widget.sync(
            Some(context()),
            &nodes,
            Some("node-0"),
            false,
            Default::default(),
        );

        let mut scene = eui::UiScene::new(widget);
        for (height, overflows) in [(320., false), (120., true)] {
            let size = Vec2::new(240., height);
            scene.update(size, Default::default());
            let widget = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
            assert_eq!(widget.tree().primary_key(), Some("node-0"));
            let row = widget.tree().row_bounds_for_key("node-0").unwrap();
            let scrollbar = &widget.scroll.style().scrollbar;
            let viewport = widget.scroll.viewport_rect();
            assert_eq!(row.min.x - widget.bounds().min.x, 12.);
            assert_eq!(widget.bounds().max.x - row.max.x, 12.);
            assert!(row.max.x < viewport.max.x - scrollbar.padding - scrollbar.thickness);
            assert_eq!(
                widget.tree().bounds().height() > viewport.height(),
                overflows
            );
        }

        let widget = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let viewport = widget.scroll.viewport_rect();
        let scrollbar = &widget.scroll.style().scrollbar;
        let thumb = Vec2::new(
            viewport.max.x - scrollbar.padding - scrollbar.thickness * 0.5,
            viewport.min.y + scrollbar.padding + 12.,
        );
        let end = thumb + Vec2::new(0., 60.);
        for (position, pressed, down, up) in [
            (thumb, false, false, false),
            (thumb, true, true, false),
            (end, true, false, false),
            (end, false, false, true),
        ] {
            scene.update(
                Vec2::new(240., 120.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed,
                        released: up,
                    }),
                    pointer_pressed: down,
                    ..Default::default()
                },
            );
        }
        let widget = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(widget.scroll.scroll_offset().y > 0.);
        assert_eq!(widget.tree().primary_key(), Some("node-0"));
    }
    fn fixture(kind: HierarchyKind) -> (HierarchyViews, eui::UiScene, HierarchyContext) {
        let views = HierarchyViews::new();
        let mut widget = Hierarchy::new(kind, views.shared.clone());
        let context = context();
        widget.sync(Some(context), &roots(), None, true, Default::default());
        let mut scene = eui::UiScene::new(widget);
        scene.update(Vec2::new(240., 280.), Default::default());
        (views, scene, context)
    }
    #[test]
    fn compact_ui_hierarchy_keeps_full_width_hits_and_aligned_label_slots() {
        let (views, mut scene, _) = fixture(HierarchyKind::Ui);
        let tree = scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree();
        let style = tree.style();
        assert_eq!(
            (
                style.font_size,
                style.indent,
                style.icon_size,
                style.icon_gap
            ),
            (13., 8., 16., 4.)
        );
        let parent = tree.row_bounds_for_key("a").unwrap();
        let child = tree.row_bounds_for_key("child").unwrap();
        assert_eq!(parent.height(), 22.);
        assert_eq!(child.min, Vec2::new(parent.min.x, parent.max.y));
        assert_eq!(child.max.x, parent.max.x);
        let parent_label = tree.label_bounds_for_key("a").unwrap();
        let child_label = tree.label_bounds_for_key("child").unwrap();
        assert_eq!(parent_label.min.x - parent.min.x, 20.);
        assert_eq!(child_label.min.x - parent_label.min.x, 8.);
        assert_eq!(
            tree.key_at(Vec2::new(child.max.x - 1., child.max.y - 1.)),
            Some("child")
        );

        let arrow = Vec2::new(parent.min.x + 8., parent.min.y + parent.height() * 0.5);
        pointer(&views, &mut scene, arrow, true, false);
        pointer(&views, &mut scene, arrow, false, true);
        let tree = scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree();
        assert!(tree.row_bounds_for_key("child").is_none());
    }

    #[test]
    fn selected_new_ui_child_reveals_its_path_after_insertion() {
        let (views, mut scene, context) = fixture(HierarchyKind::Ui);
        let tree = views.tree_id(HierarchyKind::Ui).unwrap();
        scene.with_widget_mut_preserving_structure(tree, |widget| {
            let tree = widget.as_any_mut().downcast_mut::<TreeView>().unwrap();
            tree.set_node_expanded(tree.roots()[0].id, false);
        });
        let mut updated = roots();
        updated[0].children[0].add_child(TreeNode::new("Button").with_key("new"));
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Ui,
                context: Some(context),
                roots: updated,
                writable: true,
                paste_targets: Default::default(),
            },
            Some("new"),
        );
        scene.update(Vec2::new(240., 280.), Default::default());
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert_eq!(view.tree().primary_key(), Some("new"));
        assert!(view.tree().row_bounds_for_key("new").is_some());
    }
    fn point(scene: &eui::UiScene, key: &str, fraction: f32) -> Vec2 {
        let w = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let r = w.tree().row_bounds_for_key(key).unwrap();
        Vec2::new(r.min.x + 80., r.min.y + r.height() * fraction) - w.scroll.scroll_offset()
    }
    fn pointer(
        views: &HierarchyViews,
        scene: &mut eui::UiScene,
        position: Vec2,
        down: bool,
        up: bool,
    ) {
        let frame = scene.update(
            Vec2::new(240., 280.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: !up,
                    released: up,
                }),
                pointer_pressed: down,
                ..Default::default()
            },
        );
        for action in frame.actions {
            views.handle_action(&action, scene);
        }
    }
    fn click_with_modifiers(
        views: &HierarchyViews,
        scene: &mut eui::UiScene,
        position: Vec2,
        modifiers: input::UiModifiers,
    ) {
        for released in [false, true] {
            let frame = scene.update(
                Vec2::new(240., 280.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed: !released,
                        released,
                    }),
                    pointer_pressed: !released,
                    modifiers,
                    ..Default::default()
                },
            );
            for action in frame.actions {
                views.handle_action(&action, scene);
            }
        }
    }

    fn open_menu(views: &HierarchyViews, scene: &mut eui::UiScene, key: &str) {
        let position = point(scene, key, 0.5);
        let frame = scene.update(
            Vec2::new(240., 280.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position,
                    pressed: true,
                    ..Default::default()
                }),
                secondary_pointer_pressed: true,
                ..Default::default()
            },
        );
        for action in frame.actions {
            views.handle_action(&action, scene);
        }
    }

    fn menu_action(scene: &eui::UiScene, command: HierarchyCommand) -> UiAction {
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let (id, _) = view
            .context_menu_items
            .iter()
            .find(|(_, candidate)| **candidate == command)
            .unwrap();
        UiAction::new(view.context_menu.id(), UiActionKind::Activated).with_value(
            UiActionValue::Selection {
                index: 0,
                key: Some(eui::UiSelectionKey::StableId(*id)),
            },
        )
    }

    #[test]
    fn unchanged_or_stale_duplicate_affordances_do_not_dirty_the_scene() {
        let (views, mut scene, context) = fixture(HierarchyKind::Scene);
        let size = Vec2::new(240., 280.);
        for _ in 0..8 {
            views.set_duplicate_disabled_reasons(
                &mut scene,
                HierarchyKind::Scene,
                Some(context),
                BTreeMap::new(),
            );
            let frame = scene.update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.mesh_changed);
        }
        let reasons = BTreeMap::from([("a".into(), "has a binding".into())]);
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(context),
            reasons.clone(),
        );
        scene.update(size, Default::default());
        for _ in 0..8 {
            views.set_duplicate_disabled_reasons(
                &mut scene,
                HierarchyKind::Scene,
                Some(context),
                reasons.clone(),
            );
            views.set_duplicate_disabled_reasons(
                &mut scene,
                HierarchyKind::Scene,
                Some(HierarchyContext {
                    document_revision: context.document_revision + 1,
                    ..context
                }),
                BTreeMap::new(),
            );
            let frame = scene.update(size, Default::default());
            assert_eq!(frame.timings.layout_passes, 0);
            assert!(!frame.mesh_changed);
        }
        assert_eq!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Hierarchy>()
                .unwrap()
                .duplicate_disabled_reasons,
            reasons
        );
    }

    #[test]
    fn changed_duplicate_affordances_refresh_the_open_menu_and_clear_back_to_enabled() {
        let (views, mut scene, context) = fixture(HierarchyKind::Scene);
        open_menu(&views, &mut scene, "a");
        let duplicate = |scene: &eui::UiScene| {
            let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
            let item = view
                .context_menu
                .items()
                .iter()
                .find(|item| item.label.starts_with("生成副本"))
                .unwrap();
            (item.enabled, item.label.clone())
        };
        assert_eq!(duplicate(&scene), (true, "生成副本".into()));
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(context),
            BTreeMap::from([("a".into(), "子树含场景逻辑绑定目标".into())]),
        );
        let (enabled, label) = duplicate(&scene);
        assert!(!enabled);
        assert!(label.contains("场景逻辑绑定目标"));
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(context),
            BTreeMap::new(),
        );
        assert_eq!(duplicate(&scene), (true, "生成副本".into()));
    }

    #[test]
    fn scene_duplicate_menu_displays_binding_reason_and_retires_old_document_affordance() {
        let (views, mut scene, context) = fixture(HierarchyKind::Scene);
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(context),
            BTreeMap::from([("a".into(), "子树含场景逻辑绑定目标".into())]),
        );
        open_menu(&views, &mut scene, "a");
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let duplicate = view
            .context_menu
            .items()
            .iter()
            .find(|item| item.label.starts_with("生成副本"))
            .unwrap();
        assert!(!duplicate.enabled);
        assert!(duplicate.label.contains("场景逻辑绑定目标"));
        views.set_duplicate_disabled_reasons(
            &mut scene,
            HierarchyKind::Scene,
            Some(HierarchyContext {
                document_revision: 99,
                ..context
            }),
            BTreeMap::new(),
        );
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(
            !view.duplicate_disabled_reasons.is_empty(),
            "stale source cannot clear current reasons"
        );
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Scene,
                context: Some(HierarchyContext {
                    document_revision: 2,
                    ..context
                }),
                roots: roots(),
                writable: true,
                paste_targets: Default::default(),
            },
            Some("a"),
        );
        open_menu(&views, &mut scene, "a");
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let duplicate = view
            .context_menu
            .items()
            .iter()
            .find(|item| item.label.starts_with("生成副本"))
            .unwrap();
        assert!(duplicate.enabled);
        assert_eq!(duplicate.label, "生成副本");
    }

    #[test]
    fn scene_hierarchy_submenu_routes_create_to_captured_parent() {
        let (views, mut scene, context) = fixture(HierarchyKind::Scene);
        open_menu(&views, &mut scene, "a");
        let action = menu_action(
            &scene,
            HierarchyCommand::CreateSceneObject(SceneCreateKind::Spot),
        );
        assert!(views.handle_action(&action, &scene));
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::ContextCommand {
                context: captured,
                key,
                command: HierarchyCommand::CreateSceneObject(SceneCreateKind::Spot),
                ..
            } if *captured == context && key == "a"
        )));
    }
    #[test]
    fn scene_hierarchy_blank_context_creates_at_root_without_a_stale_parent() {
        let (views, mut scene, context) = fixture(HierarchyKind::Scene);
        let frame = scene.update(
            Vec2::new(240., 280.),
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(80., 260.),
                    pressed: true,
                    ..Default::default()
                }),
                secondary_pointer_pressed: true,
                ..Default::default()
            },
        );
        for action in frame.actions {
            views.handle_action(&action, &scene);
        }
        let action = menu_action(
            &scene,
            HierarchyCommand::CreateSceneObject(SceneCreateKind::Camera),
        );
        assert!(views.handle_action(&action, &scene));
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::ContextCommand {
                context: captured,
                key,
                keys,
                command: HierarchyCommand::CreateSceneObject(SceneCreateKind::Camera),
                ..
            } if *captured == context && key.is_empty() && keys.is_empty()
        )));
    }

    #[test]
    fn modifiers_select_full_set_and_blank_click_clears_the_author_tree() {
        for kind in [
            HierarchyKind::Scene,
            HierarchyKind::Ui,
            HierarchyKind::Blueprint,
        ] {
            let (views, mut scene, context) = fixture(kind);
            let b = point(&scene, "b", 0.5);
            click_with_modifiers(&views, &mut scene, b, Default::default());
            let child = point(&scene, "child", 0.5);
            click_with_modifiers(
                &views,
                &mut scene,
                child,
                input::UiModifiers {
                    command: true,
                    ..Default::default()
                },
            );
            assert!(views.take_actions().iter().any(|action| matches!(
                action,
                HierarchyAction::SelectMany { keys, primary: Some(primary), context: captured, .. }
                    if keys == &["child", "b"] && primary == "child" && *captured == context
            )));
            let c = point(&scene, "c", 0.5);
            click_with_modifiers(
                &views,
                &mut scene,
                c,
                input::UiModifiers {
                    shift: true,
                    ..Default::default()
                },
            );
            assert!(views.take_actions().iter().any(|action| matches!(
                action,
                HierarchyAction::SelectMany { keys, primary: Some(primary), .. }
                    if keys == &["child", "b", "c"] && primary == "c"
            )));
            click_with_modifiers(
                &views,
                &mut scene,
                Vec2::new(120., 240.),
                Default::default(),
            );
            assert_eq!(views.focused_kind(scene.focused_widget()), Some(kind));
            assert!(views.take_actions().iter().any(|action| matches!(
                action,
                HierarchyAction::SelectMany { keys, primary: None, .. } if keys.is_empty()
            )));
        }
    }

    #[test]
    fn multi_selection_sync_preserves_expansion_and_does_not_add_layout_work() {
        let (views, mut scene, context) = fixture(HierarchyKind::Ui);
        let keys = vec!["child".into(), "b".into()];
        views.sync_selection(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Ui,
                context: Some(context),
                roots: roots(),
                writable: true,
                paste_targets: Default::default(),
            },
            &keys,
            Some("b"),
        );
        let tree_id = views.tree_id(HierarchyKind::Ui).unwrap();
        scene.with_widget_mut_preserving_structure(tree_id, |widget| {
            let tree = widget.as_any_mut().downcast_mut::<TreeView>().unwrap();
            let a = node_by_key(tree.roots(), "a").unwrap().id;
            tree.set_node_expanded(a, false);
        });
        scene.update(Vec2::new(240., 280.), Default::default());
        views.sync_selection(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Ui,
                context: Some(context),
                roots: roots(),
                writable: true,
                paste_targets: Default::default(),
            },
            &keys,
            Some("b"),
        );
        let frame = scene.update(Vec2::new(240., 280.), Default::default());
        assert_eq!(frame.timings.layout_passes, 0);
        let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert_eq!(view.tree().selected_keys(), keys);
        assert_eq!(view.tree().primary_key(), Some("b"));
        assert!(!view.tree().roots()[0].expanded);
        assert!(views.take_actions().is_empty());
    }

    #[test]
    fn icon_sync_keeps_ids_selection_and_collapsed_state() {
        for kind in [
            HierarchyKind::Scene,
            HierarchyKind::Ui,
            HierarchyKind::Blueprint,
        ] {
            let (views, mut scene, context) = fixture(kind);
            let selected = vec!["child".into(), "b".into()];
            let project = |icon| {
                let mut projected = roots();
                projected[0].icon = Some(icon);
                projected
            };
            let sync = |scene: &mut eui::UiScene, projected| {
                views.sync_selection(
                    scene,
                    HierarchyFrame {
                        kind,
                        context: Some(context),
                        roots: projected,
                        writable: true,
                        paste_targets: Default::default(),
                    },
                    &selected,
                    Some("b"),
                );
            };
            sync(
                &mut scene,
                project(TreeNodeIcon::reference(eui::IconRef::from_static(
                    "cell/widgets/label",
                ))),
            );
            let tree_id = views.tree_id(kind).unwrap();
            scene.with_widget_mut_preserving_structure(tree_id, |widget| {
                let tree = widget.as_any_mut().downcast_mut::<TreeView>().unwrap();
                let a = node_by_key(tree.roots(), "a").unwrap().id;
                tree.set_node_expanded(a, false);
            });
            scene.update(Vec2::new(240., 280.), Default::default());
            let ids = |scene: &eui::UiScene| {
                let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
                ["a", "child", "b", "c"]
                    .map(|key| node_by_key(view.tree().roots(), key).unwrap().id)
            };
            let original_ids = ids(&scene);
            for (icon, changed) in [
                (
                    TreeNodeIcon::reference(eui::IconRef::parse("cell/widgets/label").unwrap()),
                    false,
                ),
                (
                    TreeNodeIcon::reference(eui::IconRef::from_static("cell/widgets/button")),
                    true,
                ),
                (TreeNodeIcon::glyph("◆"), true),
            ] {
                let projected = project(icon);
                sync(&mut scene, projected.clone());
                let frame = scene.update(Vec2::new(240., 280.), Default::default());
                if !changed {
                    assert_eq!(frame.timings.layout_passes, 0);
                }
                let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
                assert_eq!(view.tree().id(), tree_id);
                assert_eq!(ids(&scene), original_ids);
                assert_eq!(view.tree().selected_keys(), selected);
                assert_eq!(view.tree().primary_key(), Some("b"));
                assert!(!view.tree().roots()[0].expanded);
                assert_eq!(
                    format!("{:?}", view.tree().roots()[0].icon),
                    format!("{:?}", projected[0].icon)
                );
                assert!(views.take_actions().is_empty());
                sync(&mut scene, projected);
                let stable = scene.update(Vec2::new(240., 280.), Default::default());
                assert_eq!(stable.timings.layout_passes, 0);
                assert_eq!(ids(&scene), original_ids);
                assert!(views.take_actions().is_empty());
            }
        }
    }

    #[test]
    fn context_menu_captures_full_selected_group_and_revision() {
        let (views, mut scene, context) = fixture(HierarchyKind::Blueprint);
        views.set_selection(
            &mut scene,
            HierarchyKind::Blueprint,
            &["b".into(), "c".into()],
            Some("b"),
        );
        open_menu(&views, &mut scene, "c");
        let action = menu_action(&scene, HierarchyCommand::Duplicate);
        let tree_id = views.tree_id(HierarchyKind::Blueprint).unwrap();
        scene.with_widget_mut_preserving_structure(tree_id, |widget| {
            widget
                .as_any_mut()
                .downcast_mut::<TreeView>()
                .unwrap()
                .set_selected_keys(&["a".into()], Some("a"));
        });
        views.handle_action(&action, &scene);
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::ContextCommand { context: captured, key, keys, command: HierarchyCommand::Duplicate, .. }
                if *captured == context && key == "c" && keys == &["b", "c"]
        )));
        let mut next = context;
        next.document_revision += 1;
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Blueprint,
                context: Some(next),
                roots: roots(),
                writable: true,
                paste_targets: Default::default(),
            },
            Some("a"),
        );
        views.handle_action(&action, &scene);
        assert!(views.take_actions().is_empty());
    }

    #[test]
    fn readonly_menu_keeps_copy_and_rejects_modifying_actions_for_every_domain() {
        for kind in [
            HierarchyKind::Scene,
            HierarchyKind::Ui,
            HierarchyKind::Blueprint,
        ] {
            let (views, mut scene, context) = fixture(kind);
            views.sync(
                &mut scene,
                HierarchyFrame {
                    kind,
                    context: Some(context),
                    roots: roots(),
                    writable: false,
                    paste_targets: ["b".into()].into_iter().collect(),
                },
                Some("b"),
            );
            open_menu(&views, &mut scene, "b");
            let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
            assert!(
                view.context_menu
                    .items()
                    .iter()
                    .any(|item| item.label == "粘贴")
            );
            assert_eq!(
                view.context_menu
                    .items()
                    .iter()
                    .filter(|item| item.enabled)
                    .map(|item| item.label.as_str())
                    .collect::<Vec<_>>(),
                ["复制"]
            );
            views.take_actions();
            for command in [
                HierarchyCommand::Cut,
                HierarchyCommand::Paste,
                HierarchyCommand::Duplicate,
                HierarchyCommand::Delete,
                HierarchyCommand::Rename,
            ] {
                views.handle_action(&menu_action(&scene, command), &scene);
            }
            assert!(views.take_actions().is_empty());
            views.handle_action(&menu_action(&scene, HierarchyCommand::Copy), &scene);
            assert!(matches!(
                views.take_actions().as_slice(),
                [HierarchyAction::ContextCommand {
                    command: HierarchyCommand::Copy,
                    ..
                }]
            ));
        }
    }

    #[test]
    fn rename_input_is_not_an_author_hierarchy_shortcut_target() {
        let (views, mut scene, context) = fixture(HierarchyKind::Scene);
        scene.request_focus(views.tree_id(HierarchyKind::Scene).unwrap());
        scene.update(Vec2::new(240., 280.), Default::default());
        assert_eq!(
            views.focused_kind(scene.focused_widget()),
            Some(HierarchyKind::Scene)
        );
        assert!(views.begin_rename(&mut scene, HierarchyKind::Scene, context, "b"));
        scene.update(Vec2::new(240., 280.), Default::default());
        assert_eq!(views.focused_kind(scene.focused_widget()), None);
    }
    #[test]
    fn rendered_hierarchies_do_not_relayout_on_unrelated_pointer_motion() {
        fn assert_clean(widget: &dyn Widget) {
            assert_eq!(
                widget.invalidation(),
                eui::WidgetInvalidation::Clean,
                "{} retained invalidation after rendering",
                widget.type_name()
            );
            widget.visit_children(&mut assert_clean);
        }
        for kind in [
            HierarchyKind::Scene,
            HierarchyKind::Ui,
            HierarchyKind::Blueprint,
        ] {
            let (_, mut scene, _) = fixture(kind);
            assert_clean(scene.root());
            for step in 0..12 {
                let frame = scene.update(
                    Vec2::new(240., 280.),
                    eui::UiInput {
                        pointer: Some(eui::PointerState {
                            position: Vec2::new(260. + step as f32, 300.),
                            pressed: false,
                            released: false,
                        }),
                        ..Default::default()
                    },
                );
                assert_eq!(
                    frame.timings.layout_passes, 0,
                    "{kind:?} must not relayout while another canvas moves"
                );
                assert_clean(scene.root());
            }
        }
    }

    #[test]
    fn secondary_click_opens_context_menu_and_routes_command_to_target_key() {
        let (views, mut scene, _context) = fixture(HierarchyKind::Ui);
        open_menu(&views, &mut scene, "b");
        let menu_position = {
            let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
            let index = view
                .context_menu
                .items()
                .iter()
                .position(|item| view.context_menu_items[&item.id] == HierarchyCommand::Delete)
                .unwrap();
            view.context_menu.item_bounds(index).unwrap().min + Vec2::new(12., 12.)
        };
        pointer(&views, &mut scene, menu_position, true, false);
        pointer(&views, &mut scene, menu_position, false, true);
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::ContextCommand {
                key,
                command: HierarchyCommand::Delete,
                ..
            } if key == "b"
        )));
    }

    #[test]
    fn context_menu_shows_paste_only_for_eligible_ui_target() {
        let (views, mut scene, context) = fixture(HierarchyKind::Ui);
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Ui,
                context: Some(context),
                roots: roots(),
                writable: true,
                paste_targets: ["b".to_owned()].into_iter().collect(),
            },
            None,
        );
        let open = |scene: &mut eui::UiScene, key: &str| {
            let position = point(scene, key, 0.5);
            scene.update(
                Vec2::new(240., 280.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed: true,
                        ..Default::default()
                    }),
                    secondary_pointer_pressed: true,
                    ..Default::default()
                },
            );
            scene
                .root()
                .as_any()
                .downcast_ref::<Hierarchy>()
                .unwrap()
                .context_menu
                .items()
                .iter()
                .map(|item| item.label.clone())
                .collect::<Vec<_>>()
        };
        assert!(open(&mut scene, "b").contains(&"粘贴".into()));
        assert!(!open(&mut scene, "a").contains(&"粘贴".into()));
    }

    #[test]
    fn rename_uses_current_label_and_submits_the_edited_value() {
        let (views, mut scene, context) = fixture(HierarchyKind::Blueprint);
        assert!(views.begin_rename(&mut scene, HierarchyKind::Blueprint, context, "b"));
        scene.update(Vec2::new(240., 280.), Default::default());
        let input = scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .rename_input
            .id();
        assert_eq!(scene.focused_widget(), Some(input));
        let action = UiAction::new(input, UiActionKind::Submitted)
            .with_value(UiActionValue::Text("Renamed".into()));
        assert!(views.handle_action(&action, &scene));
        assert!(views.take_actions().iter().any(|action| matches!(
            action,
            HierarchyAction::Rename { key, name, .. } if key == "b" && name == "Renamed"
        )));
    }

    #[test]
    fn compact_ui_rename_uses_the_scrolled_name_slot_and_accepts_real_input() {
        let views = HierarchyViews::new();
        let context = context();
        let mut hierarchy = Hierarchy::new(HierarchyKind::Ui, views.shared.clone());
        let mut root = TreeNode::new("Panel").with_key("root");
        for index in 0..20 {
            root.add_child(
                TreeNode::new("Button")
                    .with_key(format!("child-{index}"))
                    .with_secondary("Button"),
            );
        }
        hierarchy.sync(
            Some(context),
            &[root],
            Some("child-3"),
            true,
            Default::default(),
        );
        let mut scene = eui::UiScene::new(hierarchy);
        let size = Vec2::new(240., 280.);
        scene.update(size, Default::default());
        scene.with_widget_mut_preserving_structure(scene.root().id(), |widget| {
            let hierarchy = widget.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
            hierarchy.scroll.set_scroll_offset(Vec2::new(0., 22.));
        });
        assert!(views.begin_rename(&mut scene, HierarchyKind::Ui, context, "child-3"));
        scene.update(size, Default::default());
        let hierarchy = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let label = hierarchy.tree().label_bounds_for_key("child-3").unwrap();
        assert_eq!(
            hierarchy.rename_input.bounds(),
            Rect::from_min_max(
                label.min - Vec2::new(0., 22.),
                label.max - Vec2::new(0., 22.)
            )
        );
        assert_eq!(hierarchy.rename_input.bounds().height(), 20.);
        assert_eq!(hierarchy.rename_input.style().font_size, 13.);

        scene.update(
            size,
            eui::UiInput {
                pointer: Some(eui::PointerState {
                    position: Vec2::new(210., 140.),
                    ..Default::default()
                }),
                scroll_delta: Vec2::new(0., 22.),
                ..Default::default()
            },
        );
        let hierarchy = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        let offset = hierarchy.scroll.scroll_offset();
        assert_eq!(offset.y, 44.);
        let bounds = hierarchy.rename_input.bounds();
        assert_eq!(
            bounds,
            Rect::from_min_max(label.min - offset, label.max - offset)
        );
        assert_eq!(scene.focused_widget(), Some(hierarchy.rename_input.id()));
        let idle = scene.update(size, Default::default());
        assert_eq!(idle.timings.layout_passes, 0);
        let start = bounds.min + Vec2::new(4., 10.);
        let end = start + Vec2::new(30., 0.);
        pointer(&views, &mut scene, start, true, false);
        pointer(&views, &mut scene, end, false, false);
        pointer(&views, &mut scene, end, false, true);
        assert!(views.take_actions().is_empty());

        for edit in [
            eui::TextEditState {
                select_all: true,
                ..Default::default()
            },
            eui::TextEditState {
                insert: Some("Renamed".into()),
                ..Default::default()
            },
            eui::TextEditState {
                submit: true,
                ..Default::default()
            },
        ] {
            let frame = scene.update(
                size,
                eui::UiInput {
                    text_edit: Some(edit),
                    ..Default::default()
                },
            );
            for action in frame.actions {
                views.handle_action(&action, &scene);
            }
        }
        assert!(
            matches!(views.take_actions().as_slice(), [HierarchyAction::Rename { key, name, .. }]
            if key == "child-3" && name == "Renamed")
        );
        let hierarchy = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert_eq!(
            node_by_key(hierarchy.tree().roots(), "child-3")
                .unwrap()
                .label,
            "Button"
        );
    }

    #[test]
    fn real_tree_selection_and_expansion_survive_same_snapshot_sync() {
        let (views, mut scene, context) = fixture(HierarchyKind::Ui);
        let tree_id = scene
            .root()
            .as_any()
            .downcast_ref::<Hierarchy>()
            .unwrap()
            .tree()
            .id();
        let p = point(&scene, "b", 0.5);
        pointer(&views, &mut scene, p, true, false);
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Ui,
                context: Some(context),
                roots: roots(),
                writable: true,
                paste_targets: Default::default(),
            },
            None,
        );
        pointer(&views, &mut scene, p, false, true);
        assert!(
            views
                .take_actions()
                .iter()
                .any(|a| matches!(a,HierarchyAction::SelectMany{primary:Some(key),..}if key=="b"))
        );
        let root = scene.root().id();
        scene.with_widget_mut_preserving_structure(root, |w| {
            let w = w.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
            let a = node_by_key(w.tree().roots(), "a").unwrap().id;
            w.tree_mut().set_node_expanded(a, false);
        });
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Ui,
                context: Some(context),
                roots: roots(),
                writable: true,
                paste_targets: Default::default(),
            },
            Some("b"),
        );
        let w = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert_eq!(w.tree().id(), tree_id);
        assert!(!node_by_key(w.tree().roots(), "a").unwrap().expanded);
        assert_eq!(w.tree().state().selected_key.as_deref(), Some("b"));
    }
    #[test]
    fn only_an_active_hierarchy_drag_releases_capture_after_relayout() {
        let (views, mut scene, _) = fixture(HierarchyKind::Scene);
        let start = point(&scene, "b", 0.5);
        let target = point(&scene, "a", 0.5);
        let id = scene.root().id();
        let resize = |scene: &mut eui::UiScene| {
            scene.with_widget_mut_preserving_structure(id, |widget| {
                let view = widget.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
                let mut bounds = view.bounds;
                bounds.max.x -= 1.;
                view.arrange_in_slot(bounds);
            });
        };
        let pending = |scene: &eui::UiScene| {
            scene
                .root()
                .as_any()
                .downcast_ref::<Hierarchy>()
                .unwrap()
                .release_pending
        };
        resize(&mut scene);
        assert!(!pending(&scene));
        pointer(&views, &mut scene, start, true, false);
        resize(&mut scene);
        // Before passing the threshold, TreeView still owns the press.
        assert!(!pending(&scene));
        pointer(&views, &mut scene, start, false, true);
        pointer(&views, &mut scene, start, true, false);
        pointer(&views, &mut scene, target, false, false);
        assert!(
            scene
                .root()
                .as_any()
                .downcast_ref::<Hierarchy>()
                .unwrap()
                .drag
                .as_ref()
                .is_some_and(|drag| drag.active)
        );
        resize(&mut scene);
        assert!(pending(&scene));
        scene.with_widget_mut_preserving_structure(id, |widget| {
            let view = widget.as_any_mut().downcast_mut::<Hierarchy>().unwrap();
            let tree = view.tree().id();
            let path = [id, tree];
            let event = UiEvent {
                target: tree,
                kind: eui::UiEventKind::Pointer(eui::PointerEvent {
                    kind: eui::PointerEventKind::Enter,
                    button: eui::PointerButton::Primary,
                    position: target,
                    pressed: true,
                    modifiers: Default::default(),
                }),
            };
            let mut ctx = EventContext::new(UiEventPhase::Capture, tree, id, &path);
            view.handle_event(&mut ctx, &event);
            assert!(!ctx.is_propagation_stopped());
        });
        assert!(pending(&scene));
        pointer(&views, &mut scene, target, false, true);
        assert!(!pending(&scene));
        assert!(
            views
                .take_actions()
                .iter()
                .all(|action| !matches!(action, HierarchyAction::TreeDrop { .. }))
        );
    }

    #[test]
    fn tree_drag_emits_exact_placement_with_frozen_context() {
        for kind in [HierarchyKind::Scene, HierarchyKind::Ui] {
            for (fraction, expected) in [
                (0.1, HierarchyPlacement::Before),
                (0.5, HierarchyPlacement::Inside),
                (0.9, HierarchyPlacement::After),
            ] {
                let (views, mut scene, context) = fixture(kind);
                let start = point(&scene, "b", 0.5);
                let target = point(&scene, "a", fraction);
                pointer(&views, &mut scene, start, true, false);
                pointer(&views, &mut scene, target, false, false);
                assert!(
                    scene
                        .root()
                        .as_any()
                        .downcast_ref::<Hierarchy>()
                        .unwrap()
                        .target
                        .is_some()
                );
                pointer(&views, &mut scene, target, false, true);
                assert!(views.take_actions().iter().any(|a|matches!(a,HierarchyAction::TreeDrop{source,target,placement,context:c,..}if source=="b"&&target=="a"&&*placement==expected&&*c==context)));
            }
        }
    }
    #[test]
    fn blueprint_drag_locates_existing_key_without_reparenting() {
        let (views, mut scene, context) = fixture(HierarchyKind::Blueprint);
        let start = point(&scene, "b", 0.5);
        let target = Vec2::new(500., 100.);
        pointer(&views, &mut scene, start, true, false);
        pointer(&views, &mut scene, target, false, false);
        pointer(&views, &mut scene, target, false, true);
        let actions = views.take_actions();
        assert!(actions.iter().any(|a|matches!(a,HierarchyAction::LocateCanvas{context:c,key,point}if *c==context&&key=="b"&&*point==target)));
        assert!(
            !actions
                .iter()
                .any(|a| matches!(a, HierarchyAction::TreeDrop { .. }))
        );
        assert!(same_roots(
            scene
                .root()
                .as_any()
                .downcast_ref::<Hierarchy>()
                .unwrap()
                .tree()
                .roots(),
            &roots()
        ));
    }
    #[test]
    fn context_switch_and_readonly_cancel_tree_mutation_drag() {
        let (views, mut scene, mut context) = fixture(HierarchyKind::Ui);
        let start = point(&scene, "b", 0.5);
        let target = point(&scene, "a", 0.5);
        pointer(&views, &mut scene, start, true, false);
        pointer(&views, &mut scene, target, false, false);
        views.take_actions();
        context.document_revision += 1;
        views.sync(
            &mut scene,
            HierarchyFrame {
                kind: HierarchyKind::Ui,
                context: Some(context),
                roots: roots(),
                writable: false,
                paste_targets: Default::default(),
            },
            Some("b"),
        );
        pointer(&views, &mut scene, target, false, true);
        assert!(views.take_actions().iter().all(|a| !matches!(
            a,
            HierarchyAction::TreeDrop { .. } | HierarchyAction::LocateCanvas { .. }
        )));
        pointer(&views, &mut scene, start, true, false);
        pointer(&views, &mut scene, target, false, false);
        pointer(&views, &mut scene, target, false, true);
        assert!(
            views
                .take_actions()
                .iter()
                .all(|a| !matches!(a, HierarchyAction::TreeDrop { .. }))
        );
    }
    #[test]
    fn descendant_cannot_be_drop_target_for_its_ancestor() {
        let (_views, scene, _) = fixture(HierarchyKind::Scene);
        let p = point(&scene, "child", 0.5);
        let w = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
        assert!(w.target_at(p, "a").is_none());
    }
    fn ui_reference_offer(
        views: &HierarchyViews,
        scene: &mut eui::UiScene,
        source: HierarchyContext,
    ) -> HierarchyReferenceTarget {
        let target = HierarchyReferenceTarget {
            context: source,
            widget: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::new(300., 20.), Vec2::new(700., 260.)),
            origin: Vec2::new(320., 32.),
            scale: 0.5,
            lease: 77,
        };
        views.set_control_reference_target(
            scene,
            Some(source),
            Some(target),
            BTreeMap::from([("b".into(), (true, true))]),
        );
        target
    }
    #[test]
    fn ui_control_reference_drag_freezes_source_and_canvas_destination_without_tree_mutation() {
        let (views, mut scene, source) = fixture(HierarchyKind::Ui);
        let target = ui_reference_offer(&views, &mut scene, source);
        let start = point(&scene, "b", 0.5);
        let destination = Vec2::new(410., 90.);
        pointer(&views, &mut scene, start, true, false);
        pointer(&views, &mut scene, destination, false, false);
        pointer(&views, &mut scene, destination, false, true);
        let actions = views.take_actions();
        assert!(actions.iter().any(|action| matches!(action,
            HierarchyAction::UiControlReference { context, key, target: frozen, point: Some(point), operation: UiControlReferenceOperation::Reference }
                if *context == source && key == "b" && *frozen == target && *point == destination)));
        assert!(
            !actions
                .iter()
                .any(|action| matches!(action, HierarchyAction::TreeDrop { .. }))
        );
    }
    #[test]
    fn ui_control_reference_menu_has_keyboard_equivalent_and_retires_target_changes() {
        for operation in [
            UiControlReferenceOperation::Reference,
            UiControlReferenceOperation::GetValue,
            UiControlReferenceOperation::GetText,
        ] {
            let (views, mut scene, source) = fixture(HierarchyKind::Ui);
            let target = ui_reference_offer(&views, &mut scene, source);
            let position = point(&scene, "b", 0.5);
            let frame = scene.update(
                Vec2::new(240., 280.),
                eui::UiInput {
                    pointer: Some(eui::PointerState {
                        position,
                        pressed: true,
                        ..Default::default()
                    }),
                    secondary_pointer_pressed: true,
                    ..Default::default()
                },
            );
            for action in frame.actions {
                views.handle_action(&action, &scene);
            }
            let (menu, item) = {
                let view = scene.root().as_any().downcast_ref::<Hierarchy>().unwrap();
                (
                    view.context_menu.id(),
                    *view
                        .control_menu_items
                        .iter()
                        .find(|(_, candidate)| **candidate == operation)
                        .unwrap()
                        .0,
                )
            };
            let action = UiAction::new(menu, UiActionKind::SelectionChanged).with_value(
                UiActionValue::Selection {
                    index: 0,
                    key: Some(eui::UiSelectionKey::StableId(item)),
                },
            );
            assert!(views.handle_action(&action, &scene));
            assert!(views.take_actions().iter().any(|action| matches!(action, HierarchyAction::UiControlReference { context, key, target: frozen, point: None, operation: actual } if *context == source && key == "b" && *frozen == target && *actual == operation)));
            let mut next = target;
            next.lease += 1;
            views.set_control_reference_target(
                &mut scene,
                Some(source),
                Some(next),
                BTreeMap::from([("b".into(), (true, true))]),
            );
            views.handle_action(&action, &scene);
            assert!(
                !views
                    .take_actions()
                    .iter()
                    .any(|action| matches!(action, HierarchyAction::UiControlReference { .. }))
            );
        }
    }
}
