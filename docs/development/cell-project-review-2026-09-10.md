# Cell main 项目审查 — 2026-09-10

状态：固定基线审查、文档修订与改进建议；不是运行时代码修复，也不是发布批准。
仓库：`wxohyer/cell`。审查分支：`main`。
主审基线：`1cceb1697ded9c6017799b1225a211bb0390c376`，提交时间 2026-09-09 14:22:13 UTC。
审查期间 main 前进 6 个提交；增量核对截至 `80e93b5c909302cc0e9cf11d73f8f651f6f3ab49`，见下方增量章节。
文档分支已纳入该 main 增量，保留其源码和既有文档；本次相对 main 仍只修改四份 Markdown。
不直接改动 main，不变更依赖、运行时或持久化格式。

## 总体判断

保留现有大分层，先完成可信验证与产品闭环，不建议推倒重来或为了形式继续拆 crate。
ProjectSession 的统一事务入口、领域作者文档、共享语义协议、保留式预览以及 CPU/GPU 图形边界
已经形成可复用基础。当前主要风险是：代码增长快于持续验收；少数入口绕开已有预算或身份契约；
底层执行成本与宿主调度仍未完全统一。已有安全机制不能被写成“尚未实现”，已有测试也不能被当作
所有平台和失败路径都已通过。

## 范围与证据等级

本次通过 GitHub 读取固定提交的工作区声明、根/模块文档、关键源码、最近提交及已有 Actions 日志。
重点检查 ProjectWorkspace 创建/打开、存储边界、Remote Gateway 客户端、Blueprint 执行与正式宿主、
UI 作者预览、Explorer 查询，以及验证和文档入口。
分层、UI 布局、图形预算和产品范围另与现有 README 对照。
这是一轮跨模块关键路径审查，不是全部文件逐行审查，也不是渗透测试。

本次环境没有 Cargo/rustc，也没有完整工作区检出。因此未重新执行 Rust 构建、测试、完整
check_docs/依赖守卫、Windows 复现、浏览器或 GPU/GUI 验收。下列测试方案是待实施或待运行的
验收条件，不冒充本次通过结果。三维转换器全输入空间、平台 IME/无障碍、底层 GPU 驱动及所有
存储崩溃边界尚未在本次进行专项动态验证。

证据等级：**日志确认**表示该次 CI 的实际结果；**源码推导**表示可指出状态转移或输入反例但未本地运行；
**设计风险**表示需要收敛的契约/扩展成本，不宣称已发生故障。
P1 为继续扩大使用面或相关能力发布前应解决；P2 为下一轮工程收敛。
本次没有足够证据认定 P0 数据丢失、远程代码执行或已发生的凭据泄漏；这不构成安全保证。

## 已经成立、应继续保护的设计

| 边界 | 当前依据 | 审查判断 |
| --- | --- | --- |
| 项目与编辑器 | [cell_project](../../project/README.md)、[统一编辑器](../../app/cell_editor/README.md) | 单一会话、项目历史、权限/Revision、prepare/apply 与失败隔离应继续复用；不要再建编辑器私有保存栈 |
| 作者模型与预览 | [UI 作者模型](../../ui_editor/README.md)、[预览宿主](../../app/cell_editor/src/ui_author_preview.rs) | schema 3 的 ChildLink/StoredSlot、真实 EUI 几何和失效租约有清晰所有权；重建失败保留旧场景 |
| 作者模型与执行 | [正式执行宿主](../../app/cell_editor/src/blueprint_runtime.rs) | 运行目标绑定项目/资源及版本，目标变化取消执行；不从 Widget 读取持久业务真相 |
| 存储与事务 | [cell_storage](../../storage/README.md)、[cell_project](../../project/README.md) | 字节机制与领域编排分离；IDB 权威与 OPFS 镜像、写租约和恢复机制不能被 UI 绕开 |
| CPU 与 GPU 图形 | [cell_graphics](../../graphics/README.md) | 已有严格 SVG 准入、几何/像素预算和帧保活缓存；扩展时补调度而非另建无预算旁路 |

## A1 — P1：持续验证链仍被基础环境阻断

**日志确认。** 主审基线对应 [Rust run 34363553566](https://github.com/wxohyer/cell/actions/runs/34363553566)，
运行时间为 2026-09-09；总体结果 failure。下表的精确日志和测试数量属于此 run；新 main 的作业结果另见增量章节。

| 作业 | 实际证据 | 不能据此得出的结论 |
| --- | --- | --- |
| Ubuntu native，102506387418 | 环境、240 份 Markdown 检查及依赖守卫阶段通过；cargo-fmt 未安装，后续测试/WASM 检查跳过 | 不能说整个工作区测试已运行或全部业务断言失败 |
| macOS native，102506387380 | 作业步骤显示格式/Clippy 阶段失败，后续测试/WASM 检查跳过；本次未读取其完整原始日志 | 不推定其具体错误与 Ubuntu 一定相同 |
| Windows，102506387422 | cell_project：89 passed、15 failed、1 ignored；统一编辑器步骤跳过 | 15 个失败不等于 15 个独立租约缺陷 |
| Web，102506387314 | runner 0.2.128 与锁文件匹配；目标编译后因 Driver 155 / Chrome 152 不匹配无法创建会话 | 不能称为 IndexedDB/OPFS/会话测试已通过或业务断言失败 |
| dependency-security，102506387763 | cargo-audit 作业通过 | 不证明逻辑安全、凭据脱敏或未知漏洞不存在 |

Ubuntu 原始错误：`'cargo-fmt' is not installed for the toolchain '1.90.0-x86_64-unknown-linux-gnu'`。
[rust-toolchain.toml](../../rust-toolchain.toml) 使用 minimal profile，仅声明 rust-analyzer；
[workflow](../../.github/workflows/rust.yml) 未在格式检查前补齐组件。
Web 原始日志的实际浏览器路径为 `/opt/google/chrome/chrome`，版本 152.0.7977.64，
而安装的 ChromeDriver 为 155.0.8049.0。

**建议与验收：** 显式安装锁定工具链的 rustfmt/clippy；绑定并输出浏览器、驱动及 runner 的实际路径/版本；
使用独立结果呈现格式、原生断言、WASM 编译与浏览器运行。干净 runner 必须真正执行各层断言。
不能通过取消检查、吞掉错误或仅修订验收文案关闭问题。
浏览器配置依据 [wasm-bindgen 官方指南](https://wasm-bindgen.github.io/wasm-bindgen/wasm-bindgen-test/browsers.html)。

## A2 — P1：Windows 工作区创建仍有真实失败

**日志确认 + 源码推导。** 上述 Windows 日志中，多个租约测试在 `project/src/lease.rs:872` 的公共工作区 fixture
创建阶段报 `PermissionDenied`，还未进入租约断言；Store 创建也报告 `publish workspace` 拒绝访问。

[project_layout.rs](../../db/src/project_layout.rs) 的链路为
`ProjectWorkspace::create → stage → publish → sync_workspace`。
`sync_workspace` 对 `fs::File::open(manifest_path)` 调用 `sync_all()`；该句柄以只读方式打开。
Windows [FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers)
要求 GENERIC_WRITE，这与现有失败高度吻合。尚未在本次执行修复后的 Windows 回归，不能宣布根因已动态闭环。

**建议：** 保留可写创建句柄，或用不截断内容的可写打开进行刷新；保持“不覆盖已存在目标”的原子发布契约。
不要忽略 sync 错误，不把项目领域概念下沉到 storage。

**验收：** Windows 上 db 工作区创建/重开、Store 并发创建只有一个赢家、租约 fixture 和实际租约断言全部运行；
发布前失败不暴露半成品，发布后打开失败保留有效项目；Linux/macOS 不回退。

## A3 — P1（接收外部工程前）：project.json 读取没有入口预算

**源码推导。** `ProjectWorkspace::open_versioned` 在目录检查后直接
`fs::read(layout.manifest_path())`，读完整文件再交给 serde_json。
这条路径没有复用 storage 的分配前字节预算；“仅打开元数据/只读打开”不等于有界读取。

**触发条件与影响：** 用户打开含极大 project.json 的外部 `.cell` 目录，即使内容最后会被 JSON 校验拒绝，
也已先执行整体读取。存在内存耗尽/长时间阻塞风险；本次没有运行超大文件导致崩溃的实验，不认定为 RCE。

**建议：** 为 manifest 制定明确的字节、名称长度和入口数量预算，读取最多上限加一个判超字节；
基于已打开句柄检查并限制实际读取，不能只先查 metadata 再进行另一次无界 read。
超限返回稳定诊断，在任何恢复或迁移写入之前拒绝。

**验收：** 超大、截断、读取期间增长及非法 JSON 输入均有独立回归；正常项目保持兼容，失败不修改工程。
重开入口、只读入口和迁移探测入口使用同一限制，不由各 UI 重复实现。

## A4 — P1（生产 Remote 接入前）：远程状态缺少统一身份与单调性验证

**源码推导。** [remote_http.rs](../../project/src/remote_http.rs) 中：
`remote_session_handle` 主要验证协议版本后保存 manifest/state；普通 `execute_command` 未核对
返回的 `result.command_id` 是否对应发送的 `client_command_id`；`replace_state` 直接覆盖 RwLock 中的状态，
没有集中校验 manifest/catalog/explorer 项目身份及 generation 是否后退。
相较之下，query_domain 已核对部分身份，prepare/apply 已做绑定检查，防护并非完全不存在。

**反例：** 类型和 schema 正确、但 explorer/catalog 属于另一项目的响应可以进入缓存；
两个共享 Session 的异步调用若按 generation 11、10 的顺序返回，后到的旧状态缺少拒绝条件。
正式应用的任务串行化降低了普通 UI 并发触发面，但不能代替共享端口自身的状态契约。

这是客户端的响应关联与一致性缺陷；没有据此证明服务端允许越权、实际持久数据被覆盖或生产 Gateway 已部署。

**建议：** 在打开、命令返回和刷新入口共用候选状态校验器：核对项目/资源身份、请求响应关联、
完整状态内部一致性和 generation 单调性，再原子替换缓存。需要重置时必须显式定义新会话/epoch，
不默许版本回退；失败保留最后一次已验证状态。

**验收：** 注入错项目、错 command_id、不一致 catalog/explorer、11→10 乱序响应；所有拒绝均不污染缓存。
审阅后应用继续绑定精确 Diff、版本和会话，不退化为重新执行一条相似命令。

## A5 — P2：Remote 配置的派生 Debug 暴露 Bearer Token

**源码确认，泄漏是否发生取决于调用方。** `HttpRemoteProjectConfig` 派生 Debug，字段包含
`bearer_token: Option<String>`。任何输出该配置 Debug 的日志/诊断路径都会包含 token 值；
本次没有发现或声称存在实际 token 日志泄漏。

**建议与验收：** 自定义脱敏 Debug 或使用不会输出原值的 secret wrapper；测试中使用虚构哨兵字符串，
证明配置调试文本不含原值。检查错误包装与 URL userinfo 的诊断输出，文档不得鼓励记录完整认证配置。
该项可以小范围修复，不需要新建安全子系统。

## A6 — P1/P2：执行器预算与宿主调度尚未形成单一契约

**源码推导。** [execution.rs](../../blueprint/src/execution.rs) 的 `advance_flow` 在等待判定前执行
`graph.validate()`、`budget.step()` 和 cache 清理。直接调用者在 Delay 等待期间反复传入零 elapsed，
即使没有执行新节点，也会消耗整个运行的 100,000 步预算。

**必须区分入口：** [正式 cell_editor 宿主](../../app/cell_editor/src/blueprint_runtime.rs) 已增加自己的
`delay_remaining/scheduled_delay`，等待时不调用底层执行器，且已有 100,001 次空 tick 的回归用例。
因此不能继续声称正式编辑器当前每帧等待都耗尽 fuel；底层公开契约的问题仍在，独立蓝图应用还有直接轮询路径。

更深的问题是单次推进没有独立时间片/Yield。每次创建 Executor 会分析纯节点；advance_flow 验证图；
顶层 eval_node 又可重复验证。无 Delay 的执行链和循环仍在同步调用内完成。
总指令上限、输出上限和深度上限已经存在，但不等于每帧低延迟或及时可取消。

**建议：** 让共享运行时区分取消检查、实际指令 fuel、等待计时、单次推进时间片和保留数据预算；
绑定不可变已验证图版本复用分析结果；引入可恢复 Yield，而非在每个应用维护第二套等待语义。
权限与运行版本必须继续来自授权作者快照，不回读 Widget。

**验收：** 直接执行器与正式/独立宿主采用不同轮询频率仍得相同结果；等待不耗指令 fuel；
大链/循环能让出宿主并取消；Yield/恢复不重复日志、屏幕消息或其他副作用。
这是建议的共享契约收敛，不是本次已实现的新 API。

## A7 — P2：目录输出有界，不等于查询按目录索引

**源码确认的复杂度，未测量卡顿。** [explorer_projection.rs](../../project/src/explorer_projection.rs)
的 DirectChildren 仍遍历 `catalog.assets.values()` 过滤，且返回完整目录骨架；Remote 从完整缓存快照裁剪。
Asset View 已有可见范围绘制，不能把它写成没有虚拟化，也不能用绘制虚拟化证明查询复杂度已降为当前目录大小。

**建议与验收：** 基于 Revision/ChangeSet 维护可重建的 parent→children 索引；分页游标绑定版本。
用 1k/10k/100k 资源记录冷/热切换、扫描量、输出量、p95/p99 延迟和内存，再决定分页/索引设计。
UI 分页不可截断提交校验或权威语义 Diff。已有十万资源测试通过不等于已达成延迟目标。

## A8 — P2：完整编辑器的 GPU 截图捕获还不是持续视觉回归防线

**源码确认。** 主审基线的 [visual_regression.rs](../../app/cell_editor/src/ui/visual_regression.rs) 测试显式 ignored，
执行真实项目、保留式 UI 与离屏 GPU 读回，验证部分场景状态、GPU 错误和颜色数量，再写出 RGBA/PPM。
没有比较预期图片；当前 workflow 没有单独执行此 ignored 捕获测试。
源码说明本身是坦诚的，不能仅凭提交标题中的 visual regression 推定已有自动视觉门禁。
本项针对完整编辑器捕获链路，不声称 render 库没有 GPU 像素测试；增量中的浏览器/GPU 验收见下文。

**建议与验收：** 将捕获能力转为可重复的基准/差异流程或几何与语义断言，并保留人工审阅入口。
记录 GPU 后端、DPR、字体/LFS 状态和合理容差。初始捕获的固定 `/tmp` 输出前缀还应改为隔离目录，避免并发覆盖和平台路径假设。
实际窗口的失焦取消、IME、分屏切换、保存/重开单独验收；非空画面不能证明可操作。

## A9 — P2：文档入口与验证状态存在漂移

**文档确认；本次已提出对应文档修订。** 根 README 快速开始原先优先指向独立 `cell_blueprint`，
而架构与应用 README 已将 `cell_editor` 定义为统一产品组合根；读者容易从不同入口获得不同交互和运行表现。
旧审查和验收文档绑定旧提交，不能自动说明新 main 的能力已完成或问题仍全部存在。

本次调整根 README 的正式入口与 --locked 示例、更新文档索引、扩展[验证矩阵](validation-matrix.md)，
并保留历史审查而非覆盖历史证据。架构文档仍是边界权威，本审查不另建一套平行架构。

## A10 — P2：图形准备的扩展风险在调度，不是缺基础预算

**设计风险，现有文档已说明。** [graphics README](../../graphics/README.md) 已列出严格源输入、
展平复杂度、网格、渐变、像素和帧保活缓存预算，也明确三角化临时内存/运行时间不等于输出预算，
目前没有通用多来源准备调度器。

在增加大资源浏览器或复杂 Canvas 前，应补充可见性优先、取消、过期请求丢弃、并发/单帧预算与诊断。
先测首次准备和多来源尾延迟，再决定调度实现；不能只增加缓存容量，也不应默默降低安全准入来“兼容更多 SVG”。
本次未进行恶意 SVG 压力运行或 GPU 测量，不能给出已测得的帧率、内存峰值或硬实时承诺。

## 与 2026-09-07 审查的关系

[旧审查](cell-project-review-2026-09-07.md)应保留为历史事实。
本次重新确认 CI 环境阻断和 Windows 创建失败仍出现在主审基线；旧文档提到的 Native HTTP
预算/超时测试在该 Windows 作业中通过，不能继续作为失败项，也不能凭一次通过宣称偶发性已消除。
Delay 风险须区分已增加等待绕行的正式宿主和底层执行器。
UI schema 3、布局作者操作、授权预览和新的 Blueprint 编辑测试均已出现，不应建议从零建设这些能力。
旧独立应用的所有输入问题未在本次逐项复现，不把历史结论泛化为整个 EUI 的当前缺陷。

## main 增量核对：80e93b5

文档 PR 创建时发现 main 已从主审基线前进 6 个提交。本次通过 commit compare 核对全部变更路径，
补读 [SceneInteraction](../../app/cell_editor/src/scene_interaction.rs) 和
[Scene 视口实施记录](scene-viewport-implementation.md)的阶段记录。增量主要为 Scene 环境、导航、
TRS/Gizmo、相关数学/渲染/交互测试及 Web 交付；没有修改 A1–A7 所涉 workflow、工具链、项目打开、
Remote 客户端、Blueprint 执行/宿主和目录投影源码。没有把新增数千行 Gizmo/数学实现声明为已逐行审完。

新基线对应 [Rust run 34424348192](https://github.com/wxohyer/cell/actions/runs/34424348192)，
2026-09-10 01:09–01:15 UTC，总体仍为 failure。已读取该 run 的作业步骤结果：Ubuntu/macOS
格式/Clippy 阶段失败，workspace 测试/WASM 检查跳过；Windows 项目测试阶段失败，统一编辑器步骤跳过；
Web 测试阶段失败；dependency-security 成功。未将旧 run 的 89/15/1 数量或原始浏览器报错冒充新 run 日志。

增量的 SceneInteraction 冻结项目/资源/实体、项目与作者版本、相机、视口和缩放；取消清除临时矩阵，
End 只返回待提交结果，继续由项目层发布。此边界值得保留；本次没有进行真实 Gizmo 手势复验。

**验收证据必须更新认识：** 新实施记录已报告 Chrome/WebGPU 下 Scene 领域、GPU 像素测试，以及真实
Web 编辑器的平移、旋转、缩放、撤销/重做和保存重开，还记录公网部署结果。这是仓库内已有的验收记录，
本次没有重新操作该网站、读取其 target 目录原始产物或独立验证部署。因此不能再说“完全没有浏览器验收”，
也不能把一次记录的成功等同于当前 CI 和所有平台持续通过。
阶段表仍将阶段 5/6 列为待实现，但正文已列阶段 5/6 的完成与验收内容，属于新出现的状态摘要漂移；
原生锁屏导致的手势未验收范围也应保留，不能用 Web 或离屏记录填补。

## 三件最高价值的工作

### 1. 让 main 成为可信的跨平台回归基线

优先修复 A1/A2：组件安装、浏览器选择和 Windows 可写刷新，再让真正的业务断言执行完毕。
把创建→修改→撤销/重做→保存→重开与失败恢复作为发布必经链路，持续记录编译、测试和运行的不同结果。
将已有 Scene/Web 验收转为可重复门禁，而不是重复建设已经存在的功能。
这能同时保护所有编辑器，避免继续在未被检测的回退上积累功能。

完成条件：干净 runner 可重复执行；Windows 创建/并发保护/租约通过；浏览器真实启动；
无关键测试被环境问题长期遮挡。此项不以“CI 文件存在”或“重新跑到绿色”替代根因闭环。

### 2. 收敛共享执行与外部输入的安全边界

将 A3/A6 的字节预算、取消、等待、指令 fuel 和 Yield 放回共享正式入口，避免应用局部补丁成为第二套语义。
Remote 生产接入前关闭 A4，A5 以小补丁处理；无需先扩建 Agent 平台或增加另一批权限框架。
这直接决定创作者或未来 Agent 生成的内容，是否可以安全、可解释地进入系统。

完成条件：超限输入在分配/执行放大前拒绝；长图可取消且不冻结宿主；各宿主等待语义一致；
远程错身份/错命令/旧版本响应不污染状态；认证信息不进入 Debug 输出。

### 3. 用一个真实小作品锁定正式编辑器的端到端价值

已有 Scene/Web 编辑与保存重开记录可作为起点；下一步不是再造一个 Scene 演示，而是选择一个轻量交互作品，
例如参数可调的二维抛物线演示，将创建项目、UI 作者编辑、Blueprint 行为、预览、撤销、保存和重开
串成可复用验收样本。跨领域绑定或作品分发链路中缺失的部分应明确作为后续工作，
不能因三个编辑器都能打开或编辑器网站已部署，就宣称创作者作品已经可以完整发布。

沿同一个样本建立 A8 的视觉/交互证据；再用 A7/A10 的规模样本测目录查询和图形准备，
按数据消除真实阻塞。暂不把完整 PBR、复杂特效或更多基础控件作为首要目标。

完成条件：用户不改 Rust 源码也能完成作品的既定操作；保存重开仍能运行；取消/只读/陈旧版本有明确反馈；
至少一条支持的平台路径有可复现证据，其他平台支持与限制单列。衡量的是能完成并保留作品，而不是新增模块数量。

## 文档交付与关闭规则

本次文档修订仅涉及根 README、文档中心、验证矩阵和本审查，不声称修复上述运行时缺陷。
后续修复逐项记录：问题编号、修改提交、固定输入、运行命令、平台/工具版本、前后结果与剩余限制。
把可执行工作转为 Issue/里程碑后引用本审查；不要仅把建议改写成“已完成”。
