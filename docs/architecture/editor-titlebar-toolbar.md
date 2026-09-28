# 编辑器主工具栏迁入 TitleBar：设计与实施规划

日期：2026-09-28。状态：**提案，待选择视觉方向；未开始产品实现**。
核对基线：`08fae7fa`，工作区 `/Volumes/App/worktrees/2030/Cell`。

本方案把“当前编辑器的主操作”组织到 Workbench TitleBar 的中间槽位，减少画布上的主工具条，
让 Blueprint、UI、Scene 使用稳定的操作位置。本文定义命令范围、目标归属、状态与阶段；
[三张视觉方向稿](../../design/products/cell-editor-family/screens/titlebar-editor-toolbar-v1.md)
用于选择排列方式，不是现有应用截图或功能完成证明。

## 1. 建议决策与本期范围

**建议采用“活动文档身份 + 紧凑主操作”的中槽结构，单行显示。** 标题栏以整个窗口为居中基准，
在左右内容挤占空间时做避让。主工具栏始终说明作用对象，画布附近保留视图与精细操作。

第一期只迁移三类能力：

1. Blueprint 的执行、终止与简短运行状态。
2. UI 的设计／预览切换。
3. Scene **正式运行会话**的运行／继续、暂停、终止，从已有右槽移入中槽。

保存、撤销／重做作为第二期单独评估；第一期保留现有入口。它们涉及属性编辑确认、Project
历史与发布语义，不能跟一次布局调整混在一起改变。导入、格式迁移、特效绑定等专业操作继续在
领域工具区；后续可进入明确的领域命令菜单。

本方案不创建第二份编辑器状态、作品历史或运行器，不改变项目格式，不实现新的搜索功能。
文件、菜单、领域控制器与 Project Command 仍使用现有入口。

## 2. 当前实现与迁移理由

| 当前事实 | 源码入口 | 设计影响 |
| --- | --- | --- |
| `<TitleBar>` 当前只声明 LeadingSlot 菜单 | [cell_editor.eui.xml](../../app/cell_editor/ui/cell_editor.eui.xml) | 中槽可以接入真实工具栏；当前默认搜索文案仅是绘制占位 |
| `set_command_center` 可装入任意 Widget | [Workbench](../../eui_components/src/workbench.rs) → [WorkbenchTitleBar::set_center](../../eui_components/src/workbench_bar.rs) | 复用正式槽位，不创建另一套标题栏 |
| `command_bounds` 宽为窗口的 34%，钳制 220–480；上下各扣 6 | [workbench_bar.rs](../../eui_components/src/workbench_bar.rs) | 是旧命令区域假定，不能直接用来容纳可变工具栏 |
| 当前 TitleBar 为 35 高，工具按钮最小 28 高 | [应用 CSS](../../app/cell_editor/ui/cell_editor.eui.css)、[editor_toolbar.rs](../../app/cell_editor/src/editor_toolbar.rs) | 中槽实际只有 23 高，必须先修正测量与布局契约 |
| center 与 trailing 分别布局，center 不根据最终 trailing bounds 避让 | `WorkbenchTitleBar::layout_slots` | 需要统一计算可用区，窄窗口不能碰撞 |
| 原 `EditorToolbar` 是跟随视口宽度换行的浮动工具条包装 | [editor_toolbar.rs](../../app/cell_editor/src/editor_toolbar.rs)、[EditorDocuments](../../app/cell_editor/src/editor_documents.rs) | 标题栏需要单行呈现，不能直接移动整个 WrapBox |
| Scene 正式运行按钮已经在 trailing 槽 | [sync_scene_run_toolbar](../../app/cell_editor/src/ui/scene_run.rs) | 迁移现有按钮的呈现与路由，避免出现两套运行控制 |

源码中的 UI Toolbar 当前只有设计、预览、保存、缩小、放大、画布尺寸切换。
之前讨论中的“对齐、吸附”属于其他局部编辑能力/设计方向，本次不把它们列成已存在的 Toolbar 按钮。

## 3. 操作分层和最终位置

| 编辑器／范围 | 第一期 TitleBar 中槽 | 继续保留在文档／视口附近 | 第二期候选 |
| --- | --- | --- | --- |
| Blueprint | 文档类型与名称、执行、终止、短状态 | 适应视图；原保存、撤销、重做入口暂留 | 保存当前蓝图；共享项目历史入口 |
| UI | 文档类型与名称、设计／预览互斥切换 | 缩放、画布尺寸；原保存入口暂留 | 保存当前 UI |
| Scene | 文档类型与名称、正式运行／继续、暂停、终止 | 移动／旋转／缩放、相机导航、网格、显示设置；动画片段、时间轴、速度、循环、逐帧 | 保存当前 Scene；领域命令菜单 |
| 图片／Model／Material／Effect 文档 | 暂不提供新的领域主操作 | 保留原视图工具 | 后续逐领域加入，避免借本轮扩张范围 |
| 无活动编辑器 | 保留已有项目／应用信息，隐藏领域动作 | — | — |

### Scene 中两种“播放”必须区分

- **运行场景**：属于 `SceneExecutionSession`，现有入口在 TitleBar 右槽，会进入运行覆盖视图。
  迁移后中槽为这套会话提供控制，运行目标在会话期间固定。
- **预演动画**：属于编辑视口的片段、播放时间、速度、循环等状态。仍靠近时间轴，文案采用
  “预演动画／暂停预演／停止预演”，不复用“运行场景”的状态或按钮身份。

Blueprint 执行和 UI 预览也沿用各自生命周期，不能为视觉统一伪造一个全局 Running 布尔值。

## 4. 视觉与响应式规格（建议值）

视觉语言延续现有 Cell Workbench：暗色底、紧凑密度、青色强调、细分隔，使用现有 Cell 图标。
实际实现使用 EUI Theme 语义 token；概念稿中的固定色值仅用于对齐已有视觉方向。

| 项目 | 建议规格 |
| --- | --- |
| 应用 TitleBar 高度 | 默认 48 logical px；评审后可再验证 44 px 紧凑档，不全局修改所有 Workbench 示例的默认值 |
| 控件目标尺寸 | 32 高，纯图标按钮至少 32×32；图标 16–18；上下各 8 |
| 排列 | 单行、不换行；主动作位置稳定；暂停／终止在不可用时保留位置并禁用 |
| 类型与文档标识 | 类型图标 + 文档短名；是身份显示，不是第二套文档切换器；长名省略，Tooltip 给完整路径 |
| 工具组宽度 | 内容驱动，宽屏建议最大约 560；不能用固定 34% 无条件占位 |
| 分组 | 组内约 4 px，语义组间约 8–12 px；优先留白，少用整条胶囊外框 |
| 运行状态 | 用少量文字和图标表达准备中／运行中／暂停／失败；不能只靠颜色 |
| 空白拖窗区 | 常规宽度下在工具组两侧各争取至少 56 logical px 的连续区域 |
| 右侧 | Workbench 布局按钮与平台保留区优先；正式运行按钮迁走后不留重复按钮 |

### 布局计算与收缩顺序

1. 测量左侧原生窗口按钮保留区、应用名／菜单，以及右侧系统布局按钮和 trailing 内容。
2. 得到实际可用区。工具组优先按窗口中心放置，再钳制到可用区；不得覆盖左右内容。
3. 空间不足先省略文档名，再压缩辅助状态文案，再将次要操作放入“更多”。
4. 必须保留主操作及活动运行的终止入口；极窄布局先取消期望拖窗留白的最小值，不覆盖平台按钮。
5. 标题栏不出现第二行。菜单弹层离开 TitleBar 布局区域，通过已有全局 OverlayManager 显示。

“更多”菜单在打开时固定目标上下文，不能在菜单仍展开时静默换成另一文档的动作。
菜单外区域的点击、键盘 Escape、窗口失焦等行为复用现有菜单组件。

### 平台与可访问性

- macOS：保留 traffic lights 和 titlebar inset；按钮点击不得触发拖窗，背景双击遵循原生策略。
- Windows／Web：LeadingSlot 菜单占宽，采用相同测量与避让规则；Web 不模拟拖动操作系统窗口。
- 只在真正的非交互背景上拖窗；不要把整块超宽透明 center Widget 都变成不可拖区域。
- Tooltip、可访问名称和键盘激活完整；Tooltip 展示已有有效快捷键，不新增或冒称快捷键。
- Tooltip／更多菜单不抢占作者控件状态；标题栏可获键盘焦点，但不据此重选活动文档。

## 5. 活动文档、分屏与运行目标

标题栏是窗口级呈现，领域状态仍由原文档／控制器持有。建议新增一个应用层展示上下文，名称仅作设计说明：

```text
EditorToolbarContext（提案）
  WindowInstance + ProjectId + AssetId + EditorKind
  View/Group key + presentation_generation

ToolbarAction（提案）
  captured_context + stable_action_id

RunToolbarContext（提案）
  runtime_session_id + source_project/asset + run_generation
```

这些身份服务 UI 路由；不能替代 ProjectRevision、作者 revision、权限检查或 prepared command 的基线。

### 普通编辑态

- 真正激活页签／分屏后，由应用更新 ToolbarContext；边框／页签激活提示与中槽文档名一起更新。
- 在 Inspector 编辑当前文档属性、进入 Project Browser 或点击标题栏时，不能仅因控件焦点变化
  将中槽切到别的文档。仅焦点进入 Browser，或选择未触发文档打开的目录／资源，不改变工具栏目标。
  资源选择若按现有策略打开并激活文档，中槽跟随 `controller.active_document` 更新；不能直接
  把 Browser selection 当作命令目标，也不能借本轮修改既有单击打开策略。
- 指针按下、键盘激活开始或菜单打开时捕获目标；释放／执行时复核。
- 按下后切页、关页、换项目、换活动视图，使原 action 失效。不得把裸 command 字符串派给新的 active_document。
- 标题栏只更新 label、enabled、visible、state；不每帧 `set_center` 重建子树，不销毁原 Surface、预览和 GPU 缓存。
- 上下文 generation 只用于 owner／view 生命周期更替；普通进度和 label 刷新不递增它，不让正常
  点击因每帧刷新被取消。执行时仍重新检查该动作的最新可用性。

### Scene 运行态

Scene 的 Preparing／Running／Paused 期间，中槽绑定运行会话的原始 Scene，显示明确运行状态。
即使底层编辑器被覆盖或焦点移动，暂停／终止仍作用于该会话；不出现下层文档的作者修改按钮。
停止后恢复运行前的文档上下文，沿用现有 `scene_run` 的恢复与取消逻辑。

### 状态与可用性

| 状态 | 呈现与路由规则 |
| --- | --- |
| 无文档／未知编辑器 | 隐藏不适用的主操作；不留下可点击的旧文档按钮 |
| 只读 | 写动作由权限禁用；运行／预览按现有实际能力判断，不能因只读一概禁用观察行为 |
| 作品命令正在执行 | 沿用原作者 busy 门禁；不取消已发写操作，不重复发送或自动重试 |
| 资源 payload 续载 | 可用性依据既有作者就绪状态，不能随着每批资源刷新反复闪烁 |
| 未确认的属性编辑／Gizmo Draft | 遵循各领域现有确认／取消规则；迁移布局不增加通用失焦提交 |
| Modal／Project Browser 最大化／视图不可操作 | 中槽遵守当前编辑器覆盖与输入门禁，不能绕过被覆盖的页面操作 |
| 菜单持有旧上下文 | 目标失效时关闭或拒绝，重新打开才绑定新目标 |
| 当前运行可取消 | 保留终止可达性，不被普通资源 busy 持续锁死 |

## 6. 属性编辑、保存和历史的边界

这部分是本轮最重要的回归约束。遵守
[输入、Command 与作品权威契约](editor-interaction-command-contract.md) 和
[Scene Inspector 稳定性](../../app/cell_editor/docs/scene-inspector-stability.md)。

1. UI／Blueprint／Scene 的作者 Draft 继续归原编辑器；TitleBar 不保存字段正文，不读取 Widget 值拼作品命令。
2. 本期不引入“点击任意顶部按钮即自动确认所有属性”。Scene 正式运行沿用现有
   `cancel_for_execution` / `cancel_scene_gestures`；UI 模式切换沿用原 `UiAuthorViews` 入口。
3. 明确确认过、尚待回执的属性修改不能因 Toolbar 变更或切页消失。迟到的成功回执仍由原 ProjectSession
   消费，显示层不能把它当成可取消的 Draft。
4. 第二期上移保存时，保留“保存当前文档”和 `file.save-project` 的不同含义与路由；不得只把图标统一。
5. 如果第二期决定“保存按钮同时确认输入”，需先单独定义字段的显式确认协议：校验失败保留输入，
   成功确认并消费回执后再保存同一文档。不能通过替换旧 prepared command 的 revision 来避开冲突。
6. 撤销／重做复用项目历史；TextInput 局部未确认文字的撤销与项目 Undo 的焦点策略单独验证。
   不新增每个 Toolbar／文档的 Undo 栈，也不把项目历史改称“只撤销当前文件”。

## 7. 代码职责和复用方式

| 所有者 | 负责 | 明确不负责 |
| --- | --- | --- |
| `eui_components::WorkbenchTitleBar` | 三槽测量、碰撞避让、尺寸、背景、拖窗命中排除 | 识别 Scene/Blueprint、读项目、启动运行 |
| `app/cell_editor` 标题栏呈现适配（提案） | 从活动文档／运行会话产生按钮模型；捕获目标；映射稳定动作 ID | 复制文档或建立第二套保存／运行状态 |
| 各领域现有视图与 handler | 执行／预览模式、局部视图状态、现有作品编辑入口 | 根据按钮当前焦点猜测目标 |
| ProjectSession | 作品权限、revision、事务、历史、发布与回执 | Toolbar 的布局状态 |

当前 Blueprint/Scene 浮条通过 `EditorDocuments::command_for` 找回 AssetId + command；
应用再核对活动文档后派发。UI Toolbar 与画布共享 `UiAuthorViews` 的 state，并通过
`UiAuthorAction::Save { root, revision }` 保存。迁移需要分别适配这两种现有入口，不创建平行业务实现。

TitleBar 的 center 由一个应用 presenter 统一装配；`sync_scene_run_toolbar` 不再独立向 trailing 写入
运行按钮。Widget 仍由唯一父节点拥有，新增的是对领域状态的呈现，不把同一 Widget 同时挂到两个位置。
只在需要复用且已有接口不足时提炼通用紧凑工具条，避免借本轮全面重构 EditorToolbar。

### 主要代码入口

| 修改点 | 当前文件／符号 |
| --- | --- |
| 标题栏槽位、默认中槽、测量与拖窗 | [workbench_bar.rs](../../eui_components/src/workbench_bar.rs)：`command_bounds`、`layout_slots`、`is_drag_region` |
| center / trailing 正式装配入口 | [workbench.rs](../../eui_components/src/workbench.rs)：`set_command_center`、`set_title_action` |
| 壳层 XML/CSS 与应用初始化 | [cell_editor.eui.xml](../../app/cell_editor/ui/cell_editor.eui.xml)、[CSS](../../app/cell_editor/ui/cell_editor.eui.css)、[ui.rs](../../app/cell_editor/src/ui.rs) |
| 文档／分屏及现有浮条动作映射 | [editor_documents.rs](../../app/cell_editor/src/editor_documents.rs)：`Record`、`Surface`、`command_for`、`action` |
| UI 的设计／预览／保存共享状态 | [ui_author_view.rs](../../app/cell_editor/src/ui_author_view.rs)：`UiAuthorViews`、`activate_toolbar` |
| Scene 正式运行右槽与会话状态 | [ui/scene_run.rs](../../app/cell_editor/src/ui/scene_run.rs)：`sync_scene_run_toolbar`、`start_scene_run` |
| 基础命令的焦点／作者目标规则 | [ui/basic_edit.rs](../../app/cell_editor/src/ui/basic_edit.rs)：`author_target` |
| 原按钮样式和浮条宽度包装 | [editor_toolbar.rs](../../app/cell_editor/src/editor_toolbar.rs) |
| Scene 仍留视口的固定工具 | [scene_tools.rs](../../app/cell_editor/src/scene_tools.rs)、[scene_display.rs](../../app/cell_editor/src/scene_display.rs) |

以上路径是本工作树事实。其它分支上若已完成 `EditToolbar` 或 frontend 目录提取，应先将本方案
映射到新所有者，再实施；不能仅凭历史进度记录假定本分支已有那些 API。

## 8. 建议实施里程碑

各阶段当前均为待实施。视觉选择后按下列顺序推进；一次提交对应一个可回退边界。

| 阶段 | 工作内容 | 退出条件 |
| --- | --- | --- |
| M0 选择视觉与动作范围 | 确定三稿中的排列；确认主操作表、48px基线及保存暂缓范围 | 规格明确，概念稿与代码事实差异已记录 |
| M1 通用标题栏布局 | 实测左右占宽、center 自适应、单行与 overflow、拖窗排除 | Windows/Web 菜单和 macOS 原生保留区均不碰撞；原示例无回归 |
| M2 上下文呈现与 Blueprint | 应用 presenter、目标冻结/失效；执行/终止迁入中槽；去除重复入口 | 两个 Blueprint 分屏和旧 action 失效回归通过；图、历史和视图状态保留 |
| M3 UI 模式与 Scene 正式运行 | UI 设计/预览接原状态；Scene trailing 运行迁中槽；运行态固定 source | UI mode不串页，Scene运行与动画预演不串用，停止恢复原文档 |
| M4 精简局部工具与平台验收 | 根据实际余留按钮调整浮条；窄窗口、键盘、读写权限、Modal与输入验证 | Native/Web 实际应用验收通过；无需重建文档 Surface 来更新工具栏 |
| M5 第二期候选 | 单独设计保存、撤销/重做、领域更多菜单及其他资源编辑器 | 确认规则与目标合同先评审，再纳入实现；不默认进入本期 |

## 9. 验收矩阵

| 场景 | 必须观察或断言 |
| --- | --- |
| 1586、1440、1280、1024、900 窗口宽度及允许的最小宽度 | 单行，无左右碰撞，长中文名省略，主动作可达；测试最小宽度以应用实际允许值为准 |
| 1× / 2× 缩放与 Light/Dark | 图标、文字和命中区域一致，使用语义 token，不用强制深色副本 |
| A/B 两个同类文档分屏 | 点击 B 后中槽明确指向 B；点击标题栏不会改变选中组和作品选择 |
| 按下／打开菜单后切页、关页、换项目 | 旧动作不落入新目标，无多余事务 |
| Inspector 数值、文字、IME、Gizmo Draft | 各按钮使用原确认/取消规则；不丢已确认值；焦点与临时显示不因 presenter 刷新重置 |
| 接受修改后等待回执／资源续载 | Draft→submitted→snapshot 的显示顺序保留；Toolbar 不闪烁、不重建文档 |
| Scene运行与动画预演 | 控制状态独立；正式运行中终止一直对应运行会话；停止后恢复原编辑器 |
| UI预览进入／退出 | 使用原预览生命周期与剪贴板取消规则，不把运行时动作发成作品修改 |
| Native窗口拖动、背景双击与按钮拖出释放 | 背景可拖，控件不拖窗；释放取消不执行；平台标题栏行为不受破坏 |
| 只读、busy、全局弹窗、Browser最大化 | 显示与能力一致；旧action仍经过原授权及目标校验，不绕过遮挡门禁 |
| 第二期保存／历史 | 正式 Command 路径、失败可恢复、一次逻辑编辑一次历史、保存重开；GUI与无窗口入口语义一致 |

实现时按实际改动选择 `eui_components` 的标题栏/声明式测试和 `cell_editor` 的目标路由、
Scene 稳定性、UI 预览及 Blueprint 回归，执行 `--locked`，增加 WASM 编译。
原生窗口与浏览器运行/视觉结果单独报告，编译与静态图不能代替。

## 10. 本次规划交付的验证范围

本次仅核对源码、制作三张 ImageGen 方向稿并编写规划。已有 Scene 层级说明文档及导航改动保留。
未改 Rust/XML/CSS 产品实现，未运行应用交互或声称新的标题栏已生效。交付前检查文档本地链接与差异空白。
