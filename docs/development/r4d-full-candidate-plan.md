# R4D 完整领域候选实施计划（待审）

> 状态：**Proposed / 待用户具体审阅**，2026-10-29；基线
> `3128b08ca843fc8376828642469849fd647b0495`，目标 checkout 为 `86d3/Cell`。
> 仅规划下一片，不启动生产实现。具体合同见[架构提案](../architecture/r4d-bounded-full-candidates-proposal.md)。
> 已批准 R4D 总方向，不等于批准 DomainFull 新 wire、nonce、Scene root 或新 profile 数值。

## 1. 与当前已批准工作的关系

普通独立 Blueprint 节点、连线、基础 GUI 和受限属性的实际完成范围继续以各自交付记录为准；
本计划不重开、替代或扩大这些证据。[P4–P6 进展](large-document-p4-p6-progress.md)已明确
R4D 完整候选需具体审阅。已批准 P4-A0 后续、P5-A 只读准备、P6-prep 可按自身合同继续，
不以本稿审批阻断无关工作，也不借并行推进授权新持久设计。

第一可运行交付建议是共享 DomainFull 与 UI Builtin producer 同包收口。纯 codec 可先做
设计 review，不能独立宣称 UI 作者能力完成。Scene、Prefab、fragment 分片，不通配放开。
所有作者操作经原 Project Command；Native/Web 共用领域和会话权威，StorageHost 隔离平台。

## 2. 可先独立完成的只读准备

| 准备项 | 产出 | 边界 |
| --- | --- | --- |
| Effect 消费者盘点 | runtime/load/history/save/proof/closure/declared/authorization/transport/能力列表，逐处记当前用途 | 只读审计，不先加 serde 分支再等后续补闭包 |
| UI/Scene operation 与身份映射 | 正式请求参数、完整 Ref、节点/父边或 entity/component 分配表；factory 当前行为 | 保留完整 Data 模型；不建立简化树/JSON 或随机后重写方案 |
| 费用与 profile 评估 | 原 source/Archive witness 的实际读取、AST/snapshot/Vec/capacity/root/Diff 费用上界，失败点 | 不运行新 writer，不修改 Hot/Cold/History/CAS 额度；新数值标待审 |
| P5/格式登记影响清单 | closed Role/Effect 枚举与 source-binding 漂移点、真实强/浅边及 holder | inventory 不是完整 typed walker；根覆盖 BLOCKED，不提供删除集合 |
| 验收 recipe 设计 | 固定 source/CID/nonce/字节/Diff/entry/Saved oracle 与故障注入点 | 纸面 recipe 不是测试、运行或平台通过 |

[Effect消费者静态审计](r4d-effect-consumer-audit.md)已按9ce1a26e核对六变体闭集。
D1清单须显式包含load::verify_frame末尾Domain-only路径、双栈端点、state_with_prior旧
Settings形状允许列表、reference_session单delta Undo/Redo、history_ledger实际Full/source边
及change_set::requirements_for_history；同时覆盖save_replay、declared实际对象验证。
这些是具体实施/验收补点，未新增G0批准、writer或新profile。不能先写新effect、后补冷恢复。

## 3. 用户具体批准门 G0

以下决策需连同架构提案一起具体审阅；没有 G0 记录不进入 D1 生产修改。

| 决策 | 推荐提案 | 必须冻结的内容 |
| --- | --- | --- |
| 新持久 effect | DomainFull sibling，after→Full→RawBody，原完整 source 必填 | 字段/标签、严格拒绝、logical ID 重算、原 operation 形状 |
| 不兼容格式策略 | 单一新基线；用户已取消旧项目兼容，不新增兼容/迁移路径 | 明确版本/capability/Envelope 影响，旧 reader/writer 拒绝时点；保留旧材料 |
| Full 路由 | 默认关闭的精确 hook，typed 优先，合法 None 才显式 fallback | prepare/preview/accept 同准入；错误不能转全文绕过 |
| 局部身份 | 原 CID/project/author_binding/owner/before 绑定受控 nonce | 派生版本域名/编码/类型 namespace/稳定遍历；wire allocation 精确核验 |
| Scene root | 完整 immutable root，真实 schema，封闭空 delta 语言 | schema/version/transition 全拒绝规则、factory/canonical/size bound |
| Profile 与预算 | UI 原作者上限不变；新 UI 双 Diff、Scene 限定值仅建议 | 接受前费用模型、精确数值/拒绝边界、source witness 成本；不偷换 Cold |

提案中的 UI 双 Diff 合计 1 MiB、Scene 正文 1 MiB/实体1024/组件4096/depth128/request64 KiB/
双 Diff 1 MiB 均未批准；在批准记录和实测以前，不写成现行规范或能力保证。Scene fragment/
runtime 预算不能移作普通作者准备预算。若选择拆 descriptor 轴或新 source witness，重新列
范围和映射，不藏在最小 Full 包中。

## 4. 后续执行包与文件所有权

| 包 | 所有权/主要落点 | 接受标准 |
| --- | --- | --- |
| D0 合同定稿 | 新 ADR、本文及架构提案；批准后同步正式格式/生存登记 | G0 明确通过，版本、字段、ID、source、root、数值和拒绝政策可直接审查 |
| D1 共享 Core + UI 首片 | project domain trait、reference_session/lifecycle/owned prepare、reference_format schema/runtime/load/history/save/closure/declared；UI adapter/layout/factory/owning root | 同一原候选由 prepare 到 apply；真完整 reducer；普通 CreateAsset UI→树/text/StoredSlot→历史/保存/cold 继续写；全消费者与登记同候选 |
| D2 Scene 基础 | Scene adapter/full immutable root、canonical/bounded factory、ID 注入；Core 仅必要适配 | 无附件空 Scene 创建/保存/重开，entity+Transform 同 CID 复算；实体层级/TRS 全 Diff；不借 Inline opener |
| D3 Prefab | Prefab Adapter/factory/root/独立 profile | 单 root/根不可删/宿主路径与真实引用独立负例；本域保存/cold 后再报能力 |
| D4 Blueprint fragment | 正式 parser/identity mapping/原 reducer、显式 full profile | 全 Node/Pin/edge/handler/ref 映射、原 CID 一次分配、一事务及完整保存/恢复 |

共享 Core 一次一包；实施时可依仓库约定把独立审计/验证交子代理，但必须明确文件所有权，
避免同时改同一文件。主代理整合并复核原始证据，不由实现者的“已完成”代替验收。
D1 不拆成有新 effect 却缺冷恢复/闭包的可发布半成品。D2–D4 各自未通过继续 Unsupported。

## 5. 去重验收矩阵与退出门

先按锁定 toolchain/Cargo.lock、`--locked` 和验证矩阵准备候选；生成物统一放
`/Volumes/App/codex/cell-r4d-followon-20261029/`。以下是未来门，当前全为 NOT RUN。

| 门 | 必须观察的事实 | 证据边界 |
| --- | --- | --- |
| G1 静态/编译 | fmt、受影响包/调用方、共享 wasm、docs/diff、格式与 P5 source-binding 登记；全 Effect/closed Role 消费者枚举 | 不能用编译/登记通过宣称持久语义或 P5 根覆盖完成 |
| G2 独立领域 oracle | 同完整 source/context/nonce 运行原 reducer，对比 canonical after 与正反 ProjectChange 原字节；大于公开 Query 一页仍完整 | 不用分页查询、snapshot 自比或只看语义摘要替代 |
| G3 原子作者与身份 | preview/apply 同候选、maintenance/history yield 工厂仅一次；一 Command 一 entry/一次 author revision；Undo/Redo 原 IDs，新 CID 不复用退休 ID | Draft update/cancel 不改权威；typed→Full→typed/Full 保留所有已确认修改 |
| G4 准入/预算/权限 | 完整 Ref/owner/revision、循环/根删除、Grid/Dock/Content、只读/撤权/陈旧 source、unsupported 引用、body/request/Diff/History 超限 | 接受前拒绝，正文/历史/选中 Saved 不变；完整依赖发现不能过滤为空 |
| G5 no-op | 原正文相等、双空 Diff、依赖/domain/Complete；同值零历史与真变化分开，覆盖最大 revision/Unicode/相关浮点位 | 仅显式 opt-in；不得把所有 setter 同值视为 proof |
| G6 Save N/tail M | freeze N 精确 revision.content，Full tail M 原 entry/nonce；Checkpoint/Preserve、UndoSave/RedoSave、scope/新 born requires_SaveAll | Author/SelectedSaved/Published 分开核；dirty 随当前 selection，不重写原 cause |
| G7 冷恢复/持有 | 两次真实自然 CP/latest proof；完整历史顺序/身份；Native 新 PID 与真实 Chrome IndexedDB 重开继续写 | 仅 decode/open 成功不算通过；精确 Saved 和 latest proof 原材料不丢 |
| G8 去重/取消/Unknown | 原 CID 重复/异参/详情退休，接受前取消、返回时撤权、迟到 Applied、原 plan Unknown 续接 | 受影响故障定向复验；不换 CID 重发，不遗忘终态 fact |
| G9 损坏拒绝 | Full body/nonce/source/Diff/codec/owner/length/new_objects 改坏在安装前拒绝 | 原材料保留；不能通过清历史/旧格式 fallback 恢复可写 |
| G10 真实入口 | 同候选 Native 文件、真实 IDB、Host/实际 CLI 普通创建→编辑→历史→保存→新进程冷开→正常关闭 | 路径/commit/包 hash/CID/原日志分别绑定；测试进程重开不冒充实际 CLI 新进程 |

UI G2/G4 至少含 Overlay、Anchor、Linear、Grid/Dock 冲突、Content 单内容与父边重设；
Scene 加 entity/Transform 联合身份、完整 TRS/层级、非法外部资源与无附件 root。Prefab/
fragment 只在各自执行包加入独立 oracle，不因 D1 通过继承身份正确性。

Native/IDB/CLI 可以在同一最终候选统一验收，避免每个 setter 重跑整套不受影响 R3 故障矩阵；
继承证据必须列基线与未变理由，新失败/未解风险才扩大验证。GUI、真实输入/Draft、视觉、
渲染与 Web GUI 留单独阶段；本片报告中明确未运行，不能称完整产品或全部 R4D 完成。

## 6. 停止条件、交付与可回退边界

新增 wire 未批、费用无保守 upper、完整 Diff 不足、nonce 不可精确复算、真实 full root/
Saved anchor/闭包任一缺口未闭，均停止相应新 producer；继续无关已批准工作。超预算稳定
拒绝，保留已有确认修改。版本或身份策略改变先重审，不用小样通过抵消缺口。

每包交付说明记录源码/候选绑定、实际开放 operation/profile、关键拒绝、编译/测试/真实
Native/IDB/CLI/视觉分层结果、原失败及未验门。一个提交对应完整可解释边界；正式格式、
生存登记与有效能力按同候选同步。提交不自动构成用户对下一重大格式调整的批准。

当前仅提案文档；本轮未改既有代码/文档/登记，未运行测试、check_docs、编译、应用或
浏览器，未提交。审阅由主代理复核后递交；G0 以前不启动本计划的新生产实现。
