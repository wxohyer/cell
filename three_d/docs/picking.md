# 三维场景拾取

`cell_3d::picking` 提供只读的屏幕点到三角面的拾取能力。它接收视口、相机矩阵和
`SceneProjection`，通过 `PickGeometrySource` 读取已授权的不可变几何，返回按世界距离排序的
`PickResult`。拾取本身不修改 Scene、Prefab、选择状态、Revision 或 Undo/Redo。

当前流程是屏幕坐标生成世界射线、场景级 BVH 粗筛、模型局部空间 Möller–Trumbore 三角求交，
再按距离和稳定 `DrawIdentity` 排序。`scene_editor::SnapshotPickGeometry` 将
`SceneResourceSnapshot` 的已验证 Blob 解码为拾取几何；Cell Editor 的 Scene 视口在语义激活时
调用拾取并把最近命中映射回作者实体。

当前缓存按 `PrimitiveKey` 复用不可变三角数据，场景 BVH 按投影中的 DrawIdentity、PrimitiveKey
和世界变换签名失效并重建；节点变换只会 refit 场景 BVH，不重新排序 Draw。Primitive 也带有局部
三角形 BVH。Cell Editor在接受快照的两个正式路径调用 `retain_for_projection`，无需等待下一次hover/encode；
项目/Scene作用域改变时清理，模型版本替换时只保留当前引用。骨骼变形使用后续扩展点处理。后续性能路线：

1. 统计 `draws`、候选数量、三角形数和查询耗时，确认场景 BVH 的收益。
2. 对骨骼姿态建立可重建的局部 BVH 或变形包围盒。
3. 对空间分布均匀且实例规模很大的场景评估 loose octree；不改变 `PickResult` 契约。


## 有限缓存与失败原子性

`PickLimits` 分别限制唯一primitive数量（默认16,384）、几何+局部BVH逻辑驻留（256MiB）、
场景draw数（200,000）、场景索引（128MiB）与旧+候选retained准备额度（768MiB）。
`PickPrimitive::new_with_budget` 在BVH分配前检查顶点/索引/属性、三角bounds/order和保守节点容量；
默认单primitive上限128MiB。BVH排序使用带确定性tie-break的原地排序，避免排序隐藏的大块临时数组。
授权Source可实现 `primitive_with_budget` 将剩余额度传至解码和BVH构建；旧Source默认检查已创建的不可变数据。

`PickStats` 统计当前保活primitive、几何与索引逻辑字节。BTreeMap/Arc分配器开销、解码转换scratch和查询候选/hit数组
不计入retained预算，因此这些数值不是整个进程物理峰值。后续CPU共享服务继续统一这些生命周期。

新拓扑在局部完成全部几何/bounds/BVH及准入后才替换缓存；refit先验证所有变换/bounds，再更新已接受索引。
有限但不可逆的非零变换在准备阶段拒绝。零缩放动画节点沿用renderer的隐藏语义，不生成pick entry，重新可见后重建。
准备失败保留此前有效索引；Host明确接受新作者快照并退租后，旧hit不再具有新作者身份效力。
