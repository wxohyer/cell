# M48 canonical 输入摘要与静态快照资格只读审查

基线：`1411c161` 上的 WIP，2026-10-07。复读已落盘 `prepare/input_digest.rs`、static/candidate 调用、tracer 导出 getter/cheap guard、SnapshotCapture、App capture/export 和 CLI 静态回放路径。未修改源码或运行测试，不扩大到其它模块。

**结论：当前审阅版本未发现确定问题。** 原有“Job refit 后仍可把 base 配方作为当前状态导出”的入口缺口，已由当前 cheap qualification guard 封住。这里按最终约定允许已经恢复 base 的 `changed_instances == 0` active 候选；所有 pending 和 active changed 候选拒绝。

## 1. canonical 字节流

`PreparedScene::render_input_digest()` 委托共享 streamer；candidate 仅替换其持有 base 对应的动态段。核对顺序为：

1. 原 `PREPARED_INPUT_PROFILE` 字节。
2. triangles 总字节长度前缀 + 原 triangles 字节。
3. **records 总字节长度前缀仅一次**，随后依次流入：base records 的 `[0, TLAS start)` 前缀、candidate TLAS suffix、candidate instances、base materials 段、candidate lights。
4. texels 总字节长度前缀 + 原 texels 字节。
5. 原 record offsets、TLAS root、environment offset/width/height。
6. 原环境强度/旋转/radiance max，candidate 的 light_power、bounds_min、bounds_max；static 路径用 base 对应值。
7. 原 f64 origin 位模式。

TLAS start 为 `record_offsets[0] + tlas_root × 3` 个 vec4 words；节点/实例/光源分别为 3/10/5 个 vec4 words。段边界与原 records 布局一致，没有额外给每个替换段写长度前缀。static 路径仍为原三段 lengths + 相同 scalar 顺序。大小端均按原 little-endian u32 words 编码，SHA update 分块不改变结果。

仅借用 bytemuck byte slices 和固定栈 scratch；没有 concat、完整 records Vec 或几何/texel 复制。`render_input_digest_with_refit` 检查 base 对象指针相同；candidate 自身 getter 绑定其私有 base Arc。release 路径依赖受控 candidate 构造所维持的长度/身份不变量，边界 debug assertions 不是接受任意外部 payload 的验证器。

## 2. 导出 getter 与静态资格

- `applied_prepared_input_digest()` 在 base upload 未完成或 refit pending/receipt 尚未退休时返回 Err，不给部分 GPU 数据套用任一完成态摘要。其余情况选择 active candidate 或 base canonical digest。
- 该 getter 明确为昂贵导出扫描；本次调用点检查没有把它放进 frame、encode_batch 或 candidate preparation。cheap guard 不扫描几何。
- `qualify_static_recipe_base` 先要求 exact base Arc；pending refit 一律拒绝，active `changed_instances != 0` 拒绝。
- 恢复 base 的 candidate 在构造时直接复制 base 的 TLAS/instances/lights、bounds/power 原值，因此 active changed=0 的例外有明确依据；不是仅凭“看起来相同”或另一来源摘要相同放行。恢复过程仍 pending 时不放行。
- 初始 base upload 尚未完成可捕获静态 requested recipe；这沿用请求资格语义，不代表当前屏幕或 GPU 完成态已经验收。

## 3. Host 与 CLI 正式路径

- `SnapshotCapture::new_for_tracer` 在调用线程执行 cheap guard，并保存 actual ABI；默认 freeze 使用该 captured ABI，显式传入不同 ABI 返回错误。后续 Job 变化不能重标已经捕获的请求。
- App `capture_render_snapshot` 在 Job 存在时执行 cheap guard；没有 Job 时仍保留原静态 requested capture 语义。正式 export 经 `capture_render_snapshot_with_abi`，始终要求 Job、先取得 actual ABI，再捕获受 guard 约束的 source/parameters，worker 按冻结 ABI 编码。
- 原 `SnapshotCapture::new` 仍是静态 source 请求构造器，不是任意当前 GPU Job 的资格证明。当前 CLI 从 source/strict recipe 加载静态 Prepared，未发现生产 refit apply 调用；这一 source 请求路径可继续使用原 new。
- `verify_loaded` 继续校验来源凭据、重建 Prepared 与 base_prepared_input_sha256。它不能从旧格式恢复缺失的 source-order f64 pose，因此不能替代导出前的 refit guard；也不应把 candidate digest 直接塞入旧 base 字段来宣称动态姿态可回放。

## 4. 格式与限制

没有改变 Snapshot schema/version、序列化字段、Prepared profile 或兼容策略。`captured_abi` 仅是内存中的捕获上下文；不是新作者字段。当前动态 pose 的完整 f64 参数仍未进入格式，changed refit 保持明确拒绝，不增加旧兼容或迁移支路。

Canonical Prepared 摘要描述 base+候选替换后的输入，不单独证明 GPU 执行、队列完成或屏幕显示；相机、采样/SPP、显示和后置材质 patch 仍由 Host 参数另行资格化。当前 getter 也不是原始 GPU buffer readback/硬件验证。

本轮只确认源码顺序、接口约束和现有生产调用点。主代理提供的 CPU/GPU 回归结果没有由本审查重跑；后续新增 Host/CLI refit 调用必须继续进入 tracer-qualified capture，不能直接用静态 new 为活动 refit 盖章。
