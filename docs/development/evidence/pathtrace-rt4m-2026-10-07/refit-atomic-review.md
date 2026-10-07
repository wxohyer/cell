# M46 CPU instance refit 独立原子性审查

基线：`b9411cb1` 上的 WIP。审查日期：2026-10-07。本文恢复此前独立复核结论；没有扩大或重新执行审查，也未修改原 `refit-review.md`。

范围：`render/src/pathtrace/prepare/refit.rs`、`prepare.rs`、`prepare/lights.rs`、`prepare/memory.rs`，以及为核对 padding 读取的首次 BVH 构建实现。未修改源码、读取独立代理测试文件或运行测试；不覆盖 Host/GPU patch、UI 或 ReSTIR。

**结论：指定范围内未发现确定问题。** 以下仅为源码核对，不代表测试、运行或 GPU 接入通过。

| 项目 | 核对结果 |
| --- | --- |
| 失败 / cancel 原子性 | 候选实例、TLAS、光源和权重先在局部 Vec 中建立；变换、范围、拓扑、发光面积检查及最后一次 cancel 检查均在提交前。错误或取消返回时未写原实例、nodes、lights、bounds、power、records。提交仅覆盖已有 typed/packed allocation，不再分配或调用可失败函数。此前提是由 prepare 产生的有效 PreparedScene，非外部任意 records/offset。 |
| 预算 | scratch 覆盖 TLAS 的 GpuBvhNode 与未膨胀 Bounds、每实例 `(Bounds, GpuInstance)`、每光源 GpuLight 与 f64 权重，并计入已有 retained。计数乘加 checked，分配前比较调用方峰值额度和 MAX_CPU_BYTES，使用严格容量的 `memory::reserved`。首次 prepare forecast 与 retained 均增加 instance_local_bounds；inline 字段由 `size_of::<PreparedScene>()` 覆盖。借用矩阵、allocator/stack/GPU 明确不在此口径内。 |
| source / BLAS / 几何身份 | 输入按原 source 顺序提供，通过旧 instance.meta[3] 索引；候选保持 prepared instance 顺序。BLAS root、material、source ordinal 不变，仅 determinant sign 重算。三角形、原 raw triangle ordinal、BLAS、材质和 texels 均未重排或重写。 |
| inverse / normal | 首次 prepare 与 refit 共用 `pack_instance_transform`：相同 affine 校验、固定 origin 平移、inverse、inverse-transpose normal、det sign 与 f32 有限性检查，没有平行矩阵算法。 |
| emitter / CDF | light.meta[1]/[2] 保持 prepared instance / global triangle 索引。面积与首次 prepare 使用相同 point_rows/cross/len 运算及 ≤1e-16 拒绝阈值。归一化前从 material.flags[0] 恢复单双面标记，避免旧 CDF 被当作 sidedness。材质映射不变，emitter_mean 读取原实例材质映射仍正确；解析灯分支不使用旧 meta.w 作为单双面标记。 |
| 光源权重 | 首次和 refit 共用 proposal_weights / normalize；refit 使用保留的原始 environment integral 和新包围盒重算联合环境/光源 proposal power。解析灯 payload 不变，CDF 可随包围盒变化更新。 |
| TLAS 与 padding | 仅处理 tlas_root 后的 suffix，反向遍历 parent-before-child 拓扑；检查 child 属于 TLAS 且在父后，保留 links 与 leaf range。父包围盒 union 独立保存的未膨胀 child Bounds，每层只加一次与 builder 相同的 `max(1, max_abs_coordinate) × 2e-6` padding，不重复累加 child padding。父原始 bounds 包含子 bounds，父 epsilon 不小于子 epsilon，保持父子包含关系。 |
| 提交镜像 | typed nodes/instances/lights 与对应 packed records 段在同一无失败提交尾部更新，bounds 与 light_power 同步；未修改其它 record 段或 GPU 数据。 |

## 限制

- API 要求独占 `&mut PreparedScene`，只接收既有 membership 的完整 transform 列表。几何、材质、灯成员或拓扑变化仍须 prepare；它不是作者编辑或 GPU patch 接口。
- origin/default camera 固定。refit 与重新选择 origin 的全量 prepare，不能无条件要求坐标和面积逐位相同；固定 origin 精度超限明确返回重建要求。
- 函数核对的是传入的 managed peak 上限。正式 Host 的实际 CPU lease 准入、GPU 上传与旧 job 隔离尚未接入，不能由该 API 的存在推定完成。
- 取消各阶段的字节保持、单双面 CDF 反复恢复、source ordinal 对照、TLAS 包含与射线命中，仍需其他代理/主代理提供实际测试证据。本次独立审查没有执行测试。
