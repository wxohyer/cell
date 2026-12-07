# 蓝图函数库 M6 实施方案

> 日期：2026-10-15。基线 `39fff1666dc8cd613632e152ae2abcb89384308d`。
> 用户已要求五类全部推进、逐版验收，并已批准本方案“按方案实施，从 M6A 开始”。
> 2026-10-16 早期阶段快照（以下历史状态保留）：M6A 的 compute Task 显式捕获切片已实现并通过双端验收；
> [M6B1 受控诊断 Task](blueprint-function-library-m6b1-plan.md)已完成双端验收，见
> [本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-diagnostic-task-2026-10-16/README.md)。
> [M6B2a 真实 UI 对象绑定](blueprint-function-library-m6b2-plan.md)已完成双端实际验收，见[证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-value-2026-10-16/README.md)，
> B2b Scene Animator 已完成双端实际验收与保存冷重开；B2c 已完成本版双端功能运行/保存冷开，
> Web作者证据限制与Native未知同正文事务单列；M6C–M6E 继续中心验收，M6整体未完成。
> 总设计见[统一设计](../architecture/blueprint-function-library-design.md)，历史验收见
> [阶段进展](blueprint-function-library-progress.md)。本方案涉及运行语义与格式，先审查再实施。

## 2026-10-17 本轮交付范围

本轮按版本接入D4同步声明错误、D5受控调试与E4显式实例选择；早期快照不再表示当前阻塞状态。
[D4证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-business-d4-2026-10-17/README.md)记录独立错误profile、Capture、
作者与双端必要流程；[D5证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-debug-budget-d5-2026-10-17/README.md)记录原driver epoch、
暂停/规范四步/Continue/Stop及保存冷开，原来源与失败分别保留。
[E4证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-reuse-e4-2026-10-17/README.md)本轮Native两模式六Button/保存冷开与Webr11v1首Fresh/qualified七0、Save冷开/重授/撤权已完成，
共享Console v2双端无作者页Output选择/Copy及唯一mount0均已验；原Webr10两轮Fresh拒绝、Qualified七0仍各保原产品。
默认Fresh，显式资格单槽不改权威。Native保持2ms，Web本轮调整为4ms共享advance，
8192/poll256/epoch/首次工作一次锚定保持，不是每Function续期或性能优化，无ABI/作品迁移。

原D4 Web冷首与保存冷开首Run均有软2ms Timeout，有限独立后继Run成功不能改称冷首通过；
这属于原2ms政策历史范围，不能以E4新的Web4ms政策重标为通过。系统Timeout不可捕获为Business，
仍不承诺零超时、硬实时或性能收益。
本段只陈述本轮已核实阶段，未把路线图其它能力或未来优化宣成完成；历史设计与原验收记录继续保留。

## 2026-10-18 收尾分版

D4 `1ecf815b`、D5 `e562ff4c`、E4 `0ef01e41` 已独立提交；合并基线为
`15e7ad2cd666d35cd9ed36d51cf90c974a803bdb`。后续按本方案已有尾项拆分，不扩大 Host、值类型或实例资格：

- **E5a 合并产品作用域验收**：原合并 A 的按钮结果保留原产品范围；修后 Native/Web 产品
  各完成最小 mount0/Stop、项目 A→B 未授权拒绝/精确授权、保存冷开/重授及 Output 选择/复制。
  原 E4 撤权实际与 E2/E3 取消/接纳回归按原来源引用，不新增重复窗口项，按真实覆盖补接缝。
  本版已完成：已发布初始正文预检、Native 原Open回执/Recent准入与正式Clipboard请求接缝修补，
  18项相关回归按原来源分列，双端作用域/保存冷开/Copy实际通过，见[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-merged-scope-e5a-2026-10-18/README.md)。
  Native 两次初wait退役窗口错误保留，同原operation后继completed/pendingfalse，未重发Open。E5a已独立提交`5693864b`。
- **E5b 成本比较与回退判定**：固定同发布、同输入和独立 oracle，对照 Fresh/qualified 的
  实例构造、调用及 VM advance 成本。原 Debug 功能样本和 Web 4ms 政策调整不能作收益证据；
  本版新Native/真实Chrome各十二行与严格pair已通过，保原2/4ms、8192/poll256和完整身份/累计账本。
  每模式warmup1+正式5，Fresh创建6对Qualified创建1/复用5；Native复用VM advance尾部更差，
  不称Release或稳定全产品收益。保持Fresh默认/Qualified显式，见[E5b证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-cost-e5b-2026-10-18/README.md)。

合并提交说明中的 Native 测试构建、105 项相关 Rust 回归、15 项打包测试和 wasm32 检查
保留为合并时报告，本轮未重跑；它们不替代当前合并产品的实际窗口验收。
Native 2ms/Web 4ms 共享 advance、8192/poll256、首次工作一次锚定和默认 Fresh 均保持。

## 1 本次范围与立项基线

M0–M5 的结果继续有效；M6 包含五类新增能力，不能用旧测试或 M5 性能记录替代。
M6 全部子阶段及对应 App/作者/平台门完成后，才能关闭整个函数库路线图。
下表保留立项时的实现边界；后继结果见[阶段进展](blueprint-function-library-progress.md)。

| 类别 | 当前事实 | M6 需要补齐 |
| --- | --- | --- |
| 可捕获错误 | 已有有界、带类别/字段/精确来源的 LibraryCallError；运行失败仍终止当前调用链 | 显式捕获声明业务错误、分支与输出可用性、正式作者配置和调试 |
| 额外 Host | 内置 SDK 有受作用域绑定的标量 Query/Effect；外部三 profile 均禁止业务 Host | 有限日志/进度，以及带真实对象身份的受控查询/写入；两端权限与生命周期一致 |
| Native 进程隔离 | Wasmtime 在应用进程内后台执行，fuel/epoch、队列和内存账本已存在 | 子进程执行、监督/退出确认、协议预算、崩溃及超额处置，应用继续可用 |
| 同步 WASM Function | 外部函数合同、SDK、封包和 App 均只接受 compute Task | 真正的同步求值合同与有界执行，不将异步 Task 改名 |
| 实例优化 | 已有不可变 Module 缓存；Native 每调用新 Store/实例，Web 每调用新 Worker/实例 | 可验证的复用资格、完整状态恢复、权限/预算清理及有效性能收益 |

基线直接证据：

- `blueprint_definition/src/function_library/validation.rs` 的 WASM 校验仅接受 host-free compute Task。
- `blueprint_function_wasm/src/section.rs` 重验 Task、Invocation state 和空 capabilities。
- `blueprint/src/library.rs` 定义错误类别、声明业务码核验及真实来源归属。
- `runtime/src/host.rs` 提供原 HostDispatcher、调用作用域和 LibraryHostPolicy。
- `blueprint_function_wasm/src/native.rs` 每调用创建 Store/Instance；buffer 共用原执行队列。
- `blueprint_function_wasm/web/runner.js` 使用 Promise/Worker 与外部取消/截止监督；
  `worker.js` 内部同步调用 WASM 不代表编辑器支持同步 Function。

## 2 实施次序与每版出口

### M6A 可捕获业务错误

第一版限定 compute Task 的显式尝试调用。普通调用继续沿现有失败语义，用户明确选择
“尝试调用”后才出现成功/业务失败分支和有界错误数据。捕获范围只包括当前完整契约
声明、经宿主核验的 Business；Permission、Trap、Budget、Timeout、Cancelled、Output、
Protocol 等仍走原受控失败路径，不允许 guest 自报类别绕过宿主裁决。
必须先执行现有 `LibraryCallError::attributed` 的声明 code/field 核验，再裁决捕获；
未声明错误依旧降为 Protocol。捕获的诊断数据与终态 `library_error` 分开，防止后续
无关失败误带旧的业务错误来源。继续保留现有 `retryable` 字段的准入限制，不启用自动重试。

成功只产生完整成功输出；失败分支只提供错误 code/message/field 和真实调用点。
错误路径不能读取成功输出或残留上次成功值。运行中暂停、FIFO 背压、Stop/Owner 退休、
撤销授权和迟到完成仍复用原 ticket/permit，禁止第二次执行或重复恢复。
每次调用开始时退休该节点上一轮成功/错误结果；本轮只发布对应分支的数据，不能让
旧 `effects` 或求值 cache 为另一分支提供值。

拟定作者映射为 LibraryCall 上的显式 `error_mode`：`propagate` 为当前行为，
`capture_business` 仅对已声明业务错误的 compute Task 合法。缺省读为 propagate、
默认写出省略该字段，以保留现有普通调用的规范字节；仍严格拒绝未知值和多余字段。
尝试调用保留原成功分支 `completed` 的 key/身份及数据端口，增加宿主定义的失败执行口，以及 code/message/field
文本输出（无字段时 field 为空）。这些附加口属于调用模式，不伪装成外部 CallableSpec
新增输出；稳定身份采用独立保留角色派生，并验证不存在身份冲突。

成功边必须支配成功数据的所有执行消费位置，失败边同理；检查包含传递的纯数据依赖
及每个入口，仅从相应分支可达不足以授予读取资格。首版拒绝合流后直接读取分支专属
输出，不隐含新增 Result/phi 合并能力。GUI 切换模式会显示新增/移除连线
的正式 Diff；移除仍有失败连线的模式不能静默丢线。

子版顺序：运行协议与编译检查 → 正式 Command/Inspector/稳定 pin 身份 → Native/Web
真实业务失败、成功及取消竞争 → 保存新进程/新页面重开及调试定位。之后再让捕获机制
覆盖同步 Function；Function 的数据结果表达须与 M6D 一并冻结，不能给 Pure 数据节点
暗加一个异步等待或隐式执行分支。

### M6B 额外 Host

先开放有界日志和进度，再接实际绑定对象的读写。日志/进度作为诊断或观测，不改作品，
有次数、单条/累计字节、队列和更新频率上限；停止、取消或对象退休后拒绝迟到消息。

对象能力先贯通两个正式用例：读取 UI 控件的公开属性、修改已授权 UI/Scene 运行实例
的标量属性。使用原 Runtime 对象句柄和完整 Run/Owner/generation，不用字符串、整数
或蓝图 Self 充当 UiWidget。读依赖进入原 epoch 失效闭包，写入先检查授权、输入和预算，
结构/生命周期效果继续经过原安全点；不直接获得 Widget 或 ProjectSession。

外部 guest 的 Host 使用有限请求/响应与调用方作用域。执行授权与具体 Host 能力授权
分别核对，导入和目录浏览均不授予权限。Native 子进程与 Web Worker 都不能持有宿主对象
地址；查询/写入由应用中的正式 Host 解析和裁决。额外文件、网络、时间、随机和任意
宿主 API 不在这两个受控用例内。

子版顺序：诊断/进度 → 可信内置 Runtime 绑定值与授权 → UI 公开属性查询 → UI/Scene
标量效果和 epoch/安全点 → 双端实际作品、撤销授权、退休与保存重开。外部 WASM 的
业务 Host 在 M6C 的协议与执行边界完成后单独接入，不以仅内置 Context 可用关闭整个 M6B。

### M6C Native 独立进程

把 guest 校验后的执行放到专用子进程，App 保留 Project、授权、RunSession、唯一
调度与完成门。子进程不拥有作品写入入口，不能自报授权；原精确包/模块身份、输入、
输出、Host 请求、取消和退出回执使用有界协议，所有字节和队列在分配前核算。

监督者处理启动失败、编译/执行超时、异常退出、协议错误、取消和过量资源；子进程实际
退出前不归还输入/执行信用。杀死或退出一个客体不能终止编辑器或重复运行算法。
进程退出与 IPC 故障不伪装成声明业务错误。Native 发行包包含专用执行程序；不依赖
用户机器上的 Cargo、Rust 工具链或另一份 checkout。

进程分离、操作系统访问约束和资源限制分别记录证据。平台可实施的 CPU/内存/子进程
限制需先通过探针确认；RSS 采样后终止不写成硬内存上限，单独子进程也不写成已经
获得完整 OS 安全沙箱。若需要新增依赖，只新增冻结版本并说明原因，不顺带升级。

子版顺序：协议与假故障驱动 → 真实三 profile 子进程 → Host 请求桥 → 监督/资源门
和崩溃故障 → 实际 Native 应用分发、清洁环境运行。Web 保持其 Worker 隔离和独立监督，
不宣称浏览器提供与 Native 相同的 OS 进程控制 API。

### M6D 真正同步的 WASM Function

先做 host-free、输入确定性的 compute Function；不将现有 Task 改合同或自动移除执行口。
SDK/静态合同、profile、目录、编译、运行与发布器必须同时识别新能力。初始边界明确
拒绝等待、Host 业务访问和跨调用状态；支持的值类型及预算由这一阶段的合同列出。

Native 的后台等待、Web Promise、主线程等待 Worker 均不能冒充同步 Function。
拟先验证“预编译准备 + 全指令路径可计费的执行”方案，检查循环、递归、间接调用、
bulk memory、增长、初始化及输出拷贝。真正执行前完成静态闭包和预算预检；单次与
累计调用成本都进入 VM 求值预算，Pure Function 与父节点缓存继续满足原语义。

若采用受控派生模块，原始发布 digest 始终锁原包；派生编译缓存还绑定完整变换版本/
策略/预算，严格校验改写后的结构与计费覆盖，不修改用户包冒充原摘要。若探针不能
证明双端有界，保留拒绝并提交明确的执行位置方案评审，不能以完成 Native 代替 Web。

子版顺序：独立双端可终止探针与预算证明 → SDK/静态 profile/真实 guest → VM 同步
与缓存/错误 → App、正式作者和发布 → 双端实际运行、恶意模块及保存重开。
探针必须隔离运行并由外部监督者处理故障；不会把未证明有界的客体放进编辑器主线程。

### M6E 实例优化

在 M6C/D 的边界明确后实施，先测实例化/Worker 成本，再开放严格限定的可复用 profile。
旧 ABI 的一次调用 arena、已增长的内存、隐藏 mutable globals/table、Host 闭包和输出
所有权都不能凭 guest 的 `reset` 返回成功就视为清理完成。

复用资格由宿主静态核验，列举并恢复线性内存、mutable globals、table、分配器/ABI 状态、
fuel/截止、输入输出 transport、错误和诊断、Run/Owner/授权/类型来源及信用。
无法恢复初始形状、发生 trap/取消/协议错误或退出状态未知的实例直接淘汰。
不将用户状态保存在池中，也不把复用变成持久状态或跨运行结果缓存。

子版顺序：成本基线 → 新 ABI/静态资格及敌对残留测试 → Native 实例池 → Web Worker/
实例池 → 跨项目/撤销授权/取消竞争与真实性能比较。无收益或资格不满足时沿原新实例
路径执行，保留开关和可独立回退提交；不能用仅复用 Module 的既有缓存冒充这一阶段。

## 3 格式与现有作品的映射

| 对象 | 现状到目标的映射 | 实施要求 |
| --- | --- | --- |
| 既有 LibraryCall | 普通调用保持原语义；显式尝试调用新增捕获配置与稳定错误分支身份 | 原节点/引脚身份不改，选择新模式一次 Command；新增连线变化可审查及 Undo |
| CallableSpec/ExactRef | 既有 Task 的类型、端口、摘要不变；同步/Host 函数作为不同合同和精确发布 | 不按同名替换，不自动重绑；改变合同须正式升级计划 |
| Blueprint/UI/Scene/Prefab/片段 | 捕获配置、端口和引用贯穿所有内嵌作者信封与 identity map | 同一 Adapter/codec/语义 Diff；保存、粘贴、Undo、恢复及重开一起验证 |
| 包/profile/Wire/raw | 既有三 profile 不默默扩大 imports/能力；新增执行形态显式标识 | 严格 Schema、raw/static、SDK、封包与发布器同源更新；不另建平行描述权威 |
| 执行授权 | 仍绑定当前 Session/项目/精确包；Host 再取具体能力交集 | 不持久化、不随发行转移、子进程/Worker 不自行授予 |
| 缓存/池 | 由原模块摘要扩展为绑定实际执行策略的完整键 | 旧条目不能在新策略下误复用；不存作品或跨调用业务状态 |

继续遵守当前统一格式版本 1 政策。每个格式切片先列实际字段、严格解析规则、预算、
摘要/身份影响及机器登记，再改 codec；不靠宽松反序列化或未评审的历史迁移兜底。
涉及既有作品的新增字段接纳规则须在该切片明确，不能假设“默认值”已解决所有兼容性。

## 4 每一版必须提供的证据

1. 实际实现文件和所有权、准确源码基线、锁定工具链/依赖及数据格式影响。
2. 有意义的正负回归、权限/身份/来源、预算、取消/迟到/重复/背压及错误分类。
3. 共享变更的 wasm 检查和真实 Chrome 执行；Native 独立执行，不能只看编译。
4. 作者能力的 GUI/无窗口同路径、Draft 取消零修改、一次确认、完整 Diff/Undo/Redo、
   保存及新 Native 进程/新 Web 页面重开；实际值及稳定身份分别核对。
5. 本版 App 实际运行和可见结果；自动化、运行、视觉与生成物单独报告。
6. 文档、格式登记、依赖边、fmt、相关测试和 diff 检查；通过后独立中文提交，再进下一版。

本机生成物统一位于 `/Volumes/App/codex/cell/blueprint-function-library/m6/` 的子阶段目录；
精选证据继续沿仓库现有 `docs/evidence/` 约定。M0–M5 的历史原件和正式交付物保持可复验。

## 5 风险与设计门

最大风险依次是：同步客体对 UI 的阻塞与计费完整性、Host 权限和对象生命周期、可捕获
错误对数据可用性/缓存/调试的影响、进程退出与实际信用回收，以及实例复用中的残留状态。
因此先冻结 M6A 的错误分支与作者映射，再逐项完成 Host/隔离/同步/池；不一次混改所有层。

依赖顺序具体为：M6A → M6B 的诊断及可信内置绑定切片 → M6C → M6B 的外部业务 Host
切片 → M6D（含同步调用捕获）→ M6E。每个箭头前的切片均独立测试、实际运行、文档与
提交；不要求把 M6B 的外部 IPC 做完后才开始其依赖的 M6C。

本页尚未批准依赖引擎替换、整个 Blueprint VM 移到 Worker、任意文件/网络能力、跨调用
持久状态或宽松格式迁移。若独立探针要求这些重大变化，先给出证据与替代设计，不暗中扩展。

用户已按仓库重大架构规则确认五类范围及本方案。M6A compute Task显式捕获、M6B1诊断及M6B2a可信UiWidget已验收；M6B2b Scene Animator已完成分层回归和Native/Web v3实际运行、保存冷重开。

B2a、B2b保持各自已完成的双端范围。B2c公开UI Number实现、分层机器门及Native/Bridge/Web
v1构建已通过，Native实际作者、正负运行与首次冷重开已留证；Web已正式导入、正向42.5/0
及两项撤权诊断实际留图，Save/reload选择确切项目冷开并新Run42.5/0，本版双端功能运行与
保存冷开通过。Web同选/UndoRedo未做且无完整作者Query，Native另有未知同正文事务保留不归因。
早期阶段快照：当时M6C–M6E组合候选并行交付、中心验收推进且M6开放。后继各版结果已追加到阶段进展；当前批准范围的收口结论见下表，历史原件不倒写。


## 2026-10-18 批准范围收口矩阵

M6五类已按批准的受限切片完成实现与逐版验证；E5a已独立提交`5693864b`，E5b同包App成本
与回退判定本次独立交付。以下“完成”只指已批准范围，不抹除原失败或未测部分，不开放新类型、
任意Host、旧内存ABI复用或完整OS沙箱，也不追加新的开发阶段。

| 类别 | 已交付边界与证据 | 保留限制 |
| --- | --- | --- |
| A 可捕获错误 | [compute Task显式捕获](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m6a-2026-10-15/README.md)，以及[D4同步业务错误](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-business-d4-2026-10-17/README.md) | trap、Timeout、权限、取消不能捕获为Business；原冷首拒绝保留 |
| B 额外Host | [诊断Task](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-diagnostic-task-2026-10-16/README.md)、[UI值](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-value-2026-10-16/README.md)、[Scene Animator](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-scene-animator-2026-10-16/README.md)、[公开UI Number](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-public-number-2026-10-17/README.md)，以及C3各外部窄Host | 不开放任意文件/网络；B2c Web同选/UndoRedo未做、无完整作者Query；Native未知同正文事务保原件 |
| C Native进程 | C1/C2协议与父监督、C3正式Task组合、[C4资源策略](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-resource-policy-c4-2026-10-17/README.md)及[E5a作用域](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-merged-scope-e5a-2026-10-18/README.md) | 按原reap/信用边界，不称完整OS沙箱；父RLIMIT/失败71等未测范围保留 |
| D 同步Function | [D3 Number](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-number-d3-2026-10-17/README.md)、[D4错误](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-business-d4-2026-10-17/README.md)、[D5调试](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-debug-budget-d5-2026-10-17/README.md) | 无状态受限Number ABI，非任意值/Host函数；原VM软时限不保证硬实时或零Timeout |
| E 实例优化 | E1成本工具、E2/E3资格与双端单槽、[E4 App](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-reuse-e4-2026-10-17/README.md)、[E5b实际App成本](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-cost-e5b-2026-10-18/README.md) | Fresh默认、Qualified显式；五样本不证Release/稳定端到端收益，Native VM尾部更差；旧memory ABI仍不合格 |

各阶段组件、GUI、保存冷开和来源分别见[阶段进展](blueprint-function-library-progress.md)，不将重叠
专项相加为新全App测试，也不以Native补填Web完整Query。后继E5a修补不在原cost tick/只读Web准备路径，
E5b样本仍沿原NativeABB/Webr02身份，未改挂或重复测量。最终文档/差异门由提交前收据记录。
