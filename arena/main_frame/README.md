# main_frame

`main_frame` 是 `cell_blueprint` 主 UI 框架的独立演练项目。它直接依赖 `eui`，不依赖
`eui_test`，用于在正式接入业务前验证 `eui/src/layout` 下的布局控件以及声明式 UI 是否
可以稳定组合。

## 声明式文件

- `ui/main_frame.eui.xml`：完整 Widget 树、Dock 区域、Grid 行列、`bind` 和 `on-click`；
- `ui/light.eui.css`：浅色主题、尺寸、颜色、间距及控件状态；
- `ui/dark.eui.css`：默认深色主题，包含圆角输入框和深色控件状态；
- `src/main_frame.rs`：ViewModel、命令路由、运行时适配和自定义 `PlanPreview` 工厂。

XML MVP 原生支持 `DockPanel`、`VBox`、`HBox`、`GridPanel`、`Panel`、`Button`、`Label`
和 `InputNumber`，并同时覆盖本界面需要的 `SizeBox`、`Frame`、`Canvas`、`TextInput`、
`SegmentedControl`、`Slider`、`Switch`、`Menu` 与应用自定义控件。`UiDocument::load` 和
`StyleSheet::load` 可直接读取独立文件；当前演练程序使用 `include_str!`，保证发布后不依赖
工作目录。

绑定值由 Rust ViewModel 持有。交互控件通过 `bind="floor.height"` 等路径进行双向同步，
普通按钮通过 `on-click="floor.add-above"` 路由到 Rust 命令；顶部横向 `Menu` 使用稳定的
`MenuItem key="document.save"` 产生 `menu_events`，两者最终进入同一命令处理函数，XML
中不嵌入业务代码。

MainFrame 默认使用深色主题；运行时设置 `EUI_THEME=light cargo run -p main_frame` 可切换回
浅色主题。文本输入框支持 `corner-radius` 样式属性，当前搜索框使用了更大的圆角、内边距和
聚焦边框。

## 验证范围

- `DockPanel`：顶部工具栏、左右侧栏、右侧上下分区和可拖动分割线；
- `TabView`：左侧素材库/灵感库页签，以及页签内容的独立布局树；
- `Menu`：顶部主菜单和右侧操作菜单的横向布局、悬停及点击事件；
- `Dropdown`：灵感库页签中的点击/悬停触发、弹出定位、箭头、分组、多级菜单、禁用项和危险项；
- `Canvas`：中央工作区的裁剪、平移与以指针为中心的缩放；
- `Panel`：素材列表和属性列表的纵向滚动；
- `HBox` / `VBox`：工具栏、导航项和属性区块；
- `GridPanel` / `UniformGridPanel`：属性键值对与素材卡片网格；
- `SizeBox`：根布局随窗口尺寸变化，以及固定尺寸控件；
- `FrameContainer`：布局与视觉背景、边框的组合。
- 声明式运行时：XML 解析、CSS 级联、id 索引、双向 `bind` 和 `on-click` 命令映射。

## 运行与测试

```bash
cargo run -p main_frame
cargo test -p main_frame
cargo test -p eui
```

中央画布可拖动平移、滚轮缩放；素材库与属性栏之间的分割线可拖动。窗口缩放时，顶部栏
保持固定高度，左右面板保持各自约束，中央画布吸收剩余空间。

## 依赖边界

项目仅直接使用 `eui` 的控件和运行时 API。`input`、`render`、`winit` 与 `wgpu` 只负责
桌面窗口、输入采集和网格提交，不通过 `eui_test` 复用测试应用代码。
