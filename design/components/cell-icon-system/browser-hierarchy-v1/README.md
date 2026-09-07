# Project Browser 与 Hierarchy 图标 v1

- 状态：implemented
- 更新时间：2026-09-07
- 目标平台：Desktop / Web；本轮运行验收记录见下方。
- 主画布：1200 × 921；尺寸状态校验：1200 × 779。
- 基线：`codex/icon-resource-management`，`3796ee7`。
- [Figma 可编辑设计与组件](https://www.figma.com/design/sBhNHx9UAbj0CTZ5k7u63h?node-id=6-2)
- [25 个 SVG 下载包](svg-icons.zip)
- [既有图标规范](../README.md#规范) · [Project Browser 产品规范](../../../../docs/product/ui/project-explorer.md)

![图标与使用预览](overview.png)

## 图标

| 语义 | 24 px 设计快照 | 正式稳定引用 |
| --- | --- | --- |
| 文件夹关闭 | [folder.svg](icons/folder.svg) | `cell/navigation/folder` |
| 文件夹展开 | [folder-open.svg](icons/folder-open.svg) | `cell/navigation/folder-open` |
| 蓝图场景 | [blueprint-scene.svg](icons/blueprint-scene.svg) | `cell/resources/blueprint-scene` |
| UI 场景 | [ui-scene.svg](icons/ui-scene.svg) | `cell/resources/ui-scene` |
| 3D 场景 | [scene-3d.svg](icons/scene-3d.svg) | `cell/resources/scene-3d` |

四个语义类别，共五种形态，每种提供 16、20、24、32、48 px，总计 25 个 SVG。
24 px 文件不带尺寸后缀；其余文件使用 `-16`、`-20`、`-32`、`-48`。
图标全部由可编辑矢量路径组成，没有字母、Unicode 或字体图标占位。

蓝图用根节点分支到两个节点；UI 用顶栏、侧栏与内容区组成画布；
3D 用等距立方体的三个可见面。文件夹的展开/关闭保留相同标签与视觉重心。
16 px 使用专门几何和 1.5 px 描边，20 / 24 px 使用 1.75 px；
32 / 48 px 对 24 px 轮廓等比缩放。

所有来源均为 Symbolic SVG，使用 `currentColor`，由控件状态提供着色。
Figma 深浅示例颜色绑定到本文件的变量；受 Starter 套餐限制，两种主题以显式变量和并排画布展示。
这些展示色不是新增的运行时主题权威来源。

![尺寸与状态校验](size-state-qa.png)

## 接入范围

- ProjectBrowser Source Tree：目录关闭/展开使用同一资源族；三类场景使用类型图标。
- Asset View：Tiles 中心显示 48 px 图标，List 使用 16 px；保留默认 muted 与选中 accent。
- ProjectExplorer v1：同步替换文件夹与三类场景的树行及拖动预览占位。
- Cell Editor 与三个 Arena Workbench：宿主注册 builtin 图标包，避免引用落入缺失资源后备图形。
- Browser 的 Tree、Asset View、Tiles、List 与最大化按钮复用已有矢量资源。
  常规前进、后退、向上、刷新导航符号保持原实现。

Figma 中的 Hierarchy 是场景类型图标的使用示例。
当前领域编辑器自己的完整 Hierarchy 面板仍受各编辑器实现范围限制，本次没有新增领域层级功能。

本目录是版本化设计快照。运行时唯一来源位于
[正式图标包](../../../../icons/README.md)，应用不直接读取本目录。
正式接入包括尺寸变体、生成常量、可见图标请求与共享图集绘制；没有新增独立 SVG 渲染管线。

## 验证记录

- Figma：已检查总览、深浅主题、16/20/24/32/48 px、默认/悬停/选中状态；透明背景与版面布局已校正。
- 环境：`python3 scripts/check_environment.py` 通过，受跟踪 LFS 资源已实体化。
- 图标：`cargo test --locked -p cell_icons --features builtin,test-fixtures`，36 项通过；覆盖所有 44 个注册图标的 5 档尺寸与 1×/2× DPR，并验证 16 px 命中专用来源。
- 组件：`cargo test --locked -p eui_components`，166 单元 + 5 集成测试通过；`cargo check --locked -p eui_components --target wasm32-unknown-unknown` 通过。
- 宿主：Cell Editor 与三个 Arena Workbench 的 `cargo check --locked`，以及同包的 wasm32 检查均通过。
- 组合回归：`cargo test --locked -p cell_editor unified_layout_owns_one_browser_in_the_bottom_panel`，1 项通过，确认宿主注册五种图标。
- 静态检查：`cargo fmt --all -- --check`、`python3 scripts/workspace_dependencies.py --check`、`python3 scripts/generate_icons.py --check`、`python3 scripts/check_docs.py` 与 `git diff --check` 通过。

实际运行使用全新隔离 fixture：

```bash
cargo run --locked -p cell_project --example create_project_fixture -- /tmp/CellIconQA-20260907.cell
CELL_PROJECT_PATH=/tmp/CellIconQA-20260907.cell CELL_USER_DATA_PATH=/tmp/CellIconQA-20260907-user-state CELL_PROJECT_ACCESS=read-only cargo run --locked -p cell_editor
```

Desktop 已构建并启动。未打包二进制的 CUA 入口返回 `Invalid app: cell_editor_desktop`；
随后使用同一构建产物的临时 macOS app bundle，已被识别为 `dev.cell.icon-qa.20260907`，
但读取窗口持续返回 `Computer Use server error -10005: timeoutReached`。
进程采样显示主线程在正常 NSApplication 事件循环，不能将工具超时判定为产品卡死。
**本轮未完成原生窗口的截图、图标切换与实际 DPI 交互验收；Web 仅有编译证据。**
上方两张图均为已检查的 Figma 设计截图，不是应用运行截图。
