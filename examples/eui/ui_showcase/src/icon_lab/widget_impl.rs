//! IconLab 对 Widget 与 WidgetSurface 的实现及工作台布局辅助函数。

use super::*;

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
    fn widget_policy(&self) -> eui::WidgetPolicy {
        eui::WidgetPolicy {
            layout_support: eui::LayoutSupport::Slot,
            ..eui::WidgetPolicy::DEFAULT
        }
    }
    fn as_surface(&self) -> Option<&dyn eui::WidgetSurface> {
        Some(self)
    }
    fn as_surface_mut(&mut self) -> Option<&mut dyn eui::WidgetSurface> {
        Some(self)
    }
}

impl eui::WidgetSurface for IconLab {
    fn measure_with(&self, input: eui::MeasureInput) -> Vec2 {
        self.measure(input.constraints)
    }
    fn arrange_in_slot(&mut self, rect: Rect) {
        self.layout(rect.min, rect.size());
    }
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

pub(super) fn place(widget: &mut dyn Widget, x: f32, y: f32, width: f32, height: f32) {
    widget.layout(Vec2::new(x, y), Vec2::new(width.max(0.0), height));
}
pub(super) fn short_text(value: &str, max: usize) -> String {
    let mut chars = value.chars();
    let mut text: String = chars.by_ref().take(max).collect();
    if chars.next().is_some() {
        text.push('…');
    }
    text
}
pub(super) fn live_pack(descriptor: IconDescriptor) -> IconPack {
    IconPack {
        namespace: "icon-lab".into(),
        icons: vec![descriptor],
        aliases: Vec::new(),
    }
}

pub(super) fn host(workbench: &Workbench, slot: Slot) -> &SideBarHost {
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
pub(super) fn host_mut(workbench: &mut Workbench, slot: Slot) -> &mut SideBarHost {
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

pub(super) fn build_workbench() -> Workbench {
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

