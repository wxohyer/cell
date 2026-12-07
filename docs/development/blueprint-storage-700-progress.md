# 600～700 节点蓝图存储实施记录

2026-10-30 起，接续记录至 2026-10-31。实施入口：[设计](../architecture/blueprint-storage-700-design.md)、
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

### 5.10 B1 checkpoint、B2 内核与公共字段红项

B1当前索引/Float费用证明及共享rule/record Ref前置已提交为
`8f511b223eb88c7fe3f3964b4233be92604cab4e`。它仍使用descriptor3和原wire producer，
不是局部连接/断开的正式交付。B2随后新增内部WireDelta1、稳定run锚、严格nullable、
局部正反应用、完整作者记录Diff和当前LibraryErrorMode邻接入口，尚未接正式分派。

B2首轮multi-run用例的独立oracle误把整数connection_count当Text读取，在进入对应
分支前panic；原日志保留。r2仅修oracle严格字段分派，并对未知graph加InvalidRequest
前置及不panic负例，4项内核测试通过，覆盖不连续runs/route负零/全文独立重建、原始
非canonical当前JSON Undo、空Diff重复连接和同tuple末尾重连。此时局部预算、Pin位次
缓存、高degree与更多Flow/Library负例仍待接，不能将4项拼成完整B2通过。

独立Reference raw审计确认，`codec::decode`在adapter之前以整个Envelope的规范重编码
逐字节比较原raw，Value折叠重复键不能通过。3项实际codec回归覆盖规范正控、正确CAS
digest/length下10个深层重复键变体及Envelope重复字段，全部通过；它们仅证明Role::Delta
字节入口，不宣称opaque payload是合法Blueprint，也不把Value validator当重复键检测器。
该单文件测试已独立提交 `3be1363a7173a40dff9bae33a2cc8b3cadb2bc5c`，没有改Core生产解析。
证据为 `s1b/raw-delta-duplicate-audit.md`、`s1b/raw-r1-exact-*` 与
`s1b/b2-kernel-r2-exact-*`。本批7项分开记，不并入之前47项同候选计数。

公共字段费用另在隔离detached `8f511b22` 加唯一冻结integration测试上实证：相同
600节点/3585Pin/2985边，title与enabled实际均为NodeDelta，完整codec/Definition计数0。
enabled delta423 B、paired Diff37,352 B；title delta445 B、paired Diff25,836 B，均在
原局部门内，但stage分别92,796,569/92,797,237 B超过Hot64MiB。两项exit101，非错误
key或prepare提前拒绝，不加入B1绿项。主B2源码和旧702b隔离源均未修改，原始证据在
`s1b/common-fields`。Float.value v1证明不能套NodeUpdated，公共字段精确骨架证明仍在
设计，尚未实现。Pin身份两红、600cold与最终App/窗口门同时保留。

随后隔离8f的单outgoing完整snapshot oracle确认Enabled还有真实Diff正确性缺陷：
局部editor没有连接，Pin NodeUpdated.before/after缺connected_to关系；严格整row替换
协议不能与真实before匹配。Title同fixture正控通过，Enabled在精确Pin before比较失败，
原始 `s1b/enabled-diff/isolated-*` 保留。前述37,352 B是该不完整结果，不能当成正确
费用证明。按当前完整NodeUpdated合同补齐关系后，dense Float的2388条outgoing必超
128KiB Pair门；“完整Diff、原门限、仍保持旧37KB结果”不可同时成立。此项另列后续，
不以本轮wire费用绿项掩盖，也不静默改写NodeUpdated语义或阈值。

### 5.11 本轮收口范围

用户2026-10-31要求先完成一个阶段。本轮只收口S1b局部连接/断开的正式闭环；Title草稿
仅保存在 `s1b/title-module`，未接仓库。Enabled与Pin身份的正确性首红、Title费用以及
长历史恢复容量保留后续清单，不继续扩展本轮代码范围。
已发现问题的回归源码及append-only patch逐SHA保存在任务根 `deferred-test-sources`，
连同原始失败日志供对应后续修复恢复；本轮只将自建的未提交后续测试移出S1b工作树，
原property测试文件前缀逐字节恢复，未改生产代码。这是提交范围清理，不是问题修复或
通过计数；证据与清理收据均保留，不能据此声称Enabled或Pin身份已解决。

B2费用片11项通过，Astra按冻结SHA静态关闭三项P1和两项P2：正式`/pin/`解析、当前
真实closure/type预付、转义route实际pass工作、count记录及混合map高度。修前证据保留；
结论只到typed内核，B3 Value解码/正式producer/descriptor4还须在同候选独立验证。
审查及B3预付分层方案见 `s1b/b2-local-budget-audit.md`。

本轮验收预先固定为：小图/100正式wire完整UndoRedo、Save/cold和真实小图GUI；100
另外保原formal12综合smoke。600/700独立采用原formal前7项wire-prefix（EDITS=7），
保逐节点构造历史、每步flush及原Save/CP策略，记录warm、Save及实际新PID cold。
若600仅因已知跨阶段long cold容量失败，保exit101并允许独立采700 warm/Save；wire
或保存语义失败则停止依赖样本。7项不代表原12项、1000编辑或整个S1通过，也不以seeded
替代正式构造。具体可执行矩阵冻结于 `s1b/b3/qa-matrix.md`，B3当前仍在编码，未验收。

### 5.12 B3 当前正式链与规模结果

B3正式切为descriptor4/WireDelta1；NodeInsert2、canonical1、working2、Project Reference3
保持。旧standalone topology wire与持久wire_noop拒绝，不新增旧格式reader。两处借用
Deserialize分别预付DTO和解析scratch，无Value.clone；typed/Value成功preflight实际
零分配用例通过。Astra最终静态复核本轮新增预算/格式范围No P0/P1，实际测试单列。

同候选wire19及正式Native Provider闭环1共20项通过；相关nodes move10、公开属性oracle4、
正式属性保存冷开1另15项通过。wasm、格式基线、P5来源、fmt、文档及环境检查通过。
原大Comment预算断言已迁为目标行为：无关大文本不进入wire delta且完整保留；实际
待断开route payload超过4MiB才按原门BudgetExceeded原子拒绝，8MiB paired门不变。

App默认check和test no-run通过；实际read lease一项通过，另一项异步空闲断言首红。
单次lane probe证实仅asset_creation能力worker pending、无新正文/分页读取且同Arc；
最窄test-only有界排空后单次exact通过，原8轮及全部身份/计数断言保留，无生产App修改。
首红、probe与候选日志在 `s1b/app-readlease-*`，不是重复重跑刷绿。

Release runner SHA `254c5bafc11d1d86e85f438b15eece2348cc40b204ee3af168041e81adf666ce`，
后台源守卫无变化，benchmark运行期间无Cargo并发。实际结果如下：

| 正式配方 | 构造/编辑/Save | 新PID cold | 整run |
| --- | --- | --- | --- |
| 100/12 | 全部通过 | 作者/ID/历史核对及继续编辑通过 | exit0 |
| 600/7 wire-prefix | 600造图、7项含连/断均Accepted、原两Save成功 | resident escrow请求9,200,288 B/余2,679,590 B拒绝 | exit101，388.95秒 |
| 700/7 wire-prefix | 700造图、7项含连/断均Accepted、原两Save成功 | resident escrow请求12,625,225 B/余5,259,453 B拒绝 | exit101，466.47秒 |

两次Save沿原配方baseline/中点执行，不能宣称已将每个尾部wire命令单独发布；尾部仍归
原WAL/恢复链，600/700冷恢复未完成，不能算尾部恢复已验。两者只形成warm/Save子门
证据，不是完整cold、12项或1000编辑通过。
完整Native小图Provider已另外通过wire编辑后Save及fresh Provider Undo/Save/重开/Redo。

固定单边closure的实测（单次无窗口样本，不是p95/p99或GUI回显）：

| 节点数 | connect accept ms | connect新增唯一CAS B | delta payload B | paired Diff payload B |
| --- | ---: | ---: | ---: | ---: |
| 100 | 1.248 | 47,920 | 2,357 | 5,640 |
| 600 | 2.246 | 57,395 | 2,357 | 5,640 |
| 700 | 2.293 | 55,736 | 2,357 | 5,640 |

各项新增对象均无graph_record/attachment_record。S0同formal100连接为487,359 B唯一CAS、
82,912 B delta、363,830 B paired Diff、accept25.933 ms；新结果不推论为GUI性能保证，
flush仍约0.4秒。来源逐SHA及边界见 `s1b/b3/wire100-comparison.json` 与
`s1b/b3/wire-scale-comparison.json`。

### 5.13 S1b 限定阶段交付

最终默认Editor及正式CLI构建通过（77.08秒），源守卫无变；任务内保全binary：
Editor SHA `a0f2a1a8acce31c448ffdbdf55db168fe3ae71f0af7b8f6d60811d69cfb5fd7a`，
CLI SHA `326749716fc10c3f27e163715ceba0757649763e20addd5cdf52b6ab5e3d6043`。
来源/构建manifest在 `s1b/gui`；真实IPC及用户状态用 `/Volumes/App/codex` 下独立短实际
任务目录，0700，不连接用户默认实例或修改原始验收项目。

Native GUI首轮中心拖拽/Option尝试未修改作者状态，不能计通过；启动清理SIGTERM也不算
正常关闭。原日志、截图和未证启动原因完整保留。后续普通画布引脚内侧真实拖拽成功：
cursor20→21、document revision16→17，Add B的数据来源正确替换，其余边保留且新边末尾；
选中可见线且清空node选择后Backspace断开cursor22/3边→2边。GUI Undo cursor23的完整
attachment record与替换后逐字相等，Redo cursor24与断开后相等。

关闭前已自动发布为Clean/published11，Cmd+S显示no changes；不把这次无变化手动保存
当作发布原因。PID93592经Cmd+Q退出0；新PID93808实际冷开Clean、6节点2边，正式查询
完整作者record与断开/Redo/关闭前逐字相等，节点/Pin身份、连接顺序和空routes保持；
第二次Cmd+Q退出0。具体截图/正式query/PID/输入步骤见 `s1b/gui/gui-result.md`。
本次GUI只验数据替换、选线Backspace断开及对应历史/发布/冷开；Option、Flow、非空route、
Web和大图回显性能未计GUI通过，内核/Provider自动验证与GUI范围分别记录。

**本轮S1b限定实现子门完成**：局部wire producer/当前格式/预算与完整Diff、相关自动化、
正式小图及100节点保存重开、600/700 wire warm子门和实际小图GUI闭环已有证据。
这不关闭整个S1或600/700完整交付：两项大图cold仍FAIL，Pin参数/删除局部化、公共字段
及Enabled正确性、Pin出生、S2回显、S3页/恢复、S4保留回收和最终性能门仍按清单推进。
本阶段没有清理用户旧项目、旧格式兼容或生产GC删除，也没有上调原预算。

### 5.14 Float.title 费用片启动与当前基线

2026-11-01用户要求继续后，基于已提交的`47ac3753`启动一个限定子片：仅修复普通
Program中Float.title的小增量费用证明，不扩Enabled、删除、Pin参数、S2/S3或GC。
旧标题无须扫描，证明成功的热预检不分配；所有新增冷费用必须先预付，原局部门和
Hot/Cold门保持。自动化、正式Provider及真实GUI已分别完成本片限定验收。

当前HEAD重跑归档原Title反例，600节点/3,585 Pin/2,985边不变：NodeDelta445 B、正反
Diff25,836 B，work103,220,143、stage92,797,285 B、resident4,233,604 B；stage超过原
67,108,864 B，exit101。编译8.70秒、运行0.62秒。源码抽取仅去掉不属本片的Enabled
用例，原helper和600输入保留，原始来源SHA、二进制和日志在任务生成物
`s1-next-20261101/qa/baseline-title-*`。这是trusted Adapter seed的费用反例，不是正式
逐节点构造或Provider/保存重开成功证据。

#### 实现边界与预算证据

新增`node_budget/float_title.rs`只保存默认规范化Float行的一个8 B常量；其Option在既有
Program profile map中占16 B，不新增per-node缓存。沿用已有精确NodeData compact缓存N
及Core可信请求字节上界W，用checked整数证明Delta、配对Diff和同值证明的原字节门。
不序列化目标Ref或新旧标题，不新增Core接口、producer或持久格式；四门任一不足仍
预留原完整回退。闭集请求借用字符串长度和真实owning BTree槽位计费，支配旧native
visitor而非少收费用，正式hook成功及长转义回退均实测零分配、零JSON计数输出。

冷profile新增工作1,052,672 units、临时stage4,096 B及实际map布局均先预付：初次open
一次、可能重建的prepare两次、topology transition一次。复用原row分类借用，不增加
查找/解析；原Float cache刷新2/1/0与COW不变。Native实测constructor累计25次分配、
2,565 B，计数输出6,425 B；累计分配小于预留，不能把它当RSS或实测峰值。布局差另由
生产const在Native/wasm编译核对。Library不进入Program profile构造。

| 同一Title影响闭包 | Pin / 边 | staged upper B | work upper | resident upper B |
| --- | ---: | ---: | ---: | ---: |
| 原600反例修前 | 3,585 / 2,985 | 92,797,285 | 103,220,143 | 4,233,604 |
| 修后100 | 585 / 485 | 351,474 | 368,256 | 288,834 |
| 修后600 | 3,585 / 2,985 | 363,762 | 380,544 | 301,122 |
| 修后700 | 4,185 / 3,485 | 369,906 | 386,688 | 307,266 |

三组修后均通过原Hot门，实际仍为445 B NodeDelta和25,836 B配对Diff；确认/预检的
document encode/decode、Definition full clone/validate均为0。这里测的是费用上界，
不是实际内存占用、IO、p95/p99或GUI延迟；三组trusted Adapter seed不替代正式逐节点
造图历史、600/700完整冷开或1,000次编辑。

#### 自动化、正式Provider与构建

Title单元10项通过，覆盖真实serializer/完整图oracle、四门等号/+1、保守回退、转义、
MAX revision/no-op、缺省geometry、cache/COW和分配预付。既有Float.value3、wire无分配/
同值2、property oracle4另9项通过；dense三组另计。正式Native Provider父测试通过，
使用合法connected/routed创建模板，之后标题、历史和保存均经正式Project Command。
公开图快照按全部分页合并，核精确cardinality/唯一Ref、所有公开Diff及精确作者witness；
Session query也逐页校验完整记录、身份及真实clean/dirty/权限装饰，不删实际变化。

Provider实跑2.65秒，父PID16296释放session后启动新PID16297；确认author与Saved分离、
Undo/Redo、Save、新进程恢复的完整作者字节/ID/次序/非空routes、history/cursor，以及
继续标题编辑保存和再重开均通过。它是小图、新OS进程证据，不是清除OS磁盘缓存或
大图长历史冷恢复。原项目与child-proof位于任务生成物
`s1-next-20261101/qa/provider-title/projectcmd:01a1942c-4ee7-7762-bf53-e7ffd4594788`。

共享wasm check通过（3.49秒），没有浏览器运行证明。默认Editor desktop与正式CLI构建
通过（98秒），保全于`qa/native-binaries`，Editor SHA
`05d6685e53068155af22ced2a03fe0b0cc89f49e1b133d6e7b02d193a52267fb`；CLI SHA
`accb2423142df3f95124ee501f94ca436412dbce9a906aa629ff6e5a8447ad64`。
fmt通过，文档/格式/P5检查按本片最终文档冻结后收口。QA源码窗与原始日志见
`qa/final-tested-source.json`和`qa/qa-results.md`。

r1–r8的原始编译/测试首红均保留：包含草稿模块/类型/test-only getter错误、紧公式的
旧边界假设、native上界误要求相等、Provider oracle混入作者聚合记录、私有API和遗漏
Session状态装饰。修正没有改变producer/Diff、扩大API、放宽四门或提高预算。
本片仍不关闭Enabled完整Diff、Pin出生、删除/Pin参数、长历史cold和S2–S5。

#### 真实GUI与本片交付范围

Terra使用上述同SHA二进制及正式CLI，在独立0700短状态/IPC目录中操作Provider小图的
APFS副本。PID16371输入草稿时及Escape取消后，cursor6、作者文档revision2及完整
attachment record都未变；一次Return确认仅改Float标题，cursor6→7、作者revision2→3，
此时unpublished、saved-through6。GUI Undo恢复基线完整记录，Redo恢复确认后完整记录。
主代理另逐字复核baseline=draft=cancel=undo、confirmed=redo=cold，解码递归比较仅
`graphs[0].data.nodes[1].title`变化，所有节点/Pin/边/非空route和次序均保持。

首轮没有手动Save，自动发布至saved-through9/published4后Cmd+Q退出0。相同二进制
新PID16735真实冷开，cursor9、作者revision3，完整record与确认/Redo逐字相同；GUI显示
4节点2线及新标题。冷开后再次GUI编辑，随后按Cmd+S，最终saved-through10/published5、
fully_published，再次Cmd+Q退出0；未取按键前紧邻状态，不能单独归因于手动Save。
没有再次冷开第二标题的GUI证据，小图GUI也不代表600/700性能门。

启动初次CUA接入早于窗口就绪，原procNotFound与事件循环sample保留，随后同PID成功
接入，无源码修改或反复重启刷绿。源fixture复制前未留哈希；复制后的源清单不能独立
证明其前后字节不变，GUI只操作副本的流程证据与该哈希限制分别记录。
完整PID/输入/截图/正式query见任务生成物`gui/gui-result.md`。

**Float.title费用片限定子门完成**：原600反例、100/700费用对照、完整Diff/预算/缓存、
正式Provider新进程闭环与实际小图GUI已有独立证据，单独提交。没有改变任何持久格式
版本、兼容reader或预算上限，不将此片的费用预留下降当作RSS、IO或GUI延迟改善保证。
S1整体及600/700长历史cold仍未通过；下一片继续Enabled正确性/容量与删除/Pin闭包，
再依既定阶段推进回显、页恢复与保留回收。

### 5.15 Enabled局部语义联合交付

2026-11-01用户要求持续推进，以`ceb5f65b`为基线。原connected反例真实复红在Pin
`NodeUpdated.before`漏`connected_to`，Title正控通过。补全真实关系的过渡小图两项
通过后，发现完整行仍重复未变关系，因此最终撤回该O(degree)路径，源码/原红/绿证据
保留于任务生成物`s1-enabled-20261101/impl`和`qa`，不新增接近8MiB的大Enabled receipt。

按[ADR-0053](../adr/0053-enabled-state-semantic-diff.md)采用`NodeEnabledChanged`：
完整Ref及不同的before/after bool，只改state.enabled，其它状态、属性和关系保持；
其它metadata变化仍完整NodeUpdated，真实属性/关系继续独立Diff。通用比较器借用
metadata，Blueprint快路不枚举/复制未变outgoing。Core native计费、UI producer、App
Blueprint/UI镜像同片接线；镜像仍核canonical/基线/当前typed root，不成为作者入口。

唯一nested格式为cell.semantic_diff schema2，必填schema_id/schema_version/changes，
Rust仍仅含changes。Diff/Change/新Enabled Ref及Identity四层显式object-only；无旧
无头reader或迁移。Snapshot仍1，BPdescriptor5，其它作者正文/working/Project Reference
不机械升版。空Diff66B及既有Title/value费用共同校准，全部原预算不变。Float.enabled
新证明为D<=139+W、Pair<=2*(561+4W)、Noop<=71+W+D、source N<=16KiB，checked且
不足保守回退；只闭集Float免重建，其它模板不因此宣称大图预算通过。

| 节点 / Pin / 边 | Delta / 配对SemanticDiff B | stage upper B | work upper | resident upper B |
| --- | ---: | ---: | ---: | ---: |
| 100 / 585 / 485 | 423 / 3,394 | 350,806 | 367,252 | 288,290 |
| 600 / 3,585 / 2,985 | 423 / 3,394 | 363,094 | 379,540 | 300,578 |
| 700 / 4,185 / 3,485 | 423 / 3,394 | 369,238 | 385,684 | 306,722 |

各样本确认/预检codec、完整clone/validate为0，正式热hook零分配/零JSON输出。这是
trusted Adapter seed费用，不是RSS、IO、逐节点历史或大图cold证明。共享协议3 unit+
8 protocol及最终三Ref direct/nested矩阵、allocator5、BP新增/connected/current-wire8、
相关Title/value/wire15、UI完整oracle/domain full16、App BP3及受控AppUI1均通过。
strict数组负例曾抓到Serde tag接受seq，map guard修复后过，原失败保留；最初Project
缺feature编译红/零测试filter另存，正式5项用正确memory-first feature/namespace执行。

正式Provider真父/子PID22605/22606通过完整Diff/query/author/Saved/ID/次序/非空route、
Undo/Redo/history、Save新进程冷开/继续编辑。四包wasm通过59.91秒（非浏览器），默认
Editor/CLI构建67秒。AppUI test在build期间追加，生产文本重建SHA匹配预冻结，差异
为cfg(test)；未记录rustc精确读取时点，不称整文件未读。AppUI已补显式TMPDIR及
CELL_USER_DATA_PATH隔离run，旧功能run分窗，未改删用户默认state。

Release正式S0 100/12原配方完整通过55.83秒，新PID25344 cold/继续编辑exit0；原构造、
历史、Save/flush/CP节奏不变，仅改ROOT并保旧引用软链。Enabled单步新CAS31对象/
46,345 B，无graph/attachment record；Delta payload423 B，正反Project Diff payload
合3,876 B、信封4,066 B（含包装，不与纯SemanticDiff3,394 B混用）。accept1.076ms/
flush489.061ms仅单样本，非p95/GUI，也不与旧漏关系错误receipt计算倍率。

代码/自动化检查点为`997e82cb`；当时Mac锁屏，GUI明确未计通过。用户随后解锁，
Terra继续同SHA descriptor5二进制和原隔离PID25408：真实checkbox false/true分别
cursor6→7→8，Undo9/Redo10，再次false11；完整record只有目标enabled字段变化。
false自动发布至saved-through11/published8后Cmd+Q退出0，新PID31178冷开full record
逐字相同，节点/Pin/边/非空route/次序保持。冷开后GUI true12，先观察自动发布
published9，再Cmd+S明确no changes、状态不变，随后正常退出0；未再冷开第二次修改。

主代理独立复核baseline=true=redo=second、false=undo=final-false=cold的完整record；
递归差异仅`graphs[0].data.nodes[1].enabled`，复制前后源fixture113文件哈希完全一致。
证据为任务`gui/gui-result.md`及`gui/root-verification.json`。这是冻结descriptor5候选
的小图GUI正确性，不代表600/700性能，也不替代正在进行的Pinbirth descriptor6验收。

本片限定代码/自动化/小图GUI门已分别具备证据；格式/文档/P5最终收据也已记录，
来源精确重绑仍为BLOCKED/删除未授权。继续Pin身份；原600/700长cold、删除/PinShape、
S2–S5均未关闭，整个S1与文件存储方案仍未完成。

### 5.16 属性 Pin 出生身份片（实施中）

以`b30b4b74`为已提交基线，继续按[ADR-0054](../adr/0054-confirmed-property-pin-birth.md)
修复复杂属性的身份复用。原正式hot及同进程fresh Provider已分别复现：扩参A、Undo、
新Project CID再次扩参B仍复用A的PinId。该fresh Provider不是新OS进程，不计作冷开。

当前候选将FormatText和动态签名的fresh Pin统一绑定原Project CID/source cursor，
保留存活Pin，并在确认时查询当前已知的退休身份；Undo/Redo沿原历史恢复。普通
Program采用严格PropertyTopology1与descriptor6，删除旧property分支。MAXrevision
同值使用真实revision完整求值后比较完整作者记录，实际变化仍checked拒绝。
这些是正在验证的实现，独立身份静态审查未确认阻断漏洞，不代替正式运行证据。

预算探针保留了一项真实首红：ArrayMake count0在共享Diff优化后仍测得临时分配峰值
1,102,132 B，高于原stage upper 939,541 B。三层Program/Attachment/Behavior的语义
快照同时持有固定Host操作库存，旧保守公式未完整覆盖；新增Pin的语义行、作者记录、
集合查询及字符串成本也须预付。当前正补齐来源可证的布局与调用次数，不提高原配额，
不降低分配探针断言，不能仅以小请求或payload自报Pin数量减少费用。

另已修正共享快照Diff的未变属性比较：先借用比较，仅真实变化才clone拥有值。
原对照中不变1MiB Host树曾额外分配2,097,120 B；修后分配回归及真实改变大值的正控
已通过。该两文件优化已独立提交为`1160f260`，本轮再跑3 unit、8 protocol及2分配回归
均通过；不包含未完成的Pin身份候选。它只消除未变值复制，不能替代Host快照本身的费用，
也不证明GUI延迟或IO改善。
原始日志与审查在任务目录`s1c-20261101`及`pin6-borrowed-value-diff-20261101`。

补齐固定Host费用的r5候选保原断言通过count0/1/256，实际峰值1,102,132／1,137,804／
5,258,120 B，但随后Host golden发现唯一Plot Typed端口，完整nominal解析费用尚待收口。
r6a接缝窗Host、原9unit、2项逆向回归及hot/fresh均通过。FormatText父/子PID44549／44661、
ArrayMake父/子44666／44675分别完成正式保存、新PID冷开、新CID分支及继续保存；随后
第二次重开是各child内fresh Provider，不能多计新PID。主代理独立核对A/B fresh Pin集合
不交叠，完整记录仅目标节点与必要的该节点presentation变化，记录于`qa/r6a-root-verification.json`。
该窗前后source SHA一致，不能替代后续费用候选的最终回验。

CAS篡改负例在r6a正确保持红断言：夹具错误地将裸JSON envelope经另一压缩codec写回，
先被CAS logical length拒绝，尚未到原cause/endpoint语义检查。正在修夹具编码与祖先引用，
不将任意拒绝记成语义负例通过。该错误不改写上述实际保存冷开成功项。

本片尚未完成最终预算、当前候选新进程保存重开和GUI门；600/700长历史cold、真正局部
PinShape、删除及后续阶段均保持未通过。后续实测结果在同节补充，不把源码存在记作交付。

2026-11-01工作区新增强制[存储与具体类型解耦契约](../architecture/storage-type-independence-contract.md)，
当前实施以该契约为准。已停止继续按固定Host目录、Plot来源或Float参照补费用；这些
专项候选和原始收据保留历史，不据此认定通用存储、费用或S1完成。当前Pin身份、严格
codec、通用scope、实际字段/容器计量及接受面访问器可复用，费用和缓存需按真实定义、
数据形状及操作闭包通用化，再加入未预置外部函数库节点的正式操作与新进程验收。

切换前r6b5实际通过property10、birth/MAX4、growth1、scope2；sequence/route夹具因
Array带线缩参依法NeedsRebind而停止。其后已将该用例换为合法FormatText缩参并修正
双侧比较费用，但尚未运行；不存在r6b6通过收据。全部146文件源码快照、tracked patch
及哈希清单已保留于任务`generic-redesign/legacy-candidate`，不修改用户新增契约文档，
也不为旧候选增加reader。接续设计和代码须先消除本节记录的业务类型假设。

通用替代已整理为[通用作者费用与公共字段设计](../architecture/blueprint-storage-generic-mutations-design.md)：
沿现Core两阶段，以实际记录、目录、全部TypeSource和同源SignatureRecipe预付费用；
G1a移除类型绑定，G1b完成公共字段与未预置SDK库对照。现Diff2/descriptor6可复用，
不新建Session、命令入口、作者root或持久token；G2另补当前Reference库节点创建缺口。

### 5.17 双契约规划修订（2026-11-01）

用户批准根据存储类型解耦、内存权威/异步持久化两条契约更新规划。本次完成文档与
依赖安排修订，不新增生产验收结论；上述代码、测试和失败收据保持原来源与范围。

- 当前入口为S1-G1a实际记录/目录/全部类型来源计量、G1b公共字段及真实SDK闭环；
  Pin身份、完整Diff与strict scope复用，专项类型费用替换。G1a单片不等于G1完成。
- G1b接口稳定后接S2内存回显和连续输入；G2创建、G3顺序/附属根/PinShape、G4删除
  按依赖继续。导入已有库节点与在当前Reference画布正式创建分别验收。
- S3-P执行协议可提前审查现读取、可靠写入、冻结回执、队列、失败/Unknown与关闭，
  在当前格式独立验收；S3-D负责通用页、Saved、所有消费者与长历史恢复。旧S3a–d
  映射D1–D4，不改写历史。D完成后回验S1/S2及600/700，不设置循环阻塞。
- S4保护来源和生命周期前置到P设计，生产GC仍待P/D及完整typed闭包、读者保护通过。
- 扩展节点/慢盘/持久并发/退出故障矩阵逐片建立，S5同一候选联合复验。

详细输入/退出门、所有权及重新估算规则以[实施计划](blueprint-storage-700-implementation-plan.md)
为准。当前尚无S2、P/D或GC生产交付；旧4–7日粗估不作为修订后的交付承诺。

### 5.18 通用费用与真实外部 SDK 闭环（G1，限定阶段完成）

本轮按当前存储解耦与内存权威契约推进，不增加旧格式读取或迁移。原先的 Float、固定
Host/Plot 目录和手写 Pin 数量估算不能作为通用化完成的依据；此前专项收据只保留其
当时已验证的范围。

代码职责沿原入口收敛：`blueprint_definition` 提供实际默认数据与同一签名 recipe；
`blueprint` 提供借用目录；`blueprint_editor` 从实际节点、字段、行 schema 和类型来源
计算费用，通过原 Project Command 生成公共字段变更。环境与派生统计受原作业预算约束，
不新增可写作者根、Session、历史或持久化入口。ProjectSession 的 Accepted 内存状态
仍是当前作品来源，保存与后台持久完成分别报告。

真实 SDK 验收补齐了通用资源导入的必要前置：Reference 当前容器统一为 v4，保留通用
ImportProof、精确来源依赖、归档块角色和完整 Saved 闭包。函数包通过只读领域工作根
接入，Core 不识别测试库名。Program1、working2、descriptor6、NodeInsert2、
WireDelta1、PropertyTopology1、SemanticDiff2 保持各自当前版本。详见
[导入设计](../architecture/reference-resource-import-design.md)和
[G1 设计](../architecture/blueprint-storage-generic-mutations-design.md)。

验收使用真实打包的外部 WASM 函数库，经过正式 Native Provider、导入准备与接受、
公共字段及参数修改、完整作者与 Diff 比较、Undo/Redo、精确 Saved，再启动新的 OS
进程冷开。冷开先后暴露并修复了来源读取权限重建遗漏，以及参数覆盖表结构增长只累计
compact JSON、漏算 pretty 换行与缩进的问题。后者已从真实 CAS 闭合：参数覆盖表的
compact 增长为 76 字节，实际 pretty 增长为 206 字节，原工作根欠计 130 字节；现改为
借用局部节点流式统计格式化字节与外层缩进，不加固定补偿或扩大限额。

最终生产候选已通过整体 BP／默认 Editor 编译及完整 SDK 父测试，新 OS 进程为父 PID
`94624`、子 PID `94627`，冷开后完整作者、Saved、历史和继续编辑均通过。原函数包
SHA-256 为 `9475756ccfd1c1dc0fcb56a09dfabddd86f62747b89bc4002df31ae9bcf4c730`，
保持不变。受影响 Semantics／Pin／raw／签名／cache／projection 28项、Pin birth预算5项
（含原0／1／256、receipt与实际allocator）、两条回执回归、默认Editor wasm32编译及
fmt／docs／diff门通过。格式完整自测与后续稳定源码补验按各自真实窗口保留，不能拼成
最终全部Rust同一窗口全测。

实际GUI完成标题、启用、移动、参数、Draft与Undo/Redo。物理Run分别输出4、8；后者
发生在Author cursor34而Saved-through33时，使用ConfirmedAuthor且运行前后保持未保存。
保存至cursor38／publication15后首GUI PID95168正常退出0，新PID95881冷开完整作者记录、
身份、连线、精确包来源一致，重新授权并Run仍输出8、零诊断，正常退出0。
原源fixture407文件未变。CAS只读核验157对象，五次GUI编辑实际为NodeDelta／MoveBatch，
无DomainFull fallback；Undo/Redo Diff与原entry逐项一致。最终Save checkpoint回执与
实际冷开历史树均为undo17／redo0，不能拿更早Author回执16／0比较。

本轮还收紧了真实表示的费用来源：typed Native与JSON owning分开，canonical字节按
JSON语法而非原生容器容量，before Pin文本不取包含after的整个delta；测量与构造各自
收费，已有行Clone独立收费，原执行次数及配额保留。内层重复nodes排序延至Program
出口，metadata规范化和独立公开入口顺序保留，原始256上限及分配观测均通过。
版本控制的[阶段证据与收据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g1-2026-11-01/README.md)
记录二进制摘要、真实运行与历史路径、取消观察边界、格式门窗口及复验入口。

G1 不关闭后续范围：带依赖删除／恢复、通用结构局部化、S2 连续输入与慢盘回显、
S3-P 消除正常写入默认完整回读、S3-D 持久页及 600/700 长历史冷开、S4 安全回收仍按原计划
推进。小型 SDK 图的通过不能替代这些门禁。

### 5.19 共享核心框架收口

按用户继续收敛核心的要求，先交通用持久化主链，再补领域正文／精确依赖事务，业务
节点后接。P1/P2片已提交`87a56099`：新CAS移除外层正文回读，已有CAS与所有HEAD/
Unknown校验保留，Native/真实IDB各六项同源回归及SDK/GUI保存冷开通过。

Project新增Adapter显式结构动作入口，复用Reference v4 ResourceTopology一次提交
正文与精确依赖。原Domain增量、唯一Session/预算/历史/保存恢复不变，不增加字段、
Effect变体、格式兼容或Blueprint业务特判。中立A/B Native/Web主链、安全三项、
五valid-hash篡改拒绝、N/M与两种原任务Unknown、aux物理损坏拒绝和恢复、新PID可写
接租均通过；原SDK普通增量保存冷开与权限兼容通过。关闭口径为受保护Core writer
释放，不称未实现的Host CloseProject命令已通过。

具体边界、实际源码窗口与环境中断处理见
[核心进度](storage-core-persistence-progress.md)及
[事务验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/domain-resource-transactions-2026-11-01/README.md)。
Blueprint G2的领域创建计划／当前import根、S2回显以及后续持久页与回收继续原计划。

### 5.20 通用节点创建与双 SDK 保存冷开（G2，限定阶段完成）

2026-11-02，正式 `blueprint.library_call_create` 接入原 Reference Command。领域
CreationPlan 与共享签名 recipe 核对真实来源、合法性及原CID／cursor出生身份；已保留
完整 import／callable 时使用局部 NodeInsert2，新增 import 或同包新增 callable 使用
原 ResourceTopology 一次事务安装正文与精确依赖，后者仍有真实有界 Full 成本。
Core 不按节点或库名分支，typed prepare 错误不吞掉，也不重复执行准备。

本轮冷预算首红定位到同任务 canonical 重开、冻结 witness 丢弃后重复解析完整 pin
闭包、同冷 Images 内精确 Saved 包描述重复 opening，以及只借已初始化环境却重复
收取 resident。修复采用三类私有非序列化凭据与原 retained-opener 接口，完整绑定
任务／来源／根／规则，保留当前 Principal、fresh read/hash、aux、关系、原历史 cause、
正反 Diff 与精确 Saved。空环境 prepare 实测 allocations／calls／work／stage／resident
均为0；首次工厂与工作根开销仍收费，没有提高配额或清历史。缓存 owned metadata
预约顺序问题经独立审查修正，原失败副本保留。

最终37源码／fixture及Cargo.lock前后摘要一致，两个真实外部SDK的首次、第二来源、
同包新callable、重复创建、非法来源／module拒绝、Undo/Redo、Save、新OS进程及冷开
继续创建通过，父／子PID35789→35795。原失败副本只读冷开通过，author／Saved27024B，
原与副本各258文件摘要不变。100/700同闭包创建delta3283B、配对Diff19640B且全文
重构／编码为0；最终局部2项及真实Chrome1项通过，reconnect不称新浏览器进程。

同源官方包GUI从仅有包的空蓝图真实拖放创建，重复创建和Undo/Redo保持完整身份；
实际Run输出4，gain2未保存时Author20／Saved19、ConfirmedAuthor运行输出8。
保存至cursor／Saved20、revision13后PID37408正常退出0，新PID39492冷开完整语义
快照相等，重新授权Run仍输出8；再创建第三调用、补输入、Run8，最终Save24／rev15，
第二PID正常退出0。种子缺main和重复任务缺输入的两次准备失败单列，均以GUI补齐。

独立只读核验GUI项目731个CAS SHA、735文件读前后相同，三次原palette请求分别对应
ResourceTopology、NodeInsert2、NodeInsert2，后两次delta4890／4940B。Native另核
303CAS／308文件与6条原请求路径。GUI没有以CLI作者写替代，最终第三节点未再冷开。
完整边界、工具feature区别、源码／二进制摘要和复验入口见
[G2证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g2-2026-11-02/README.md)。

Reference4、Program1、working2、descriptor6及既有delta格式保持，不提供旧格式兼容。
本阶段不关闭G3顺序／附属根／PinShape、G4删除、S2连续输入与慢盘、S3-D持久页及
600/700长历史、S4回收或S5。后续隔离候选的测试与未验证项见
[S5交付清单](blueprint-storage-s5-delivery-checklist.md)。

### 5.21 稳定顺序、附属当前根与实际回执调度（G3-current，限定完成）

G3先交通用当前根，再接PinShape。节点值、前后NodeId和退休值归同一持久槽表，删除
ordinal顺序树及重复tail/previous。comments/groupPins/events/handlers纳当前根，
Node/Pin/Group反向定位覆盖实际引用；查询、App DTO、canonical和Run物化共用原Working。
Base事件参数签名目前不原地改变，现完整拓扑会重建Base；未来局部声明不得借旧缓存信用。

冷费用增加CurrentPlace按owning字段模型识别object及合法struct-sequence，附属root
预付不漏序列布局，也不把普通Node/Pin数组虚算进去。真实大UTF8/转义文本、三种合法
布局、实际retained上界及不足预算零安装通过Native1/真实Chrome1；当前根Native2/
Chrome2通过。原NodeInsert9及集合2回归保留正文/顺序/Arc共享，修正无用旧source
字节信用和先清零再写回行指标的问题，真实冷行oracle覆盖32/256/1024。

Main双SDK保存新PID45158→45168通过；构建资格修正后50401→50423再次通过。共享
target曾因跨隔离Source旧mtime/dep-info伪Fresh引用错误Core/DB，不能用源码hash
代替依赖编译资格。现定点刷新差异crate入口/manifest，内容hash不变，核编译路径和
dep-info来自Main；不清整个target。新旧包SHA不同，故新包另验，旧结果单独保留。

实际GUI遇到Reference回执读取长等。只读sample排除主线程锁死，源码确定存在能力
retry timer与receipt互锁；真实Main测试Core已接受但cursor4/期望5、offset0、worker
false/retrySome，实际1failed。最窄改background_read_in_flight仅看worker_pending，
同Main回归1passed：115949B真实分段完整、原CID一次接受/历史一次、真实worker持有仍挡。
只合入该必要修复及真实回归，不混S2的14个字段回显/Draft/ACK文件。

最终61文件冻结a61706fd…新包587b01d9…实际GUI已核pending=false，证明无额外作者输入
后receipt槽已清。首个64KiB页成功progress被原等待文案覆盖是另一已证源码缺口，留S2
状态传播，不把旧底栏当回执仍未完成。Undo31/Redo32另经29对象CAS审计，实际目标为
中间checkpoint Save，不曾撤销Title，不据此伪报逆应用错误或Title通过。

随后真实GUIUndo34/Redo35完整附件分别与move/title记录逐字一致，Run8零诊断/故障/
丢弃；明确Save35/rev25后PID57180正常退出0，新PID57444完整snapshot逐字一致，重新
授权Run8仍零错误，第二PID正常退出0。CLI旧构建仅作不变协议只读观察，不称同源。

另一次原生菜单ZeroWidth panic/exit101仍未归因；新full backtrace单次复现未再崩，
完整续验通过也不抹去原失败。Host/muda裸指针生命周期风险已只读审计，不猜测性升级
依赖或catch panic。此平台异常和底栏缺口分别保留，S5整体可靠性不据本片豁免。
源码/包SHA、所有门、环境中断及未关闭边界见
[G3当前根证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g3-current-2026-11-02/README.md)。

Reference4、Program1、working2、descriptor6及既有delta格式保持。PinShape1/descriptor7
正在隔离实现；G4删除、S2主体、S3-D生产页及长cold、S4真实回收和S5仍继续。

### 5.22 S2 输入、分级投影与取消后 Run 结算（限定完成）

本片完成 Values/Structure/Context 分级投影、原 request/binding/view/Draft 代次 ACK、
EUI composition 保护、非热 Inline／完整 Reference N/M 草稿连续性及成功状态传播。
显示连续性仅复用原只读 snapshot/root lease，不授新写基线；真实端口 PermissionDenied
使旧 Inspector 退休，正式 Command 准入仍独立。Reference4／Program1／working2／
descriptor6 不变，不增加旧格式兼容。真实 SDK concat fixture 的源码／锁／许可与原
归档随测试保留，专用旧 seed 回归必须显式提供并核账本，普通编译不依赖生成目录。

r13 GUI 验证了接线 SDK gain4 的未保存运行：作者39、Saved38，冻结作者输出16；
保存39／rev29后新PID快照一致且仍16。改字Esc的额外现场又定位到帧初DraftActive
在取消后仍冻结，按钮等10秒不恢复；批末结算修复保留批中执行保守门，不增常驻唤醒
或查询。最终r17的普通Blueprint/普通UI StringEsc、真实Pending writer与scalar
lifecycle通过，应用MF wasm通过，同源新包首次自然观测即恢复Run；接线gain5输出20，
Saved40／rev30后PID92067正常退出0，新PID92170完整快照231993B相同、再次20、退出0。

既有declaration lifecycle整例仍FAIL，原behavior.variable_create超当前登记profile；
本片只记录，不补业务白名单，不以其Pending前置断言伪报整例通过。真实系统IME、
GUI ACK重叠、Web GUI、ResourceLock Busy/已释放Writing两窗的草稿与P联合门仍待验，
不同候选/编译/自动化/实际窗口证据分列。源码95项、App/helper摘要、原命令及所有已知
边界见[S2输入证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-s2-input-2026-11-02/README.md)。

### 5.23 PinShape 签名与附属 Pin 局部化（限定完成）

在 `d909f3d7` 上逐文件三方接入 PinShape1，保留 S2 字段投影与 Main scheduler。
签名变化复用原纯领域 recipe、稳定 Pin 出生／退休规则、当前 groupPins 与同一 wire
删除／恢复内核，完整表达真实局部变化和双 Diff；费用先原预算预约再构造，不按 SDK
名或节点白名单分配存储路径。descriptor6→7，旧 PropertyTopology reader/producer
物理删除，不做旧历史兼容；Program1／working2／Reference4不变。

旧 property 两项红是全文聚合记录与稀疏局部作者行的 oracle 表示差异。修正只在测试：
保全部公共项、独立 before/Full-after 枚举、actual行双向回填完整正文、canonical ±0、
Undo/Redo/cold严格比较。Main Native Pin9/property10/birth5/显式ignored wire1/SDK1、
MFwasm、Chrome Pin2/SDK1通过，完整格式check及selftest140families/119types通过。
没有把浏览器0tests或wire被ignored计作运行成功。

真实Task guest经正式SDK build/seal/pack/inspect，必须progress capability及合法docs
角色来源材料；失败配方原收据保留，未放宽SDK规则。新包GUI新建descriptor7项目、
实际文件import/palette创建，模式变化Pin refs13→17→Undo13→Redo17；原执行连线四端点
和顺序不变。数值链Run Value2、Saved16/rev17、PID12572正常退出0，新PID14217完整
188118B快照相同，重新授权Run仍2/零错误，第二进程退出0。

冷开后再切换模式的退休身份仅自动专项，不冒GUI已验。真实系统IME、GUI ACK重叠、
700长history/S3-D/S4/最终Release指标不由本片替代。生产41路径与7个正式fixture
共同冻结，App/helper/归档身份及所有命令见
[PinShape证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-pin-shape-2026-11-02/README.md)。

### 5.24 G4 通用局部删除与完整恢复（限定完成）

Main `1921f52b` 接入 LocalNodeDelete1，单删／批删共用稳定 NodeId runs、原 wire
删除／恢复内核、当前辅助根及精确反向定位。闭包包含 comments、groups、groupPins、
events、handlers 与 routes，包括合法空行及删空组子行；原规则继续拒绝破坏存活
Parameter 来源的删除。恢复原 Pin／身份／顺序，完整正反 Diff 与 canonical 验证保持。
descriptor7→8，旧 standalone topology delete 明确拒绝，Reference4／Program1／
working2 不变，不兼容旧项目。

费用修正将输入 DTO／codec／source plan 与实际候选 I/R/D 分开，保真实 before 全删／
after 全加和各层 COW；最后加分配前借用 source 覆盖 guard，漏付大行提前拒绝。
原64MiB stage／resident、256Mi work保持。Main local8、Pin9、property10、正式SDK
Command1及wasm／真实Chrome SDK1通过；Main 600／700各一个seeded测试内六组均通过，
该局部规模门不替代正式构图或长history cold。

官方新包 GUI fresh descriptor8 实际文件导入外部 SDK，删除4节点4线→3节点1线，
Undo／Redo／Undo完整 attachment分别相等；恢复后Run Value2，Saved15／rev16后
PID41645退出0，新PID42362完整snapshot175494B相同、再次2。冷开后Delete／Undo及
标题续编保存18／rev19、第二进程退出0。本图辅助集合为空，非空闭包由自动测试另证。
旧CLI离线codec mismatch及旧property-birth fixture创建前置FAIL均保留，非当前新包
cold失败；另有旧Ref4 seeded9 resident失败仍待D阶段。源身份、格式门、原失败与全部
收据见[G4证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-g4-2026-11-02/README.md)。

### 5.25 S2 真实资源锁 Busy 的展示保留（限定完成）

在 Main `3daa28c26` 接入 Qualified／BusySuspended／Invalid 三态。真实 resource
mutex占用时，若当前Session／binding／view／owner／graph及显示source仍匹配，保留
原Widget和本地Draft；Suspended不带context，不授新基线、不排队确认。真实校验
恢复后继续原ACK；Denied／Conflict／ReadOnly及身份失效正常退休。

默认关闭的Native测试seam只持原Desktop resource guard，无Resource写引用；真实
红将Busy映回原Invalid并复现控件卸载。新Cancel测试先因漏正式Host取消入口失败，
仅修输入driver后R2单项通过；Main重新执行四项全通过，确认一次／取消零Command。
测试feature不在默认生产包，原存储格式、G4与保存算法不改。

新包GUI SDK2→草稿3→Esc回2，完整snapshot及cursor18不变；再次确认恰到19，普通
String取消无作者修改。Run Value3、Saved19／rev20，PID52121退出0；新PID54574完整
175658B snapshot相同、复跑3，标题续编保存20／rev21、退出0。GUI没有测试持锁能力，
不冒称窗口制造真实Mutex；IME composing／Writing P07／Web GUI另待联合。全部原失败、
测试／编译／窗口及限制见[资源锁证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-s2-resource-mutex-2026-11-02/README.md)。

## 6. 阶段状态

| 阶段 | 状态 | 已完成／剩余 |
| --- | --- | --- |
| S0 | NATIVE BASELINE CAPTURED | Native 配方、原始结果及首红已冻结；GUI/Web 等未测轴如上单列，不称产品门通过 |
| S1 | IN PROGRESS；G1/G2/G3-current/PinShape/G4限定片及通用依赖事务完成 | 通用字段/SDK创建/当前根/Pin/局部删除已验；原600/700正式长cold仍FAIL，待D联合回验 |
| S2 | 输入及真实Mutex限定片完成 | r17与本轮Main四项/默认新包SDK草稿/运行/保存新PID已验；系统IME/Web GUI/慢盘背压与P联合门继续 |
| S3 | P1/P2确认片完成；P/D生产联合候选未集成Main | Ref5/Records/精确Saved及writer独立门已有收据；正式100构图+12编辑warm已过，cold仍resident拒绝，600/700长cold未过 |
| S4 | 隔离候选关键门已验，未集成Main | 25role/Native及Storage原收据保原标签；r12 Project WebGC六项含真实第二window、Native普通重开新PID通过，完整联合后才能交付 |
| S5 | NOT STARTED | 扩展节点与持久并发矩阵逐片建立，最终同候选性能/空间/可靠性联合门 |

600/700局部wire／字段／Pin／删除读数未构成完整性能或恢复通过证据。Main尚未切换
生产记录页与GC；隔离候选的部分实现和独立通过门不替代最终同候选联合验收。
