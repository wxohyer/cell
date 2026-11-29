# Login 界面制作与 AI 操作缺口报告

日期：2026-09-28。源码基线：`014784ab`，含当前未提交的 TitleBar 工具迁移。
范围：实际 macOS 原生窗口操作，作品项目 `wcr.cell`，资源 `UI/login.eui`。
本报告记录后续开发事项；本次不实施这些功能。

后续范围与施工阶段见[编辑能力与 AI 接入补全实施计划](editor-authoring-ai-access-implementation-plan-2026-09-28.md)，
本轮明确排除 E5。

## 1. 已制作的界面

通过编辑器创建、重命名、修改布局和文案，所有作者修改走原 GUI / Project Command。
根使用 OverlayPanel，登录面板为居中的 420×450 Frame，其默认 AnchorPanel 内容命名为 login_form。
内部包含标题、说明、账号与密码标签、两个 TextInput、登录 Button 和注册提示，合计 11 个节点。
编辑器画幅使用默认全屏，内部表单宽 356px，左右留 32px。

这是界面布局；密码输入暂为普通 TextInput，登录和注册尚未连接身份服务或蓝图行为。

## 2. 编辑功能缺口与缺陷

| 编号 / 优先级 | 实际证据 | 影响与后续开发验收 |
| --- | --- | --- |
| E1 / P1 保存项目语义 | 默认原生构建中，文件菜单“保存项目”与 Cmd+S 执行 CreateCheckpoint；新增登录按钮和注册提示后，状态条仍显示未保存，磁盘文档还只有此前 9 个节点。使用“保存界面”才发布该作者文档。 | 明确项目保存、当前文档保存和检查点的语义；统一保存入口应发布已确认的作者修改。验收要以关闭应用、重新读取项目后的作者数据为准。 |
| E2 / P1 组件搜索后的命中异常 | 组件库从 TextInput 改搜 Label 后，卡片可见，多次点击只聚焦容器，未创建新节点；Tab / Enter 也未创建。复制现有标签可完成密码标签。保存、关闭并重开文档后，不筛选的 Button 卡片可正常创建。 | 排查动态子树的布局、输入命中索引与语义边框。验收：连续切换搜索词后鼠标、键盘、辅助激活均创建一次，目标父容器正确。根因尚未确认。 |
| E3 / P1 输入框配置不足 | 选中 TextInput 时，属性面板只有名称、文本、可见、父容器与 Slot；未找到 placeholder、密码遮罩、输入类型、自动完成等编辑入口。 | 将已有控件能力按类型投影到 Inspector；缺少的基础能力另列组件任务。验收：密码预览默认遮罩，占位文字与作者内容区分。 |
| E4 / P2 视觉属性不足 | Label、Frame、Button 的当前 Inspector 没有字号、字重、颜色、背景、圆角、边框、按钮类型等配置入口。 | 提供类型化样式及主题 token 入口，让登录页能形成标题层级和主按钮层级。不能仅靠手写作品文件完成。 |
| E5 / P1 行为绑定入口 | 当前 Button / TextInput Inspector 未显示事件、蓝图绑定、提交动作和校验状态入口。 | 后续提供 UI 端口到蓝图的绑定、登录提交与注册导航、等待与错误呈现。按既有 UI / Blueprint 所有权组织，不在 Widget 中建立运行时事实。 |
| E6 / P2 连续字段提交核验 | 一次快速执行“名称确认 → 文本确认 → 多个布局确认”，标题名称及布局成功，文本仍是默认“标签”；单独重新提交文案成功。 | 补充真实原生连续输入与异步回执回归。此处仅记录一次观察，尚未确认根因和稳定复现；不得把自动化调用成功当成字段已提交。 |

E1 当前代码位置：
[项目保存](../../app/cell_editor/src/project_controller.rs)的 `save_project`、
[UI 保存](../../app/cell_editor/src/project_controller/ui_author.rs)的 `ui_save`，
以及[菜单命令路由](../../app/cell_editor/src/command.rs)。
E2 相关入口：[组件库](../../frontend/ui/src/ui_widget_palette.rs)、
[作者视图](../../frontend/ui/src/author_view.rs)和 EUI 场景输入索引。
E3–E5 相关入口：[Inspector schema](../../frontend/ui/src/inspector_schema.rs)、
[Inspector rows](https://github.com/wxohyer/cell/blob/b1dbf9daf83c2c3526e00915d18121408f352bf7/frontend/ui/src/inspector_rows.rs)。

## 3. 程序与 AI 模型的交互缺口

| 编号 / 优先级 | 实际证据或建议 | 后续验收 |
| --- | --- | --- |
| A1 / P1 开发应用身份 | VS Code 直接启动 target/debug/cell_editor_desktop；控制工具按名称与文件路径均返回 Invalid app。使用现有打包脚本生成 .app 后，dev.cell.cell-editor 被列为运行应用，并成功读取窗口与控件。 | 提供开发启动 / 打包入口，让 AI 能发现正确应用与窗口；支持定位用户已打开的进程，避免必须另外启动一个窗口。当前裸进程识别限制属于控制工具接入限制。 |
| A2 / P1 辅助功能几何 | 组件卡片虽有 Button 名称，索引点击返回 elementHasNoFrame；资源卡片在 Asset View 的辅助树中无单独子条目；资源右键菜单只有 Menu 节点。使用截图坐标后完成部分操作。 | 语义身份、可见边框、裁剪范围和可用动作一致。资源卡片、菜单项和控件卡片都能按语义激活，支持滚动后定位。 |
| A3 / P1 可查询的作品状态 | 项目名可从面包屑读取，但保存状态 / Revision 主要依赖截图中的状态条；AI 无法从当前工具查询作品命令回执。 | 提供只读结构化状态：ProjectId、AssetId、活动文档、作者版本、dirty、权限、pending、当前视图模式；区分字段草稿、作者确认与持久发布。 |
| A4 / P1 复用正式命令协议 | 当前会话可使用的连接器中没有 Cell 命令端点。项目已经具备领域 discovery / Project Command，不能由此推断程序完全没有 Agent 能力。 | 在窄 Host / Adapter 中暴露已有 discovery、query、prepare / execute / receipt 能力。GUI、Agent、CLI 复用同一 ProjectSession，不建立 AI 独占写入通道。 |
| A5 / P1 稳定目标与回执 | 控件索引随快照变化；窗口被用户操作时工具要求重读状态。纯坐标不能可靠表达目标父容器和作者基线。 | 命令使用完整 SemanticRef 与预期 Revision，返回 request identity、Applied / conflict / failure 和实际 Diff；迟到结果继续消费，未知写结果不盲目重试。 |
| A6 / P2 视觉观察与作者查询配合 | 当前截图能确认预览外观；辅助树未展示预览中的账号输入、密码输入和登录按钮，不能单靠其树读取运行界面结构。 | 保留截图能力，并提供可查询的预览控件结构、可见范围和命中信息；这些是观察数据，不成为作者权威。支持人工切换 / 操作后的恢复。 |

A1 已使用的[打包脚本](../../scripts/package_macos_app.py)为临时开发包提供应用标识。
后续接入遵守[输入、命令与作品权威契约](../architecture/editor-interaction-command-contract.md)，
复用[UI 能力发现](../../editor/ui/src/discovery.rs)和原领域 Adapter。

## 4. 验证与限制

- 已实际操作原生应用创建与编辑 login.eui，并在预览中目视确认布局。
- 使用顶部“保存界面”发布最终作者内容；只读核对磁盘 Content/UI/login.eui，11个节点与全部名称、文案、布局一致。
- 已退出这个开发包、重新启动、通过完整目录再次打开 wcr.cell，并打开 login.eui；层级中全部11个节点存在，预览文案、输入框和登录按钮保持一致。当前窗口停在预览模式。
- 开发包位于 /tmp/cell-editor-login-native-20260928/Cell Editor.app；程序启动后第一次连接有 timeoutReached，随后按 Bundle ID 重连成功。加入 A1 的启动就绪 / 可重连验收。
- 本次作品真实路径为 /Volumes/App/Cell Projects/wcr.cell/Content/UI/login.eui。没有使用脚本直接修改作品正文。
- 注册提示目前是静态 Label；未接真实身份服务，也未测试真实登录。
- 未实现本报告中的补缺功能，未以离屏渲染或编译结果替代本次窗口观察。
