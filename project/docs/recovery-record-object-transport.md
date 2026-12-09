# 恢复记录的对象传输

状态：2026-10-26，[对象 IO 源码](../src/recovery_record_transport.rs)已通过独立源审及
真实 Native 文件／Chrome IDB 同组十项验证。本片传输现有 `RecoveryHistoryRecord`
投影的字段与正文精确字节，使用真实 publication CAS。
它不是整个 `ProjectChangeSetData`，也不是可执行 effect、Entry、作者根或恢复安装凭据。
实际接线与退出门见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。

## 投影与身份

只读 capture 持有原不可变 ChangeSet，parts 借用 operation、双向 changes／requirements
及对象声明，不在普通 UI delta 或 capture 路径编码正文。显式 IO prepare 才枚举这一条
记录、物化 Some 正文、建立引用、编码各数据对象。调用者的后续 COW 修改不改变已捕获内容。

十三个现有 operation 都作为数据保留，包含 SetWorkingCopy 及 tombstone 内嵌 working
copies。domain、revision、dirty、依赖顺序、保存 pin、完整双向 changes 和 requirements
不截断；None 保持缺席，不查询最新 Saved。InjectedFailure 也仅归档诊断数据，不执行。
`record.objects` 仍是未解析声明。旧记录没有原 creator CID／principal／参数或 typed-state
证据，不能从 ChangeSetId、当前帧 CID、label 或工作 schema 猜造。

正文使用独立 `TransportBytesRef`，明确 `publication_cas` namespace、逻辑 hash 和长度。
domain／可观察 working schema 仅是标签，不是 canonical author schema 验证，不复用
`BodyRef::LegacyBlob` 冒充其证明。本片不新增 Domain Adapter 能力，也不把 manifest
转换为旧 EffectRef、EntryId 或现有 WAL 的已准入引用。

## 分开的对象与预算

小 manifest 和 metadata、operations、forward changes、reverse changes、raw body 分开。
manifest 为 1 MiB 控制对象；metadata 默认 16 MiB，其余数据方向和 body 默认各 64 MiB，
独立角色硬限为 512 MiB。旧合法大 delta／Diff 不受控制对象的 1 MiB 约束。
归档 label 等字段超限明确拒绝，不裁剪，不改变 live author 的正式容量。

唯一逻辑字节、唯一对象数、operation／copy occurrence、处理 work 与 staging 分账。
读完 manifest 后先核全部 refs 的 namespace／role／kind／Project／profile／length，
计算 checked 聚合预算并预留，再取四个 data 对象及 body。每份唯一 body 只构造一次
byte-backed `ProjectDocumentBytes`，所有 WireCopy 克隆共享该句柄，不按出现次数复制大 Vec。

JSON 在 typed allocation 前检查 byte／string／depth／items／work。旧控制 lexer 的
1 MiB／depth 32 等 profile 保持，仅把同一个循环提取为私有 numeric-bound 引擎；
transport 入口有独立的大 data 限额和包含 wrapper 的保守深度，不开放 `unbounded_depth`。
data 默认 depth 96、硬限 127，Native／Chrome 实际验证包含 wrapper 的 127／128 边界。
编码与 canonical 比较使用有界 writer／comparator，不先 `to_vec` 后检查大小。
work 是有界处理 reservation units，staging 是逻辑缓冲预留，均不声称 CPU、指令或 RSS 实测。

接收时先验证原始逻辑 hash／length，再作 bounded decode 和 canonical transport
重编码比较；后者只用于拒绝不符合本 profile 的表示，不替代接收身份。新 wrapper 的
必填 nullable 字段显式校验；复用旧类型有意省略的 optional 字段仍按其约定序列化，
canonical 比较不会将所有 legacy optional 都变成必填。
raw body 保留原始拼写和二进制字节，不做 domain canonicalization。

## 实际 CAS 与错误

复用现有 ProjectPublisher 的内部 object put/get；publication CAS 可存为 CELLOBZ1，
对象身份始终取原始逻辑字节。resource CAS 是另一条路径，未解析资源声明不在这里搬运。
依赖对象先写，manifest 最后写；每次 store 后显式 bounded readback 并核对完整字节，
之后才返回 StoredAndReadBack。相同 packet 再次存储应复用对象，不产生新 atomic writes。

可选 parent barrier 默认关闭，receipt 记录实际 barrier 和 backend capability。
Native 原子写已包含 sync_all、rename 和目录同步；Web 写入等待 IndexedDB request／
transaction，parent barrier 是另一次事务，`durable_flush=false`，不称磁盘 fsync。

写／读／barrier 错误不返回作者 ACK。after-delegate 错误可能已经留下对象，因此保留
原 frozen／prepared plan 和 expected refs，不自动删除、退役或判定 NotApplied，
不重新发送作者命令。读取精确不可变对象作 reconciliation 与作者命令重放分开。
本片不修改 Head、journal、history 或当前作者，也不自动调用恢复／apply／install。

## 验收边界

已在原 crate 中执行真实 Native 文件 mount 与 Chrome IndexedDB 的同组逻辑用例：
十三类数据 roundtrip、重复正文与重复 packet 去重、大 delta／Diff、byte／JSON／index
错误、before／after delegate 错误及新 backend instance 重读。使用任务独占目录和数据库，
不为测试公开 raw helper、改变正式存储规则或增加依赖。

Native 十项与真实 Chrome 同组十项全部通过，逐逻辑名一致，不计为二十个独立用例。
包括原十三类 operation 和完整 changes／声明 map、正文精确字节、共享 hydration、
重复 put 零新增 writes、4 MiB delta／8 MiB paired changes、16 KiB Settings、
委托前后错误、压缩声明伪造、canonical／ref／预算及实际深度边界。

首轮编译因独立测试缺少 Arc import 失败，未执行用例，原日志保留。独立源审另发现
声明 map 在预算前 clone；修正版先按三张借用表的 checked occurrence／work 准入，
再无分配三路 merge 作 bounded metadata count 和 staging 检查，之后才构造 owned union。
零 operation／12,288 来源声明／8,192 unique 的低预算用例验证构造入口计数为零；
默认正例验证计数确实接入，并保留 relation > new > staged 的原胜出顺序。

共享 lexer 改动后的旧 payload 十四例和 prefix 十四例均在 Native／Chrome 通过。
默认 Native／Wasm lib、feature-on Native all-targets 及 workspace fmt 通过，执行前后
九份候选加二十份保护源码的二十九项 SHA 完全相符。
Native 真实 mount 记录可见；Web 成功 runner 没有输出确切随机 DB 名，记录任务 profile
隔离和源码 namespace 规则，不补造日志。新连接同 DB 重读由实际用例断言。

Web 新连接读回不等于 browser cold；注入端口错误不等于真实 IDB abort 或掉电。
完整语义 resolver、历史账本、引用 WAL writer／ACK、Head compare-and-swap 发布、保存与能力迁移、真正 flush／kill／
Unknown／late Applied／cold reopen 仍为后续门。预览优化保持不动。
