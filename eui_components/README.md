# eui_components

`eui_components` 是建立在 [`eui`](../eui/README.md) 之上的应用级组合控件库。它把
多个基础 Widget 组合成可由 `app/*` 和 `arena/*` 直接使用的稳定界面单元，同时避免
把 Cell 产品结构和开发工具语义放入底层 `eui`。

## 当前组件

- `LogView`：虚拟化日志、类型样式、过滤、进度、跨行选择与复制文本提取；
- `StatOverlay`：FPS、CPU 帧耗时和 EUI Draw Call/Mesh 快照展示；
- `ConsoleDrawer`：从状态栏向上展开的 Console portal，包含日志搜索、虚拟化输出和命令
  输入；只接收展示模型，不执行命令；
- `EditorWorkspaceShell`：菜单/工具栏、三栏工作区、页签、状态栏、附件、浮层和 Modal
  的应用工作区外壳。

## 边界

`eui_components` 负责：

- 可复用的复合布局、视觉结构和交互状态；
- 与具体领域对象解耦的 ViewModel，例如 `LogEntry` 和 `StatSnapshot`；
- 对外暴露稳定 Widget ID、属性、样式和事件所需的组件接口。

`eui_components` 不负责：

- `ControlService`、权限判定、命令执行、Console 历史或领域对象所有权；
- winit 事件循环、系统剪贴板、窗口生命周期、GPU surface 或帧提交；
- 持久化、网络、认证以及 `app/*` 的组合根职责。

`ConsoleDrawer` 使用全局 Overlay Manager 的 `CustomWindow` 层：它高于普通下拉菜单，
低于 Modal 和 Message，指针只在抽屉矩形内被阻断。应用负责把
`cell_console::ConsoleLine` 转换成 `LogEntry`，并在打开时把焦点交给命令输入框。

依赖方向固定为：

```text
app/* 或 arena/* -> eui_components -> eui
```

箭头表示编译期依赖方向。本 crate 不依赖 `app/*`、`arena/*`、`cell_console` 或
`eui_winit`。应用通过适配器把领域数据转换为组件 ViewModel，并消费组件输出。

完整分层见 [UI 分层与组合控件边界](../docs/architecture/ui-layering.md)。

## LogView 示例

```rust
use eui_components::{LogEntry, LogKind, LogView};

let mut log = LogView::new();
log.set_rows([
    LogEntry::new(1, LogKind::Info, "runtime connected"),
    LogEntry::new(2, LogKind::Success, "build completed"),
]);
log.set_filter("build", Vec::new());
```

系统剪贴板仍由宿主负责：组件只通过 `selected_text()` 返回已经选择的文本。

## 验证

```bash
cargo test -p eui_components
cargo test -p cell_eui_console
```

编译和单元测试不等于视觉验收。修改工作区布局、日志选择或浮层后，还需要运行使用它的
桌面应用检查实际绘制、拖动、滚动和焦点行为。
