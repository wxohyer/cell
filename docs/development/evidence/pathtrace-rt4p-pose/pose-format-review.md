# M49 独立 Native pose snapshot 格式预审

基线：`7f6a2b78`，2026-10-07。只读现有 snapshot / UniqueValue / cpu_json / loader / refit Host 预算链，审查拟议设计；未修改源码或运行测试。新 pose 格式尚不能由本报告判定为已实现或通过。

**结论：独立 schema 方案可沿用现有静态资格与预算基础。必须保留以下边界，尤其原始 f64 来源、两个摘要的不同职责，以及 typed/JSON/worlds 三类分配的分开准入。**

## 1. 格式分流与静态字节保持

- Static 继续为 `cell.render_job_snapshot` v1、现有恰好 9 个顶层 keys、原 profile 和序列化字节；不增加 `pose:null`、默认值或转换标记。
- Pose 使用独立 `cell.render_job_pose_snapshot` v1。按 schema_id 选择严格字段集合；Pose schema 必须有合法 pose 对象，Static schema 禁止 pose 字段，未知 schema/profile 明确拒绝，不降级成 Static。
- 内部 `Option<Pose>` 不意味着反序列化可以自动兼容、容忍未知字段或缺失 pose。若容许零 overrides，应明确为该 Pose schema 的 no-op，并核对 effective=base；不能悄悄改写成 Static。若不容许，应在 preflight 明确拒绝。
- Pose profile 精确匹配 `source-order-absolute-f64-v1`。DTO 仅属于 Native Host replay artifact，不加入正式 3D 作者参数或 Project 写入。

## 2. 最低 preflight / duplicate 合同

1. bytes 为空或超过 **256 KiB** 时，先拒绝，再进入 JSON 分配；保留现 `cpu_json::parse_with` 的词法峰值准入和 `UniqueValue`。
2. UniqueValue 逐层按**解码后的键名**拒绝重复，包括转义拼写相同的键。顶层、pose、每条 override 都按 exact keys 校验。不能改用会保留最后值的普通 Value parse 替代它。
3. 借用已准入 Value，先确认 overrides 为数组、长度 ≤256，再确认每条 source_ordinal 是 u32、条目键集合正确、矩阵恰好 4×4、每格恰好 16 个 ASCII 小写 hex 字节；之后才准入并构造 typed Pose。不要先 serde 成任意长度 Vec 再检查上限。
4. source_ordinal 必须严格递增；重复或逆序拒绝，用一个 previous 值即可验证，不需要分配 Set，也不排序/去重修复输入。
5. lowerhex16 → u64 → f64::from_bits，逐项拒绝 NaN/Inf；保持位模式，不经 JSON number/f32/十进制往返。`-0` 等合法有限位模式按合同保留，不隐式归一化。
6. 明确 `world_f64_bits[col][row]` 为当前 Matrix4 的 **column-major** 约定；检查 affine 最后一行，随后复用 Core 的 inverse、determinant、固定 origin 精度与 emitter 退化检查，不另写宽松变换算法。
7. base/effective SHA 均恰好 64 小写 hex。计数、字节乘加、ordinal 转 usize、任何数组区间均 checked。

当前 cpu_json 是计费扫描，**没有独立 MAX_NODES/MAX_DEPTH 常量门禁**。它通过 checked 词法计数及 Host budget 约束树分配，语法/递归深度由锁定 serde_json 处理。保留该递归限制及 `$serde_json::private::RawValue` / Number（含转义拼写）拒绝；不能声称已有额外硬节点/深度 preflight。Pose 自身的 typed 结构由 256 条和固定矩阵形状进一步限制。

## 3. 两个摘要与 source-order 身份

- baseSHA 始终来自重新构造的**静态** Prepared；必须先通过现有 model/environment 源字节、converter/profile、selected scene/import metadata、stage/lighting 和 base digest 校验，再解释 overrides。
- ordinal 属于该次冻结的 **post-stage TraceScene.instances**，包括临时舞台生成成员；不能用 model 原始 node index、prepared 排序后的 instance index 或持久 ID 代替。
- count 校验至少包含：加载后的 post-stage scene 实例数与 base 完整实例成员数一致，所有 ordinal < N，worlds 长度恰好 N。如果计划额外序列化 declared count，应把它列入 Pose exact-key 合同；不能默许未定义字段。
- Source/阶段改变后即使实例数相同，也不能重用旧 ordinal；baseSHA 与来源凭据必须同时匹配。不要在失败时静默选择最新文件、其它 scene、重新 fit 或另一 base。
- effectiveSHA 必须使用 M48 的完整 canonical candidate digest（含静态 geometry/material/texel 和动态替换段/bounds/power），不能用 dynamic_digest，也不能直接信任文件中的值。仅验证有效摘要不能代替 base 资格。

## 4. f64 捕获是必要条件

当前 candidate 保存的是 GPU 准备后的 f32 矩阵/动态数据，**不足以反推出原始 source-order absolute f64 pose**。Host 必须保存生成候选时的稀疏 f64 位模式，连同 base 来源/Arc 身份、请求 generation 和被接受候选身份一起冻结；不能在导出 worker 里稍后读取当前控件，或从 `GpuInstance.world` 反算。

导出当前 GPU pose 时，只能绑定已经接受的完整 candidate/pose 元数据；pending、部分上传和 superseded 请求不得冒充已应用姿态。已冻结的较早导出请求可按其原身份完成，但不能被后续 UI 更改重标。恢复 base 的处理也应按明确的 Static/Pose schema 语义决定，不靠启发式丢弃位模式。

## 5. 预算与取消

- 保持 **METADATA_PHASE=2 MiB**。typed Pose retained 计实际 Vec capacity，以及实际持有的 profile/digest/hex String capacity；内部保留 `[[u64;4];4]` 可避免常驻 4096 个字符串，但 wire 仍须 lowerhex16。
- Freeze 的 Pose clone、to_value 的嵌套数组和最多 4096 个 hex 字符串、pretty 输出 Vec 可能同时存活，必须一起覆盖在原 metadata phase 内。raw Value 有自己的准入 owner，不与 typed/writer 额度混算；不要 clone 整个 Value subtree 或先 to_string 再解析。
- 256 KiB **结果长度检查不等于序列化分配上限**。要么使用在增长前有界的 writer，要么证明固定形状、全部参数及 Vec 扩容的同时存活峰值 ≤2 MiB；参数组合超过原文件总上限时明确拒绝，不提升上限。
- 完整 worlds 的 N 可以远大于 256。独立 Host phase 在分配前准入 `128N + size_of::<Vec<Matrix4>>()`，使用严格容量分配并以实际 capacity 核对；填入 loaded post-stage 原矩阵，再覆盖 ≤256 项。不能只按 overrides 数计费，也不能把最多 8 MiB 的完整 worlds 塞进 metadata phase。
- worlds phase 在 candidate factory 执行期间仍存活，因此 base + worlds + candidate 构造峰值同时计入同一 ledger。候选成功登记后 worlds 才可释放；继续沿用零额 bind 验证 base 同 ledger、候选仅收增量费用。
- 保留文件读块、JSON preflight 约每4096 bytes、解析前后、Value retained 扫描的取消点；新增 typed overrides、worlds 填充/覆盖和 Core candidate 循环加有界检查。当前 serde parse 本身不是逐节点可抢占，不应这样宣称。
- base/effective hash 前后至少检查取消；若直接沿用无 cancel 的 M48 streamer，一次全扫描期间的取消响应仍为粗粒度，应明确这一限制。任何取消或 SHA 不符都在发布/Job apply 前返回，先释放临时 owner，再退款。

## 6. 最小回放事务顺序

`bounded bytes / unique JSON / Pose preflight → 原 static source load + receipts/baseSHA/count → 准入完整 worlds → Host 候选 factory → 计算并核对 effectiveSHA → 保留 frozen Pose+candidate → exact Job/base request fence apply`。

失败不替换旧 SourcePrepared、pose 成功元数据或当前 Job。base 场景和作者数据不改；只对临时 worlds 副本施加 overrides。使用原固定 origin 和快照 camera 参数，不调用 default_camera/fit 重新布置镜头。GPU apply/回执仍遵循 M47 的完整候选协议，CPU 候选校验成功不等价于 GPU active 或屏幕呈现。

## 未运行的必要证据

Static 原字节金值；两 schema 的错配/缺失/额外字段；各层重复键与转义重复；ordinal 重复/逆序/越界；256/257 条边界；hex 大小写/长度/NaN/Inf/矩阵方向；同 count 源变化/baseSHA错配；effectiveSHA篡改；一字节预算不足和各阶段取消退款；fixed origin/camera 重开；Pose 实际回放与 effective canonical digest 等价。以上为应验证项，不是本审查的通过结果。
