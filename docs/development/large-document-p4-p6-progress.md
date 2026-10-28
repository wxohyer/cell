# 大文档 P4–P6 批准计划与进展

2026-10-29。批准源码基线：`cb2e7972`，checkout `/Volumes/App/worktrees/86d3/Cell`，
分支 `codex/large-document-p1`。合同编辑开始时 git status 为空。该基线已包含蓝图界面 V3，
本次没有重跑历史验收；V3 的限定 Native 交付及 Web/其它能力边界见
[交付记录](blueprint-ui-workflow-v3.md)，正常能力仍按[R4 矩阵](large-document-p3-r4-capability-matrix.md)。
本页是本次批准计划和首片启动账本，不是 P4/P5/P6 完成记录。

## 1. 已批准顺序与边界

先同步并独立提交本次合同，再按文件所有权并行 P4-A0、P5-A 只读准备、P6 外围证据账本；
共享 Core 一次一包，R4D/E/F 继续分片。根本约束见
[实施计划](large-document-authoring-implementation-plan.md)与
[设计](../architecture/large-document-authoring-and-storage-design.md)。

A0 Full reader 可提前，不再等待整体 R4。A1 生产 Blueprint 页仍依赖相关 R4D producer、
稳定 Node/Pin/owner、精确 Saved、原 CID/Save tail/恢复与读取权限，以及 A0 协议；具体
新 role/version/格式映射先审。B1 专门接 R4C 的 Catalog/Folders/Archive 三层根，B2 按域接
相关 R4D/E/F，C 从 A1 起逐消费者闭合；D0/D1 容量仍需相关 R4E 与所有必要消费者。
P5-B/C reader/维护与真实删除门不因准备提前而开放。P6-core 与 P6-gui 分账，final 仍要求
两者及 P4/P5 前置闭合。GUI/属性/渲染当前后置，PreviewDocumentSync 继续暂停。
三条 prep 首片后，R4D 下一唯一 Core 写包记为 NEXT：受限普通独立 Blueprint 的 title/enabled
及 scalar value；须核正式 producer/codec/历史与保存恢复，不按 descriptor.property_set
名称盲放 Library/Shared 或其它属性能力。该片尚未实施/验收，不改变当前能力。

当前 Blueprint 正文 32 MiB、单 delta 4 MiB、正反 Diff 8 MiB 不变。100 MiB 总项目含附件、
单正文、canonical 导出、大值和媒体是不同目标行，不能提升一个限额便声称容量全开。
本批不新增 writer/格式/配额/容量/真实删除，也不把只读准备记为生产页/GC 完成。

## 2. 三条首片（合同冻结时均未运行）

| 首片 | 实施边界与产物 | 后续片 / 明确不计入 | 当前状态 |
| --- | --- | --- | --- |
| P4-A0-1 ConfirmedAuthor Full read job | 仅原 author_root_lease 当前已有 working_copy；复用原 Session 和权限，每次核旧根授权/lifecycle；单调累计请求/逻辑字节/max_full_bound，同步 materialize 前后观察取消；受限、默认关闭 | A0-2 再做精确 Saved 与更多来源/消费者；首片不新建 Saved 凭证/wire，不宣称物理分页、同步中途取消、精确实际 encode、生产页、容量或 GC reader 保护 | NOT RUN；源码/编译/测试/真实后端收据待实施登记 |
| P5-A-prep1 当前 inventory / 只读规格 | 当前 22 Role / 21 typed、边与 holder 静态 inventory；可选真实 Native CAS 单 ObjectRef 字节探针；列 retained union/oracle 正负例规格与报告字段 | root_coverage=BLOCKED、deletion_authorized=false；单对象 hash/type 探针不等于闭包展开、全根覆盖或 P5-A 完整退出；P5-B/C 与真实删除继续关闭 | NOT RUN；inventory/探针/独立 oracle 的实际完成状态待登记 |
| P6-prep1 外围证据账本与 validator | 定义 gate/候选/输入/构建/artifact/测试/执行/后端收据、继承/影响分析与状态；只读验证结构/关联和明确请求的现有字节 | 不执行命令、不认证构建来源；历史 binary 只有 recorded hash 无 actual file 时 artifactBytesVerified=false；不改旧 verifier、不把账本准备称 core/gui/final 通过 | NOT RUN；首版 schema/示例/validator 与自身验证待登记 |

OperationContext 当前为 cancel/priority/byte_budget，没有 deadline；deadline 是目标能力，
首片标 NOT_SUPPORTED。全局预算目标含 work/I/O/pages/dependencies/decoded/resident/temporary，
A0-1 仅报告自己实际可观测的计数，不能以估计 bound 冒实际物理/encode 成本。
未来 A0-2/A1 的 source/anchor/作业累计预算与取消目标见
[根读取合同](../architecture/document-root-read-contract.md)，实际调用者门见
[十类消费者清单](p4-document-reader-checklist.md)。

P5 当前 anchor/R3 fact/detail 已实现，当前图及真实删除缺口见
[生存期合同](../architecture/project-object-liveness-contract.md)。prep1 不复制 HistoryLedger
作独立 oracle，不以 generic 字符串扫描、HEAD 前后相等或 writer lock 证明全图/reader 安全。
未来 P4 role/schema 必须继续登记，未知/缺块/身份冲突/不完整 lease 均阻断删除判断。

## 3. 证据、继承与候选核验

外围账本关联输入快照 → 构建原命令/工具链/profile/features → artifact hash/实际字节核验 →
测试 binary/精确名单 → 执行原日志/退出码 → Native/IDB/CLI/GUI 收据。分别记
inputs_verified、executed、functional_pass、runtime_pass、gui_pass；缺证据维持
NOT RUN/BLOCKED，记录 hash 不等于读过 artifact。旧工具保持
[既有窄职责](acceptance-candidate-verifier.md)，不运行测试、不认证构建来源或产品通过。

继承必须绑定原候选/收据/断言、当前 delta 与受影响路径、继承理由/审核人及未覆盖轴；
原首红和替代收据同时保留。蓝图 V1/V2/V3 的 Native 局部门不能升级成实际 CLI、真实 IDB、
Web GUI 或其它领域通过。未变化路径可继承既有证据，公共 Input/Command 等变化按影响补门，
不为新 HEAD 机械重跑全部历史，也不自动继承全部门。

性能先冻结硬计数、profile/数据/冷热/机器负载/测量终点与仪器覆盖，再做交错配对 run；
Input/Draft、Command、projection/ACK、flush/CP/Save、read/materialize、前端整窗与
renderer/GPU/present 分层。wall span、逻辑 payload、Storage API 字节、净对象增长、物理
分配、RSS/Wasm heap 分开；缺仪器记 unknown，不能用 bound/成功 payload 冒实际测量。
GUI 回显属于后置 P6-gui；暂停的 Preview/刷新成本如实计入整窗总量，阻塞时保留归因与
BLOCKED，不删慢样本/扣成本求通过，不因此恢复优化。

## 4. 本次合同交付状态

合同覆盖实施计划、设计、root reader、十类消费者、对象生存期、候选 verifier 外围边界及本页。
编译、测试、Native/Web/CLI 运行、GUI/视觉与真实删除均 NOT RUN；本文不将任何未来门标 PASS。
本批运行生成物目录为 `/Volumes/App/codex/cell-p4-p6-prep-20261029/`，合同工作记录在
`contracts/`。静态审查、check_docs/diff 与独立提交由主集成线复核后另记；未提交不冒称提交。
