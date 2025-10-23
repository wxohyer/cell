use crate::runtime::DemoUi;
use eui::{
    Button, ButtonEvent, Checkbox, CheckboxEvent, ColorPicker, ColorPickerPart, ContextMenu, Frame,
    FrameContainer, GridPanel, HBox, Image, ImageDrawType, ImageFit, ImageNineSlice, ImageSource,
    ImageStyle, ImageTiling, InputNumber, InputNumberEvent, Label, LabelStyle, ListItem,
    ListItemId, ListView, MenuItem, MenuItemId, MessageCenter, MessageEntry, MessageEvent,
    MessageKind, Modal, ModalEvent, Panel, Popconfirm, PopconfirmEvent, Popover, PopoverEvent,
    ProgressBar, RadioButton, RadioButtonEvent, Renderer, SegmentedControl, SegmentedEvent,
    SizeBox, Slider, StrokeStyle, Style, Switch, SwitchEvent, Text, TextInput, TextStyle, TreeNode,
    TreeNodeId, TreeView, UiFrame, UiRuntime, UniformGridPanel, VBox, Widget, WidgetId, Window,
    WrapBox,
};
use input::UiInputFrame;
use log::info;
use math::{Color32, CornerRadii, Rect, Stroke, Vec2};
use render::UiDebugMode;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

const UI_RENDER_PIPELINE_OPTIONS: [(UiDebugMode, &str); 3] = [
    (UiDebugMode::Normal, "标准填充"),
    (UiDebugMode::Wireframe, "线框调试"),
    (UiDebugMode::Overlay, "填充 + 线框"),
];

/// 测试界面：封装控件树与交互逻辑，模拟 UE5 UMG 式的保留模式 UI。
pub struct TestUi {
    runtime: UiRuntime,
    button_id: WidgetId,
    button_status_label_id: WidgetId,
    slider_id: WidgetId,
    slider_status_label_id: WidgetId,
    slider_value: f32,
    progress_bar_id: WidgetId,
    progress_status_label_id: WidgetId,
    text_input_id: WidgetId,
    text_input_status_label_id: WidgetId,
    context_menu_id: WidgetId,
    context_menu_status_label_id: WidgetId,
    context_menu_items: Vec<(MenuItemId, String)>,
    context_menu_visible: bool,
    checkbox_music_id: WidgetId,
    checkbox_news_id: WidgetId,
    checkbox_status_label_id: WidgetId,
    checkbox_music_checked: bool,
    checkbox_news_checked: bool,
    radio_keyboard_id: WidgetId,
    radio_gamepad_id: WidgetId,
    radio_status_label_id: WidgetId,
    radio_selected: Option<WidgetId>,
    segmented_id: WidgetId,
    segmented_status_label_id: WidgetId,
    segmented_labels: Vec<String>,
    segmented_selected: Option<usize>,
    render_mode_segmented_id: WidgetId,
    render_mode_status_label_id: WidgetId,
    render_mode_selected: UiDebugMode,
    color_picker_id: WidgetId,
    color_picker_status_label_id: WidgetId,
    color_picker_color: Color32,
    color_picker_last_part: Option<ColorPickerPart>,
    switch_id: WidgetId,
    switch_status_label_id: WidgetId,
    switch_state: bool,
    input_number_id: WidgetId,
    input_number_status_label_id: WidgetId,
    popover_toggle_button_id: WidgetId,
    popover_status_label_id: WidgetId,
    popover_id: WidgetId,
    popover_visible: bool,
    popconfirm_button_id: WidgetId,
    popconfirm_status_label_id: WidgetId,
    popconfirm_id: WidgetId,
    message_center_id: WidgetId,
    message_button_id: WidgetId,
    message_status_label_id: WidgetId,
    message_count: u32,
    layout_modal_status_label_id: WidgetId,
    layout_modal_open_button_id: WidgetId,
    layout_modal_close_button_id: WidgetId,
    layout_modal_id: WidgetId,
    window_status_label_id: WidgetId,
    window_reopen_button_id: WidgetId,
    window_id: WidgetId,
    list_view_id: WidgetId,
    list_status_label_id: WidgetId,
    list_items: Vec<(ListItemId, String)>,
    list_selected: Option<ListItemId>,
    list_hovered: Option<ListItemId>,
    tree_view_id: WidgetId,
    tree_status_label_id: WidgetId,
    tree_toggle_status_label_id: WidgetId,
    tree_labels: HashMap<TreeNodeId, String>,
    tree_selected: Option<TreeNodeId>,
    tree_last_toggled: Option<(TreeNodeId, bool)>,
    last_size: Option<Vec2>,
}

impl TestUi {
    pub fn new() -> Self {
        let font =
            eui::FontAtlas::from_bytes(include_bytes!("../../../eui/assets/fonts/simsun.ttf"));
        let mut panel = Panel::new();
        panel.set_padding(24.0);
        panel.set_spacing(18.0);

        let mut title_style = TextStyle::default();
        title_style.font_size = 32.0;
        panel.push(Text::new("EUI 控件测试", title_style));

        let mut info_style = TextStyle::default();
        info_style.font_size = 16.0;
        info_style.color = Color32::from_rgb(200, 200, 210);
        panel.push(Text::new(
            "使用鼠标和键盘尝试下面的控件交互。按钮可切换菜单显示，文本框支持键盘输入。",
            info_style,
        ));

        let images = eui::UiTextureAtlas::default_shared();
        let (photo_handle, photo_size, nine_patch_handle, nine_patch_size, stripe_handle) = {
            let mut atlas = images.borrow_mut();

            let photo_bytes = include_bytes!("../assets/test_image.png");
            let photo = image::load_from_memory(photo_bytes)
                .expect("embedded demo image")
                .to_rgba8();
            let (photo_w, photo_h) = photo.dimensions();
            let photo_pixels = photo.into_raw();
            let photo_handle = atlas.insert_rgba8(photo_w, photo_h, &photo_pixels);

            let nine_bytes = include_bytes!("../assets/nine_patch.png");
            let nine = image::load_from_memory(nine_bytes)
                .expect("embedded nine-patch image")
                .to_rgba8();
            let (nine_w, nine_h) = nine.dimensions();
            let nine_pixels = nine.into_raw();
            let nine_handle = atlas.insert_rgba8(nine_w, nine_h, &nine_pixels);

            let mut stripe_pixels = Vec::with_capacity(6 * 6 * 4);
            for y in 0..6 {
                let bright = (y % 2) == 0;
                let color = if bright {
                    [120u8, 130, 220, 255]
                } else {
                    [38u8, 44, 92, 255]
                };
                for _ in 0..6 {
                    stripe_pixels.extend_from_slice(&color);
                }
            }
            let stripes = atlas.insert_rgba8(6, 6, &stripe_pixels);

            (
                photo_handle,
                Vec2::new(photo_w as f32, photo_h as f32),
                nine_handle,
                Vec2::new(nine_w as f32, nine_h as f32),
                stripes,
            )
        };

        panel.push(Label::new("图片控件演示"));
        let mut image_row = HBox::new();
        image_row.set_spacing(24.0);

        let mut photo_block = VBox::new();
        photo_block.set_spacing(6.0);
        photo_block.push(Label::new("等比缩放"));
        let mut photo_style = ImageStyle::default();
        photo_style.desired_size = Some(Vec2::new(220.0, 160.0));
        photo_style.draw = ImageDrawType::Simple(ImageFit::Contain);
        photo_style.background = Some(Color32::from_rgb(26, 30, 42));
        let photo_image = Image::with_style(
            Some(ImageSource::new(photo_handle, photo_size)),
            photo_style,
        );
        photo_block.push(photo_image);
        image_row.push(photo_block);

        let mut nine_block = VBox::new();
        nine_block.set_spacing(6.0);
        nine_block.push(Label::new("九宫格填充"));
        let mut nine_style = ImageStyle::default();
        nine_style.desired_size = Some(Vec2::new(220.0, 140.0));
        nine_style.draw = ImageDrawType::NineSlice(ImageNineSlice {
            left: 18.0,
            right: 18.0,
            top: 18.0,
            bottom: 18.0,
            fill_center: true,
        });
        nine_style.background = Some(Color32::from_rgb(18, 24, 34));
        let nine_image = Image::with_style(
            Some(ImageSource::new(nine_patch_handle, nine_patch_size)),
            nine_style,
        );
        nine_block.push(nine_image);
        image_row.push(nine_block);

        let mut nine_outline_block = VBox::new();
        nine_outline_block.set_spacing(6.0);
        nine_outline_block.push(Label::new("九宫格边框"));
        let mut nine_outline_style = ImageStyle::default();
        nine_outline_style.desired_size = Some(Vec2::new(220.0, 140.0));
        nine_outline_style.draw = ImageDrawType::NineSlice(ImageNineSlice {
            left: 18.0,
            right: 18.0,
            top: 18.0,
            bottom: 18.0,
            fill_center: false,
        });
        nine_outline_style.background = Some(Color32::from_rgb(16, 20, 30));
        nine_outline_style.tint = Color32::from_rgb(210, 225, 255);
        let nine_outline_image = Image::with_style(
            Some(ImageSource::new(nine_patch_handle, nine_patch_size)),
            nine_outline_style,
        );
        nine_outline_block.push(nine_outline_image);
        image_row.push(nine_outline_block);

        let mut tiled_block = VBox::new();
        tiled_block.set_spacing(6.0);
        tiled_block.push(Label::new("平铺纹理"));
        let mut tiled_style = ImageStyle::default();
        tiled_style.desired_size = Some(Vec2::new(220.0, 96.0));
        tiled_style.draw = ImageDrawType::Tiled(ImageTiling {
            tile_size: None,
            spacing: Vec2::new(4.0, 4.0),
            offset: Vec2::ZERO,
        });
        tiled_style.background = Some(Color32::from_rgb(24, 28, 40));
        let tiled_image = Image::with_style(
            Some(ImageSource::new(stripe_handle, Vec2::splat(6.0))),
            tiled_style,
        );
        tiled_block.push(tiled_image);
        image_row.push(tiled_block);

        panel.add_child(Box::new(image_row));

        let button_status_label_id = panel.push(Label::new("按钮事件：尚未发生"));
        let button_id = panel.push(Button::new("点击切换上下文菜单"));

        let slider_value = 50.0;
        let slider_status_label_id = panel.push(Label::new(format!("滑杆数值：{slider_value:.0}")));
        let mut slider = Slider::new(0.0, 100.0);
        slider.set_value(slider_value);
        slider.set_step(Some(5.0));
        let slider_id = panel.push(slider);

        let progress_status_label_id =
            panel.push(Label::new(format!("进度条：{slider_value:.0}%")));
        let mut progress_bar = ProgressBar::new(0.0, 1.0);
        progress_bar.set_value(slider_value / 100.0);
        let progress_bar_id = panel.push(progress_bar);

        let text_input_status_label_id = panel.push(Label::new("输入内容：<空>（回车提交）"));
        let mut text_input = TextInput::new();
        text_input.set_placeholder("点击这里输入文本");
        let text_input_id = panel.push(text_input);

        let context_menu_status_label_id =
            panel.push(Label::new("上下文菜单：已打开（点击条目或点击面板外关闭）"));
        let mut context_menu = ContextMenu::new(eui::ContextMenuStyle::default());
        let mut context_menu_items = Vec::new();
        for (label, enabled) in [
            ("新建项目", true),
            ("保存更改", true),
            ("删除项目（禁用）", false),
        ] {
            let mut item = MenuItem::new(label);
            item.enabled = enabled;
            let item_id = item.id;
            context_menu_items.push((item_id, label.to_string()));
            context_menu.add_item(item);
        }
        context_menu.set_visible(true);
        let context_menu_id = panel.push(context_menu);

        // Frame 测试：展示 Frame::window 默认样式和阴影效果。
        panel.push(Label::new("Frame 容器：展示带阴影的窗口样式"));
        let style = Style::default();
        let frame_preview = FramePreview::new(
            "Frame::window 默认样式",
            "使用 Style::default() 的窗口 Frame，演示圆角、描边与柔和阴影。",
            Frame::window(&style),
        );
        panel.add_child(Box::new(frame_preview));

        panel.push(Label::new("复选框：切换下面的选项查看状态更新"));
        let checkbox_music_id = panel.push(Checkbox::new("启用音乐提示音"));
        let checkbox_news_id = panel.push(Checkbox::new("接收更新通知"));
        let checkbox_status_label_id = panel.push(Label::new("复选框：音乐 关闭；通知 关闭"));

        panel.push(Label::new("单选按钮：选择一种控制方式"));
        let radio_keyboard_id = panel.push(RadioButton::new("键盘控制"));
        let radio_gamepad_id = panel.push(RadioButton::new("手柄控制"));
        let radio_status_label_id = panel.push(Label::new("单选按钮：当前未选择"));

        panel.push(Label::new("分段控件：切换界面主题预设"));
        let segmented_options = ["浅色主题", "深色主题", "自动跟随系统"];
        let segmented_labels = segmented_options
            .iter()
            .map(|label| label.to_string())
            .collect::<Vec<_>>();
        let segmented_id = panel.push(SegmentedControl::new(segmented_options));
        let segmented_status_label_id = panel.push(Label::new("分段控件：当前选择 <未初始化>"));

        panel.push(Label::new("渲染调试：切换 UI 渲染管线模式"));
        let render_mode_segmented =
            SegmentedControl::new(UI_RENDER_PIPELINE_OPTIONS.iter().map(|(_, label)| *label));
        let render_mode_segmented_id = panel.push(render_mode_segmented);
        let initial_render_label = Self::render_mode_label(UiDebugMode::Normal);
        let render_mode_status_label_id =
            panel.push(Label::new(format!("UI 渲染模式：{initial_render_label}")));

        panel.push(Label::new("颜色选择器：调整自定义主题颜色"));
        let mut color_picker = ColorPicker::new();
        let color_picker_color = Color32::from_rgba_unmultiplied(120, 180, 255, 255);
        color_picker.set_color(color_picker_color);
        let color_picker_id = panel.push(color_picker);
        let color_picker_status_label_id =
            panel.push(Label::new("颜色选择器：当前颜色 <未初始化>"));

        panel.push(Label::new("Ant Design 风格扩展控件"));
        let mut ant_box = VBox::new();
        ant_box.set_spacing(12.0);

        let mut switch_row = HBox::new();
        switch_row.set_spacing(12.0);
        switch_row.push(Label::new("开关："));
        let switch_id = switch_row.push(Switch::new());
        let switch_status_label_id = switch_row.push(Label::new("开关状态：关闭"));
        ant_box.add_child(Box::new(switch_row));

        let mut number_row = HBox::new();
        number_row.set_spacing(12.0);
        number_row.push(Label::new("数字输入："));
        let input_number = InputNumber::new();
        let input_number_id = number_row.push(input_number);
        let input_number_status_label_id = number_row.push(Label::new("数字输入：当前值 0"));
        ant_box.add_child(Box::new(number_row));

        let mut popover_row = HBox::new();
        popover_row.set_spacing(12.0);
        let popover_toggle_button_id = popover_row.push(Button::new("切换 Popover"));
        let popover_status_label_id = popover_row.push(Label::new("Popover：隐藏"));
        ant_box.add_child(Box::new(popover_row));

        let mut confirm_row = HBox::new();
        confirm_row.set_spacing(12.0);
        let popconfirm_button_id = confirm_row.push(Button::new("弹出确认"));
        let popconfirm_status_label_id = confirm_row.push(Label::new("Popconfirm：等待触发"));
        ant_box.add_child(Box::new(confirm_row));

        let mut message_row = HBox::new();
        message_row.set_spacing(12.0);
        let message_button_id = message_row.push(Button::new("发送消息"));
        let message_status_label_id = message_row.push(Label::new("消息：尚未触发"));
        ant_box.add_child(Box::new(message_row));

        panel.add_child(Box::new(ant_box));

        let mut popover = Popover::new("用于展示额外说明的气泡提示。");
        popover.set_title(Some("Popover 提示".to_string()));
        popover.set_visible(false);
        let popover_id = panel.add_child(Box::new(popover));

        let mut popconfirm = Popconfirm::new("请确认是否继续执行该操作。");
        popconfirm.set_visible(false);
        let popconfirm_id = panel.add_child(Box::new(popconfirm));

        let message_center_id = panel.add_child(Box::new(MessageCenter::new()));

        panel.push(Label::new("列表控件：展示常用资产类型"));
        let list_status_label_id = panel.push(Label::new("列表控件：当前未选择；悬停 <无>"));
        let mut list_view = ListView::new();
        let mut list_items = Vec::new();
        for label in ["关卡蓝图", "粒子系统", "音频混合器", "材质实例", "虚幻日志"]
        {
            let item = ListItem::new(label);
            list_items.push((item.id, label.to_string()));
            list_view.add_item(item);
        }
        let list_view_id = panel.push(list_view);

        panel.push(Label::new("树控件：展开层级结构"));
        let tree_status_label_id = panel.push(Label::new("树控件：当前未选择节点"));
        let tree_toggle_status_label_id = panel.push(Label::new("树控件：最近展开/折叠：<无>"));
        let mut tree_view = TreeView::new();
        let mut tree_labels = HashMap::new();

        let mut world_settings = TreeNode::new("世界设置");
        world_settings.add_child(TreeNode::new("时间与天气"));
        world_settings.add_child(TreeNode::new("世界音效"));

        let mut rendering = TreeNode::new("渲染管线");
        let post_process = TreeNode::new("后期处理");
        let mut lighting = TreeNode::new("灯光");
        lighting.add_child(TreeNode::new("主方向光"));
        lighting.add_child(TreeNode::new("全局光照"));
        let mut materials = TreeNode::new("材质");
        materials.add_child(TreeNode::new("地表材质"));
        materials.add_child(TreeNode::new("角色材质"));
        rendering.add_child(post_process);
        rendering.add_child(lighting);
        rendering.add_child(materials);

        let mut gameplay = TreeNode::new("游戏框架");
        gameplay.add_child(TreeNode::new("输入映射"));
        gameplay.add_child(TreeNode::new("角色组件"));

        tree_view.add_root(world_settings);
        tree_view.add_root(rendering);
        tree_view.add_root(gameplay);

        fn collect_tree_labels(node: &TreeNode, labels: &mut HashMap<TreeNodeId, String>) {
            labels.insert(node.id, node.label.clone());
            for child in &node.children {
                collect_tree_labels(child, labels);
            }
        }

        for node in tree_view.roots() {
            collect_tree_labels(node, &mut tree_labels);
        }
        let tree_view_id = panel.push(tree_view);

        panel.push(Label::new("布局容器：UMG 风格排列示例"));

        let layout_preview_frame = Frame::none()
            .with_fill(Some(Color32::from_rgb(249, 250, 255)))
            .with_stroke(Some(Stroke::new(1.0, Color32::from_rgb(214, 220, 235))))
            .with_rounding(CornerRadii::same(18.0));

        let card_frame = Frame::none()
            .with_fill(Some(Color32::from_rgb(255, 255, 255)))
            .with_stroke(Some(Stroke::new(1.0, Color32::from_rgb(223, 228, 243))))
            .with_rounding(CornerRadii::same(14.0));

        let mut layout_preview_content = VBox::new();
        layout_preview_content.set_padding(Vec2::new(20.0, 20.0));
        layout_preview_content.set_spacing(18.0);

        layout_preview_content.push(layout_body_label(
            "VBox：垂直堆叠信息卡片，保持段落之间的间距。",
        ));
        let mut vbox_card = VBox::new();
        vbox_card.set_padding(Vec2::new(16.0, 16.0));
        vbox_card.set_spacing(8.0);
        vbox_card.push(layout_colored_label(
            "项目概览",
            Color32::from_rgb(42, 51, 73),
        ));
        vbox_card.push(layout_body_label(
            "使用 VBox 可以快速构建标题、描述与操作的纵向布局。",
        ));
        layout_preview_content.add_child(Box::new(FrameContainer::new(
            card_frame,
            Box::new(vbox_card),
        )));

        layout_preview_content.push(layout_colored_label(
            "HBox：将多个操作按钮置于同一行，保持一致的间距。",
            Color32::from_rgb(72, 83, 104),
        ));
        let mut hbox_card = HBox::new();
        hbox_card.set_padding(Vec2::new(16.0, 16.0));
        hbox_card.set_spacing(12.0);
        hbox_card.push(Button::new("保存"));
        hbox_card.push(Button::new("发布"));
        hbox_card.push(Button::new("更多设置"));
        layout_preview_content.add_child(Box::new(FrameContainer::new(
            card_frame,
            Box::new(hbox_card),
        )));

        layout_preview_content.push(layout_colored_label(
            "WrapBox：根据可用宽度自动换行的标签集合。",
            Color32::from_rgb(72, 83, 104),
        ));
        let mut wrap_card = WrapBox::new();
        wrap_card.set_padding(Vec2::new(16.0, 16.0));
        wrap_card.set_spacing(Vec2::new(10.0, 10.0));
        for (label, color) in [
            ("蓝图", Color32::from_rgb(221, 236, 255)),
            ("动画", Color32::from_rgb(228, 244, 255)),
            ("音频", Color32::from_rgb(240, 252, 255)),
            ("材质", Color32::from_rgb(235, 246, 255)),
            ("UI", Color32::from_rgb(230, 242, 255)),
            ("脚本", Color32::from_rgb(224, 238, 255)),
        ] {
            wrap_card.push(make_layout_chip(label, color));
        }
        layout_preview_content.add_child(Box::new(FrameContainer::new(
            card_frame,
            Box::new(wrap_card),
        )));

        layout_preview_content.push(layout_colored_label(
            "UniformGridPanel：以固定单元尺寸排列预设模块。",
            Color32::from_rgb(72, 83, 104),
        ));
        let mut uniform_grid = UniformGridPanel::new();
        uniform_grid.set_padding(Vec2::new(16.0, 16.0));
        uniform_grid.set_spacing(Vec2::new(12.0, 12.0));
        for (index, (label, color)) in [
            ("照明", Color32::from_rgb(246, 250, 255)),
            ("环境", Color32::from_rgb(240, 248, 255)),
            ("后期", Color32::from_rgb(236, 244, 255)),
            ("音效", Color32::from_rgb(242, 248, 255)),
        ]
        .iter()
        .enumerate()
        {
            let row = index / 2;
            let column = index % 2;
            uniform_grid.add_child(make_layout_tile(label, *color), row, column);
        }
        layout_preview_content.add_child(Box::new(FrameContainer::new(
            card_frame,
            Box::new(uniform_grid),
        )));

        layout_preview_content.push(layout_colored_label(
            "GridPanel：灵活对齐属性与数值，支持自由列宽。",
            Color32::from_rgb(72, 83, 104),
        ));
        let mut grid_panel = GridPanel::new();
        grid_panel.set_padding(Vec2::new(16.0, 16.0));
        grid_panel.set_spacing(Vec2::new(12.0, 6.0));
        let property_rows = [
            ("制作人", "Alex Chen"),
            ("上次修改", "2 小时前"),
            ("目标平台", "PC / PS5"),
            ("版本", "1.3.0-preview"),
        ];
        for (row, (label, value)) in property_rows.iter().enumerate() {
            grid_panel.add_child(
                layout_colored_label(label, Color32::from_rgb(92, 104, 125)),
                row,
                0,
            );
            let mut value_box = SizeBox::new();
            value_box.set_padding(Vec2::new(8.0, 4.0));
            value_box.set_min_width(Some(160.0));
            value_box.set_child(Box::new(layout_colored_label(
                value,
                Color32::from_rgb(44, 54, 77),
            )));
            grid_panel.add_child(value_box, row, 1);
        }
        layout_preview_content.add_child(Box::new(FrameContainer::new(
            card_frame,
            Box::new(grid_panel),
        )));

        let layout_modal_status_label_id = layout_preview_content.push(layout_body_label(
            "布局 Modal：当前关闭（点击下方按钮预览居中内容）",
        ));
        let layout_modal_open_button_id =
            layout_preview_content.push(Button::new("打开布局容器 Modal"));

        let layout_preview =
            FrameContainer::new(layout_preview_frame, Box::new(layout_preview_content));
        panel.add_child(Box::new(layout_preview));

        let mut modal_content = VBox::new();
        modal_content.set_padding(Vec2::new(24.0, 24.0));
        modal_content.set_spacing(12.0);
        modal_content.push(layout_colored_label(
            "布局容器 Modal",
            Color32::from_rgb(34, 44, 68),
        ));
        modal_content.push(layout_body_label(
            "Modal 覆盖全屏，并将内容居中显示。点击背景或下方按钮可关闭。",
        ));
        let layout_modal_close_button_id = modal_content.push(Button::new("关闭 Modal"));

        let framed_modal = FrameContainer::new(card_frame, Box::new(modal_content));
        let mut modal = Modal::new(Box::new(framed_modal));
        modal.set_visible(false);
        {
            let style = modal.style_mut();
            style.overlay_color = Color32::from_rgba_unmultiplied(15, 23, 42, 180);
            style.content_padding = Vec2::splat(80.0);
        }

        let window_status_label_id = panel.push(Label::new(
            "窗口事件：无；当前状态：展开，位置 (220, 110)，大小 360×260",
        ));
        let window_reopen_button_id = panel.push(Button::new("重新打开测试窗口"));

        let mut window = Window::new("窗口交互演示");
        window.set_position(Vec2::new(220.0, 110.0));
        window.set_size(Vec2::new(360.0, 260.0));
        {
            let content = window.content_mut();
            content.push(Label::new("拖动标题栏可以移动窗口。"));
            content.push(Label::new("点击折叠按钮可展开/折叠内容。"));
            content.push(Label::new(
                "拖拽右下角改变大小，关闭后可用上方按钮重新打开。",
            ));
        }
        let window_id = panel.push(window);

        let layout_modal_id = panel.add_child(Box::new(modal));

        let scene =
            eui::UiScene::with_shared_resources(panel, Rc::new(RefCell::new(font)), images.clone());
        let runtime = UiRuntime::new(scene);

        let mut ui = Self {
            runtime,
            button_id,
            button_status_label_id,
            slider_id,
            slider_status_label_id,
            slider_value,
            progress_bar_id,
            progress_status_label_id,
            text_input_id,
            text_input_status_label_id,
            context_menu_id,
            context_menu_status_label_id,
            context_menu_items,
            context_menu_visible: true,
            checkbox_music_id,
            checkbox_news_id,
            checkbox_status_label_id,
            checkbox_music_checked: false,
            checkbox_news_checked: false,
            radio_keyboard_id,
            radio_gamepad_id,
            radio_status_label_id,
            radio_selected: None,
            segmented_id,
            segmented_status_label_id,
            segmented_labels,
            segmented_selected: None,
            render_mode_segmented_id,
            render_mode_status_label_id,
            render_mode_selected: UiDebugMode::Normal,
            color_picker_id,
            color_picker_status_label_id,
            color_picker_color,
            color_picker_last_part: None,
            switch_id,
            switch_status_label_id,
            switch_state: false,
            input_number_id,
            input_number_status_label_id,
            popover_toggle_button_id,
            popover_status_label_id,
            popover_id,
            popover_visible: false,
            popconfirm_button_id,
            popconfirm_status_label_id,
            popconfirm_id,
            message_center_id,
            message_button_id,
            message_status_label_id,
            message_count: 0,
            layout_modal_status_label_id,
            layout_modal_open_button_id,
            layout_modal_close_button_id,
            layout_modal_id,
            window_status_label_id,
            window_reopen_button_id,
            window_id,
            list_view_id,
            list_status_label_id,
            list_items,
            list_selected: None,
            list_hovered: None,
            tree_view_id,
            tree_status_label_id,
            tree_toggle_status_label_id,
            tree_labels,
            tree_selected: None,
            tree_last_toggled: None,
            last_size: None,
        };

        if let Some(radio) = ui.widget_mut::<RadioButton>(ui.radio_keyboard_id) {
            radio.set_selected(true);
        }
        ui.radio_selected = Some(ui.radio_keyboard_id);
        ui.update_radio_status_label();
        ui.update_checkbox_status_label();
        ui.segmented_selected = Some(0);
        ui.update_segmented_status_label();
        ui.update_render_mode_status_label();
        ui.update_color_picker_status_label();
        ui.update_window_label(None);
        ui.update_list_status_label();
        ui.update_tree_status_label();
        ui.update_tree_toggle_label();
        ui.set_label_text(ui.switch_status_label_id, "开关状态：关闭");
        ui.set_label_text(ui.input_number_status_label_id, "数字输入：当前值 0");
        ui.set_label_text(ui.popover_status_label_id, "Popover：隐藏");
        ui.set_label_text(ui.popconfirm_status_label_id, "Popconfirm：等待触发");
        ui.set_label_text(ui.message_status_label_id, "消息：尚未触发");

        ui
    }

    pub fn font_atlas(&self) -> eui::SharedFontAtlas {
        self.runtime.font_atlas()
    }

    pub fn image_atlas(&self) -> eui::SharedImageAtlas {
        self.runtime.image_atlas()
    }

    pub fn apply_input(&mut self, input: &UiInputFrame) {
        input.apply(&mut self.runtime);
    }

    pub fn update(&mut self, size: Vec2) -> UiFrame {
        self.last_size = Some(size);
        self.runtime.update(size)
    }

    pub fn render(&mut self, size: Vec2) -> math::UiMesh {
        self.runtime.render(size)
    }

    pub fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        let mut ui_changed = false;

        for (id, event) in &frame.button_events {
            if *id == self.button_id {
                match event {
                    ButtonEvent::Pressed => {
                        ui_changed |=
                            self.set_label_text(self.button_status_label_id, "按钮事件：按下");
                        info!("Button pressed");
                    }
                    ButtonEvent::Released => {
                        ui_changed |=
                            self.set_label_text(self.button_status_label_id, "按钮事件：释放");
                        info!("Button released");
                    }
                    ButtonEvent::Clicked => {
                        ui_changed |=
                            self.set_label_text(self.button_status_label_id, "按钮事件：点击");
                        self.context_menu_visible = !self.context_menu_visible;
                        let status = if self.context_menu_visible {
                            "上下文菜单：已打开（点击条目或点击外部关闭）"
                        } else {
                            "上下文菜单：已关闭（点击按钮重新打开）"
                        };
                        ui_changed |=
                            self.set_label_text(self.context_menu_status_label_id, status);
                        info!(
                            "Button clicked, context menu visible: {}",
                            self.context_menu_visible
                        );
                    }
                    ButtonEvent::None => {}
                }
            } else if *id == self.window_reopen_button_id {
                if matches!(event, ButtonEvent::Clicked) {
                    let mut summary = "窗口事件：保持当前状态".to_string();
                    if let Some(window) = self.widget_mut::<Window>(self.window_id) {
                        let was_open = window.is_open();
                        let was_collapsed = window.is_collapsed();
                        if !was_open {
                            window.set_open(true);
                            window.set_collapsed(false);
                            summary = "窗口事件：重新打开窗口".to_string();
                            info!("Window reopened via button");
                        } else if was_collapsed {
                            window.set_collapsed(false);
                            summary = "窗口事件：展开窗口".to_string();
                            info!("Window expanded via button");
                        } else {
                            info!("Window reopen button clicked but window already visible");
                        }
                    }
                    ui_changed |= self.update_window_label(Some(summary));
                }
            } else if *id == self.layout_modal_open_button_id {
                if matches!(event, ButtonEvent::Clicked) {
                    if let Some(modal) = self.widget_mut::<Modal>(self.layout_modal_id) {
                        if !modal.is_visible() {
                            modal.set_visible(true);
                            ui_changed = true;
                        }
                    }
                    ui_changed |= self.set_label_text(
                        self.layout_modal_status_label_id,
                        "布局 Modal：通过按钮打开（点击背景或内部按钮关闭）",
                    );
                    info!("Layout modal opened via button");
                }
            } else if *id == self.layout_modal_close_button_id {
                if matches!(event, ButtonEvent::Clicked) {
                    if let Some(modal) = self.widget_mut::<Modal>(self.layout_modal_id) {
                        if modal.is_visible() {
                            modal.set_visible(false);
                            ui_changed = true;
                        }
                    }
                    ui_changed |= self.set_label_text(
                        self.layout_modal_status_label_id,
                        "布局 Modal：通过内部按钮关闭",
                    );
                    info!("Layout modal closed via internal button");
                }
            } else if *id == self.popover_toggle_button_id {
                if matches!(event, ButtonEvent::Clicked) {
                    let new_visible = !self.popover_visible;
                    if let Some(popover) = self.widget_mut::<Popover>(self.popover_id) {
                        popover.set_visible(new_visible);
                        ui_changed = true;
                    }
                    self.popover_visible = new_visible;
                    let status = if self.popover_visible {
                        "Popover：显示中"
                    } else {
                        "Popover：隐藏"
                    };
                    ui_changed |= self.set_label_text(self.popover_status_label_id, status);
                    info!("Popover visibility toggled: {}", self.popover_visible);
                }
            } else if *id == self.popconfirm_button_id {
                if matches!(event, ButtonEvent::Clicked) {
                    if let Some(popconfirm) = self.widget_mut::<Popconfirm>(self.popconfirm_id) {
                        popconfirm.set_visible(true);
                        ui_changed = true;
                    }
                    ui_changed |= self
                        .set_label_text(self.popconfirm_status_label_id, "Popconfirm：等待操作");
                    info!("Popconfirm opened");
                }
            } else if *id == self.message_button_id {
                if matches!(event, ButtonEvent::Clicked) {
                    self.message_count += 1;
                    let count = self.message_count;
                    if let Some(center) = self.widget_mut::<MessageCenter>(self.message_center_id) {
                        let mut entry = MessageEntry::new(
                            format!("这是第 {} 条全局提示", count),
                            MessageKind::Info,
                        );
                        entry.remaining = None;
                        center.push(entry);
                        ui_changed = true;
                    }
                    ui_changed |= self.set_label_text(
                        self.message_status_label_id,
                        format!("消息：已发送 {} 条", count),
                    );
                    info!("Global message triggered count: {}", count);
                }
            }
        }

        for (id, event) in &frame.modal_events {
            if *id == self.layout_modal_id {
                if *event == ModalEvent::Dismissed {
                    ui_changed |= self.set_label_text(
                        self.layout_modal_status_label_id,
                        "布局 Modal：点击背景关闭",
                    );
                    info!("Layout modal dismissed via background tap");
                }
            }
        }

        for (id, response) in &frame.slider_events {
            if *id == self.slider_id {
                if response.drag_started {
                    ui_changed |= self.set_label_text(
                        self.slider_status_label_id,
                        format!("滑杆事件：开始拖动（当前 {:.0}）", self.slider_value),
                    );
                    info!("Slider drag started");
                }

                if response.changed {
                    self.slider_value = response.value;
                    ui_changed |= self.set_label_text(
                        self.slider_status_label_id,
                        format!("滑杆数值：{:.0}", self.slider_value),
                    );

                    let progress = (self.slider_value / 100.0).clamp(0.0, 1.0);
                    if let Some(bar) = self.widget_mut::<ProgressBar>(self.progress_bar_id) {
                        let current = bar.value();
                        if (current - progress).abs() > f32::EPSILON {
                            bar.set_value(progress);
                            ui_changed = true;
                        }
                    }

                    ui_changed |= self.set_label_text(
                        self.progress_status_label_id,
                        format!("进度条：{:.0}%", self.slider_value),
                    );

                    info!("Slider changed to {:.1}", self.slider_value);
                }

                if response.drag_ended {
                    ui_changed |= self.set_label_text(
                        self.slider_status_label_id,
                        format!("滑杆事件：拖动结束（当前 {:.0}）", self.slider_value),
                    );
                    info!("Slider drag ended at {:.1}", self.slider_value);
                }
            }
        }

        for (id, event) in &frame.text_input_events {
            if *id == self.text_input_id {
                if event.changed {
                    let text = self.text_input_content().unwrap_or_default();
                    let message = if text.is_empty() {
                        "输入内容：<空>".to_string()
                    } else {
                        format!("输入内容：{text}")
                    };
                    ui_changed |= self.set_label_text(self.text_input_status_label_id, message);
                    info!("Text input changed to: {}", text);
                }

                if event.submitted {
                    let text = self.text_input_content().unwrap_or_default();
                    let message = if text.is_empty() {
                        "输入内容：<空>（已提交）".to_string()
                    } else {
                        format!("输入内容：{text}（已提交）")
                    };
                    ui_changed |= self.set_label_text(self.text_input_status_label_id, message);
                    info!("Text input submitted: {}", text);
                }

                if event.focus_requested {
                    info!("Text input requested focus");
                }
            }
        }

        for (id, event) in &frame.switch_events {
            if *id == self.switch_id {
                if let SwitchEvent::Changed(state) = event {
                    self.switch_state = *state;
                    let status = if *state {
                        "开关状态：开启"
                    } else {
                        "开关状态：关闭"
                    };
                    ui_changed |= self.set_label_text(self.switch_status_label_id, status);
                    info!("Switch toggled: {}", state);
                }
            }
        }

        for (id, event) in &frame.input_number_events {
            if *id == self.input_number_id {
                match event {
                    InputNumberEvent::Changed(value) => {
                        ui_changed |= self.set_label_text(
                            self.input_number_status_label_id,
                            format!("数字输入：当前值 {:.2}", value),
                        );
                        info!("InputNumber changed: {:.3}", value);
                    }
                    InputNumberEvent::Submitted(value) => {
                        ui_changed |= self.set_label_text(
                            self.input_number_status_label_id,
                            format!("数字输入：提交 {:.2}", value),
                        );
                        info!("InputNumber submitted: {:.3}", value);
                    }
                    InputNumberEvent::None => {}
                }
            }
        }

        for (id, event) in &frame.popover_events {
            if *id == self.popover_id {
                if matches!(event, PopoverEvent::Dismissed) {
                    self.popover_visible = false;
                    ui_changed |=
                        self.set_label_text(self.popover_status_label_id, "Popover：隐藏");
                    info!("Popover dismissed via background");
                }
            }
        }

        for (id, event) in &frame.popconfirm_events {
            if *id == self.popconfirm_id {
                let status = match event {
                    PopconfirmEvent::Confirmed => {
                        info!("Popconfirm confirmed");
                        "Popconfirm：已确认"
                    }
                    PopconfirmEvent::Cancelled => {
                        info!("Popconfirm cancelled");
                        "Popconfirm：已取消"
                    }
                    PopconfirmEvent::Dismissed => {
                        info!("Popconfirm dismissed");
                        "Popconfirm：点击外部关闭"
                    }
                    PopconfirmEvent::None => continue,
                };
                ui_changed |= self.set_label_text(self.popconfirm_status_label_id, status);
            }
        }

        for (id, event) in &frame.message_events {
            if *id == self.message_center_id {
                if let MessageEvent::Closed(_) = event {
                    ui_changed |=
                        self.set_label_text(self.message_status_label_id, "消息：手动关闭一条");
                    info!("Message closed by user");
                }
            }
        }

        for (id, event) in &frame.context_menu_events {
            if *id == self.context_menu_id {
                if let Some(highlighted) = event.highlighted {
                    if let Some(label) = self
                        .context_menu_label(highlighted)
                        .map(|label| label.to_string())
                    {
                        ui_changed |= self.set_label_text(
                            self.context_menu_status_label_id,
                            format!("上下文菜单：悬停 {label}"),
                        );
                        info!("Context menu highlight: {}", label);
                    }
                }

                if let Some(selected) = event.selected {
                    if let Some(label) = self
                        .context_menu_label(selected)
                        .map(|label| label.to_string())
                    {
                        ui_changed |= self.set_label_text(
                            self.context_menu_status_label_id,
                            format!("上下文菜单：选择了 {label}"),
                        );
                        info!("Context menu selected: {}", label);
                    }
                }

                if event.dismissed {
                    self.context_menu_visible = false;
                    ui_changed |= self.set_label_text(
                        self.context_menu_status_label_id,
                        "上下文菜单：已关闭（点击按钮重新打开）",
                    );
                    info!("Context menu dismissed");
                }
            }
        }

        for (id, event) in &frame.list_events {
            if *id == self.list_view_id {
                let mut needs_update = false;
                if event.selection_changed {
                    self.list_selected = event.selected;
                    needs_update = true;
                    if let Some(selected) = event.selected {
                        info!("List view selected: {}", self.list_label(selected));
                    } else {
                        info!("List view selection cleared");
                    }
                }
                if event.hover_changed {
                    self.list_hovered = event.hovered;
                    needs_update = true;
                    if let Some(hovered) = event.hovered {
                        info!("List view hovered: {}", self.list_label(hovered));
                    }
                }
                if needs_update {
                    ui_changed |= self.update_list_status_label();
                }
            }
        }

        let mut tree_status_dirty = false;
        for (id, event) in &frame.tree_events {
            if *id == self.tree_view_id {
                if event.selection_changed {
                    self.tree_selected = event.selected;
                    tree_status_dirty = true;
                    if let Some(selected) = event.selected {
                        info!("Tree view selected: {}", self.tree_label(selected));
                    } else {
                        info!("Tree view selection cleared");
                    }
                }
                if let Some((node, expanded)) = event.toggled {
                    self.tree_last_toggled = Some((node, expanded));
                    ui_changed |= self.update_tree_toggle_label();
                    tree_status_dirty = true;
                    info!(
                        "Tree view toggled: {} -> {}",
                        self.tree_label(node),
                        if expanded { "展开" } else { "折叠" }
                    );
                }
            }
        }

        if tree_status_dirty {
            if let Some(tree) = self.widget_mut::<TreeView>(self.tree_view_id) {
                self.tree_selected = tree.selected();
            }
            ui_changed |= self.update_tree_status_label();
        }

        for (id, event) in &frame.checkbox_events {
            if *id == self.checkbox_music_id {
                if let CheckboxEvent::Changed(value) = event {
                    if self.checkbox_music_checked != *value {
                        self.checkbox_music_checked = *value;
                        ui_changed |= self.update_checkbox_status_label();
                        info!("Music checkbox changed: {}", value);
                    }
                }
            } else if *id == self.checkbox_news_id {
                if let CheckboxEvent::Changed(value) = event {
                    if self.checkbox_news_checked != *value {
                        self.checkbox_news_checked = *value;
                        ui_changed |= self.update_checkbox_status_label();
                        info!("News checkbox changed: {}", value);
                    }
                }
            }
        }

        for (id, event) in &frame.radio_button_events {
            if (*id == self.radio_keyboard_id || *id == self.radio_gamepad_id)
                && *event == RadioButtonEvent::Selected
            {
                if self.radio_selected != Some(*id) {
                    if let Some(previous) = self.radio_selected {
                        if previous != *id {
                            if let Some(radio) = self.widget_mut::<RadioButton>(previous) {
                                if radio.is_selected() {
                                    radio.set_selected(false);
                                    ui_changed = true;
                                }
                            }
                        }
                    }
                    self.radio_selected = Some(*id);
                    ui_changed |= self.update_radio_status_label();
                    let label = if *id == self.radio_keyboard_id {
                        "键盘控制"
                    } else {
                        "手柄控制"
                    };
                    info!("Radio button selected: {label}");
                }
            }
        }

        for (id, event) in &frame.segmented_events {
            if *id == self.segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    if self.segmented_selected != Some(*index) {
                        self.segmented_selected = Some(*index);
                        ui_changed |= self.update_segmented_status_label();
                        if let Some(label) = self.segmented_labels.get(*index) {
                            info!("Segmented control selected: {label}");
                        }
                    }
                }
            } else if *id == self.render_mode_segmented_id {
                if let SegmentedEvent::SelectionChanged { index, .. } = event {
                    if let Some(mode) = Self::render_mode_from_index(*index) {
                        if self.render_mode_selected != mode {
                            self.render_mode_selected = mode;
                            ui_changed |= self.update_render_mode_status_label();
                            let label = Self::render_mode_label(mode);
                            info!("UI render mode changed: {label}");
                        }
                    }
                }
            }
        }

        for (id, event) in &frame.color_picker_events {
            if *id == self.color_picker_id && event.changed {
                self.color_picker_color = event.color;
                self.color_picker_last_part = event.part;
                ui_changed |= self.update_color_picker_status_label();
                let hex = Self::color_to_hex(event.color);
                let part = match event.part {
                    Some(ColorPickerPart::Palette) => "色盘",
                    Some(ColorPickerPart::Hue) => "色相",
                    Some(ColorPickerPart::Alpha) => "透明度",
                    None => "外部设置",
                };
                info!("Color picker changed: {hex}（来源：{part}）");
            }
        }

        for (id, event) in &frame.window_events {
            if *id == self.window_id {
                let mut details = Vec::new();
                if event.moved {
                    details.push("移动窗口".to_string());
                }
                if event.resized {
                    details.push("调整大小".to_string());
                }
                if let Some(collapsed) = event.collapsed {
                    if collapsed {
                        details.push("折叠内容".to_string());
                    } else {
                        details.push("展开内容".to_string());
                    }
                }
                if event.closed {
                    details.push("关闭窗口（使用按钮重新打开）".to_string());
                }

                let event_text = if details.is_empty() {
                    "窗口事件：无".to_string()
                } else {
                    format!("窗口事件：{}", details.join("，"))
                };
                ui_changed |= self.update_window_label(Some(event_text));

                if event.moved {
                    if let Some((_, _, position, _)) = self.window_snapshot() {
                        info!("Window moved to ({:.1}, {:.1})", position.x, position.y);
                    }
                }
                if event.resized {
                    if let Some((_, _, _, size)) = self.window_snapshot() {
                        info!("Window resized to {:.1}x{:.1}", size.x, size.y);
                    }
                }
                if let Some(collapsed) = event.collapsed {
                    if collapsed {
                        info!("Window collapsed");
                    } else {
                        info!("Window expanded");
                    }
                }
                if event.closed {
                    info!("Window closed");
                }
            }
        }

        ui_changed |= self.apply_context_menu_visibility();

        if ui_changed {
            self.render(size)
        } else {
            frame.mesh
        }
    }

    fn widget_mut<T: 'static>(&mut self, id: WidgetId) -> Option<&mut T> {
        let widget = self.runtime.scene_mut().widget_mut(id)?;
        widget.as_any_mut().downcast_mut::<T>()
    }

    fn set_label_text(&mut self, id: WidgetId, text: impl Into<String>) -> bool {
        let new_text = text.into();
        if let Some(label) = self.widget_mut::<Label>(id) {
            if label.text() != new_text {
                label.set_text(new_text);
                return true;
            }
        }
        false
    }

    fn update_checkbox_status_label(&mut self) -> bool {
        let music = if self.checkbox_music_checked {
            "开启"
        } else {
            "关闭"
        };
        let news = if self.checkbox_news_checked {
            "开启"
        } else {
            "关闭"
        };
        self.set_label_text(
            self.checkbox_status_label_id,
            format!("复选框：音乐 {music}；通知 {news}"),
        )
    }

    fn update_radio_status_label(&mut self) -> bool {
        let message = match self.radio_selected {
            Some(id) if id == self.radio_keyboard_id => "单选按钮：当前选择 键盘控制".to_string(),
            Some(id) if id == self.radio_gamepad_id => "单选按钮：当前选择 手柄控制".to_string(),
            _ => "单选按钮：当前未选择".to_string(),
        };
        self.set_label_text(self.radio_status_label_id, message)
    }

    fn update_segmented_status_label(&mut self) -> bool {
        let message = if let Some(index) = self.segmented_selected {
            if let Some(label) = self.segmented_labels.get(index) {
                format!("分段控件：当前选择 {label}")
            } else {
                "分段控件：当前选择 <未知选项>".to_string()
            }
        } else {
            "分段控件：当前未选择".to_string()
        };
        self.set_label_text(self.segmented_status_label_id, message)
    }

    fn update_render_mode_status_label(&mut self) -> bool {
        let label = Self::render_mode_label(self.render_mode_selected);
        self.set_label_text(
            self.render_mode_status_label_id,
            format!("UI 渲染模式：{label}"),
        )
    }

    fn render_mode_from_index(index: usize) -> Option<UiDebugMode> {
        UI_RENDER_PIPELINE_OPTIONS.get(index).map(|(mode, _)| *mode)
    }

    fn render_mode_label(mode: UiDebugMode) -> &'static str {
        UI_RENDER_PIPELINE_OPTIONS
            .iter()
            .find(|(candidate, _)| *candidate == mode)
            .map(|(_, label)| *label)
            .unwrap_or("标准填充")
    }

    fn update_color_picker_status_label(&mut self) -> bool {
        let hex = Self::color_to_hex(self.color_picker_color);
        let part = match self.color_picker_last_part {
            Some(ColorPickerPart::Palette) => "（来源：色盘）",
            Some(ColorPickerPart::Hue) => "（来源：色相）",
            Some(ColorPickerPart::Alpha) => "（来源：透明度）",
            None => "（来源：初始值）",
        };
        self.set_label_text(
            self.color_picker_status_label_id,
            format!("颜色选择器：当前颜色 {hex}{part}"),
        )
    }

    fn update_list_status_label(&mut self) -> bool {
        let selected = self
            .list_selected
            .map(|id| self.list_label(id).to_string())
            .unwrap_or_else(|| "<无>".to_string());
        let hovered = self
            .list_hovered
            .map(|id| self.list_label(id).to_string())
            .unwrap_or_else(|| "<无>".to_string());
        self.set_label_text(
            self.list_status_label_id,
            format!("列表控件：当前选择 {selected}；悬停 {hovered}"),
        )
    }

    fn update_tree_status_label(&mut self) -> bool {
        let message = if let Some(id) = self.tree_selected {
            format!("树控件：当前选择节点 {}", self.tree_label(id))
        } else {
            "树控件：当前未选择节点".to_string()
        };
        self.set_label_text(self.tree_status_label_id, message)
    }

    fn update_tree_toggle_label(&mut self) -> bool {
        let message = if let Some((id, expanded)) = self.tree_last_toggled {
            let state = if expanded { "展开" } else { "折叠" };
            format!("树控件：最近{state}节点 {}", self.tree_label(id))
        } else {
            "树控件：最近展开/折叠：<无>".to_string()
        };
        self.set_label_text(self.tree_toggle_status_label_id, message)
    }

    fn color_to_hex(color: Color32) -> String {
        let [r, g, b, a] = color.to_rgba();
        format!("#{:02X}{:02X}{:02X}{:02X}", r, g, b, a)
    }

    fn list_label(&self, id: ListItemId) -> &str {
        self.list_items
            .iter()
            .find(|(item_id, _)| *item_id == id)
            .map(|(_, label)| label.as_str())
            .unwrap_or("<未知>")
    }

    fn tree_label(&self, id: TreeNodeId) -> &str {
        self.tree_labels
            .get(&id)
            .map(|label| label.as_str())
            .unwrap_or("<未知节点>")
    }

    fn update_window_label(&mut self, event_summary: Option<String>) -> bool {
        if let Some((open, collapsed, position, size)) = self.window_snapshot() {
            let status = if !open {
                "当前状态：已关闭（点击“重新打开测试窗口”按钮恢复）".to_string()
            } else {
                let state = if collapsed { "折叠" } else { "展开" };
                format!(
                    "当前状态：{state}，位置 ({:.0}, {:.0})，大小 {:.0}×{:.0}",
                    position.x, position.y, size.x, size.y
                )
            };
            let prefix = event_summary.unwrap_or_else(|| "窗口事件：无".to_string());
            return self.set_label_text(self.window_status_label_id, format!("{prefix}；{status}"));
        }
        self.set_label_text(
            self.window_status_label_id,
            "窗口事件：无；当前状态：窗口不存在".to_string(),
        )
    }

    fn window_snapshot(&mut self) -> Option<(bool, bool, Vec2, Vec2)> {
        let (open, collapsed, position, size);
        {
            let window = self.widget_mut::<Window>(self.window_id)?;
            open = window.is_open();
            collapsed = window.is_collapsed();
            position = window.position();
            size = window.size();
        }
        Some((open, collapsed, position, size))
    }

    fn apply_context_menu_visibility(&mut self) -> bool {
        let desired = self.context_menu_visible;
        if let Some(menu) = self.widget_mut::<ContextMenu>(self.context_menu_id) {
            if menu.is_visible() != desired {
                menu.set_visible(desired);
                return true;
            }
        }
        false
    }

    fn context_menu_label(&self, id: MenuItemId) -> Option<&str> {
        self.context_menu_items
            .iter()
            .find(|(item_id, _)| *item_id == id)
            .map(|(_, label)| label.as_str())
    }

    fn text_input_content(&mut self) -> Option<String> {
        self.widget_mut::<TextInput>(self.text_input_id)
            .map(|input| input.text().to_owned())
    }

    #[cfg(test)]
    fn widget_bounds(&mut self, id: WidgetId) -> Option<Rect> {
        self.ensure_widget_visible(id);
        let scene = self.runtime.scene_mut();
        let mut bounds = scene.widget(id)?.bounds();
        let viewport = scene.root().viewport_rect();
        bounds.min.y = bounds.min.y.max(viewport.min.y);
        bounds.max.y = bounds.max.y.min(viewport.max.y);
        Some(bounds)
    }

    #[cfg(test)]
    fn ensure_widget_visible(&mut self, id: WidgetId) {
        let size = match self.last_size {
            Some(size) => size,
            None => return,
        };

        let mut needs_relayout = false;
        {
            let scene = self.runtime.scene_mut();
            let Some(bounds) = scene.widget(id).map(|widget| widget.bounds()) else {
                return;
            };
            let root = scene.root_mut();

            let viewport = root.viewport_rect();
            let current_offset = root.vertical_scroll_offset();
            let max_scroll = root.vertical_scroll_range();

            let mut desired_offset = current_offset;
            if bounds.min.y < viewport.min.y {
                desired_offset = (current_offset - (viewport.min.y - bounds.min.y)).max(0.0);
            } else if bounds.max.y > viewport.max.y {
                desired_offset = (current_offset + (bounds.max.y - viewport.max.y)).min(max_scroll);
            }

            if (desired_offset - current_offset).abs() > f32::EPSILON {
                root.set_vertical_scroll_offset(desired_offset);
                needs_relayout = true;
            }
        }

        if needs_relayout {
            let _ = self.update(size);
        }
    }

    #[cfg(test)]
    fn runtime_mut(&mut self) -> &mut UiRuntime {
        &mut self.runtime
    }
}

fn layout_colored_label(text: &str, color: Color32) -> Label {
    let mut style = LabelStyle::default();
    style.text_color = color;
    style.background = None;
    style.border_width = 0.0;
    Label::with_style(text, style)
}

fn layout_body_label(text: &str) -> Label {
    layout_colored_label(text, Color32::from_rgb(72, 83, 104))
}

fn make_layout_chip(text: &str, background: Color32) -> FrameContainer {
    let mut chip = SizeBox::new();
    chip.set_padding(Vec2::new(12.0, 8.0));
    chip.set_min_width(Some(72.0));
    chip.set_child(Box::new(layout_colored_label(
        text,
        Color32::from_rgb(48, 57, 79),
    )));
    FrameContainer::new(
        Frame::none()
            .with_fill(Some(background))
            .with_rounding(CornerRadii::same(12.0)),
        Box::new(chip),
    )
}

fn make_layout_tile(text: &str, background: Color32) -> FrameContainer {
    let mut tile = SizeBox::new();
    tile.set_padding(Vec2::new(18.0, 16.0));
    tile.set_min_width(Some(140.0));
    tile.set_min_height(Some(72.0));
    let mut label_style = LabelStyle::default();
    label_style.text_color = Color32::from_rgb(32, 42, 64);
    label_style.background = None;
    label_style.border_width = 0.0;
    label_style.font_size = 18.0;
    tile.set_child(Box::new(Label::with_style(text, label_style)));
    FrameContainer::new(
        Frame::none()
            .with_fill(Some(background))
            .with_rounding(CornerRadii::same(14.0)),
        Box::new(tile),
    )
}

struct FramePreview {
    id: WidgetId,
    frame: Frame,
    outer_size: Vec2,
    bounds: Rect,
    title: String,
    description: String,
    dirty: bool,
}

impl FramePreview {
    fn new(title: impl Into<String>, description: impl Into<String>, frame: Frame) -> Self {
        Self {
            id: WidgetId::new_v4(),
            frame,
            outer_size: Vec2::new(460.0, 240.0),
            bounds: Rect::from_min_max(Vec2::ZERO, Vec2::ZERO),
            title: title.into(),
            description: description.into(),
            dirty: true,
        }
    }
}

impl Widget for FramePreview {
    fn id(&self) -> WidgetId {
        self.id
    }

    fn preferred_size(&self) -> Vec2 {
        self.outer_size
    }

    fn layout(&mut self, origin: Vec2, max_size: Vec2) {
        let width = max_size.x;
        let height = self.outer_size.y;
        let new_bounds = Rect::from_min_max(origin, Vec2::new(origin.x + width, origin.y + height));
        if new_bounds.min != self.bounds.min || new_bounds.max != self.bounds.max {
            self.bounds = new_bounds;
            self.dirty = true;
        }
    }

    fn bounds(&self) -> Rect {
        self.bounds
    }

    fn render(&self, renderer: &mut Renderer) {
        let content_rect = self.frame.content_rect_from_outer(self.bounds);
        let fill_rect = self.frame.fill_rect(content_rect);
        let widget_rect = self.frame.widget_rect(content_rect);
        let rounding = self.frame.rounding();
        let stroke_width = self
            .frame
            .stroke()
            .map(|stroke| stroke.width)
            .unwrap_or(0.0);
        let stroke_style = self.frame.stroke().and_then(|stroke| {
            if stroke.width > 0.0 {
                Some(StrokeStyle::new(stroke.color, stroke.width))
            } else {
                None
            }
        });

        renderer.draw_rounded_rect_with_shadow(
            fill_rect,
            rounding,
            self.frame.fill(),
            stroke_style,
            Some(self.frame.shadow()),
        );

        renderer.draw_rect(
            self.bounds,
            None,
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(120, 180, 255, 70),
                1.0,
            )),
        );

        renderer.draw_rounded_rect(
            widget_rect,
            if stroke_width > 0.0 {
                rounding.map(|radius| (radius + stroke_width).max(radius))
            } else {
                rounding
            },
            None,
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(200, 220, 255, 90),
                1.0,
            )),
        );

        renderer.draw_rect(
            content_rect,
            None,
            Some(StrokeStyle::new(
                Color32::from_rgba_unmultiplied(255, 210, 120, 120),
                1.0,
            )),
        );

        let mut cursor = Vec2::new(content_rect.min.x + 16.0, content_rect.min.y + 16.0);
        let wrap_width = (content_rect.width() - 32.0).max(0.0);

        let title_layout = renderer.draw_text(
            cursor,
            &self.title,
            Color32::from_rgb(236, 240, 252),
            22.0,
            Some(wrap_width),
        );
        cursor.y = title_layout.bounds.max.y + 8.0;

        let description_layout = renderer.draw_text(
            cursor,
            &self.description,
            Color32::from_rgb(196, 204, 224),
            15.0,
            Some(wrap_width),
        );
        cursor.y = description_layout.bounds.max.y + 10.0;

        let metrics = format!(
            "内容区：{:.0}×{:.0}  Widget：{:.0}×{:.0}  外部：{:.0}×{:.0}",
            content_rect.width(),
            content_rect.height(),
            widget_rect.width(),
            widget_rect.height(),
            self.bounds.width(),
            self.bounds.height(),
        );
        let metrics_layout = renderer.draw_text(
            cursor,
            &metrics,
            Color32::from_rgb(184, 198, 220),
            14.0,
            Some(wrap_width),
        );
        cursor.y = metrics_layout.bounds.max.y + 6.0;

        let inner = self.frame.inner_margin();
        let outer = self.frame.outer_margin();
        let shadow = self.frame.shadow();
        let detail = format!(
            "内边距：L{:.0}/R{:.0}/T{:.0}/B{:.0}  外边距：L{:.0}/R{:.0}/T{:.0}/B{:.0}  阴影：偏移 ({:.0}, {:.0})  spread {:.0}  blur {:.0}  alpha {}",
            inner.left,
            inner.right,
            inner.top,
            inner.bottom,
            outer.left,
            outer.right,
            outer.top,
            outer.bottom,
            shadow.offset.x,
            shadow.offset.y,
            shadow.spread,
            shadow.blur,
            shadow.color.a(),
        );
        renderer.draw_text(
            cursor,
            &detail,
            Color32::from_rgb(164, 184, 210),
            13.0,
            Some(wrap_width),
        );
    }

    fn is_dirty(&self) -> bool {
        self.dirty
    }

    fn mark_clean(&mut self) {
        self.dirty = false;
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn std::any::Any {
        self
    }
}

impl DemoUi for TestUi {
    fn init() -> Self {
        TestUi::new()
    }

    fn font_atlas(&self) -> eui::SharedFontAtlas {
        TestUi::font_atlas(self)
    }

    fn image_atlas(&self) -> eui::SharedImageAtlas {
        TestUi::image_atlas(self)
    }

    fn apply_input(&mut self, input: &UiInputFrame) {
        TestUi::apply_input(self, input);
    }

    fn update(&mut self, size: Vec2) -> UiFrame {
        TestUi::update(self, size)
    }

    fn process_frame(&mut self, frame: UiFrame, size: Vec2) -> math::UiMesh {
        TestUi::process_frame(self, frame, size)
    }

    fn ui_debug_mode(&self) -> UiDebugMode {
        self.render_mode_selected
    }
}

#[cfg(test)]
mod tests {
    use super::TestUi;
    use eui::{
        Button, ButtonEvent, Checkbox, CheckboxEvent, InputNumber, InputNumberEvent, Label,
        MessageCenter, MessageEntry, MessageEvent, MessageKind, Panel, Popconfirm, PopconfirmEvent,
        PopconfirmStyle, Popover, PopoverEvent, RadioButton, RadioButtonEvent, Switch, SwitchEvent,
        UiRuntime, UiScene, Widget, WidgetId, WidgetInteraction,
    };
    use eui::{PointerState, Window};
    use math::Vec2;

    fn rect_center(rect: math::Rect) -> Vec2 {
        Vec2::new(
            (rect.min.x + rect.max.x) * 0.5,
            (rect.min.y + rect.max.y) * 0.5,
        )
    }

    fn find_window<'a>(panel: &'a Panel, id: WidgetId) -> &'a Window {
        panel
            .children()
            .iter()
            .find(|child| child.id() == id)
            .and_then(|child| child.as_ref().as_any().downcast_ref::<Window>())
            .expect("window not found")
    }

    fn find_checkbox<'a>(panel: &'a Panel, id: WidgetId) -> &'a Checkbox {
        panel
            .children()
            .iter()
            .find(|child| child.id() == id)
            .and_then(|child| child.as_ref().as_any().downcast_ref::<Checkbox>())
            .expect("checkbox not found")
    }

    fn find_radio_button<'a>(panel: &'a Panel, id: WidgetId) -> &'a RadioButton {
        panel
            .children()
            .iter()
            .find(|child| child.id() == id)
            .and_then(|child| child.as_ref().as_any().downcast_ref::<RadioButton>())
            .expect("radio button not found")
    }

    #[test]
    fn window_drag_produces_move_event() {
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let mut window = Window::new("Drag Window");
        window.set_position(Vec2::new(40.0, 40.0));
        window.set_size(Vec2::new(200.0, 160.0));
        let window_id = root.push(window);

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let initial_position = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).position()
        };
        let title_bar = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).title_bar_bounds()
        };
        let start = rect_center(title_bar);

        runtime.pointer_moved(start);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        runtime.pointer_moved(start + Vec2::new(120.0, 80.0));
        let frame = runtime.update(Vec2::new(800.0, 600.0));
        assert!(
            frame
                .window_events
                .iter()
                .any(|(id, event)| *id == window_id && event.moved)
        );

        runtime.pointer_released();
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let final_position = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).position()
        };
        assert!(final_position.x > initial_position.x + 100.0);
        assert!(final_position.y > initial_position.y + 60.0);
    }

    #[test]
    fn window_collapse_emits_event() {
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let window_id = root.push(Window::new("Collapsible"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let collapse_rect = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).collapse_button_bounds()
        };
        assert!(collapse_rect.width() > 0.0);
        let press_point = rect_center(collapse_rect);

        runtime.pointer_moved(press_point);
        runtime.pointer_pressed();
        let frame_press = runtime.update(Vec2::new(800.0, 600.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(800.0, 600.0));

        let mut events = frame_press.window_events;
        events.extend(frame_release.window_events);

        let collapsed_state = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).is_collapsed()
        };

        assert!(
            events
                .iter()
                .any(|(id, event)| *id == window_id && event.collapsed == Some(true))
        );
        assert!(collapsed_state);
    }

    #[test]
    fn window_close_hides_window() {
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let window_id = root.push(Window::new("Closable"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(800.0, 600.0));

        let close_rect = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).close_button_bounds()
        };
        assert!(close_rect.width() > 0.0);
        let click_point = rect_center(close_rect);

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let frame_press = runtime.update(Vec2::new(800.0, 600.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(800.0, 600.0));

        let mut events = frame_press.window_events;
        events.extend(frame_release.window_events);

        let open_state = {
            let scene = runtime.scene();
            find_window(scene.root(), window_id).is_open()
        };

        assert!(
            events
                .iter()
                .any(|(id, event)| *id == window_id && event.closed)
        );
        assert!(!open_state);
    }

    #[test]
    fn checkbox_click_emits_changed_event() {
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let checkbox_id = root.push(Checkbox::new("Accept"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(400.0, 200.0));

        let click_point = {
            let scene = runtime.scene();
            rect_center(find_checkbox(scene.root(), checkbox_id).bounds())
        };

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            frame_release
                .checkbox_events
                .iter()
                .any(|(id, event)| *id == checkbox_id && *event == CheckboxEvent::Changed(true))
        );

        let checked_state = {
            let scene = runtime.scene();
            find_checkbox(scene.root(), checkbox_id).is_checked()
        };
        assert!(checked_state);

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_second_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            frame_second_release
                .checkbox_events
                .iter()
                .any(|(id, event)| *id == checkbox_id && *event == CheckboxEvent::Changed(false))
        );

        let unchecked_state = {
            let scene = runtime.scene();
            find_checkbox(scene.root(), checkbox_id).is_checked()
        };
        assert!(!unchecked_state);
    }

    #[test]
    fn radio_button_selection_emits_event_once() {
        let mut root = Panel::new();
        root.set_padding(0.0);
        root.set_spacing(0.0);
        let radio_id = root.push(RadioButton::new("Option"));

        let mut runtime = UiRuntime::new(UiScene::new(root));
        let _ = runtime.update(Vec2::new(400.0, 200.0));

        let click_point = {
            let scene = runtime.scene();
            rect_center(find_radio_button(scene.root(), radio_id).bounds())
        };

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            frame_release
                .radio_button_events
                .iter()
                .any(|(id, event)| *id == radio_id && *event == RadioButtonEvent::Selected)
        );

        let selected_state = {
            let scene = runtime.scene();
            find_radio_button(scene.root(), radio_id).is_selected()
        };
        assert!(selected_state);

        runtime.pointer_moved(click_point);
        runtime.pointer_pressed();
        let _ = runtime.update(Vec2::new(400.0, 200.0));
        runtime.pointer_released();
        let frame_second_release = runtime.update(Vec2::new(400.0, 200.0));

        assert!(
            !frame_second_release
                .radio_button_events
                .iter()
                .any(|(id, event)| *id == radio_id && *event == RadioButtonEvent::Selected)
        );
    }

    #[test]
    fn layout_modal_open_button_emits_click() {
        let mut ui = TestUi::new();
        let size = Vec2::new(1024.0, 768.0);
        let _ = ui.update(size);

        assert!(
            ui.widget_mut::<Label>(ui.layout_modal_status_label_id)
                .is_some(),
            "status label not found via widget_mut"
        );
        assert!(
            ui.widget_mut::<Button>(ui.layout_modal_open_button_id)
                .is_some(),
            "open button not found via widget_mut"
        );

        let center = ui
            .widget_bounds(ui.layout_modal_open_button_id)
            .map(|bounds| {
                Vec2::new(
                    (bounds.min.x + bounds.max.x) * 0.5,
                    (bounds.min.y + bounds.max.y) * 0.5,
                )
            })
            .expect("open button bounds");

        ui.runtime_mut().pointer_moved(center);
        ui.runtime_mut().pointer_pressed();
        let frame_press = ui.update(size);
        assert!(
            frame_press
                .button_events
                .iter()
                .any(|(id, event)| *id == ui.layout_modal_open_button_id
                    && matches!(event, ButtonEvent::Pressed | ButtonEvent::Clicked))
        );

        ui.runtime_mut().pointer_released();
        let frame_release = ui.update(size);
        assert!(
            frame_release
                .button_events
                .iter()
                .any(|(id, event)| *id == ui.layout_modal_open_button_id
                    && matches!(event, ButtonEvent::Clicked))
        );
    }

    #[test]
    fn switch_click_toggles_state() {
        let mut switch_widget = Switch::new();
        let pref = switch_widget.preferred_size();
        switch_widget.layout(Vec2::ZERO, pref);
        let center = Vec2::new(pref.x * 0.5, pref.y * 0.5);

        let press_event = switch_widget.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: center,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        assert_eq!(press_event, SwitchEvent::None);

        let release_event = switch_widget.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: center,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });
        assert_eq!(release_event, SwitchEvent::Changed(true));
        assert!(switch_widget.is_checked());
    }

    #[test]
    fn input_number_increment_button_changes_value() {
        let mut input = InputNumber::new();
        let pref = input.preferred_size();
        input.layout(Vec2::ZERO, pref);

        let style = *input.style();
        let inner_height = pref.y - style.padding.y * 2.0;
        let available = pref.x - style.padding.x * 2.0;
        let buttons_width = style.step_button_width * 2.0 + style.spacing;
        let text_width =
            (available - buttons_width - style.spacing).max(style.text_input.min_size.x);
        let text_max_x = style.padding.x + text_width;
        let increment_min_x = text_max_x + style.spacing + style.step_button_width + style.spacing;
        let button_center_y = style.padding.y + inner_height * 0.5;
        let increment_center = Vec2::new(
            increment_min_x + style.step_button_width * 0.5,
            button_center_y,
        );

        let press_event = input.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: increment_center,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        assert!(matches!(press_event, InputNumberEvent::None));

        let release_event = input.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: increment_center,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });
        assert_eq!(release_event, InputNumberEvent::Changed(1.0));
        assert!((input.value() - 1.0).abs() < f64::EPSILON);
    }

    #[test]
    fn popover_background_click_dismisses() {
        let mut popover = Popover::new("info");
        let pref = popover.preferred_size();
        popover.layout(Vec2::ZERO, pref);

        let bounds = popover.bounds();
        let outside = Vec2::new(bounds.max.x + 50.0, bounds.max.y + 50.0);

        let event = popover.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: outside,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        assert_eq!(event, PopoverEvent::Dismissed);
        assert!(!popover.is_visible());
    }

    #[test]
    fn popconfirm_confirm_button_emits_event() {
        let mut style = PopconfirmStyle::default();
        style.popover.padding = Vec2::ZERO;
        style.popover.spacing = 0.0;
        style.popover.preferred_size = Vec2::new(100.0, 40.0);
        style.popover.content_font_size = 0.0;
        style.button_spacing = 0.0;
        style.button_row_top_margin = 0.0;
        style.button_style.min_size = Vec2::new(40.0, 20.0);
        style.button_style.padding = Vec2::new(4.0, 4.0);
        style.button_style.shadow = None;
        style.button_style.border_width = 0.0;
        style.cancel_button_style = style.button_style;

        let mut popconfirm = Popconfirm::with_style("", style);
        popconfirm.set_title(None);
        popconfirm.set_confirm_text("C");
        popconfirm.set_cancel_text("X");
        popconfirm.layout(Vec2::ZERO, Vec2::new(200.0, 200.0));

        let confirm_center = Vec2::new(76.0, 10.0);

        let press_event = popconfirm.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: confirm_center,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        assert_eq!(press_event, PopconfirmEvent::None);

        let release_event = popconfirm.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: confirm_center,
                pressed: false,
                released: true,
            }),
            ..Default::default()
        });
        assert_eq!(release_event, PopconfirmEvent::Confirmed);
        assert!(!popconfirm.is_visible());
    }

    #[test]
    fn message_center_close_button_emits_closed_event() {
        let mut center = MessageCenter::new();
        let entry = MessageEntry::new("Test", MessageKind::Info);
        let message_id = entry.id;
        center.push(entry);
        center.layout(Vec2::ZERO, Vec2::new(400.0, 400.0));

        let close_point = Vec2::new(319.0, 41.0);
        let event = center.update_interaction(WidgetInteraction {
            pointer: Some(PointerState {
                position: close_point,
                pressed: true,
                released: false,
            }),
            ..Default::default()
        });
        assert_eq!(event, MessageEvent::Closed(message_id));
        assert!(center.messages().is_empty());
    }
}
