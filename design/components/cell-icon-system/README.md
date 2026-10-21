# Cell 小图标系统 v1

## 元数据

- 状态：`approved`
- 设计快照日期：2026-08-13
- 格式：SVG
- 标准画布：24 × 24
- 默认描边：1.75 px
- 运行时入口：`eui::Icon::from_ref`，资源由 [`cell_icons`](../../../icons/README.md) 注册

[![Cell 小图标系统总览](cell-icons-v1.svg)](cell-icons-v1.svg)

## 候选扩展

- [菜单图标候选 v1](menu-candidates-v1/README.md)（`implemented`）：用户提供的 9 个 SVG，整理为 16/20/24/32px，注册为 `cell/menu/` 并在 ui_showcase 展示。

- [编辑器入口图标 v1](editor-mode-icons-v1.md)（`review`）：`code-editor`、
  `blueprint-editor`、`scene-3d-editor`、`ui-editor`。
- [项目文档图标 v1](project-document-icon-v1.md)（`review`）：`project-document`，
  表达统一包含 Scene、Blueprint、UI 和其他资产的工程容器。
- [项目打包图标候选 v2](project-package-icon-options-v2.md)（`review`）：三个简化的
  打包方向，等待选择后替换 `project-document`。
- [项目身份图标候选 v3](project-identity-icon-options-v3.md)（`review`）：参考 UE 项目文件、
  项目浏览器缩略图和 Cell 独立工程容器的三个方向。

## 图标总览

- [Project Browser 与 Hierarchy 图标 v1](browser-hierarchy-v1/README.md)（`implemented`）：文件夹两态、蓝图场景、UI 场景、3D 场景与五档尺寸，附 Figma 可编辑组件。

点击任意图标可打开对应的独立 SVG。

### 文件与编辑

| 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [![file-new](icons/file-new.svg)](icons/file-new.svg) | `file-new` | [![folder-open](icons/folder-open.svg)](icons/folder-open.svg) | `folder-open` | [![save](icons/save.svg)](icons/save.svg) | `save` | [![undo](icons/undo.svg)](icons/undo.svg) | `undo` | [![redo](icons/redo.svg)](icons/redo.svg) | `redo` |
| [![copy](icons/copy.svg)](icons/copy.svg) | `copy` | [![paste](icons/paste.svg)](icons/paste.svg) | `paste` | [![trash](icons/trash.svg)](icons/trash.svg) | `trash` | [![search](icons/search.svg)](icons/search.svg) | `search` | [![settings](icons/settings.svg)](icons/settings.svg) | `settings` |

### 面板与视图

| 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| [![sidebar-left](icons/sidebar-left.svg)](icons/sidebar-left.svg) | `sidebar-left` | [![sidebar-right](icons/sidebar-right.svg)](icons/sidebar-right.svg) | `sidebar-right` | [![panel-bottom](icons/panel-bottom.svg)](icons/panel-bottom.svg) | `panel-bottom` | [![layout-grid](icons/layout-grid.svg)](icons/layout-grid.svg) | `layout-grid` |
| [![fullscreen](icons/fullscreen.svg)](icons/fullscreen.svg) | `fullscreen` | [![fit-view](icons/fit-view.svg)](icons/fit-view.svg) | `fit-view` | [![zoom-in](icons/zoom-in.svg)](icons/zoom-in.svg) | `zoom-in` | [![zoom-out](icons/zoom-out.svg)](icons/zoom-out.svg) | `zoom-out` |

### Blueprint

| 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [![node](icons/node.svg)](icons/node.svg) | `node` | [![node-add](icons/node-add.svg)](icons/node-add.svg) | `node-add` | [![pin-connect](icons/pin-connect.svg)](icons/pin-connect.svg) | `pin-connect` | [![pin-disconnect](icons/pin-disconnect.svg)](icons/pin-disconnect.svg) | `pin-disconnect` | [![auto-layout](icons/auto-layout.svg)](icons/auto-layout.svg) | `auto-layout` | [![details](icons/details.svg)](icons/details.svg) | `details` |

### 运行与调试

| 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [![play](icons/play.svg)](icons/play.svg) | `play` | [![stop](icons/stop.svg)](icons/stop.svg) | `stop` | [![pause](icons/pause.svg)](icons/pause.svg) | `pause` | [![step-over](icons/step-over.svg)](icons/step-over.svg) | `step-over` | [![compile](icons/compile.svg)](icons/compile.svg) | `compile` | [![bug](icons/bug.svg)](icons/bug.svg) | `bug` | [![breakpoint](icons/breakpoint.svg)](icons/breakpoint.svg) | `breakpoint` |

### 状态与访问

| 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 | 图标 | 名称 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| [![info](icons/info.svg)](icons/info.svg) | `info` | [![success](icons/success.svg)](icons/success.svg) | `success` | [![warning](icons/warning.svg)](icons/warning.svg) | `warning` | [![error](icons/error.svg)](icons/error.svg) | `error` | [![visibility](icons/visibility.svg)](icons/visibility.svg) | `visibility` | [![hidden](icons/hidden.svg)](icons/hidden.svg) | `hidden` | [![lock](icons/lock.svg)](icons/lock.svg) | `lock` | [![unlock](icons/unlock.svg)](icons/unlock.svg) | `unlock` |

## 规范

- 图标使用 `currentColor`，不把业务颜色固化进资源。
- 默认使用圆头、圆角连接；端点至少距离画布边缘 2 px。
- 16 px 显示时描边不低于 1.5 px；20/24 px 使用 1.75 px。
- 状态色由控件决定：默认 Text、悬停亮化、Accent 表示当前操作、Danger 表示破坏性操作。
- 带框图标的内外轮廓保持至少 2 px 间距，避免小尺寸糊成实心块。
- 正式包将单色图标声明为 `Symbolic`，EUI 用控件状态色着色；`Original` 资源保留原色。
  不向路径注入填充或在 Widget 中改写 SVG。

## 清单（39）

### 文件与编辑

`file-new`、`folder-open`、`save`、`undo`、`redo`、`copy`、`paste`、`trash`、
`search`、`settings`

### 面板与视图

`sidebar-left`、`sidebar-right`、`panel-bottom`、`layout-grid`、`fullscreen`、
`fit-view`、`zoom-in`、`zoom-out`

### Blueprint

`node`、`node-add`、`pin-connect`、`pin-disconnect`、`auto-layout`、`details`

### 运行与调试

`play`、`stop`、`pause`、`step-over`、`compile`、`bug`、`breakpoint`

### 状态与访问

`info`、`success`、`warning`、`error`、`visibility`、`hidden`、`lock`、`unlock`

独立设计 SVG 位于 [`icons/`](icons/)，是本版评审快照；运行时唯一正式源位于
[`icons/packs/cell/`](../../../icons/packs/cell/manifest.json)。应用不读取本设计目录。
新设计批准后进入正式包清单并生成稳定引用，随后以正式包为修改入口；设计快照只在
归档新设计版本时更新，不要求与运行时源双写。

运行 `ui_showcase` 的图标验证页，在 16/20/24/32 逻辑像素、深浅主题、真实高 DPI 和
状态着色下检查效果。设计批准不等于运行时视觉或交互验收通过。
