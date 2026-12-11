# EUI Widgets 控件示例

`widgets` 展示 [EUI](../../../eui/README.md) 的声明式控件组合、数据绑定和事件处理，
以及 `eui_components::ProjectExplorer` 的只读假数据投影。示例不打开项目或修改作品。

## 运行

按[验证矩阵](../../../docs/development/build-and-test.md#验证矩阵)核对 LFS 字体后，从工作区根运行：

```bash
cargo run --locked -p widgets
```

本包显式启用 `eui/all-widgets`。库消费者按[控件按需编译](../../../eui/docs/widget-features.md)
选择实际需要的 feature；示例通过不代表 EUI 默认包包含可选控件。

## 覆盖范围

| 页面 | 可检查的行为 |
| --- | --- |
| 输入控件 | Button、TextInput、InputNumber、日期与时间浮层；修改数量会更新徽标 |
| 选择控件 | Switch、Slider、SegmentedControl、Dropdown、Select、ColorPicker；宿主回显当前值 |
| 菜单与树 | Menu、TreeView、ListView 的稳定条目 key、展开、选择和禁用 |
| 徽标与容器 | Badge/Ribbon、绑定计数、Collapse 的任意内容、多开与触发区域 |
| 反馈与只读展示 | Message 队列、按 key 将 Loading 更新为成功、只读 ProjectExplorer |

从[实际 XML](ui/widgets_demo.eui.xml)和[CSS](ui/widgets_demo.eui.css)复制可运行片段；其余标签、
参数与事件以[控件总表](../../../eui/docs/component-catalog.md)和[组件用法](../../../eui/docs/components.md)为准。
布局语法另见[布局示例](../layout/README.md)，完整视觉场景见 [UI Showcase](../ui_showcase/README.md)。

## 绑定与命令

[WidgetsDemo](src/ui.rs) 调用 `DeclarativeUi` 构建页面，使用 `bind` 将 Widget 与 ViewModel 相连，
按 `UiFrame` 中动作顺序消费 `on-click` 命令及控件事件，并投影状态、计数或消息。`on-click` 只是
示例应用内的路由，不是作品 Project Command。窗口、输入和 GPU 由 [eui_winit](../../../eui_winit/README.md) 装配；
正式作者接入遵守[输入、命令与作品权威契约](../../../docs/architecture/editor-interaction-command-contract.md)。

## 验证

```bash
cargo test --locked -p widgets
```

测试核对 XML/CSS 构建、控件映射和首个可见网格。视觉、焦点、滚动和拖拽仍需启动窗口检查。

## Radio / Tooltip 窄界面验收

```bash
cargo run --locked -p widgets --example radio_tooltip
```

[Radio / Tooltip 示例](examples/radio_tooltip.rs)集中验证横纵 Radio、outline/solid、disabled/block、Tooltip
及 Dark/Light 切换。设置 `CELL_COMPONENT_QA_LOG` 可向指定路径追加归一输入／Action 日志；默认不写日志。
此日志区分窗口焦点、真实指针与辅助技术路径；工具点击不单独证明 Widget 执行了 Activate。窄示例不替代完整 Showcase 验收。

## Descriptions 窄界面验收

```bash
cargo run --locked -p widgets --example descriptions
```

[Descriptions 示例](examples/descriptions.rs)使用正式工厂、Input、Theme 和 Host，验证三尺寸、
横纵、边框、容器响应式及 Extra/content 真实按钮。库消费者只需开启 `eui/descriptions`。

## TreeGrid 窄界面验收

```bash
cargo run --locked -p widgets --example tree_grid
```

[TreeGrid 示例](examples/tree_grid.rs)包含带字段的局部变量和 10 万条实例变量。试用方向键、Home、
End 和指针检查分组折叠、焦点、固定表头及滚动。窗口进程在终端输出带稳定行 ID 的动作。
