# Cell UI Editor 工作台 v1

## 元数据

- 状态：`draft`
- 最后更新：2026-08-14
- 目标平台：macOS / Web
- 设计画布：1440 × 900
- 关联实现：`app/cell_editor` 中的 UI Editor 工作区
- 关联视觉系统：[Cell Blueprint 视觉设计](../../cell-blueprint/README.md)（颜色、字体、面板/字段/芯片令牌一致复用）
- 关联产品说明：[`../../../../app/cell_editor/README.md`](../../../../app/cell_editor/README.md)

## 设计主张

UI 编辑与 Blueprint 编辑共享同一套 `eui` 视觉基础，本稿把两者的专业工作台
壳层统一起来，同时保留 UI Editor 自身的三段能力演进（V1 控件编排 → V2 主题/设备预览 →
V3 数据绑定与 `BlueprintUiBridge`）作为三种可切换的工作状态：

1. **设计**：当前已实现的核心布局——控件库、层级、画布实时预览、Inspector 属性面板、
   XML/CSS 源码，只做视觉统一，不改变信息架构之外的行为。
2. **预览与绑定**：把 V2 的设备/主题预览与 V3 的 `bind` / `bind-property` / `on-click`
   绑定活动合并成一个独立工作台，让作者在不离开当前文档的情况下检查响应式表现和
   `ui.command.*` / `ui.binding.*` 事件是否按预期转发。这是**提案**，尚未实现。

两个状态共享同一份 `.eui.xml` 文档模型，切换工作台不等于切换文档，这一点与 Cell
Blueprint 的编辑/调试/Agent 三态原则一致。

## 视觉稿

### 设计工作台

[![Cell UI Editor 设计工作台](design-workspace-v1.svg)](design-workspace-v1.svg)

### 预览与绑定工作台

[![Cell UI Editor 预览与绑定工作台](preview-bind-workspace-v1.svg)](preview-bind-workspace-v1.svg)

## 稳定壳层

| 区域 | 默认尺寸 | 职责 |
| --- | --- | --- |
| 命令栏 | 58 px | 产品身份、File/Edit/View/控件菜单、命令搜索、设备切换、保存与预览入口 |
| 模式活动栏 | 48 px（新增提案） | 控件库 / 层级 / 模板 / 绑定 / 预览 / 设置 |
| 左停靠区 | 278 px | 控件库、层级树，或预览设置（主题、设备、缩放） |
| 中心工作区 | 弹性 | 文档标签、EUI 实时画布、响应式预览网格 |
| 右停靠区 | 330 px | Inspector 属性面板，或 ViewModel 状态与 Execution Context |
| 底部面板 | 150 px | EUI XML/CSS 源码，或 BlueprintUiBridge 绑定活动日志 |
| 状态栏 | 30 px | 保存状态、控件计数、缩放、平台与绑定连接状态 |

当前实现的 `Left size="278"`、`Right size="330"` 与本稿一致，可直接复用；**模式活动栏为
本稿新增的信息架构提案**，现有实现把控件库、模板和层级堆叠在同一左栏内，未提供独立
切换入口。

## 设计工作台

- 沿用现有实现：控件库分「布局容器／基础控件／组件模板」三组，模板项使用与 Cell
  Blueprint 节点类别色同源的色板（`#34475E` 布局、`#2A6170` 基础控件、`#623D7C` 模板），
  与 [蓝图节点视觉系统](../../cell-blueprint/states/blueprint-node-visual-system-v1.md)
  的类别配色规则保持同一套令牌，不新造一套颜色语义。
- 画布展示的是当前作者正在编辑的 EUI 文档的**真实渲染预览**，因此使用浅色 UI 表面
  （`#EFF4FA` 卡片背景）与深色编辑器画布形成对比，帮助区分“正在编辑的界面”与
  “编辑器自身的界面”。
- 选中控件使用与蓝图节点选中态相同的 `2px #3FB2FF` 描边规则，并在四角加选择手柄，
  呼应 Inspector 中当前选中的层级路径。
- Inspector 新增「绑定」分组，直接呈现 `bind-property`、`on-click` 等 V3 元数据，
  而不是把绑定信息隐藏在弹层里；「状态预览」分组把设计系统要求的默认/悬停/按下/禁用
  四态并排展示，对应
  [`docs/product/ui/design-system.md`](../../../../docs/product/ui/design-system.md)
  中“通用组件至少定义默认、悬停、按下、键盘聚焦和禁用状态”的规则。
- 底部源码面板保留 XML/CSS 双标签，`bind-property`、`on-click` 属性名使用强调色
  高亮，让绑定语法在纯文本预览中也能被快速定位。

## 预览与绑定工作台（提案）

- 左栏切换为「预览设置」：主题（Ocean / Warm / Midnight，与 README 中已实现的主题
  切换一致）、设备断点（桌面 1440、平板 834、手机 390）、1x/2x 缩放。
- 中心区域改为响应式预览网格，三个设备画框并排渲染同一份文档，切换主题或设备时
  三个画框同步刷新，避免作者反复手动切换单一预览。
- 底部面板改为 `BlueprintUiBridge` 活动日志：显示连接状态、目标 `ExecutionContext`、
  已转发事件数，以及 `ui.command.*`（橙色）与 `ui.binding.*`（青色）事件的时间线，
  颜色分组呼应类别语义而非随意取色。
- 右栏改为 ViewModel 状态面板：展示当前绑定字段的实时值和 Execution Context 的
  连接信息，替代设计工作台里的 Inspector。
- 命令栏、活动栏与状态栏保持不变，仅内容区随模式切换，保证作者在两种工作台之间
  跳转时不丢失空间记忆。

## 模式切换

模式不是独立文档，而是同一份 `.eui.xml` 上的两种视图：

- 编辑维度：设计 / 预览与绑定。
- 文档状态：未保存 / 已保存 / 绑定连接异常（尚未定义视觉，需要后续稿件补充）。

## 实现边界

- 这是 v1 草案，不作为当前代码定位。正式壳层见[统一 Editor 模板](../../../../app/cell_editor/ui/cell_editor.eui.xml)，UI 文档展示与交互见 [UI 前端](../../../../frontend/ui/README.md)；作者命令与作品状态遵守[统一契约](../../../../docs/architecture/editor-interaction-command-contract.md)。
- `BlueprintUiBridge` 继续只转发 `ui.command.*` / `ui.binding.*` 事件到 `blueprint`
  的 `ExecutionContext`，不反向读取蓝图执行状态；绑定活动面板只读展示已转发事件，
  不新增第二份事件语义。
- 活动栏、绑定与预览工作台在未获批准前不得实现；实现前需先补充交互细节到
  [`docs/product/ui/`](../../../../docs/product/ui/design-system.md)。

## 评审重点

- [ ] 模式活动栏是否值得为当前信息架构的收益引入新的壳层元素
- [ ] 设计工作台的绑定分组是否让 Inspector 过载
- [ ] 预览网格在 1280 × 720 下三设备并排是否仍可读
- [ ] BlueprintUiBridge 活动日志的事件密度在长时间会话下是否需要过滤或分页
- [ ] 状态预览四态展示是否应作为所有输入类控件的默认 Inspector 行为
- [ ] macOS 触控板与鼠标操作在两种工作台下是否保持一致
