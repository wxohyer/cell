# 长历史冷恢复的驻留计费与 Ready 验证复用

本文对应 `file-storage` 分支以 `896c40404e06aff27024feb48dc7b6fac35e7584` 为基线的
2026-11-05 修复。正式格式继续使用 Reference 4，Blueprint 当前 descriptor 及历史内容保持原定义。
验收对象为已有 600／700 节点、各保留 1000 项历史的正式项目保护副本。

两份已有项目已在同一冻结 Release 二进制上完成四个独立进程阶段，
逐步验证各 1000 次 Undo 和 1000 次 Redo。原项目完整文件校验通过。

## 已复现的根因

基线在最初 `Images::get` 的 Full／Delta 链恢复期间耗尽 256 MiB 的累计 Resident。
两个项目分别在约第 399／397 次转换被拒绝，转换预付占已消费 Resident 的约九成。
此时尚未进入原始操作原因的重准备，每个 Delta 均只执行一次。
基线进程峰值 RSS 约为 25／26 MiB。费用账本与进程物理驻留分别测量。

恢复链包含属性、移动、连线、创建、Pin 形状变化和删除。最初 430 项只是检查点的
最近一段。600／700 的完整作者版本（Image）登记分别还需恢复 1527／1627 个 Delta。
原转换费用把解码 DTO、比较与 codec 缓冲、paired Diff 行的宽上界和新根留存混在一起。
PinShape 与删除的 reducer 本身不生成 paired Diff，原公式仍包含该 producer 的行分配。

后续独立复现还定位到两个累积成本。

- 历史账本在私有候选中反复复制已独占的 AVL 路径，并对每次更新使用宽路径预留。
- 普通 WAL 每帧重新遍历旧作者版本（Image）登记、复核旧条目的相同端点与成员关系，并分配新的遍历载体。
  长 Undo／Redo 尾部还重新准备了本来已存在的原始 Entry。

具体分项保留在本机任务目录的 `baseline` 及各候选原始日志中。
中间候选的首个成功打开只说明其当时通过的阶段。

## 转换的峰值与留存

[领域 Working 合同](../../project/src/domain.rs)新增可选
`ProjectDomainTransitionUpperBound`。默认实现继续使用原完整收费。
Core 只读取通用数值与领域证明，源码中没有业务节点或外部库名称分支。

[同步转换接缝](../../project/src/transition_budget.rs)在 decoder／reducer 之前检查原 Hot
资格并锁定本次峰值。成功后按领域独立证明的新路径和 owning 值结算 Resident。
已有共享根的总留存只作为准入上界。解码失败、转换失败或候选根不合格仍按失败规则结算。
拆开的 reservation 没有完整同步生命周期，继续保守消费原预付。

Blueprint 按实际持久结构计算节点、Pin 身份、成员顺序、附属记录、连线和脏标记路径。
正向删除共享退休值，逆向重建仍计入恢复的 owning 值。创建、字段和移动也分别覆盖正逆方向。
默认或没有完整证明的操作保留原费用。

Stage 继续累计本作业实际执行路径的分配上界。PinShape／删除只在转换分支中删除从未执行的
paired semantic row／Diff 文本项。DTO、规则计划、校验、codec、COW 路径和实际临时对象仍计费。
原始操作准备仍生成并独立检查双向 Diff。

已验证旧 cause 的 native validator 有更窄的显式合同。它必须纯借用，不分配
DTO、JSON、候选根或 Diff。Core 仍检查原 typed producer 的 Hot 可行性，随后预付实际请求／
引用查找 Work 再执行该 validator。原始新 cause、Full、未知 Adapter 和未资格化路径继续使用
相应完整准备与预留。

## 实际分配的减少

- [历史账本](../../project/src/reference_format/history_ledger/map.rs)只修改私有候选的唯一
  Arc 节点。共享祖先、旧快照和校验 marker 保持原内容，实际共享后缀复制、新叶及旋转构造均在
  修改前预付。计费包括 Arc 布局与后来丢弃的旋转中间节点。
- [历史 walker](../../project/src/reference_format/load_history_walk.rs)的叶 Future 内嵌于
  已预付的完整 walker。叶的大小门和初始化 Work 保留，独立叶 Box 的重复 Stage 已消除。
  Ready 缓存 RuntimeTree Arc，叶要求同一 Entry／payload，分支要求同一左右子 Arc。
  缓存未命中时仍先支付真实树分配。
- Ready 的节点／Entry 去重使用同一作业的有界 epoch 表。只有完整帧校验、declared 审核和
  coverage 成功后才推进已接受代次。已裁剪条目不能从全局旧 cause 表取得当前成员资格。
- [终态回执](../../project/src/reference_format/load_state.rs)把原 owning decode 移入 Arc，
  消除再次深复制。独立 Save 证明对完全相同的 ResultIndex 对象先鲜读 hash，再借用已经严格
  解析的 carrier，仍逐项执行当前游标、范围、状态和引用校验。
- 主 content 单项的辅助 blob 集和空 blob 列表使用无分配路径，并保留原完整身份／长度验证。
  多角色输入继续执行唯一性、长度和排序校验。
- 最终审计排序借用的完整 ObjectRef，保留身份冲突检查，避免复制整个引用列表。

这些数值是受控布局上界及实际分配观察，RSS、CPU 时间和存储 I/O 另行报告。

## Ready 同作业复用

该路径遵循此前批准的 Ready 冷开统一鲜读审计合同。
[私有作业](../../project/src/reference_format/load_ready_audit.rs)绑定原项目、原 HEAD、同一
Storage 实例／类型及原预算身份。规则 epoch 在初始检查点与 Save 来源验证之前捕获。
初段仍独立验证检查点、实际历史 Save 后态及冻结 N，再允许普通 WAL 承接旧材料。

Adapter 的 Ready opt-in 默认关闭。Blueprint 的 epoch 来自实际不可变
PreparedEnvironment。该 epoch 还覆盖 owner-kind 派发、解析、转换、原因准备和语义规则。
同一 Adapter 指针须与 epoch、完整 descriptor/profile 一并匹配。

旧 Entry 的接收方绑定完整 EntryRef、原 Request／Delta／正反 Diff、原 owner／revision／
上下文和精确前态、后态、Saved 三端。只有闭合且不含外部资源引用、固定版本依赖内容（`pinned_content`）及辅助材料的原证明可以承接。
Ready 的旧材料承接不会产生“当前刚刚鲜读”的 marker。

普通帧的稳定 metadata、精确作者版本映射和先前已接受的历史成员关系共同限定批次证明。
作者版本（Image）登记的整批复用还要求上一批实际遍历已证明每一个声明 Image都具有闭合资格，且当前完整
Image Index 根相同。未知或非闭合域仍走逐项路径。
资格中断后不再推进新的批次信用，已经形成的最终鲜读义务继续保留。

新 Execute 的实际 cause 保持原完整准备。
Undo／Redo 的旧 moved Entry 只在原 prior 的正确栈顶、正确方向和完整 Ref 匹配时复用。
该帧仍鲜读原 Entry、Effect、原 Request、Delta 和正反 Diff。新 Undo／Redo 请求、actual Diff、
授权、作者前后状态、精确栈移动及 history 形状继续由原 `verify_frame` 校验。
错误栈顶和错误完整 Ref 仍拒绝。Full 类 cause、SavedAbsent 及未满足资格的来源
继续执行各自原校验；正文的 Full 表示不因此被排除。

### 最终封口

作业维护的精确义务包括检查点、实际 Save 后态、冻结 N、普通 WAL 及最后实际消费的
物理 Saved 材料。已经离开最终作者栈的 N-only 原因仍在义务集合中。
弱登记自身不会扩大成正文的强消费证明。

返回 Loaded 前按完整 ObjectRef 去重并重新读取、检查长度及 hash。
最后一个存储 await 再次读取原 HEAD 完整字节。
之后同步复核所有承接所依赖的注册规则 epoch／profile、各原接收 catalog／principal 的授权
与原因 validator、实际作者／Saved 根资格及现有 fence，通过全部检查后才返回作者会话。

对仅承接的旧材料，验证时点集中到最终鲜读。
两个阶段之间的短暂损坏若在最终鲜读前已恢复，可能不会被观察。
持续缺失、同长度篡改、完整身份变化、最后规则／权限收窄或 HEAD 变化必须拒绝。
现有单写者与回收保护继续承担其职责。

Intent、restart、pending 混合或不满足窄资格的场景继续使用原独立验证／恢复路径。
此实现没有跨 open 缓存或持久成功标记。

## 固定预算

| 维度 | Cold 原上限 | 单次 Hot 原上限 |
| --- | --- | --- |
| 对象访问 | 1,000,000 | 256 |
| 逻辑 I/O | 2 GiB | 64 MiB |
| Work | 16 GiB | 256 MiB |
| Stage | 2 GiB | 64 MiB |
| Resident | 256 MiB | 64 MiB |

常量和原池见 [Budget](../../project/src/reference_format/codec.rs)。
作业没有因 More、trim、Save、Undo／Redo 或新的 resolver 重置上述累计额度。

## 验收收据

冻结运行基线为 `896c40404e06aff27024feb48dc7b6fac35e7584` 加本次生产 patch。
当前 v10 Native harness 的 SHA-256 为
`ddde127f042ec0ac3394f33ce990efcbf46be882e111916731fbdb8e48a6c668`。
最终提交与 test-only overlay 合并关系由最终交付收据补齐。

| 门 | 实际结果 | 证据 |
| --- | --- | --- |
| 600 节点原项目副本 | 四进程全部退出 0；Undo 1000、Redo 1000；最终 Author/Saved 字节相等 | [完整摘要](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-long-cold-2026-11-05/600-lifecycle.json) |
| 700 节点原项目副本 | 同候选四进程全部退出 0；Undo 1000、Redo 1000；最终 Author/Saved 字节相等 | [完整摘要](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-long-cold-2026-11-05/700-lifecycle.json) |
| 原件保护 | 600 的 66991 文件、700 的 71779 文件完整 SHA 保持；使用 APFS 独立副本 | [来源与保护](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-long-cold-2026-11-05/provenance.json) |
| Native 定向测试 | Core 45、Blueprint 19、DB 10，共 74 项通过 | [逐项收据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-long-cold-2026-11-05/validation.json) |
| 真实分配 | 删除/PinShape/连线/字段/创建等正反向峰值、累计分配与返回留存符合各自上界 | 同上逐项日志 |
| wasm | 最终共享生产代码锁定编译检查通过 | 同上 |

600 的四个子进程为 17754、17856、19827、20200；700 为 17756、17861、19833、20212。
最终作者版本分别为 1600、1700，编辑游标为 3600、3700，发布版本均为 4，
历史均为 Undo 1000／Redo 0，dirty 为 false。
最终冷开剩余 Resident 为 38,720,208／20,972,478 B，剩余 Stage 为
130,220,814／64,345,396 B。各次打开和各轴的完整数值保留在本机 `report.json`。

本轮直接启动四个独立子进程，记录实际退出码和耗时，没有使用原父配方的
120／3600 秒超时判据。日志开启费用跟踪、多个样本并行，因此耗时属于功能验收窗口，
不宣称稳定性能分位数。测试复制源码曾遇到旧 mtime 导致的缓存 rlib，已核对内容 SHA、
触发对应 crate 实际重编后采用非零测试数量的最终收据。

实际长流程二进制由冻结生产源码构建。随后只合入在隔离验证源中通过的
`cfg(test)` 增补、测试签名与旧 peak 字段访问修正，生产逻辑字节未再调整。
最终 Rust 文件与该隔离验证源逐文件相等。

中间候选和跨候选诊断分别保留。v8 撤销终态供后半程定位的结果，不代替最终 v10 对原两份
工程副本的同候选四阶段收据。

补充的 Plot raw-visitor 分配测试在原基线与当前隔离测试中都返回失败。
`real_plot_raw_predecode_bounds_dominate_borrowed_projection_and_digest` 的原断言要求
visitor peak 不超过 72 B，两者实际均为 34,635 B，exit 101。
原始日志位于本机任务的 `v8-baseline-unit/plot.log` 及对应隔离 Blueprint 日志。
该补充失败原样保留，最终测试汇总须单列。

## 本机材料位置

本轮可控生成物统一位于 `/Volumes/App/codex/cell-cold-resident-20261105`。
`baseline` 保存原失败，`candidate-v10` 保存同候选四阶段，
`v10-isolated-regression` 保存隔离验证源及定向测试。
`v8-post-undo-v10` 保存跨候选后半程诊断，证据用途单独标记。
最终正式提交采用的文件、源码 hash、命令和运行结果由主交付收据索引。
