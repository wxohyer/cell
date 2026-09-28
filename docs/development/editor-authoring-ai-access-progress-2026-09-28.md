# 编辑能力与 AI 接入实施记录

日期：2026-09-28。范围及退出条件见[已批准实施计划](editor-authoring-ai-access-implementation-plan-2026-09-28.md)。
用户授权逐阶段实施、验证并提交；提交说明使用中文。E5 保持排除。

## 基线与工作区

- 起点：`interractive@ef8f438c`。
- 开始时唯一未提交文件为实施计划的最终补充，纳入本次已批准范围。
- 前序 TitleBar、画幅和图标修改已提交，继续保留；用户作品 `wcr.cell` 不作为写入测试 fixture。
- Rust 1.90.0，Cargo.lock v4；验证使用锁定依赖，构建前环境检查。

## 阶段状态

| 阶段 | 状态 | 当前证据与下一步 |
| --- | --- | --- |
| 0 基线与复现 | 基线完成，复现继续收敛 | E1 隔离项目回归已失败复现；E2 / E6 分别由相应阶段诊断，不预写根因。 |
| 1 保存与连续提交 | 已实现并通过自动验证 | 原子保存及字段确定结果反馈通过；Native Cmd+S 已核对，完整 Native / Web 总体验收仍待阶段 8。 |
| 2 启动 / 命中 / AX | 代码与定向回归完成，最终平台复验中 | 首树同步缓存、资源与菜单条目、独立作者目标 lease 已接；Native / Web 最新包继续复核。 |
| 3 类型化属性 | 已实现并通过 GUI / 无窗口回归 | 按真实控件能力配置、多选批次、来源与重置，保存重开和 Diff 等价通过。 |
| 4 密码基础 | 已实现并通过组件 / Native / Web 核对 | Unicode 遮罩与编辑、保护语义、真实粘贴与 runtime 不写作者已核对；系统自动填充后置。 |
| 5 视觉字段 | 已实现并通过专项 | 常用视觉字段、CSS / token / 默认来源、重置、主题原位刷新与有限真实字重通过。 |
| 6 AI 接入 | 已实现并通过实际 Native MCP 客户端 | 唯一会话、授权查询、完整 prepared / Diff、回执 / Unknown、CLI 与 17 MCP 工具通过。 |
| 7 预览观察与代理 | 已实现并通过专项与实际运行核对 | 11 节点来源、几何 / 保护、Native AX / MCP 共享 runtime 与 Web 粘贴通过。 |
| 8 总验收 | 已完成并保留限制 | workspace / wasm、默认 / feature 回归、Native / Web / MCP 分别核对；工具冷启动和历史显示观察明示。 |

## 阶段 0 证据

- `python3 scripts/check_environment.py` 通过，LFS failures 为空；原始报告 `/tmp/cell-ai-stage0-environment.json`。
- `python3 scripts/workspace_dependencies.py --check` 通过。
- `python3 scripts/check_docs.py` 通过，开始时 364 个 Markdown 文件。
- `cargo fmt --all -- --check` 报告未修改的 `app/cell_editor/src/ui/visual_regression.rs` 两处既有格式差异；
  原始日志 `/tmp/cell-ai-stage0-fmt.log`。修改文件另做格式检查，不混入无关格式修正。
- 保存缺陷复现：`cargo test --locked --offline -p cell_editor --lib save_project_publishes_ui_after_its_document_is_closed_and_reopens_clean -- --test-threads=1`。
  失败断言为“project save must publish dirty UI working copies”，0 通过、1 失败；
  日志 `/tmp/cell-ai-stage0-save-repro.log`。同一用例将在阶段 1 修复后转绿，随修复一起提交。
- 当前没有以此宣布 Native / Web / AI 接入验收通过。

## 提交与验收记录

### 阶段 0 基线提交

- `b96ef8a8`：文档：记录编辑能力与 AI 接入实施基线。

### 阶段 1a：原子项目保存

- `87468b92`：修复：项目保存原子发布全部作者文档并区分检查点。
- 生产正式 SaveAll 冻结全部 dirty WorkingCopy，构造同一候选 / 正反 Diff，一次发布 Head。
  权限、引用、依赖、关系与发布失败沿原 ProjectSession / Adapter / 恢复合同验证。
- 项目菜单与 Cmd/Ctrl+S 复用该入口；增加独立“创建检查点”。无 dirty 时不推进版本或历史。
- feature 项目保存直接从同一会话取 published revision / EditCursor，不依赖活动编辑器种类；
  支持已关闭三域文档以及尚无新 accepted edit 的生产 dirty 副本。
- 原阶段 0 失败用例转绿。实际三个领域 Adapter 的关闭文档、一次版本发布、保存并新 Controller 重开验证通过。
- `cell_project` 默认全包 235 通过、1 ignored；feature 全包 247 通过、1 ignored。
  初次 loopback bind 受环境 PermissionDenied 限制，单例另行运行已通过；结果分开记录。
  新 SaveAll 回归 8 项通过，包括逐持久边界故障恢复、权限、批次关系、完整依赖 Diff 和 Undo/Redo 重开。
- 应用保存专项默认 / feature 各 4 项通过；命令注册 8 项、菜单 3 项通过；
  既有三域 feature SaveAll 回归 1 项通过。
- Project 默认 / feature 及应用默认 wasm32 检查通过；修改文件 fmt、docs 与 diff 门禁收尾复核。
- 日志：`/tmp/cell-project-save-all-{full,feature-full,loopback,wasm,feature-wasm}.log`、
  `/tmp/cell-ai-stage1-{save,feature-save,command,menus,feature-mixed,wasm}.log`。
- 这些结果证明自动与无窗口集成范围；当前没有宣称真实 Native / Web 操作或 MCP 接通通过。

### 阶段 1b：连续字段确认与取消

- 修复同帧多个确认入队后首项 Pending、后项 Busy 而展示状态被覆盖的问题。
  Pending 与 Rejected 按字段有界保留；每项确认后派发并给原 source 返回即时结果。
- 同帧与首次编辑基线被冻结，旧控件不能取得新 selection 的 lease；Enter / blur 同候选去重。
  Busy / Conflict 保留输入并提示明确重新确认，不替换 revision、不自动重试。
- 作者 revision 变化不等于字段完成，必须匹配实际候选；Slot 复用领域规范化比较。
- Esc 只取消当前 Inspector 的本地 Draft / Rejected；已发 Pending 与迟到结果继续消费。
  临时抑制取消产生的 blur 提交，恢复正常后续编辑；不抢 Modal / Preview 焦点。
- `ui_editor_frontend --lib`：89 通过、1 ignored，含 26 个 Inspector 专项；
  应用新增真实 Session 回归 5 项通过，包括同步 / 异步确认、取消、保存与重开。
  原 TitleBar 专项 23 项通过。
- 日志 `/tmp/cell-ai-stage1-inspector-{front,app}.log` 与 `/tmp/cell-ai-stage1-titlebar.log`。
- 本阶段的异步展示仍保守核对字段 / 基线 / Busy / canonical 值，未伪称已有耐久 command-id 查询；
  后续 AI 端点的 operation registry 继续单独实施。

### 原生阶段 1 验证补充

- 使用独立 `dev.cell.cell-editor.qa.a1` 开发包，通过真实原生文件菜单创建
  `/private/tmp/cell-ai-qa-stage1.cell`，未写入用户工程。
- 创建 UI、在 Inspector 确认根名称“项目保存核验”，保持属性输入焦点执行 Cmd+S；
  状态条显示“已保存”，只读核对 Content/New UI.eui 的节点名称一致。
- 该包第一次连接仍触发 timeoutReached，按已识别 Bundle ID 重连后获得完整控件树；
  A1 首次 AX 就绪仍为阶段 2 诊断 / 修复项，不以重连成功冒充首次连接已关闭。

### 阶段 2a：可重复开发包与调试入口

- macOS 打包新增 `--update`、`--offline`、隔离 Bundle ID 与正式 Startup 的项目 / 访问模式参数。
- 对已识别开发包先完整构建、签名和校验 staged bundle，再用系统原子交换发布；失败保留旧包。
  无管理元数据的旧包、外来身份、链接 / 特殊文件和并发修改均拒绝；用户额外普通资源保留。
- 元数据明确记录签名前 Cargo artifact 的 SHA-256、源码基线、构建模式和身份；不冒充运行就绪。
- VS Code 增加开发包构建任务及 LLDB `.app` 二进制入口；清理已删除 standalone crate 的旧配置。
- Python 标准库回归 11 项通过，包括真实 codesign / 原子交换、锁、失败保护及额外资源 inode。
  日志 `/tmp/cell-ai-stage2-package-tests.log`。真实新包已创建并完成上述 Native 阶段 1 操作。
- 整合后的真实二次更新将在全应用编译稳定后核对；首次 AX timeout 的退出门禁仍由阶段 2b 关闭。

### 阶段 3a：正式批量属性命令

- schema 3 `ui.properties_set` 接受 1–256 项完整 widget 引用与类型化值，编码预算 64 KiB。
- 一次验证所有目标、版本、重复字段、字段类型与最终领域文档，再一次形成候选与事务。
  名称互换不受逐项中间状态影响；结构、事件和绑定字段保持排除，Null 仅清除属性覆盖。
- 一次 Undo / Redo，正反 Diff 完整说明实际批量修改；与 GUI 配置批次共享正式 Adapter。
- `ui_editor` 全包 81 项通过（65 单元 + 16 集成），含身份、预算、末项失败整批回滚、
  无窗口属性保存 / 新会话重开；wasm library 编译通过。
- 日志 `/tmp/cell-ui-properties-{full,wasm}.log`。

### 阶段 4 / 5a：密码与可编辑外观基础

- TextInput 密码模式保留可信编辑缓冲，绘制、IME、命中、选择与滚动采用 grapheme 遮罩映射。
  复制 / 剪切不导出密码；WidgetSemantics 无真实 value / selection，UiAction / TextInput Debug 脱敏。
- 统一 `read-only` / `readonly`，冲突明确拒绝；Label 对齐、Button 主题类型与 TextInput 状态颜色接通。
- Label / Button / TextInput 使用完整 FontRequest 测量及绘制真实 regular / semibold face；
  颜色 / CSS / token 保留现有准备与应用机制，实际 supported_style_fields 清单供 Inspector 使用。
- 共享数值校验拒绝非有限数、非正字号和负边框 / 圆角 / 内边距，保留合法负位置 / 外边距。
- `eui --lib` 557 通过、1 ignored；受影响 `cell_editor` / `eui_components --all-targets` 检查及 wasm 通过。
- 日志 `/tmp/eui-author-foundations-{delivery,callers,wasm-final}.log`。
- Native IME、AX 与 Web 输入属于后续实际运行门禁；系统自动填充、完整字体管理和多权重 CJK 后置。

### 阶段 6a：后台完成唤醒基础

- ProjectTaskHost 增加可替换完成通知，Native / Web 事件入队后在锁外唤醒 Host；
  不引入 UI 依赖，不更换 worker，也不提前释放直到 poll 才清除的 pending 门禁。
- Native 任务 panic 转错误回执并通知，通知 panic 保留已发布结果及 worker；
  替换回调时旧资源锁外析构，支持回调重入 poll / 移除自身。
- 专项 11 项通过；cell_project wasm 检查及修改文件格式通过。
- 日志 `/tmp/project-task-waker-{final,wasm-final}.log`。
- 实际遮挡窗口 Host 服务与端点运行将在应用装配阶段单列验收，不以此宣称运行通过。

### 阶段 6b：授权资源查询与确切版本端口

- ProjectAssetQuery 提供同一 Kernel 的授权 metadata 分页，AssetId 稳定排序且无隐藏总数 / 拒绝计数。
  游标绑定项目、Principal、版本、状态 epoch、Policy、访问模式和过滤参数；查询不生成作者 Draft。
- scan、策略工作量、游标和完整结果均有显式预算；超限返回错误，不截断完整权威 Diff。
- read_asset_metadata 在存在性查询之前校验 asset.view，绑定原项目及确切 ProjectRevision，
  Native / Web 使用同一规则。未支持的端口明确 Unsupported，没有 trusted Catalog 回退。
- prepared 暴露完整 authorization_requirements / affected_assets 只读观察；
  execute_command_at_revision 用原版本执行 Undo / Redo，不静默换成最新基线。
- 默认全包 241、feature 254 项通过（各 1 ignored，loopback 单例本轮受 PermissionDenied 未通过）；
  本次增加 point-read 后定向查询 7 项通过，Native point-read 集成 1 项通过。
  默认 / feature wasm library 与 Web query 测试编译通过。
- 日志 `/tmp/cell-project-assets-{full,feature-full,loopback,port-tests,web-query-check}.log`、
  `/tmp/cell-ai-stage6-query-final.log`。广泛 wasm --tests 暴露既有 DesktopFs / pollster 等错误，
  单独保存 `/tmp/cell-project-assets-wasm.log`，不将编译证据当实际浏览器通过。

### 阶段 6c：运行中应用端点、CLI 与 stdio MCP

- 同用户私有 Unix 端点及随机启动 / 会话 grant；不另开可写 ProjectSession。
  查询、原 prepared 对象、完整授权要求、apply、保存、确切版本历史与有界回执复用正式端口。
- 断连继续执行已接受任务，已知 operation 查询结果；Pending / Unknown 不按 TTL 淘汰，不盲目重放。
  公网、跨重启耐久回执与资产子集委派保持延期。
- CLI 与 stdio MCP 支持协商、17 个结构化工具、纯 JSON-RPC stdout；E5 绑定及行为属性入口排除。
  工具使用正式语义版本 2 / 资产版本 1，不复制旧 schema；预览使用完整 opaque String lease。
- 修复实际 Native 大消息发送错误：accepted socket 切回 blocking，部分响应写失败仅断连，
  不把 Err JSON 拼在部分正文后。真实 Unicode / 转义 / 深层嵌套双向 Unix 回归通过。
- automation 20 项通过，Native bridge build 与可执行 MCP 17 工具 smoke、wasm library 编译通过。
  日志 `/tmp/cell-automation-{tests,build,wasm,docs}.log` 和 `/tmp/cell-automation-mcp-smoke.json`。
- 增加开发包显式 `--automation-write`（必须有 writable Startup 项目）；普通启动默认不授予写能力。
  打包回归现 12 项通过，`/tmp/cell-ai-package-write-option-tests.log`。
- 本次运行已取得 Native 正式作者查询 25,622 字节完整 JSON，已消除此前 8 KiB 截断拼接问题；
  实际 MCP query / review / apply / Undo / Redo / SaveAll / 保护密码预览输入主路径通过，
  证据 `/tmp/cell-ai-native-mcp-runtime.{json,log}`；其 Host / 最终平台门禁另记。

### 阶段 2b / 7 输入基础：辅助语义与共享输入路由

- AssetView 提供真实虚拟资源条目、有效 bounds 和原选择 / 激活 / ContextRequested 输出；
  source / 项目根 / generation 绑定身份，切同名项目和相同 AssetId 仍拒绝旧目标。
- ContextMenu 使用真实条目身份、启用与位置；关闭 / 重开 / 来源更新后旧目标拒绝。
  新 ShowContextMenu 沿通用语义边界接入，键盘、鼠标与 AX 输出相同意图。
- macOS 首个布局帧预缓存完整 AX 树，激活同步返回并保留 Host 唤醒 / 就绪诊断。
  PasswordInput secure 角色不含正文、选择或 TextRun。
- EUI 为嵌入预览提供现有事务包装；虚拟 ScrollIntoView 先由 owner 处理，None 才保留外层自动滚动。
- 定向回归 Mac 5、ContextMenu 4、AssetView 3、EUI 虚拟滚动 1 项通过。
  Palette 与完整前端依赖同一作者目标 generation，随前端阶段整体提交，避免断裂接口。
- 诊断期间首次独立 probe 的 CUA 调用超时未正常返回，经中断恢复；纯 Palette 布局与 AccessKit
  consumer bounds 证明不能将 NoFrame 直接归因零尺寸。最终正式 Canvas + Palette 回归定位
  render epoch 污染作者目标 lease；焦点 / 绘制不改变作者目标，作者 revision / busy 仍使旧目标失效。
  新鲜 Native NoFrame 和 Web 指针红证据由最新运行包复验关闭。

### 阶段 3 / 5b 与 7a：前端配置、主题与嵌入预览

- Inspector 控件配置 / 外观组默认折叠，放在原 Slot 之后；仅投影真正支持的字段，
  多选显示共同能力；来源提示、字面值 / token、Null 重置统一走正式属性批次。
- GUI AX 输入、键盘枚举、保存重开；多选一次事务 / 一次 Undo；GUI 与 headless SemanticDiff 等价；
  聚焦文字时点击重置不补交旧 Draft，三项应用回归全部通过。E6 五项集成复验通过。
- 主题透传保留预览 Widget 身份，重新显露 CSS / token / 默认来源；同一作者 Arc 不被改写。
- 完整预览 source 层级 / role / 状态 / bounds / clip、opaque lease，以及基础语义操作进入原 EUI 事务；
  IME / clipboard 效果交回原 Host 队列，运行输入不形成作者历史。
- 密码正文 / 选区 / Debug 保护；敏感 edit_revision 不进入公开 hash，每个真实编辑输入事务和已接受
  perform 使用与输入效果无关的临时 nonce。同值 / 异值密码不能借 lease 比较产生相等性旁路。
- Native 基础代理对象绑定预览实例、来源、作者版本、外层变换与实际几何，
  不把纯重新测量序号当对象身份；修复同次 owner FocusIn 使第一次 AX SetValue 失效。
  MCP 观察仍保留严格完整 lease；真正缩放、重建和切文档使旧观察失效。
- Palette 作者目标 generation 与渲染 epoch 分离；真实 Canvas + Palette 四项回归通过。
- frontend 原全包 105 通过、1 ignored；本轮追加预览安全回归定向 8、Native 代理 4 项通过；
  当前 frontend wasm、369 篇文档与 diff 检查通过。实际 CellEditor 预览 default / feature 各 4 项通过。
- 上述共享 AuthorView 配置、预览入口与 Palette lease 按同一前端边界整体提交，保持接口可编译。
  最终 Native AX / Web paste / 新包视觉继续阶段 8，不以这些自动回归冒充运行通过。

### 阶段 6d / 7b：唯一 Host 装配与运行输入保护

- CellEditor 直接交出已有会话；Project / generation 切换撤销旧对象，已完成作者结果沿
  原 CommandCompleted 刷新，旧项目迟到结果不重定向到新文档。
- Host 按明确操作、能力子集及每一条类型化项目范围检查委派；默认只读，未知操作拒绝。
  外部写入纳入 GUI / 切项目 Busy；纯查询无需持续 GPU 重绘。
- 统一 ApplicationWork 安全点唤醒；无 Unix 端点时也消费本地完成结果。
  投影变化请求正常布局，查询完成只回结果；正常 Native / Cmd+Q 退出在已接受作者任务期间拒绝。
- 预览操作限定 active UI、完整 target / source；组合 lease 绑定当前会话、视图、模式、
  pan / zoom / canvas clip、真实 Host focus 与浮层。外层浮层、失焦、不可见画布和外部 Widget 拒绝。
  成功输入将键盘焦点通过有序语义 Input 交给 Canvas，平台效果保留原队列。
- Host 默认 / feature 各 8 项整合通过；预览默认 / feature 各 4 项通过。
  日志 `/tmp/cell-automation-integration-{final,feature-final}.log`、
  `/tmp/cell-automation-preview-{final,feature}.log`。
- 实际 Web 红项保留并通过完整 Host Input 回归定位：临时 0×0 arrange 错误重绑 runtime viewport，
  令 inner window focus 为 false，Clipboard offer 被拒绝。忽略临时测量作为运行 viewport 权威，
  真正正尺寸改变仍退休旧 lease；命令 / 文本 / IME 用实际窗口与 Canvas 所有权激活。
- Clipboard 7 项回归通过，涵盖浏览器已交付正文、Native 异步一次、密码双通道保护、真失焦、
  旧文档 / 非零 resize 回执、临时零测量保留与真正隐藏拒绝；运行输入不改作者或历史。
  frontend 当前全包 108 通过、1 ignored，wasm 应用检查通过。
  日志 `/tmp/cell-preview-clipboard-gate7.log`、`/tmp/frontend-preview-clipboard-all.log`、
  `/tmp/cell-preview-clipboard-wasm.log`。实际 Web 新包粘贴复验继续阶段 8。
- workspace --all-targets 检查及受影响三包 wasm library 检查通过；
  日志 `/tmp/cell-ai-final-{workspace-all-targets,affected-wasm}.log`。

### 最终门禁补充：保存 / 检查点旧断言与当前验证

- 完整 cell_editor 默认 361 通过、1 失败、21 ignored；feature 379 通过、同一失败、21 ignored。
  唯一失败旧 flow 仍假设 file.save-project 自动建 checkpoint；独立原样复现保留。
- 修正该 flow：SaveAll 后明确 checkpoint=0，独立 file.create-checkpoint 后为 1，冷重开仍为 1。
  修正后默认 / feature 单例分别通过。默认全包另不包含最后追加的 resize 单例，由 Clipboard 7/7 覆盖；
  feature 包含全部七项。生产逻辑不因此修改，不隐去原失败日志，也不重复扩大无变化测试。
- 原始日志 `/tmp/cell-editor-{default,memory}-lib-final.log`、
  `/tmp/cell-editor-default-failed-flow-repro.log`、
  `/tmp/cell-ai-final-save-checkpoint-{flow,feature-flow}.log`。
- 当前 eui 全包 560 通过、1 ignored；workspace --all-targets 和受影响 wasm library 检查通过。
  本轮自有文件格式收尾完成，全库 fmt 仅剩未修改 visual_regression.rs 两处原有差异。
- 真实 Web 窄修已复验完整粘贴九个遮罩、作者 text 空及字号 / 背景保存重开；
  最新 Native 搜索四阶段 AX、资源 / 菜单、11 节点冷重开、账号首次 AX 输入与 secure 密码观察通过。
  工具首次冷启动与 Native 剪贴板读取确认超时单独记录，控件实际结果核对通过。
- Native 证据见[最终运行核对](evidence/authoring-ai-2026-09-28/native-ui-final.md)，
  Web 见[实际 GUI 验收](evidence/editor-authoring-stage8-web-20260928/README.md)。

### 最终空保存与交付

- 补四次 clean SaveAll 交替 execute / prepare-apply 的 Native 与 Web 回归，
  明确回执、Diff、Kernel、Explorer、History、Head 字节与冷重开版本一致，不递增空保存版本。
- Native 1 项通过；Web 精确锁定 wasm-bindgen 0.2.128 编译，在独立 Chrome origin 18889
  使用官方 WasmBindgenTestContext 真正执行，1 passed / 0 failed / Promise true。
  首次临时 harness 缺 extern setup 错误单独保留，补 JS 桥后测试 wasm 未改。
- [空保存核对](evidence/authoring-ai-2026-09-28/no-op-web.md)与
  [最终验收说明](editor-authoring-ai-access-acceptance-2026-09-28.md)记录事实 / 限制。
- 用户验收开发包位于 `target/dev-app-bundles/Cell Editor.app`，默认 Startup 为用户选择的 wcr.cell，
  本机代理保持默认只读；自动写测试只发生在隔离 QA 工程。
- 本轮全部提交说明使用中文；E5 与已批准的高成本后续范围维持延期。
