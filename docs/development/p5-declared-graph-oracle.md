# P5-A 显式声明图 oracle

本页说明[独立工具](../../scripts/reference_liveness_oracle.py)的输入与输出接口。
实施起点为 `3128b08c`；同工作树正在进行的 P4-A0 Core 修改不属于本工具所有权。
工具依照[对象生存期合同](../architecture/project-object-liveness-contract.md)解释
Strong、Shallow、WeakCommitment 与验证依赖，用于独立手算 fixture 的 retained union。
它不调用生产 HistoryLedger、closure、loader 或其它生产 walker。
此前的[静态登记与显式字节探针](p5-typed-retention-preparation.md)保持原范围与接口。

该 oracle **只处理调用者明确声明的 fixture 图**。它不枚举 Session、HEAD、flight、pending、
reader 或真实 CAS，不读正文，不从 JSON、路径、ImageId 或任意 digest 字符串猜测引用。
它不输出可执行清理集合，也不开放删除能力。所有成功、失败及 CLI 输出固定包含：

```json
{
  "scope": "DECLARED_GRAPH_ORACLE_ONLY",
  "root_coverage": "BLOCKED",
  "deletion_authorized": false,
  "cas_validation": "NOT_PERFORMED"
}
```

`oracle_status=PASS` 仅表示受预算约束的声明图验证和 union 计算成功，不能证明图与实际
CAS 相同、声明的是完整真实根、领域 payload 合法、reader 已覆盖或生产 walker 正确。
`coverage_blockers` 始终保留上述缺口。该工具不提供格式自动迁移或覆盖状态解锁开关。

## 输入 schema 1

顶层字段必须恰为 `schema_version/nodes/roots`。`schema_version` 必须是整数 `1`。
每个 node 恰有 `ref/context/edges`，每个 target 恰有 `ref/context`。
每个 root 和 edge 恰有 `target/strength/reason/verification_dependency`。
空 nodes、空 roots 合法，只说明空 fixture 的声明闭包为空，不提供任何实际根完整性信用。

```json
{
  "schema_version": 1,
  "nodes": [
    {
      "ref": {
        "role": "raw_body",
        "version": 1,
        "project": "project:00000000-0000-0000-0000-000000000001",
        "digest": "blob:0000000000000000000000000000000000000000000000000000000000000001",
        "length": 4
      },
      "context": "author/index-A/owner-A/codec-v1/revision-A",
      "edges": []
    }
  ],
  "roots": [
    {
      "target": {
        "ref": {
          "role": "raw_body",
          "version": 1,
          "project": "project:00000000-0000-0000-0000-000000000001",
          "digest": "blob:0000000000000000000000000000000000000000000000000000000000000001",
          "length": 4
        },
        "context": "author/index-A/owner-A/codec-v1/revision-A"
      },
      "strength": "strong",
      "reason": "baseline RawBody 免费但作者仍持有",
      "verification_dependency": false
    }
  ]
}
```

示例 digest 和长度只是 fixture 声明，不表示存在相符文件或已验证四字节正文。
完整 ObjectRef 必须恰有 `role/version/project/digest/length` 五字段，保留完整身份。
project 必须是 `project:` 加小写标准 UUID，digest 为 `blob:` 加 64 位小写 SHA-256；
version 仅接受整数 1，length 为符合已登记角色上限的正整数。布尔值不能冒充整数。

工具固定识别当前 22 个角色：`raw_body/catalog/settings/folders/resource_archive/`
`published_commit/image/index_node/author_owner/saved_owner/history_entry/effect/`
`delta/diff/request/history_node/history_root/terminal_result/state_root/wal_frame/`
`checkpoint/publication_plan`。角色上限与 P5 准备基线一致：RawBody 512 MiB，Settings
256 KiB，Folders/ResourceArchive 8 MiB，Catalog/Delta/Diff/Request 64 MiB，其它 1 MiB。
未知角色或版本失败，不将未来 manifest/page/chunk 静默当叶子。此角色闭集不代替真实
源码登记，未来角色变化须审阅并显式修改 oracle 支持。

`context` 是不透明、非空的解析上下文键，调用者应写清 index、owner、codec、revision 及
用途绑定；工具不替调用者验证这些描述是否真实。每个 context 和 reason 最多 4096 UTF-8
字节。图 key 是 **完整 ObjectRef + context**。同一对象在不同 context 中拥有独立节点与
边；即使两个索引解析同一个逻辑 ImageId，也必须分别声明确切 ImageRef 和 context。
没有全局 ImageId 到 latest 的映射，也没有隐式上下文继承或跨索引解析。
重复完整 key 拒绝。没有 payload 解析：调用者可以为任意已登记角色声明边，但 PASS
不为该边赋予生产语义；角色与边语义是否匹配由独立 fixture 审阅负责。

## 边、升级与有界原因传播

root strength 仅接受 `strong/shallow`，edge strength 另接受 `weak_commitment`。
`reason` 为非空说明，`verification_dependency` 必须为布尔值。

- Strong 留下目标，并按该用途展开普通边及显式 required 验证边。
- Shallow 留下目标自身，不沿该用途的普通 payload 边展开。显式
  `verification_dependency=true` 是独立、必须的验证用途，仍跟随该边声明的 Strong
  或 Shallow 强度；它不能通过“浅”被省略，也不会把所有 typed children 隐式变成 required。
- WeakCommitment 仅记录完整目标身份、context 和理由，不读取、不保活或展开目标。
  即使源节点仅有浅用途，也可记录它明确声明的弱承诺。弱目标可以未声明为 node。
  `weak_commitment` 与 `verification_dependency=true` 矛盾，直接拒绝。

全图的非 weak target 必须存在，即使相应声明暂不可达也不能带着缺失强/浅目标通过。
只有明确的 weak 可以指向未声明节点。全部字段与身份先验证，再开始闭包计算。

每个 root 原因成为有限原子 `root:i`，每个 edge 原因成为 `edge:node_index:edge_index`；
索引使用原输入数组的零基位置。输出保留原子对应的 source、完整 target、strength、reason
与 verification_dependency。每个节点对每个原因原子分别记录最高到达强度。先浅后强
会升级并重新排队；节点已 Strong 后若收到新的 root/edge 原因，新原因也继续传给后代。
浅原因不能借用同节点的其它强原因走普通边，因此 proof 的浅用途不会扩张成整个正文闭包。
当前强根也不会被后来的浅 proof 降级。

遍历一个允许跟随的 edge 时，目标接收源原因原子与该 edge 自身原子，强度以 edge 声明
为准。这样 required 验证边可以从浅源明确进入强目标；后续普通边按该明确强用途继续。
循环只在有限的 `(node key, 原因原子, 到达强度)` 状态之间传播，不拼接无限路径字符串。
结果中的原因集是所有可到达的有限原子 union，可能包含环上的原因；它不枚举无限路径。

物理 union 按 `(project,digest)` 去重，**不按完整 ObjectRef 去重物理字节**。
相同 bytes 可以有 RawBody 与 typed role 等不同身份别名；各完整身份与 context 仍独立保留。
同 `(project,digest)` 声明不同 length 则整图 `LENGTH_CONFLICT`，包括未保活或 weak 声明。
不同 project 的同 digest 是两个物理键。没有真实字节核验，因此 role alias 被接受不等于
已经证明 typed envelope 与其 ObjectRef 相符。

## Python API 与预算

全部实现只依赖 Python 标准库：

```python
parse_graph(text: str, *, max_input_bytes=8 * 1024 * 1024) -> dict
compute_retained_union(graph: dict, *, max_nodes=10000, max_edges=50000,
                       max_visits=100000, max_input_bytes=8 * 1024 * 1024) -> dict
```

`parse_graph` 只负责受限严格 JSON 解析；失败抛出带 `code` 的 `OracleError`。
完整声明 schema、身份、边目标和预算由 `compute_retained_union` 验证；该 API 对失败返回
`oracle_status=FAIL` 与 `blockers=[{"code": ..., "message": ...}]`。
直接传入 Python dict 仍须通过有限 JSON 数据检查与输入大小限制，不能用 API 绕过 CLI 门。
直接 API 先核所有字段集、引用、类型、结构计数与 context/reason 的 4096 字节限额，再以
流式 normalized JSON 编码累计大小；不会先编码未知对象或单个无上限文本。

所有预算必须是 exact positive int，拒绝 bool、float、异常类型、零、负数和超过硬上限的值。
调用者只能缩小预算，不能扩大硬上限：输入 8 MiB、nodes 10000、roots 加 edges 合计 50000、
visits 200000。默认 visits 为 100000。输入文件在分配/读取前核 fstat 长度；文本解析前核
UTF-8 长度。拒绝重复 JSON key、NaN、Infinity、浮点溢出非有限值、非法 UTF-8 与未知字段。

visits 是工作计费，包含每次原因准入尝试、每次队列处理及每次边检查；重复或被升级替代的
工作仍计费。`node_visits` 与 `edges_examined` 单列诊断。原因集合和队列增长都在获准工作
之后，循环或高扇出超过上限时明确失败，不返回截断 union，也不把预算失败解释为部分覆盖。

报告包括：

| 字段 | 含义 |
| --- | --- |
| `retained_nodes` | 按完整 ref/context 保留的节点，各有最终 strength 和 `reasons=[{atom_id,strength}]` |
| `reason_atoms` | 实际使用的有限 root/edge 原因定义；target 保留完整身份与 context |
| `weak_commitments` | 仅记录的弱承诺，含 `target_declared` 与源 `source_reasons`，不加入 retained union |
| `physical_retained` | project/digest/length 与其保留的完整 `identities`，每个物理键只列一次 |
| `counts.context_bytes` | 每个保留 context 的 length 之和，重复身份/context 可重复计数 |
| `counts.identity_bytes` | 每个保留完整 ObjectRef 的 length 之和，不重复不同 context |
| `counts.physical_union_bytes` | fixture 内按 project/digest 去重的声明 length 之和 |

counts 还包含 `declared_nodes/declared_edges/retained_contexts/retained_identities/`
`physical_objects/visits/node_visits/edges_examined`。这些数字不属于 HistoryLedger、quota、
实际磁盘占用或后端可释放字节。失败清空 retained、physical、reason_atoms 和 weak 结果，
同时归零 retained/context/identity/physical 的六项计数，仅保留声明量、工作量及阻断原因等
诊断；不能把失败前的 union 留在计数中。

## CLI 与只读边界

```bash
python3 scripts/reference_liveness_oracle.py \
  --graph-json /Volumes/App/codex/cell-p5-graph-oracle-20261029/qa/graph.json \
  --max-nodes 10000 --max-edges 50000 --max-visits 100000 \
  --max-input-bytes 8388608 \
  --output /Volumes/App/codex/cell-p5-graph-oracle-20261029/qa/oracle-report.json
```

路径是本任务的生成物位置示例；CLI 不生成 fixture，也不创建父目录。
它仅打开显式 graph 文件和可选的新 report，未提供 project/CAS 路径或发现开关。
输入、父目录和输出路径均经 descriptor-relative `O_NOFOLLOW`，拒绝 symlink；输入必须为
普通文件，读取前后核长度/mtime/ctime。输出只用 `O_EXCL` 创建新文件，不覆盖已有输入或
报告；建议调用者按本机约定放在 `/Volumes/App/codex` 的任务子目录。未提供 output 时报告
只写 stdout。exit 0 仅表示声明图 oracle PASS，固定 BLOCKED/false 不因 exit 0 消失。

主要错误包括 schema/字段、身份、重复 key/节点、非有限数、role/version、长度冲突、
缺少非 weak 目标、矛盾验证边及预算超限；CLI 另报告路径/读取变化和输出创建失败。
本工具不调用 shell、生产执行命令或任何删除入口。

## 验证交接状态

本页是实现规格，不预填通过结果。实现者只拥有本工具和本页；独立 Sol low QA 拥有
`scripts/test_reference_liveness_oracle.py` 与手算 fixtures。测试不能调用 oracle 自产结果
作为 expected；正负例应独立列出完整 ref/context、原因和物理 union，并覆盖 late reason、
强浅升级、弱 siblings、required 验证、role alias、length 冲突、不同索引 ImageId、Archive
exact old Image、logical/physical Saved、最新 proof、结果详情退休后其它用途、Unknown
和循环/预算/严格 JSON。声明图可以建模这些合同用途，但不能证明生产已枚举这些真实根。

本工具实施交接时：测试、CLI 运行、真实 CAS、Native/Web 运行、GUI/视觉和删除均
**NOT RUN**。Root 统一安排独立测试与实际 CLI，验证通过也只限声明图 oracle 这一片；
完整 P5-A 真实 typed walker、根/reader 覆盖、P5-B/C 和删除继续由原阶段门管理。

## 本片实际验收

独立Sol低档QA的19项手算正负例全部通过，含晚到原因传播、浅到强升级、上下文与role
别名、显式验证依赖、weak缺目标、物理去重与长度冲突、环及资源前门。正例CLI exit0，
声明图物理union1对象17字节；负例CLI exit1，weak+required矛盾拒绝、四结果集合为空且
保活计数归零。脚本/文档/测试SHA前后不变，未读取CAS或执行声明中指令。

证据位于`/Volumes/App/codex/cell-p5-graph-oracle-20261029/qa/`的unittest.log、
cli-pass/cli-fail报告和release-summary.json。该PASS仅限声明图oracle，不改变
root_coverage=BLOCKED、deletion_authorized=false、cas_validation=NOT_PERFORMED。
