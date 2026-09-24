# Cell 系统改进计划与实施方案

日期：2026-09-06。状态：**生产整改已交付，平台与用户验收待完成**。结果见[验收页](system-improvement-acceptance.md)，过程见[实施记录](system-improvement-progress.md)。
审计源码基线为 `10f5d5f660eb93b3e5c38ec2871ddfe109b3795b`；编制计划时
HEAD 为 `0488391`，其新增内容是审计材料。实施前必须重新检查基线及用户改动。

依据：[系统审计与问题证据](../history/system-audit-2026-09-06.md)、
[Agent 指令改进草案](../history/astra-repository-guidance-proposal-2026-09-06.md)、
[验证摘录](../history/system-audit-2026-09-06-evidence.txt)。
本文的 C、Q、D、G 编号沿用审计；下文保留批准时的实施方案措辞，实际接口、格式和命令以当前源码、架构及验收页为准。
本文是实施里程碑，不替代当前架构文档，也不替代现行 AGENTS.md。

## 1. 目标、优先级与范围

让人工编辑与 Astra 辅助工作共用可信的项目契约：查询能看到真实状态，修改对象不会错绑，
Diff 能说明真实变化，失败可恢复，已成功保存的数据能够重开。
保留现有基础层、领域模型、ProjectSession、平台 Adapter 与组合根的总体架构。

按以下顺序投入：

1. **阻止数据丢失与进程终止**：失败后写入隔离、外部修改保护、Catalog 生命周期、图执行和几何边界。
2. **使修改结果可审阅**：完整身份、Scene 不变量、完整 Diff、排序与不复用的持久 ID。
3. **形成可持续的工作入口**：真实文档、可执行架构规则、固定构建、领域查询/schema、授权与资源预算。
4. **降低维护和运行成本**：测量后优化存储、减少重复适配和无用依赖，关闭跨平台验收缺口。

本轮整改保留 Blueprint、UI、Scene 各自的高层布局。只共享底层控件、资源、会话、事务、
历史及通用语义比较器。Astra 的模型选择与宿主配置不进入 Rust 领域内核。
不把接入真实模型服务、重写执行器、完整 Prefab 产品线或重做 UI 作为修复缺陷的前提。

## 2. 里程碑与推进顺序

使用 I0–I7 编号，避免与已有 ProjectSession/EUI 的历史 M0–M8 混淆。
这是依赖顺序，不是八个大提交；每阶段内部按工作包分别提交。
各工作包以实施记录为准；验收通过后才记录关闭证据。

| 阶段 | 交付结果 | 主要工作包 | 进入与退出条件 |
| --- | --- | --- | --- |
| I0 可复现基线 | 回归能重跑，环境失败能定位 | B1–B2 | B1 先完成；B2 可与 I1 并行，不等待整个 CI 整理才修缺陷 |
| I1 紧急正确性修复 | 失败不继续写坏数据，异常输入可控失败，现有 Diff 不漏核心变更 | S1、S2a、S3a、S4a、E1–E2、E5a、R1、R3、R4a | 每个已确认缺陷有修复前失败、修复后通过的确定性回归；C01 在 I2 完成前保持明确未关闭 |
| I2 持久化与生命周期 | 复制/删除/重开一致，恢复不覆盖新提交，能接收外部修改 | S2b、S3b、S4b、S5 | 先完成格式 ADR、故障隔离与迁移演练；Catalog 和 Head 兼容切换后才关闭 C01/C02 全部根因 |
| I3 身份与执行语义 | ID 不重用，循环效果和骨骼结果正确 | E3、R2、R5 | E3 依赖 I2 的迁移与 checkpoint 基础；R2 依赖 R1；R5 可提前独立实施 |
| I4 可发现、受控的自动化 | query/schema/affordance 完整，权限和远程预算有证据 | A1–A3、R4b、R6 | 生产写入依赖相关数据/身份修复；仓库指令整理和只读契约可提前准备 |
| I5 冗余与性能 | 减少写入放大和无用依赖，收敛重复适配 | P1–P3 | 先有性能基线，再选择优化；不扩大为三编辑器布局合并 |
| I6 产品能力闭合 | 路由只提供实际可用能力，必要的 Prefab Definition 闭合 | E5b、V1 | Prefab 完整首版为后续能力增量；C19 的误导路由在 I1 已止损 |
| I7 综合验收 | 跨平台生命周期、故障恢复与协作任务均有证据 | V2、A4 | 逐项关闭覆盖表；未验证平台和候选风险不能标为已通过 |

推荐并行分工为：主整合者负责 B/A/V 与接口决策；存储负责人负责 S/P1；领域负责人负责 E/P2；
运行时负责人负责 R/P3。独立阅读、测试、评审可以并行；同一工作包的生产文件只有一个写入负责人。
`blueprint_editor/src/model.rs` 的 R1 与 E3、`project/src/history.rs` 的 S2–S5 必须串行整合。
跨模块接口先以一个小提交定稿，再分派调用方，禁止各代理各建一套相似接口。

不预设日历工期。先完成首批小包，按真实变更量、回归时间和平台可用性校准后续容量。
不能用简单修改包的速度估计格式迁移工作量。

## 3. I0：构建、回归与证据基线

### B1 · 固化审计回归与环境诊断

范围：现有 `storage/tests/`、`project/tests/`、三个编辑器测试及运行时模块测试；拟新增
`scripts/check_environment.py` 和 `docs/development/validation-matrix.md`。

- 把审计期间临时目录中的最小合成用例转为仓库回归；先复核输入、观察结果和问题编号。
  `/tmp` 文件只能作线索，不能成为后续验收依赖。涉及进程 abort 的旧行为用有超时的子进程隔离。
- 每个修复提交带对应回归，不把整库长期置为红色。不为每个源代码分支机械补测试；
  优先覆盖保存/重开、事务故障、完整 Diff、错误引用和身份分支。
- 环境诊断只读输出 Git 基线、Rust/targets、锁文件、LFS 对象、GPU 和浏览器 runner；
  把环境不可用与代码失败分开，不自动改全局配置。
- EUI 编译前确认 `eui/assets/fonts/simsun.ttf` 为 10,499,104 字节实体；
  校验其 LFS 声明与内容摘要，不能只凭文件大小认定有效。检查任务所需的其他 LFS 资源。

退出：另一干净 checkout 能按文档重跑至少一项存储、一项领域和一项运行时回归，
无需依赖原审计临时目录；回归记录包含源码基线、输入、命令、结果和平台。

### B2 · 固定依赖并使 CI 门禁真实可用（G03/G04）

范围：[Cargo.toml](../../Cargo.toml)、`.gitignore`、拟新增 `rust-toolchain.toml`、
[Rust CI](../../.github/workflows/rust.yml)、[构建说明](build-and-test.md)。

1. 该 workspace 包含交付应用，开始跟踪根 `Cargo.lock`。先记录当前解析结果并验证，
   不在锁文件治理中顺带批量升级依赖。选择实际验证通过的精确 Rust 工具链版本，统一本地与 CI。
2. 锁文件合入后使用 `--locked`。从锁定的 wasm-bindgen 版本生成或核验测试 runner 版本，
   不继续让浮动依赖与固定 runner 独立漂移。
3. 先处理审计已观察到的 Clippy 错误，再运行完整门禁发现剩余问题；
   不把“修掉首次输出”当成全库零警告。去掉指向不存在 package 的 profile override。
4. 保留 Linux/Windows/Chrome 检查，增加 macOS；按下文验证矩阵补真实测试，
   所需 GPU/GUI 门禁放在具备能力的环境，不通过全面忽略测试制造绿色结果。
5. 对锁定依赖做一次 RustSec 公告检查，记录数据库日期、影响路径及处置。
   审计未做 CVE 扫描，因此这是新验证，不能预先声称无已知漏洞；不自动接受所有升级。

退出：同一锁文件和工具链下的构建/测试结果可复现；严格 Clippy 实际通过；
缺少 GPU、浏览器或 Windows 实机的门禁有独立状态和补验入口。

## 4. I1–I2：数据正确性与持久化方案

### S1 · 同路径 move 的跨后端契约（C04）

范围：[Desktop Storage](../../storage/src/desktop.rs)、[存储契约测试](../../storage/tests/storage_contract.rs)。
同一 VirtualPath 移动定义为存在源文件的 no-op，仍遵守取消与后端可写性契约。
禁止进入 copy/remove；源不存在仍返回相应错误。逐个核对 Memory/Desktop/只读包/Web 行为。
大小写折叠与原生路径别名另加平台用例，不声称字符串相等修复覆盖所有别名。

退出：同路径后内容和存在性不变；普通移动、缺失源、只读、取消结果一致。
独立提交，不依赖后续格式升级。

### S2a · 所有持久入口共享失败隔离（C02 的紧急修复）

范围：[history.rs](../../project/src/history.rs)、[staging.rs](../../project/src/staging.rs)、
[content_staging 测试](../../project/tests/content_staging.rs)。

把普通命令、Checkpoint、Undo/Redo、可信宿主策略写入收敛到同一持久提交边界。
提交结果明确区分 `NotPublished / Published / RecoveryRequired`，名称为拟议；
不能只根据少数错误枚举推断写入是否已发生。已留下可恢复的权威日志且结果不确定时关闭新写入，
恢复成功后才重新开放。尚未发布清单的孤立 staging 单独处理。

退出：失败 Checkpoint 后不能继续确认一个随后被旧日志抹去的修改；
在清单、目标文件、flush、完成标记处分别注入失败。此包止损，不代表旧日志排序根因已解决。

### S2b · 用提交 Head 绑定 Catalog 与会话状态（C02/D01）

**推荐设计，实施前形成 ADR。** 新格式引入持久
`Head { generation, commit_id, catalog_hash, session_hash }`；Catalog/session 使用不可变代次对象。
Head 为该项目提交状态的唯一发布指针，ProjectRevision 在可观察成功提交时单调前进。
Undo/Redo 创建新提交，不能倒退 Head 或把已提交 journal 当作原地撤销工具。

目录、入口与草稿仍属于 Project；资源身份/Revision 属于 db；Storage 仅提供字节和原子能力。
这不是把三种合法职责合并成一个巨大 State，也不让 db 依赖 project。
Desktop 持租约，持久化前后像与 Applying 意图，更新目标，最后发布 Head；
Web 对支持的持久对象使用 IndexedDB 原子批次。OPFS/Content 是需要协调的作者文件/镜像，
不能宣称任意文件树和 IndexedDB 跨介质瞬时原子。会话读取经过 Head 和恢复门禁；
外部观察者可能看到发布中的 Content，必须在后续变更检测中识别。
项目受管格式的 Catalog 写入只能由该提交入口发布；db 保留独立仓库能力，但其旧固定路径写 API
不得旁路修改受管项目。版本探测、受管模式拒绝/只读视图与调用方迁移一并验收。
Watcher baseline 仅按本次成功提交的目标及其摘要更新，不能全树扫描后把无关外部修改也接受为基线。

新 journal 记录前后 Head、阶段、目标 before/after 摘要和不可变 staging 引用：

| 恢复观察 | 动作 |
| --- | --- |
| Prepared，Head=before，尚未记录 Applying 意图 | 校验后终止该未提交准备；不自动变成用户已成功提交 |
| Applying，Head=before，目标均符合 before/after，stage 完整 | 幂等完成前向发布 |
| Head=after 且 commit_id 相同 | 校验提交结果，补齐完成标记 |
| Head 更晚，提交链证明已经包含该事务 | 仅补日志状态，绝不回写旧目标 |
| 代次分叉、同代次不同提交、摘要不符或意外外部内容 | RecoveryRequired；保留证据，拒绝猜测覆盖 |
| 用户撤销已提交操作 | 生成新的逆向提交，不重用旧恢复分支倒写 |

仅比较 generation 大小不够；每条链路都要核验 commit_id 和摘要。
新 Prepared 语义不能直接套到旧日志：旧格式先按其已记录契约在备份/隔离副本中恢复，
歧义状态进入诊断，再迁移。当前打开流程先调用 db 严格加载，因此需要 project 组合层的
版本探测与受限旧格式恢复入口，不能要求已经损坏的 Catalog 先通过正常加载才允许修复。

退出：每个写入断点、重复恢复、乱序/陈旧日志、同代次分叉、完成标记丢失均有回归；
重开观察到的提交状态一致，旧日志不能覆盖更晚提交。分别执行 Desktop 和真实浏览器验证。

### S3a/S3b · Catalog 生命周期与复制语义（C01/D01）

范围：[db 资源模型](../../db/src/resource.rs)、[Repository](../../db/src/resource_repository.rs)、
[项目状态](../../project/src/resource_operation.rs)、[ChangeSet](../../project/src/change_set.rs)、
[事务](../../project/src/transaction.rs)、打开/投影与相关测试。

**S3a 在 I1 独立止损：** 公开 db 现有只读 Catalog 校验，在 prepare 生成候选后、写 journal 前检查，
提交入口沿用相同校验，
拒绝会产生不可重开状态的复制/删除，返回明确错误，保持文件、Revision 与 History 不变。
不能只校验操作前状态；尚无 Revision 的 dirty 副本仍可能通过 Catalog 校验但漏掉草稿，
因此同时检查复制内容/工作副本完整性，尚不能正确复制的情况明确禁用，不能返回虚假的成功。
该包不改格式、不删除历史以通过校验；验收是安全拒绝，完整能力在 S3b 恢复。

**S3b 推荐 `assets + retired_assets` 两张身份表。** 现有 `assets` 保持活动资源语义，
新增 `retired_assets: BTreeMap<AssetId, AssetRecord>` 保存删除后的持久身份。
相比给所有查询追加 deleted 过滤，对现有 Explorer/路径查找影响更小；
相比仅在 project tombstone 保存身份，db 可以独立解释历史版本。

由 db 暴露无副作用的统一 Catalog 校验，提交准备与重开都调用，再叠加 project 自身校验：

- 活动/退休 ID 互斥；Revision 的归属必须存在，父 Revision 属于同一 Asset。
- 活动路径唯一；退休路径不占用名称，恢复时重新检查冲突。
- 当前入口和运行依赖按活动资源规则检查；历史 Revision/Checkpoint 按保留身份规则检查。
  分别定义历史快照与当前可运行引用的合法性，不能对所有引用使用同一活动过滤。
- Project tombstone 持有 ID、恢复位置、入口映射和草稿引用；Catalog 持有当前身份事实。
  Undo 的 before-image 可以保留快照，但不作为另一套当前 AssetRecord 权威。

删除在一个提交内移入 retired；恢复移回。**不删除 Revision 或 Checkpoint 来绕过验证。**
永久 Revision 按追加历史处理：Undo 保存只切换 current_revision；Undo 创建/导入按历史引用退休身份，
不能机械反转物理插入来删除仍被 Checkpoint 引用的 Revision。未发布 staging 的清理与永久历史分开。
复制默认复制用户当前所见状态，且不隐式保存源资源：

| 源状态 | 副本结果 |
| --- | --- |
| clean 且已保存 | 新 AssetId、新的首个 Revision；内容未改写时复用 Blob，发布副本 Content |
| dirty 且有保存版本 | 新建归属副本的基线 Revision 并发布基线 Content；当前未保存内容进入副本 dirty 草稿，源状态不变 |
| 从未保存 | 新 AssetId 和草稿，不伪造一个源资源永久 Revision |

结构化资源经领域 Adapter 重映射被复制集合内的持久对象身份与内部引用；外部 Asset 引用保留。
保存基线和当前草稿的对象集合共用一份 ID 映射，不能分别生成两套 Scene 身份。
S3 首版同时覆盖已有 Scene/组件 ID；E3 后扩展 UI/Blueprint 新身份。
字段、ChangeSet 反向操作、估算成本和旧格式迁移必须一并覆盖。

退出：clean/dirty/未保存复制、批量内部引用、删除后同路径新建再恢复、冲突拒绝，
各自经过 Undo/Redo、Checkpoint、关闭重开；补验 Checkpoint 后 Undo 保存/导入仍能解析历史。
S2b 与本包可分提交开发，但新格式公开写入需共同验收。

### S4a/S4b · 外部 Content 修改的接收协议（C03）

范围：[external.rs](../../project/src/external.rs)、[open.rs](../../project/src/open.rs)、
history、command、transaction 和领域 Adapter。

**S4a 独立止损：** 未导入正文时维持 ReloadAvailable/Conflict，不刷新 watcher baseline，
并阻止会覆盖受影响 Content 的写入，直到明确接收或处理冲突。不能继续报告“重载完成”。

**S4b 完整方案，依赖 S2b/S3：** 生成 `ExternalChangePlan`，记录路径、内容摘要、预期 Head，
区分已知更新、未知新增、删除、疑似移动和无效内容。应用前重查 Head 与文件摘要。
clean 已知资源沿原 AssetId 导入外部 Revision；未知文件走导入；删除走正常 tombstone 命令。
dirty/同资源未处理修改提供接收外部、保留本地、另存副本的明确操作。
疑似移动不能仅凭内容相同自动认定身份；解析失败保留文件与诊断。
只有接收事务成功才能更新 baseline。

退出：外部编辑→reload→rename 保留新内容；再覆盖 dirty、删除、无效正文、
准备计划后再次外改、提交期间外改另一文件，以及目标校验后再次外改；
验证原生/Web 各自实际支持的外部变化能力。若增加冲突界面，
先基于现有风格给出小范围交互稿，再验证实际操作结果。

### S5 · 资产作用域授权矩阵（Q01，先确认契约）

Q01 是静态候选，尚不能宣称已证实 ACL 绕过。先写出当前 project capability 的含义和
项目 Allow/资产 Deny 的期望结果，再用公共入口测试确认。
拟在 ChangeSet 携带 `AuthorizationRequirement { capability, scope }` 集合，
prepare、执行和 Undo/Redo 按当前策略检查；批量操作先检查全部目标，一项拒绝即不发布。

| 操作 | 拟检查的作用域 |
| --- | --- |
| 读取/复制 | 源资产读取；副本创建按项目创建能力；跨资源内部引用另核验必要读取 |
| 编辑/保存/移动/删除 | 受影响资产；目标位置涉及的项目操作能力 |
| 目录批量操作 | 展开全部受影响资产，加项目目录操作能力 |
| 恢复/Undo/Redo | 根据即将发生的逆向效果重新生成要求，按当前策略判断 |
| Checkpoint/策略更新 | 明确项目管理能力及所包含数据的可见性；策略更新只走可信宿主入口 |

首版不虚构独立目录 ACL，也不新增全项目 Allow 来掩盖兼容失败。
旧 capability 映射写入 ADR；trusted 内核 API 和对外授权入口继续分离。
退出：项目 Allow+资产 Deny、局部授权、批量拒绝无副作用、策略变更后 Undo 均符合确定的矩阵。

## 5. I1/I3：领域模型与可审阅语义

### E1 · 完整目标绑定与 Scene 不变量（C08/C09）

范围：[UI Adapter](../../ui_editor/src/project_adapter.rs)、[Scene Adapter](../../scene_editor/src/project_adapter.rs)、
[Scene 模型](../../scene_editor/src/lib.rs)、project 的领域上下文。
引入经验证的领域 Target，校验 asset、kind、完整路径及组件 owner；参数中的引用使用同一入口。
文档内部节点/组件的持久 UUID 引用也必须解析到当前 asset 所属对象，不能因 UUID 唯一就跳过归属检查。
材质、模型、Prefab 等跨资源引用则由项目服务检查被引用资产的存在性、类型与访问范围，不能要求属于当前文档。
项目层提供 asset/revision 并授权，semantics 不引入项目权限业务。

Scene 校验补齐 roots/parent/children 双向一致、map key 与内部 ID 一致、组件归属/唯一性、
每实体唯一 Transform。遍历维护 visited；编辑方法返回结构化错误，拒绝后原文档不变。
退出：跨文档/错类型/截短路径/错组件 owner 被拒绝；合法树、悬空/重复/父环均有确定结果。
本包不改持久格式，可独立回滚代码；不把已发现的目标错绑夸大为已证明的权限绕过。

### E2 · 完整投影、通用 Diff 与排序（C10–C12/D03）

范围：三个 `project_adapter.rs`、Blueprint 语义投影、
[语义变更协议](../../semantics/src/action.rs)、[UI 模型](../../ui_editor/src/lib.rs)。

- 内部权威比较使用完整领域投影，禁止经过分页 Query。公开查询仍分页；提高默认页大小不能修复 C10。
- UI/Scene 投影包含所有持久作者字段、有序 children/roots、材质/动画等引用。
  保留原始属性名及类型，用有序 key/value 表示任意键，禁止有损 normalize。
- semantics 只承载确定性通用比较；领域投影各自维护。节点元数据变化若现有 Diff 无法表达，
  扩充明确变更类型并版本化协议，同时更新消费者，不能静默忽略。
- 绝对 reorder 使用 remove/insert；相邻移动转调同一实现。

退出：256/4096 边界外增删改、跨多位排序、材料引用与属性名碰撞均有完整 Diff。
正向 Diff 应将源投影变为目标，反向 Diff 应恢复源；另验实际文档 Undo/Redo，
不把“Diff 不完整”直接等同于现有完整状态历史已损坏。排除仅编码格式变化导致的伪 Diff。

### E3 · UI/Blueprint 持久身份迁移（C13）

**推荐方案：领域作者对象使用 cell_id 的类型化 UUID；运行时紧凑 Handle 保留。**
先盘点 UI 的 `NodeId(pub u64)`、Blueprint 的 `NodeId=u64` 的所有作者/运行时消费点，
在领域 crate 定义作者 ID；仅对确实密集索引的运行层保留显式映射，避免双身份长期混用。
运行图编译和 GPU 索引无需跟随作者文档迁移。

| 选择 | 取舍 |
| --- | --- |
| 类型化 UUID，复用现有 SystemIdGenerator/NamespacedIdGenerator | 推荐；Undo/Redo 恢复记录中的身份，新对象生成新身份 |
| 序号 + generation | 若随完整快照 Undo，仍可能复用；独立高水位需要另一份不可回滚持久状态，暂不采用 |

新文档版本显式升级；旧存活对象按 asset、迁移命名空间、旧 ID 确定性映射，连线/层级同步重写。
创建身份由事务注入生成器；dry-run 不写入、不推进 History，预览和执行共享确定的准备计划/身份。
E3 同时交付最小项目层 prepare/apply-prepared 协议，A3 再公开适配；计划绑定 project、asset、
operation、参数/内容摘要、revision 与 request_id，提交不得替换审阅内容，并重新核验当前授权和租约。
陈旧或冲突时重新准备；Redo 使用已记录 ID。
普通新建、分支新建与复制不能复用已删除对象身份。

旧历史已经发生的局部 ID 重用无法从当前快照可靠还原世代。默认迁移前保存 checkpoint、
映射及源摘要，由 ProjectSession 原子设置项目级迁移屏障并开启新 Undo 段，Adapter 不自建历史。
当前可用的内存历史及相关持久日志须随迁移导出为只读恢复材料；不承诺重建此前已不存在的历史。
这会使项目中其他文档也不能普通 Undo 到屏障之前，因此同项目的格式迁移尽量批次安排并在预览中列明影响。
普通 Undo 不跨格式迁移；跨迁移逐步 Undo 如确有要求，应另做历史转换。
RestoreCheckpoint、重开和旧历史恢复同样检查格式屏障；恢复旧格式只能在隔离旧版本项目中进行。
旧路径别名限于特定迁移版本的只读查询；写请求重新查询新引用，防止旧引用命中新对象。

退出：删除再新建、Undo 后分支创建、重开、复制、旧写引用拒绝、重复迁移稳定；
模型、编码、语义、调用方和夹具同包迁移，并验证三个应用的实际选择/编辑/保存行为。

### E5a/E5b · Prefab 路由与能力闭合（C19）

E5a 在 I1 把当前不支持写入的 Prefab 路由到明确只读 Inspector，能力声明和实际 Adapter 一致。
验证打开、查询、编辑拒绝及错误展示，先关闭“路由声称能编辑但提交拒绝”的矛盾。

E5b 为后续能力增量：独立 `PrefabProjectAdapter` 与 Prefab 文档封装，复用 Scene 实体/组件操作内核。
首版只覆盖单根 Definition 的层级、组件、保存/重开与现有实例根引用；嵌套、variant、自动传播、
Unpack 分别保持 Unsupported。不通过放宽 `supports()` 假装已有格式/创建能力。
退出：Scene/Prefab 类型错配拒绝；定义编辑、撤销、重开、引用身份和实际路由全部闭合。

## 6. I1/I3/I4：执行、数值、网络与控制边界

| 工作包 | 文件范围与拟议设计 | 必须证明的结果 |
| --- | --- | --- |
| R1 图合法性与基础保护（C05/C07/C16/C17） | blueprint Graph/Executor、blueprint_editor 编译器、Cell Editor 错误展示；迭代 `Graph::validate()` 检查 pin 存在/方向/类型、数据环；运行时保留 active set/深度限制；共用可失败的 Duration 转换；ValueType 先接受恒等转换 | 两节点环、深链、错误 pin、超大有限时长可控失败；Vector/Object 恒等连接成立；合法图不回归；验证器本身不递归溢出 |
| R2 效果执行与预算（C15，依赖 R1） | GraphAnalysis 区分纯依赖与 Effect；缓存限定求值阶段；Loop 每轮、异步恢复、新输入重置阶段；ExecutionContext 持总节点/循环/深度/输出预算，子图共享；协作取消 | count=3 日志执行三次；纯共享依赖可缓存；事件不被旧缓存替代；超限/取消后无后续效果；预算不因每帧重建 Executor 归零 |
| R3 几何边界（C06） | math Path/SVG/UiMeshBuilder、EUI 调用方；`TessellationLimits` 与 `GeometryError` 约束有限数、中间溢出、深度、顶点数和无进展退出 | NaN、有限极值、退化曲线在预算内结束；失败无部分网格；普通图标/曲线有数值及实际视觉回归 |
| R4a 公共脱敏（C14） | core control/variable；内部 VariableSnapshot 与对外 ControlEntryView 分离；同步 console 的 complete_local 与 arena/cell_eui_console 等消费者；显式 Redacted 覆盖 current/default/layers、Response、Event 和错误 | 直接检查 payload/error、drain_events、历史及序列化展示均不含合成秘密；内部业务读取保持功能；不声称已存在真实凭证泄露 |
| R4b 有界 Control（D07） | 请求容量/字节限制、非阻塞 try_send、Overloaded；按条数和时间 process_pending_with_budget，排队取消，保留剩余顺序 | 队列满立即失败；取消请求不执行；每轮处理受限；同步处理器只支持协作取消，不承诺抢占任意 Rust 代码 |
| R5 骨骼拓扑（C18） | animation Skeleton 与 glTF 导入；`try_new` 校验长度、parent 范围与环，生成独立求值顺序，保持原 joint index | 父在前/子在前矩阵一致；两帧不读父旧值；多根/越界/环明确结果；真实乱序 glTF 导入及渲染证据 |
| R6 网络完整预算（Q02） | project/remote_http.rs Native/Web；先浏览器确认候选；同一 deadline 覆盖 headers、正文和清理；流式累计实际字节；Web 的取消/drop 终止请求，Native 先落实 deadline 与正文上限 | 正文停滞、无长度分块超限、近上限正常响应；Web 读取中取消与 timer 清理；必须浏览器运行，不能只做 WASM check |

R2 不立即重写为完整虚拟机；纯节点若依赖事件，也不能跨输入阶段缓存。
长任务跨帧 yield 需要显式 continuation，作为测量后的扩展。
R3 先列全调用点：`Path::contours` 返回 Result，`UiMeshBuilder::add_path*` 传播错误，
SVG 映射领域错误，EUI 跳过当前异常图形并记录诊断、保留本帧其他图形。
一个工作包完成 API/消费者/文档迁移，不留下 panic 或静默吞错的旧 wrapper。
R6 的 Timeout/Cancelled/ResponseTooLarge 可映射现有上层错误，但必须可诊断；
取消/超时不代表服务器写入回滚，不自动重试结果不确定的写操作。
现有 Native 传输在 Future poll 内执行阻塞 I/O，不能承诺 drop 即时中断；若需要同等中途取消，
另立可中断传输工作包并做实际取消测试，不能仅搬到线程后就标为支持。

## 7. I4：面向 Astra 的仓库与领域工作契约

### A1 · 仓库规则与文档去冲突（G01）

基于已有 Agent 草案更新根 AGENTS：保留全局不变量、阅读导航与验证选择原则，
修正 eui/eui_components 分工与尾部代码围栏；根规则不堆积历史 API 和每步审批流程。
初期维护一张模块导航表，只在存在独特操作规则时增加局部 AGENTS。

| 现有材料 | 实施动作 |
| --- | --- |
| `docs/architecture/module-boundaries.md`、`dependencies.md` | 以 manifest/源码核对实现状态，去掉已过期的“待实现”以及所有模块必须依赖 core 的说法 |
| `input/README.md`、模块设计 | 统一当前 feature 和 API，移除不存在的 eui feature / UiInputFrame::apply 描述 |
| `docs/development/build-and-test.md` 与旧实施计划 | 当前入口指向有效验证矩阵；旧计划明确历史状态，保留可追溯链接，不再充当每个新任务的 Stop Gate |
| 根 README / docs 索引 / 模块 README | 导航到单一事实来源；公共行为改变时同步相应文档，不复制整段架构 |
| 持久化、ID、授权与语义协议决策 | 每项独立 ADR；实施后更新当前架构事实，未实施内容继续留在本计划 |

退出：源码/manifest 对应抽查通过；无相互冲突的当前规则；文档链接、示例命令有效。
不修改用户全局 skills、memory 或 Codex 设置。

### A2 · 可执行依赖规则（G02）

扩展 [workspace_dependencies.py](../../scripts/workspace_dependencies.py)：
用可审阅的政策数据区分包层级、normal/dev/build、target 和可选 feature；
显式覆盖 id、permission、semantics、core、project、blueprint/editor、eui_components 及 app/arena/examples。
生成图记录当前事实；政策决定允许边，重生成图不能自动批准新依赖。
dev/build 的必要例外列出理由和范围，不能默认忽略，也不能机械套用全部 normal 限制。

退出：用独立的小型 manifest fixture 注入多条无环但违规的边，检查器必须失败；
合法 feature/平台边通过。第三方版本继承与新内部边的说明也纳入检查。

### A3 · 可发现的领域 Query、Schema 与预览（D06）

范围：[ProjectDomainAdapter](../../project/src/domain.rs)、
[ProjectSessionQueryPort](../../project/src/session_port.rs)、三个领域 Adapter、semantics。

- 增加领域描述、只读投影和操作 schema，返回明确 asset、项目/文档 revision。
  游标绑定 revision 与过滤条件，版本改变则拒绝续页；内部完整 Diff 不使用这些游标。
- 查询优先读取现有工作副本的当前内容，否则读取 Head 指向的已发布版本；从未保存的资源使用
  无持久副作用的初始投影。不能为了查询只读 Catalog/Blob 而漏掉用户尚未保存的编辑。
- UI/Scene 提供实际 affordance；schema 描述参数、目标类型、约束与可逆性。
  affordance 表示结构能力，权限与租约由项目服务实时决定，不将其视为授权凭证。
- 写入继续经过 Session 的目标、权限、revision、准备、Diff、提交边界；
  dry-run 不产生持久状态/History。冲突返回最新查询入口，不让模型盲目重放旧操作。
- 只读查询执行授权并避免建立工作副本；对不可见对象的元数据采取同一可见性策略。
  错误码区分 InvalidTarget、Conflict、Denied、Unsupported、RecoveryRequired 和预算失败。

退出：schema 枚举与实际 dispatcher 一致，未知操作拒绝；分页不遗漏/重复，旧 cursor 冲突；
查询无写副作用；未保存编辑立即可见，Undo 后查询恢复，重开按实际发布/恢复契约读取；
三个领域均可用合成客户端完成 query→preview→apply→diff→undo→reopen。
当前阶段使用本地契约测试，不把真实 Astra/OpenAI API 接入作为关闭 D06 的条件。

### A4 · 用固定任务衡量协作质量

先在数据与身份缺陷修复后的固定基线上建立 6 类任务：文档冲突修正、基础控件属性、
领域 Action、资源生命周期回归、Web 平台适配、多轮需求修正与并行整合。
保存固定输入、夹具和验收条件，每次比较使用独立 checkout。

验收指标为结果正确、无无关改动、约束遵守、必要测试覆盖、证据真实和无需例行重复确认；
同时记录耗时与资源消耗。关键数据回归、错误“已完成”声明及越过授权范围是失败项。
先取得基线再设效率改善目标，不用代码行数、提示词长度或代理数量衡量质量。
正式 Astra 试跑属于这一阶段的协作验收，不改变产品内核与模型解耦的边界。

## 8. I5：冗余与性能，先测量再修改

| 工作包 | 实施方案 | 验收与限制 |
| --- | --- | --- |
| P1 存储写入放大（D02） | 测量 1/100/1000 次编辑的总写入量、journal 增长、峰值内存和重开时间，并分别覆盖小/大文档；先将草稿正文改为内容对象引用，再处理已完成日志冗余 | 同夹具给出前后数据；测量后固定预算；保存/恢复/Undo 语义不退化。不一开始引入复杂增量日志 |
| P2 重复控制器（D04） | 对照三个 arena controller 与正式 SessionHandle/ProjectTaskHost；先复用 provider、测试夹具和投影适配，实验特有行为留在 arena；删除已被正式入口替代且无独立验证价值的重复实现 | 正式路径仍唯一，实验继续能验证指定行为；三个高层布局独立，不抽象成公共页面 Scaffold |
| P3 依赖瘦身（D05） | 核对默认/无默认/显式 feature 后，删除 math/blueprint 无用 core 边；input 的 core 仅在确实需要 ecs 时可选；第三方版本集中但不升级 | input 分别以 no-default-features 和显式 ecs 做 Native/WASM 检查，不能用 workspace feature 合并结果替代；受影响测试与依赖图证明目标边消失；发现真实使用则保留并说明 |

P1 的 Blob GC 是独立门禁：根集合必须包含活动/退休历史、Checkpoint、草稿、Undo、
未完成提交和迁移备份引用。先提供只读可达性报告；不能按文件年龄直接清理。
日志压缩与 Blob 删除分别交付，故障注入证明中断后仍可恢复。

## 9. 统一迁移、兼容与回滚约定

下表用于 S2b/S3/E3/P1；每次格式变更独立记录版本和兼容范围，不隐式一次升级全部领域。

| 时点 | 必须执行 | 失败/回滚处理 |
| --- | --- | --- |
| 准备 | 获取单写租约；探测旧格式；保存原始字节及清单；诊断/恢复旧日志；生成迁移预览 | 不修改源目录。打不开的旧 Catalog 走受限诊断入口，不能绕过校验直接宣称修复 |
| 暂存 | 在新目录/代次写入新结构和 ID 映射；验证引用、摘要及新加载器重开 | 删除本次隔离 staging 即可；原备份不动 |
| 发布 | 修改任何旧程序可写的现有数据之前，先原子安装旧程序必拒绝的格式屏障；再发布 Content/Head，核验 lease、父提交与摘要，记录 checkpoint | 新程序识别迁移中状态并恢复；结果不确定则 RecoveryRequired，不继续写入 |
| 新格式已使用 | 老程序明确拒绝写新格式；保留逐字节备份、映射和诊断报告 | 需回滚时恢复到新项目目录，先导出迁移后新增内容，不能原地覆盖丢弃 |

迁移设计必须验证旧程序在实际打开路径上确实拒绝新格式；仅给新文件加字段不足以防旧程序写旧路径。
尚未触碰旧布局的隔离暂存可保持旧项目可读；安装屏障后，旧程序必须从此拒绝写入，不能等 Head 切换才生效。
在屏障、Content、Head 每个断点实际运行旧程序验证。若旧加载器没有可靠的拒绝机制，
默认仅迁移到新项目目录并保留原目录，不实施原地升级。
Catalog 与 project manifest 的格式标识、旧固定路径处理和版本拒绝一起验证。
已有 tombstone 若足以确定身份可补入 retired；副本正文缺失、Revision 归属歧义或历史 ID 复用，
必须根据 journal/备份另做修复报告，不凭推测恢复数据。

回滚分三类：不改数据格式的包可以回退代码；协议变更需同步回退调用方；
持久格式变更需恢复经过验证的数据备份。`git revert` 不能撤销已经发生的数据迁移。

## 10. 验证矩阵与完成标准

审计已提供部分 Native/WASM/合成故障测试证据，但完整 workspace 曾遇到 GPU 环境失败，
严格 Clippy 未通过；没有完成实际 GUI、Windows 运行、远程服务 E2E 或 CVE 扫描。
这些是历史基线，不能计为本计划的整改验收。本次计划文档只执行文档检查。

| 验证层 | 触发范围 | 完成证据 |
| --- | --- | --- |
| 静态与文档 | 每个相关包 | fmt、diff、docs、架构检查；公共命令/边界同步 |
| 定向回归 | 每个 C/Q 修复 | 原失败输入与修复后结果；拒绝路径证明状态未改变 |
| 跨 crate | 公共 API、格式与核心状态机 | 受影响调用方加 workspace all-targets；明确 GPU 前置 |
| macOS | Desktop/原生 GUI 修改 | 实际临时项目生命周期、双实例租约、外改冲突与窗口交互；GPU 检查单列 |
| Web | 共享持久化/网络/领域接口 | wasm 编译，加 Chrome IndexedDB/恢复/HTTP 正文预算测试；实际页面编辑、刷新重开 |
| Windows | 路径、文件发布、租约与应用支持 | Windows CI 原生测试；大小写/路径别名、重开/恢复；窗口 GUI 未测则保留门禁 |
| 数据迁移 | S2b/S3/E3/P1 | 真实形状的合成旧版本夹具、重复运行、中断注入、备份恢复、新旧程序兼容行为 |
| 视觉与交互 | 几何、路由、ID 选择、冲突 UI | 实际相关应用/页面的截图与操作记录；不以构建或离屏渲染代替 |
| 协作任务 | A4 | 固定基线输入、提交 diff、执行证据、人工复核；失败原因可追溯 |

根目录通用命令如下；`--locked` 在 B2 锁文件合入后使用。本表是执行入口，不是通过记录。

```bash
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
git diff --check
cargo fmt --all -- --check
cargo test --locked -p cell_storage -p db -p cell_project
cargo test --locked -p blueprint -p blueprint_editor -p ui_editor -p scene_editor -p cell_semantics
cargo test --locked -p math -p animation -p cell_core
# 旧 glTF 骨骼实验已按 ADR-0027 退役，保留通用动画 Web 检查
cargo check --locked -p animation --target wasm32-unknown-unknown
cargo check --locked -p input --no-default-features
cargo check --locked -p input --no-default-features --features ecs
cargo check --locked -p input --no-default-features --target wasm32-unknown-unknown
cargo check --locked -p input --no-default-features --features ecs --target wasm32-unknown-unknown
cargo check --locked --target wasm32-unknown-unknown -p cell_project -p blueprint_editor -p ui_editor -p scene_editor -p cell_editor
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo test --locked --workspace --all-targets
```

Feature 专项、真实浏览器和 GUI 命令在 B1/B2 验证矩阵中固定；不对互斥 feature 盲跑 all-features。
V1 逐能力核对 App 路由/Adapter/UI 声明；V2 执行综合序列：创建→导入→编辑→预览→保存→
复制→移动→删除→Undo/Redo→Checkpoint→故障恢复→关闭重开，覆盖三种领域和各支持后端。

每个工作包交付一个可审阅记录：问题 ID、实际源码基线、变更文件、兼容影响、
命令/结果、运行与视觉证据、未完成门禁、提交 ID。记录不复制整份日志，链接原始产物即可。
全部相关门禁通过才关闭；仅完成 S2a/S4a 的止损不能关闭完整 C02/C03。

## 11. 审计覆盖与首批实施顺序

| 审计项 | 工作包 | 关闭位置 |
| --- | --- | --- |
| C01 | S3a + S3b + S2b | I1 阻止继续损坏；I2 生命周期/重开 |
| C02 | S2a + S2b | I2 恢复代次与所有持久入口 |
| C03 | S4a + S4b | I2 外部内容接收 |
| C04 | S1 | I1 存储契约 |
| C05/C07/C16/C17 | R1 | I1 图/数值契约 |
| C06 | R3 | I1 几何预算与视觉 |
| C08/C09 | E1 | I1 目标与树不变量 |
| C10/C11/C12 | E2 | I1 完整 Diff 与排序 |
| C13 | E3 | I3 身份迁移 |
| C14 | R4a | I1 对外脱敏 |
| C15 | R2 | I3 效果与缓存 |
| C18 | R5 | I3 拓扑求值与真实导入 |
| C19 | E5a；后续 E5b | I1 能力准确；I6 Definition 增量 |
| Q01/Q02 | S5 / R6 | I2/I4 先确认契约/运行条件，再按证据关闭 |
| D01/D02 | S2b/S3 / P1 | I2 权威与不变量 / I5 测量优化 |
| D03/D04/D05 | E2 / P2 / P3 | I1 比较器 / I5 适配与依赖 |
| D06/D07 | A3 / R4b | I4 可发现入口与容量 |
| G01/G02 | A1 / A2 | 当前事实一致 / 负向依赖测试 |
| G03/G04 | B2 + B1/V1/V2 | 固定基线 / 实际平台与生命周期证据 |

**首批按以下顺序启动，后续不需要重做审计：**

1. B1 保存最小回归和环境信息，同时为 B2 固定工具链/锁文件准备独立改动。
2. 存储线先 S1，再 S2a、S3a、S4a；领域线先 E1，再 E2/E5a；运行线先 R1、R4a，再 R3。
3. 主整合线推进 A1/A2 与持久化 ADR；S2b/S3 原型和迁移夹具紧接 S2a，不等待低优先级文档全部整理完。
4. I2 关闭后开展 E3；R2/R5 可按自己的依赖提前。再开放 A3 写入验收、完成 R4b/R6，并测量 P1。
5. V2 持续积累每阶段证据，最后做跨阶段组合验收；A4 用固定任务检验 Astra 协作质量。
