# Sequence WAL 的连续前缀读取

2026-11-06 当前文档格式为 1.0，payload schema 和物理帧采用下述整数 `1`／
`CELLWAL1` 新基线。当前映射与本轮验证见
[格式基线](../../docs/architecture/format-baseline.md)和
[重置记录](../../docs/development/document-format-reset-2026-11-06.md)。下方 P3.2a 的
Native／Chrome 收据保留原交付范围，不作为重置候选的新通过结论。

状态：P3.2a [读取器源码](../src/history_sequence_wal.rs)已通过独立源审，以及 Native／真实
Chrome 同组十四例。它是无 Storage 副作用的字节读取器，输出有条件的连续前缀事实；
不安装作者状态、不认证 checkpoint 或耐久性。
生产 Session 当前仍使用旧恢复路径，实际接线门见[阶段记录](../../docs/development/large-document-p2-p3-progress.md)。

## 格式边界

物理封装采用新基线 `CELLWAL1`，帧布局与压缩规则保持：前八字节为 magic，随后为 LE u64
payload 长度、LE u32 CRC32，再接原始 UTF-8 JSON。CRC 覆盖前十六字节和 payload，
不含 CRC 自身四字节。单完整帧解码拒绝额外字节；前缀读取只在计算出的帧边界前进。

新 payload 的逻辑 family 为 `cell.project.history.sequence-wal-frame`，当前 schema 为 1，
必填 role 为 `sequence_wal_frame`，profile 为 `sequence_refs_v1`。它们直接位于唯一 DTO
顶层，和 Project 身份一起显式出现；没有 wire `schema_id` 或共享 Header DTO。
payload schema 与物理容器均重置为 1，仍是各自独立校验的格式轴。
新旧帧 decoder 相互拒绝，不 fallback；原四类[历史 payload](history-payloads-codec.md)
的角色与当前完整结构保持；`WalFrameV2` 只保留 Rust 类型名，其 wire header 也为 1。

`previous` 绑定前帧**原始 payload 字节**的 digest。合法空白或字段顺序变化也会改变该
身份，不能用重编码结果代替。digest 链只说明字节关系，不证明认证来源或语义一致。

## 两种序号与结构 fence

WAL sequence 和作者 cursor 独立。例如 WAL 100／作者 7 的锚点后，execute 可推进为
101／8，结构 fence 为 102／8，再 Undo 为 103／9。每一步独立检查溢出、前驱、epoch、
baseline、before cursor 和 history root，不排序、不跳过序列缺口。

此 profile 的 execute／undo／redo 需要原 request binding 并推进作者 cursor；no-op 和
save-only 发布不在该 profile。结构 checkpoint fence 没有 request，保持 cursor 和 history
不变，仅推进 WAL sequence 并声明覆盖前一个 sequence。它不推进 saved-through，不是
完整作者／保存选择／结果索引快照，也不能用于退役前缀。save-only 发布后的新 epoch
锚点须由后续可信层验证，读取器不会自行生成。

输入锚点只是调用者提供的坐标，不是可反序列化的恢复许可。原 `RootDescriptor` 的
linked history 引用不重解释为新 sequence；以后可安装 descriptor 需要独立完整合同。

## 停止与材料保留

- 只有输入恰好结束在完整已验证帧边界，才报告 CleanEof；它不等于作者恢复成功。
- 匹配 magic 的短 header 或有界但未完整提供的 payload 分别报告 TornHeader／TornPayload。
- 完整帧 CRC 错始终报告 corruption，包括最后一帧；不冒充普通 torn tail。
- 中间损坏后不搜索 magic，也不消费后面的完整帧。报告保留此前完整 facts，以及从整个
  首个未接受／坏帧开始的借用 remainder，不修复、重写或丢弃原字节。

同一次调用里拼接的完整 segments 共用前驱链与 CID 集合；分开调用不会继承 CID 集合。
同一 scan 内重复 CID 停在第二次 transition 前，结构 fence 不清空集合。锚点没有旧结果
索引，因此这里不证明跨锚点／长期结果窗口的去重，也不重新接受命令。

## 预算与未解析引用

每帧 payload 上限 1 MiB，单 scan 最多 4096 帧、64 MiB payload 和 65,536 个直接强引用
occurrence；物理输入上限另外计每帧二十字节。调用方可以收紧限额。JSON 深度、items、
字符串及 references 也有界；达到帧数上限时不再读取额外 header。

长度、checked extent、聚合额度和确定的 work reservation 在昂贵处理前检查；词法预检
复用已有算法。独立 unique-key／object-only 预检在 typed Vec 分配前检查精确引用数，
支持任意字段顺序：fence／execute／undo-redo 的固定引用分别为 2／3／4，加 new_objects。
不能统一预扣四个而错误拒绝合法 fence，也不能在 DTO 分配后才发现聚合余额不足。
exact decoder 与 scanner 共享一次已计费的内部路径，不重复未计费的 CRC／hash／parse。
work 是保守 reservation units，不是 CPU、指令数或实测峰值内存。

所有 history／entry／selected head／new_objects 引用都只是声明，输出按帧和字段顺序
保留待解析强根。旧 Head baseline 也未读取或认证；引用中声明的逻辑长度不触发正文分配。
读取器不调用完整 resolver，不证明右端 entry、实际栈转换、effect／context／auth、
lineage、64 MiB history ledger 或当前权限。成功 Serde 解码不能制造安装凭据。

## 历史验证与后续门

以下通过项来自 P3.2a 原交付，不继承为本次 1.0 重置的执行结果。

已执行 Native／真实 Chrome 的同组格式、逐字节截断、CRC／中间损坏、坐标与 CID、
严格字段、预算提前拒绝、错误材料保留及限额测试，各十四例通过，是同一组十四例。
测试使用手写 framing 和独立逐位 CRC oracle，并验证任意合法字段顺序下的精确 2／3／4
引用额度、4096 个小 fence 与 1 MiB 边界。Facts 不可 Deserialize 的 compile-fail 一例、
旧 history codec 九例、旧 payload codec 十四例在 Native 通过；配置检查与 fmt 通过。
机器登记新增一个 direct fixed-role family，当前合计 113 family／114 header type；原检查器
规则未扩展，完整 self-test 通过。21 项候选／保护 SHA 在实际执行前后精确一致。

真实生产 Serde free-call 只有 `decode_complete/from_slice`；独立预检使用关联函数
`Deserializer::from_slice`，另作人工边界审查，不登记为不存在的 free-call。
词法复用只新增 crate-private bridge 和 validate 可见性，原 codec 函数体／角色目录不变。

这些 pure reader 用例不代替实际 Storage read-range／writer、可信闭包、checkpoint 切换、
耐久 ACK 或 kill／重开验收。旧格式迁移／能力协商／升级回退 API 与实现已移除。正式容量和预览优化均保持。
