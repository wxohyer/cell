# 三编辑器内存优先编辑与延迟发布改造方案

> 当前规则更新（2026-11-01）：后续编码遵守已批准的
> [项目内存权威、异步持久化与可靠恢复契约](architecture-contract.md)。
> Draft、Accepted、RecoverySynced、Saved分开表达；接受前完成必要语义与资源准入，
> 正常编辑不依赖写后完整回读。本文以下状态、接口和数字保留历史范围，与新契约不一致的
> 实施规则由新契约取代，不表示当前实现已通过新增验收。

> 格式代际说明（2026-10-04）：本文保留当时设计与数字；其中旧格式兼容、epoch 屏障和迁移方案已被[当前格式基线](format-baseline.md)取代，不是当前可调用 API。

> 历史状态（2026-09-23）：**当时已批准分阶段实施，生产路径尚未切换**。源码基线
> `codex/web-pinch-restore@86c04d5d`。适用于 Cell Editor 的 Blueprint、UI、Scene/Prefab
> 作者编辑；下文的接口、时间和恢复格式均为目标，不是现有能力。

## 结论与产品取舍

**建议采纳。** 字段确认或拖动松手，应立即成为 ProjectSession 内存中的正式作品修改，让画布、
Inspector、Undo/Redo 和同项目其他视图使用同一新状态。昂贵的全文编码、全项目关系扫描、内容
摘要、Publication Journal、Catalog/Session/Head 写入，放到手动保存或空闲自动保存的后台任务。
一个交互中的连续帧仍只更新可取消的 Interaction Draft；不能把整段打开文档期间的修改都称为 Draft。

“只在保存时校验”需要收紧为“**只在保存时做完整校验**”。每个正式命令仍需在内存中快速检查
身份、预期序号、权限、参数范围、局部领域不变量和操作预算；否则错误操作会污染 Undo 与其他
视图，到保存时才发现也无法指出是哪次编辑。跨资源完整关系、未变对象完整性、全文件编码/
哈希及磁盘前置条件可延后。保存校验失败时，内存作品及恢复记录保持不变，不报告“已保存”。

三个状态必须区分：**已在会话中接受**、**已写入恢复缓冲**、**已发布到项目**。即时回显不能
冒充已经落盘；小型恢复日志也不冒充项目 Head。进程强杀或断电可能丢失最后一次恢复同步后
的操作，这是不逐命令同步落盘的必然取舍，界面必须如实展示。

| 选择 | 编辑响应 | 崩溃后数据 | 判断 |
| --- | --- | --- | --- |
| 继续逐命令完整发布 | 受编码、校验、文件同步约束；大工程仍是百毫秒到秒级 | 最强，已确认命令耐久 | 不符合交互目标；局部优化仍值得保留作 Save 基础。 |
| 只改内存，等待手动保存 | 最快 | 进程崩溃丢失全部未存工作 | 不建议作为默认产品模式。 |
| **内存事务 + 异步有界恢复日志 + 手动/空闲保存** | 首帧和确认不等发布 | 可恢复到最近同步序号；正式版本由 Save 决定 | **推荐**，但需新增恢复、退出、外改和双版本协议。 |
| 每条命令同步刷恢复日志 | 比完整发布轻，但仍可能在慢盘/浏览器事务上卡输入 | 损失窗口最小 | 可作高安全选项，不作为默认热路径。 |

## 成熟产品提供的依据

- [VS Code 官方说明](https://code.visualstudio.com/docs/editing/codebasics)将未保存修改、后台
  备份、显式保存和延迟自动保存分开，未保存标记与异常退出恢复是不同状态。
- [Blender 官方恢复说明](https://docs.blender.org/manual/en/latest/troubleshooting/recover.html)
  区分 Save Prompt、保存版本与定时 Auto Save；恢复文件不等于最后手动保存的工程。
- [Unreal Recovery Hub](https://dev.epicgames.com/documentation/unreal-engine/recovery-hub-in-unreal-engine)
  记录最近事务并允许崩溃后重放，同时明确恢复记录不能替代 Auto Save；大型资源逐事务记录
  也可能快速占用磁盘，所以 Cell 日志必须有大小预算和压缩点。
- [Unity 6 保存说明](https://docs.unity3d.com/cn/6000.0/Manual/Saving.html)将场景修改与项目
  设置的保存范围分开；[Prefab 自动保存设置](https://docs.unity3d.com/cn/6000.0/ScriptReference/EditorSettings-prefabModeAllowAutoSave.html)
  可关闭，官方指出保存耗时较长时自动保存可能影响编辑体验。

这些产品的机制并不相同。Cell 采用“会话内存权威 + 可恢复缓冲 + 明确的项目发布”三层，
不照搬其文件格式或默认保存时长。

## 当前事实与架构问题

现有连续拖动和输入已有临时预览，慢点主要在**确认之后**。Blueprint、UI、Scene 的正式命令
最终都走 ProjectSession `prepare_command → apply_prepared`。每次已确认修改进入
`commit_change_set → persist_candidate_objects → commit_resource_state`，先发布成功才安装新
`ProjectResourceState`；`CommitWorkingCopy` 又是另一次发布。当前 dirty 只表示尚未形成正式
AssetRevision，并非内存专有。见 `project/src/history.rs`、`project/src/staging.rs` 和
`project/src/session_refs.rs`。

完整关系校验在准备与应用阶段各运行一次，当前候选关系路径还遍历项目领域根；未改资源也可能
参与对象读取、摘要和预算。UI 属性通常完整解码/编码布局、构造前后语义快照，提交后回读作者
文档并重建预览；Scene 提交后通常刷新场景快照、资源描述和 Browser 投影。Blueprint 已有部分
局部 Diff/投影，但仍完整编码作者 JSON 并等待项目发布。问题有三个放大层：**作者计算、
项目耐久事务、回显重建**；只删掉磁盘写入不能解决另外两层。

产品语义也待统一：现在各文档“保存”是 `CommitWorkingCopy`；菜单“保存项目”只是
`CreateCheckpoint`，其快照取已保存的 AssetRevision，不能等同于保存所有 dirty 文档。
关闭文档页签只关闭 View，dirty 工作副本因已持久化而可重开；切换项目目前没有针对内存作品
的阻断流程。这些行为必须随新语义一起改。

## 目标状态和统一命令链

```mermaid
flowchart LR
    I[输入意图] --> D[Interaction Draft]
    D -->|确认一次| C[Project Command 快速局部校验]
    A[Agent / CLI] --> C
    C --> M[ProjectSession 内存 Working Set / EditSeq / Undo]
    M --> V[三个编辑器局部投影与即时回显]
    M --> R[异步小型恢复日志]
    M -->|手动或空闲自动保存| S[冻结序号快照]
    S --> P[后台完整校验 编码 摘要 原子发布]
    P --> H[Catalog / Session / Head]
```

1. **Interaction Draft** 只覆盖尚未确认的一次手势/字段；取消不修改作品，也不进恢复日志。
2. **ProjectSession Working Set** 是本可写会话唯一的已确认作品权威，托管三个领域的类型化
   作者根、Catalog 候选、项目级 Undo/Redo 和 dirty 集合。View 只持有可重建投影。GUI、
   Agent、CLI 走同一 Project Command 和 Domain Adapter，不产生 GUI 专有写入口。
3. **恢复日志** 是从最后发布 Head 派生的候选重放材料，不可供正常查询、构建或其他进程当作
   已保存项目；只有持有写租约的 ProjectSession 验证基线后才能恢复。
4. **已发布项目** 继续由 Head/Catalog/Session/Content 与 Journal 原子发布协议负责；
   一轮保存把多次已确认编辑合成一次持久发布，保存中的新编辑进入更高的内存序号。

同一 ProjectSession 内的播放、预览和授权查询读取最新已接受内存状态；另一个进程、重新打开的
项目、资源包导出及对外分享默认只读取已发布 Head。导出/构建若需要最新修改，先提示保存或
明确选择“使用未保存会话快照”，不得悄悄把内存候选当作已保存工程分发。

### 快速临时序号与结果语义

每次打开可写项目创建 `EditSessionId`，每条确认命令分配单调 `EditSeq`；完整身份是
`(ProjectId, EditSessionId, EditSeq)`。命令带 `expected_edit_seq` 和目标作者 revision，
成功返回准确局部 Diff、Undo 状态和 `AcceptedInSession(seq)`。序号由 ProjectSession
分配，不靠控件 generation 或时间戳，也不因切 Tab 重置；重开得到新 SessionId。

现有 `ProjectRevision`、`ProjectDiff.from/to_revision` 和 `ProjectCommandStatus::Applied`
多处暗含“Head 已前进且结果耐久”。**不能悄悄将 Applied 改释为内存成功。** 新增明确的
会话编辑回执/序号；`Head.generation` 保留为 `PublishedGeneration`，仅保存时推进。
作者文档 revision、不可变 AssetRevisionId 与 EditSeq 各有作用域。保存回执给出
`saved_through_seq` 和新 Head generation；若保存期间出现更高序号，新编辑仍 dirty。

### 每条命令必须快，但不能跳过的工作

ProjectSession 立即检查命令 ID 去重、完整身份、权限、预期序号、对象存在、参数与大小预算、
可逆 Delta、领域局部结构不变量及受影响资源引用身份。Adapter 从已加载的类型化作者根生成
完整且可逆的**实际变化 Diff**；不得用分页查询冒充权威比较。普通单属性不复制全项目状态
或重新编码整个文档；尚不支持局部规则的结构操作先安全回退。

完整图编译、所有领域根关系遍历、未变 CAS 对象复验、JSON/XML/Scene 全文编码、SHA-256、
磁盘 Head/Content 前置条件和 Journal/Head flush 集中在保存任务。变更维护受影响根及反向依赖
索引；保存时仍对**冻结快照**执行与重开同等的完整不变量校验，不能沿用不完整关系证书跳过。

### 回显与任务调度

命令在 ProjectSession 内存应用后立即发局部回执。Blueprint 原位更新目标节点/pin；UI 原位
更新 LayoutDocument、保留 Widget 身份并只重布局影响子树；Scene 原位更新实体/组件投影，
TRS 不重建 SceneLoadPlan 或重新上传未变模型/贴图。未知 Diff、身份不连续或权限变化才回退
授权全量回读。显示中的 Interaction Draft 在确认结果到来前保留；确认失败只撤销对应覆盖。

Native 的编辑执行器不阻塞窗口线程；Web 将唯一 ProjectSession 放入 DedicatedWorker，页面只
持有 Draft 和只读投影。`spawn_local` 仍在浏览器主线程，不能作为 CPU 隔离。保存使用冻结的、
共享或一次传输的变更快照与独立后台发布任务；保存期间仍接受后续内存命令。单项目只允许
一个发布任务，后续 Save 请求可合并到最新序号，但不能吞掉已请求范围或盲重试未知结果。

## 保存、自动保存与崩溃恢复

| 事件 | 目标行为 |
| --- | --- |
| 文档“保存” | 发布所选资产及必须一起保存的依赖；其他 dirty 资产仍留内存并保持标记。 |
| “保存项目” / Save All | 原子发布全部 dirty 文档和项目元数据；成功后可选建立 Checkpoint。现有仅创建 Checkpoint 的菜单语义必须修正。 |
| 空闲自动保存 | 建议初值：最后一次确认编辑后空闲 **5 秒**，且无 IME/拖拽中的 Draft；走与 Save All 相同的完整流程。连续编辑的最长间隔建议 **60 秒**，在下一安全命令边界冻结保存；均可配置并以大工程实测调整。 |
| 保存期间继续编辑 | 冻结序号 S 的不可变快照在后台发布；S+1 以后继续响应且保持 dirty。失败保留内存和恢复日志；成功仅确认 ≤S。 |
| 关闭 Tab / 切 Tab | 不释放 ProjectSession 作者根、Undo 或 dirty；重新激活只恢复 View 投影。 |
| 切项目 / 退出 | dirty 时提供“保存 / 保留恢复记录并退出 / 取消”；明确丢弃另需用户选择。浏览器强制终止不能保证等待异步保存。 |
| 外部文件或其他 Tab 更新 | 编辑可继续显示，但暂停自动覆盖；保存以打开时的 Head/目标前像为前置条件，冲突时提供比较、另存或显式合并。 |

自动保存遇到尚未通过完整验证的中间作品、配额不足或外改冲突时不得循环忙重试；保留最近恢复
序号、显示具体错误并退避，下次明确修改或手动保存再尝试。用户仍可继续内存编辑；若恢复
缓冲也无法写入，状态必须升级为醒目的“本次会话修改仅在内存”。

保存范围需要在 Project Core 同时持有“上次发布状态”和“当前内存状态”，二者由**同一个**
Session 管理，不是编辑器私有的第二份作者权威。只保存当前文档时，从已发布状态和所选变更
构造持久候选；其他 dirty 不得意外标记为已保存。跨文档强依赖须在准备时列明“将一起保存”
的精确集合。大型导入的原始 Blob 可以先走有预算的临时暂存，发布身份仍等保存；资源包导入、
格式迁移、权限/政策等非日常属性操作保留专门耐久边界，不混入毫秒级编辑热路径。

一次保存冻结 `(base Head, S, 资产集合)`，先在后台完成完整验证，再以 base Head 和目标前像
为条件发布新 Head。成功后只推进该集合的已发布基线和 `saved_through_seq=S`，将 S 之后的
内存 Delta 留在 Working Set；若这些 Delta 已依赖被保存的旧值，Session 在隔离候选上重基并
核对原身份/序号，不能直接用保存结果覆盖较新的画布。失败或结果未知时保留全部内存命令与
恢复日志，先查 Head/Journal 结果，不自动重复发布。

恢复记录采用**小操作日志 + 周期性恢复快照**，与正式 Publication Journal 完全隔离：

- 日志记录项目/基线 Head、SessionId、连续 EditSeq、CommandId、目标完整身份、可逆类型化
  Delta、长度和轻量 CRC，以识别截断尾部；**不逐条编码全项目、计算资源 SHA 或 fsync Head**。
  大粘贴/导入引用有预算的暂存 Blob，不把几十 MiB 写进命令记录。
- 录入/刷盘由后台按时间或数量合并，建议初值最多 **250 ms 或 32 条**；内存接受回执不等待
  刷盘。状态区分别显示“未保存”“可恢复”“保存中”“已保存”“保存失败”；诊断信息保留
  最后同步的 seq N，不把内部序号塞进普通用户文案。
  恢复区由 ProjectStoreProvider/Storage Port 管理：Desktop 使用项目私有 `.cell/recovery/` 的
  批量 append/flush，Web 使用按 ProjectId 隔离的小型 IndexedDB 事务；不得由 Editor 自己
  写文件或把它混入 OPFS Content 镜像。存储配额不足要明确提示。
- 日志达到预算（建议初值 **64 MiB / 10,000 条**）或空闲时生成恢复快照并裁剪旧段；
  恢复快照不推进正式 Head，也不创建 AssetRevision。正式保存确认新 Head 后才按
  `saved_through_seq` 清理已覆盖的段；清理失败只留下可识别的重复记录，不允许重复应用。
  被恢复段引用的暂存 Blob 在保存或明确丢弃前都是保留根；`.cellpack` 不默认导出恢复侧车，
  整项目备份/导入也不能把别的设备的恢复记录自动重放到当前 Head。
- 异常重开先取得写租约并恢复**正式** Publication Journal，再识别基线匹配的恢复候选；
  在隔离内存状态中有预算地顺序重放，验证后展示“恢复 / 查看差异 / 丢弃”。损坏中段、序号
  断裂或外部 Head 改变时停止自动重放，保留原字节供诊断，不覆盖当前项目。
- 250 ms 是目标刷盘间隔，**不是断电零丢失保证**；实际可恢复到哪条命令以最后收到的
  `RecoverySynced(seq)` 为准。OS 强制断电和浏览器丢弃页面的最末尾操作可能丢失。

## 迁移映射与既有决策

| 现行契约 | 目标契约 | 迁移办法 |
| --- | --- | --- |
| 每次编辑 `ProjectRevision == Head.generation` | 本地 EditSeq 每次编辑前进；Head generation 仅发布时前进 | ProjectSession 增加独立 EditSeq/会话回执，再迁三个编辑器；不复用视图 generation。 |
| `Applied` 意味持久发布成功 | `AcceptedInSession`、`RecoverySynced`、`Published` 明确区分 | 新回执类型或显式 durability 字段；旧结果语义不静默改变，Remote/CLI 消费方同步迁移。 |
| dirty WorkingCopy 每次编辑都进 Head Session | Session 内存 Working Set；保存时编码，恢复日志独立 | 现有项目先按旧格式打开；新路径初期受 capability 门控，保存输出保持兼容格式。 |
| `CommitWorkingCopy` 保存单资产 | Save Document 发布该资产与明确依赖 | 迁移工具栏、快捷键和无窗口命令，共用保存准备/回执。 |
| `CreateCheckpoint` 充当“保存项目” | Save All 发布全部 dirty；Checkpoint 是独立可选操作 | 菜单和状态文案改名；检查点不再掩盖未保存作者修改。 |
| 每次命令后完整 Scene/UI/Browser 回读 | 从 Session 局部 Diff 原位安装，异常才全读 | Blueprint → UI → Scene 切片接入，对比旧权威结果。 |

[Editor 输入、Command 与作品权威契约](architecture-contract.md)的“确认一次 Command”、
ProjectSession 唯一权威和 Input 边界继续成立；其中把已接受编辑直接等同持久发布的文字，
以及 [ADR-0029](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0029-editor-input-command-authority.md) 对 Applied 的约定，须在批准后
以新 ADR 明确替代。[ADR-0022](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0022-project-publication-and-resource-lifecycle.md)
的正式发布/恢复保护继续用于 Save，不应被恢复日志旁路。
早期[单属性事务局部化设计](editor-property-transaction-refactor.md)和
[Web 蓝图局部编辑方案](web-blueprint-incremental-editing.md)默认“每次命令耐久发布”；
本提案若获批准，需更新其目标和未完成项，不能把已撤下的实验 Delta Journal 直接启用。

首期可让既有 `.cell` Head/Catalog/Session 格式保持不变：内存 EditSeq 与恢复记录是独立
版本化侧车，Save 仍调用现有 Publisher。若保存输出需要写入 `saved_through_seq` 等新字段，
则另立格式 epoch、旧读取器屏障、双读/迁移备份和回滚测试，不悄悄拓展旧 Schema。

## 实施顺序与交付门槛

1. **D0：基线与契约。** 固定本轮 `86c04d5d` 和三个编辑器的同工程样本，分别测命令计算、
   首帧回显、保存和恢复；写新 ADR、错误/状态及 Save 语义，明确 Remote 能力和格式边界。
2. **D1：ProjectSession 内存事务。** 用同一 Command/Adapter 建候选并原子安装类型化 Working
   Set、EditSeq、Undo/Redo 和局部 Diff；MemoryStorage 故障注入证明确认命令零正式存储写入。
   旧耐久模式只作迁移对照，不长期保留双权威。
3. **D2：保存与恢复。** 冻结序号快照、Save Document/Save All、空闲调度、小型恢复日志与
   截断尾部/未知发布恢复。Native/Web 的锁、外改、IndexedDB 配额和后台 Worker 一起验证；
   未达到恢复门槛时不默认开启内存模式。
4. **D3：领域逐一接入。** Blueprint 局部节点/Pin Delta、UI 持久树与保留式预览局部更新、
   Scene 实体/组件/资源描述增量投影。每切片比较旧完整领域结果、反向 Diff、Undo/Redo、
   同时打开多个文档和保存重开，最后切统一默认模式。
5. **D4：实际平台验收。** Native 大项目和 Web 项目分别测试连续编辑、保存中再编辑、异常退出
   恢复、外改冲突、Web 多 Tab、容量失败、慢存储与 UI 线程长任务。Remote Gateway 先保持
   现行耐久模式并显式标明能力；Deferred 请求返回 Unsupported，不能静默降级并谎称达标。
   服务器有同等会话 Working Set/恢复协议后再启用延迟发布，不能让远端浏览器独自成为作品权威。

每阶段对应一个可回退的提交；D2 的恢复与保存完整通过前，不切三编辑器生产默认路径。
本方案已获用户批准；编码仍以每阶段恢复、保存和平台门禁通过为生产切换条件。

## 验收指标与必须通过的情境

在锁定工具链、同机相同负载下，用 1,000/10,000 节点或元素的 Blueprint、UI、Scene 样本
和真实大工程各做预热后至少 10,000 次确认操作、至少 5 批独立运行，报告 P50/P95/P99 与
置信上界；原先每次持久发布的墙钟值保留作对照，不拿局部 CPU 时间冒充完整用户体验。

- 暖态普通单属性的 Session 命令计算目标 **P99 < 1 ms**；输入到可见草稿或局部回执目标
  **P95 ≤ 1 帧、P99 ≤ 2 帧**。Web 编辑期间主线程不得出现由 Project 同步计算引起的
  >50 ms 长任务；保存耗时单列，不以它阻塞后续编辑。
- 普通编辑到手动/自动保存前，正式 Publisher/Head/Content 的写入次数为 **0**；允许有预算
  的异步恢复日志。一个空闲周期最多触发一次全流程保存；手势不会被拆成多个保存版本。
- 同一命令在 GUI 与无窗口入口得到相同的内存作者状态、完整 Diff、权限结果和 Undo；
  保存后字节/身份/关系与旧流程等价。关闭 Tab 重开保持内存修改；切项目/退出有明确选择。
- 崩溃注入覆盖恢复日志每个帧边界、保存 Prepared/Applying/Head 边界、清理失败及保存期间
  新编辑。恢复最多到最后已确认同步序号，不重放已发布命令，不覆盖未知外改，损坏时保留证据。
- Web 验收在真实浏览器 IndexedDB/Web Locks/Worker 上进行；wasm 编译与合成输入不能代替
  指针、IME、保存失败和页面强制关闭测试。Native 验收包含实际磁盘项目副本和 GUI 时间线。

## 评审时需要定下的产品决定

1. **自动保存默认开启**：建议 5 秒空闲/60 秒最长间隔，执行正式 Save All；恢复日志始终开启，
   两者状态分开展示。若不希望自动创建正式资产版本，可改为“自动恢复快照”，但不应称已保存。
2. **保存范围**：建议工具栏保存当前文档，菜单“保存项目”保存全部 dirty 后再建立 Checkpoint；
   关联资源在保存前列明，不保留当前“只创建 Checkpoint 却提示已保存”的歧义。
3. **风险预算**：建议恢复日志 250 ms 批量同步、64 MiB/10,000 条上限；允许最后一次同步后
   的操作在强杀/断电时损失；UI 显示可恢复状态，详细序号只用于诊断。

上述三项按本方案默认值实施，并允许用户设置调整；[ADR-0030](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0030-memory-first-editor-authoring.md)
记录已批准的目标。在生产切换门禁通过前，现行耐久命令语义不变。
