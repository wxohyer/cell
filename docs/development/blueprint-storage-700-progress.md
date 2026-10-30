# 600～700 节点蓝图存储实施记录

2026-10-30。实施入口：[设计](../architecture/blueprint-storage-700-design.md)、
[分阶段计划](blueprint-storage-700-implementation-plan.md)。本页记录实际执行，
不以阶段工具完成冒充产品性能或容量完成。

## 1. 基线与授权

用户已授权从 S0 开始实施，模型分工为 Astra/high 处理设计和困难问题、
GPT-6.1 Sol/high 编码、GPT-6.1 Sol/low 测试、GPT-6.1 Terra/high Computer Use。
原源码基线 `d7d6913c`；设计与执行边界独立提交为 `241b8dd9`，生产源码未因此改变。
开始时原有八份文档已完整保全，生成物根为
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s0`。

项目和领域作者文档只支持各自唯一当前格式，不增加旧 reader、迁移或双写。
所有项目在任务生成物目录创建，不打开、转换或清理用户旧项目。

## 2. S0 证据口径

S0 的退出是输入、指标、工具来源冻结，旧候选实际结果和首红可重复；不要求旧候选先通过
最终 700 节点目标。否则写放大或恢复缺陷会让 S1/S3 永远无法开始。
正式逐节点造图发生拒绝时，保存此前成功状态、原 CID、游标、请求与错误，后续门标明
被前置阻断。补充 seeded 规模图只允许经当前 codec 和正式创建事务，必须独立标记其
初始历史差异，不冒充逐节点造图成功，也不只在优化候选中清空历史。

无窗口 runner 的 accept、作者读取和 flush 是不同计时边界，不能称 GUI 确认到回显。
目录扫描及 oracle 物化在相应操作计时外；单命令 flush 归因实验不能替代正常合批。
内部编码次数、Storage 调用、活跃内存峰值或物理块未接仪器时写 unknown/null，不填零。
小样本只报告原始数据，不报告稳定 p99。失败诊断正常完成不等于冷开通过。

## 3. 当前运行环境

环境采集为只读；原始命令、退出码与输出位于任务根 `s0/*.json`。

| 项目 | 已观察结果 |
| --- | --- |
| 工具链 | Rust/Cargo 1.99.0，锁定 workspace metadata 可读 |
| 设备 | Apple M4 MacBook Air，16 GB；GPU/Metal 信息仅设备枚举，不代表渲染运行通过 |
| 浏览器 | Chrome 156.0.8078.74；PATH 未发现 chromedriver/wasm-bindgen-test-runner |
| 环境检查 | 首轮 exit 1，LFS 未实体化；随后从本地 cache checkout 957 项，clean blob hash 全与 index 一致，复验 exit 0，无资产内容变化 |
| 文档冻结 | check_docs 987 Markdown 通过，diff/新增文档尾空白通过 |

LFS 缺失未作为核心无窗口数据路径的通过前提，但 EUI 实际应用验收前仍须完成实体化检查。
Web 和 GUI 尚未运行，不能从 Native 编译或无窗口结果继承通过。

## 4. S0 首轮 Native 采集

新增 opt-in `editor/blueprint/tests/blueprint_storage_s0.rs`，使用真实 Blueprint Adapter、
正式创建模板、Desktop Provider 及 Session Command，不改生产预算、格式或历史策略。
Release r1 no-run 通过（291.33 秒），未执行已知缺少子进程超时的首版。
r2 补齐超时、原子运行目录、完整请求日志、操作后态 oracle、分阶段现有 codec/Definition
计数、冷开游标/历史/Saved 核对，再短重编；binary 名单精确为主基线和冷开子测试两项。

运行 `baseline-r1` 的 100 节点样本 exit 0（58.353 秒），99 次正式构造及 12 组编辑通过，
父进程释放 Session/Provider 后的新 PID 正式可写打开并继续一次标题修改，子进程 exit 0。
它不代表 kill 后恢复、系统冷缓存或 GUI 可编辑。原始 `baseline-r1-result.json`、
stdout/stderr 和 `baseline-r1/100/events.jsonl` 位于任务生成物 `s0` 下。

| 观测 | 单轮结果与限制 |
| --- | --- |
| 初始规模 | 100 节点（含 ready），226 Pin，8 类节点，初始边/route 为 0；canonical 96,345 B |
| 逐节点构造 | 99 个样本，accept 中位 16.96 ms，最大 26.90 ms；单步 flush 中位 405.55 ms，最大 521.25 ms |
| 普通字段/移动 | accept 约 0.92～1.47 ms；不代表 UI 确认到回显 |
| 连接 | accept 约 25.93 ms；delta 83,008 B，配对语义 Diff 约 364,020 B |
| Pin 增长 | accept 约 56.43 ms；delta 82,724 B，配对 Diff 365,261 B；观察到完整 encode/clone/validate |
| Save | 两次 Preserve 约 377.53 / 404.06 ms |
| 新 PID 打开 | 单次约 3,761 ms，超过建议单次参考 3 s；样本不足，不能声称 p95 失败或通过 |

语义断言通过不表示性能门已达标；上述是每操作单独 flush 归因实验，尚无正常合批实验、
5×200 分组样本、GUI/IDB、route/高连接度矩阵。大规模补充样本另见下文。

### 4.1 正式逐节点 600 目标的首红

同一 r2 binary 的 `baseline-600-r2` 实际运行 58.307 秒，exit 101。总节点数达到 124
（ready 加 123 次成功创建）后，index 124 的下一创建返回 Rejected：
`result detail unique logical bytes; compaction/backpressure required`。
该请求 cursor 保持 123，无新增文件/CAS，完整作者仍可读；正文 118,744 B，目录逻辑
字节 42,778,416 B。造图首红及完整请求已保全，后续 12 组、保存/冷开均被前置失败阻断。
这是产品准入拒绝，不是超时或 runner 编译问题，不把诊断正常记录算作样本通过。
`baseline-700-r2` 独立运行 56.629 秒，exit 101，在相同 index、节点数与诊断处拒绝。

初始历史未清空、未插入 Save 改变主配方，预算也未提高。正式 700 将独立复现；
补充 seeded 大图只用于测量该规模上的局部操作，明确不同初始历史，不代替此首红。

Astra 只读核对 123 条 terminal 引用：Request 与 actual Diff 去重共 16,712,836 B，
其中 Diff 16,570,077 B、Request 142,759 B，距 16 MiB 上限只剩 64,380 B。
最新成功 actual Diff 为 248,538 B；graph_record、attachment_record、全 node_order 的
JSON 重编码分项约占 96%。实际 CP 已覆盖 51/76/95/111，均不重锚/退休结果详情。
这不是 checkpoint 未运行；不通过调大 cap、清空历史或插入额外 Save 修改主配方。

### 4.2 正式创建模板补充大图诊断

r3 增加显式 `CELL_S0_CONSTRUCTION=seeded`，由真实 ProjectCreationTemplate、当前 codec
和正式创建事务生成 100/600/700 节点；初始作者历史为零。r3 把初始无修改 Save 的合法
Validated 误判失败，三个原始收据保留为工具断言首红，不冒充产品失败。
r4 仅在 dirty=false 且 cursor/revision/history/Saved 精确不变时接受此 no-op Save；
非空 Save 仍要求 Applied。相应三组 12 编辑、Save、独立新 PID 打开与继续编辑均通过。

| 观测 | seeded 100 | seeded 600 | seeded 700 |
| --- | ---: | ---: | ---: |
| 初始 canonical B | 96,345 | 570,921 | 665,818 |
| Pin 数 | 226 | 1,365 | 1,593 |
| 连接 accept ms | 35.01 | 140.47 | 157.93 |
| 连接新增 CAS B | 475,117 | 2,659,414 | 3,096,419 |
| Pin 增长 accept ms | 65.14 | 317.00 | 384.69 |
| Pin 增长新增 CAS B | 477,369 | 2,661,708 | 3,098,703 |
| 新 PID 打开 ms | 369.00 | 2,006.92 | 2,400.41 |

700 节点连接的 delta 为 568,794 B、双向 Diff 为 2,499,190 B；节点创建的新增 CAS
为 3,303,898 B。相对 100 节点，拓扑载荷约放大 6.74～6.90 倍；普通字段/移动载荷
保持固定。700 的连接 accept 观察到 Definition clone14/validate24、document decode4/
encode1；Pin 增长 clone29/validate60、decode6/encode3。计数有嵌套，不相加冒充独立调用。
逐组原始指标为任务目录 `s0/seeded-r4-metrics.json`，不视作足量延迟分布或 GUI 数据。

可重复入口如下，每次使用全新运行名；正式模式是默认值，seeded 必须显式指定：

```bash
CARGO_TARGET_DIR=/Volumes/App/codex/cell-blueprint-storage-700-20261030/s0/build \
CELL_S0_RUN=unique-run-name CELL_S0_NODES=100,600,700 CELL_S0_EDITS=12 \
cargo test --locked --release -p blueprint_editor --features memory-first-authoring \
  --test blueprint_storage_s0 -- --ignored --exact blueprint_storage_s0_native_baseline --nocapture
```

只读汇总工具 `scripts/blueprint_storage_s0_report.py` 的 `--run-root` 与 `--output` 均限在
任务 s0 目录内，拒绝输出覆盖和路径逃逸，保留失败、unknown 和未运行状态。独立 Sol/low
工具 QA 已验证真实报告和负例；它不运行产品或修改项目。汇总文件不替代原始日志与源码指纹。

### 4.3 长负载首红与 S0 Native 收口

同一 r4 binary，seeded600/700 分别请求 1000 次编辑，在计划的 Save500 前各自发生产品
拒绝：600 接受 32 条后在 index32 `pin_shrink` 拒绝；700 接受 29 条后在 index29
`connect` 拒绝。均为相同 result-detail cap 诊断，cursor 不变、拒绝新增 CAS/文件为零。
保留作者分别 570,991/665,822 B，目录逻辑字节 42,045,648/39,490,390 B。
余下编辑、Save500 和冷开未运行，不称完整 1000 条通过。长负载与短矩阵的 Save 时点不同，
只用于各自配方的首红比较。原始与整理收据见 `s0/seeded-long-r4-metrics.json`。

S0 的限定 Native 基线现已收口：配方、指标边界、构建指纹、100/600/700 实测及长负载
首红均已取得；不是产品门完成。GUI/Web、完整声明操作、route/高连接度/大值分组及充分
分布采样仍未测，后续对应阶段继续补齐，不能从本轮绿色语义断言继承其通过。
最终单文件 rustfmt、文档、diff 和报告工具检查通过，r4 与实际运行后的 Rust/Cargo
指纹一致，未修改生产源码/格式/预算。LFS 实体化不改变资产 clean blob。

## 5. 首个 S1 修复边界

根据真实首红，先做 `node_create` 的局部作者成员根、可逆插入 delta、完整局部 Diff，
跨过原 index124 并验证创建后继续改属性/移动、Undo/Redo、保存和冷回放，再接其它拓扑。
必须一起消除完整 graph_record、attachment_record 和全 node_order；不能只减少其中一项。
Working 的 materialize、base_image 和 typed graph views 同片支持新增/退休成员，避免
创建成功却无法继续编辑或保存漏节点。共享 Core cap、结果保留与 Save 节奏不在此片修改。
持久顺序前提使用稳定 NodeId 邻接/末尾锚，不能只冻结 Working 内部 ordinal：后者不在
canonical GraphData 中，Save/冷开后会重建，可能与历史值漂移。全 Definition Node/Pin
身份索引也必须随当前增删、退休和参数 Pin 变化更新，不能只依赖 cold 基数集合。

NodeDelta、移动、声明/Library/embedded 既有规则保持能力边界；QA 七种节点不是新产品
能力上限，完整 S1 候选仍须覆盖所有现有合法创建。单一新 schema 的具体字段与解码分派
经 Astra 复核冻结后再实现，不增加旧文档兼容或允许不完整 Diff。

### 5.1 S1a NodeInsert 内部候选合同

以下 delta2/schema1 是首轮内部候选，已被第 5.3 节的出生身份合同替代；不作为当前格式入口。

在 `702b6609` 上开始编码。局部插入 r1/r2 已完成编译和下述定向功能测试；
预算接线仍在实现，尚未达到首片退出条件。Astra 复核的局部载荷为：
`schema_version`、asset、完整 graph Ref，以及 node_insert 中完整原请求、正式默认节点、
可选 presentation、before_count 和前一个稳定 NodeId（空图为 None）。只追加到当前末尾，
逆操作核验完整局部记录、末尾和实际附属后退休；不能把 undo 本身当作任意删除权限。
内部 ordinal 不写入 wire；跨 Save、冷开及 create A→Undo→create B 必须保持顺序一致。

版本映射采用最小必要变化：standalone Blueprint descriptor 的 delta_version 从 1 切为 2，
canonical program v1、working schema v2、Project Reference v3 不因正文未变而一起升版；
Library/embedded 的版本和准入边界不变。最终 standalone decoder 不接受旧 topology
node_create 载荷，也不按失败回退旧 parser。未变的字段/移动/其它拓扑仍是该当前 codec
中的明确变体，不是旧项目兼容入口。具体反例、registry 和消费者在同片核验。

此片由同一代码 owner 整合 Working 当前成员、创建规则、delta decoder 和旧 create 路由，
不并行改相同文件。字段/移动快路要能编辑新节点，encode/materialize 输出当前成员；
先取得可编译内部片，随后覆盖全部合法创建和恢复链，不能把七种 QA 模板当产品能力上限。

### 5.2 初轮功能门与新增预算边界

r1 Release lib no-run 通过；新插入、property、拓扑全模板 oracle、wire 和部分 typed
回归通过。五个旧会话 fixture 在初始化调用废弃 `create` API 时 Unsupported，尚未进入
业务断言，原首红保留，不恢复旧 reader，也不将它们记为通过。随后正式 Provider 的
`property_reference_oracle` 四项及普通属性保存/重开链一项通过，作为实际业务补证。
r2 只补局部 family 准入归一、完整新增 family 与原完整 oracle 相等、pretty 编码六支、
真实 Comment/冻结绑定负例和 100/700 相同局部载荷路径断言；精确六项新测试加四项
topology 均通过。来源、完整名单与原始日志在任务目录 `s1`，不将这些拼作最终同候选通过。

Astra 审查确认，仅增加 collection stats 不能证明新索引已预付：原 Reference forward、
Undo 和 cold transition 并无新 COW/退休元数据的独立预收。因此首片增加窄 opt-in 合同：

- `requires_transition_budget` 默认 false；旧 Adapter 保留原 validator/编码顺序与收费。
- opt-in root 必须返回缓存的 transition 三轴 upper 与整个当前根的 retained upper；
  在执行 validator/reducer 前从同一原 Budget 预收，缺失、额度不足或超过单次 Hot profile 均拒绝。
- forward 只预收，沿原唯一 `history.prepare_execute` 执行；Undo/preview/cold helper
  预收后只执行一次 transition，安装前核候选根。失败不退款，不新增预算池。
- Hot 64 MiB resident 仍只约束本次新增分配；整个 typed root 的保留上界单独比较原 Cold
  resident 数值 256 MiB。这是新增准入合同，不能把原 per-op 64 MiB 偷换成总根上限，
  也不宣称不影响所有大文档。新上界不授予额度、不等于 RSS、不保证完整冷恢复闭包能装入余额。
- Blueprint 的 cold opener 显式完整预付，不填写虚假的 snapshot metrics 或启用 retained
  省费；旧 UI 等 metrics 结算路径保持原状。root/native 上界从真实结构与缓存计数推导，
  不用正文大小任意乘数代替退休槽和 COW 实际成本。

上述 API、真实分配上界、较大合法文档边界与原配方重跑仍待共同冻结和测试；在完成前
不将首片或 700 节点容量标为通过。格式守卫仅为已有预算常量提取维护精确 source profile，
不改变 Role/Envelope 或降低未知声明、别名、常量篡改的拒绝要求。

### 5.3 联合预算门与跨冷开身份首红

联合 r4 dev 构建与源码指纹一致，43 项精确测试通过：Core transition18、opener5、原
metrics8，加 Blueprint native2/insert6/topology4。此时仍未运行 Release 性能配方。
随后正式 Provider 身份 regression 的 hot case 通过，fresh Provider case 实际失败：
create A→Undo→Preserve Save→释放 Session/Provider→新 Provider 打开，以新 Project CID
重发原 semantic request_id，在回退的作者 revision 上 Accepted 并复用了 A 的 NodeId。
该首红为产品身份缺陷，不是 fixture；原日志 `s1/joint-r4-identity-1.*` 保留。

修复不依赖永久驻留墓碑、扫描全部历史或扩 CID 配额。新增无权限含义的 prepare 数据上下文：
project、asset、原 ProjectCommandId 和原 ProjectEditCursor；Core 正式 prepare、preview 与
cold cause 只从真实原请求重建。纯 byte/no-op 无此上下文可继续默认行为，新节点创建则必须
显式取得上下文，不能拿客户端 semantic request_id 冒充 Project birth 来源。

NodeInsert 新增必填 birth（原 CID 与 source cursor），NodeId 派生纳入 CID、cursor 的 session/
seq 及原完整图身份、请求和作者基线。schema 改为 2，standalone descriptor.delta_version
改为 3；canonical program1/working2/Project Reference3/Library/embedded 版本不联动。
只支持新当前 decoder，明确拒绝此前内部 delta2/schema1 候选；QA 项目重建，不增加兼容。
新增身份 API 不调用 publication revision.next()，避免为内存编辑引入新的发布版本溢出条件。

S4 后续即使退休结果事实，也不得重新开放旧 CID 作为新命令；同一作者 epoch 的 cursor
不可复用，恢复/Discard 若安装较旧作者状态须有新 epoch。出生键不是 CID 幂等协议的替代品。
真实 GUI palette 仍走 Project Command；不修改临时 NodeData/绘图模型构造，纯 EditSession
只增加必要的显式上下文入口，不为这项修复改写无关 Draft 和旧格式数据。

联合 r6 dev 编译、52 项定向预算/插入/语义回归及两项正式身份用例共 54 项通过，
原 fresh Provider 身份首红转绿。完整源码指纹一致；这还不包含 Release 原配方跨越，S1 未完成。

### 5.4 Release cold-100 首红与 Native 同作业复用

r6 Release 原 formal100/12 完成造图和全部操作，冷子进程在 419.68 ms 返回 decoded
resident BudgetExceeded；600/700 依赖立即停止。完整 r6 binary 已保全在 `s1/artifacts/r6`。
同源码 dev 在全新副本复现，原件全文件 hash 前后不变。截止拒绝，transition 738 次收费
123,921,592 B，typed cause prepare420 次收费82,311,816 B，opener11 次收费35,429,713 B。
这些是累计费用，不是 RSS；未通过的打开不能当作快速冷开。

只读对照排除“当前 WAL 尾更长”：两边冷开前均 covered107/last113、六帧尾。
局部载荷确实减少了造图期自然 CP，但两次 Save 后覆盖边界相同。真正回归是 typed upper
由 None 变 Some 后，metricsNone 的 Blueprint 不再满足原 cause 缓存资格，重复验证已闭合历史。

r7 只恢复闭集 Native 资格：现有私有完整验证 Cause、exact Entry/原Request/birth、
same adapter/codec/source、鲜读 hash 与当前权限均保留；Native 数值不授语义信用。
BP 显式只读 validator 成功无候选/Root/Diff/JSON/全局留存。原 UI metrics 和 Full 路线不变。
五个数值门及三个真四 WAL Native 复用/缺材料/同长损坏/validator撤销用例通过。
但同原件新副本仍在开根 escrow 拒绝：resident need3,623,824 B / remaining1,270,459 B。
此时 transition435 次累计159,558,390 B、prepare216次60,431,166 B、opening8次26,033,643 B。
原件仍全 hash 一致；没有以新样本替代失败。

r8 进一步仅修 `replay_typed_cause` Native metricsNone 成功结算。原 A/Hot 峰值、work/stage
及失败烧费不变；输出必须唯一 ApplyDomainDelta，原 decoded Value 移动而非新 clone，
用现有 projector 计真实新双 Diff/label/requirements/Arc/Vec shell；run 已消费的 resident 不退。
没有新留存的 resident 峰值预留自然返回。未知 adapter、UI metrics、direct/forward收费及cap不变。
新增五项成功/失败/输出形状/峰值/旧分支费用用例通过，与 native cause 八项共13项通过。

同 r6 原件的新副本 dev cold-100 转绿，打开约5.74秒（仅诊断耗时），核完整作者/ID、
Saved字节、session/cursor、history counts及继续标题编辑。原件全文件hash无变化。
原始证据在 `s1/diagnostics`、`diagnostics-r7`、`diagnostics-r8`；r6/r7首红完整保留。
r8 随后完成下述 Release 正式原配方复验，副本正确性与各规模产品结果分别登记。

### 5.5 正式 600 造图跨越与旧 wire 首红

r8 Release formal100/12 全链通过，运行约 54.22 秒，新 PID 冷开约 686.26 ms。
formal600/12 完成全部 600 节点构造，跨过 S0 的 index124 详情账本拒绝；随后编辑
index5 的 connect 被 `bounded transition exceeds original Hot profile` 拒绝。
cursor 保持 604，拒绝没有新增文件，目录逻辑字节约 39.23 MB，作者正文 570,922 B。
700 按前置失败停止，没有以 seeded 成功代替正式造图与编辑。原始运行收据为
任务目录 `s1/s1a-formal-{100,600}-r8-result.json`，600 运行约 376.35 秒。

connect 仍使用旧完整 topology 候选，其完整图/附属记录和 Diff 的费用真实超过原 Hot
限制。本轮没有增加 cap 或降低该完整候选的收费；它是后续 S1b 局部 wire 的明确边界。
S1a 只能按“逐节点构造、保存与恢复”的子门验收，不代表完整 12 编辑矩阵通过。

### 5.6 扩展回归与单资产 shell 上界

r9–r11 扩展验证发现并修复三个本片回归：Library 无上下文创建应保留 Unsupported
边界；相同 native-size 缓存不应触发额外路径复制；节点属性归一后的 family 和 Pin/payload
开销必须完整预付。已有 move no-op fixture 同步当前正式操作列表，未降低作品断言。
大 Print 的配对 wire 确实超出原快路界，保持正式 fallback；没有修改生产限制强行走快路。

Core 新增由 `ProjectChangeSet::from_domain_delta` 所有者维护的纯数值
`project_domain_delta_shell_upper_bound`，直接覆盖私有容器、label、requirement、scope、
schema/domain 等真实 shell；Blueprint 以合法 label 上限 4096 分别预付三轴。不构造 dummy
ChangeSet，不把 delta wire 乘数当私有对象大小。4 个 owning golden 覆盖 27 种构造组合、
ASCII/UTF-8 label、真实 sizeof 和 checked 溢出，均通过。

r11 精确组合 22 项通过；公开属性 oracle4、格式集成5、move no-op10、正式属性冷开1、
身份2，以及 `cell_project`/`blueprint_editor` 的 wasm 编译通过。完整 Blueprint lib 运行
134 通过、10 失败：9 项在旧初始化入口 Unsupported，另 1 项 function package import
预期 RecoveryRequired、实际 Internal，在独立 `702b6609` checkout 原样复现。
它们不记作通过，也不作为本片新缺陷；基线对照位于 `s1/baseline-702b`。
以上是各次指纹绑定的结果，后续源码改变不能自动继承整套绿色。

### 5.7 600 构造子门冷开与集合所有者费用

r11 Release 另跑明确标记的 construction-only600（EDITS=0）：600 节点创建及 Save
完成，冷开在 resident escrow 预留 189,468 B、只余 164,922 B 时失败，约 378.53 秒。
该子配方不代替前述失败的 12 编辑矩阵；700 仍未运行。全新副本 dev 复现，原件全部
文件 SHA 前后相同。此时 checkpoint 已覆盖 last600，未遗留 WAL 尾；失败不是遗漏 flush。
诊断累计 transition 2087 次 171,316,424 B、typed replay 889 次 41,467,503 B、
opener3 次 15,321,517 B、boxed future1783 次 20,126,200 B。这些是累计费用，不是 RSS。

原 NodeInsert 的 COW 数值按统一最大树高与固定分支尺寸过度保守，累积消耗了共享 Cold
额度。r12 改由 `blueprint_definition::author_collections` 提供只读、无分配的浅布局上界：
使用私有 Node/Slot 的实际 sizeof 和每棵树的缓存高度，区分插入、已证存在的替换和删除；
批量 Pin 插入对第 i 步高度最多增加 i 的情况计价。所有可能的旋转中间分配仍同时计入
stage/resident，深堆和外层根由调用方另付，不提高 cap、不返回已消费费用。
Blueprint 将节点插入涉及的 11 类真实树更新逐一接到该接口。

r12 首轮编译发现三处 tuple 泛型调用拼写错误，已定点修正，首红 stderr 保留。
修后 r13 三库 dev 编译通过，集合8、NodeInsert7、topology4 共19项通过；实际分配
统计受上界覆盖，100节点声明84/实际76分支，700节点声明102/实际69分支。
相应浅分配上界分别13,483/16,129 B。Astra 只读复核插入/替换/删除数学界、批量闭式、
已存在 key 前提与具体布局，未发现容器 helper 内的 clone、iterator 或 dummy 分配。

同一 600 原件的新副本冷开仍失败，已越过原 typed-cause 点，到
`reference_resource_save.rs` 的 canonical typed body escrow：resident 请求9,200,272 B，
当前scope仅余4,903,650 B，其他轴足够；原件全部文件 SHA 前后一致。
此请求为正文570,921 B对应的既有 `bound*16+65536` 峰值，并非已经累计扣除此数值。
3次此前成功的同类调用实际累计 resident 4,858,491 B；不能把峰值预留当作重复消耗，
也不能为了通过本样本直接删减该预留。Save闭包与同作业验证复用的边界继续只读分析。

r13再完成身份2、move10、公开属性oracle4及正式属性保存冷开1，共17项，定向合计
36通过/0失败；三库共享wasm检查通过，仅计编译。Core文件与r11逐SHA相同，原Core
定向结果按来源继承，不称新执行全库。受改Rust fmt、文档988、格式基线、P5来源绑定
及diff检查通过，源码守卫无变化。未新跑Release600/700；不能将600 cold记为通过。
原始证据位于 `s1/diagnostics-r11-construction-600`、
`s1/diagnostics-r13-construction-600`、`s1/r13-target-summary.json` 及
`s1/joint-r13-final-source-confirmation.json`；编译首红仍为 `s1/joint-r12-compile.stderr`。

### 5.8 已验基础提交与 S1b 开发输入

局部 NodeInsert 基础已独立提交为 `07a75a87b67f49b058e54b0e0b6a40af1cf076da`。
提交前文档988、diff检查通过，27项生产Rust来源逐SHA与r13候选相同。
这是可回退checkpoint，600cold仍失败，S1整体及最终交付继续未通过。
原S0 dev诊断binary以APFS clone保存在 `s1/artifacts/r13`，SHA为
`d8bbc59acc80ed551bf7c6afe4ea58eff965858f5a1e2c931660175ab91db3b2`。
后续格式切换使用同配方新建当前QA项目，不为保留首红复现增加旧格式reader。

Astra与Core复核确认，r13拒绝前作业已累计接近原Cold resident上限，末端Save并非
唯一来源。保存证明的两个fresh resolver及多次真实canonical工作可作为S3优化输入；
现有峰值不能凭本样本删减，普通checkpoint或再写Full也不自动消除保留历史的原因验证。
只读分析保存在 `s1/save-cold-r13-analysis.md`，不是已实现修复或600通过证据。

现按计划4.1开始S1b的B1：Program-only当前wire索引、借用迭代器与统一物化出口，
尚未切换连接producer或descriptor。App的route显示DTO已改用新的显式iterator消费，
只读索引候选B1-r1已完成BP编译：新wire4、原wire/insert/property/topology23、公开
属性oracle4及正式Provider属性保存冷开1，共32项通过。三库共享wasm、格式基线、
文档、P5来源和diff检查通过。随后正式默认feature的`cell_editor --lib cargo check`
通过；App测试包`--no-run`预热约4分31秒后仍在依赖代码生成，主代理为优先推进关键
修片而中断，收据exit -2，非产品失败；输出和缓存保留、Cargo/rustc已停止。
实际read lease与高连接度下的局部字段费用保持门尚未完成，不以现有green推论全B1
或连线新producer已通过。App收据在 `s1b/app-prewarm-*`。

B1显式预付冷constructor及旧full-topology重开所需索引费用：累计建树stage与最终root
加瞬时路径resident分别计价，不靠原shape余量承接新增索引。当前property_set的统一
“可能重建”峰值预留仍待密集图验证；若已证实际为NodeDelta的小字段因该项被拒，
必须保留为能力回归，只有证明原局部delta/Diff各门不会fallback后才能免去该项。
原始收据位于 `s1b/b1-r1-tests-summary.json` 和
`s1b/b1-r1-final-source-confirmation.json`。这些不是GUI/浏览器或600cold通过证据。

B1-dense-r1随后确实捕获该费用回归：合法600节点/3585Pin/2985边，正文1,713,160 B；
小Float修改实际产生NodeDelta，完整document codec0，但预留stage92,796,525 B超过
原Hot64MiB（work92,805,645、resident4,232,928 B）。该exact回归exit101，源守卫无变。
这是新增B1候选的准入问题，不能归为用户超限输入，也不因前述32项绿色而忽略。
原始 `s1b/b1-dense-r1.*` 保留；下一修片只在预先证明局部载荷各门必不过时排除重建
预留，未知情况仍保全额，不调整原profile或用上界推断新的producer行为。

B1-r2–r4已完成最窄Float.value修片：Program现有payload map用8字节
`NodePayloadFee`缓存native与Float compact字节，checked转换且双target编译期布局
断言，不扩大共享NodeImage或非Program布局。仅有限Number、固定两参数的Float.value
请求在当前node16KiB、delta64KiB、paired Diff128KiB、no-op proof64KiB四门均证明
通过后免wire重建预留。预检不遍历旧标题，不构造family/作者JSON；原producer、授权和
四个门本身不变。其它属性仍保守，不能据此声明所有高连接度小字段能力已保持。

相同dense首红转绿：r4 work374,268、stage357,850、resident296,382 B；相较原
stage92,796,525 B仅移除被证明不执行的重建锁峰值。新增serializer负例首轮用了无
namespace的`extra`，构造失败未进入数值门；r3定点改为`blueprint.extra`，原错误保留。
r4另核普通同值prepare及is_noop_action确会执行两次cache计数，显式预付两遍工作，
不是借旧family余量。P2严格区分cache真实改变5次替换与完整Fee相同4次替换。

本片连同共享wire rule/完整record Ref前置，去重47项相关测试通过；r4两项重跑不再
加总。r4三crate wasm共享检查通过，仅计编译。Source guard无变；格式、文档、
P5和diff门通过。紧凑证据为 `s1b/b1-r4-final-candidate.json`；四门数学合同为
`s1b/float-value-preflight-proof.md`。B2新wire producer、最终App read lease/窗口、
600cold和下节Pin红项未闭合；不把本片checkpoint当S1b整体验收。
S1局部子门可作为后续开发输入，600cold红项继续阻断整体验收，S3完成后回验同候选。

### 5.9 Pin 参数后续片的独立身份首红

S1c只读设计核对现有参数producer时发现，`confirmed_property_pin`仍按semantic
request_id、target、作者revision和slot派生新Pin，没有原Project CID/source cursor。
这不同于已修的NodeInsert出生规则；不能从节点身份用例推论参数Pin安全。

新增独立opt-in Native集成 `property_pin_identity_reopen.rs`：正式当前创建模板内的
FormatText(args1)→正式`blueprint.property_set`将`blueprint.arguments`改为2→记录
新Pin A→Undo并严格核作者revision回拨→Preserve Save/flush→原请求不变、新Project CID
重发。hot与同进程fresh Provider两项均在新Pin不复用断言失败，非无关拒绝；编译通过，
整批源守卫相同。`format.arguments`仅是Inspector行标识，不能拿它执行正式参数请求。
原始收据在 `s1c/pin-r1-*`，各次完整请求、游标、作者/Saved hash和Pin差集保存在
`s1c/pin-identity` 的独立目录。两项失败单列，不加入B1绿色计数，尚未修复生产派生。

后续PinShape须审查复用已有PrepareContext的原CID/cursor出生合同；不能以永久墓碑
或客户端semantic request_id充当确认身份。正式保留HistoryEntry的热Undo及冷恢复已有
封闭安装链，可支持NodeDelete canonical后恢复Missing成员，不预先增设新的历史Token。
该证明不覆盖未保留cause的任意孤立磁盘reverse表示，未证边界保留为只读研究，未顺带
修改Core。具体设计与专项证据在 `s1c/delete-pin-design.md` 和
`s1c/missing-inverse-provenance-audit.md`；不是S1c已实现或600/700已通过。

## 6. 阶段状态

| 阶段 | 状态 | 已完成／剩余 |
| --- | --- | --- |
| S0 | NATIVE BASELINE CAPTURED | Native 配方、原始结果及首红已冻结；GUI/Web 等未测轴如上单列，不称产品门通过 |
| S1 | IN PROGRESS（S1a checkpoint / S1b B1） | 局部 node_create 已跨原 index124，100/12 完整通过；600 造图完成但冷开子门仍红；开始当前wire索引，旧wire的600/12首红仍待修，700未通过 |
| S2 | NOT STARTED | 权威回显、可再编辑与真实输入验收 |
| S3 | NOT STARTED | 页格式、精确 Saved、消费者和恢复同片闭合 |
| S4 | NOT STARTED | 完整保留根、读者屏障和隔离安全回收 |
| S5 | NOT STARTED | 最终同候选性能、空间和可靠性门 |

S0 原始记录尚未构成 600/700 节点性能通过证据；新增拓扑、页格式和 GC 尚未实现。
