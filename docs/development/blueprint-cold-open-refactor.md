# 冷恢复代码整理与峰值内存优化

## 基线与目标

本轮固定基线为 `8790c6ad82d653eb766f2b59cd8eb322b983b771`，其
[CI 41825254361](https://github.com/wxohyer/cell/actions/runs/41825254361)已完成正式
100／600／800 全部四阶段冷开、独立重建 600／800 后复跑、228 项 Native 回归、
16 项真实 Chrome 测试及 wasm 检查。与更早版本的同输入对照证明打开耗时和 CPU
改善，但 800 档峰值 RSS 略升，不能据局部分配减少认定峰值内存已经改善。

`refactor/cold-open-memory-20261104` 同时处理代码可读性和真实峰值内存：减少重复
实现，按职责拆出状态验证，在完整校验后的最后使用点结束临时所有权。本文在本轮
验证前固定改动与验收范围；候选是否通过及 RSS 变化以该候选自身 CI 和原始收据为准。

## 首轮测量与追加收敛

首轮候选 `13303b6fc534936762f008d5b8a0e1b8e6fb90cd` 的
[CI 41835503019](https://github.com/wxohyer/cell/actions/runs/41835503019)及独立工件审计
已通过原正确性范围。同输入对照中，600／800 的峰值 RSS 中位数仅下降约 1.86%／0.76%；
800 样本范围仍有重叠，600 打开中位数增加约 0.46%。因此首轮只视为已验证的整理，
没有据此宣布峰值目标收敛。

追加改动针对更早的大临时对象：Blueprint opener 复用既有 pretty 输出计数器，完整
序列化借用的正文并精确计长，去掉只为得到长度而进行的 DTO clone 和正文 Vec 构造。
原 `count_encode` 与完整遍历保留，真实 `full_clone_calls` 随删除的工作自然减少，
不伪造旧计数。原 MAX 拒绝和后续索引／签名／预算顺序保持；内部 serializer panic
的诊断前缀沿用现有计数 helper，不声称不可恢复 panic 文本逐字相同。

Full 事务验证在完整比较后释放旧 canonical，冷复用分支在全部权限、依赖、no-op 和
revision 检查后释放不进入历史结果的临时正文。追加候选须再次完成原完整 CI 与同输入
比较；新的 RSS 结果以对应完整提交为准。

## 第二轮结果与第三轮峰值定位

第二轮 `c1f6a0e0fea1ba77dd5c0bacfc9196dcee4120cf` 的
[CI 41845810477](https://github.com/wxohyer/cell/actions/runs/41845810477)通过原全部
正确性门，打开后的 full clone 次数从 9 降到 5，decode 24 次与 full validate 68 次
保持。但同输入的 600／800 峰值 RSS 中位数分别增加约 1.66%／0.65%，两个规模的
全部候选样本都高于对应基线的最大值。因此不能把减少 clone 视为峰值目标已经达成。

独立诊断分支的 [CI 41853950200](https://github.com/wxohyer/cell/actions/runs/41853950200)
使用上述提交原正式 ELF、原 800 输入和原子进程校验，直接记录分配与释放事件。
精确活跃堆峰值为 65,428,559 B，出现在打开约 4.32 秒时；这个数不是 OS 峰值 RSS，
带 profiler 的耗时和 RSS 也不作为性能验收。诊断代码只留在诊断分支。

峰值时，Storage 原始缓冲与 Blueprint `Base.original` 各持有三块相同来源的正文，
大小分别为 761,307、761,299、761,654 B。源码中，opener 先从借用正文 `to_vec()`，
随后 Core 又将原 Vec 移交 baseline；这三对缓冲可合并的正文载荷共 2,284,260 B。
完整历史的 Value、SemanticNode 和 Diff 仍有当前职责，不据此删除或延后必需校验。

第三轮只调整以下三个有分配证据的位置，实际 RSS 收益仍须由组合候选 CI 验收：

- Full 冷恢复在原完整正文与 canonical digest 校验后，通过默认兼容的 shared opener
  将紧容量的不可变原文交给 Core baseline 和 Blueprint Base 共用。旧借用入口保持，
  不支持共享的 provider 仍委托旧方法；输入有多余容量时走原拥有式路径。共享的是
  字节，不是根身份；`encode()` 仍返回独立 Vec，完整编辑、Undo 和 Saved 语义保持。
- 单 operation 历史构造使用单元素 Vec，避免首个 `push` 默认留下四槽。原保守四槽
  预算表达式保持；新增原生分配测试打印实际元素大小、分配次数和字节数，不能仅凭
  linker 合并后的泛型符号认定分配类型。
- 正反完整 Diff 均需追加固定四项，用 `reserve_exact(4)` 预留，减少增长导致的空槽。
  通用 Diff、节点深复制、条目顺序和按真实 capacity 计费保持，没有节点类型白名单。

新共享 Arc 和完整 Core Body 壳在创建前预付；Blueprint 的上界与留存计量包含共享
元数据，并继续保守计入原正文全部容量。没有通过抵扣旧正文收费或放宽预算制造收益。

## 代码职责

| 位置 | 职责与整理范围 |
| --- | --- |
| [Desktop Storage](../../storage/src/desktop.rs) | 同步共用打开文件与同一 FD 的 metadata 获取，保留各调用点的路径检查、取消和长度判定顺序 |
| [Web Storage](../../storage/src/web.rs) | 共用文件值、目录和缺失的判定，避免为只判断目录的调用构造无用 metadata |
| [Hybrid Storage](../../storage/src/web_hybrid.rs) | OPFS 父路径按原顺序直接迭代，去掉临时组件 Vec；Content 的权威与 fallback 顺序保持 |
| [历史账本](../../project/src/reference_format/history_ledger.rs) | 共用 Fact 校验、最终 Value 构造和计数更新，保留不同入口的错误文字、预付和原子替换顺序 |
| [账本 stepper](../../project/src/reference_format/history_ledger/stepper.rs) | 调用相同同步规则，保留需要跨步骤存活的拥有所有权的计划 |
| [冷恢复入口](../../project/src/reference_format/load.rs) | 保留 Image／Entry 解析、WAL 顺序恢复及最终会话装配 |
| [StateRoot 验证](../../project/src/reference_format/load_state.rs) | 从原 load 文件移动三个状态验证函数，保留私有调用路径和原受控 Future，不增加异步包装 |
| [Blueprint opener](../../editor/blueprint/src/incremental_adapter.rs) | 复用既有 pretty 流计长；共享紧容量原文，保留旧拥有式入口与完整编码语义 |
| [正文投影](../../project/src/working_document.rs) | 私有 Owned／Shared 表示保留 Vec 访问接口，字节共享不合并根身份 |
| [单操作历史构造](../../db/src/operation_history.rs) | 为已知单元素构造恰需的容器，保留通用 push 入口和原费用 |
| [节点正反 Diff](../../editor/blueprint/src/incremental_adapter/node_insert.rs) | 按固定追加数量预留容量，完整通用 Diff 与顺序保持 |
| [Full 事务](../../project/src/transaction.rs) | 完整比较与规则复核后，结束不进入输出历史的临时正文所有权 |

同步 Runtime 和 Save 的账本 transition 改为借用原事实数组，避免仅为遍历复制整份
计划；原预算预收保持。可续接 admission 仍须持有自己的计划，不能视作旧版删除。

## 临时数据的存活范围

释放点都位于原最后使用之后，不提前跳过完整正文、当前权限、身份或来源校验：

- Full 正文的临时 canonical 编码完成长度及 hash 比较后，只保留已计算的长度，
  在 typed root 解码前释放正文，减少两份大对象同时存活。
- exact 历史／当前正文完整比较后释放当前临时编码；旧编码仍按原资格用于 Saved
  acted proof 移交，不能提前丢弃或变成跨作业缓存。
- 每个 StateRoot 的物理目录、Saved 读取缓存等在原最后一次相关读取后结束所有权。
  EntryReuse 仍留到后续回执读取完成后的当前规则复核；账本、完整闭包及输出状态
  保留到各自的验证完成点。
- 完整逆向 WAL 链先照常验收，再从 Vec 尾部借用最旧帧，完成回放后 pop。顺序仍为
  旧到新，避免让已处理帧存活到打开结束，也不把拥有正文的帧移进跨 await 的局部变量。
- 最终 Saved 和历史已拥有需要的不可变根后，释放验证期载体，再构造运行态历史
  投影；投影确认完毕后释放临时对象批。

所有释放都只改变真实对象的存活范围，不退回 Stage／Resident 已消费费用，不重置
原总作业预算。预算余额、allocator 分配请求和 OS 峰值 RSS 是不同指标。

## 清理与保留的依据

删除的是合并到共同入口的重复实现、只为判断目录而构造的 metadata，以及不再需要
的临时容器和复制。原测试名称与断言保持，失败记录继续作为历史证据。

默认 Storage 条件读取用于已有同步／异步后端兼容；Hybrid fallback 用于当前 OPFS
缺失或 stamp 失配；独立 Saved 证明、当前权限复核和错误分支仍属生产路径。这些
代码都有现行职责，不因名字含有 fallback 或 legacy 而删除。

本轮不改变当前 Reference 格式、API 权威边界和领域扩展方式；类型无关规则继续遵守
[存储解耦契约](../architecture/storage-type-independence-contract.md)和
[项目内存权威契约](../architecture/project-memory-persistence-contract.md)。

## 验收

[冷开 workflow](../../.github/workflows/cold-open-convergence.yml)绑定本轮分支，比较
基线改为完整 `8790c6a` SHA。原 S0 harness、比较脚本、精确测试清单、预算和超时
保持。工作流额外把原比较报告中的逐次 raw 指标、来源与二进制绑定只读输出到日志，
便于在下载环境不可用时仍能复算；原完整工件继续归档。先执行整个变更集的固定工具链 rustfmt，再进行实际构建和回归。

候选须独立完成基线的 20 个生命周期冷子进程、228 项 Native 回归、16 项真实 Chrome
及 wasm；600／800 同输入 ABBA BAAB 各跑 8 次，两个版本各 4 次。另保留原格式、
预算、文档和测试脚本门。语义通过不自动等于峰值内存优化成功：需独立报告实际
`open_ms`、逐次 user＋system CPU 时间与峰值 RSS 的中位数及全部样本。

第三轮额外执行 10 项明确列名的回归，覆盖共享指针、最后所有者释放、独立根身份、
默认 provider、容量 fallback、原错误与预算拒绝、完整编辑／Undo，以及单 operation
的实际分配和可逆历史。每项先以 `--exact --list` 核对唯一名称，再核对实际执行一项
且通过；新测试与原精确 48 项清单分开保存，不改变旧清单或用新测试补足旧测试计数。

比较命令和证据格式沿用[性能对照说明](blueprint-cold-open-performance.md)，将其中
基线 SHA 替换为本轮的 `8790c6ad82d653eb766f2b59cd8eb322b983b771`，候选设为本轮
已提交的完整 SHA。CPU／RSS 覆盖整个新子进程，包括完整正文核对及退出；OS 页缓存
未控制，不构成冷磁盘、GUI 或 600／800 浏览器性能证明。
