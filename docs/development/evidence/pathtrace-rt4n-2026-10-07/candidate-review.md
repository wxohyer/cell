# M47 轻量 PreparedInstanceRefit 候选预算与身份审查

基线：`def69b99`，2026-10-07。只读 M46 refit / PreparedScene 与现有 Arena CPU keeper；这是拟议方案的约束审查，不是新候选实现已通过的结论。未修改源码或运行测试。

**结论：方案可行，前提是明确“候选直接增量费用”和“共享 base 既有费用”，并以同一 base Arc 的分配身份限制候选使用。** 无须复制完整 PreparedScene、triangles、texels 或整块 packed records。

## 1. 必需估计

设 T 为 `base.nodes.len() - base.tlas_root`，N 为实例数，L 为全部 light 数；M 为 `size_of::<PreparedInstanceRefit>()`，包含 base Arc 字段、三个 Vec header、bounds/power、统计和其它实际 inline 元数据。

| 项目 | 必须计入的 managed layout |
| --- | --- |
| 候选直接 retained R | `M + 48T + 160N + 80L`；实现使用实际 `size_of`，最终计量使用各 Vec 的 **capacity** |
| 构造 scratch S | 未膨胀 TLAS Bounds `24T`、实例 Bounds `24N`、proposal weights `8L` |
| 候选增量峰值 P | `R + S`，全部 checked 加乘 |
| Host 本次 reservation | `P + ARC_HEADER`，在 core 分配及 Arc::new 之前预留 |
| Host 最终候选 charge | `actual_candidate_direct_retained + ARC_HEADER` |
| 共享 base B | 仍由 base 原有 keeper 独立收费；不重复算进 R 或本次 reservation |
| 同时存活总量 | 已有 ledger used（包含 base、旧候选、其它 owner）+ 本次增量峰值；不能以单候选 R 冒充切换峰值 |

Core estimate 建议分别命名 `candidate_retained_bytes`、`scratch_bytes`、`candidate_peak_bytes`；可另报 `base_retained_bytes` / `base_plus_candidate_peak_bytes`，避免和 M46 原“已有 base + 全部 refit scratch”的 managed_peak 混淆。若继续保持 M46 的 MAX_CPU_BYTES 口径，应检查 B+P；Host 仍只 reserve P+header，因为 B 已收费。不要悄悄把旧限制改成仅限制候选。

**实现布局必须与估计相符：** 直接分配 `Vec<GpuInstance>` 和独立 `Vec<Bounds>`。若保留 M46 的 `Vec<(Bounds, GpuInstance)>` 再复制为 instances，会在转换时多活一份实例数组；若通过 collect 复用较宽 tuple allocation，又可能隐藏真实分配容量。两者都不能套用上述简单公式而不核对。

候选不另存 BLAS、材料、三角形、texels、全量 records、矩阵深拷贝或日志字符串；若增加这些 owner、上传暂存、range 表或副本，必须增加相应 retained/scratch 估计。借用输入矩阵、allocator bookkeeping、stack 和 GPU 内存沿用现有明确排除口径。空数组可保持零 payload；GPU 最小 buffer allocation 属于单独 GPU 预算。

## 2. base 与候选身份

1. 候选字段和构造入口受控，只从一个不可变 `Arc<PreparedScene>` 建立；候选保留这个强 Arc。不能由公开字段拼接任意 base 与别处的 TLAS/instances/lights。
2. apply/上传前必须 `Arc::ptr_eq(candidate.base(), target_base)`。三角形数、bounds、digest 相同，甚至两个逐字节相同的 PreparedScene，都不能替代这项分配身份检查；独立 clone 的另一个 base 必须拒绝。持有 base 强 Arc 同时防止地址回收复用和安全 `Arc::get_mut` 原地修改。
3. 原始 source ordinal → prepared instance 的映射、TLAS root/拓扑/leaf range、BLAS、材料及 emitter instance/triangle 索引都从同一 base 取得并保持。候选只替换允许的变换、TLAS bounds、发光几何/CDF 和 bounds/power；完整 worlds 列表按该 base 的原 source 顺序解释。
4. TLAS suffix 的局部数组位置和节点里的全局 child index 是两种地址。保留 base 的 tlas_root / record offsets 资格，不能把 suffix 下标误当成新全场景节点号；Compact4 的 patch offset 与 Extended8 对应范围都须从该 base 推导。
5. `base.render_input_digest()` 只描述 base，不代表应用了候选后的输入。若要导出候选渲染资格，应另有流式候选摘要或明确组合身份；不要将旧 digest 当成新结果证明。
6. base 身份只解决来源匹配，不能解决过期候选。Host/GPU 仍需 job/device 身份及单调请求或变换 generation；旧候选迟到不能覆盖新候选。若输入是相对 delta，必须额外绑定预期前一候选 revision；本方案宜继续使用完整绝对 transforms，避免隐含累积链。

## 3. Host keeper 与失败顺序

现有 [cpu_budget.rs](/Volumes/App/worktrees/ca75/Cell/arena/raytrace/src/cpu_budget.rs) 的 bind_arc 只在本 ledger 按 `(TypeId, Arc pointer)` 去重；不会自动证明 base 由本 budget 产生，也不会全局检测另一独立 budget 的重复登记。

**只 reserve 增量之前，必须证明 base 已在同 ledger 以正确 retained+header 登记。** 现 API 可通过独立零额 reservation 完成这一检查：

```rust
let base_bytes = base.retained_cpu_bytes()?.checked_add(ARC_HEADER)
    .ok_or("CPU base layout overflow")?;
let mut registration_check = budget.reserve(0)?;
registration_check.bind_arc(&base, base_bytes)?;
drop(registration_check);
```

已登记且字节相同走零扣款去重分支；未登记因零余额拒绝，布局不符也拒绝。不能拿有余额的 candidate reservation 给未知 base 补登记，那会掩盖原分配未经准入。跨 ledger 不得重复登记的现有 Host 约定仍需保持；单独 CpuLease 不是 base 来源或分配证明。

推荐顺序：

1. 校验同 ledger base → checked estimate → reserve 候选 P+header。
2. core 构造独立候选，所有验证、取消点和候选分配成功后才返回；失败不修改 base / 旧候选 / 当前 Job。
3. 构造 Arc，做最后取消检查，计量实际直接 retained+header 并核对不超过预估，再 bind_arc 登记 **该候选 Arc**。
4. 绑定成功后释放剩余 scratch reservation，才允许候选逃逸给正式消费者。reservation 先声明、candidate 后声明，错误退出时先析构候选再退款。

登记的 candidate 必须 immutable，不能 layout 增长、make_mut，或持有该 CpuBudget/包含它的 CpuLease/CpuOwned，避免 keeper → payload → budget 强引用环。候选中的 base Arc 只是共享 child，base 已独立登记，不重复收费。

GPU 当前/待上传/已提交/尚未退役的候选 token 应持有对应 `Arc<PreparedInstanceRefit>`，不能只保存整数 ID、裸引用或一张 detached lease。最后外部 candidate owner 消失后，keeper 用原子 try_unwrap 取得对象，锁外析构后退款；释放其 base Arc 后按固定点继续回收 base。仍有旧 GPU token 时，旧候选和 base 都继续收费。

## 4. 后续必要证据（本轮未运行）

- base 正确登记、未登记、错误预算、错误计量；同 base Arc alias 接受，内容相同但不同 Arc 的 base 拒绝。
- 实际 capacity retained ≤ estimate；一字节不足拒绝、每阶段 cancel/失败退款；失败不改变 base digest 或旧候选。
- Drop Host 后仅 GPU token 保活，费用仍在；释放最后 token 后 candidate/base 按固定点退款；两个候选并存的峰值有覆盖。
- 不复制 triangles/texels/全量 records；拆分实例数组没有 tuple 转换隐藏峰值。
- 同 base 的迟到旧请求被拒绝；不同 job/device/base 的候选不能混用；源 ordinal、emitter、TLAS padding 与 M46 算法保持一致。

这些是实施与验收约束；本报告不宣称 Host 封装或 GPU patch 已接入。
