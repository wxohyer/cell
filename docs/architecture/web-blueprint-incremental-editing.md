# Web 蓝图局部编辑与提交响应方案

> 格式代际说明（2026-10-04）：本文保留当时设计与数字；其中旧格式兼容、epoch 屏障和迁移方案已被[当前格式基线](format-baseline.md)取代，不是当前可调用 API。

日期：2026-09-22。状态：**首版局部改造实施中；后续阶段仍为提案**。

2026-09-23 开始首版编码：已为位置修改增加领域直接 Diff 和 Applied 回执展示路径，
并限定 Web IndexedDB 目录查询的键范围。以下第 2 节记录原始基线；当前实现状态以源码和
[属性提交响应](../../app/cell_editor/docs/blueprint-property-latency.md)为准。Worker、类型化
Project 作者根及增量持久格式尚未实施。
首版展示投影仍复制完整 `BlueprintEditor`，新 Arc 会使当前绘制/命中缓存整体失效；
正式 Project 发布仍执行完整状态与文档编码。因此这版解决了正常移动的重复回读和一部分全图
语义计算，还没有完成本方案要求的完整局部编辑与局部视图安装。

源码基线：`main@7cebd4959d691638325cdd94f7c1253e9a81c9ee`，开始审查时工作区干净。
用户报告 Web 移动一个蓝图节点，提交、回读和回显合计约 2–3 秒，连续操作卡顿。
本次确认了全量处理的实际调用链；尚未取得对应部署版本、工程和浏览器性能记录，
**不把下面的源码证据表述为已复现 2–3 秒或已测得各阶段占比**。

## 1. 决策摘要

问题不只在绘制：**局部编辑被放大为全图语义处理、全项目状态处理、串行存储往返、
完整作者回读和全图投影交接；这些同步计算在 Web 仍占用页面线程。**

采用一条正式路径：

> ProjectSession 托管的已验证作者状态 → 局部可逆变更 → 有界发布 → 可信提交回执 → 局部视图安装。

正常本地节点移动不再回读整份作者文档，不重建无关 Browser 数据，不因为更换全图 Arc
而丢弃全部几何缓存。Web 的唯一写 Session 放入专属 Worker；页面只拥有 Draft 与只读呈现投影。
Worker 用于隔离主线程，局部算法用于降低总成本，两者都需要。

继续使用现有 Input、Project Command、Domain Adapter、Project Session、Storage Port，
不另建 GUI 作者正文、独立历史或第二套保存服务。
遵守[输入与作品权威契约](editor-interaction-command-contract.md)。
此前 Label 字号结果只是一个领域切片，不能证明 Blueprint 或 Web 已得到同样优化：
见[实测及限制](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/property-font-correction-results-2026-09-19.md)。

## 2. 当前链路与已证实问题

当前链路可概括为：

```text
拖动 Draft → 松手提交
  → Project prepare（全图解码、全语义投影/双向 Diff、完整编码、项目校验）
  → Project apply（全项目候选、持久状态检查、对象/日志/Head 发布）
  → Applied 已完成
  → read_blueprint_delivery（整份作者读取/解码、Explorer/Browser 投影）
  → Edited 到达界面、解除 pending、安装新 Arc、重建失效几何
  → 后续拖动意图才能成为下一条正式 Command
```

### 2.1 修改坐标也经过全图语义加工

`blueprint_editor/src/project_adapter.rs:210–238` 每次完整 decode，构造 before/after 语义快照，
完整 encode，并计算两个方向的 `diff_complete_snapshots`。
`blueprint_editor/src/semantics.rs:564–575` 为确认一个目标存在及其操作权限，分别调用一次 `all_nodes()`。
其中 Pin 投影逐个扫描连接，连接目标又用线性节点查找（`:476–504`、`blueprint_editor/src/model.rs:832`）。
因此有边图的部分成本可达到 `P×E + E×N`，并不只是线性的 JSON 长度。
Project 随后 `validate_document` 又完整 decode（`project/src/transaction.rs:67`）。

应准确区分：运行图 compile 属于 `validate_commit` 保存路径，
没有证据表明普通拖动每次都会运行编译（`blueprint_editor/src/project_adapter.rs:373`）。

### 2.2 提交成本受到整个项目和历史积累影响

|证据|当前工作|影响|
|---|---|---|
|`project/src/history.rs:742,765`|prepare/apply 各序列化完整 Project 状态求摘要|与其他工作副本字节量耦合|
|`project/src/history.rs:1263`|完整候选状态 clone、验证|局部坐标变化仍复制项目状态|
|`project/src/staging.rs:412–439`|重新载入并比较持久 Catalog/Session，再生成新 Catalog/Session|完整状态往返|
|`project/src/session_refs.rs:88–102`|遍历全部活动及墓碑 working copies，逐一 store_object|未改文档也进入提交成本|
|`project/src/publication.rs:941`、`storage/src/web.rs:205`|已有对象先 metadata，再读字节；Web metadata 本身也读完整值|同一未改对象可能被串行读取两次|
|`project/src/publication.rs:465–501`、`storage/src/web.rs:232–263`|查待处理发布日志；存在目录时 list 调用全库 all_keys，并读文件求长度|数据库总 key 数增长会放大编辑耗时|

日志目录不存在时可能提前返回，并非每个 ensure 都必然全库扫描；正常发布已有 Prepared
日志时会进入这个路径。每次成功编辑产生对象和归档，故应测试长期编辑后的数据库，
不能只测新项目里的少量节点。

单值 read/write 各自创建并等待 IndexedDB transaction（`storage/src/web.rs:83,134`）。
底层已经有 atomic batch，但 Publisher 的准备、复验和归档仍有多个独立往返。
普通节点移动修改的是 dirty working copy，通常不保存 Content；Hybrid 仅镜像 Content 到 OPFS，
本次不应优先把坐标提交卡顿归因于 OPFS。

### 2.3 Applied 被完整回读和展示准备挡住

`app/cell_editor/src/project_controller/blueprint_author.rs:780–797` 明确在 Applied 后等待
`read_blueprint_delivery`，之后才发 Edited。
该函数（`:345–375`）完整读取作者图，生成新 `Arc<BlueprintEditor>`，读取完整 Explorer、
构造文档 metadata 与 Browser model；当前目录模式还需要另一份目录投影。

作者读取通常从 Session 内存复制 dirty bytes，并非一律再次从 IndexedDB 下载全文；
但仍有全文复制、再次解析和校验、前后 Head 检查及关系读取（`project/src/author_read.rs:67`）。
Project Browser 已会比较投影后决定是否重建可见树，所以准确问题是**每次生成、校验、
比较整份 Browser 数据**，不应声称每次必定重建可见目录树。

### 2.4 Web 异步任务不等于后台线程

`project/src/task_host.rs:234` 使用 `spawn_local`，同一个 future 完成后才能清 pending。
同步编解码、摘要、建投影仍运行在当前线程；`await` 不会自动把这些计算移到 Worker。
锁定版本 0.4.78 的 [spawn_local 文档](https://docs.rs/wasm-bindgen-futures/0.4.78/wasm_bindgen_futures/fn.spawn_local.html)
也明确它运行于当前线程。当前 prepare/apply 的日志仅在 Native 启用，不能用其结果代替 Web 计时。

### 2.5 现有交互补偿保留，但不能当作根治

最新版已有 Draft、pending move/field/wire、静态绘制缓存，以及最多 32 条 deferred drag 意图
（`app/cell_editor/src/blueprint_pointer_intents.rs:139`）。它不是完全不接收第二次拖动，
但队首仍需等待上一条 Applied 的作者交付，并按精确本地回执解释版本前进（`:395–443`）。
每笔很慢时，队列只把等待积累起来。

新作者 Arc 又使 `blueprint_pan_cache.rs:108` 和 `blueprint_wire_hit_cache.rs:49` 的
`Arc::ptr_eq` 条件失败，全图几何/命中缓存随之重建。
静止 PanCache 已排除普通 busy/status epoch；问题是全图作者替换，不能把已修正的旧问题重复归因。

另有正确性问题应同时修正：`project/src/web_session.rs:337` 在正式 Applied 后，若
BroadcastChannel 通知失败会通过 `?` 返回错误。应保留提交成功事实，另报通知诊断，
不能让调用者误认为未提交而重试。

## 3. 目标架构

### 3.1 作者、草稿、提交状态各自明确

|状态|所有者|用途|
|---|---|---|
|已接受作者根、作品 revision、历史|唯一 ProjectSession|所有前端共享的事实来源|
|当前交互 Draft、待发意图|Input/视图交互会话|临时反馈，可取消；不是已成功作品|
|命令队列及执行状态|Project 命令协调器|排序、基线、背压、失败处理|
|局部渲染投影/命中和几何索引|编辑器|按可信回执更新，可丢弃重建|
|持久 Head、对象或未来增量日志|现有发布协议及后续受审迁移|崩溃恢复与重开|

`Applied` 继续表示项目正式提交完成，不改成“内存先成功、稍后随意保存”。
Web 当前 `durable_flush=false`；IndexedDB transaction completion 不能宣传为原生 fsync
同等断电保证，浏览器持久性范围见 [IDBTransaction](https://developer.mozilla.org/en-US/docs/Web/API/IDBTransaction)。
待提交可立即显示，但必须保留其 pending 身份；确定失败丢弃对应覆盖，未知结果先查询/恢复，
不盲重发。迟到的成功仍应用到原项目/文档，不能覆盖切换后的文档。

### 3.2 正常成功走回执，不回读

优先复用 `ProjectCommandResult`、`ProjectChange::Semantic` 和已有作者前后版本字段，
按受支持字段解析成类型化位置补丁；不先引入平行 Diff 协议。
回执必须覆盖 command ID、Project/Asset、项目前后版本、作者前后版本、完整节点身份、
位置 before/after、dirty/history 摘要和正式处理器确定的影响范围。

仅接收 Applied 且与预期 command ID 对应的本地回执；前值须匹配当前投影节点，完整 Diff 的
每项变化必须被消费或证明与该投影无关，不能挑出位置字段而忽略未知变化。
处理时先验证所有目标及完整基线，再原子安装整批补丁。版本检查同时包括项目版本与
命令顺序，避免 Undo 后作者版本复用误投旧回执。重复回执只消费一次；缺口、未知字段、
外部变化、初次打开和恢复才走完整 Snapshot。

移动节点只更新节点几何及入/出邻接边；更新 dirty/history/status，不生成 Explorer 全模型。
Browser 创建/删除/重命名资源时才接收相应目录变化；节点位置不是资源目录变化。
GPU 仍可正常整帧绘制，要求避免的是无关 CPU 几何、模型、命中索引的重建。

### 3.3 正式位置修改与 K 个目标成比例

Session 首次加载时完整验证作者根，领域维护 NodeId/PinId 索引、入/出边邻接索引。
节点存储按稳定 ID 分块/结构共享，候选只复制修改块；不能把整个 `Vec<Node>` clone 换一个名字。
位置操作直接生成每个真实改变节点的 `blueprint.position_x/y` 正反 Diff，无需全快照比较。

保留完整身份、权限、项目/作者基线、有限坐标、预算和批量全部验证后原子安装。
位置不改变 Pin、边、运行值和资源引用；其“不影响关系”来自可信处理器和不可变已验证根的证明，
不是 GUI 传入一个免检标记。关系证书必须覆盖 saved/dirty 根、反向 owner、主体/权限、
Adapter 代次与依赖读集；证据不足回退完整验证，不重启此前撤下的不完整证书。

纯值、enabled、动态参数数量、资源引用必须分级：它们分别可能改变运行值、运行拓扑、Pin/边或
资源关系。不能把全部 `property_set` 一概当成无结构变化。

`ProjectDomainApplyResult` 当前强制返回完整 `Vec<u8>`。初期专用位置路径可保留完整编码作为
兼容开销，但最终要增加 Session 托管的验证根/局部候选能力，把全文编码移到明确的物化边界。
Blueprint/UI/Scene 分别实现领域类型，共享项目事务、版本、历史与回执，不依赖 GUI 类型。

### 3.4 Web 唯一 Session 迁入 Worker

页面负责输入、Draft 和渲染；专属 Project Worker 持有唯一作者 Session、正式 Command、
领域 Adapter、IndexedDB 协调和恢复。主线程与 Worker 传递小型 Command/Receipt/Query DTO；
大快照只在打开/恢复时传输，不能每次 postMessage 整份项目。
不要求 SharedArrayBuffer，也不建立两个可写 Session；跨 Tab 单写租约继续有效。

当前 Session 的 Rc/future 不能直接跨 Worker 发送；要把 Session 初始化迁到 Worker。
`WebStorage::open`、OPFS 和 Web Locks 目前依赖 `window()`，需通过窄 Web Host Adapter
支持 WorkerGlobalScope。查询同步投影接口也要明确：页面保留授权的版本化只读摘要，
新查询经消息返回，正式命令仍在 Session 重新授权。Worker 不读取 Widget，不访问 DOM。
能力与限制见 [Web Workers 文档](https://developer.mozilla.org/en-US/docs/Web/API/Web_Workers_API/Using_web_workers)。

Worker 化不解决全量算法、队列积压或跨线程复制，必须与前述变化一起验收。

### 3.5 先收敛现有发布，再决定增量持久格式

先做无格式迁移的优化：

1. 用 IndexedDB key-range/前缀游标列举目标目录，禁止普通编辑枚举全库 keys。
2. metadata 不为取长度读取大 payload；按实际预算引入轻量元数据或批量读入口。
3. 以已验证发布根、不可变对象身份及完整读集复用未变文档，只有变化文档进入新 CAS 发布。
   不能直接删掉外改/CAS/恢复验证；状态 mutation、权限/Adapter 变更必须使对应证明失效。
4. 合并有界独立读写。评审在窄 Storage 层增加“期望值检查＋原子批处理”能力，
   旧 Head 条件检查与新 Head 发布在同一 IDB 事务内；领域规则仍留在 Project。
   所有同步验证/序列化先完成，再安排 IDB 请求，不能跨任意 await 维持活动事务。
5. 只有具备恢复与引用保留保障的归档、镜像修复和垃圾回收才能移出前台关键路径。
   未结算事务恢复保持正确，不能以“只在启动查日志”替代提交前必要保护。

若目标仍受全文物化限制，再实施**新协议**：小型已提交 Delta/历史记录和权威 generation
在一次原子事务中发布，完整文档/检查点按明确阈值物化。Checkpoint 完整校验并切换根后
才能回收旧记录；保存/导出消费指定已提交根。不能“重启旧 Delta Journal 开关”，
该实验入口目前刻意返回 Unsupported。

迁移要求单独 ADR：格式 epoch、旧写入者屏障、保留旧根/备份、最终版本与完整操作元数据、
确定性恢复、命令结果查询及去重范围、Undo 逆序、配额失败、断链/坏记录、通知失败、
部分检查点与 Worker/Tab 退出。新格式的唯一作者权威仍属于 Project，不新增旁路日志事实源。

### 3.6 串行写入不等于冻结交互

保留单一作者提交序列，同时允许导航、选择和下一次 Draft。复用当前 deferred intention 的
精确本地回执前驱检查，待上一笔结果安装后才生成有真实基线的下一条正式命令。
不在 GUI 静默替换为最新 revision，不把待提交位置当已确认作者状态。

队列有界并显示明确背压；权限/目标/非本地版本变化拒绝未发意图，已经成功的命令必须消费。
同一手势的 Update 可以合并；已经确认的独立手势默认保留各自命令和 Undo，
不能扩大队列或偷偷合并历史来掩盖吞吐不足。缩略图与展示回读不得持有全局作品编辑门禁。

## 4. 分阶段实施与停止条件

|阶段|独立交付|必须证明|
|---|---|---|
|0：Web 真基线|固定部署 SHA、Release/Profile、工程副本、命令关联计时及存储计数|2–3 秒分段可复现；主线程阻塞、IO 等待、UI gate 等待分别计|
|1：局部交付闭环|现有结果直接消费位置 Diff；保留节点/邻接边缓存；取消正常回读与 Browser 全投影；保留 Applied 通知失败事实|一次拖动一次命令/Undo；正常路径全文回读 0；无关 Browser 模型生成 0；无回跳与错投|
|2：领域与项目局部候选|直接目标校验、稳定索引、可逆位置 Delta、结构共享；完整编码开销单列|修改 1 节点不全图 snapshot/diff，不复制无关文档；输出与原完整路径差分等价|
|3：Web 平台执行与 IO|唯一 Session Worker；前缀查询/批量IO/未变对象复用；缩小非写任务门禁|命令不产生页面 CPU 长任务；全库枚举 0、无关草稿正文读写 0；仍随项目规模增长的元数据/全文物化开销单列|
|4：必要时迁移持久协议|新增量发布与检查点 ADR、迁移和故障注入；再扩展其他属性/编辑器|已承诺成功的操作在重开后存在；未知结果可查询；不靠降低一致性达标|

1 与 3 的前缀查询可以独立推进；Worker 的隔离与 2 的局部算法也可并行。
阶段 1 完成不能宣布完整亚毫秒，阶段 3 完成不能宣布全文物化消失。
现有 Session Record 仍含全部草稿引用，Catalog 也仍全量编码；总元数据写入量与项目规模解耦
属于阶段 4，不能用“不读未变正文”代替这一目标。
每阶段提交可独立解释/回退，用同工程和同探针对照，再决定下一阶段投入。

## 5. 验收指标与回归矩阵

以下为设计目标，**不是本次已经测得的结果**：

|指标|目标/验收方式|
|---|---|
|暖态单节点局部作者计算|P95 < 1 ms；包含实际授权/基线/候选，持久等待单列|
|Applied 到局部视图安装|P95 < 2 ms；不包含为了绕过此计时而前移的全图复制|
|连续拖动视觉反馈|保持正常帧预算，60 Hz 下约 16.7 ms；命令造成的主线程 >50 ms 长任务为 0|
|正式 Web 提交墙钟|阶段 0 后固定硬件/浏览器/工程 SLO，先争取暖态 P95 <100 ms；不承诺耐久 IO 亚毫秒|
|吞吐|连续 30 次拖动记录确认数、Applied/Rejected/Unknown/待发数、最长队列与排空时间；不能持续积压|
|算法计数|正常移动全文回读 0、Browser 全模型生成 0、全库枚举 0、无关文档正文读写 0；全量元数据及全文编码在迁移前单列，最终热路径 0|

同一 command ID 记录：pointer-up、入队/出队、prepare CPU、IDB 请求数/事务数/读写字节、
apply/正式提交、回执收到/消费、局部安装、首个对应渲染帧、下一操作可提交时间。
用 Performance marks、帧间隔及可用的 Long Task 观测；跨 Worker 的时钟按 timeOrigin
对齐或报告各端局部区间，不能直接混加不同时间原点。RAF/CPU 提交不冒充显示器真实上屏。

矩阵独立变化：1/200/1000/4096 节点、稀疏/密集连接；新库/100/10000 次历史积累；
0/10/100 份无关草稿及大资源；单节点/多选、重复移动同一节点、交替两个节点。
区分冷开与暖态、Release 与 Debug、Native 与 Web、主线程计算与存储等待。
用足够样本报告 P50/P95；P99 需要相应样本量，少量详细探针只定位，不混入正常分布。

正确性必须覆盖 GUI/无窗口同一 Command、Draft 不改作品、一次确认一次事务、取消、
Undo/Redo、保存重开、跨文档迟到回执、乱序/重复/丢回执、权限变化、两 Tab 租约、
配额/存储错误、通知失败、Worker/Tab 终止及检查点故障。保留 saved/dirty 双根和
未改 owner 关系回归；故障或未知结果不得抹去此前 Applied。

## 6. 本次交付边界

本次完成源码链路审计、浏览器能力核对和架构/实施方案，未修改业务代码、未重跑性能基准，
也未对用户工程做拖动或写入。当前可见浏览器没有 Cell 页面，用户报告的具体部署仍待对齐。
源码事实支持应进行这次局部事务与交付改造；不支持直接把 2–3 秒全部归到某一函数。
