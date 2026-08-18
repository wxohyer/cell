use eui::widgets::ScrollView;
use eui::{
    Checkbox, ColorPicker, ContextMenu, ContextMenuStyle, DeclarativeError, Divider,
    DividerOrientation, HBox, Image, ImageStyle, Label, LabelStyle, MenuItem, Modal, ModalStyle,
    Panel, Popconfirm, Popover, PopoverStyle, ProgressBar, RadioButton, Select, Text, TextStyle,
    VBox, WidgetFactoryRegistry, WidgetRef, Window, WrapBox,
};
use eui_components::{
    EditorWorkspaceShell, EditorWorkspaceShellStyle, LogEntry, LogKind, LogView, StatOverlay,
    WorkspaceChrome, WorkspacePane,
};
use math::{Color32, Vec2};

const TEXT: Color32 = Color32::from_rgb(231, 237, 245);
const MUTED: Color32 = Color32::from_rgb(147, 160, 178);
const ACCENT: Color32 = Color32::from_rgb(63, 178, 255);
const SURFACE: Color32 = Color32::from_rgb(26, 31, 39);
const BORDER: Color32 = Color32::from_rgb(58, 69, 83);

pub fn register_factories(registry: &mut WidgetFactoryRegistry) {
    registry.register("GeneralNative", |_, _| factory(build_general_native()));
    registry.register(
        "NavigationNative",
        |_, _| factory(build_navigation_native()),
    );
    registry.register("DataEntryNative", |_, _| factory(build_data_entry_native()));
    registry.register("DataDisplayNative", |_, _| {
        factory(build_data_display_native())
    });
    registry.register("FeedbackNative", |_, _| factory(build_feedback_native()));
    registry.register("LayoutNative", |_, _| factory(build_layout_native()));
    registry.register("LogViewPreview", |_, _| factory(build_log_view()));
    registry.register("LiveStatOverlay", |_, _| {
        factory(Box::new(StatOverlay::new()))
    });
    registry.register("WorkspaceShellPreview", |_, _| {
        factory(build_workspace_shell())
    });
}

fn factory(widget: WidgetRef) -> Result<WidgetRef, DeclarativeError> {
    Ok(widget)
}

fn build_general_native() -> WidgetRef {
    let mut root = row();

    let mut text_card = card("Text · Rust API");
    text_card.push(Text::new(
        "Heading / body / caption / code",
        TextStyle {
            color: TEXT,
            font_size: 14.0,
        },
    ));
    text_card.push(caption("Text 使用通用文本管线。"));
    root.push(text_card);

    let mut image_card = card("Image · empty state");
    let mut image = Image::new(None);
    *image.style_mut() = ImageStyle {
        background: Some(Color32::from_rgb(17, 22, 29)),
        desired_size: Some(Vec2::new(180.0, 72.0)),
        min_size: Some(Vec2::new(180.0, 72.0)),
        ..ImageStyle::default()
    };
    image_card.push(image);
    image_card.push(caption("未绑定资源时保持显式空态。"));
    root.push(image_card);

    let mut divider_card = card("Divider");
    divider_card.push(Label::new("上方内容"));
    divider_card.push(Divider::new(DividerOrientation::Horizontal));
    divider_card.push(Label::new("下方内容"));
    root.push(divider_card);
    Box::new(root)
}

fn build_navigation_native() -> WidgetRef {
    let mut root = row();
    let mut menu_card = card("ContextMenu · Rust API");
    let mut menu = ContextMenu::new(ContextMenuStyle {
        min_width: 220.0,
        font_size: 13.0,
        background: Color32::from_rgb(34, 42, 52),
        border_color: Some(BORDER),
        text_color: TEXT,
        highlight_color: Color32::from_rgb(38, 58, 74),
        ..ContextMenuStyle::default()
    });
    menu.add_item(MenuItem::new("新建组件示例"));
    menu.add_item(MenuItem::new("复制 Rust API"));
    let mut disabled = MenuItem::new("未实现的平台操作");
    disabled.enabled = false;
    menu.add_item(disabled);
    menu.set_visible(true);
    menu_card.push(menu);
    root.push(menu_card);

    let mut note = card("Navigation coverage");
    note.push(caption("Menu / Dropdown / TabView / SegmentedControl"));
    note.push(caption("在本页上方使用声明式 XML 构建。"));
    note.push(caption("ContextMenu 保持 Rust API 边界。"));
    root.push(note);
    Box::new(root)
}

fn build_data_entry_native() -> WidgetRef {
    let mut root = row();

    let mut selection = card("Checkbox / RadioButton");
    let mut checked = Checkbox::new("显示布局边界");
    checked.set_checked(true);
    selection.push(checked);
    selection.push(Checkbox::new("启用 reduced-motion"));
    let mut radio_a = RadioButton::new("Compact");
    radio_a.set_selected(true);
    selection.push(radio_a);
    selection.push(RadioButton::new("Comfortable"));
    root.push(selection);

    let mut select_card = card("Select");
    let mut select = Select::new(vec![
        "Desktop".to_owned(),
        "Web".to_owned(),
        "All targets".to_owned(),
    ]);
    select.set_selected(Some(0));
    select_card.push(select);
    select_card.push(caption("单值选择与展开浮层。"));
    root.push(select_card);

    let mut color_card = card("ColorPicker");
    let mut picker = ColorPicker::new();
    picker.set_color(ACCENT);
    picker.set_presets(vec![
        ACCENT,
        Color32::from_rgb(88, 216, 139),
        Color32::from_rgb(242, 184, 75),
        Color32::from_rgb(235, 93, 100),
    ]);
    color_card.push(picker);
    color_card.push(caption("Palette / Hue / Alpha / presets"));
    root.push(color_card);
    Box::new(root)
}

fn build_data_display_native() -> WidgetRef {
    let mut root = row();
    let mut progress_card = card("ProgressBar · Rust API");
    let mut progress = ProgressBar::new(0.0, 100.0);
    progress.set_value(68.0);
    progress.style_mut().preferred_size = Vec2::new(320.0, 24.0);
    progress.style_mut().fill_color = ACCENT;
    progress_card.push(progress);
    progress_card.push(caption("68% · determinate state"));
    root.push(progress_card);

    let mut note = card("Data display coverage");
    note.push(caption("Badge / ListView / TreeView"));
    note.push(caption("Inspector / DetailsPanel / Collapse"));
    note.push(caption("以上控件由本页声明式示例覆盖。"));
    root.push(note);
    Box::new(root)
}

fn build_feedback_native() -> WidgetRef {
    let mut root = Panel::new();
    root.set_padding(0.0);
    root.set_spacing(0.0);
    root.style_mut().background = None;
    root.style_mut().border_color = None;
    root.style_mut().shadow = None;

    let mut content = VBox::new();
    content.set_spacing(14.0);
    content.set_padding(Vec2::ZERO);
    let mut overlays = row();

    let mut popover_card = card("Popover");
    let mut popover = Popover::with_style(
        "浮层准确指向触发器；点击外部关闭。",
        PopoverStyle {
            size: Vec2::new(240.0, 112.0),
            background_color: Color32::from_rgb(34, 42, 52),
            text_color: TEXT,
            border_color: Some(BORDER),
            shadow: None,
            ..PopoverStyle::default()
        },
    );
    popover.set_visible(true);
    popover_card.push(popover);
    overlays.push(popover_card);

    let mut confirm_card = card("Popconfirm");
    let mut confirm = Popconfirm::new("确认清除当前视觉验收记录？");
    confirm.set_button_labels("确认", "取消");
    confirm.set_visible(true);
    confirm_card.push(confirm);
    overlays.push(confirm_card);
    content.push(overlays);

    let mut modal_card = card("Modal");
    modal_card.push(chip("Scene overlay · hidden by default"));
    modal_card.push(caption(
        "Modal 实例挂载在 Panel 的浮层槽位；由应用状态打开，避免阻塞 Showcase。",
    ));
    content.push(modal_card);
    root.push(content);

    let modal_content = Box::new(Label::with_style(
        "Modal 内容区",
        LabelStyle {
            text_color: TEXT,
            background: Some(SURFACE),
            border_color: Some(BORDER),
            padding: Vec2::new(18.0, 14.0),
            min_size: Some(Vec2::new(360.0, 72.0)),
            ..LabelStyle::default()
        },
    ));
    let mut modal = Modal::with_style(
        modal_content,
        ModalStyle {
            content_padding: Vec2::splat(16.0),
            ..ModalStyle::default()
        },
    );
    modal.set_visible(false);
    root.push(modal);
    Box::new(root)
}

fn build_layout_native() -> WidgetRef {
    let mut root = row();

    let mut wrap_card = card("WrapBox");
    let mut wrap = WrapBox::new();
    wrap.set_padding(Vec2::splat(4.0));
    wrap.set_spacing(Vec2::new(6.0, 6.0));
    for name in ["Canvas", "Dock", "Grid", "HBox", "VBox", "Panel"] {
        wrap.push(chip(name));
    }
    wrap_card.push(wrap);
    root.push(wrap_card);

    let mut scroll_content = VBox::new();
    scroll_content.set_spacing(4.0);
    for row_index in 1..=8 {
        scroll_content.push(caption(format!("ScrollView row {row_index:02}")));
    }
    let mut scroll = ScrollView::with_content(Box::new(scroll_content));
    scroll.set_padding(Vec2::splat(8.0));
    scroll.set_allow_vertical_scroll(true);
    let mut scroll_card = card("ScrollView");
    scroll_card.push(scroll);
    root.push(scroll_card);

    let mut window = Window::new("Window · floating panel");
    window.set_size(Vec2::new(300.0, 170.0));
    window.set_resizable(true);
    window
        .content_mut()
        .push(caption("标题栏、折叠、关闭与缩放。"));
    window.content_mut().push(chip("Window content"));
    root.push(window);
    Box::new(root)
}

fn build_log_view() -> WidgetRef {
    let mut log = LogView::new();
    log.set_rows([
        LogEntry::new(1, LogKind::Command, "cargo test -p ui_showcase"),
        LogEntry::new(2, LogKind::Success, "declarative document built"),
        LogEntry::new(3, LogKind::Pending, "desktop visual review waiting"),
        LogEntry::new(4, LogKind::Info, "Web acceptance is tracked separately"),
        LogEntry::new(5, LogKind::Error, "example error row for palette review"),
    ]);
    Box::new(log)
}

fn build_workspace_shell() -> WidgetRef {
    let pane = |title: &str, content: &str| {
        WorkspacePane::new(
            title,
            Box::new(Label::with_style(
                content,
                LabelStyle {
                    text_color: MUTED,
                    padding: Vec2::new(12.0, 10.0),
                    font_size: 11.0,
                    ..LabelStyle::default()
                },
            )),
        )
    };
    let mut style = EditorWorkspaceShellStyle::default();
    style.preferred_size = Vec2::new(920.0, 330.0);
    style.left_width = 180.0;
    style.right_width = 220.0;
    style.compact_left_width = 160.0;
    style.compact_right_width = 190.0;
    let shell = EditorWorkspaceShell::new(
        pane("Library", "组件树\nGeneral\nData Entry\nFeedback"),
        pane("Preview", "EditorWorkspaceShell 中央预览区"),
        pane("Inspector", "Theme: Dark\nScale: 100%\nPlatform: Desktop"),
    )
    .with_style(style)
    .with_chrome(WorkspaceChrome {
        menu_text: "File    View    Tools    Help".to_owned(),
        title: "Composite Workspace Preview".to_owned(),
        target: "Desktop".to_owned(),
        status_left: "eui_components".to_owned(),
        status_right: "review".to_owned(),
    });
    Box::new(shell)
}

fn row() -> HBox {
    let mut row = HBox::new();
    row.set_spacing(14.0);
    row.set_padding(Vec2::ZERO);
    row
}

fn card(title: impl Into<String>) -> Panel {
    let mut card = Panel::new();
    card.set_padding(14.0);
    card.set_spacing(10.0);
    card.style_mut().background = Some(SURFACE);
    card.style_mut().border_color = Some(BORDER);
    card.style_mut().shadow = None;
    card.push(section(title));
    card
}

fn section(text: impl Into<String>) -> Label {
    Label::with_style(
        text,
        LabelStyle {
            text_color: TEXT,
            padding: Vec2::ZERO,
            font_size: 14.0,
            ..LabelStyle::default()
        },
    )
}

fn caption(text: impl Into<String>) -> Label {
    Label::with_style(
        text,
        LabelStyle {
            text_color: MUTED,
            padding: Vec2::new(0.0, 2.0),
            font_size: 11.0,
            ..LabelStyle::default()
        },
    )
}

fn chip(text: impl Into<String>) -> Label {
    Label::with_style(
        text,
        LabelStyle {
            text_color: TEXT,
            background: Some(Color32::from_rgb(35, 43, 53)),
            border_color: Some(BORDER),
            padding: Vec2::new(10.0, 6.0),
            font_size: 11.0,
            ..LabelStyle::default()
        },
    )
}
