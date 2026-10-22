# UI 分层与组合控件边界

Cell 将 UI 基础机制、可复用产品组件和最终应用装配分成三个层级，避免底层 EUI 被具体
产品语义污染，也避免每个应用重复实现日志、工作区和调试面板。

```mermaid
flowchart LR
    EUI["eui<br/>基础 Widget 与布局"]
    Components["eui_components<br/>应用级组合控件"]
    Apps["app/* 与 arena/*<br/>业务状态与组合根"]

    ProjectUi["eui_project<br/>项目到 UI 适配"]
    Project["cell_project<br/>项目服务与任务调度"]
    Apps --> ProjectUi
    ProjectUi --> Components
    ProjectUi --> Project
    Apps --> Components
    Components --> EUI
```

箭头表示编译期依赖方向。

中立作者/发行数据由`cell_ui`持有。`cell_ui_eui`单向依赖`cell_ui`、EUI与
eui_components，提供唯一共享注册表和投影。Plot在组件库独立实现，数值采样在math，
它们不依赖Blueprint/Runtime/Player。Player的运行协调通过窄适配器使用Plot；
作者文档只接受有纯属性验证和精确Slot合同的代码注册控件，不接受任意custom Factory。

## eui

`eui` 是通用保留式 UI 基础库，负责：

- Widget Tree、布局、焦点、命中测试和事件传播；
- 通用输入控件、容器、文本、主题和绘制描述；
- 不带 Cell 产品含义的低层 View 状态。

`eui` 不包含 Console、日志级别、编辑器工作区栏目、统计命令或任何应用服务。

## eui_components

`eui_components` 是正式的应用级组合控件库，负责：

- 用多个 EUI Widget 组成可复用的产品界面结构；
- 提供只包含展示数据的 ViewModel；
- 统一 Cell 应用之间共享的工具型交互和默认视觉结构。

当前公开组件包括 `LogView`、`StatOverlay`、`ConsoleDrawer`、`EditorWorkspaceShell` 和
`Workbench`。其中 `Workbench` 提供与业务无关的应用空间组织与布局状态，
`EditorWorkspaceShell` 保留原有三栏产品壳契约；两者不互为别名或继承关系。它们可以包含
“日志”“统计”“工作区”等产品级展示概念，但不得直接持有领域服务或执行操作。

允许依赖：

- `eui`；
- `math`；
- 仅用于组件内部稳定标识等基础用途的第三方库。

禁止依赖：

- `app/*`、`arena/*`；
- `eui_winit`、winit、wgpu 或平台剪贴板；
- `ControlService`、数据库、网络、认证和具体领域执行器。

如果组件需要业务数据，应定义最小 ViewModel，由调用方完成适配。例如
`cell_console::ConsoleLine` 在应用层转换为 `eui_components::LogEntry`，而不是让
`LogView` 依赖 `cell_console`。

组合控件的声明式样式同样遵循字段级覆盖：Theme 提供语义基线，CSS 只形成显式
Style Patch。只设置一个颜色或尺寸不得冻结该组件的其它主题字段。`Workbench` 的
`WorkbenchStylePatch` 是这一协议在工作台组件上的实现。

编辑区布局由 `eui_components::WorkbenchViewGrid` 管理。它持有 Widget 形式的 View、
Group Tab 宿主和可序列化 Split Tree，但不知道文件、文档或终端类型；应用负责创建内容并
持久化快照。通用 `TabView` 提供页签身份、绘制和页面状态，ViewGrid 只增加跨组拖放、
Drop Zone、树分割和 Group sash。

View 复制和 Floating Window 是跨层操作：ViewGrid 生成带稳定 View/Group key 的
`ViewTransferRequest`；应用负责提供复制内容，窗口宿主负责创建平台窗口。只有外部操作成功
后才通过 `complete_copy` 或 `detach_view` 提交，避免组合控件依赖文档克隆或 winit 生命周期。

## eui_project

[eui_project](../../eui_project/README.md) 为正式应用提供 Explorer 投影，按只读状态生成能力，
不把项目依赖引入基础 Widget。正式应用由 `app/cell_editor` 装配 Desktop 集成宿主、用户目录提供器
和视图状态编解码，并采用异步 Controller，复用
`cell_project::task_host::ProjectTaskHost`，不使用同步验证宿主作为生产调度器。

## app 与 arena

应用和实验组合根负责：

- 持有业务状态和服务；
- 把领域模型转换为组件 ViewModel；
- 消费选择、点击、提交等 UI 输出并执行命令；
- 接入 `eui_winit`、系统剪贴板、渲染器和平台生命周期。

`arena/cell_eui_console` 因此保留 `StatController`、Console 会话、Control 请求和
`ConsoleLine -> LogEntry` 适配；工作区壳、日志视图和统计展示已经迁入
`eui_components`。

跨越 Control 与宿主帧策略的注册逻辑位于独立的 `eui_control`。它不包含 Widget，也不让
`eui` 或 `render` 反向依赖 Core；应用把 `UiFrameControl::policy()` 交给平台宿主。

## 组件进入本层的判定

满足以下条件的组合控件适合进入 `eui_components`：

1. 由多个基础 Widget 或一段非平凡交互组成；
2. 不依赖某个应用的服务对象或生命周期；
3. 输入可以表达为小型属性或 ViewModel；
4. 具有独立测试，并能被应用按 Widget 方式组合；
5. 默认视觉可配置，不要求调用方复制内部绘制代码。

只在单个应用出现、仍快速变化或必须直接操作领域服务的界面继续保留在应用或 Arena，
待契约稳定后再迁移。

## 共享项目浏览组件

`eui_components` 已实现 `ProjectExplorer` v1 与 `ProjectBrowser`。它们共享纯展示模型、
树/资源浏览交互及 Action 输出，供 Blueprint、UI、Scene 和统一编辑器组合使用。项目会话、Catalog、
事务、撤销/重做、权限和文件 I/O 仍属于 UI 之外的系统层，三个应用继续分别维护自己的 XML/CSS
页面布局。

详细边界、实施顺序和当前能力差距见
[项目会话、单一 Explorer 与统一事务系统](project-session-explorer.md)，视觉与交互稿见
[Project Explorer 组件设计](../../design/components/project-explorer/README.md)，已确认 UI 行为见
[Project Explorer 产品规范](../product/ui/project-explorer.md)。当前组件入口和能力边界以 [eui_components](../../eui_components/README.md) 为准。
