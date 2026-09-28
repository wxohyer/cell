# 公开 Command 创作四冲程界面（2026-09-28）

## 范围

用户要求再创建一个与 `engine_controls.eui` 相同的静态界面，所有作者修改必须经运行中的 Cell Editor 公开 Command，并明确批准补齐阻塞的公开命令。界面仍只做排版，不连接动画。

## 发现与修复

初始实例只读，用户明确授权后通过官方开发包配置开启当前 wcr.cell 的作者写权限。通过 CLI/MCP 的公开发现读取现有控件、语义引用、类型化 Slot 和参数；作者阶段不直接读取作品文件，也不使用剪贴板、fragment、clone 或 duplicate。

原程序实测：Frame 创建自动附带 AnchorPanel；删除唯一子节点、添加第二个子节点、从其它父级移入 VBox 三种命令准备都返回 `invalid layout field 'node.children': exactly one child required`，均未应用。

新增 `ui.widget_replace_content`，针对 Single/OptionalSingle + Content 合同的容器，参数仅 `ui.widget_kind` 与可选 `ui.name`。目标容器身份和属性保持，旧内容整棵子树与新节点安装在同一个候选中校验，一次正式事务与历史。服务器分配新身份；新内容为 Single 时沿用默认 AnchorPanel。旧格式节点不提供该 affordance，执行拒绝；领域 schema 声明 schema 3 only。未增加存储格式、依赖或外部 fragment/行为参数权限。

实现：`editor/ui/src/layout_document.rs`、`layout_adapter.rs`、`discovery.rs`、`project_adapter.rs`。独立只读审查复核原子性、身份、参数与 Diff，并纠正了领域 schema 与节点 affordance 的描述区别。

## 创作方式

- 通过公开 `document.query` 读取原界面作为排版参照；用公开 `capabilities.discover` 发现可用命令。
- 通过 `create_asset` 创建新资源；控件逐个由 `ui.widget_create` 或 `ui.widget_replace_content` 创建，不调用复制操作。
- 每次保留当前项目 revision、作者 revision 与完整 SemanticRef：prepare → wait → 检查完整 Diff → apply → wait → query。
- 容器和子节点使用服务器返回的新身份；布局使用公开查询中的类型化 `ui.slot`，文案与样式通过有预算的 `ui.properties_set` 提交。
- 新增命令的第一次实际替换已经通过公开 history.undo/history.redo 检查：Undo 完整恢复原默认内容和身份，Redo 完整恢复新 VBox 和身份。

这是一轮“根据公开查询中的参照重建”的验收，不声称已经验证从零自然语言设计时所有参数都能通过完整嵌套 schema 自动发现。公开 Command/MCP 的 command 外层 schema 仍较粗；首次请求的 `semreq:` 类型化前缀由接口错误补充发现，类型化 Slot 的细节可从既有文档查询获得。

## 验证

- 新动作回归：4 项通过，覆盖 Frame→VBox/Frame、完整删除 Diff、失败原子性、身份复用拒绝、预算、参数白名单、旧格式与 OptionalSingle 空/已有内容。
- 项目会话/身份集成：原有 16 项通过；新增内容替换 prepare、历史与保存重开用例 1 项通过，共 17 项。
- 自动化 Host：6 项通过。
- wasm：`cargo check --locked --offline -p ui_editor --target wasm32-unknown-unknown` 通过。
- 全包 ui_editor 曾运行，67 项通过、1 项失败；未修改的 `font_edit_cache::tests::sparse_font_edit_matches_full_adapter_and_rejects_bad_inputs` 将字号 0 当成成功值，完整构建校验返回 `font-size must be greater than zero`。本次未修复该未涉及用例，不宣称全包测试通过。新增第 4 项回归后通过定向测试；不重复扩大既有失败的测试范围。
- 开发包使用 `--locked --offline` 更新，未升级依赖或工具链；当前构建包含新增命令。

## 最终结果

新资源：`engine_controls_command.eui`，位于 `wcr.cell` 项目根目录，对应 `/Volumes/App/Cell Projects/wcr.cell/Content/engine_controls_command.eui`。资源身份为 `asset:01a0e88d-6aae-71b3-8b30-b9584612215c`。

最终 69 个节点（原始 root + 68 个作者节点），274 项文案与样式通过 3 个有预算的 `ui.properties_set` 批次提交。正式重建使用 60 个 `ui.widget_create` 与 8 个 `ui.widget_replace_content`；另有装配能力探查用的临时 VBox 创建/删除各一次，已经通过公开命令清理。

身份无关的公开作者快照比较覆盖名称、控件类型、文本、可见性、原始属性、完整 incoming Slot 和有序 children，差异列表为空。两份界面的持久节点 ID 集合不相交，原界面的作者状态保持。

最终公开保存回执为 `applied`，项目版本 820。退出整个程序再启动后，公开查询仍为 69 个节点、作者 revision 73、项目 revision 820、`dirty: false`，保存前后的节点身份与属性完全相同。最终运行实例 `fabab926-1c17-47f2-92bc-32ee0a1261be`，构建身份 `cell_editor 0.1.0:163968928:1790608935418774654`。

通过公开 `editor.view_intent` 打开新资源、进入预览并适应画幅；原生 AX 与截图确认四个冲程、阶段说明、观察设置、播放与进度区完整可见。界面保持打开供手工验收。GUI 只用于已授权的程序退出/启动和截图观察，新界面的作者创建、布局、属性、清理、历史和保存均来自公开 Command；授权重启前对原有项目的保存不计入新界面创作验收。

本次未进行跨 DPI 像素比较、窄窗口断点或 Web 运行验收；界面没有动画业务接线。

## 本次另一个公开接口限制

创作到第 41 个节点时，操作回执注册表达到 128 条上限；新的 apply 明确返回 `budget_exceeded: operation registry is full; terminal receipts expire after 600 seconds`，没有 operation ID，也未应用该计划。当前公开工具没有消费确认/释放终态回执入口。

处理遵守现有规则：停止继续写入，等首批终态回执过期后，用之前明确的版本 788 通过公开保存命令发布已完成部分（回执 `applied`、版本 789），退出再启动。新实例通过公开查询读取已保存节点，仅创建剩余节点，没有重放未知写结果或放宽预算。新资源的临时默认 AnchorPanel 在正式替换中删除；完成后共 69 个节点。

建议后续提供完成回执的显式消费确认/释放接口，Pending 和 Unknown 写结果继续保留；另建议将 Command 的嵌套类型、ID 前缀及 Slot 参数 schema 完整公开。当前 `project.catalog` 只返回资源，未公开文件夹引用，本次资源创建在已公开的项目根引用下。

## 证据与交付

机器证据位于 `exports/editor-authoring/2026-09-28-public-command/`（仓库忽略的本地生成物）：公开发现、源/目标快照、完整成功 Command 的 review/result、替换 Undo/Redo、保存回执、三种失败回执及仅使用 CLI/公开协议的作者客户端。`verification-summary.json` 汇总比较和重开结果。它们不是复制后的 UI 作者文件，不参与作品写入。

文档检查与受影响 Rust 文件格式检查通过，`git diff --check` 通过。已有 `.vscode/launch.json` 修改保留；未升级工具链或依赖。

