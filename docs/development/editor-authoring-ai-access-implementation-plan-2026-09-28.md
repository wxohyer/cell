# 编辑能力与 AI 接入补全实施计划

日期：2026-09-28。状态：**实施中，已获用户授权按阶段验证并以中文提交**。
阶段结果和剩余门禁见[实施记录](editor-authoring-ai-access-progress-2026-09-28.md)。
依据：[Login 制作与 AI 操作缺口报告](login-authoring-gaps-2026-09-28.md)。
审计起点：`interractive@014784ab`，含当时已有的 TitleBar、画幅与图标修改。
计划整理期间当前 HEAD 已进入 `ef8f438c`，已有修改及计划初稿已被提交；本次最终补充仍是文档修改。
编码启动时在阶段 0 复核当时 HEAD 与差异，保留此前工作。

本计划按“除 E5 外尽量完成，成本过高的先登记”理解本次要求。
本文 E / A 编号只对应 Login 报告；阶段编号也不替代此前重构计划的 M / P 阶段。

## 1. 范围与交付目标

本轮实现 E1、E2、E3、E4、E6，以及 A1–A6 的可交付主干。
E5 的 UI 事件到 Blueprint 绑定、登录认证、注册导航和业务校验不进入本轮。
普通 Button 激活、TextInput 输入与预览观察属于基础交互，不扩展业务绑定。

最终应能完成两条完整工作流：

1. **人操作**：开发启动 → 打开项目 → 搜索并添加组件 → 连续修改内容与样式 →
   配置密码输入 → 项目保存全部已确认修改 → 退出 → 重开保留同一作品。
2. **AI 操作**：连接用户正在运行的编辑器 → 查询授权项目与文档 → 发现能力 →
   基于确切目标与版本准备修改 → 查看 Diff → 应用 → 查询回执 → 保存 →
   查询预览结构与几何，并结合截图核对结果。

本轮先完成 macOS 原生接入；共享编辑、保存、属性、语义与协议模型保持 wasm32 兼容。
Web 实际编辑与保存需验证；Web 的外部 MCP 传输以及 Windows 原生辅助功能桥单独登记后续项。

## 2. 当前事实与容易误判的地方

| 当前源码事实 | 对实施的约束 |
| --- | --- |
| 默认 `save_project()` 使用 `CreateCheckpoint`；`ui_save()` 使用 `CommitWorkingCopy` | 项目保存需要补正式保存行为，不能只改菜单名称。 |
| 已存在 `ProjectCommand::SaveAll` 枚举，但普通事务分支返回 Unsupported | 需要在 Project 层实现生产 SaveAll；不能把枚举存在当作能力已完成。 |
| feature 下已有 `save_all_session_edits` / `save_all_in_session` | 单独接项目级入口，沿用 EditCursor / saved_through；不能用实验路径证明生产默认路径通过。 |
| UI 属性支持正式 `attribute.<key>` 修改及 Null 清除覆盖 | 新 Inspector 字段复用现有 Action / Adapter；不直接写作品 JSON。 |
| TextInput 已支持 placeholder、禁用、只读、失焦提交等部分参数 | 先补参数一致性与 Inspector 投影。密码模式、输入类型和系统自动填充还需要基础能力。 |
| `read-only` 注册名称与构造器读取的 `readonly` 有差异 | 加入参数注册、构造与回写一致性回归，兼容旧参数再统一规范写法。 |
| Palette 已提供虚拟 Button、bounds、Activate 与目标租约 | NoFrame 的根因仍需定位，不以“添加一个 bounds”作为已确定修复。 |
| AssetView 只有 List 根；ContextMenu 只有 Menu 根语义 | 这两处可直接补条目投影和正式语义动作。 |
| 内层 UI Preview 是单独的 UiScene，当前主要透传绘制 | 预览观察可复用现成几何；辅助操作需要有身份、有焦点与动作路由的代理。 |
| 正式端口已有 query_domain、prepare_command、apply_prepared | AI 接入主要补 Host 和传输，不重建作者模型、历史或领域命令。 |
| 没有通用的耐久 lookup_receipt(command_id) 端口 | 首期回执观察必须说明缓存时效与进程重启后的 Unknown，不承诺跨重启去重。 |

源码、Cargo manifest 和本轮验证优先于历史状态说明。
既有[模块化补全计划](cell-editor-modularization-implementation-plan-2026-09-26.md)与
[内存优先施工记录](editor-memory-first-implementation.md)只用于衔接原有边界和未完成门禁。

## 3. 所有权和架构

遵守[输入、命令与作品权威契约](../architecture/editor-interaction-command-contract.md)。

```mermaid
flowchart LR
    Human["人 / 辅助技术"] --> Input["统一 Input"]
    Input --> Frontend["前端意图 / Draft"]
    Frontend --> Host["Cell Editor Host 调度"]
    AI["AI 客户端"] --> Bridge["本机 MCP / CLI 桥"]
    Bridge --> Endpoint["运行中应用的窄端点"]
    Endpoint --> Host
    Host --> Ports["已有 ProjectSession 端口"]
    Ports --> Adapter["领域 Adapter"]
    Ports --> Project["项目事务 / 历史 / 发布 / 恢复"]
    Project --> Snapshot["授权状态 / Diff / 回执"]
    Snapshot --> Host
    Host --> Views["Workbench / 预览观察"]
    Views --> Endpoint
```

| 所有者 | 本轮新增责任 | 保持的边界 |
| --- | --- | --- |
| `cell_project` | 生产 SaveAll；必要的状态 / 查询扩展 | 唯一作者权威、事务和发布；不依赖 EUI / app。 |
| `editor/ui` | 属性参数纯校验、规范化、能力描述与正式 Action | 不持 Widget、窗口或第二套历史。 |
| `frontend/ui` | 类型化 Inspector、Draft / 结果显示、Palette 与预览代理 | 不直接发布作者文件。 |
| `eui` | TextInput 密码基础、样式参数、语义条目及场景公共机制 | 不识别项目、资产或 AI 客户端。 |
| `eui_components` | AssetView 条目语义与应用控件组合 | 不打开项目、不执行领域作者命令。 |
| `eui_winit` | macOS AX 桥、首次激活、窗口坐标和就绪诊断 | 不在平台回调中运行领域命令。 |
| `app/cell_editor` | 启动、唯一会话调度、活动文档观察、本机端点与桥接装配 | 不复制属性业务规则，不向客户端暴露可变 Controller。 |

首期在既有包内增加窄模块。只有出现独立的多消费者合同才评估抽共享 crate；
新增依赖边同步维护依赖理由与检查器，不向 project / semantics 引入 UI 依赖。

## 4. 全量缺口映射与本轮边界

| 报告项 | 本轮交付 | 阶段 | 后续范围 |
| --- | --- | --- | --- |
| E1 | 原子生产 SaveAll；统一项目保存；区分文档保存 / 检查点；全域回执刷新 | 1 | 保存中继续编辑、内存优先切生产默认。 |
| E2 | 动态搜索完整场景复现、命中修复、父目标租约与三类输入等价 | 0、2 | 无预设延期；必须关闭已复现问题。 |
| E3 | TextInput 现有配置、密码遮罩、明确的类型能力与参数一致性 | 3、4 | 系统密码管理器、自动填充、移动软键盘集成。 |
| E4 | 常用视觉字段、主题 / 继承 / 覆盖、重置、基础按钮类型；评估并尽量接通有限字重 | 3、5 | 完整字体管理器、主题 / CSS 设计器。 |
| E5 | 本轮不实施 | — | 继续保留独立业务绑定议题。 |
| E6 | 有界提交诊断、连续确认不静默丢失、正确的 pending / 失败 / 冲突呈现 | 0、1 | 不以放宽版本检查换取“连续输入成功”。 |
| A1 | 可重复开发包、VS Code 调试入口、应用 / 窗口身份、首次 AX 就绪诊断 | 0、2 | 外部工具对裸进程 / 多进程的发现限制。 |
| A2 | 卡片、资源、菜单语义与几何；过期目标拒绝 | 2 | Windows UI Automation / Linux 原生桥。 |
| A3 | 作者状态与工作台观察分离的结构化查询 | 6 | 复杂跨窗口协作状态。 |
| A4 | 连接运行中应用的本机端点；CLI 与 stdio MCP 桥 | 6 | 公网服务、远程认证部署、Web 客户端外部传输。 |
| A5 | 原版本 prepare/apply、完整目标、可查询的有界回执与 Unknown 处理 | 6 | 跨重启耐久回执索引与确切去重。 |
| A6 | 完整只读预览结构 / 几何；基础 Label / Button / TextInput 语义代理及动作 | 7 | 任意嵌套 Popup / Modal / 复杂文本的透明预览 AX 透传。 |

## 5. 分阶段实施

### 阶段 0：固定复现、基线和实施决策

**工作**

1. 固定当前 dirty 工作区的文件清单和基线；不把前序修改重做或覆盖。
2. 创建隔离的临时 `.cell` 回归项目，保留 `wcr.cell` 的现有作品。
3. 固定 E2 搜索序列：TextInput → Label → Button → 空搜索；
   核对布局、Widget / virtual ID、裁剪、输入目标、焦点、lease 和创建结果。
4. 固定 E6 时序：同帧多 Submitted、相邻帧确认、Enter 后 blur、IME 结束、
   第一笔 pending 时编辑下一字段、失败与切页期间的迟到结果。
5. 为诊断增加关联信息：字段 key、完整目标、基线、提交序号、command_id、
   queue / prepare / apply / receipt / snapshot 阶段。诊断不记录输入框正文。
6. 记录保存、预览重建和组件过滤的固定样本；用于后续性能和几何对照。
7. 明确 SaveAll 历史语义、属性参数规范、端点权限和结果状态合同；
   若改变长期公共合同，在实施前补相应 ADR / API 设计。

**交付**：复现用例、证据路径、根因或仍未确认的假设、各阶段最终文件所有权。
目前 E2 / E6 / 首次 AX timeout 均不能预写为已确认根因。

### 阶段 1：E1 保存闭环与 E6 提交可靠性

#### 1.1 保存入口

| 用户意图 | 目标行为 |
| --- | --- |
| “保存界面 / 保存蓝图 / 保存场景” | 保存明确文档的已确认作者 WorkingCopy。 |
| 文件菜单“保存项目”、Cmd/Ctrl+S | 一次保存该 ProjectSession 中全部 dirty 作者文档，含关闭页签和非活动文档。 |
| 检查点 | 独立保留明确名称；不代替保存 dirty 作者文档。 |

保存不自动确认当前 Widget 中尚未提交的 Draft。
先按原字段协议完成已发生的确认动作，再冻结保存候选；仍未提交的字段明确显示为待确认。

#### 1.2 生产原子 SaveAll

1. 在 `cell_project` 的普通准备 / 事务路径实现 `SaveAll` 分支。
2. 从唯一 ProjectResourceState 冻结全部 dirty WorkingCopy；不是扫描打开的页签。
3. 复用单文档 CommitWorkingCopy 的领域保存校验、权限、依赖与读取证据。
4. 在同一候选状态中累计所有资源提交，生成完整 ChangeSet / Diff。
5. 对批次内相互引用的资源，以完整候选统一验证；不能因逐个保存的中间版本变化产生错误引用。
   完成全部校验后，一次进入现有发布器推进 Head；某一资源失败时整批保留旧发布状态。
6. 消费一笔结果后刷新所有受影响文档的 saved revision / dirty 与 Browser 投影。
7. 无 dirty 文档时明确返回无变化 / 已保存，不为无变化制造作者历史。
8. 生产 SaveAll 沿用 CommitWorkingCopy 的项目历史语义，整批只形成一个保存 ChangeSet。
   Undo 整批恢复保存前的资源版本与 dirty 状态，已确认作者正文仍保留；Redo 整批恢复保存结果。
   测试 Undo / Redo 后重开，不简单删除既有历史，也不增加第二套“保存历史”。
   feature 的作者编辑历史沿用其会话合同，不强制伪装成生产保存 ChangeSet。

不能循环 `ui_save()` / `scene_save()` 冒充原子 SaveAll。

#### 1.3 feature 路径

- 为 `memory-authoring-test` 建立项目级保存适配，复用 `save_all_session_edits`。
- 来源为实际会话 published revision 与 EditCursor，当前活动编辑器种类不决定保存范围。
- 返回并保留 `AcceptedInSession` / `saved_through` 的真实含义。
- 验证已有生产 dirty WorkingCopy、feature 会话却没有新增 accepted edit 的情况；
  若不支持，明确返回能力边界，不能以 Validated 冒充已保存。
- 本阶段不切内存优先生产默认路径，不引入保存并发重基。

#### 1.4 连续字段提交

- 优先修复阶段 0 证明的丢失点；字段实例保持稳定，多个提交各有明确的状态与结果。
- Enter / blur 同一次确认只形成一次请求；取消或未变化为零事务。
- 将单个 `submitted` 展示状态扩展为有界、按字段 / 请求关联的状态，
  仅在确认存在多笔待交接时需要；它不存另一份作者正文。
- Busy、只读、失效、冲突不能悄悄清掉用户输入：保留可重新确认的文本并给出具体原因。
- 各候选保留建立时的完整目标和基线；不在派发时静默换成最新 revision。
- 多字段若需同基线原子修改，应作为显式批量编辑语义，一次 Command；
  不把独立 Enter 操作暗中合并以掩盖调度问题。
- 已发出的命令结果始终由 Host 消费；切页只改变结果的显示目标。

**主要文件**：`project/src/{command,history,transaction,session_save,session_port}.rs`，
`app/cell_editor/src/{command,project_controller,ui}.rs`、`project_controller/ui_author.rs`，
`frontend/ui/src/{inspector_rows,author_view}.rs`。

**退出门禁**：三域多文档与关闭页签 SaveAll、新进程重开、整批失败隔离、未知结果恢复、
默认 / feature 分别通过；名称 / 文本 / Slot 连续确认、IME、失败及切页结果全部可核对。

### 阶段 2：E2 / A1 / A2 开发启动与可操控性

#### 2.1 正式开发入口

- 扩展现有 `package_macos_app.py`，支持可重复更新开发包，明确旧包 / 运行中包处理。
- 增加 VS Code 构建任务与 `.app` 内二进制调试配置，保留必要的现有调试入口。
- 使用固定 Bundle ID；另外提供实例身份、PID / 启动身份、窗口与当前项目观察。
- 首次 AX 请求、事件循环唤醒、完整树发布、窗口可见分别记录就绪信息。
- 复现后再决定是否缓存可同步返回的初始语义树；复用当前 macOS AccessKit 桥。
- 从实例信息连接已打开的编辑器，不为 AI 再创建第二个可写 ProjectSession。

Cell 可以改善应用身份和启动就绪，不能承诺外部工具一定能操控所有裸进程。

#### 2.2 Palette 与共享几何

- 用真实 UiScene 定位首次失效环节：卡片布局 → 场景索引 → 语义快照 →
  AccessKit bounds → OS AXFrame → 动作回执。
- 验证搜索重建后的零尺寸初态、布局 / 发布顺序、scroll / Collapse 与旧 AX 对象。
- 区分渲染脏标志和有效动作租约；如需改身份策略，保留父目标、文档与基线校验，
  不能仅去掉 epoch / revision 使旧请求命中新父容器。
- 需要时修正真实子内容 clip 与语义 clip 的差异；不立即重写全部布局系统。

#### 2.3 资源与菜单语义

- AssetView 提供真实虚拟条目，身份基于资源完整 key；Tiles / List / 排序共用身份。
- 显示正确名称、类型、选择、启用状态、有效边框和可见范围；复用选择 / 激活 / ContextRequested。
- 支持语义滚动定位；隐藏或过期资源明确不可操作。
- ContextMenu 复用 MenuItem UUID、enabled 与实际 item bounds，暴露 MenuItem 和 Activate。
- 语义激活与鼠标输出相同意图；菜单关闭 / 禁用后不能继续执行旧条目。

**主要文件**：`scripts/package_macos_app.py`、`.vscode/{tasks,launch}.json`，
`eui_winit/src/accessibility/{macos.rs,../accessibility.rs}`，
`frontend/ui/src/ui_widget_palette.rs`、`eui/src/widgets/scene{.rs,/semantics.rs}`，
`eui_components/src/project_browser/asset_view.rs`、`eui/src/widgets/context_menu.rs`。

**退出门禁**：开发启动、第一次 / 第二次连接、遮挡恢复；新鲜 AXFrame 与截图一致；
连续筛选和滚动的鼠标 / 键盘 / 辅助激活各创建一次；旧父目标、旧文档和失效菜单均拒绝。

### 阶段 3：E3 / E4 类型化属性与 Inspector 基础

建立一个明确的参数映射链：

```text
已有控件注册能力 → UI 领域属性描述 / 校验 → Inspector 稳定字段
→ 冻结 Draft → ui.property_set / 正式批量 Action
→ Project 回执 → 预览构建 / 受控样式更新
```

1. 核对每个字段的规范属性名、参数类型、范围、默认值与缺省含义。
   使用显式作者属性白名单，不自动开放注册表里的 bind、事件、脚本或 command 字段。
2. 修复 `read-only` / `readonly` 的注册与构造一致性；旧合法参数兼容读取，
   新写入使用统一名称；两种写法同时存在时拒绝冲突或明确优先规则。
3. 按实际控件类型投影可用字段，提供文本、枚举、布尔、数值、颜色 / token 编辑。
4. 显示继承、自定义值、主题 token 三种来源；Null 重置覆盖，不把计算值写成作者默认值。
   清除覆盖后重算 stylesheet / attribute / theme 的有效优先级；不能仅调用 Inherited 更新
   而跳过仍有效的 stylesheet。必要时先使用正确的完整预览构建，再优化增量。
5. 多选时仅显示共通能力和真实混合值；明确每项修改是单目标还是批量一次事务。
   普通属性现有 `ui.property_set` 是单目标；多选字号 / 颜色等需要补正式、有界的批量属性语义，
   保留同一冻结基线、完整目标与一次事务。不能循环单目标命令冒充原子批量。
6. 布局尺寸 / Anchor / Margin 继续归父 Slot；Widget padding 和装饰样式单独归类。
7. 属性变化先由领域校验；预览更新复用 `BuildOutput.update_style_field` 等已有能力，
   不能先改 Widget 再把它当作品正文保存。

**首先开放**：placeholder、enabled / disabled、readonly、submit-on-blur 与已有有效控件参数。
`error` 区分静态展示参数与以后业务验证结果；本轮不实现 E5 的认证 / 业务校验。

**主要文件**：`eui/src/declarative/builder/{registry,builtins,bindings,styles}.rs`，
`editor/ui/src/{discovery,layout_adapter}.rs`，
`frontend/ui/src/{inspector_schema,inspector_rows,author_view}.rs` 与现有 Inspector XML/CSS 模板。

**退出门禁**：每个已开放字段都经过“构造 → GUI 编辑 → 正式命令 → Undo/Redo → 保存重开 →
预览”，非法输入不改作品；主题 token 和重置后来源保持；没有配置项存在但运行时无效果的假能力。

### 阶段 4：E3 密码输入基础

密码是登录界面的必要能力，成本中等，纳入本轮独立组件阶段。

- TextInput 保留真实输入缓冲，显示通过独立遮罩投影；不把遮罩字符写入正文。
- 支持 text / password 两种可靠模式，开放 placeholder、只读 / 禁用与提交方式。
- Unicode 光标、选择、删除、横向滚动、IME、粘贴与提交仍沿原通用输入路径。
- 密码模式的复制 / 剪切、辅助语义、默认观察与日志采用明确保护策略。
  作者定义的默认文本与预览运行时输入分别归属；本轮预览不填入真实账号密码。
- 声明式参数、能力描述和 Inspector 同步开放；样式 / 度量与遮罩字形一致。
  密码与 multiline 等参数组合在领域 / 构造纯校验阶段明确接受或拒绝。
- email / number 等输入意图只有在有效行为接通后才宣称支持；
  不能给系统自动填充提供一个没有宿主实现的开关。

**主要文件**：`eui/src/widgets/text_input.rs`、声明式 registry / builtins / styles，
`eui/src/widgets/scene/semantics.rs`、必要的 `eui_winit` 参数转换，UI 属性映射。

**退出门禁**：中英文 / Unicode / IME、选择和编辑正确；正文与遮罩分离；语义与观察不暴露密码；
配置可以撤销、保存重开，运行输入不改变作者 dirty / revision。

### 阶段 5：E4 常用视觉能力补全

| 控件 | 本轮优先字段 |
| --- | --- |
| Label | 字号、颜色、已有字体族、文本对齐；有限字重在能力核对后接通。 |
| Frame | 背景、圆角、边框颜色 / 厚度、padding；已有阴影参数按能力开放。 |
| Button | 主 / 次 / 文本等实际有效类型、文字样式、背景、边框、圆角、padding；hover / pressed / disabled 来源。 |
| TextInput | 字号、正文 / 占位颜色、背景、普通 / focus / disabled 边框与圆角。 |

所有字段先复用已有 CSS / attribute / Theme token。若 Button 类型需要新增枚举，
同步构造器、类型校验、主题投影和语义，不靠某个前端临时改颜色冒充组件类型。
Label 文本对齐、Button 主 / 次 / 文本枚举以及 TextInput disabled 动态样式并非现成完整配置，
本轮按基础模型 → 构造 / adapter → Inspector → 回归的纵切补齐。

字重目前没有三个控件共同的声明式路径。本轮预留独立纵切：样式请求、测量、字形选择、
预览更新与字体产物一致；先覆盖有限、真实可用的字体权重。
如必须同时扩展字体浏览、下载或完整 CJK 多字体回退系统，拆出后续事项，
同时写清本轮支持的控件 / 字体 / 权重，不显示失效字段，也不采用重复绘字伪造加粗。

**退出门禁**：登录界面可通过 GUI 设置标题层级、面板装饰、主按钮与输入状态；
Light / Dark 与 1× / 2× 渲染正确；token、覆盖、重置及保存重开结果一致；
字体 / 样式修改不造成无关文档重建或字体图集无界增长。

### 阶段 6：A3 / A4 / A5 运行中应用的 AI 接入

#### 6.1 第一期连接方式

建议采用“运行中编辑器本机端点 + CLI / stdio MCP 桥”。
macOS 首先使用 Unix 本地通道；桥接进程只转发，不打开第二个项目写会话。
应用的唯一 Host 在安全调度点处理请求，并通过既有 ProjectSession 端口执行。

MCP 桥的标准输入输出遵守 JSON-RPC 与初始化 / 版本协商；日志另走 stderr。
这些是标准协议要求，具体兼容版本在实施时核对客户端，不能因规范更新顺带升级锁定依赖。
参考：[MCP transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports)、
[MCP tools](https://modelcontextprotocol.io/specification/2025-11-25/server/tools)。

提供实例发现和绑定：可执行文件 / build identity、实例 ID、PID / 启动身份、
窗口、项目身份与端点就绪。多个实例明确选择；连接失败不能默认另启编辑器来接管项目。
端点按本机用户与已授权能力绑定 Principal；请求内自报 Principal 不能获得权限。
查询 / 准备与应用权限分别声明，范围绑定项目与实例。支持退出清理、失效实例与有界重连。
首期客户端是当前本机用户的受限代理：Host 在 query / prepare / apply 前核对能力子集及项目 / 资产范围，
再调用已有绑定 Principal 的同一会话，不能把认证通过直接等同于宿主全部权限。
全项目保存需要完整项目保存授权；若以后引入独立 Principal，扩展同一权威会话的授权接入合同。

#### 6.2 初版能力面

下表是**拟议外部能力名称**，不是宣称现有同名 Rust API。

| 能力 | 内容与正式来源 |
| --- | --- |
| `editor.instances` / `editor.attach` | 本机实例发现、选定窗口与既有会话，返回能力。 |
| `editor.state` | 活动窗口 / view / group、观察 generation、文档与模式、pending；作品状态取授权会话。 |
| `project.catalog` / `document.query` | 文档复用授权 domain query；资产枚举在 Project 层核实或新增授权、分页与元数据过滤端口；返回版本绑定的分页与 SemanticRef。 |
| `capabilities.discover` | 复用领域 schema、参数、Affordance、预算与可执行性。 |
| `command.prepare` | 保留完整目标、项目 / 作者基线，返回冻结 Diff 与 prepared handle。 |
| `command.apply` | 消费原 prepared command，重新检查权限 / 基线，走原 ProjectSession。 |
| `operation.get` / `operation.wait` | 有界查询请求、已交付结果与错误，不从 UI 文本猜命令是否成功。 |
| `document.save` / `project.save_all` | 复用阶段 1 正式保存入口。 |
| `history.undo` / `history.redo` | 复用现有 Project 历史。 |
| `editor.view_intent` | 激活明确文档、切设计 / 预览、fit 等视图意图；与作品命令分开。 |
| `preview.observe` | 接阶段 7 的只读结构与几何。 |

首期操作覆盖 UI 创建、重命名、组件创建 / 复制 / 删除 / 布局 / 本轮新增属性、保存与历史，
并验证 Blueprint / Scene 的既有能力通过统一端点可以发现和执行。
端点不扩展 E5 的 Blueprint 业务绑定，也不直接接任意操作系统命令。
可信宿主使用的 `current_catalog` / Explorer / Browser snapshot 不能直接包装成外部全量接口；
查询不允许泄漏调用者范围外的资源名称、路径或属性。

#### 6.3 两种状态、三种结果

**作者状态**：ProjectId、AssetId、schema、project / document revision、saved asset revision、
dirty、read_only、授权节点与参数。来自正式 query / read-author 端口。

**工作台观察**：窗口 / view / group、焦点、活动文档、模式、倍率、Draft 是否存在、
pending 与观察 generation。来自窄 Host / 前端观察，不是作者版本。

结果必须区分：

- Draft / 已提交请求尚未被项目接受；
- 生产 Applied 的真实持久事务结果，或 feature 的 AcceptedInSession；
- 文档发布成功及 saved revision / saved_through。

不能把“命令 Applied”一律翻译成“UI Content 文件已保存”。

#### 6.4 请求与回执

- 返回关联的 operation ID / 原 command_id、目标、原基线、状态、Diff、history、diagnostics。
- prepared handle 只在原实例 / 会话 / 基线 / 有效期内有效；连接断开不等于作品命令取消。
- Host 建立有界 operation registry，仅保存请求状态和回执观察；不是作者历史或写入日志。
- 容量满时拒绝新请求；进行中的写请求及仍需消费结果的 Unknown 不被淘汰。
  客户端断开也继续消费结果，只有终态回执可按保留策略过期。
- 同一进程的重连可以查询保留结果；过期或进程重启后明确 Unknown / Expired / InstanceChanged。
- 结果未知时查询正式恢复与状态，不自动重放 create / delete / apply。
- 先给报文、查询页、prepared handles、队列、等待和回执保留明确预算；
  分页必须携带版本，完整 Diff / 权威比较不能被分页截断。
- 客户端顺序编辑应等待每笔确定结果，再读取新基线构造下一笔；
  不由桥替换调用者的原 expected revision。

**代码组织**：在 `app/cell_editor/src/automation/` 内建立协议、查询、调度、回执与 Native Adapter 的窄模块；
新增 CLI / MCP bridge bin 复用该合同。名称与目录为拟议方案，实施时先检查重复能力。
Project 层只补确有必要的公共合同；Window / IPC / MCP 依赖不下沉。

**退出门禁**：AI 连接实际运行窗口；GUI / 无窗口 / MCP 同基线同权限同参数的 Diff、错误与 Undo 一致；
旧引用、旧 revision、旧 prepared handle、切项目、只读、Busy、断开重连和迟到结果均正确；
新进程保存重开不丢作品。客户端配置与实际接通分别提供证据，不能仅以服务启动宣布完成。

### 阶段 7：A6 预览观察与基础辅助交互

#### 7.1 只读观察先完成

复用 `LayoutPreview::scene`、PreviewGeometry、UiNodeId → WidgetId 映射及现成 pan / zoom 变换，
返回控件类型、结构、作者来源、预览实例 / generation、状态、焦点、逻辑 bounds、
实际 clip、visible 和窗口坐标映射。隐藏 / 完全裁剪节点明确标识。
“完整”具体指完整作者节点映射与内层已定义的运行语义节点；尚无语义的特殊运行结构
明确标为 Unsupported / 无来源，不伪装成作者节点，也不静默省略后宣称完整。

同一次观察注明 Project / Asset / view 与作者基线；分页绑定相同预览 generation。
不为查询触发控件输入、重建预览或改变作者状态。密码值采用阶段 4 的保护投影。

#### 7.2 本轮尽量接通的语义代理

- 先为 Label / Button / TextInput 建立外层 Canvas 到内层 UiScene 的语义代理。
- 命名空间、owner 和来源映射明确；内层 WidgetId 不直接当外层 Scene 身份。
- 基础 Focus / Activate / SetValue 复用内层 EUI 语义动作路径与输入顺序。
  Label 只读，Button 与 TextInput 按其真实支持动作提供代理；不能给所有控件分配相同能力。
- 消费内层 WidgetUpdate、焦点请求、actions 和平台输出，再经现有预览 Host 返回结果；
  不能直接改内层 Widget 并丢弃输入路由结果。
- 旧预览 generation、切文档、失效 owner 和关闭视图均拒绝动作。
- 设计态保持作者选择 / 布局规则；预览态的运行输入不写回 LayoutDocument。
- 新代理既验证辅助树，也验证实际 AXFrame 与截图；能读结构不代表能正确操作。

优先使 login 的账号、密码与登录按钮被 AI / 辅助技术按语义观察和操作。
注册提示仍为静态 Label，登录按钮不因此获得 E5 的认证或蓝图业务行为。

若通用代理需要一次性处理任意嵌套 Modal / Popup、双层焦点和复杂脚本文本，
本轮先交付上述基础控件支持及明确 Unsupported；其余作为独立后续议题，
不以“透明挂上整棵内层树”绕过所有权和坐标验证。

**主要文件**：`frontend/ui/src/{author_preview,author_view}.rs`、EUI semantics / scene，
Native AX 转换与应用 automation 只读查询 / 视图动作装配。

**退出门禁**：1× / 2×、fit / pan / zoom、父裁剪、内部滚动后的矩形与截图一致；
基础控件焦点与输入正确；查询和预览运行输入不改变作者 revision / dirty / 历史；
旧观察目标不能作用到新文档。

### 阶段 8：完整流程验收与交付

1. 运行实际 `.app`：从空临时项目用 GUI 创建登录界面，设置 placeholder / password / 视觉参数。
2. 用 GUI 连续确认名称、文案与布局，用 Cmd+S 保存全部文档，退出应用后重开核对。
3. 通过真正连接的 MCP / CLI 在同一运行编辑器中完成对应作者操作，查看准备 Diff、回执与 Undo。
4. 在预览中通过语义查询和基础操作核对控件，并用截图核对实际外观。
5. 分别报告编译、自动回归、Native 运行、Web 实际运行、视觉与 AI 客户端接通证据。
6. 清理本轮被替代的旧入口和临时诊断，保留有意义的回归；未完成项留在下方明确清单。

## 6. 顺序、并行与成本

| 阶段 | 依赖 | 相对投入估计 |
| --- | --- | --- |
| 0 复现与合同 | 无 | 1–2 个工作日。 |
| 1 保存与连续提交 | 0 | 4–7 个工作日；生产原子 SaveAll 是重点。 |
| 2 开发启动 / 命中 / AX | 0；验收使用 1 | 3–5 个工作日。 |
| 3 属性基础 | 0，最终提交门禁依赖 1 | 2–3 个工作日。 |
| 4 密码组件 | 3 | 2–3 个工作日。 |
| 5 视觉字段 / 有限字重 | 3 | 3–5 个工作日；字体底层差异另行登记。 |
| 6 AI 端点与桥 | 1；查询设计可先做 | 4–7 个工作日。 |
| 7 预览观察 / 基础代理 | 2、4、6 | 3–5 个工作日。 |
| 8 总验收 | 上述阶段 | 2–3 个工作日。 |

这是按当前源码拆解的工程量估计，合计约 24–40 个工作日，不是自动化执行耗时承诺。
阶段 0 复现后再修订范围与估计。每个阶段应拆为可回退的小提交，不等到全部阶段完成才展示。

可并行的只读审计 / 独立实现：开发工具与 Project SaveAll；资源菜单语义与 UI 属性模板；
AI 只读查询设计与控件字段整理。共享 registry / builtins / semantics 文件必须指定单一写入所有者；
E2 与 A2、E3 与 E4 不重复修改同一段代码。主代理整合与复核证据。

## 7. 预算过高的后续议题

这些事项不降低本轮主干退出条件；代码或协议应明确其能力边界。

| 议题 | 后置原因 | 本轮保留的可用能力 |
| --- | --- | --- |
| 保存期间继续编辑、后台重基、内存优先默认启用 | 需要 ADR-0030 的恢复、并发、Web Worker 与生产迁移门禁 | 原子 SaveAll，保存期间正确 Busy / Draft / 回执。 |
| 跨重启耐久命令回执与确切去重 | 需恢复日志 / 持久协议设计，不能由内存 ring cache 承诺 | 同进程有界结果查询，重启后的 Unknown 与正式恢复核查。 |
| 公网 Gateway、多用户认证与协作 | 另有服务部署、身份与租约协议 | 本机连接既有唯一会话。 |
| Web 外部 MCP、Windows Native AX 与 IPC 专用实现 | 平台传输 / 宿主能力差异 | 共享 query / command / semantics；macOS 本机实连；其它平台明确 capabilities。 |
| 密码管理器、自动填充、移动软键盘 | 原生系统与浏览器集成复杂 | 真正密码遮罩、placeholder、只读 / 禁用与正确输入。 |
| 完整字体浏览 / 下载 / CJK 多权重回退、主题 / CSS 设计器 | 扩展范围大且影响测量、产物与资源预算 | 已有常用视觉字段、主题来源、重置与可用有限字重。 |
| 任意 Popup / Modal / 复杂文本的透明内层 AX 桥 | 双层焦点、动作、裁剪与身份合同复杂 | 只读完整观察、基础 Label / Button / TextInput 代理。 |
| 自定义作者控件通用属性编辑器 | 需要完整自定义类型 schema 与验证 | 按已注册、实际支持的 builtin 类型开放配置。 |

E5 为主动排除范围，不能把它算成“成本过高后置”或为了 A6 偷带业务绑定。
实施中新增高成本项应附带原因、受影响功能、已有降级、后续入口和可验收条件；
不能只写“以后优化”，也不能宣称被延期的能力已完成。

## 8. 验证矩阵和命令

| 类别 | 最低覆盖 |
| --- | --- |
| 保存 | UI / Blueprint / Scene 同时 dirty、关闭页签、无活动作者文档、无变化、某一资源失败、写入失败、恢复、新进程重开。 |
| Draft 与字段 | 高频 Update 不改权威；确认一次；Esc / 失焦按原协议；Enter+blur 去重；IME；Busy / 冲突；迟到 Applied。 |
| 命中 / AX | 连续过滤、两列 / 一列、滚动、折叠、Tiles / List、菜单禁用与关闭、1× / 2×、有效 AXFrame。 |
| 属性 | 注册 / 构造 / 命令一致；非法值 / 重置 / 混合选择；token；Undo / Redo；保存重开；旧参数兼容。 |
| 密码 | Unicode 编辑 / 选择 / IME；遮罩度量；语义与观察保护；运行输入不改作者正文。 |
| AI | 真正 attach 运行实例；权限 / 只读；完整目标 / 原版本；prepare 过期；Diff 完整；断开重连；Unknown 不重放；GUI 等价。 |
| 预览 | 作者映射、generation、pan / zoom、裁剪、内部滚动、基础动作、双层焦点、旧对象拒绝。 |
| 平台 | Native 默认与 feature 分开；共享 wasm32 检查；真实 Web 编辑 / 保存；未支持的外部端点明确 Unsupported。 |

实施时按改动阶段运行受影响包；不把下面清单理解为每个提交都重复跑全库：

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
git diff --check

cargo test --locked --offline -p cell_project
cargo test --locked --offline -p ui_editor -p ui_editor_frontend
cargo test --locked --offline -p eui -p eui_components -p eui_winit
cargo test --locked --offline -p cell_editor --lib
cargo test --locked --offline -p cell_editor --features memory-authoring-test --lib
cargo check --locked --offline -p cell_editor --target wasm32-unknown-unknown
```

现有未修改文件的格式 / 环境问题单独记录；不顺带升级 Rust 1.90.0 或 Cargo.lock。
EUI 资源先检查 LFS 实体化。新增跨 crate 边或 bridge bin 需要同步 manifest、依赖理由与检查。
真实窗口、浏览器和 MCP 客户端验收单独执行，并保留项目 / 命令 / 版本 / 截图与重开证据。

## 9. 本次计划交付说明

计划阶段已完成。2026-09-28 用户授权开始编码，逐阶段实施、验证、中文提交，全部完成后手工验收。
实施使用隔离项目与明确文件所有权，不修改 `wcr.cell` 的现有作品。
源码事实与实施证据分开记录；文档检查只证明链接与结构，不表示产品功能已验证。
