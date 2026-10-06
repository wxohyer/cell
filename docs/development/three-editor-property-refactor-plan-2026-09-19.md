# 三编辑器单属性亚毫秒重构实施计划

> 当前实施状态以[纠正记录](property-refactor-correction.md)为准。
> 下列早期小阶段提交记录不代表里程碑通过；当前尚未达到单属性亚毫秒门槛。

日期：2026-09-19。状态：**R0、R1a/b、R2a/b、R3a、R4a、R6 基础、R7 协议模型已提交；完整 R5/R6/R7 生产接入仍待施工，性能数字为原基线与目标，不是优化结果**。

入口：[原 Release 审查](three-editor-release-audit-2026-09-19.md)、
[重构架构与耐久语义](../architecture/editor-property-transaction-refactor.md)、
[强制输入/命令契约](../architecture/editor-interaction-command-contract.md)。
代码核对基线：`b451a483c7326bac8ca57627ebbe3dcb11e3cdd0`。

## 1. 验收结论必须分层

热态单属性正式内存计算与局部投影目标 **P99 < 1.000 ms**，不能用它替代原报告中包含耐久
发布的 prepare+apply。完整事务继续报告同边界 P50/P95/P99，首阶段要求同机实测显著下降，
不承诺 fsync 后的成功确认亚毫秒。若用户将整个耐久提交 < 1 ms 作为硬门槛，必须完成独立的
持久协议阶段并证明；其未通过时只能宣告第一阶段完成。

原 1,000 对象事务 P50：Blueprint 71.224 ms、UI 字号 656.881 ms、UI Slot 宽度 779.756 ms、
Scene Helper 168.678 ms。活跃一个实体但存在无关 1,000 实体 Scene 的事务为 35.096 ms。
这是已有测量，不能与其它机器的“优化后”结果直接算倍数。

本次交付不执行产品重构，也不启动项目迁移。评审通过后以以下里程碑逐个交付、测试和实际运行。

当前 R0 提交包含外部变更基线修复、回归测试和 `cell_perf` 命令级报告模型；它没有改变事务、
持久化或单属性热路径，因此不能被计作亚毫秒优化结果。实际命令入口将在后续阶段接入该模型。

随后提交的 R1a 是局部原型：`ui_editor::LayoutIndex` 将 Schema-3 快照中的重复 `parent_of`/
`layout` 全树查找收敛为一次瞬时索引构建；R1b 再以 `LayoutPropertyDelta` 固化属性写入的
旧值、新值和逆操作。R1a/R1b 仍保留完整校验与旧 bytes Adapter，未达到 R1 放行条件，也不
计作完整单属性性能通过。

当前 R2a 提交接入 `OperationHistory` 的 prepare/commit 计划，并改造 ProjectSession 的执行、
Undo、Redo 路径以避免复制整条历史。候选项目状态仍可能整份复制，R2 的“无全状态 clone”门禁
尚未满足，不能把 R2a 计作完整状态局部化或亚毫秒性能通过。

R2b 已让普通领域属性编辑直接构造 working-copy ChangeSet：无新增关系读取时跳过完整状态复制
和依赖集合重建；关系读取仍保留显式前后依赖数据。资源元数据、导入和提交保存等其它慢路径
仍使用完整候选，R2 总门禁尚未满足。

R3a 已接入关系根影响闭包和会话证书：证书绑定主体、策略摘要和适配器集合，局部命令只重验
受影响根，并合并复核已证实的 CAS 对象。首次打开、主体/策略/适配器变化、外改和恢复仍走
全量关系验证；该阶段尚未覆盖所有跨资源索引，也未宣告 R3 放行。

R4a 已接入 UI 简单属性的原位语义补丁。支持的属性回执直接更新已有作者文档；结构变化、
未知属性和补丁失败回退完整读取。当前只覆盖 UI 编辑器回执，Blueprint/Scene 与完整集合
元素 Diff 仍待后续 R4/R5。

R6 基础提交了跨平台能力矩阵，约束 Native/Web/Remote 对局部 Delta、旧格式、原子 Head 和
耐久栅栏的声明方式。R7 基础提交了 `cell_project::delta_journal` 协议模型和恢复测试：Prepared
记录只有在 Commit 边界后才能恢复为已提交操作，尾部未提交记录明确丢弃。它尚未接入旧发布器，
不能宣称完整耐久提交已经达到亚毫秒。

R7a 增加独立 Journal 存储助手和 MemoryStorage 往返测试。它仍是显式 opt-in 的协议组件；
ProjectResourceSession 默认继续走旧 `.cell` 发布器，避免在迁移屏障前出现双写权威。

R7b 增加 Session 级 Journal 恢复门：显式启用时检查原子替换和 durable flush 能力，加载并
裁剪未提交尾部，再保存清理后的 Journal。它仍不接管正式命令发布，完整 R7 生产启用需另行
批准格式 epoch、旧写入者屏障和重放恢复证明。

R7c 将启用 Session 的 ChangeSet/Undo/Redo 提交包在 Prepared → legacy publication → Committed
边界中；Journal 写入或提交失败时进入 RecoveryRequired，不允许盲目重试。由于默认会话不启用
Journal，旧项目和旧写入者保持兼容；完整 R7 仍需真实断电/关闭重开与旧写入者屏障验收。

R7d 新增 DesktopFsStorage 临时项目回归：启用 Journal、完成一个真实 Project Command、
关闭并重开 Session 后，Journal 保持 Committed，作者状态和目录修改保持一致。MemoryStorage
能力拒绝测试也保留，防止把非耐久后端误标作可用。

R7e 将记录 payload 升级为可反序列化的 typed Delta，增加正向/逆向方向和应用失败回滚测试。
当前恢复只产出经过 checksum/precondition 验证的 replay payload，尚未自动替换当前作者状态；
正式自动重放仍需 Head 比对、旧发布恢复结果和迁移 epoch 共同通过。

R7f 已实现显式 Principal 驱动的自动恢复门：revision gap、root hash 不符、Delta 应用失败、
关系校验失败或旧发布失败都会阻止安装并保持 RecoveryRequired。成功恢复会重新持久化候选、
清空瞬态历史并更新关系证书；仍需真实故障注入覆盖断电和跨进程抢占。

R7g 新增 DesktopFsStorage 跨 Session replay 回归：预先写入 Committed typed Delta，重开后
由 Principal 驱动恢复并经过旧发布器安装 revision。当前证据覆盖文件重开和状态落地，断电级
中断仍需专用设备验证。

## 2. 里程碑及依赖

以下按验收结果放行，不给未经实现验证的日历工期。UI 是收益最大的首个贯通试点；领域迁移
可在公共合同固定后分工，公共 Project/History/协议文件由单一负责人维护，避免并行覆盖。

| 阶段 | 改造范围 / 所有者 | 交付物 | 放行条件 |
| --- | --- | --- | --- |
| R0 基线与正确性隔离 | `perf`、`.github`、`project` | 可复用三领域夹具、计时合同 v1、原始样本；独立修复首次打开外改误报 | 相同环境复现原趋势，所有操作完成；外改保护保持有效 |
| R1 typed 根与局部操作原型 | `project/domain` + `ui_editor`，其余领域参与协议评审 | Session 托管 typed 根、稳定索引、局部 Delta、旧实现 oracle | 字号/Slot 在正确性对照中结果/错误相同；能明确暴露完整编码余量 |
| R2 Project/History 局部化 | `project`、`db` | touched-key ChangeSet、结构共享、Prepared 凭据、HistoryPlan、真实字节预算 | 无全状态/历史 clone；失败不安装候选；权限/版本/Undo 故障门禁通过 |
| R3 关系证明与读取局部化 | `project` + 领域 Adapter | 双根覆盖索引、入边/间接读取依赖、失效策略、授权 typed 读取 | 增加无关文档不增加关系验证根数；丢索引/损坏 CAS 不被隐藏 |
| R4 完整局部回执与 UI 试点 | `semantics`、`ui_editor`、`eui`、`app` | 集合元素 Diff、作者 revision 信息、Widget/Slot 原位更新、Draft 保留 | UI 字号/Slot 满足 < 1 ms 计算门禁；实际窗口不重建全文、焦点稳定 |
| R5 Blueprint/Scene 接入 | `blueprint_editor`、`scene_editor`、`app` | 节点/Pin 索引、标量 Delta、TRS 原位更新、Helper typed 读取 | 三领域同场景/混合会话门禁通过；Scene 单 TRS 零模型/纹理重载 |
| R6 跨平台交付与默认启用 | 全调用方；平台适配由 Host/Storage 拥有 | Native/Web 正式证据、schema/capability 兼容矩阵、回退说明 | 正确性、尾延迟、规模增长和真实 UI 全通过后才默认启用 |
| R7 独立持久协议（另审） | `project`、`db`、`storage`、恢复器 | Delta Journal/Checkpoint ADR、迁移映射、故障模型和耐久栅栏 | 同步下限可行；同语义完整事务实测满足所选门槛；旧写入者拒绝新格式 |

依赖为 R0 → R1 → R2 → R3 → R4/R5 → R6。R1 的 UI 索引原型可提前验证 O(N²) 热点，
但 R4 的完整 < 1 ms 宣告必须等公共内核与回执路径齐备。R7 不能借 R1–R6 的 CPU 成绩提前
验收，协议未批准不改 `.cell` 持久格式。

### 各阶段具体工作包

**R0**：将原审计生成的夹具固化为可维护的正式命令基准；记录源码、二进制、夹具、锁文件和
计时边界摘要。同时测固定目标设备的一次同步栅栏下限，提前评估完整耐久提交亚毫秒的可行性，
不等 R6 完成才发现存储限制。首次打开 `ReloadAvailable` 误报单独复现和修复，不以自动接收外改或关闭 watcher
绕过。这个缺陷不计为属性提速收益。

**R1/R2**：先把 UI `child → parent/Slot` 查找改为稳定索引，字段校验与全树 build 校验分离。
正式路径同时升级 bytes 接口和工作副本表示；仅缓存 decode 或缩短 Diff 不足以达标。
项目/历史已先接入不复制整条历史的准备/提交计划；下一步处理工作副本/ChangeSet 的结构共享。
旧 Prepared 公共入口保留；成功、NoOp、拒绝和逆操作一并覆盖。

**R3**：证明不变的关系可以复用；引用方和依赖均在候选内发生变化时，按最终候选和完整读集
校验，不依赖导入/操作顺序。授权证明绑定受信主体与作用域，权限变化也使证明失效。本地成功
发布时原子承接到新 Head，连续修改不能反复全扫；外改/恢复的未知变化仍全验。慢路径标记原因，
不将 fallback 样本过滤掉。

**R4**：先对原审计的 Label font-size 和 Overlay Slot width 实现能力，再扩常规属性。
`ui.child_links` 是完整事实，不能为了局部刷新漏掉父边；协议增加稳定成员 Patch，旧客户端显式
降级。异步 UI 用 command ID 和 Draft generation 对应回执，不按“任意 revision 变化”清空输入。

**R5**：Blueprint 值和叶子 Scene TRS 贯通；原 Scene Helper 与直接语义入口都测，不能仅优化
直接入口。复用相同父子、实体/组件及 Node/Pin 索引；边、脚本编译、父级变换按真实影响面工作。

**R6**：按操作 capability 启用，不在 app 内分叉第二条作品写路径。旧协议/插件慢路径具名，
大操作有预算。保持旧全验证器作为冷加载、失效修复和正确性 oracle；生产快路径不执行影子
全验证，测试/诊断运行才对照。

## 3. 计时与数据格式

记录每个命令的 `command_id`、ProjectId、文档身份、原/新项目及作者 revision、操作名、
参数大小、场景、批次、状态、fallback 原因、计时合同版本。至少保存：

| 字段 | 含义 |
| --- | --- |
| `request_build_us` / `queue_us` | 构造语义请求和等候正式执行的墙钟时间 |
| `local_prepare_compute_us` | 授权、定位、typed 候选、Delta 和局部关系证明的同步计算 |
| `apply_recheck_compute_us` | 应用前凭据、权限、版本和局部关系证明的复核计算 |
| `legacy_publication_compute_us` | 兼容格式的全量编码/校验计算，禁止归入 I/O 等待 |
| `storage_wait_us` / `durable_fence_us` | 前者为栅栏之外的存储等待，后者为明确同步/事务提交栅栏；区间互斥，后端能力写入环境记录 |
| `authority_install_us` / `receipt_view_us` | 耐久后权威根/历史安装、当前视图消费回执的计算 |
| `receipt_queue_us` | 回执就绪到 UI 开始消费的墙钟等待，不能从产品延迟中消失 |
| `other_local_compute_us` | 未落在上述计算段中的本地派发/记账等开销；有实际工作不能填零或丢弃 |
| `legacy_transaction_wall_us` | 原审计的每次 prepare 区间 + apply 区间，不混入两段之间的调度空档 |
| `command_wall_us` | 语义确认到确定回执，包含全部排队及执行 |
| `confirm_to_view_wall_us` | 语义确认到该作者 revision 的视图属性安装，包含回执排队及消费 |
| `layout_us` / `mesh_us` / `gpu_*` | 后续帧工作，关联命令而不与内核计时混用 |

逐命令计算 `local_edit_compute = request_build_us + local_prepare_compute_us +
apply_recheck_compute_us + authority_install_us + receipt_view_us + other_local_compute_us`，各段互斥；Helper 内的请求
构造/解析也必须恰好计一次。墙钟区间单独记录起止，输出未分类时间并在放行前解释。
原审计统计仍独立保留；没有活动视图的命令标记不适用，不能把其零展示时间混入 GUI 达标样本。
需要消除的工作不能通过改名放入兼容阶段永久逃避：R6 公开总 CPU/总墙钟和残留 O(N) 项，R7
负责另审持久格式残余。候选阶段不返回 Applied、推进正式历史或开放基于未发布根的后续写入。

## 4. 性能矩阵与门槛

### 统计方法

- 开发诊断每格 ≥ 1,000 次真实变化；正式亚毫秒验收每个关键格至少 10,000 次，分 ≥ 5 个
  独立进程批次，每批至少 2,000 次。预热与排除规则预先固定，详细探针样本单独运行。
- P99 < 1.000 ms 为局部计算目标，同时报告 P50/P95/P99/max、≥ 1 ms 比例和置信区间。
  分批报告再汇总；不能用合并平均值隐藏某批次退化。连续样本相关时按批次/块估计不确定性。
  放行要求每批实测 P99 都 < 1 ms，汇总 P99 的单侧 95% 置信上界也 < 1 ms；估计方法与块长
  预先确定。不确定性过大时补充独立批次，原批次全部保留，不能只重复到出现一次通过。
- 记录单调计时器的实测分辨率和空探针开销，先验证能分辨目标预算；浏览器计时精度不足时
  该环境不能宣告亚毫秒门禁通过。正式延迟保留调度抢占，不用线程纯 CPU 时间代替同步段延迟，
  不扣除尾部样本，也不用一批操作的均值冒充逐命令 P99。
- 原报告 12 样本线性插值 P95 保留为历史诊断。新门禁统一使用 `cell_perf` 的 nearest-rank，
  重新采集同版本 before/after；不能直接把不同分位算法的数字当成性能提升。
- 固定机器、电源状态、OS、文件系统、Rust 1.90.0、Cargo.lock、Release 配置、分辨率及缩放。
  前后版本交替运行，禁止同时构建、索引或运行其它基准；环境不一致的硬门禁直接拒绝比较。
- `completed == requested` 且每个预期命令均有终态；正常无冲突用例出现 Busy/Conflict/
  Cancelled/错误就失败。超时、丢样本、少执行操作不能凭 exit 0 算通过。
- 耐久吞吐、最大积压、尾延迟和队列等待同时报告，不能只测输入发出速度。

### 正交场景

| 维度 | 覆盖 |
| --- | --- |
| 原操作 | Blueprint Float、UI font-size、UI Slot width、Scene TRS direct 与 Helper |
| 活跃规模 | 1 / 100 / 1,000 的原审计夹具，加合法总对象数 10,000 档；额外根/固定执行节点单列 |
| 宽度/深度 | UI 同父 1/100/1,000/9,999 个子项（加根后上限 10,000）；1/8/32 深度；父级影响后代单列 |
| 无关项目规模 | 0/1/100 个背景文档；背景各 1,000/10,000 对象；三种领域注册混合 |
| 历史 | 固定 0/100/999/1000 条及字节预算临界点；记录实际保留长度/字节 |
| 关系 | 无引用、不变引用、变更引用、真实高扇出依赖；保存版与 dirty 版不同 |
| 温度 | 首次打开/首改、稳定热态、切 Tab 后、缓存淘汰后、外改/恢复后首改 |
| 平台 | Linux 审计可比环境、日常 macOS、Windows、真实浏览器 WebGPU 页面 |
| 资源 | 空白/纯文档夹具、当前内燃机/贴图/动画/FX/高斯项目；固定资源版本摘要 |

不做全部维度的盲目笛卡尔积。必跑组合：每种原操作的全部活跃规模；1,000 对象下每个历史档；
活跃 1 和 1,000 对象下的无关文档对照；UI 宽兄弟 Slot；三领域混合；各领域首改/重开。
长期压力、真实资源和故障恢复在夜间/专用机器运行。

夹具服从当前领域预算，不为得到 10,000 的标签悄悄放大产品限制。原审计 N 保持其原义（UI
为 N 个 Label 加根，Blueprint 为 N 个 Float 加固定执行节点）；最终容量档按实际总数构造。
深度与宽度组合也必须留出祖先节点，越界拒绝作为正确性测试，不作为成功性能样本。

固定历史档位不能通过连续执行 2,000 次修改来维持。H=0/100/999 档每个样本从相同的已验证
项目/历史夹具恢复独立会话，恢复和只读预热在计时外；不得用 Undo 或裁掉历史来伪造该档位。
逐样本核对操作前后真实 H、游标和字节数，固定缓存预热规则。H=1000 的持续饱和序列、999→1000
边界、达到条数/字节上限后的裁剪分别成组；持续会话热态序列与恢复夹具序列不能混合统计。
若某版本在既有字节预算下达不到指定条数，标明该组合不可达及实际容量，不扩大上限，也不
宣称通过该档。新旧对照另取双方合法的同 H/操作序列，容量改善与单次时延收益分别报告。

### 规模和结构门禁

- 暖态标量的完整 decode/encode、全 snapshot/Diff、全 state/history clone、Widget 树重建
  次数均为 0；无关文档解析/读取数为 0。记录兼容持久化的全量工作，不能漏报。
- Delta+逆信息+语义结果 ≤ 8 KiB，临时分配 ≤ 32 KiB 为初始工程预算；未变 siblings/history
  正文复制字节为 0。共享页、对象析构和所有 retained 内存均计费。
- 在固定影响面的热态对照中，1,000 → 10,000 对象、0 → 100 背景文档、0 → 1,000 条历史，
  局部计算 P95 增量各 ≤ 0.10 ms，且最终 P99 仍 < 1 ms；同时验证访问计数按索引深度增长，
  不仅凭一次比值断言复杂度。
- 同父宽度增加时，Slot Delta 的内容字节数和被复制边数保持常数；不能以名称/ID 编码长度
  的小变化误判兄弟复制，也不能只统计 Diff 条数。
- 针对固定相机的 Scene TRS，模型/纹理 payload 读取和解码为 0；只更新受影响实例矩阵。
- 真窗口动作帧 CPU P95 < 8 ms、P99 < 16.67 ms 是普通局部夹具的产品目标，另测真实资源；
  全局布局和 GPU 密集场景具名单列。以上数值不等同于输入到显示时延。

若结构门禁未过，先停止微优化并消除全量工作；若结构门禁已过而时延未过，才看分配、调度、
对象析构和缓存局部性。不以降低纹理质量、隐藏控件、丢历史或缩小样本获得通过。

## 5. 正确性与故障验收

| 门禁 | 必须证明 |
| --- | --- |
| 新旧差分 | 同命令、权限和基线下，新根完整快照等价；规范编码重开后相同；完整正反 Diff 重放一致 |
| 领域语义 | UI 属性存在性、Grid/Dock 冲突；Blueprint metadata/Pin 身份；Scene 单轴保留其它值及完整 record |
| 连续编辑 | 任意 Draft Update 零作品写入；确认一次、NoOp/取消零事务；保存无未确认草稿 |
| 回执顺序 | 第二次输入早于第一次 Applied；旧回执不清新输入；切文档仍消费原项目 Applied |
| 版本身份 | Project/作者 revision 各自正确；旧 owner 路径、退休 ID、Adapter 替换及策略降级均拒绝 |
| 关系证明 | 连续标量跨 Head 承接；被引用资源变更时受影响 owner 重验；缺索引回退；双根和 pins 保持；跨主体不复用授权 |
| 对象完整性 | 已缓存正文时删除/损坏 CAS 仍不能通过持久发布或重开；缓存不能自动修复权威对象 |
| 历史 | Undo/Redo、历史容量/字节裁剪、跨文档历史、故障不动游标；旧/新实现对照 |
| 持久故障 | 每个写/同步/Head 阶段注入失败；Applied 前后中断独立进程并重开；未知结果不重试 |
| GUI/无窗口 | 相同 Command 的结果、完整 Diff、错误、保存重开一致；UI不增设独占写入口 |
| Native/Web | 同一作者规则；IndexedDB真实事务和浏览器关闭重开；OPFS镜像失败不伪称成功 |

进程终止测试不等于断电耐久证明，需在证据中说明设备和后端实际保证。新索引有效性必须由
不变量测试、生成式命令序列和全量 oracle 证明；不能只在性能路径关闭安全检查。

## 6. 复用现有工具，修正已发现的缺口

- [.github/three-editor-audit.py](https://github.com/wxohyer/cell/blob/dac1293870b70aa9d08b320993061f22322f9d3d/.github/three-editor-audit.py)、
  [followup](https://github.com/wxohyer/cell/blob/dac1293870b70aa9d08b320993061f22322f9d3d/.github/three-editor-audit-followup.py)、
  [ready](https://github.com/wxohyer/cell/blob/dac1293870b70aa9d08b320993061f22322f9d3d/.github/three-editor-audit-ready.py) 和
  [workflow](https://github.com/wxohyer/cell/blob/dac1293870b70aa9d08b320993061f22322f9d3d/.github/workflows/three-editor-audit.yml)是旧测量来源。
  脚本会改写产品源码并生成夹具，**仅在隔离 checkout** 运行；本次未运行。
- [cell_perf](../../perf/README.md)保留统计和原始样本能力；新增命令级报告模型，不把命令
  强行包装成帧。[perf_compare](../../perf/src/bin/perf_compare.rs)需增加绝对门槛、P99、
  最低样本数、状态完整性、环境与计时合同一致性检查；现有相对 P95 比较不足以验收本方案。
- [性能文档](performance-benchmarking.md)的 `cell_ui_editor` 真窗口命令已与当前工作区不符：
  该包已不存在。施工时接入现有 `cell_editor`；复用
  [Blueprint 离屏基准](../../app/cell_editor/src/ui/blueprint_pan_perf.rs)的受控输入和帧采样模式，
  但不能把平移/离屏成绩当成属性编辑/真实上屏成绩。
- [持久化包装脚本](../../scripts/profile_persistence.py)目前只以进程状态判断失败；
  [夹具](../../project/examples/persistence_profile.rs)预算耗尽会提前停止并正常返回。
  必须补 `completed == requested` 检查，符合[原文档门禁](persistence-performance.md)。
- [历史计费](../../project/src/change_set.rs)尚未完整计算 Semantic Diff；在 R2 一起纠正，
  否则“内存未增长”的测量口径不可信。

新增基准入口、命令级埋点和比较器选项属于施工内容，当前没有这些新命令，本文不提供虚假的
可运行指令。现有校验入口可用于未来各 PR：

```bash
python3 scripts/check_environment.py
cargo fmt --all -- --check
cargo check --locked --workspace --all-targets
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
python3 scripts/workspace_dependencies.py --check
python3 scripts/check_docs.py
git diff --check
```

测试按受影响包/合同分阶段运行，不把上述编译检查当功能通过。参考现有
[领域关系回归](../../project/tests/domain_relations.rs)、
`project/tests/content_staging.rs`（历史提交 `501b7a09`，当前已删除）、
[Desktop Session 回归](../../project/tests/desktop_open.rs)，增加本方案专属用例。

## 7. 交付及回退要求

每个里程碑交付源码、旧/新原始测量、环境与夹具摘要、正确性结果和未验证范围；状态表只有
实测通过才更新。报告把编译、无窗口测试、窗口交互、GPU/显示和生成物分开。

R1–R6 默认不升级工程磁盘格式。SemanticDiff 协议升级需版本/能力协商；任何持久 Delta
启用都转 R7，先备份、版本屏障和恢复验证，不允许旧写入者继续写新格式。产品默认能力由
Project/Adapter 控制，不由 Widget 决定是否绕过校验。回退旧计算路径必须使用同一正式 Command。

完成标准是三个编辑器在同一内核上均满足计算、局部性及正确性门禁，并且公开完整耐久
事务和真实帧的剩余成本。只完成 UI 试点、只把卡顿移至后台、或只有一次有利样本都不能结项。
