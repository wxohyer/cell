//! IconLab 状态更新、场景切换与图标明细面板构建方法实现。

use super::*;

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

    pub(super) fn set_status(&mut self, message: impl Into<String>) {
        self.labels[STATUS].set_text(message);
    }

    pub(super) fn filter_catalog(&mut self) {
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

    pub(super) fn set_size(&mut self, size: IconSize) {
        self.size = size;
        self.preview = self.preview.clone().size(size);
        for item in &mut self.catalog {
            item.icon = item.icon.clone().size(size);
        }
        self.refresh_detail();
        self.refresh_button_styles();
    }

    pub(super) fn select(&mut self, reference: Option<IconRef>) {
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

    pub(super) fn refresh_detail(&mut self) {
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

    pub(super) fn queue_copy(&mut self, kind: usize) {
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

    pub(super) fn fixture_descriptor(&self, source: &IconRef) -> Option<IconDescriptor> {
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

    pub(super) fn ensure_live_pack(&mut self) {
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

    pub(super) fn run_scenario(&mut self, scenario: Scenario) {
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

    pub(super) fn repeat_requests(&mut self) {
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

    pub(super) fn refresh_stats(&mut self) {
        let resources = self.resources.borrow();
        let gpu = resources.stats();
        let registry = resources.registry();
        let registry = registry.borrow();
        let cpu = registry.stats();
        self.labels[STATS].set_text(format!("解析 {} · raster {} · hits {} · 源 {:.1} KiB · CPU {:.1} KiB\n图集绑定 {} · 图集 {:.1} KiB · 待准备 {} · 失败 {} · registry revision {}",cpu.parses,cpu.rasterizations,cpu.cache_hits,cpu.source_bytes as f32/1024.0,cpu.raster_bytes as f32/1024.0,gpu.bindings,gpu.atlas_bytes as f32/1024.0,gpu.pending,gpu.failures,registry.revision()));
    }

    pub(super) fn move_fixture(&mut self, target: Slot) {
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

    pub(super) fn refresh_button_styles(&mut self) {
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

    pub(super) fn columns(width: f32) -> usize {
        ((width / 156.0).floor() as usize).clamp(1, 8)
    }
    pub(super) fn height(&self, width: f32) -> f32 {
        1132.0
            + MENU_COLLAPSE_HEIGHT
            + self.visible.len().div_ceil(Self::columns(width)).max(1) as f32 * 42.0
    }

    pub(super) fn visit_fixed(&self, visitor: &mut dyn FnMut(&dyn Widget)) {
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
    pub(super) fn visit_fixed_mut(&mut self, visitor: &mut dyn FnMut(&mut dyn Widget)) {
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

