# M49 pose snapshot 实施只读审查

基线：`7f6a2b78` 上的 WIP，2026-10-08。范围：snapshot.rs、snapshot/instance_pose.rs、headless.rs，以及为核对包装费用读取的 CpuOwned/lease 实现。未修改源码或运行测试；主代理已报告的编译/GPU/CLI 成功不作为本次重跑证据。

**结论：审查发现的共享包装漏计费与摘要后取消检查缺口，均已在当前 WIP 修复并复读。其余指定路径未发现确定问题。**

## 1. 两项发现及当前修复

### 共享 pose 原先少计外层包装（已修复）

原 `prepare_bound` 只保留 `size_of::<PreparedInstancePose>() + overrides.capacity() × size_of::<PoseOverride>()`，而 headless 随后的裸 `Arc::new(CpuOwned<T>)` 新增一项堆分配。缺失的最小直接费用为：

```text
ARC_HEADER + size_of::<CpuOwned<T>>() - size_of::<T>()
```

当前 64 位布局为 **16 + 8 = 24 bytes**。外部 Arc 指针若仅在栈上，不再重复计为堆费用；当共享 owner 被放入 SnapshotCapture，相关 inline 字段由 `size_of::<SnapshotCapture>()` 覆盖。

当前 `SharedPreparedInstancePose` 修复采用私有 `inner: Arc<CpuOwned<T>>` 与伴随 `_header: CpuLease`，创建前验证同一 budget，先 reserve 上述差额，再 Arc::new 和 retain。Clone 同时保留二者，外部不能单独取走 inner；字段顺序令 inner 先 Drop、header lease 后 Drop。这样只补实际增量，不需要为 recharge 短时重预留整份 payload。

没有把含 CpuOwned 的 Arc 登记给 keeper，因此避免 `keeper → payload lease → budget → keeper` 环。未来共享原始 worlds / FixedMeta 可沿用这个模式，但需重新按实际 T 计算包装差额，不能机械假定所有容器都只增加 24 bytes；若 wrapper 本身又在堆上，其 inline 布局也由所属 owner 计入。

### effective hash 扫描后的取消检查（已修复）

原 `prepare_pose(cancelled)` 在 expensive effective digest 前检查取消，匹配后直接返回；取消若在扫描过程中到达，可能返回成功候选。当前已在摘要计算/匹配后、`Ok(Some(prepared))` 前再次检查。CLI 当前传恒 false，不把此 API 边界误报为已观测 CLI 回放故障。摘要扫描本身仍是一次有界但不可中途抢占的 CPU 阶段。

## 2. 格式与 preflight

- Static schema 恰好 9 keys；Pose schema 独立为 `cell.render_job_pose_snapshot` v1，恰好多一个 `instance_pose`。按 schema_id 选择 exact-key 集合；未知 schema、错配字段、null/missing pose 拒绝，不转换成 Static。
- Static 的 to_value 在 `instance_pose=None` 时仍产生原对象，未插入新字段；原 profile、schema version 与 pretty JSON 路径保留。字节不变的回归由主代理执行，本轮核对的是这一生成路径。
- Pose description 精确匹配 `source-order-absolute-f64-v1`，要求 **1–256** 条；序号严格递增、唯一且 <65536。实际加载后再核对 ordinal < N。
- Matrix 固定 column-major 4×4；每格为 16 字节 lowerhex，转为 u64 后保留原 f64 位模式，有限 affine 校验包含 signed-zero 保留。Core 继续执行 inverse、精度和退化检查。
- Cardinality 在 typed Vec 分配前检查，之后每项 exact keys/矩阵形状/内容检查；该 Vec 最大为 256 个 `PoseOverride`，实际 width 为 **136 bytes**，不是只按128字节矩阵计费。Nested duplicate 仍走 UniqueValue，无静默覆盖或排序修复。
- 256 KiB 文件上限及 2 MiB metadata phase 没有提升。raw JSON owner 与 typed/writer phase 分开。序列化仍为先构造 Value/pretty Vec、后验256KiB结果；不能把这个结果上限描述成增长前的 writer 硬上限。

## 3. sealed pair、worlds 与摘要绑定

`PreparedInstancePose` 的 description/candidate 私有，仅经 `prepare_bound` 构造，返回不可变共享访问。准备使用该 description 的原始 u64/f64 bits，临时 worlds 由完整 post-stage TraceScene 顺序填入，再施加稀疏覆盖；未从 GPU f32 反推 pose。

完整 worlds 在分配前独立准入 `128N + Vec header`，严格 capacity 分配，保持 CpuOwned 收费直至 candidate factory 返回。它与 base、sealed description 和候选构造峰值同时存在且同时计费。候选继续使用同 ledger base 登记检查及增量准入；原 base/来源数据不被修改。

`prepare_pose` 先 verify_loaded，核对源凭据、基础 Prepared SHA 和相关身份，再准备候选，计算 M48 全 canonical effective SHA 并与文件值比较。Capture 只接受 exact base Arc 的 sealed pair，冻结 description 与候选摘要。因此原 f64 请求和所得有效输入绑定在同一受控准备结果中。baseSHA 仍表示静态基础构造，没有换义成 effectiveSHA。

## 4. CLI 与出版顺序

- `--recipe` allowlist 不包含 `--instance-pose`，混用在读取来源前拒绝；重复 CLI option 也拒绝。
- 同一 sealed pair 分别用于 snapshot 描述与 Core Job candidate；camera 仍采用原 recipe/base origin 参数，不因 pose 重新 fit。
- Job 达到目标完成图并通过 GPU validation scope 后，先比较 `tracer.applied_prepared_input_digest()` 与冻结 candidate 的 canonical digest，随后才出版 raw/filtered NPY、PNG 或 complete performance report。未用 baseSHA 替代这一步。
- `--write-recipe` 可在 GPU 完成前保存冻结的**请求**，它不宣称渲染已成功；此语义在 Capture 注释中明确。
- `instance_pose_cpu_prepare` 被加入 accounted wall durations，因此已从 other_setup_and_bookkeeping 扣除。该段包含描述读取/资格与候选准备，不是纯 refit kernel 时间；共享包装后的少量 bookkeeping 未包含在这一计时端点内。
- performance 中 `base_prepared_input_sha256` 仍为基础身份；effective 信息通过冻结 pose recipe 与其 SHA 关联，不能单独把 base 字段当作 pose 图像的完整几何资格。

## 限制

本轮只做源码复读，没有重跑 static 字节、最大容量、取消、低预算、GPU、CLI 或 wrapper 生命周期回归。新增 SharedPreparedInstancePose 的24字节边界、所有别名释放后退款、错误 ledger 与失败 Drop 顺序仍以主代理新增验证为准。GUI pose 接入、共享原始 worlds/FixedMeta 以及正式作者域不在本次已验收范围。
