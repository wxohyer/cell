# P3.0a 历史对象与单帧 WAL codec

2026-11-06 文档格式统一重置为 1.0：对象 header 与 WAL schema 均使用整数 `1`，
单帧 magic 为 `CELLWAL1`，仅接受当前完整结构。`WalFrameV2` 是保留的 Rust 类型名，
不代表 wire 仍支持版本 2；旧帧不 fallback、不迁移。映射与本轮验证见
[格式基线](../../docs/architecture/format-baseline.md)和
[重置记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/document-format-reset-2026-11-06.md)。

本模块提供未接线的纯 codec 合同。当前生产历史、保存与恢复路径
不消费这些对象；普通项目不能仅凭本模块存在就使用新历史格式。后续接入进度见
[P2／P3 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

入口为 `history_objects`（`../src/history_objects.rs`）。它沿用 Project／db 身份与 Blob
摘要工具，不引入新的作者、历史、存储或权限权威。

## 对象身份与 wire

控制对象 writer 使用紧凑 UTF-8 JSON，字段按类型声明顺序输出，不含任意 JSON、浮点或
省略的 nullable 字段。真实 wire 身份为必填 `header.role`、`header.schema_version` 和
`header.project`，没有额外 `schema_id` 字段。机器登记中的 family ID 只作逻辑导航。

| Rust 对象 | header.role | header.schema_version | 本项用途 |
| --- | --- | ---: | --- |
| EntryRecord | entry | 1 | 不可变条目，Command／ChangeSetId 与 effect 引用分离 |
| EffectRecord | effect | 1 | 正反 effect、Diff、授权要求及对象引用声明 |
| StackNode | stack_node | 1 | Entry 引用与前驱栈节点；不把可变栈链接嵌入 entry |
| HistoryRoot | history_root | 1 | Undo／Redo 栈头、计数、分支、发布上下文与计费声明 |
| AuthorRootSet | author_root_set | 1 | 作者状态及完整资产正文引用集合 |
| PublicationContext | publication_context | 1 | 独立的发布基线与上下文 |
| RootDescriptor | root_descriptor | 1 | checkpoint 的作者、历史、saved-through、恢复与结果索引引用 |
| WalFrameV2 | wal_frame | 1 | 一个已声明 epoch／序列／基线的动作与必要新对象引用 |

对象摘要覆盖原始逻辑 JSON 的完整字节，含 header，且独立于物理压缩。`encode` 返回
`EncodedObject { reference, bytes }`；对象正文不包含自己的摘要，避免自哈希循环。
EntryId 是独立 digest 身份，不能用保存时仍可能 rebase 的 ChangeSetId 充当它。
同一 EntryId 不得被重写为新 payload；发布上下文变化必须使用独立根或新对象。

`decode` 先检查预算与 expected reference，再对原始字节核摘要。它可以接收格式合法的
非规范空白／字段顺序，但重新 encode 产生的是新字节和可能的新身份，不能代替原对象。
每个对象类型严格校验自己的 role／version／project，未知字段、未知 variant、缺失字段
与省略的 nullable 字段均拒绝。

`BodyRef::LegacyBlob` 只是一个精确完整正文的声明，包含 Project／Asset、所属 codec 与
schema、摘要、逻辑长度、来源位置和依赖。正文不嵌入控制对象。当前不接受 P4 分块变体；
forward/reverse effect、Diff、授权、catalog/session/settings/result-index 等引用角色
也不表示本模块已经实现其 payload codec 或 resolver。

## 分层预算与校验边界

- 控制对象 JSON 默认最多 1 MiB；解码前词法扫描限制 bytes、depth、items 和 work，
  再由严格 Serde 与局部 shape 检查处理字段、列表与关系。
- `references` 限制每个引用列表的 fanout；对象累计大小还受整个 wire 的字节／token
  等上限约束。它不是引用闭包的累计对象数或驻留内存预算。
- 512 MiB 是引用所声明逻辑长度的安全上限量级，不提升现有领域作者容量，也不证明
  被引用对象存在或领域允许该大小；首次 Legacy 基线与 Undo／WAL 计费分别处理。
- 直接调用 `validate_shape` 只得到局部结构检查。字节／深度／token／work 的前置准入
  由完整 `encode/decode` 入口执行，不应把 shape 成功描述为完整预算或授权通过。
- 计费和验证 provenance 都是待核声明。后续可信 resolver 必须核实闭包存在性、精确
  owner/source、领域语义、当前授权、环、可达计数、重复活动条目和完整逻辑计费。

合同保留 1000 条／64 MiB Undo 账、256 frame／8 MiB 新未覆盖 payload 的 checkpoint
触发值、64 MiB WAL 未覆盖硬上限、64 MiB 可退役物化 cache 与独立 staging 预算。
这些数值在本项只是合同常量，不是已接线的准入、清理或内存上限。终态详情的数量／时间
预算不适用于 Pending／Unknown；本项不增加任何未决请求 TTL。

## 单帧 WAL

单帧外层为：8 字节 `CELLWAL1`、小端 u64 payload 长度、小端 u32 CRC32、payload。
CRC 覆盖 magic、原长度字节和 payload，不包含 CRC 字段本身。CRC 是损坏检测，
不提供认证。输入必须恰好一整帧；截断、长度错、CRC 错和尾随字节均拒绝。

局部 successor 检查使用 checked 算术核相邻序列、epoch、基线和 checkpoint 坐标。
这不代表已经实现 WAL 流读取、最大连续恢复前缀、存储写入、耐久、checkpoint 切换或
前缀退役。checkpoint 也不因被编码就推进 saved-through。

## 验证与后续接入

以下为该模块原交付时的验证范围；重置候选的执行结果单独见本轮重置记录。

九组相同用例覆盖八种对象 roundtrip／exact-byte 身份、完整 owner/role/version、
mandatory nullable、未知字段、前置预算、算术溢出、单帧完整性及相邻坐标检查。
Native 独立入口为 `cargo test --locked -p cell_project --test history_objects_codec`；
同一 integration target 使用现有 `wasm-bindgen-test` 在真实 Chrome 执行。
原 Native lib 用例继续复用同一组案例，不将三个执行入口算为三倍独立测试数量。

本纯 codec 不因版本重置开放生产历史／WAL 支持。产品接入仍须完成持久栈根、
effect/resolver、引用 WAL、保存 tail 及 Native/Web 故障恢复等所属阶段门；旧 P1
迁移／能力协商／升级回退 API 与实现已移除，不再作为后续交付要求。历史收据保留其当时格式与运行范围。
