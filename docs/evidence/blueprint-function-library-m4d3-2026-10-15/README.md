# M4D3 编译参数、作者 Command 与原 ticket 参数捕获

2026-10-15。基线 `c73a4772`。本阶段接入 Core/Runtime/Editor/App 的同一 AuthorValue，
不建立新的作者正文、TypeTable、Source registry 或 Task FIFO。本阶段门禁已完成；实际日志及最终来源见
[manifest](manifest.json)和[source-sha256](source-sha256.json)。

## 行为与边界

CompiledLibraryCall 的冻结参数是编译派生 AuthorValue，并保留实际 Source 解析的参数类型。
借用预检先覆盖完整候选、metadata、spec/ports/default/effective parameter 实际复制份数，
再复制及归一；binding 1 MiB、Program bindings 4 MiB。参数只有 Named 的函数同样需要真实
类型来源，编译器加载它的完整可达闭包。Program 校验也预检参数布局，不依靠恰好出现的
Named 输入或输出。旧 scalar/buffer 适配器显式窄转换，拒绝复合参数。

Core 的整元组投影先扫描 inputs+parameters 的累计 bytes/nodes/depth/string，Runtime 用
实际 manifest 与接收表核验、预约复制额度之后，才物化两组候选。App 只从原 suspended
permit 一次领取两组，不再在 Runtime 之外另建参数副本。metadata 按完整 Source Eq 从
实际表取得 canonical key；实际运行值仍须具有接收表的规范身份。来源失效、Owner stop、
重复领取、原 FIFO 背压与额度回收继续走原 ticket。

作者 override 按实际 Definition 的 LibraryImport 地址完整验证、归一，成功才写单个
node property。库 default 的 Named 是库内地址；作者 override 的 LibraryType 不被当成
本地类型。完整和 incremental Command 使用同一入口；仅借 imports 的 confirmed scalar
replay 对复合值返回缺少上下文，交由实际作者 snapshot 刷新。语义 Diff 仍完整描述持久修改。
复制只改变本地 import 身份，外部 Type/Field/Variant/Port 身份保持；缺少真实来源的 imported
literal copy 拒绝。Definition 对所有 import defaults+作者 overrides 共计结构和文本预算。

## 验证记录

| 门 | 已取得结果 |
| --- | --- |
| 相关 Native all-targets | 757通过/0失败/0ignored：Core214、Definition107、Editor233、Runtime203 |
| 最后 Core 专项 | Native11与实际Chrome11通过 |
| 最后 Runtime 专项 | Native11与实际Chrome11通过 |
| Definition 作者合同 | 最终Native8与实际Chrome8通过；包括已登记同形 foreign import |
| Editor 作者/编译 | Native3与实际Chrome3通过；完整 Command/incremental/Undo/Redo/保存编码重开及真实来源 |
| 新冻结包正式 App | 最终审计修正后Native5通过；固定新封包及原票据 |
| 旧正式后端 | 原 scalar9、buffer9、typed7，Native25通过/0失败/0ignored |
| 共享平台编译 | App wasm all-targets通过；环境/LFS、依赖、格式基线、文档检查通过 |

all-targets 在最后两个审计修正前完成编译；最终 Core/Runtime 专项及 App 复跑单列，不把
旧日志说成新增用例或最后修正的同体执行。各重复运行不累加为 unique 测试数。

Core 深层压力使用 16 层单项 List 与 128 个共享 Runtime 分支，候选必须支付每份独立
复制的容量，少一个 node 或 bytes 不足时零 materialization。两方向 List 投影已使用
实际长度预分配，消除 Result collect 的额外容量。
Runtime 新回归建立完整 Source Eq、不同 Arc 的 metadata/receiver：旧 metadata gate 确实
拒绝，修正后实际 capture/take/stage/FIFO 恢复；不同 package pin 仍拒绝。实际 Value 的
canonical ptr 身份检查没有放宽。

Runtime 首轮9/10失败是测试搜外层错误文字；scheduler 后置预算检查改变外层 message，
但原结构化库 Budget/code/copy-control 原因仍在。最终断言更严格核结构化错误，保留
Host0、捕获空、复制占用0；没有修改预算或生产门。格式基线最初报告旧 metadata JSON
serialization review，因生产已改为先借用计费而删除该已不存在的 serializer 登记，未改协议。

## 实际封包与限制

正式 App 从实际 `.cellfn` 读取合同/模块，经过作者编译、Runtime manifest 和原票据调用
Native Wasmtime；不是 SDK body 或独立 probe 替代。固定 package canonical digest
`b8cc6eeec859617060b094dd51e4dc2de36f04c8d733bd75797c85044858e91b`，module SHA256
`de00507f92bc471fb43f21ff60a5aed5ca37d9848b5abfde2f819abded81f03c`，沿用
[上一阶段冻结记录](../blueprint-function-library-m4d2-2026-10-15/README.md)。
五项覆盖默认 Samples/Settings、owner-qualified 覆盖及中文/emoji、业务失败整组无写入、
来源失效原票据受控失败、Owner/Run取消后真实后端额度回收。短算法不冒充无限循环取消测试。

此阶段未开放新的 Inspector 复合表单，也没有新增 GUI 作者操作或实际 Native/Web 保存冷
重开；Command 保存编码回转不替代这些门。公开 UI constructor 持久归一与产品窗口继续
M4D4，M5发行/离线/故障/性能及历史完整 App 失败仍待收尾。
