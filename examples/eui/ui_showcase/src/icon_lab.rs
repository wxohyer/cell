//! Native acceptance page for the shared icon resource path.
//!
//! The surrounding Showcase Panel owns scrolling. This widget owns presentation
//! and fixtures only; registry, rasterization and atlas preparation remain shared.
use std::{any::Any, collections::BTreeSet, sync::Arc};

use cell_icons::{
    ColorMode, IconDescriptor, IconPack, IconRef, IconRegistry, IconSize, RegistryLimits,
    SourceKind,
};
use eui::widgets::{
    Collapse, CollapseItem, Menu, MenuEntry, MenuMode, NavigationMenuItem, NavigationSubMenu,
    TreeNode, TreeNodeIcon, TreeView,
};
use eui::{
    Button, ButtonStyle, Icon, Label, LabelStyle, LayoutConstraints, Renderer, Select,
    SelectOption, SharedIconResources, TabPage, TabView, TextInput, Theme, UiAction, UiActionKind,
    Widget, WidgetId, WidgetInvalidation,
};
use eui_components::{
    ActivityBar, ActivityIcon, ActivityItem, SideBarHost, SideBarPage, Workbench, WorkbenchChrome,
    WorkbenchRegion, WorkbenchStylePatch,
};
use math::{Rect, Vec2};

const LIVE: IconRef = IconRef::from_static("icon-lab/state/live");
const MISSING: IconRef = IconRef::from_static("icon-lab/state/missing");
const COLOR: IconRef = IconRef::from_static("test/color/sample");
const BITMAP: IconRef = IconRef::from_static("test/bitmap/sample");
const MASK: IconRef = IconRef::from_static("test/mask/sample");
const SAVE: IconRef = IconRef::from_static("cell/actions/save");
const FOLDER: IconRef = IconRef::from_static("cell/navigation/folder-open");
const SETTINGS: IconRef = IconRef::from_static("cell/editor/settings");
const SIZES: [IconSize; 4] = [IconSize::Sm, IconSize::Md, IconSize::Lg, IconSize::Xl];
const TITLE: usize = 0;
const INTRO: usize = 1;
const CATALOG: usize = 2;
const DETAIL: usize = 3;
const KEY: usize = 4;
const META: usize = 5;
const SOURCE: usize = 6;
const SAMPLES: usize = 7;
const WORKSPACE: usize = 8;
const MOVE_HINT: usize = 9;
const ERRORS: usize = 10;
const STATUS: usize = 11;
const STATS: usize = 12;
const STATS_HINT: usize = 13;
const MENU_COLLAPSE: usize = 14;
const MENU_HINT: usize = 15;
// Reserve enough room for both Collapse bodies so toggling does not move the
// Workbench or the final acceptance buttons during pointer interaction.
const MENU_COLLAPSE_HEIGHT: f32 = 248.0;

struct CatalogItem {
    descriptor: IconDescriptor,
    icon: Icon,
    button: Button,
}

#[derive(Clone, Copy)]
enum Scenario {
    Missing,
    Clear,
    Duplicate,
    Invalid,
    Replace,
    Budget,
    Restore,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Slot {
    Primary,
    Secondary,
    Panel,
}

impl Slot {
    const ALL: [Self; 3] = [Self::Primary, Self::Secondary, Self::Panel];
    fn name(self) -> &'static str {
        match self {
            Self::Primary => "Primary",
            Self::Secondary => "Secondary",
            Self::Panel => "Panel",
        }
    }
}

pub struct IconLab {
    id: WidgetId,
    bounds: Rect,
    resources: SharedIconResources,
    theme: Theme,
    dpr: f32,
    size: IconSize,
    selected: Option<IconRef>,
    search: TextInput,
    category: Select,
    menu_gallery: Button,
    function_gallery: Button,
    size_buttons: Vec<(IconSize, Button)>,
    catalog: Vec<CatalogItem>,
    visible: Vec<usize>,
    labels: Vec<Label>,
    preview: Icon,
    sizes_preview: Vec<Icon>,
    copy_buttons: Vec<Button>,
    tree: TreeView,
    tabs: TabView,
    activity: ActivityBar,
    menu: Menu,
    collapse: Collapse,
    workbench: Workbench,
    move_buttons: Vec<(Slot, Button)>,
    scenarios: Vec<(Scenario, Button)>,
    refresh: Button,
    repeat: Button,
    copy_text: Option<String>,
    replacement_is_bitmap: bool,
    dirty: bool,
}

impl IconLab {
    pub fn new(resources: SharedIconResources) -> Self {
        let registry = resources.borrow().registry();
        let catalog: Vec<_> = registry
            .borrow()
            .list()
            .filter(|d| d.key.as_str().starts_with("cell/") || d.key.as_str().starts_with("test/"))
            .cloned()
            .map(|descriptor| {
                let short = descriptor.key.as_str().rsplit('/').next().unwrap_or("icon");
                CatalogItem {
                    icon: Icon::from_ref(descriptor.key.clone()),
                    button: Button::new(short_text(short, 15)),
                    descriptor,
                }
            })
            .collect();
        let categories: BTreeSet<_> = catalog
            .iter()
            .map(|d| d.descriptor.category.clone())
            .collect();
        let mut options = vec![SelectOption::new("", "全部分类")];
        options.extend(
            categories
                .into_iter()
                .map(|c| SelectOption::new(c.clone(), c)),
        );
        let mut category = Select::from_options(options);
        category.set_value(Some(""));
        let mut search = TextInput::new();
        search.set_placeholder("搜索 key、名称、分类或标签");
        let mut tree = TreeView::new();
        let mut root = TreeNode::new("资源包 · 展开 / 收起")
            .with_key("icons/root")
            .with_icon(TreeNodeIcon::reference(SAVE))
            .with_expanded_icon(TreeNodeIcon::reference(FOLDER));
        root.add_child(
            TreeNode::new("当前图标")
                .with_key("icons/current")
                .with_icon(TreeNodeIcon::reference(SAVE)),
        );
        root.add_child(
            TreeNode::new("位图叶节点")
                .with_key("icons/bitmap")
                .with_icon(TreeNodeIcon::reference(BITMAP)),
        );
        tree.add_root(root);
        let mut tabs = TabView::new();
        let mut draft = TextInput::new();
        draft.set_placeholder("切换标签后保留输入");
        tabs.push_page(
            TabPage::new("当前", draft)
                .with_key("current")
                .with_icon(SAVE),
        );
        tabs.push_page(
            TabPage::new("PNG", Label::new("原色位图 · 标签图标"))
                .with_key("bitmap")
                .with_icon(BITMAP),
        );
        let mut activity = ActivityBar::new();
        activity.add_item(ActivityItem::new(
            "current",
            "当前资源",
            ActivityIcon::reference(SAVE),
        ));
        activity.add_item(ActivityItem::new(
            "bitmap",
            "位图资源",
            ActivityIcon::reference(BITMAP),
        ));
        activity.set_active_key(Some("current"));
        let mut menu = Menu::new();
        menu.set_mode(MenuMode::Horizontal);
        menu.push(MenuEntry::Item(
            NavigationMenuItem::new("save", "保存").with_icon_ref(SAVE),
        ))
        .expect("unique fixture menu key");
        menu.push(MenuEntry::SubMenu(
            NavigationSubMenu::new("resources", "资源")
                .with_icon_ref(FOLDER)
                .with_children([
                    MenuEntry::Item(
                        NavigationMenuItem::new("color", "原色 SVG").with_icon_ref(COLOR),
                    ),
                    MenuEntry::Item(
                        NavigationMenuItem::new("bitmap", "PNG 位图").with_icon_ref(BITMAP),
                    ),
                    MenuEntry::Item(
                        NavigationMenuItem::new("unavailable", "暂不可用")
                            .with_icon_ref(SETTINGS)
                            .disabled(),
                    ),
                ]),
        ))
        .expect("unique fixture submenu keys");
        let mut collapse = Collapse::new();
        let mut collapse_draft = TextInput::new();
        collapse_draft.set_placeholder("收起、展开和换主题后保留输入");
        collapse
            .add_item(
                CollapseItem::new("svg", "SVG 标题 · 可保留输入", collapse_draft)
                    .with_icon_ref(SAVE)
                    .with_expanded(true),
            )
            .expect("unique fixture collapse key");
        collapse
            .add_item(
                CollapseItem::new(
                    "png",
                    "PNG 标题 · 点击展开",
                    Label::new("原色位图不随主题染色"),
                )
                .with_icon_ref(BITMAP),
            )
            .expect("unique fixture collapse key");
        let labels = [
            "图标资源 · Icon Lab", "", "", "当前图标 · 来源与规格", "", "", "",
            "真实控件 · Tree / Tab / Activity", "Workbench · 图标随内容移动",
            "在“可移动输入”中输入文字，再拖动标题到 Primary / Secondary / Panel。\n也可用下方按钮移动整个页面，检查输入、图标与控件身份保留。",
            "错误与恢复", "就绪 · 选择图标，或执行下方资源场景。", "",
            "统计为操作快照；准备完成后点击刷新。空闲时不轮询、不持续重绘。",
            "真实控件 · Menu / Collapse",
            "点击“资源”打开浮层，检查 SVG / PNG。\n悬停、选择与禁用状态复用相同图标资源。",
        ].into_iter().map(Label::new).collect();
        let mut lab = Self {
            id: WidgetId::new_v4(),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            resources,
            theme: Theme::default(),
            dpr: 1.0,
            size: IconSize::Sm,
            selected: Some(SAVE),
            search,
            category,
            menu_gallery: Button::new("菜单图标")
                .with_icon_ref(cell_icons::builtin::menu::GRID_2X2),
            function_gallery: Button::new("函数与变量")
                .with_icon_ref(cell_icons::builtin::editor::FUNCTION),
            size_buttons: SIZES
                .into_iter()
                .map(|s| (s, Button::new(format!("{} px", s.pixels()))))
                .collect(),
            catalog,
            visible: Vec::new(),
            labels,
            preview: Icon::from_ref(SAVE),
            sizes_preview: SIZES
                .into_iter()
                .map(|s| Icon::from_ref(SAVE).size(s))
                .collect(),
            copy_buttons: ["复制 key", "复制 Rust", "复制 XML"]
                .into_iter()
                .map(Button::new)
                .collect(),
            tree,
            tabs,
            activity,
            menu,
            collapse,
            workbench: build_workbench(),
            move_buttons: Slot::ALL
                .into_iter()
                .map(|s| (s, Button::new(format!("移至 {}", s.name()))))
                .collect(),
            scenarios: [
                (Scenario::Missing, "缺失 key"),
                (Scenario::Clear, "主动清空"),
                (Scenario::Duplicate, "重名包"),
                (Scenario::Invalid, "损坏 SVG"),
                (Scenario::Replace, "有效替换"),
                (Scenario::Budget, "极小预算"),
                (Scenario::Restore, "恢复预览"),
            ]
            .into_iter()
            .map(|(s, text)| (s, Button::new(text)))
            .collect(),
            refresh: Button::new("刷新统计"),
            repeat: Button::new("重复请求 ×1000"),
            copy_text: None,
            replacement_is_bitmap: false,
            dirty: true,
        };
        let official = lab
            .catalog
            .iter()
            .filter(|i| i.descriptor.key.as_str().starts_with("cell/"))
            .count();
        let tests = lab.catalog.len() - official;
        lab.labels[INTRO].set_text(format!(
            "{official} 个正式图标 · {tests} 个测试资源（测试包不作为产品图标） · 共享注册表与图集"
        ));
        lab.ensure_live_pack();
        lab.filter_catalog();
        lab.refresh_detail();
        lab.refresh_stats();
        lab.apply_theme(&Theme::default());
        lab
    }

    /// The host supplies UiScene::scale_factor(), including monitor DPI changes.
    pub fn set_dpr(&mut self, dpr: f32) {
        let dpr = if dpr.is_finite() && dpr > 0.0 {
            dpr
        } else {
            1.0
        };
        if self.dpr != dpr {
            self.dpr = dpr;
            self.refresh_detail();
            self.dirty = true;
        }
    }

    /// The host writes this text through its ordinary platform clipboard service.
    pub fn take_copy_text(&mut self) -> Option<String> {
        self.copy_text.take()
    }

    pub fn handle_actions(&mut self, actions: &[UiAction]) -> bool {
        let mut handled = false;
        for action in actions {
            if action.source == self.search.id()
                && matches!(
                    action.kind,
                    UiActionKind::ValueChanged | UiActionKind::Cleared
                )
            {
                self.filter_catalog();
                handled = true;
                continue;
            }
            if action.source == self.category.id()
                && matches!(
                    action.kind,
                    UiActionKind::SelectionChanged | UiActionKind::Cleared
                )
            {
                self.filter_catalog();
                handled = true;
                continue;
            }
            if action.source == self.activity.id() && action.kind == UiActionKind::SelectionChanged
            {
                if let Some(key) = self.activity.active_key() {
                    self.tabs.set_active_key(key);
                }
                handled = true;
                continue;
            }
            if action.source == self.menu.id() && action.kind == UiActionKind::SelectionChanged {
                self.set_status(format!(
                    "Menu 已选择 {}；检查图标、浮层关闭与主题颜色。",
                    self.menu.selected_key().unwrap_or("—")
                ));
                handled = true;
                continue;
            }
            if action.kind == UiActionKind::Activated {
                if action.source == self.function_gallery.id() {
                    self.search.set_text("函数图标组");
                    self.category.set_value(Some(""));
                    self.filter_catalog();
                    self.set_size(IconSize::Lg);
                    self.select(Some(cell_icons::builtin::editor::FUNCTION));
                    self.set_status(
                        "B 方案 · 函数、纯函数、异步函数、实例变量；纯函数菱形使用 ƒ。",
                    );
                    handled = true;
                    continue;
                }
                if action.source == self.menu_gallery.id() {
                    self.search.set_text("");
                    self.category.set_value(Some("menu"));
                    self.filter_catalog();
                    self.set_size(IconSize::Lg);
                    self.select(Some(cell_icons::builtin::menu::GRID_2X2));
                    self.set_status(
                        "菜单图标 · 9 个正式资源；切换 16/20/24/32 px，点击名称查看和复制引用。",
                    );
                    handled = true;
                    continue;
                }
                if let Some(size) = self
                    .size_buttons
                    .iter()
                    .find_map(|(s, b)| (b.id() == action.source).then_some(*s))
                {
                    self.set_size(size);
                    handled = true;
                    continue;
                }
                if let Some(key) = self.catalog.iter().find_map(|i| {
                    (i.button.id() == action.source).then(|| i.descriptor.key.clone())
                }) {
                    self.select(Some(key));
                    handled = true;
                    continue;
                }
                if let Some(index) = self
                    .copy_buttons
                    .iter()
                    .position(|b| b.id() == action.source)
                {
                    self.queue_copy(index);
                    handled = true;
                    continue;
                }
                if let Some(slot) = self
                    .move_buttons
                    .iter()
                    .find_map(|(s, b)| (b.id() == action.source).then_some(*s))
                {
                    self.move_fixture(slot);
                    handled = true;
                    continue;
                }
                if let Some(scenario) = self
                    .scenarios
                    .iter()
                    .find_map(|(s, b)| (b.id() == action.source).then_some(*s))
                {
                    self.run_scenario(scenario);
                    handled = true;
                    continue;
                }
                if action.source == self.refresh.id() {
                    handled = true;
                    continue;
                }
                if action.source == self.repeat.id() {
                    self.repeat_requests();
                    handled = true;
                    continue;
                }
            }
            // Keep diagnostics event-driven even when a native Workbench drag was used.
            if action.source == self.workbench.id() && action.kind == UiActionKind::Moved {
                self.set_status("Workbench 已移动内容；检查原输入、图标与当前目标区域。");
                handled = true;
            }
        }
        if handled {
            self.refresh_stats();
            self.dirty = true;
        }
        handled
    }

    fn set_status(&mut self, message: impl Into<String>) {
        self.labels[STATUS].set_text(message);
    }

    fn filter_catalog(&mut self) {
        let query = self.search.text().trim().to_lowercase();
        let category = self.category.value().unwrap_or("");
        self.visible = self
            .catalog
            .iter()
            .enumerate()
            .filter_map(|(index, item)| {
                let d = &item.descriptor;
                let haystack = format!(
                    "{} {} {} {}",
                    d.key,
                    d.description,
                    d.category,
                    d.tags.join(" ")
                )
                .to_lowercase();
                ((category.is_empty() || d.category == category) && haystack.contains(&query))
                    .then_some(index)
            })
            .collect();
        self.labels[CATALOG].set_text(format!(
            "资源目录 · {} / {} · 点击名称查看",
            self.visible.len(),
            self.catalog.len()
        ));
        self.dirty = true;
    }

    fn set_size(&mut self, size: IconSize) {
        self.size = size;
        self.preview = self.preview.clone().size(size);
        for item in &mut self.catalog {
            item.icon = item.icon.clone().size(size);
        }
        self.refresh_detail();
        self.refresh_button_styles();
    }

    fn select(&mut self, reference: Option<IconRef>) {
        self.selected = reference.clone();
        self.preview.set_ref(reference.clone());
        for icon in &mut self.sizes_preview {
            icon.set_ref(reference.clone());
        }
        if let Some(root) = self.tree.roots_mut().first_mut() {
            root.icon = reference.clone().map(TreeNodeIcon::reference);
            if let Some(leaf) = root.children.first_mut() {
                leaf.icon = reference.clone().map(TreeNodeIcon::reference);
            }
        }
        if let Some(page) = self.tabs.pages_mut().first_mut() {
            page.set_icon_ref(reference.clone());
        }
        self.activity.set_item_presentation(
            "current",
            "当前资源",
            reference
                .clone()
                .map(ActivityIcon::reference)
                .unwrap_or_else(|| ActivityIcon::glyph("")),
        );
        self.refresh_detail();
        self.refresh_button_styles();
        self.set_status(
            reference
                .map(|r| format!("当前引用：{r}；可在不同规格、主题及真实控件中检查。"))
                .unwrap_or_else(|| "已主动清空；图标槽保留尺寸。选择任一目录项恢复。".into()),
        );
        self.dirty = true;
    }

    fn refresh_detail(&mut self) {
        let logical = self.size.pixels();
        let physical = (logical as f32 * self.dpr).ceil() as u32;
        let registry = self.resources.borrow().registry();
        let descriptor = self
            .selected
            .as_ref()
            .and_then(|key| registry.borrow().get(key).cloned());
        self.labels[KEY].set_text(
            self.selected
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_else(|| "（空引用）".into()),
        );
        if let Some(d) = descriptor {
            let mode = match d.color_mode {
                ColorMode::Symbolic => "Symbolic · 主题着色",
                ColorMode::Original => "Original · 保留原色",
            };
            let format = match d.source.kind {
                SourceKind::Svg => "SVG → raster",
                SourceKind::Png => "PNG",
            };
            let geometry = d
                .expected_view_box
                .map(|v| format!("viewBox {} {} {} {}", v[0], v[1], v[2], v[3]))
                .unwrap_or_else(|| "位图按目标物理尺寸择优".into());
            self.labels[META].set_text(format!("{format} · {mode} · {logical} logical px × DPR {:.2} = {physical} physical px\n许可 {} · 默认 {} px · {geometry}",self.dpr,d.license,d.default_size));
            self.labels[SOURCE].set_text(format!("源：{}", short_text(&d.source.path, 110)));
        } else {
            self.labels[META].set_text(format!(
                "{logical} logical px × DPR {:.2} = {physical} physical px\n{}",
                self.dpr,
                if self.selected.is_some() {
                    "资源未注册：显示后备图形。"
                } else {
                    "主动清空：不请求资源、不显示后备图形。"
                }
            ));
            self.labels[SOURCE].set_text("源：—");
        }
    }

    fn queue_copy(&mut self, kind: usize) {
        let Some(key) = self.selected.as_ref() else {
            self.set_status("当前引用为空；先选择资源再复制。");
            return;
        };
        let text = match kind {
            0 => key.to_string(),
            1 => format!(
                "Icon::from_ref(IconRef::from_static(\"{key}\")).size(IconSize::{:?})",
                self.size
            ),
            _ => format!(
                "<Icon icon-ref=\"{key}\" size=\"{}\" />",
                self.size.pixels()
            ),
        };
        self.copy_text = Some(text);
        self.set_status("复制内容已交给宿主剪贴板。可粘贴到文本编辑器核对。");
    }

    fn fixture_descriptor(&self, source: &IconRef) -> Option<IconDescriptor> {
        let registry = self.resources.borrow().registry();
        let registry = registry.borrow();
        let mut d = registry
            .get(source)
            .or_else(|| registry.get(&SAVE))
            .cloned()?;
        d.key = LIVE;
        d.description = "运行时替换预览".into();
        d.category = "acceptance".into();
        Some(d)
    }

    fn ensure_live_pack(&mut self) {
        let registry = self.resources.borrow().registry();
        if registry.borrow().package_revision("icon-lab").is_some() {
            return;
        }
        if let Some(descriptor) = self.fixture_descriptor(&COLOR)
            && let Err(error) = registry.borrow_mut().register_pack(live_pack(descriptor))
        {
            self.set_status(format!("预览包注册失败：{error}"));
        }
    }

    fn run_scenario(&mut self, scenario: Scenario) {
        match scenario {
            Scenario::Missing => self.select(Some(MISSING)),
            Scenario::Clear => self.select(None),
            Scenario::Restore => self.select(Some(LIVE)),
            Scenario::Duplicate => {
                let registry = self.resources.borrow().registry();
                let result = registry.borrow_mut().register_pack(IconPack {
                    namespace: "cell".into(),
                    icons: Vec::new(),
                    aliases: Vec::new(),
                });
                self.set_status(match result {
                    Err(e) => format!("重名包被拒绝；已有图标保留。{e}"),
                    Ok(_) => "意外：cell 包未预先注册。".into(),
                });
            }
            Scenario::Invalid | Scenario::Replace => {
                self.ensure_live_pack();
                let registry = self.resources.borrow().registry();
                let Some(revision) = registry.borrow().package_revision("icon-lab") else {
                    return;
                };
                let source = if self.replacement_is_bitmap {
                    COLOR
                } else {
                    BITMAP
                };
                let Some(mut descriptor) = self.fixture_descriptor(&source) else {
                    self.set_status("测试资源缺失，无法替换。");
                    return;
                };
                let invalid = matches!(scenario, Scenario::Invalid);
                if invalid {
                    descriptor.source.kind = SourceKind::Svg;
                    descriptor.source.bytes=Arc::from(&b"<svg xmlns=\"http://www.w3.org/2000/svg\"><path d=\"M0 0 L invalid\"/></svg>"[..]);
                    descriptor.expected_view_box = None;
                    descriptor.variants.clear();
                }
                let result = registry
                    .borrow_mut()
                    .replace_pack(live_pack(descriptor), revision);
                match result {
                    Ok(next) => {
                        self.replacement_is_bitmap = !self.replacement_is_bitmap;
                        self.select(Some(LIVE));
                        self.set_status(format!("同一个 key 已替换：revision {revision} → {next}。检查原色 SVG / PNG 切换。"));
                    }
                    Err(error) => {
                        self.select(Some(LIVE));
                        self.set_status(format!(
                            "坏包已拒绝；revision {revision} 与旧预览保留。{error}"
                        ));
                    }
                }
            }
            Scenario::Budget => {
                let Some(descriptor) = self.fixture_descriptor(&COLOR) else {
                    return;
                };
                let mut small = IconRegistry::new(RegistryLimits {
                    raster_bytes: 16,
                    ..RegistryLimits::default()
                });
                let result = small
                    .register_pack(live_pack(descriptor))
                    .and_then(|_| small.prepare_raster(&LIVE, 16, 16, 16).map(|_| ()));
                self.set_status(match result {
                    Err(e) => {
                        format!("隔离的 16-byte CPU 缓存拒绝 16×16 请求；共享预览继续可用。{e}")
                    }
                    Ok(()) => "意外：极小预算请求成功。".into(),
                });
            }
        }
    }

    fn repeat_requests(&mut self) {
        let Some(key) = self.selected.clone() else {
            self.set_status("先选择图标，再执行重复请求。");
            return;
        };
        let registry = self.resources.borrow().registry();
        let mut registry = registry.borrow_mut();
        let px = (self.size.pixels() as f32 * self.dpr).ceil() as u32;
        if let Err(error) = registry.prepare_raster(&key, px, px, self.size.pixels()) {
            drop(registry);
            self.set_status(error.to_string());
            return;
        }
        let before = registry.stats();
        for _ in 0..1000 {
            if let Err(error) = registry.prepare_raster(&key, px, px, self.size.pixels()) {
                drop(registry);
                self.set_status(error.to_string());
                return;
            }
        }
        let after = registry.stats();
        drop(registry);
        self.set_status(format!(
            "预热后重复 1000 次：新增解析 {} · 新增 raster {} · cache hits +{}。",
            after.parses - before.parses,
            after.rasterizations - before.rasterizations,
            after.cache_hits - before.cache_hits
        ));
    }

    fn refresh_stats(&mut self) {
        let resources = self.resources.borrow();
        let gpu = resources.stats();
        let registry = resources.registry();
        let registry = registry.borrow();
        let cpu = registry.stats();
        self.labels[STATS].set_text(format!("解析 {} · raster {} · hits {} · 源 {:.1} KiB · CPU {:.1} KiB\n图集绑定 {} · 图集 {:.1} KiB · 待准备 {} · 失败 {} · registry revision {}",cpu.parses,cpu.rasterizations,cpu.cache_hits,cpu.source_bytes as f32/1024.0,cpu.raster_bytes as f32/1024.0,gpu.bindings,gpu.atlas_bytes as f32/1024.0,gpu.pending,gpu.failures,registry.revision()));
    }

    fn move_fixture(&mut self, target: Slot) {
        let source = Slot::ALL.into_iter().find(|slot| {
            host(&self.workbench, *slot)
                .pages()
                .iter()
                .any(|p| p.key == "moving")
        });
        let Some(source) = source else {
            self.set_status("页面可能已与其它视图合并；请使用 Workbench 标题拖动继续验收。");
            return;
        };
        if source == target {
            self.set_status(format!("可移动输入已在 {}。", target.name()));
            return;
        }
        // The destination is verified before taking ownership of the stateful page.
        if host(&self.workbench, target)
            .pages()
            .iter()
            .any(|p| p.key == "moving")
        {
            self.set_status("目标存在同名页面，保留原内容。");
            return;
        }
        let Some(page) = host_mut(&mut self.workbench, source).take_page("moving") else {
            self.set_status("当前页面不可移动，原内容保留。");
            return;
        };
        let destination = host_mut(&mut self.workbench, target);
        destination.insert_page(destination.pages().len(), page);
        destination.set_active_key("moving");
        destination.set_visible(true);
        for region in [
            WorkbenchRegion::PrimarySideBar,
            WorkbenchRegion::SecondarySideBar,
            WorkbenchRegion::Panel,
        ] {
            self.workbench.set_region_visible(region, true);
        }
        if target != Slot::Primary {
            host_mut(&mut self.workbench, Slot::Primary).set_active_key("tools");
        }
        if let Some(activity) = self
            .workbench
            .activity_bar_mut()
            .and_then(|w| w.as_any_mut().downcast_mut::<ActivityBar>())
        {
            activity.set_visible("moving", target == Slot::Primary);
            activity.set_active_key(Some(if target == Slot::Primary {
                "moving"
            } else {
                "tools"
            }));
            // Hiding the active item also clears this flag. The fixture keeps
            // every destination open, including the Primary tools page.
            activity.set_sidebar_visible(true);
        }
        self.set_status(format!(
            "已将同一个页面从 {} 移至 {}；输入内容与资源图标随页面保留。",
            source.name(),
            target.name()
        ));
    }

    fn refresh_button_styles(&mut self) {
        let base = ButtonStyle::from_theme(&self.theme)
            .with_font_size(12.0)
            .with_padding(Vec2::new(8.0, 5.0))
            .with_min_size(Vec2::new(44.0, 28.0));
        for (size, b) in &mut self.size_buttons {
            let mut s = base;
            if size.pixels() == self.size.pixels() {
                s.normal.border_color = Some(self.theme.palette.accent);
                s.normal.text_color = self.theme.palette.accent;
            }
            *b.style_mut() = s;
        }
        for item in &mut self.catalog {
            let mut s = base;
            s.font_size = 11.0;
            s.padding = Vec2::new(5.0, 5.0);
            if self.selected.as_ref() == Some(&item.descriptor.key) {
                s.normal.border_color = Some(self.theme.palette.accent);
                s.normal.text_color = self.theme.palette.accent;
            }
            *item.button.style_mut() = s;
        }
        for b in &mut self.copy_buttons {
            *b.style_mut() = base;
        }
        for (_, b) in &mut self.move_buttons {
            *b.style_mut() = base;
        }
        for (_, b) in &mut self.scenarios {
            *b.style_mut() = base;
        }
        *self.refresh.style_mut() = base;
        *self.repeat.style_mut() = base;
        *self.menu_gallery.style_mut() = base;
        *self.function_gallery.style_mut() = base;
    }

    fn columns(width: f32) -> usize {
        ((width / 156.0).floor() as usize).clamp(1, 8)
    }
    fn height(&self, width: f32) -> f32 {
        1132.0
            + MENU_COLLAPSE_HEIGHT
            + self.visible.len().div_ceil(Self::columns(width)).max(1) as f32 * 42.0
    }

    fn visit_fixed(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        for l in &self.labels {
            visitor(l);
        }
        visitor(&self.search);
        visitor(&self.category);
        visitor(&self.menu_gallery);
        visitor(&self.function_gallery);
        for (_, b) in &self.size_buttons {
            visitor(b);
        }
        visitor(&self.preview);
        for icon in &self.sizes_preview {
            visitor(icon);
        }
        for b in &self.copy_buttons {
            visitor(b);
        }
        visitor(&self.tree);
        visitor(&self.tabs);
        visitor(&self.activity);
        visitor(&self.menu);
        visitor(&self.collapse);
        visitor(&self.workbench);
        for (_, b) in &self.move_buttons {
            visitor(b);
        }
        for (_, b) in &self.scenarios {
            visitor(b);
        }
        visitor(&self.refresh);
        visitor(&self.repeat);
    }
    fn visit_fixed_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        for l in &mut self.labels {
            visitor(l);
        }
        visitor(&mut self.search);
        visitor(&mut self.category);
        visitor(&mut self.menu_gallery);
        visitor(&mut self.function_gallery);
        for (_, b) in &mut self.size_buttons {
            visitor(b);
        }
        visitor(&mut self.preview);
        for icon in &mut self.sizes_preview {
            visitor(icon);
        }
        for b in &mut self.copy_buttons {
            visitor(b);
        }
        visitor(&mut self.tree);
        visitor(&mut self.tabs);
        visitor(&mut self.activity);
        visitor(&mut self.menu);
        visitor(&mut self.collapse);
        visitor(&mut self.workbench);
        for (_, b) in &mut self.move_buttons {
            visitor(b);
        }
        for (_, b) in &mut self.scenarios {
            visitor(b);
        }
        visitor(&mut self.refresh);
        visitor(&mut self.repeat);
    }
}

impl Widget for IconLab {
    fn id(&self) -> WidgetId {
        self.id
    }
    fn preferred_size(&self) -> Vec2 {
        let width = if self.bounds.width() > 0.0 {
            self.bounds.width()
        } else {
            920.0
        };
        Vec2::new(920.0, self.height(width))
    }
    fn measure(&self, constraints: LayoutConstraints) -> Vec2 {
        let width = if constraints.max.x.is_finite() {
            constraints.max.x
        } else {
            920.0
        };
        constraints.constrain(Vec2::new(width, self.height(width)))
    }
    fn bounds(&self) -> Rect {
        self.bounds
    }
    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let w = max_size.x.max(1.0);
        let mut y = origin.y;
        let x = origin.x;
        self.bounds = Rect::from_min_max(origin, origin + Vec2::new(w, self.height(w)));
        place(&mut self.labels[TITLE], x, y, w, 28.0);
        y += 28.0;
        place(&mut self.labels[INTRO], x, y, w, 24.0);
        y += 28.0;
        place(&mut self.search, x, y, (w - 230.0).max(100.0), 34.0);
        place(
            &mut self.category,
            x + (w - 220.0).max(110.0),
            y,
            220.0,
            34.0,
        );
        y += 42.0;
        for (index, (_, b)) in self.size_buttons.iter_mut().enumerate() {
            place(b, x + index as f32 * 76.0, y, 68.0, 30.0);
        }
        place(&mut self.menu_gallery, x + 320.0, y, 140.0, 30.0);
        place(&mut self.function_gallery, x + 472.0, y, 148.0, 30.0);
        y += 40.0;
        place(&mut self.labels[CATALOG], x, y, w, 24.0);
        y += 26.0;
        let columns = Self::columns(w);
        let cell = w / columns as f32;
        for (position, &index) in self.visible.iter().enumerate() {
            let item = &mut self.catalog[index];
            let cx = x + (position % columns) as f32 * cell;
            let cy = y + (position / columns) as f32 * 42.0;
            place(
                &mut item.icon,
                cx + 2.0,
                cy + (36.0 - self.size.pixels() as f32) / 2.0,
                32.0,
                32.0,
            );
            place(
                &mut item.button,
                cx + 40.0,
                cy + 2.0,
                (cell - 46.0).max(10.0),
                30.0,
            );
        }
        y += self.visible.len().div_ceil(columns).max(1) as f32 * 42.0 + 12.0;
        place(&mut self.labels[DETAIL], x, y, w, 24.0);
        y += 28.0;
        place(&mut self.preview, x + 4.0, y + 2.0, 32.0, 32.0);
        place(&mut self.labels[KEY], x + 48.0, y, w - 48.0, 22.0);
        y += 24.0;
        place(&mut self.labels[META], x + 48.0, y, w - 48.0, 42.0);
        y += 42.0;
        place(&mut self.labels[SOURCE], x + 48.0, y, w - 48.0, 20.0);
        y += 26.0;
        for (index, b) in self.copy_buttons.iter_mut().enumerate() {
            place(b, x + index as f32 * 96.0, y, 88.0, 28.0);
        }
        for (index, icon) in self.sizes_preview.iter_mut().enumerate() {
            place(icon, x + 320.0 + index as f32 * 54.0, y, 32.0, 32.0);
        }
        y += 44.0;
        place(&mut self.labels[SAMPLES], x, y, w, 24.0);
        y += 28.0;
        let tree_w = (w * 0.38).max(180.0);
        place(&mut self.tree, x, y, tree_w, 120.0);
        place(
            &mut self.tabs,
            x + tree_w + 12.0,
            y,
            (w - tree_w - 72.0).max(80.0),
            120.0,
        );
        place(&mut self.activity, x + w - 48.0, y, 48.0, 120.0);
        y += 132.0;
        place(&mut self.labels[MENU_COLLAPSE], x, y, w, 24.0);
        let menu_w = (w * 0.43).max(180.0);
        place(&mut self.menu, x, y + 28.0, menu_w, 40.0);
        place(&mut self.labels[MENU_HINT], x, y + 82.0, menu_w, 52.0);
        place(
            &mut self.collapse,
            x + menu_w + 16.0,
            y + 28.0,
            (w - menu_w - 16.0).max(180.0),
            MENU_COLLAPSE_HEIGHT - 40.0,
        );
        y += MENU_COLLAPSE_HEIGHT;
        place(&mut self.labels[WORKSPACE], x, y, w, 24.0);
        y += 28.0;
        place(&mut self.labels[MOVE_HINT], x, y, w, 40.0);
        y += 42.0;
        for (index, (_, b)) in self.move_buttons.iter_mut().enumerate() {
            place(b, x + index as f32 * 145.0, y, 137.0, 28.0);
        }
        y += 36.0;
        place(&mut self.workbench, x, y, w, 280.0);
        y += 294.0;
        place(&mut self.labels[ERRORS], x, y, w, 24.0);
        y += 28.0;
        let button_w = (w / 7.0 - 7.0).min(116.0);
        for (index, (_, b)) in self.scenarios.iter_mut().enumerate() {
            place(b, x + index as f32 * (button_w + 7.0), y, button_w, 28.0);
        }
        y += 38.0;
        place(&mut self.labels[STATUS], x, y, w, 42.0);
        y += 46.0;
        place(&mut self.labels[STATS], x, y, w, 46.0);
        y += 48.0;
        place(&mut self.labels[STATS_HINT], x, y, w, 22.0);
        y += 28.0;
        place(&mut self.refresh, x, y, 100.0, 28.0);
        place(&mut self.repeat, x + 112.0, y, 166.0, 28.0);
    }
    fn render(&self, renderer: &mut Renderer) {
        self.visit_children(&mut |child| renderer.render_widget(child));
    }
    fn invalidation(&self) -> WidgetInvalidation {
        if self.dirty {
            WidgetInvalidation::Layout
        } else {
            WidgetInvalidation::Clean
        }
    }
    fn mark_clean(&mut self) {
        self.dirty = false;
        self.visit_children_mut(&mut |child| child.mark_clean());
    }
    fn visit_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.visit_fixed(visitor);
        for &index in &self.visible {
            visitor(&self.catalog[index].icon);
            visitor(&self.catalog[index].button);
        }
    }
    fn visit_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.visit_fixed_mut(visitor);
        for &index in &self.visible {
            visitor(&mut self.catalog[index].icon);
            visitor(&mut self.catalog[index].button);
        }
    }
    fn apply_theme(&mut self, theme: &Theme) {
        self.theme = *theme;
        for (index, label) in self.labels.iter_mut().enumerate() {
            let mut style = LabelStyle::from_theme(theme);
            style.padding = Vec2::ZERO;
            style.font_size = 12.0;
            style.text_color = theme.palette.muted;
            if [
                TITLE,
                CATALOG,
                DETAIL,
                KEY,
                SAMPLES,
                MENU_COLLAPSE,
                WORKSPACE,
                ERRORS,
            ]
            .contains(&index)
            {
                style.text_color = theme.palette.text;
                style.font_size = if index == TITLE { 20.0 } else { 14.0 };
            }
            *label.style_mut() = style;
        }
        self.refresh_button_styles();
        self.dirty = true;
    }
    fn as_any(&self) -> &dyn Any {
        self
    }
    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for IconLab {
    fn visit_all_children(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
        self.visit_fixed(visitor);
        for item in &self.catalog {
            visitor(&item.icon);
            visitor(&item.button);
        }
    }
    fn visit_all_children_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
        self.visit_fixed_mut(visitor);
        for item in &mut self.catalog {
            visitor(&mut item.icon);
            visitor(&mut item.button);
        }
    }
}

fn place(widget: &mut dyn Widget, x: f32, y: f32, width: f32, height: f32) {
    widget.layout(Vec2::new(x, y), Vec2::new(width.max(0.0), height));
}
fn short_text(value: &str, max: usize) -> String {
    let mut chars = value.chars();
    let mut text: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}
fn live_pack(descriptor: IconDescriptor) -> IconPack {
    IconPack {
        namespace: "icon-lab".into(),
        icons: vec![descriptor],
        aliases: Vec::new(),
    }
}

fn host(workbench: &Workbench, slot: Slot) -> &SideBarHost {
    let widget = match slot {
        Slot::Primary => workbench.primary_side_bar(),
        Slot::Secondary => workbench.secondary_side_bar(),
        Slot::Panel => workbench.panel(),
    };
    widget
        .as_any()
        .downcast_ref::<SideBarHost>()
        .expect("IconLab owns three SideBarHost fixtures")
}
fn host_mut(workbench: &mut Workbench, slot: Slot) -> &mut SideBarHost {
    let widget = match slot {
        Slot::Primary => workbench.primary_side_bar_mut(),
        Slot::Secondary => workbench.secondary_side_bar_mut(),
        Slot::Panel => workbench.panel_mut(),
    };
    widget
        .as_any_mut()
        .downcast_mut::<SideBarHost>()
        .expect("IconLab owns three SideBarHost fixtures")
}

fn build_workbench() -> Workbench {
    let mut input = TextInput::new();
    input.set_text("移动后保留这段输入");
    let mut primary = SideBarHost::new();
    primary.insert_page(
        0,
        SideBarPage::new("moving", "可移动输入", Box::new(input))
            .with_icon(ActivityIcon::reference(COLOR)),
    );
    primary.insert_page(
        1,
        SideBarPage::new("tools", "工具", Box::new(Label::new("接收移动内容")))
            .with_icon(ActivityIcon::reference(SETTINGS))
            .with_movable(false),
    );
    primary.set_active_key("moving");
    let mut secondary = SideBarHost::new();
    secondary.insert_page(
        0,
        SideBarPage::new(
            "inspector",
            "Inspector",
            Box::new(Label::new("Secondary · 接收图标和输入")),
        )
        .with_icon(ActivityIcon::reference(MASK))
        .with_movable(false),
    );
    let mut panel = SideBarHost::new();
    panel.insert_page(
        0,
        SideBarPage::new(
            "output",
            "Output",
            Box::new(Label::new("Panel · 拖动标题至此")),
        )
        .with_icon(ActivityIcon::reference(BITMAP))
        .with_movable(false),
    );
    let mut activity = ActivityBar::new();
    activity.add_item(ActivityItem::new(
        "moving",
        "可移动输入",
        ActivityIcon::reference(COLOR),
    ));
    activity.add_item(ActivityItem::new(
        "tools",
        "工具",
        ActivityIcon::reference(SETTINGS),
    ));
    activity.set_active_key(Some("moving"));
    let mut workbench=Workbench::new(Box::new(primary),Box::new(Label::new("Editor\n原生 Workbench 拖动与区域布局\n\n图标引用随页面移动；\nTextInput 保持同一个实例。")),Box::new(secondary),Box::new(panel))
        .with_chrome(WorkbenchChrome{application_name:"Icon fixture".into(),command_center_text:"Primary / Secondary / Panel".into(),status_left:String::new(),status_right:String::new()});
    workbench.apply_style_patch(WorkbenchStylePatch {
        preferred_size: Some(Vec2::new(920.0, 280.0)),
        primary_min_size: Some(150.0),
        secondary_min_size: Some(150.0),
        panel_min_size: Some(72.0),
        editor_min_width: Some(160.0),
        editor_min_height: Some(60.0),
        ..WorkbenchStylePatch::default()
    });
    let mut layout = workbench.snapshot();
    layout.primary_side_bar_size = 210.0;
    layout.secondary_side_bar_size = 210.0;
    layout.panel_size = 86.0;
    layout.status_bar_visible = false;
    layout.layout_controls_visible = false;
    workbench.restore(&layout);
    workbench.set_activity_bar(Some(Box::new(activity)));
    workbench
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui::{Panel, PointerState, UiInput, UiScene, VBox};

    fn lab() -> IconLab {
        let mut registry = IconRegistry::default();
        registry
            .register_pack(cell_icons::builtin::pack().unwrap())
            .unwrap();
        registry
            .register_pack(cell_icons::fixtures::pack().unwrap())
            .unwrap();
        IconLab::new(eui::IconResourceContext::shared(registry))
    }

    fn input_id(widget: &dyn Widget, text: &str) -> Option<WidgetId> {
        if let Some(input) = widget.as_any().downcast_ref::<TextInput>() {
            return (input.text() == text).then(|| input.id());
        }
        let mut result = None;
        widget.visit_all_children(&mut |child| {
            if result.is_none() {
                result = input_id(child, text);
            }
        });
        result
    }

    #[test]
    fn catalog_search_preserves_widget_identity_and_separates_test_assets() {
        let mut lab = lab();
        assert_eq!(
            lab.catalog.len(),
            cell_icons::builtin::pack().unwrap().icons.len()
                + cell_icons::fixtures::pack().unwrap().icons.len()
        );
        let ids: Vec<_> = lab.catalog.iter().map(|i| i.button.id()).collect();
        lab.search.set_text("test/");
        let action = UiAction::new(lab.search.id(), UiActionKind::ValueChanged);
        assert!(lab.handle_actions(&[action]));
        assert_eq!(lab.visible.len(), 3);
        assert!(
            lab.visible.iter().all(|i| lab.catalog[*i]
                .descriptor
                .key
                .as_str()
                .starts_with("test/"))
        );
        assert_eq!(
            ids,
            lab.catalog
                .iter()
                .map(|i| i.button.id())
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn all_three_workbench_destinations_keep_the_same_input_and_icon() {
        let mut lab = lab();
        let expected = input_id(&lab.workbench, "移动后保留这段输入").unwrap();
        for destination in [Slot::Secondary, Slot::Panel, Slot::Primary] {
            lab.move_fixture(destination);
            assert_eq!(
                input_id(host(&lab.workbench, destination), "移动后保留这段输入"),
                Some(expected)
            );
            let page = host(&lab.workbench, destination)
                .pages()
                .iter()
                .find(|p| p.key == "moving")
                .unwrap();
            assert_eq!(
                page.icon.as_ref().and_then(ActivityIcon::icon_ref),
                Some(&COLOR)
            );
        }
    }

    #[test]
    fn invalid_replacement_and_budget_errors_preserve_shared_registry() {
        let mut lab = lab();
        let registry = lab.resources.borrow().registry();
        let before = registry.borrow().revision();
        let source = registry.borrow().get(&LIVE).unwrap().source.bytes.clone();
        lab.run_scenario(Scenario::Invalid);
        lab.run_scenario(Scenario::Budget);
        assert_eq!(registry.borrow().revision(), before);
        assert_eq!(registry.borrow().get(&LIVE).unwrap().source.bytes, source);
        lab.run_scenario(Scenario::Replace);
        assert!(registry.borrow().revision() > before);
        assert_eq!(lab.selected.as_ref(), Some(&LIVE));
    }

    #[test]
    fn dpi_theme_and_copy_keep_draft_state_and_use_real_resource_keys() {
        let mut lab = lab();
        lab.search.set_text("pending query");
        lab.set_size(IconSize::Xl);
        lab.set_dpr(2.0);
        lab.apply_theme(&Theme::light());
        assert_eq!(lab.search.text(), "pending query");
        assert!(
            lab.labels[META]
                .text()
                .contains("DPR 2.00 = 64 physical px")
        );
        lab.queue_copy(2);
        assert_eq!(
            lab.take_copy_text().as_deref(),
            Some("<Icon icon-ref=\"cell/actions/save\" size=\"32\" />")
        );
        assert!(lab.take_copy_text().is_none());
    }

    #[test]
    fn natural_height_contains_final_controls_at_target_width() {
        let mut lab = lab();
        let measured = lab.measure(LayoutConstraints::loose(Vec2::new(950.0, f32::INFINITY)));
        lab.layout(Vec2::ZERO, measured);
        assert!(lab.refresh.bounds().max.y <= lab.bounds().max.y);
        assert!(lab.repeat.bounds().max.y <= lab.bounds().max.y);
        assert!(lab.workbench.bounds().max.x <= lab.bounds().max.x);
    }

    #[test]
    fn menu_popup_and_collapse_preserve_draft_and_final_controls_across_themes() {
        let mut lab = lab();
        let lab_id = lab.id();
        let draft = lab.collapse.items_mut()[0]
            .content_mut()
            .as_any_mut()
            .downcast_mut::<TextInput>()
            .unwrap();
        draft.set_text("折叠后保留草稿");
        let draft_id = draft.id();
        let resources = lab.resources.clone();
        let mut scene = UiScene::new(lab);
        scene.set_icon_resources(resources.clone());
        let viewport = Vec2::new(950.0, 2000.0);
        for theme in [Theme::dark(), Theme::light()] {
            scene.set_theme(theme.with_reduced_motion(true)).unwrap();
            for expanded in [false, true] {
                scene
                    .with_widget_mut(lab_id, |widget| {
                        let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                        lab.collapse.set_expanded("svg", expanded);
                        lab.collapse.set_expanded("png", expanded);
                        lab.menu.set_open("resources", expanded);
                    })
                    .unwrap();
                scene.update(
                    viewport,
                    UiInput {
                        delta_seconds: 1.0,
                        ..UiInput::default()
                    },
                );
                scene.render(viewport);
                scene
                    .with_widget(lab_id, |widget| {
                        let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                        assert_eq!(input_id(&lab.collapse, "折叠后保留草稿"), Some(draft_id));
                        assert_eq!(lab.collapse.items()[0].icon_ref(), Some(&SAVE));
                        assert_eq!(lab.collapse.items()[1].icon_ref(), Some(&BITMAP));
                        assert_eq!(lab.menu.popup_bounds().is_some(), expanded);
                        if let Some(popup) = lab.menu.popup_bounds() {
                            assert!(popup.width() > 0.0 && popup.height() > 0.0);
                        }
                        assert!(
                            lab.collapse.bounds().max.y <= lab.labels[WORKSPACE].bounds().min.y
                        );
                        assert!(lab.collapse.preferred_size().y <= MENU_COLLAPSE_HEIGHT - 40.0);
                        assert!(lab.repeat.bounds().max.y <= lab.bounds().max.y);
                    })
                    .unwrap();
            }
        }
        assert_eq!(resources.borrow().stats().failures, 0);
    }

    fn find_id(widget: &dyn Widget, predicate: &dyn Fn(&dyn Widget) -> bool) -> Option<WidgetId> {
        if predicate(widget) {
            return Some(widget.id());
        }
        let mut found = None;
        widget.visit_all_children(&mut |child| {
            if found.is_none() {
                found = find_id(child, predicate);
            }
        });
        found
    }

    #[derive(Debug)]
    struct HitAncestor {
        id: WidgetId,
        kind: &'static str,
        bounds: Rect,
        clip: Option<Rect>,
    }

    /// Match the scene's retained child translation, including every scroll
    /// ancestor. Local widget bounds alone do not describe screen hit geometry.
    fn hit_ancestry(
        widget: &dyn Widget,
        target: WidgetId,
        translation: Vec2,
    ) -> Option<Vec<HitAncestor>> {
        let translate =
            |rect: Rect| Rect::from_min_max(rect.min + translation, rect.max + translation);
        let current = HitAncestor {
            id: widget.id(),
            kind: widget.type_name(),
            bounds: translate(widget.bounds()),
            clip: widget.hit_test_children_clip().map(translate),
        };
        if widget.id() == target {
            return Some(vec![current]);
        }
        let mut found = None;
        widget.visit_children(&mut |child| {
            if found.is_none() {
                found = hit_ancestry(child, target, translation + widget.children_translation());
            }
        });
        found.map(|mut path| {
            path.insert(0, current);
            path
        })
    }

    fn contains(rect: Rect, point: Vec2) -> bool {
        point.x >= rect.min.x
            && point.x <= rect.max.x
            && point.y >= rect.min.y
            && point.y <= rect.max.y
    }

    fn font_gate_diagnostics(scene: &UiScene, phase: &str, frame: Option<&eui::UiFrame>) {
        let font = scene.font_atlas();
        let font = font.borrow();
        let version = font.texture_version();
        eprintln!(
            "ICON_FONT_GATE {}",
            serde_json::json!({"phase":phase,
            "last_error":format!("{:?}",font.last_error()),
            "font_qualification":{"atlas_identity":version.identity.to_string(),"generation":version.generation,
                "content_epoch":version.content_epoch,"revision":version.revision,"dpr":font.scale_factor(),
                "registered_faces":font.font_manager().database().len(),
                "primary":format!("{:?}",font.font_manager().resolve_font(&eui::FontRequest::default())),
                "measurement_stamp":"crate-private; public texture/catalog/DPR diagnostics above"},
            "atlas_dimensions":font.texture_dimensions(),"atlas_bytes":font.texture_data().len(),
            "rasterizations":font.glyph_rasterizations(),"logical_cache":font.text_layout_cache_stats(),
            "logical_cache_memory":font.text_layout_cache_memory(),
            "backend_cache":format!("{:?}",font.font_manager().backend_cache_stats()),
            "window_focused":scene.is_window_focused(),"focus_generation":scene.focus_generation(),
            "focused_widget":format!("{:?}",scene.focused_widget()),"overlays":format!("{:?}",scene.overlay_manager().entries()),
            "frame":frame.map(|frame|serde_json::json!({"actions":frame.actions.len(),"events":frame.ui_events.len(),
                "mesh_vertices":frame.mesh.vertices.len(),"mesh_glyphs":frame.mesh.glyphs.len(),
                "mesh_changed":frame.mesh_changed,"timings":format!("{:?}",frame.timings)}))})
        );
    }

    fn click_scene_button(scene: &mut UiScene, viewport: Vec2, lab_id: WidgetId, button: WidgetId) {
        font_gate_diagnostics(scene, "click_before_render", None);
        scene.render(viewport);
        font_gate_diagnostics(scene, "click_after_render", None);
        let path = hit_ancestry(scene.root(), button, Vec2::ZERO)
            .expect("the final button must belong to the active child tree");
        let rect = path.last().unwrap().bounds;
        let position = (rect.min + rect.max) * 0.5;
        assert!(contains(Rect::from_min_max(Vec2::ZERO, viewport), position));
        for (index, ancestor) in path.iter().enumerate() {
            assert!(
                contains(ancestor.bounds, position),
                "{} bounds exclude final button at {position:?}; path={path:#?}",
                ancestor.kind
            );
            if index + 1 < path.len() {
                assert!(
                    ancestor.clip.is_none_or(|clip| contains(clip, position)),
                    "{} clip excludes final button at {position:?}; path={path:#?}",
                    ancestor.kind
                );
            }
        }
        let mut activated = false;
        let mut handled = false;
        let mut records = Vec::new();
        for pressed in [true, false] {
            let frame = scene.update(
                viewport,
                UiInput {
                    pointer: Some(PointerState {
                        position,
                        pressed,
                        released: !pressed,
                    }),
                    pointer_pressed: pressed,
                    ..UiInput::default()
                },
            );
            font_gate_diagnostics(
                scene,
                if pressed { "click_down" } else { "click_up" },
                Some(&frame),
            );
            activated |= frame
                .actions
                .iter()
                .any(|action| action.source == button && action.kind == UiActionKind::Activated);
            records.extend(frame.ui_events);
            // Keep the same action-to-model callback boundary as UiShowcase.
            if !frame.actions.is_empty() {
                handled |= scene
                    .with_widget_mut(lab_id, |widget| {
                        widget
                            .as_any_mut()
                            .downcast_mut::<IconLab>()
                            .unwrap()
                            .handle_actions(&frame.actions)
                    })
                    .unwrap();
            }
            scene.render(viewport);
        }
        assert!(
            activated,
            "no Activated action at {position:?}; path={path:#?}; events={records:#?}"
        );
        assert!(handled, "IconLab did not handle its final button action");
    }

    fn exercise_scrolled_final_buttons(scene: &mut UiScene, viewport: Vec2, lab_id: WidgetId) {
        scene.set_scale_factor(2.0);
        let (resources, refresh, repeat) =
            scene
                .with_widget_mut(lab_id, |widget| {
                    let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                    lab.set_dpr(2.0);
                    lab.search.set_text("sample");
                    assert!(lab.handle_actions(&[UiAction::new(
                        lab.search.id(),
                        UiActionKind::ValueChanged
                    )]));
                    assert_eq!(lab.visible.len(), 3);
                    lab.run_scenario(Scenario::Missing);
                    (lab.resources.clone(), lab.refresh.id(), lab.repeat.id())
                })
                .unwrap();
        scene.set_icon_resources(resources.clone());
        scene.render(viewport);
        let path = hit_ancestry(scene.root(), lab_id, Vec2::ZERO).unwrap();
        let panel_id = path
            .iter()
            .rev()
            .find(|ancestor| {
                scene
                    .with_widget(ancestor.id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Panel>()
                            .is_some_and(|panel| panel.vertical_scroll_range() > 0.0)
                    })
                    .unwrap()
            })
            .unwrap_or_else(|| panic!("the lab needs an outer scrolling Panel; path={path:#?}"))
            .id;
        scene
            .with_widget_mut(panel_id, |widget| {
                let panel = widget.as_any_mut().downcast_mut::<Panel>().unwrap();
                assert!(panel.vertical_scroll_range() > 0.0);
                panel.set_vertical_scroll_offset(panel.vertical_scroll_range());
            })
            .unwrap();
        scene.render(viewport);
        let failures = resources.borrow().stats().failures;
        assert!(
            failures > 0,
            "the missing icon request must have been prepared"
        );
        click_scene_button(scene, viewport, lab_id, refresh);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(
                    lab.labels[STATS]
                        .text()
                        .contains(&format!("失败 {failures}"))
                );
            })
            .unwrap();
        scene
            .with_widget_mut(lab_id, |widget| {
                widget
                    .as_any_mut()
                    .downcast_mut::<IconLab>()
                    .unwrap()
                    .select(Some(SAVE));
            })
            .unwrap();
        click_scene_button(scene, viewport, lab_id, repeat);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(lab.labels[STATUS].text().contains("1000"));
            })
            .unwrap();
    }

    #[test]
    fn final_buttons_activate_through_scrolled_panel_and_vbox_at_dpr_two() {
        let lab = lab();
        let lab_id = lab.id();
        let mut page = VBox::new();
        page.set_padding(Vec2::new(28.0, 26.0));
        page.set_spacing(14.0);
        page.push(Label::new("ICON RESOURCES · SVG / PNG"));
        page.push(Label::new("图标资源"));
        page.push(Label::new("分类管理、稳定引用与真实控件验证。"));
        page.push(lab);
        let mut panel = Panel::new();
        panel.set_padding(0.0);
        panel.set_spacing(0.0);
        panel.push(page);
        let mut scene = UiScene::new(panel);
        exercise_scrolled_final_buttons(&mut scene, Vec2::new(950.0, 740.0), lab_id);
    }

    fn configure_showcase_icons(showcase: &mut crate::ui::UiShowcase, viewport: Vec2) -> WidgetId {
        use eui_winit::EuiApplication;
        let scene = showcase.runtime_mut().scene_mut();
        let root_size =
            find_id(scene.root(), &|widget| widget.as_any().is::<eui::SizeBox>()).unwrap();
        scene
            .with_widget_mut(root_size, |widget| {
                let root = widget.as_any_mut().downcast_mut::<eui::SizeBox>().unwrap();
                root.set_width(Some(viewport.x));
                root.set_height(Some(viewport.y));
            })
            .unwrap();
        let tabs_id = find_id(scene.root(), &|widget| {
            widget
                .as_any()
                .downcast_ref::<TabView>()
                .is_some_and(|tabs| tabs.pages().iter().any(|page| page.title() == "图标资源"))
        })
        .unwrap();
        scene
            .with_widget_mut(tabs_id, |widget| {
                let tabs = widget.as_any_mut().downcast_mut::<TabView>().unwrap();
                let page_id = tabs
                    .pages()
                    .iter()
                    .find(|page| page.title() == "图标资源")
                    .unwrap()
                    .id();
                tabs.set_active(page_id);
            })
            .unwrap();
        find_id(scene.root(), &|widget| widget.as_any().is::<IconLab>()).unwrap()
    }

    #[test]
    fn final_buttons_activate_in_full_showcase_at_reported_web_viewport() {
        use eui_winit::EuiApplication;
        let mut showcase = crate::ui::UiShowcase::new();
        let viewport = Vec2::new(1710.0, 952.0);
        let lab_id = configure_showcase_icons(&mut showcase, viewport);
        let scene = showcase.runtime_mut().scene_mut();
        exercise_scrolled_final_buttons(scene, viewport, lab_id);
    }

    #[test]
    fn moved_panel_tab_preserves_primary_on_idle_hover_and_first_ordered_drag() {
        use eui_winit::EuiApplication;
        use input::UiInputCollector;

        let mut showcase = crate::ui::UiShowcase::new();
        let viewport = Vec2::new(1710.0, 952.0);
        let lab_id = configure_showcase_icons(&mut showcase, viewport);
        let runtime = showcase.runtime_mut();
        runtime.set_scale_factor(2.0);
        let (workbench_id, input_id_before) = runtime
            .scene_mut()
            .with_widget_mut(lab_id, |widget| {
                let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                lab.set_dpr(2.0);
                lab.search.set_text("sample");
                lab.filter_catalog();
                assert_eq!(lab.visible.len(), 3);
                let input = input_id(&lab.workbench, "移动后保留这段输入").unwrap();
                lab.move_fixture(Slot::Panel);
                assert!(lab.workbench.layout_state().primary_side_bar_visible);
                (lab.workbench.id(), input)
            })
            .unwrap();
        runtime.render(viewport);
        font_gate_diagnostics(runtime.scene(), "drag_initial_render", None);
        let scene = runtime.scene_mut();
        let path = hit_ancestry(scene.root(), lab_id, Vec2::ZERO).unwrap();
        let panel_id = path
            .iter()
            .rev()
            .find(|ancestor| {
                scene
                    .with_widget(ancestor.id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<Panel>()
                            .is_some_and(|panel| panel.vertical_scroll_range() > 0.0)
                    })
                    .unwrap()
            })
            .unwrap()
            .id;
        scene
            .with_widget_mut(panel_id, |widget| {
                let panel = widget.as_any_mut().downcast_mut::<Panel>().unwrap();
                panel.set_vertical_scroll_offset(panel.vertical_scroll_range());
            })
            .unwrap();
        scene.render(viewport);

        font_gate_diagnostics(scene, "drag_after_scroll_render", None);

        let (source, target, local_source, tab_id) = scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                let workbench_screen = hit_ancestry(scene.root(), workbench_id, Vec2::ZERO)
                    .unwrap()
                    .last()
                    .unwrap()
                    .bounds;
                let translation = workbench_screen.min - lab.workbench.bounds().min;
                let source = host(&lab.workbench, Slot::Panel)
                    .page_tab_bounds("moving")
                    .unwrap();
                let target = host(&lab.workbench, Slot::Secondary).tab_bar_bounds();
                let local_source = (source.min + source.max) * 0.5;
                (
                    local_source + translation,
                    (target.min + target.max) * 0.5 + translation,
                    local_source,
                    host(&lab.workbench, Slot::Panel).tab_id(),
                )
            })
            .unwrap();
        assert!(contains(Rect::from_min_max(Vec2::ZERO, viewport), source));
        assert!(contains(Rect::from_min_max(Vec2::ZERO, viewport), target));
        let mut collector = UiInputCollector::default();
        for (stage, cursor) in [("idle", None), ("hover", Some(source))] {
            if let Some(position) = cursor {
                collector.pointer_moved(position);
            }
            let frame =
                runtime.update_with_input(viewport, &collector.next_frame_with_delta(cursor, 0.0));
            font_gate_diagnostics(runtime.scene(), stage, Some(&frame));
            runtime.scene().with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                let activity = lab.workbench.activity_bar().unwrap().as_any()
                    .downcast_ref::<ActivityBar>().unwrap();
                assert!(lab.workbench.layout_state().primary_side_bar_visible,
                    "Primary unexpectedly collapsed during {stage}; activity visible={} active={:?}; events={:#?}",
                    activity.sidebar_visible(), activity.active_key(), frame.ui_events);
            }).unwrap();
        }
        collector.primary_pressed();
        let down = runtime.update_with_input(
            viewport,
            &collector.next_frame_with_delta(Some(source), 0.0),
        );
        font_gate_diagnostics(runtime.scene(), "ordered_drag_down", Some(&down));
        assert!(down.ui_events.iter().any(|record| record.event.target == tab_id
            && matches!(record.event.kind, eui::UiEventKind::Pointer(pointer)
                if pointer.kind == eui::PointerEventKind::Down && pointer.position == local_source)),
            "Down must target the actual moved Panel tab; events={:#?}", down.ui_events);
        collector.pointer_moved(source + Vec2::new(15.0, -12.0));
        collector.pointer_moved(target);
        let moving = runtime.update_with_input(
            viewport,
            &collector.next_frame_with_delta(Some(target), 0.0),
        );
        assert!(
            runtime
                .scene()
                .overlay_manager()
                .entries()
                .iter()
                .any(|entry| {
                    entry.owner == workbench_id && entry.kind == eui::OverlayKind::DragPreview
                }),
            "the first ordered move must produce a ghost; events={:#?}",
            moving.ui_events
        );
        collector.primary_released();
        let released = runtime.update_with_input(
            viewport,
            &collector.next_frame_with_delta(Some(target), 0.0),
        );
        assert!(
            released
                .actions
                .iter()
                .any(|action| action.source == workbench_id && action.kind == UiActionKind::Moved),
            "release actions={:?}",
            released.actions
        );
        runtime
            .scene()
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(lab.workbench.layout_state().primary_side_bar_visible);
                assert!(
                    !host(&lab.workbench, Slot::Panel)
                        .pages()
                        .iter()
                        .any(|page| page.key == "moving")
                );
                let secondary = host(&lab.workbench, Slot::Secondary);
                let page = secondary
                    .pages()
                    .iter()
                    .find(|page| page.key == "moving")
                    .unwrap();
                assert!(
                    matches!(page.icon.as_ref(), Some(ActivityIcon::Ref(icon)) if *icon == COLOR)
                );
                assert_eq!(
                    input_id(secondary, "移动后保留这段输入"),
                    Some(input_id_before)
                );
            })
            .unwrap();
    }
    #[test]
    fn menu_gallery_button_filters_nine_real_icons_and_keeps_size_selection_and_copy_actions() {
        let mut lab = lab();
        lab.search.set_text("no-such-icon-before-menu-gallery");
        lab.filter_catalog();
        assert!(lab.visible.is_empty());
        let lab_id = lab.id();
        let quick = lab.menu_gallery.id();
        let viewport = Vec2::new(1200., 1000.);
        let mut scene = UiScene::new(lab);
        click_scene_button(&mut scene, viewport, lab_id, quick);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert!(lab.search.text().is_empty());
                assert_eq!(lab.category.value(), Some("menu"));
                assert_eq!(lab.visible.len(), 9);
                assert!(lab.visible.iter().all(|index| {
                    lab.catalog[*index]
                        .descriptor
                        .key
                        .as_str()
                        .starts_with("cell/menu/")
                }));
                assert_eq!(lab.size, IconSize::Lg);
                assert_eq!(lab.size.pixels(), 24);
                assert_eq!(
                    lab.selected.as_ref(),
                    Some(&cell_icons::builtin::menu::GRID_2X2)
                );
            })
            .unwrap();
        let long_key = cell_icons::builtin::menu::MAGNIFYING_GLASS_CHART;
        let catalog_button = scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                lab.catalog
                    .iter()
                    .find(|item| item.descriptor.key.as_str() == long_key.as_str())
                    .unwrap()
                    .button
                    .id()
            })
            .unwrap();
        click_scene_button(&mut scene, viewport, lab_id, catalog_button);
        for size in SIZES {
            let button = scene
                .with_widget(lab_id, |widget| {
                    let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                    lab.size_buttons
                        .iter()
                        .find(|(value, _)| *value == size)
                        .unwrap()
                        .1
                        .id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, button);
            scene
                .with_widget(lab_id, |widget| {
                    let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                    assert_eq!(lab.visible.len(), 9);
                    assert_eq!(lab.size, size);
                    assert_eq!(lab.selected.as_ref(), Some(&long_key));
                    assert!(
                        lab.labels[KEY].text().contains(long_key.as_str()),
                        "details must show the complete key rather than the shortened catalog label"
                    );
                })
                .unwrap();
            for index in 0..3 {
                let copy = scene
                    .with_widget(lab_id, |widget| {
                        widget
                            .as_any()
                            .downcast_ref::<IconLab>()
                            .unwrap()
                            .copy_buttons[index]
                            .id()
                    })
                    .unwrap();
                click_scene_button(&mut scene, viewport, lab_id, copy);
                scene.with_widget_mut(lab_id, |widget| {
                    let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                    let expected = match index {
                        0 => long_key.to_string(),
                        1 => format!("Icon::from_ref(IconRef::from_static(\"{long_key}\")).size(IconSize::{size:?})"),
                        _ => format!("<Icon icon-ref=\"{long_key}\" size=\"{}\" />", size.pixels()),
                    };
                    assert_eq!(lab.take_copy_text(), Some(expected));
                    assert!(lab.take_copy_text().is_none(), "the host clipboard request is consumed exactly once");
                }).unwrap();
            }
        }
    }
    #[test]
    fn function_gallery_filters_four_canonical_icons_and_copies_real_size_selections() {
        use cell_icons::builtin::editor as icons;
        let expected = [
            icons::FUNCTION,
            icons::FUNCTION_PURE,
            icons::FUNCTION_ASYNC,
            icons::INSTANCE_VARIABLE,
        ];
        let mut lab = lab();
        lab.search.set_text("not-a-function-icon");
        lab.category.set_value(Some("menu"));
        lab.filter_catalog();
        assert!(lab.visible.is_empty());
        let lab_id = lab.id();
        let button = lab.function_gallery.id();
        let viewport = Vec2::new(1200., 1000.);
        let mut scene = UiScene::new(lab);
        click_scene_button(&mut scene, viewport, lab_id, button);
        scene
            .with_widget(lab_id, |widget| {
                let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                assert_eq!(lab.visible.len(), 4);
                let actual: BTreeSet<_> = lab
                    .visible
                    .iter()
                    .map(|index| lab.catalog[*index].descriptor.key.clone())
                    .collect();
                assert_eq!(actual, expected.iter().cloned().collect());
                assert_eq!(lab.size, IconSize::Lg);
                assert_eq!(lab.selected.as_ref(), Some(&icons::FUNCTION));
                assert_eq!(lab.category.value(), Some(""));
            })
            .unwrap();
        for (key, size) in expected.into_iter().zip(SIZES) {
            let select = scene
                .with_widget(lab_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<IconLab>()
                        .unwrap()
                        .catalog
                        .iter()
                        .find(|item| item.descriptor.key == key)
                        .unwrap()
                        .button
                        .id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, select);
            let resize = scene
                .with_widget(lab_id, |widget| {
                    widget
                        .as_any()
                        .downcast_ref::<IconLab>()
                        .unwrap()
                        .size_buttons
                        .iter()
                        .find(|(candidate, _)| *candidate == size)
                        .unwrap()
                        .1
                        .id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, resize);
            let copy = scene
                .with_widget(lab_id, |widget| {
                    let lab = widget.as_any().downcast_ref::<IconLab>().unwrap();
                    assert_eq!(lab.visible.len(), 4);
                    assert_eq!(lab.size, size);
                    assert_eq!(lab.selected.as_ref(), Some(&key));
                    assert!(lab.labels[KEY].text().contains(key.as_str()));
                    lab.copy_buttons[2].id()
                })
                .unwrap();
            click_scene_button(&mut scene, viewport, lab_id, copy);
            scene
                .with_widget_mut(lab_id, |widget| {
                    let lab = widget.as_any_mut().downcast_mut::<IconLab>().unwrap();
                    assert_eq!(
                        lab.take_copy_text(),
                        Some(format!(
                            "<Icon icon-ref=\"{key}\" size=\"{}\" />",
                            size.pixels()
                        ))
                    );
                    assert!(lab.take_copy_text().is_none());
                })
                .unwrap();
        }
    }
}
