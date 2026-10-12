# M46 CPU instance refit 独立复核

- 基线：`raytrace` / `b9411cb1`，读取本轮 `prepare.rs`、`prepare/refit.rs`、`prepare/lights.rs`、`prepare/memory.rs` WIP。
- 结论：当前 CPU API 边界未发现提交阻断。完整 world 数组按原 source ordinal 输入，候选按 prepared instance 顺序构造；固定 BLAS、三角完整 payload、TLAS links/leaf 范围、实例顺序、材质和 source 身份。
- 固定 origin/default camera；世界、inverse、normal、determinant 更新后重算世界 bounds。TLAS suffix 反序处理，单独保存未扩张 child bounds，再只在各 node 最终 bounds 上加一次 epsilon，避免按深度复合扩张。
- 所有分配、验证和取消发生在 typed/packed 原子写入之前；估算包含现有驻留、72B/TLAS node、184B/instance、88B/light，仍使用 512MiB 上限。`instance_local_bounds` 的 24B/instance 已进入 retained/forecast，HDR 原积分保存后可以重算联合光源 proposal。
- emitter 重算位置/面积，并恢复 sidedness 后重算所有 CDF；材质、UV、alpha/emission 采样数据没有改变。未发现 emitter 对旧 instance material index 的访问不匹配：本 API 保持这些 index。
- 已向主代理指出 `node_bounds.resize` 的批量初始化取消粒度；最终复读确认已改为每最多1024项检查后初始化，问题已修正。

## 独立测试改动

唯一修改 `render/src/pathtrace/prepare/bvh_gpu_tests.rs`，新增显式 ignored GPU 测试：

`actual_refitted_tlas_matches_brute_force_preserving_blas_and_source_identity`

它上传已完成的 CPU refit 快照，通过生产 Compact4 shader 比较 closest/shadow/direct-BLAS 与同 PreparedScene 布局的全 primitive scan。覆盖 Rz*Ry、非均匀及负缩放、同 source 3 的负 determinant 和 source 7 的 determinant 翻转、Mask/Blend、多 seed、固定世界射线和移动后定点射线。检查完整 triangle/BLAS bytes、links、source/material/root、origin/camera、texels、容量不变；typed/packed 一致；实际 digest 和固定世界射线结果改变。

仅执行该文件 rustfmt 与 scoped diff --check。未执行 Cargo 或 GPU；运行交主代理统一进行。

## 未验证与明确边界

- primitive scan 共享生产 accepted_triangle，只证明 acceleration/refit layout 与遍历配对；不独立证明三角求交、alpha、sidedness 或完整光照无偏。
- 本新增 GPU fixture 没有 emitter/HDR；其提案权重、取消、失败不变及预算端点由另一 CPU 门禁验证，不能拿此遍历测试替代。
- 已有 PathTracer 不会自动上传 refit；本段不证明 GPU 增量 patch、在途隔离或 Native GUI TRS 响应。
- 共享 Arc/CpuBudget keeper 的旧快照需要另行候选 owner 准入；此 API 使用独占 `&mut PreparedScene`，不能直接视作共享 Host 已接通。
- refit 保留旧拓扑，移动后 overlap 可能退化；无重建质量阈值或性能收益结论。未运行性能、Native、wasm 或其他后端。
