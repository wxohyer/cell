# EUI Widgets 控件示例

`widgets` 是一个自包含的窗口化案例，用于展示 [EUI](../../eui/README.md) 中常用控件的
声明式组合、数据绑定与事件处理。界面结构和视觉样式分别位于：

- [`ui/widgets_demo.eui.xml`](ui/widgets_demo.eui.xml)
- [`ui/widgets_demo.eui.css`](ui/widgets_demo.eui.css)

Rust 代码只负责：

- 解析 XML/CSS；
- 建立 `UiRuntime`；
- 同步 `bind` 与 `on-click`；
- 消费 `UiFrame` 中的控件事件；
- 通过 `eui_winit` 复用 winit + wgpu 窗口装配。

## 运行

本项目已纳入根工作区，可直接从仓库根目录运行：

```bash
cargo run -p widgets
```

也可以按 manifest 路径独立运行：

```bash
cargo run --manifest-path examples/eui/widgets/Cargo.toml
```

## 覆盖范围

示例覆盖以下声明式控件：

| 控件 | 声明标签 | 说明 |
| --- | --- | --- |
| `Button` | `<Button>` | 带 `on-click` 命令的按钮 |
| `Badge` | `<Badge>` / `<BadgeRibbon>` | 数字、圆点、封顶、偏移、状态与缎带徽标 |
| `Label` | `<Label>` | 静态或 `bind` 的文本 |
| `Icon` | `<Icon>` | 字体符号或简单 SVG path 图标 |
| `TextInput` | `<TextInput>` | 单行文本输入 |
| `InputNumber` | `<InputNumber>` | 带上下步进的数字输入 |
| `TimePicker` | `<TimePicker>` | 时分秒浮层、格式、步长、12 小时制与确认 |
| `DatePicker` | `<DatePicker>` | 单日期日历浮层、月/年切换、日期范围、今天与清除 |
| `Select` | `<Select>` / `<Option>` | 稳定 value 单选、搜索、清除与禁用项 |
| `ColorPicker` | `<ColorPicker>` | 单色、透明度、格式展示、清除与预设色 |
| `Message` | `<Message>` | 顶部全局队列、类型、Loading、按 key 更新与自动关闭 |
| `Collapse` | `<Collapse>` / `<CollapseItem>` | 任意内容、展开动画、多开、手风琴与触发区域 |
| `Slider` | `<Slider>` | 区间滑块 |
| `Switch` | `<Switch>` | 开关 |
| `SegmentedControl` | `<SegmentedControl>` | 分段选择 |
| `Dropdown` | `<Dropdown>` | 命令下拉浮层 |
| `Menu` | `<Menu>` | 常驻导航菜单 |
| `ListView` | `<ListView>` | 带稳定 key 和辅助文字的单选列表 |
| `TreeView` | `<TreeView>` | 树形结构 |
| `TabView` | `<TabView>` | 多页切换 |

布局容器（`Panel`、`DockPanel`、`VBox`、`HBox` 等）用于组织上述控件，
详见 [layout](../layout/README.md)。

## 目录结构

```text
examples/eui/widgets/
├── Cargo.toml
├── README.md
├── src/
│   ├── lib.rs        # 入口，暴露 run()
│   ├── main.rs       # 可执行二进制
│   ├── runtime.rs    # winit/wgpu 与输入循环
│   └── ui.rs         # WidgetsDemo：构建运行时、绑定与事件
└── ui/
    ├── widgets_demo.eui.xml
    └── widgets_demo.eui.css
```

## 声明式控件参考

### 通用属性

- `id`：为控件注册稳定 id，供 Rust 通过 `BuildOutput::id` 查询。
- `class`：关联 CSS 选择器，支持空格分隔的多个类名。
- `bind`：把控件绑定到 ViewModel 路径，例如 `bind="widgets.volume"`。
- `style`：行内样式，优先级最高，语法与 CSS 声明块一致。

### 默认绑定属性

不写 `bind-property` 时，构建器按标签选择默认属性：

| 标签 | 默认绑定属性 | 可绑定值 |
| --- | --- | --- |
| `Label` / `Button` / `TextInput` / `TimePicker` / `DatePicker` / `Select` / `ColorPicker` | `text` | `UiValue::Text` |
| `InputNumber` / `Slider` | `value` | `UiValue::Number` |
| `Badge` | `count`（内部使用 `value` 绑定） | `UiValue::Number`（负数按 0 处理） |
| `Switch` | `checked` | `UiValue::Bool` |
| `SegmentedControl` | `selected` | `UiValue::Number`（下标） |

其他标签没有默认绑定属性，如需绑定必须显式给出
`bind-property="text|value|checked|selected"`。

### 控件标签与常用属性

```xml
<Button id="save" text="保存" on-click="save" bind="ui.save"/>
<Label bind="status.text"/>
<TextInput bind="widgets.name" text="EUI" placeholder="输入名称"/>
<InputNumber bind="widgets.count" min="1" max="999" step="1" value="42"/>
<TimePicker bind="widgets.time" value="13:30:56" format="HH:mm:ss" show-now="true"/>
<DatePicker bind="widgets.date" value="2026-08-15" format="YYYY-MM-DD"
            min-date="2026-01-01" max-date="2026-12-31" show-today="true"/>
<Select bind="widgets.target" value="web" allow-clear="true" show-search="true">
  <Option value="desktop" label="Desktop"/>
  <Option value="web" label="Web"/>
  <Option value="soon" label="Coming soon" disabled="true"/>
</Select>
<ColorPicker bind="widgets.accent" value="#3FB2FF" allow-clear="true"
             presets="#3FB2FF,#58D88B,#F2B84B,#EB5D64"/>
<Slider bind="widgets.volume" min="0" max="100" value="50"/>
<Switch bind="widgets.dark" checked="true"/>
<Message id="messages" duration="3" max-count="5" top="24"/>

<Collapse active-keys="general" accordion="false">
  <CollapseItem key="general" label="基础设置" extra="已配置"
                icon-path="M12 2 L22 12 L12 22 L2 12 Z">
    <VBox><Label text="任意子控件内容"/></VBox>
  </CollapseItem>
  <CollapseItem key="advanced" label="高级设置" collapsible="icon">
    <VBox><Label text="只有箭头触发展开"/></VBox>
  </CollapseItem>
</Collapse>

<Icon svg-path="M4 3 H18 L21 6 V21 H3 V3 Z"
      view-box="0 0 24 24" svg-mode="stroke" stroke-width="1.5"
      size="24" color="#58d88b" background="none"/>

<Badge bind="widgets.count" count="42" overflow-count="99" offset="2 -1">
  <Button text="收件箱"/>
</Badge>
<Badge dot="true"><Button text="通知"/></Badge>
<Badge status="success" text="Ready"/>
<BadgeRibbon text="NEW" placement="end">
  <Frame><Label text="新功能"/></Frame>
</BadgeRibbon>

<SegmentedControl bind="widgets.mode" selected="0">
  <Item text="编辑"/>
  <Item text="预览"/>
</SegmentedControl>

<Dropdown label="选择主题" trigger="click" placement="bottom-left">
  <MenuItem key="light" label="浅色"/>
  <MenuItem key="dark" label="深色"/>
  <MenuDivider/>
  <MenuItem key="system" label="跟随系统"/>
</Dropdown>

<Menu mode="vertical" selectable="false">
  <MenuGroup label="分类">
    <MenuItem key="home" label="首页"/>
  </MenuGroup>
  <MenuDivider/>
  <SubMenu key="more" label="更多">
    <MenuItem key="about" label="关于"/>
  </SubMenu>
</Menu>

<TreeView>
  <TreeNode key="project" label="项目" icon="◇" secondary="Cell" badge="2"
            tooltip="稳定 key 与辅助展示" expanded="true">
    <TreeNode key="src" label="src" icon="▱"/>
    <TreeNode key="readme" label="README.md" secondary="Markdown"/>
  </TreeNode>
</TreeView>

<ListView selected="print">
  <ListItem key="begin" label="Event BeginPlay" secondary="事件"/>
  <ListItem key="print" label="Print String" secondary="工具"/>
  <ListItem key="disabled" label="Unavailable" disabled="true"/>
</ListView>

<TabView selected="0">
  <Tab title="第一页"><VBox><Label text="内容"/></VBox></Tab>
</TabView>
```

`Badge` 的数字或圆点模式最多接受一个普通控件子节点，状态模式不接受子节点；
`BadgeRibbon` 必须接受一个子节点，`placement` 支持 `start` 和 `end`；
`Menu` / `Dropdown` 的子节点只接受 `MenuItem`、`SubMenu`、`MenuGroup` 和
`MenuDivider`；`TreeView` 的子节点只接受 `TreeNode`；`ListView` 的子节点只接受
具有唯一 `key` 的 `ListItem`；`SegmentedControl` 的子节点
只接受 `Item`；`TabView` 的子节点只接受 `Tab`；`Collapse` 的子节点只接受具有唯一
`key` 的 `CollapseItem`，每个 `CollapseItem` 必须包含一个 Body 子控件。
`Select` 的子节点只接受具有唯一 `value` 的 `Option`；`ColorPicker` 不接受子节点。

### 常用 CSS 属性

控件样式按属性名从 CSS 或行内 `style` 读取，例如：

```css
.text-input {
  width: 260; height: 34; padding: 6 10;
  background: #1f2937; color: #e2e9f5;
  border-color: #3a4b63; border-width: 1; corner-radius: 7;
  focus-border-color: #6f9fe8; font-size: 13;
}
```

颜色支持 `#RRGGBB`、`#RRGGBBAA` 与 `none`（透明）。数字属性可省略单位，`padding`
、`content-size` 等二维值写成 `x y` 或单个值。每个控件支持的属性以其构建函数为
准，完整定义见
[`eui/src/declarative/builder.rs`](../../../eui/src/declarative/builder.rs)。

## 绑定与命令

示例在 `ui.rs` 中维护一个 `BTreeMap<String, UiValue>` 作为 ViewModel：

```rust
fn default_view_model() -> BTreeMap<String, UiValue> {
    BTreeMap::from([
        ("widgets.volume".into(), UiValue::Number(50.0)),
        ("widgets.dark".into(), UiValue::Bool(true)),
        ("widgets.name".into(), UiValue::Text("EUI".into())),
    ])
}
```

每一帧的处理顺序如下：

1. `BuildOutput::capture_bindings` 从控件事件写回 ViewModel；
2. 应用消费 `frame` 上的命令与事件，更新状态；
3. 若状态变化，`BuildOutput::apply_bindings` 把 ViewModel 写回控件并重新渲染。

`on-click="command"` 会把命令名登记到 `CommandMap`，按钮点击后通过
`commands().command_for(widget)` 取回：

```rust
for (widget, event) in &frame.button_events {
    if matches!(event, ButtonEvent::Clicked)
        && let Some(command) = output.commands().command_for(*widget)
    {
        execute(command);
    }
}
```

## 事件处理

`UiRuntime::update` 返回的 `UiFrame` 包含本帧各控件事件。示例处理了按钮、菜单、
下拉与树形事件，其余可按同样方式读取：

| 字段 | 事件类型 |
| --- | --- |
| `button_events` | `ButtonEvent` |
| `slider_events` | `SliderResponse` |
| `switch_events` | `SwitchEvent` |
| `input_number_events` | `InputNumberEvent` |
| `text_input_events` | `TextInputEvent` |
| `time_picker_events` | `TimePickerEvent` |
| `date_picker_events` | `DatePickerEvent` |
| `select_events` | `SelectEvent` |
| `color_picker_events` | `ColorPickerEvent` |
| `message_events` | `MessageEvent` |
| `collapse_events` | `CollapseEvent` |
| `segmented_events` | `SegmentedEvent` |
| `dropdown_events` | `DropdownEvent` |
| `menu_events` | `MenuEvent` |
| `tree_events` | `TreeViewEvent` |
| `list_events` | `ListViewEvent` |
| `tab_events` | `TabEvent` |
| `checkbox_events` / `radio_button_events` 等 | 对应控件事件 |

## 暂未暴露声明式标签的控件

以下控件目前只能通过 Rust API 使用，可先查阅 `eui::prelude` 与
本示例的运行窗口进行可视验证：

| 控件 | 事件/状态 | 常用构造 |
| --- | --- | --- |
| `Checkbox` | `CheckboxEvent::Changed(bool)` | `Checkbox::new(label)` |
| `RadioButton` | `RadioButtonEvent::Selected` | `RadioButton::new(label)` |
| `ProgressBar` | `set_value` / `set_range` | `ProgressBar::new(min, max)` |
| `Modal` / `Popover` / `Popconfirm` | 对应事件 | Rust API |
| `ContextMenu` | 对应事件 | Rust API |
| `Divider` / `Image` | 静态或资源型 | Rust API |
| `Window` / `ScrollView` / `RetainerPanel` | 容器/面板 | Rust API |

以命令式方式添加控件时，可把控件 `push` 进 `Panel` / `VBox` / `HBox`：

```rust
let mut panel = Panel::new();
panel.push(Checkbox::new("自动保存"));
panel.push(ProgressBar::new(0.0, 100.0));
```

`Message` 是一个屏幕级宿主。声明式标签负责配置和注册宿主，业务层通过稳定 id 获取后
调用 `info`、`success`、`warning`、`error`、`loading` 或 `open(MessageConfig)`：

```rust
let mut messages = scene
    .with_widget_mut(message_id, |widget| {
        widget.as_any_mut().downcast_mut::<Message>()
    })
    .flatten()
    .unwrap();
messages.error("蓝图编译失败");
messages.open(
    MessageConfig::new("Print String", MessageKind::Info)
        .with_key("print-node-12")
        .with_duration(2.0),
);
```

相同 `key` 会原位更新并重置计时；`duration="0"` 或 `persistent()` 表示不自动关闭。
超过 `max-count` 时最早消息被移除，关闭原因通过 `MessageEvent::Closed` 返回。

## 扩展自定义控件

若某个叶子控件还没有内置标签，可在构建时向 `WidgetFactoryRegistry` 注册自定义标签：

```rust
let mut factories = WidgetFactoryRegistry::new();
factories.register("ProgressBar", |element, style| {
    // 从 element / style 读取属性，返回 WidgetRef
    todo!()
});

let output = document.build(&styles, &factories)?;
```

## 验证

```bash
cargo test -p widgets
cargo check -p widgets
```

测试会确认 XML/CSS 能构建出所有目标控件类型，并且首个逻辑帧可以生成可见网格。
视觉、焦点、滚动和拖拽行为仍需运行窗口程序检查。

## 边界

- 本目录不得修改 `examples/` 以外的项目。
- UI 默认使用声明模式；除非 EUI 声明式构建器尚不支持某类叶子控件，否则不在示例中
  手写 Widget 树。
- 示例只依赖 `eui`、`math`、`input` 和 `render`，不引入 `blueprint` 或 `blueprint_editor`。
