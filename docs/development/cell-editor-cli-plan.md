# Cell Editor CLI 分阶段实施计划

版本：V2，2026-10-19；C4b/C4c 推进于 2026-10-20。状态：**用户已批准分阶段实现；C1/C2/C3 已完成（C2 限最小 D1–D3，C3 限本轮 macOS 独立只读验收）；C4a/C4b 已完成本轮 macOS 验收；C4c 已完成本轮macOS作者等价、五视图Inspector重开与受控正常退出范围（提交f75fe4ba）；C5a已完成本轮macOS Saved/D5/GUI交付范围，记录与代码同批独立提交（实际提交e3556a20）；C5b本轮macOS有界接入及Busy修后交付/GUI退出/镜像/正式冷开验收完成，代码与本轮验收记录纳入同一个独立提交**。
C5b已提交f45a2ad9，C5c已提交858c093d，C6已提交7aafe089；C7本轮macOS限定交付/Native/GUI范围已验收，
代码与文档同一独立阶段提交交付，跨平台/公证/SDK等未验项见[C7矩阵](cell-editor-cli-c7-acceptance.md)。
共用边界见[架构基线](../architecture/cell-editor-cli.md)；新源码与独立 package 的实施调整
以本计划为准，逐阶段实际结果见[实施记录](cell-editor-cli-progress.md)。
基线 `1b8795070bdf881076a7d85a5a5ebf85ba46d056`；实施开始时重新确认 Git 状态与源码差异。
当前只开发独立 `app/cell_editor_cli` 项目；已有 GUI、Player、发布、渲染作为依赖复用。
V1 的运行内核/编译器再次迁移任务已删除，事实依据见[重审记录](cell-editor-cli-review-2026-10-19.md)。

## 0. 项目范围与依赖清单

主交付是 Cargo package/binary `cell_editor_cli`。允许的配套为根 workspace/依赖登记、
CLI 文档、专属测试和打包。只新增 CLI 的命令适配、backend 与生命周期代码。
不把全局 GUI Controller 改造、Player 功能开发、Cell Web、格式改版或全仓依赖瘦身纳入此项目。

“共用”要求同一 ProjectCommand、ProjectSession、领域规则和产品工厂；不要求先重写全部 GUI。
已有公开 Port 可直接调用，私有产品能力不能复制。下列前置若需修改所属模块，必须在阶段内
单列最小 API、调用方与回归，不把这些接口当前已存在或已获全面重构授权写入进度：

| 前置 | 当前所有者与缺口 | 满足前可交付什么 |
| --- | --- | --- |
| D1 原产品 Session 装配 | Controller 私有领域表、入口政策、作者模式与恢复接入；需要可被独立项目调用的窄出口 | attach 查询可先交付；不能复制 10 个 Adapter 的产品注册表 |
| D2 严格远端写合同 | automation 缺查询时 author cursor、完整分类准入；client 无法独自补原子检查 | 新 CLI attach 只读/已声明的非作者控制；严格作者写不宣称可用 |
| D3 本地会话通信与回执 | native Server/engine 私有且耦合 Unix/GUI；需复用窄 transport/operation 合同 | 一次性只读命令可先运行；多调用写会话不能伪造跨进程 prepared handle |
| D4 保存根授权投影 | 正式 saved reader 已存在，但内部 Catalog 不能外露 | 发布器内部可以消费；saved 资产列表需当前权限过滤与有界 DTO |
| D5 扩展产品工厂 | `.cellapp` options/UI validator、作者转 Player 准备仍在 app 私有 helper | 不阻塞作者编辑首版；相应 publish/run 子命令待该接口就绪 |

C1 未实现这些前置；C2 按下文 D1–D3 的最小出口推进，实际结论见
[C2 记录](cell-editor-cli-c2-evidence.md)。该表用于确保 CLI 的真实能力与依赖进度一致。

## 1. 交付顺序

先建立独立项目并交付连接查询，再完成最小共享接入与独立查询，最后开放两种可写模式。
只读发布/校验沿已有 cell_publish 提前开展，资源导入和作者运行按需接入。每阶段形成可独立回退的中文提交边界；
涉及不同风险的子阶段分开提交。没有通过退出门禁的阶段保持未完成，不拿编译代替运行验收。

| 阶段 | 交付 | 完成后的实际用途 | 前置 |
| --- | --- | --- | --- |
| C0 合同与基线 | 独立项目边界、能力/依赖矩阵、context 与输出/关闭规则 | 固定 CLI 范围与比较夹具 | 架构评审 |
| C1 独立 CLI + attach 查询 | 新 package/binary、参数/输出/退出码、既有 Bridge API 适配 | 可单独构建/运行并查询 GUI | C0 |
| C2 最小共享接入 | D1/D2/D3 按需就绪，直接复用正式 Session/Command；不全面迁移 GUI | 保证 CLI 接到同一权威与产品规则 | C1；各前置分别验收 |
| C3 独立只读 | HeadlessHost、Provider、author 查询、受权 saved 投影/校验 | 无 GUI 检查项目 | C2 的 D1；saved 列表另需 D4 |
| C4 双模式编辑闭环 | attach/local 的严格写、serve、save/history、恢复/关闭、batch | 两种模式完成三域编辑与重开 | C2 必要前置 + C3 |
| C5 已有制作能力接入 | C5a `.cellapp` 校验/发布；C5b 导入/资源交换；C5c recipe | CLI 编排既有工具能力 | C5a：C3+D5；C5b：C4；C5c：C3+原 recipe API |
| C6 已有运行能力接入 | GUI Run 控制、作者冻结到 Player、机器观察/取消 | CLI 驱动已有 Player，按 profile 报告 | 连接控制可从 C1 扩展；本地作者运行需 C4+D5 |
| C7 CLI 发行 | CLI 打包、进程/平台验收、能力选择与文档 | 可安装、可脚本化 | 首版承诺能力 |

**C4 是双模式作者编辑首版的交付点。** C1 只完成连接能力，不称为两种模式完成；
C3 只完成独立只读，不称为独立编辑完成。C5/C6 分别报告已支持的资源类型和运行 profile。
优先交付序列为 C0→C1→C2/D1→C3→C4；C5a/C5c 在 C3 后独立推进，
不等待所有写导入。已有 `cell --headless` 的发布包运行直接作为流程验收工具，不另立开发阶段。

## 2. C0：合同、基线与验收夹具

工作：

- 按当前 Request、schema、Adapter affordance 和 GUI 实际入口建立逐项映射，列出支持、授权、
  当前可用性、是否影响作者历史、是否需要 GUI/运行/GPU。不能把 ProjectCommand 全枚举直接开放。
- 固定 expected_context 的身份、published revision、author cursor 和 document revision 规则；
  设计来源一致的查询/分页、缺少必要基线的拒绝，以及旧客户端的明确升级路径。
- 冻结命令族、selector 互斥、JSON 信封、退出码、默认等待、async/Unknown/ack 语义。
- 固定 serve 前台会话、断连、close/save/discard、信号、恢复候选与 writer lease 合同。
- 记录当前 GUI 与 Bridge 在同项目上的代表操作，创建 Blueprint/UI/Scene/Prefab 夹具。
  另设 retained-author、脏项目、权限不足、外改和租约占用夹具。
- 复用 Native/Web 工具提案中适用的公共合同，WebMCP 实施不进入 CLI 项目；不新建第二套领域命令。
- 冻结 `.cell` 作者项目、`.cellapp` 运行发布、`.cellpack` 资源交换三种输入用途；
  记录项目保存、发布构建、文件交付的独立成功/失败语义。

退出门禁：文档可审阅、每个高风险合同有后续回归映射；识别到的旧文档时态与实际源码分开记录。
V2 计划已获批准；完整后续协议冻结和运行基线仍须按对应阶段验证，不能从审批推导验收完成。

## 3. C1：正式连接 CLI

实现：

- 新建 `app/cell_editor_cli/Cargo.toml`、`src/main.rs` 与 CLI 自身的 commands/backend/output 模块，
  根 workspace 登记新 package；命令为 `cargo run --locked -p cell_editor_cli -- ...`。
- 连接 backend 初期可依赖公开 `cell_editor::automation`；记录引入的真实依赖重量，
  不因此启动 Editor，也不为了减少编译量先安排全仓拆包。
- 为已有能力提供分组命令、`--file`/stdin JSON、`--json`、help 和稳定退出码。
- `instances` 与 `--instance` 严格绑定启动身份；错误连接不启动或接管项目。
- 复用既有 Request/schema；CLI 语法映射不得复制领域 schema。若需要共享工具 codec 出口，
  单列最小前置。现有 Bridge 名称、输入/输出、MCP 和 Pending 行为不因新 CLI 改变。
- C1 明确拒绝 MCP，不启用现有完整 MCP runner。raw Request 同样经过只读白名单，
  不能绕过 D2 前的作者写门禁；`--project`、`--session` 与 `session serve` 尚未开放。
- 等待沿原 operation；异步明确返回已交接，等待超时保留 Pending/原 ID，返回未确定退出码，
  不自动 ack/replay。输出保存原结果，区分 AcceptedInSession 与保存。

验证：参数/有界输入/机器输出回归；CLI 与旧入口对同一运行窗口查询结果一致；用现有 Bridge
在真实 GUI 中执行准备、应用、保存作为行为对照，核实际投影更新。测试断连后查询原 operation。
本阶段整理入口时保持既有协议；C2 的严格基线变化单独交付和标注。新 CLI 可先公开连接/查询，
写子命令的正式开放以 D2 完整基线回归为门禁，不把现存 query→prepare 缺口作为新能力规格。

## 4. C2：最小共享接入与完整前置条件

本轮按三个可回退边界实施；源码接线和测试状态见 [C2 记录](cell-editor-cli-c2-evidence.md)：

| 子阶段 | 迁移 | 同时修改的消费者 | 退出门禁 |
| --- | --- | --- | --- |
| C2a D1 产品会话出口 | 原 Adapter/entrypoint 注册、作者激活/恢复与 Session binding 的窄工厂 | 旧 GUI 注册点继续用原逻辑或薄委托；CLI 调公开出口 | 相同 Adapter、权限、作者模式；不构造 Browser/Tab；只读可先推进 C3 |
| C2b D2 来源与分类准入 | query context、expected_context、操作类别门禁 | 需要原 Host 支持；CLI 能力协商；受影响 schema/脚本 | query→prepare、prepare→apply 拒旧来源；CLI 前后查询不能冒充 Host 原子检查 |
| C2c D3 会话通信/回执 | 复用现有来源、prepared/operation 合同与窄 transport；CLI 接线 | 原 Bridge 合同与 headless Host | 原 opaque plan 一次消费、断线保活、Unknown 不重放；不复制整个 Automation engine |

CLI 用例直接构造现有 ProjectCommand/领域 Action 并调用正式 ports；未共享的 GUI 产品校验
只做必要 helper 接入。CreateAsset、字段修改、Save、Undo/Redo 逐项证明同核执行，不整体重写
Controller。调度复用 ProjectTaskHost；GUI 的 Draft gate 通过窄分类准入端口输入，
区分查询、作者写、保存/历史、作者冻结与已保存发布。没有 Session 的生命周期沿原 `ProjectLifecycleCommands`，
不能伪造 ProjectId/Revision。作品正文与内核仍留在 Project/领域 Adapter。

验证：默认 memory-first 与已有 PublishedOnly/ReadOnly 能力分支；权限/来源变化、只读拒绝、
同 ProjectId 换 Session、prepare 重复消费、过期计划、回执容量、Unknown、迟到成功与 ack。
校验工具目录、CLI help、schema、codec、请求校验与格式机器登记一致，避免更新执行合同后
仍对客户端发布旧输入形状。D2 通过后才开放已整理的连接写命令。
保留已有 Native 自动化回归；共享模块 wasm 编译，GUI 实际 Draft 确认/取消/Undo/保存重开。

## 5. C3：独立只读 Host

实际接入与本轮门禁状态单列于 [C3 记录](cell-editor-cli-c3-evidence.md)。
公开语法为 `--project PATH [--source author|saved]`，默认 author；不使用 V1 示例的 `--state`。
`--source` 仅用于独立只读项目，不改变连接 GUI 的原 Session 来源。

实现：

- HeadlessHost 经现有 DesktopProjectStoreProvider 打开 ReadOnly Session，调用同一产品装配。
- `--project` 支持项目/资产/领域查询、能力发现和正式校验；输出当前 access/authoring mode
  及数据来源。复用现有 saved_publication_snapshot/read_saved_publication_blob；
  D4 对外输出必须按当前权限过滤、分页并只返回 DTO，不原样序列化受信任 Catalog。
- 不创建 Workbench、窗口、GPU device 或音频设备；进程处理完整读取结果后清理退出。
- Headless 支持的能力由实际装配返回；GUI 专属 view/Inspector 操作明确 Unsupported。

验证：真实项目的新进程查询、空项目/坏输入、只读权限、writer 活跃时读取、规范化路径与别名、
外改/读取期间版本变化、有界分页、retained-author。核实项目文件、dirty 与历史未被查询改变。
增加未保存 main/rename/move/create/delete 与保存根隔离、当前权限撤销回归。
记录无窗口运行证据；独立 package 的依赖重量以实际 feature 图为准。

## 6. C4：独立编辑、保存、恢复闭环

用户已授权依次完成 C4a、C4b、C4c；每阶段实现、测试、实际运行和文档同步后独立提交，
阶段之间继续推进。当前 C4a 的门禁与事实登记见 [C4a 记录](cell-editor-cli-c4a-evidence.md)，
C4b/C4c 的结果不并入 C4a 历史交付结论。

### C4a 长寿命会话与统一作者命令

- `session serve --project ... --write` 前台持有正式可写 Session，复用 provider registry/lease。
- 服务端点明确标识 host_kind、启动身份与项目绑定；`--session ID` 精确连接，
  不把只提供 project path 当成隐式打开/接管另一个 writer。
- prepare、apply、operation、save、Undo/Redo 均进入 C2 共用层；同一会话内保留 opaque plan。
- GUI 已占写租约时拒绝独立 writer；连接原 GUI 的能力继续可用。
- 本阶段只提供安全停止保护：排空已交接结果后核完整 Session/cursor 的 fully-published
  判据；未发布或未知状态保留 Host。完整保存/放弃/恢复选择在 C4b 完成。

### C4b 关闭、恢复与失败结果

实际接入与本阶段门禁见 [C4b 记录](cell-editor-cli-c4b-evidence.md)；C4a 的既有验收不计为本阶段完成。

- 已接受、已同步恢复材料、已保存分别投影。显式 save 使用原正式冻结发布和 saved_through。
- 保存区分 Project/Document/Settings，手动 Checkpoint、自动 Preserve 与 UndoSave 保持原合同；
  测试局部保存不发布其他 dirty，保存期间后续编辑保持真实未保存前缀。
- 复用现有 SessionRecoveryHost 与自动保存调度能力，由无窗口 Host 驱动恢复 flush 并消费回执；
  不复制恢复日志或用固定 sleep 假定同步完成。默认只显式保存，自动保存需明确配置。
- close 先排空写回执，再核完整 Session/cursor 的 `session_is_fully_published`，
  不能只检查 dirty 文档；待发布目录/设置或未知 publication 同样阻止释放。
  未发布状态要求明确保存/放弃；无法确定写结果时保留原 Session 和请求，继续查询/恢复。
- 客户端断开不中断已交接命令；取消只停新工作并排空既有结果。服务终止、恢复材料刷新、
  旧 session 退休复用原生命周期，停止信号不直接 drop 写 future。
- Native ingress 增加绝对整帧期限和暂停读取消，补 C4a 单次 read timeout 下缓慢未解码
  连接可能延迟 close 的限制；不能取消或丢失已进入原 engine 的作者操作。
- 通过正式候选发现、校验和用户明确选择完成恢复，保留外改与损坏材料诊断。
  若当前端口缺少关闭/丢弃能力，先在相应现有权威层补窄合同，不能在 CLI 删除恢复文件实现。

### C4c 批处理与端到端等价

本轮作者/Inspector重开验收已完成，证据见 [C4c记录](cell-editor-cli-c4c-evidence.md)：
新候选五图、受控Popen冷开/正常exit0，不复用旧GUI。UI Canvas无文字/Scene空实体/旧
exit未知严格保留，不宣称RuntimeUI渲染；代码与记录按同一C4c独立提交交付。

- `batch --file` 只连接已存在的 GUI/headless session；输入有界，每步明确基线与结果依赖。
  前一步结果可作为后一步新查询/构造的来源，禁止改写一份旧请求的基线来强行继续。
- 默认首错停止并报告成功前缀；没有整批原子承诺。显式保存步骤决定发布时点。
- 实际三域验收达到原 128 个完整回执容量后，C4c 窄接显式 `operation ack ID` / raw/batch
  `OperationAck`，复用原 engine 的确认/tombstone；不自动确认、不增加容量，不确认 Pending/
  Unknown。完整结果先归档，后续摘要不冒充完整 Diff 或重试授权。
- Blueprint/UI/Scene 各至少完成一次结构操作和一次字段修改；内嵌 Blueprint 使用原 owning asset。
- 覆盖 Undo/Redo、保存、关闭、新进程重开，再用真实 GUI 打开 headless 生成的作品核对。

退出门禁：两种模式下同基线/权限/参数的完整语义结果一致；随机 ID 按映射比较。Query、Draft、
prepare 不改作者权威；确认一次事务。验证一次命令失败不能丢失先前已接受修改。
实际保存失败、未知发布、租约冲突、恢复重开必须有回归，不能只有 happy path。

## 7. C5：资源操作、运行包与配方

2026-10-20：C5a按可从C3独立推进的边界完成本轮macOS Saved-main validate/publish；
正确资源新GUI菜单空闲交付、Connected/LocalSaved同字节与受控退出，连同原非视觉门见
[C5a记录](cell-editor-cli-c5a-evidence.md)。旧资源panic/endpoint路径失败保留，Canvas文字/
Web浏览器/声音不计通过；代码与记录同批独立提交，身份见Git。C4c已提交f75fe4ba，
私有snapshot不冒充其验收commit；C5b/C6按独立范围继续，不提前标完成。
C5a实际提交为e3556a20，前序完成事实不回退。

C5b生命周期/Settings与glTF、函数包、资源包接入已有九组Native、完整版本证明和
GUI导入保存冷开证据；Busy修后两来源交付、原GUI正常退出及82项目文件/正式冷开后态已验，原export/status FailedBusy保留，代码与本轮验收记录纳入同一个独立提交，见[C5b记录](cell-editor-cli-c5b-evidence.md)。
原Provider/Command/opaque plan仍是唯一作品权威，私有snapshot不是验收提交。

C5c 也在专用隔离源码接入原 Saved Recipe inspect/render API，当前参数/feature/owner
与本轮已完成CLI自身测试/运行/效果门见[C5c记录](cell-editor-cli-c5c-evidence.md)。gui=false；
Root按本delta仅CLI adapter、未改GUI作者/输入/renderer的实际范围复核，不追加GUI renderer门。
OIDN SDK/完整RSS限制保留，最新2507/82/f9d候选完成inspect、Compact4 PNG与不覆盖，旧双ABI/EXR矩阵保留原窗口。
父C5b已提交f45a2ad9，C5c代码与本轮验收记录按同一独立阶段提交交付；C6/C7明确GUI门保持。旧 C5b snapshot 只作隔离
起点，最终仅合入 C5c 新 delta，不覆盖最新 C5b codec/证据，不冒充任一阶段验收提交。

只接已有产品能力，分三个子阶段，无需互相等待：

| 子阶段 | CLI 的工作 | 复用与验收 |
| --- | --- | --- |
| C5a 校验/发布，可从 C3 开始 | `validate`、`publish --output`，明确构建/交付结果；复用 D5 的 profile/registry 工厂 | `.cellapp` 使用 cell_publish::build 的同一构建实现；默认 main 用 publish_saved_main，显式动态集合按已有能力单列；同保存根的 content_id、引用、程序/构造计划一致 |
| C5b 项目/资源导入与交换，依赖 C4 | 显式 locator/source/destination 的命令适配 | 复用 lifecycle/领域 prepare/正式原子候选图；`.cellpack` 保留资源交换语义；来源预算、完整 Diff、取消、Undo/Redo、重开 |
| C5c recipe，依赖 C3 | 接现有 inspect/render API，按需开启 CLI 可选依赖 | 保留来源资格、GPU/OIDN、预算、取消、输出不覆盖与 report 标记；不改 Player 的光栅范围 |

旧 `app/cell_editor::run_release::publish_saved_main` 目前是 legacy `.cellpack` 出口，
不能用它替代 `.cellapp` builder。发布工厂必须复用原 builtin/profile 合同和 EUI 真实 validator，
不能以空回调或 CLI 自建注册表绕过产品校验。发行包不携带可恢复的运行授权。

C5a 的保存来源验收：允许当前作者 dirty；未保存的改名/移动/新建/删除/入口变化不进入包，
显式保存后下一次发布才变化。权限/恢复/来源变化仍拒绝；保持原 cursor/Head 复核。

输出验收单独覆盖：最后后台回执消费后无需新输入即可交付；目标 busy 保留原有界结果，
换 Session 不交付旧结果，取消/磁盘失败不重放作者 Command。CLI 默认不覆盖，显式覆盖
才替换；当前 GUI 原子 rename 不是无覆盖证明，复用后需补原子 no-clobber 的专门验收。
构建完成但文件未交付必须返回阶段化结果。项目保存、构建、交付和运行均单独报告。

真实 GPU 与 CPU 检查分别记录，既有专用 CLI 或 Player 的历史证据不替代新 CLI 接线验收。

## 8. C6：无窗口运行和调试

2026-10-20：C6实际sharedD5/Runtime/plain lease/唯一Checked trial与原helper排空读取口
已完成本轮macOS限定范围验收，见[C6记录](cell-editor-cli-c6-evidence.md)。CLI121/132、
定向CPU/helper、旧channel四profile/Trial/UIpause/Debug、sameRun stale与shared wasm各有
原窗口；最新7d3诊断exact1/0/0、新GUI同Run物理输入/暂停恢复停止及作者/文件纯度、
原Popen退出0另列，不据此回填整组为新binary重跑。Native CancelStart未观察sequence/未发送、
实际取消kill未证等限制保留，代码与记录按同一C6独立阶段提交交付，私有snapshot不是验收commit。

本阶段只做 CLI 接入。`ApplicationRun`、运行 Host、纯编译器、中立 `TrialSelection`、
RuntimeWaker 与 drive_frame 已存在，删除 V1 对这些内核的再次提取任务。

- **C6a 连接已有 Run**：映射当前 Bridge 已支持的 start/observe/pause/resume/stop/debug，
  原 Run/source/grant lease 保持。可在 C1 后按现有能力增量接入，不制造 GUI 未公开的 endpoint。
- **C6b 作者会话运行**：通过 D5 的共同作者准备工厂，沿 `cell_publish::input/compile`、
  现有 `player_input` 来源验证、真实函数批准/helper 接到 `cell_player`。以已有中立
  TrialSelection 构造试跑请求，不要求删掉 GUI 自己的前端 context。CLI 只提供时间/唤醒/预算
  和结果输出，所有推进调用 drive_frame；service turn 仍为零模拟时间。
- **C6c profile 与机器结果**：逐项验证 CLI 实际装配的逻辑/UI/Scene 能力；缺能力明确拒绝，
  不新增 offscreen renderer 或音频算法。运行可使用 UI 模型，作者查询/编辑仍不初始化 UiScene。
  typed fault、取消/超时、安装 lease 退休、隔离 helper 和运行不写作者历史分别验证。

发布文件的执行直接复用现有 `cell --inspect/--verify/--headless`，作为“CLI 发布→既有 Cell
检查/运行”的流程验收。其 human stdout 不能被 CLI 解析成伪造的结构化回执。若以后需要
CLI 一键委托或同进程加载，另行定义窄合同；当前不复制 app/cell 的 package/prepare loader，
不把 `cell_release` 容器 reader 当作完整运行安装器。

退出门禁：同冻结来源及相同受控事件/完成输入下，GUI 与 CLI 的输出/故障、预算、回执接纳、
安装与 VM 推进顺序、暂停/停止、身份与退休结果一致；不要求不同真实异步运行的墙钟完成
先后完全相同。函数发行静态合同不等于执行 grant；不允许靠重建 Host 清掉进程隔离状态。
inspect、verify、准备、执行、GPU/听觉分别验收；无窗口结果不替代真实输入与声音验收。

## 9. C7：CLI 发行与平台验收

当前C7已按真实窗口核macOS最终安装包、受影响Native和final payload managed update；旧a47 OS14/Recipe不回填新2244，见[发行合同](cell-editor-cli-distribution.md)、[C7记录](cell-editor-cli-c7-evidence.md)与[矩阵](cell-editor-cli-c7-acceptance.md)。G0/G1最终installed GUI同Run物理click/Pause/Resume/Stop、作者query/status/20文件纯度及原Popen退出0已核，本轮macOS限定范围完成。代码与记录按同一C7独立阶段提交交付；X1/X2/Developer ID公证/Native Pending Cancel/OIDN SDK/完整RSS未验，进入后续milestone，不据此改写C4–C6历史窗口。

- macOS 安装/打包独立 CLI 和所需 helper；从安装位置启动，不依赖源码目录。
  不顺带重新发布 GUI/Cell 产品；若兼容依赖带来必要文件，要在 CLI 清单明确记录。
- 按实际部署需求建立 Linux/Windows 构建与运行门；IPC 缺失单独报告，不改成未经设计的 TCP。
- 在 CLI 自身按能力组织 feature，记录默认作者模式与可选运行/渲染依赖。独立 package
  不承诺立即消除 `cell_editor` 兼容依赖；共享库瘦身不作为本项目无限扩展项。
- 更新帮助、自动化文档、README、能力矩阵、协议机器登记与阶段证据；不写未实现命令示例为现状。
- 对首版承诺范围执行 GUI/attach/headless 全链路验收，并记录未实现的 profile/平台。

## 10. 验证与生成物约定

文档门禁使用 `python3 scripts/check_docs.py` 与 `git diff --check`，实际结果记入实施记录。
实现先读锁文件/工具链并运行环境检查，遵守[验证矩阵](validation-matrix.md)。
验证命令示意，新增命令与 feature 名须以实际 manifest 为准：

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo test --locked -p cell_editor_cli --all-targets
cargo test --locked -p cell_project --features memory-first-authoring
git diff --check
```

`cell_editor_cli` 的 C1 正在实现，上述命令的实际结果以实施记录为准。C1 必须增加真实 binary 的
退出码/stdio/参数边界测试；C3/C4 使用真正独立进程验证租约、保存重开与断连保活。

按阶段选择调用方，不将“只开发 CLI”变成每次都重跑全仓：

| 涉及的代码 | 增加的门禁 |
| --- | --- |
| CLI 自身解析/输出/backend | CLI 测试和真实命令；已有 Bridge 对照 |
| 最小 Editor/Project 接口 | 对应 `cell_editor --lib` / Project 用例；GUI 实际闭环；共享修改补 wasm 检查 |
| 发布工厂接入 | `cell_publish`、`cell_release`、实际保存根/发布与文件交付回归 |
| 作者运行工厂接入 | `cell_player --features hosts`、原 Editor 调用方及独立 Cell 的相关回归 |
| 新跨 crate 边或默认 feature | 依赖政策/图、受影响调用方；按风险扩大到 workspace/all-targets |

Native CLI binary 不要求成为 Web 可执行程序；受影响的共享库与 GUI 保持原 wasm 兼容，
例如 `cargo check --locked -p cell_editor --target wasm32-unknown-unknown --lib`。
涉及 feature 分支时补 Project feature-off/PublishedOnly 的相应检查，不能假定另一次 app
构建启用的 feature 会自动作用于单独的 Project 测试命令。
一次通过后不无理由扩大或重复测试；环境阻塞保留原错误并完成其它门禁。

| 证据 | 必须独立报告 |
| --- | --- |
| 编译 | Native、wasm、feature/package 选择与源码身份 |
| 测试 | 用例范围、结果、失败与未验证项 |
| 实际运行 | GUI、连接 CLI、独立 CLI、保存重开、运行 profile |
| 视觉/听觉 | GUI 实际投影、渲染图像、涉及音频时的实际效果 |
| 生成物 | binary/helper 身份、日志、请求/回执、QA 项目、输出路径 |

可控生成物统一放 `/Volumes/App/codex/Cell-editor-cli/` 下按阶段分目录，包括 build cache、
QA 项目、日志和截图。C1 使用其 `c1/` 子目录。正式文档/需要版本控制的证据遵循仓库位置；
源码改动前保留用户已有修改，不提交无关文件。

## 11. V1 到 V2 的阶段调整

| V1 内容 | V2 处理 |
| --- | --- |
| 在 cell_editor package 新增 bin，后期再拆 CLI 包 | C1 即建立独立 `app/cell_editor_cli`，兼容依赖重量单独记录 |
| 全面抽 application service 并迁移 GUI/Bridge | 收缩为 D1–D5 最小共享接入；只开发 CLI，保留既有产品所有者 |
| C3 可能需要新增保存根 reader | reader 已有；剩余为受权 DTO/分页，不能外露完整 Catalog |
| C5 从 app/run_release 导出运行包 | `.cellapp` 用 cell_publish::build；legacy `.cellpack` 单列资源交换 |
| C5 大体等待全部写入能力 | C5a 发布/校验和 C5c recipe 可从 C3 提前交付 |
| C6 先抽纯编译、Player 与 UI/Scene Host | 已共享；只接现有工厂/drive_frame、授权、生命周期与机器结果 |
| 新 CLI 承担发布包运行器开发 | 直接使用既有 cell 工作流，不另写 loader 或执行循环 |

C1/C2/C3/C4a/C4b/C4c/C5a/C5b/C5c/C6与C7已完成各自记录的本轮范围；未验平台/SDK等后续项按C7矩阵单列；
“已有共享基础”只减少待做工作，不替代 CLI 接线、运行与验收。
完成状态按[实施记录](cell-editor-cli-progress.md)逐项更新。
