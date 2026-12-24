# 历史 payload 首包 codec

本模块为 **P3.0b-1a 未接线纯包**。源码位于
`history_payloads`（`../src/history_payloads.rs`），只提供四个闭合 codec 和有界冷路径结构 verifier。
它不接入 OperationHistory 持久化、ProjectSession 读写、迁移、WAL、capability 或 GC，
不提供 push/pop/trim 等 endpoint edit helper，也不产生已准入的作者根。

现有 [P3.0a codec](history-objects-codec.md) 的 Entry/StackNode/HistoryRoot/RootDescriptor
v1 保持原解释。新 module 使用独立的 role/header/ref/decoder；新的 entry/sequence ref 不能
变成旧 typed ref。旧 RootDescriptor.history 不接受新 sequence root。

## 四个实际 family

| 逻辑 family ID | 真实 header.role | schema | DTO |
| --- | --- | --- | --- |
| `cell.project.history.entry_with_origin` | `entry_with_origin` | 1 | `EntryWithOriginV1` |
| `cell.project.history.sequence_node` | `history_sequence_node` | 1 | `HistorySequenceNodeV1` |
| `cell.project.history.sequence_root` | `history_sequence_root` | 1 | `HistorySequenceRootV1` |
| `cell.project.history.authorization_requirements` | `authorization_requirements` | 1 | `AuthorizationRequirementsPayloadV1` |

逻辑 family ID 不是 wire `schema_id` 字段。真实必填头部为 `role/schema_version/project`；
引用包含同一角色、版本、Project、原逻辑字节的 SHA-256 与逻辑长度。对象正文不内嵌自己的 ID。
新编码采用声明顺序的 compact UTF-8 JSON；解码先有界 lexical preflight，再验证**原字节**
identity，之后执行 object-only/duplicate-key 和 typed field 解码，不把重新编码的 JSON
当作原始 identity。编码也是有界 Writer，失败不返回部分对象。

每对象硬上限 1 MiB、JSON depth 32、100,000 lexical items，work 为输入字节数加 token 数。
引用数组 fanout 默认/硬上限 4096；encoded string 默认 1024、硬上限 4096 bytes。
低于上限的调用方预算可进一步收紧；预算不能越过注册 profile。
对象、嵌套头部、nullable 字段和 enum 都拒绝 unknown/missing/duplicate；DTO 不能用数组代替 map。

`validate_local` 只校验 Rust 值的局部 shape；完整输入 byte/depth/items/work/duplicate 检查由
`encode_payload/decode_payload` 的有界边界执行。使用普通 `serde_json` 解码 DTO 不会构造 verifier
结果，更不代表作者准入。

## Legacy origin 只是证据

`EntryWithOriginV1` 分离 logical ChangeSetId、origin、effect ref、publication-context ref 和
完整 owner 列表。`known_command` 保存声明的原 command ID；`legacy_unproven` **没有**
command ID 字段，只保存旧 recovery segment 或 retained-author container 的确切 digest/length
及 seed/stack 位置。缺证据时不会根据 CID、标签、所在新 frame 的 command 或 migration CID 猜测。

Legacy evidence 是弱证据边，不加载、授权、计费或永久强引用整份旧 seed。后续 converter 必须在
独立预算内验证原 container 字节、owner、codec、位置和 record/effect 关联，迁移 backup roots
仍受原协议保护。解码的任一 origin 都不证明请求去重、实际 Principal、当前权限或结果终态。
若以后获得新证据，编码会产生新的 immutable entry ID，不能修改旧 ID 指向的字节。

effect 与 publication-context 仍是原 P3.0a v1 的精确 typed ref 声明；本包不解析它们的 closure。
Entry 编码不包含 ProjectChangeSet/ProjectDocumentBytes，不会为 ID 热编码完整作者正文。
Legacy container 的 512 MiB 是声明保护量级，不开放作者容量或额度。

## 独立 binary sequence

一个 leaf 只引用一个 entry；branch 引用 left/right 两个节点。两者都声明 count/height，局部
codec 校验基本形状，完整结构校验重算实际值并检查 AVL 平衡。叶从左到右保持旧 stack 的
oldest-to-newest 顺序，最右为下一次 Undo/Redo 的目标；没有 previous 链把裁掉尾部继续挂住。
本包只定义表示和验证，**没有实现或承诺端点编辑复杂度**。

`HistorySequenceRootV1` 包含 Undo/Redo head、branch、position、publication context 和
`DeclaredHistoryAccountingV1`。head 的 node 必填 nullable；null iff count=0。
两栈声明条数 checked 合计不超过 1000；accounting 只核 policy/count/减法等局部一致性。
声明的零字节、shared-live deduction 和 charged 值不是预算抵扣证据。

## Verifier 的精确界限

`verify_sequence_structure` 接收显式 expected Project、exact root ref、exact Undo/Redo heads/counts
与一个只读原字节 Source。两个栈都空仍要读取并核对 root bytes、Project 与 exact 绑定。
Source 在调用前获得已预留的逻辑 extent，不得为返回值超额分配；返回后仍核 digest/length。

一次冷遍历覆盖 root/node/entry。有效总条数 N≤1000、非空栈数 S 时，节点为 `2N-S`，
entry 为 N 个，加一个 root envelope；极限为 1999 nodes+1000 entries+1 root。
实际访问超出硬界会在读/递归/输出增长前拒绝，不根据声明预分配无限数组。

两栈共享同一 objects/logical-bytes/work/depth/cache 预算。每个逻辑 node/entry occurrence
都计 work，即使其 byte read 被缓存。每对象 lexical work 上限取 per-object allowance 与
remaining aggregate work 的较小值，在扫描器逐 token 耗尽时立即拒绝，不完整扫描后才拒绝。
每次验证按 reachable unique object 计逻辑字节，不能因
Source 在进程内已有 cache 而免单。重复 child/DAG 仍走完整逻辑计数，重复 active immutable
EntryWithOriginId 会被拒绝；不同 retained root 的独立验证可以共享对象。

遍历具有有界 O(nodes+logical entry occurrences) 结构工作，使用标准 HashMap/HashSet 的
amortized membership；字节解析、hash、字段工作另有显式限额，不宣称 wall time 或热路径 O(log H)。

返回的 `VerifiedSequenceStructureV1` 字段私有，无 Deserialize/Default/public unchecked
constructor。它只暴露 exact source 绑定、重算结构事实、ordered entry/logical CID facts、
usage 以及未解析的 effect/context 强根。它不证明 logical CID lineage/uniqueness；后续 Core
接入仍须保留现行 logical-ID/history 不变量。

该结果**不是**完整历史 closure、64 MiB ledger、current authorization、saved-through、
author lineage 或 root-install capability。真实两栈合计 1000/64 MiB 账目、完整 effect/body/
Diff/auth/dependency 及 live-baseline deduction 由后续完整 resolver 负责。
历史 entry 顺序和弱 legacy 证据也不证明领域 cold Node/Connection/ChildLink 顺序、retired IDs
或 highwater；不能以 reverse=true 放开缺身份恢复。

## Authorization payload

forward/reverse 为独立必填列表，每行是 typed CapabilityId/ScopePath。
编码要求每个方向按现有 AuthorizationRequirement 的 derived Ord 严格排序且唯一；解码不排序
输入。ScopePath 按 segment-vector 词典序：相同 capability 下 `a/z` 在 `a-` 前，
与 slash 文本的字节序不同；root 是空 segment vector。

此载荷是 required capability 对，不是 allow/deny/priority 规则。空列表可以通过 shape，
但不证明 effect 没有最低权限需求。后续解析仍重算当前 minimum requirements 并校验实际 Principal。
唯一旧 ref bridge 仅输出原已声明 `authorization_requirements` v1 的 ObjectRef 数据，
不授予已解析或已授权状态。

## 验证状态

公开 integration `history_payloads_codec.rs`（`../tests/history_payloads_codec.rs`） 使用同组 Native /
wasm-bindgen-test 入口，不打开项目或执行作者命令。覆盖 exact identity、closed fields、typed auth
order、legacy weak edge、empty binding、1000-entry/order/object 界、aggregate budgets、坏计数/
不平衡/重复 active entry 及旧 ref 隔离；cycle ancestry 有独立内部机制测试。
私有 proof 的不可 Deserialize 另有 compile-fail rustdoc。

这些用例在 SourceReady 时只表示**已编写**；实际命令/结果由独立 QA 记录，不能从文档或
格式检查推断 Native/Chrome/运行通过。未实现 legacy converter、endpoint edits、full ledger、
production writer、capability、迁移、WAL 或 P2/P4 structural delta。
