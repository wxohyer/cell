# 编辑器主工具栏迁入 TitleBar：设计与实施说明

日期：2026-09-28。状态：**UI／Blueprint 分组与倍率、全屏追加实现完成；自动回归和GPU渲染通过，待用户实际窗口验收**。
本次追加基线：`014784ab`；首期实现基线：`44b34de9`，工作区 `/Volumes/App/worktrees/2030/Cell`。
最初规划核对基线为 `08fae7fa`；本次按当前 frontend / editor 所有权重新映射代码。
2026-10-04 当前入口更新：正式运行统一由 `ApplicationRun` 管理；旧独立 Scene Session 与
UI 局部工具栏工厂已移除，下面的当前行为和所有权表以这些入口为准。原阶段验收记录保留。

采用[视觉方向 1：文档身份与主操作并列](../../design/products/cell-editor-family/screens/titlebar-editor-toolbar-v1.md)。
Blueprint、UI、Scene 的主操作进入 Workbench TitleBar 中槽，文档身份与动作在同一行。
概念稿只供视觉参考，实际实现及验证状态以源码、测试和应用运行证据为准。

## 当前 UI 行为测试入口

UI 布局与内嵌逻辑页共享“测试当前界面／停止测试”。该入口创建当前 UI 的完整运行实例，
不依赖主入口或事件选择；临时右侧运行视图与作者页同时可见，切换布局／逻辑保留运行会话。
“布局预览”仍只处理布局与控件交互；零参数单次执行位于事件节点右键“触发此事件一次”。
底部输出保留打印与错误，停止后可查看；运行值不会写回作者内容。
实现边界与验收见[界面行为测试实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/ui-behavior-testing-implementation-2026-10-02.md)。

## 本次追加实施方案（2026-09-28）

当前任务以UI与Blueprint主编辑工具为范围，保留35px标题栏与28px控件。

| 分组 | UI | Blueprint |
| --- | --- | --- |
| 运行 | 设计／预览 | 执行／终止 |
| 作品与历史 | 保存／撤销／重做 | 保存／撤销／重做 |
| 视图 | 缩小／倍率输入／放大／fit | 缩小／倍率输入／放大／fit |
| 画幅 | 全屏与固定画幅循环，默认全屏 | 不适用 |

各组用间隔与细分隔线区分；先缩略文档名，再压缩按钮文字，倍率输入保留可读宽度。
缩放显示实际逻辑像素倍率，100%代表1:1；支持数字、小数与百分号，Enter／失焦确认，
Esc取消，非法、非有限或超出10%–800%的值恢复当前值。fit可显示低于10%的实际适配比例。
字段草稿在模型刷新时保留；换文档后的旧输入不能影响新文档。缩放、fit与画幅只改视图，不改作者历史。

“全屏”指UI根随运行Host客户区尺寸铺满，不切换操作系统全屏。现作者格式已有根尺寸来自Host的契约，
不引入存储格式迁移。编辑器默认模拟其可用客户区；resize跟随窗口，手动缩放不会被每帧自动fit覆盖。
固定预设保留800×600、1024×768、390×844。

fit图标核对来源：[MasterGo图标页](https://mastergo.com/file/203945659843418?fileOpenFrom=home&page_id=1%3A2599)，
对应已有注册资源`cell/navigation/fit-view`（四角框与内画幅）。先复用该正式资源，专用新增图标再在MasterGo设计并添加。

实施顺序：1）领域前端提供实际缩放／fit与Fullscreen视图API，移除Blueprint局部浮条；
2）窗口工具栏分组与倍率TextInput；3）既有Project Command接线、身份与输入回归；
4）Native/Web编译和实际运行，记录人工视觉验收范围。

## 1. 当前范围和操作归属

| 编辑器／范围 | TitleBar 中槽 | 保留在文档／视口附近 |
| --- | --- | --- |
| Blueprint | 文档身份；执行／终止；保存／撤销／重做；缩小／倍率输入／放大／fit | 无局部工具条 |
| UI | 文档身份；设计／预览；保存／撤销／重做；缩小／倍率输入／放大／fit；画幅 | 无局部工具条，画布铺满编辑区 |
| Scene | 类型图标、文档短名、正式运行／继续、暂停、终止、会话状态 | 创建／删除实体、导入、保存、Gizmo、相机、网格、显示设置、动画预演 |
| 图片／Model／Material／Effect 文档 | 不提供新的领域主操作 | 现有领域与视图工具 |
| 无活动编辑器 | 隐藏领域动作，保留 Workbench 的既有空中槽呈现 | — |

UI／Blueprint 保存及撤销／重做已移入标题栏，沿用原 Project 历史和发布入口。Scene 局部作者工具保持原归属。
导入和特效绑定仍由已有领域 Command 入口处理；当前基线不提供旧格式迁移。

Scene 有两套独立生命周期：正式运行由 `ApplicationRun` 管理，进入运行覆盖视图；
动画预演是作者视口的片段、时间、倍速、循环与逐帧状态。局部动画按钮使用“预演／暂停预演／停止预演”
措辞，与中槽的“运行／暂停／终止”区别。Blueprint 执行、UI 预览各自沿用原生命周期。

## 2. 尺寸与响应式规则

标题栏沿用 Cell Workbench 的主题 token、现有 Cell 图标和单行布局。应用 CSS 设置 TitleBar
为 35 logical px；主操作控件以 28px 高为基线，宽屏工具组内容驱动、首选宽度上限约 720px。
折叠按钮采用居中的26×26px命中框、16×16px图标；图标不随标题栏高度拉伸。

`WorkbenchTitleBar` 先测量 LeadingSlot、平台窗口按钮保留区、TrailingSlot 和布局按钮，再计算
实际可用区。Center 尽量按窗口中心摆放，并钳制到可用区；左右槽和平台按钮优先。
Center 使用控件测量结果，不沿用旧搜索占位的固定 34% 宽度与 220–480px 限制。

文档名按实际字体度量省略，并限制在名称槽内绘制。空间不足时移除辅助运行状态、缩略文档名，并将动作压缩为带完整 Tooltip 与语义名称的图标按钮。
UI／Blueprint 主工具按三组排列，组间为8px间隔、1px分隔线、8px间隔，组内4px。倍率输入框固定64px；
运行／模式保留文字，历史与视图采用图标，完整名称由Tooltip与语义提供。UI画幅另为一组。
Scene最多3个运行主动作。主要动作保持可达，不创建没有实际次要动作的“更多”菜单。

TitleBar 不换行。常规宽度在工具组两侧争取连续拖窗空白；真正的按钮和中槽控件不可作为
拖窗区域。macOS traffic lights、Windows/Web LeadingSlot 菜单使用共享槽位避让规则。
Web 按钮不模拟操作系统拖窗。Tooltip 与语义名称保留完整文档身份和动作含义。

UI／Blueprint全部主工具通过窗口级展示与原前端视图及Project Command入口连接，正式文档只挂载`UiAuthorCanvas`。
保存沿用原revision与权限门禁；缩放和画布尺寸为原视图操作。`cell/editor/design`为画布与铅笔图标，
提供16px专用源并随主题着色。移除浮条后，原浮条区域恢复画布命中，不改变作者文档与历史。

### 紧凑尺寸验收修正（2026-09-28）

此前48px标题栏让折叠控件的按钮矩形变成26×38px，图标直接跟随矩形绘制而被拉长。
现在应用高度为35px，主操作行28px；折叠按钮命中框26×26px、图标16×16px居中。
即使宿主自定义更高标题栏，图标也保持正方形；极小区域只等比例缩小。
名称、状态及文档图标随控件高度居中，压缩模式单元宽度同步收紧为28px。

定向回归：共享标题栏12项、应用高度与平台命中4项、标题栏动作12项通过；
wasm32锁定编译检查通过。桌面应用已启动，最终视觉由用户验收。

## 3. 活动文档与失效动作

标题栏是窗口级呈现，领域状态继续由原文档、前端视图和控制器持有。
应用的 `ToolbarOwner` 分别描述作者文档与正式 Scene 运行会话：

```text
Document owner
  ProjectId + AssetId + EditorKind + document root WidgetId + View Group WidgetId

SceneRun owner
  ProjectId + Scene AssetId + SceneRunId
```

这些身份用于路由和拒绝旧动作；不替代作者 revision、ProjectRevision、权限或 prepared command 基线。

- 标题栏目标取自真正激活的文档／分屏，与 ProjectController 当前作者目标共同核对。
  Inspector 焦点、Browser 目录选择和标题栏按钮焦点本身不改变作者目标。
- Browser 资源选择若按已有策略打开并激活文档，中槽跟随实际激活结果；保持原单击打开策略。
- 每个挂载的工具条绑定一个不可变 owner。owner 更换时使用新的按钮身份；原按下或已排队动作
  不能重定向到后来激活的文档。
- 同一个 owner 的名称、进度、enabled、selected 更新保留工具条和按钮身份，不每帧重建子树，
  不拆除作者 Surface 或其预览/GPU 缓存。
- 动作派发时再次读取当前 owner 和最新能力门禁。切页、关页、换项目、分屏替换、Modal 遮挡
  或 Browser 最大化失效的动作被拒绝。
- 鼠标释放、键盘激活与可访问性激活复用 EUI Button；点击后沿用原领域 handler。
  不以裸 command 字符串猜测新的 `active_document`。

`ApplicationRun` 在准备、运行、暂停期间保持冻结的原 source identity。
中槽优先呈现这套会话，暂停／终止始终对应原运行；停止后清理运行覆盖并回到作者上下文。
正式运行按钮从原 trailing 槽移入 center，移除重复控制。

## 4. 能力门禁与属性编辑

遵守[输入、Command 与作品权威契约](editor-interaction-command-contract.md)及
[Scene Inspector 稳定性](../../app/cell_editor/docs/scene-inspector-stability.md)。

| 状态 | 规则 |
| --- | --- |
| UI只读／busy | 模式切换按原视图操作能力继续可用；保存及历史沿用原只读、busy 门禁；视图缩放不需要作品写权限 |
| Blueprint执行 | 沿用现有快照就绪、pending operation、running 门禁；终止按现有执行状态判断 |
| Scene运行 | 运行启动由现有授权 source 和预览可用性判断；运行中暂停／终止按会话状态判断 |
| Modal、Browser最大化、视口不可操作 | 依照当前覆盖与输入门禁禁用作者动作，不绕过遮挡 |
| 资源续载／普通进度更新 | 更新呈现，不建立新 owner，不取消正常点击或重建文档 |
| 已发出的作品修改 | 迟到 Applied 仍由原 ProjectSession 消费；不能当可取消 Draft 丢弃 |

TitleBar 不持有属性正文、不读取 Widget 值拼作品命令，不新增“点击顶部即确认所有输入”规则。
UI 模式调用 `UiAuthorViews::activate_titlebar_mode`，内部复用原 `toolbar_activate(0/1)`：
取消 pan inertia、清理 preview interaction，返回设计态时重置 clipboard session，并更新视图 epoch。
其作者文档、revision 与命令队列继续属于原状态。

Scene 正式运行保留现有 `cancel_for_execution` / `cancel_scene_gestures` 规则。
已确认待回执的属性修改与未确认交互 Draft 必须按现有生命周期区别处理。
UI保存经原`UiAuthorAction::Save`，Blueprint保存／历史经原领域命令，UI历史经既有`edit.undo`／`edit.redo`入口。
倍率使用标准TextInput；作品字段的确认、失败恢复和历史规则仍按原契约执行。

## 5. 代码所有权与入口

| 所有者／能力 | 当前入口 |
| --- | --- |
| 共享三槽测量、避让和拖窗命中 | [workbench_bar.rs](../../eui_components/src/workbench_bar.rs)：`WorkbenchTitleBar` |
| 正式装配 center / trailing | [workbench.rs](../../eui_components/src/workbench.rs)：`set_command_center`、`set_title_action` |
| 35px应用TitleBar、原菜单和壳布局 | [cell_editor.eui.xml](../../app/cell_editor/ui/cell_editor.eui.xml)、[CSS](../../app/cell_editor/ui/cell_editor.eui.css) |
| 应用工具条呈现、单行压缩、稳定动作身份 | [titlebar_toolbar.rs](../../app/cell_editor/src/titlebar_toolbar.rs)：`TitlebarToolbar`、`ToolbarOwner`、`PrimaryAction` |
| 当前模型投影与派发时复核 | [ui/titlebar.rs](../../app/cell_editor/src/ui/titlebar.rs)：`editor_titlebar_model`、`sync_editor_titlebar`、`handle_editor_titlebar_action` |
| 页签／分屏目标与UI状态句柄 | [editor_documents.rs](../../app/cell_editor/src/editor_documents.rs)：`active_titlebar_document`、`active_ui_views` |
| Blueprint局部布局和既有命令 | [frontend/blueprint](../../frontend/blueprint/README.md)、[ui/blueprint.rs](../../app/cell_editor/src/ui/blueprint.rs) |
| UI设计／预览状态与TitleBar动作 | [author_view.rs](../../frontend/ui/src/author_view.rs)、[document.eui.xml](../../frontend/ui/ui/document.eui.xml) |
| Scene正式运行生命周期、覆盖与恢复 | [application_run.rs](../../app/cell_editor/src/application_run.rs)、[runtime_scene_host.rs](../../app/cell_editor/src/runtime_scene_host.rs)、[只读渲染来源](../../frontend/scene/src/scene_execution.rs) |
| Scene局部作者工具与动画预演 | [frontend/scene](../../frontend/scene/README.md) |
| 输入焦点与作品目标规则 | [ui/basic_edit.rs](../../app/cell_editor/src/ui/basic_edit.rs)：`author_target` |
| 领域模型、规则、Adapter | [editor/blueprint](../../editor/blueprint/README.md)、[editor/ui](../../editor/ui/README.md)、[editor/scene](../../editor/scene/README.md) |

`frontend/` 提供领域展示，`editor/` 提供平台无关领域编辑能力，`app/cell_editor` 是项目与平台组合根。
`eui_components` 不识别 Blueprint/UI/Scene，不读取项目，也不启动运行。
新增的是呈现与路由；ProjectSession 继续拥有作品权限、事务、revision、历史和发布。

## 6. 阶段与交付状态

| 阶段 | 当前状态与退出条件 |
| --- | --- |
| M0视觉与范围 | 采用方向1与35px；UI／Blueprint三组及UI画幅范围已确定 |
| M1共享标题栏布局 | 已实现实际测量、左右避让、Slot约束和拖窗排除；共享布局及Grid指针、焦点、辅助技术回归通过 |
| M2目标呈现与Blueprint | 已实现文档／分屏身份绑定与旧ID拒绝，状态更新保留控件；沿用原执行服务和图作者历史 |
| M3UI模式与Scene正式运行 | 已实现UI模式隔离及原交互生命周期；Scene固定显示来源，失败仍可终止，退出恢复有效焦点 |
| M4平台验收 | Native独立演示项目已检查Scene运行／暂停／继续／终止与工作台恢复；Web锁定编译通过，实际浏览器验收未完成；窄窗口、Light／Dark及属性输入仍按下表人工验收 |
| M5分组追加 | UI／Blueprint保存与历史、实际倍率输入和fit、UI默认全屏已完成；自动回归与GPU渲染通过，实际窗口由用户验收 |

### 首期历史验证（追加实现前）

以下为此前实现的记录，不能替代本次追加回归：

- UI frontend：`cargo test --locked --offline -p ui_editor_frontend --lib`，71通过、1原有性能验收忽略。
- Blueprint局部文档：`cargo test --locked --offline -p blueprint_editor_frontend document::tests`，2通过。
- 共享组件整套：`cargo test --locked --offline -p eui_components --lib`，最终263项通过；Grid定向30项通过。
- 标题栏专项：12项通过，覆盖旧动作、运行与终止、双文档UI模式、同帧Modal、辅助激活、紧凑布局、所有主题状态、退出焦点，以及按实际字体度量省略宽字形文件名。
- 环境、锁定依赖、文档、格式与差异门禁由实施收尾复核。

完整应用回归在并行重构建时触发测试专用5秒等待超时，随后整套进程出现SIGKILL。
`complete_pending_for_test`的等待上限调整为30秒，保留同一请求的轮询与有限截止时间；
该函数仅在`cfg(test)`存在，生产事务、超时、回执和恢复规则未改变。
最终按每用例独立进程、最多两个并行执行，保留各例结果。当前319项中，298项通过、21项原有
GPU／真实项目／性能验收用例忽略，零失败、零超时、零未覆盖。渲染省略修复前后的二进制代际已记录；
最终固定二进制补测标题栏12项与切换期间的3项Blueprint输入，均通过。关键源码哈希无漂移。
逐例日志、构建与环境报告、二进制及源码哈希保存于`/tmp/cell-titlebar-isolated/`，
汇总为`combined-summary.json`。这些是自动回归证据，不代替运行视觉验收。

Native验收使用新建的临时Scene Demo工程，不修改用户原有工程。浏览器调试构建约749MB，
WASM绑定处理与其他验证发生资源竞争；已停止本任务的临时服务。最终Native构建与wasm32锁定检查通过；桌面自动化的最终重连超时，未取得最终窗口截图。Web编译不能作为浏览器交互通过的证明。

### UI全部工具迁移历史验证（追加分组前）

按追加验收要求，六个UI按钮全部移入TitleBar，画布内无浮动工具条。
UI frontend 72项通过、1项原性能验收忽略；应用Titlebar 14项通过，含新保存入口的属性修改、保存／关闭／重开，
以及全部工具位于标题栏、视图操作不改作者版本、旧文档尺寸按钮无效。
原跨域工具输入回归通过：Scene／Blueprint工具仍在视口中，UI工具在标题栏，点击均不穿透画布。
锁定Native与wasm32编译、图标源与生成同步检查通过。图标包全部尺寸与1×／2×的可见覆盖回归通过。

### 当前分组、倍率与全屏验证（2026-09-28）

- UI frontend：76项通过、1项原性能用例忽略；Blueprint frontend：148项通过、1项GPU用例忽略。
- 应用标题栏：23项通过，含标准键盘／可访问性输入、草稿与Esc、旧owner拒绝、实际175%倍率、UI全屏与历史入口。
- Blueprint实际应用：17项通过，含触控板pan/pinch、作者Draft、历史、运行及保存重开；新增顶部保存的实际指针激活及重开回归通过。
- 文档页签：15项通过，覆盖文档独立视图、分屏激活、关闭与重开；层级与工具命中7项通过，UI／Blueprint顶部工具不穿透画布。
- UI顶部保存同帧进入原ProjectSession，测试在紧接Browser切页后验证保存落盘，再关闭项目重开验证属性值29。
- 修正Blueprint排队倍率在Host立即绘制前未消费的问题：正式视图失效入口先应用请求，未处理请求同时请求下一帧；真实UiScene无update直接render回归通过。
- 实际Metal GPU捕获通过，1600×1000、1×的Blueprint及UI分组位置、倍率与图标已目视检查；图像为离屏Workbench渲染，不是原生窗口截图。
  图像位于`/tmp/cell-editor-visual-adjust.png`与`/tmp/cell-editor-visual-adjust-ui.png`，原始RGBA／PPM及GPU报告使用同前缀。
- wasm32锁定编译、文档与图标生成同步检查通过；修改的Rust文件格式检查及diff检查通过。
  全库`cargo fmt --all -- --check`另报告未修改的`ui/visual_regression.rs`既有格式差异，未混入本次修改。
- 锁定Native构建通过，`cargo run --locked --offline -p cell_editor --bin cell_editor_desktop`已进入运行，启动日志未报错。
  桌面UI自动化取得窗口状态超时，未取得本次原生窗口截图；窄窗口、2×、IME和Web实际操作仍由验收矩阵覆盖。

## 7. 验收矩阵

| 场景 | 观察或断言 |
| --- | --- |
| 1586、1440、1280、1024、900与实际最小窗口宽度 | 单行、左右不碰撞、长中文名省略、主动作与终止可达 |
| 1×／2×、Light／Dark | 图标、文字、命中区域一致，采用主题token |
| A／B同类文档分屏 | 中槽跟随真正激活组；标题栏焦点不改变作品选择 |
| 按下后切页、关页、换项目 | 原动作拒绝，不落入新目标，无额外事务 |
| Inspector文字／数值／IME、Gizmo Draft | 沿用原确认／取消协议，不丢已确认值，不因呈现刷新重置焦点 |
| 接受修改等待回执、资源续载 | 原Submitted／snapshot交接保留；工具条不重建文档 |
| Scene运行与动画预演 | 状态独立；运行暂停／终止固定原source；停止恢复原作者上下文 |
| 倍率键入、失焦、Esc、非法值及模型刷新 | 实际倍率与显示一致；输入草稿保留，旧文档输入拒绝；视图操作不改作者版本 |
| UI全屏／固定画幅及resize | 默认全屏铺满Host客户区；固定预设保留；手动倍率不被resize自动覆盖 |
| 保存／撤销／重做与保存重开 | 复用Project Command；确认修改保留，历史和重开值一致 |
| UI进入／退出预览 | 原交互与剪贴板生命周期、双文档隔离；不发作品修改 |
| 拖窗、背景双击、按钮拖出释放 | 背景可拖，控件不拖窗；原平台行为保留，释放取消不执行 |
| 只读、busy、Modal、Browser最大化 | 呈现与真实能力一致，派发复核覆盖与目标 |

构建使用 `--locked`，按实际改动运行 `eui_components`、领域frontend及`cell_editor`相关回归，
增加WASM编译。Native/Web运行、视觉和自动测试分别记录；编译不能代替实际交互验收。
