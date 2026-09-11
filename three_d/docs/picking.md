# 三维场景拾取

`cell_3d::picking` 提供只读的屏幕点到三角面的拾取能力。它接收视口、相机矩阵和
`SceneProjection`，通过 `PickGeometrySource` 读取已授权的不可变几何，返回按世界距离排序的
`PickResult`。拾取本身不修改 Scene、Prefab、选择状态、Revision 或 Undo/Redo。

第一版流程是屏幕坐标生成世界射线、场景 AABB 粗筛、模型局部空间 Möller–Trumbore 三角求交，
再按距离和稳定 `DrawIdentity` 排序。`scene_editor::SnapshotPickGeometry` 将
`SceneResourceSnapshot` 的已验证 Blob 解码为拾取几何；Cell Editor 的 Scene 视口在语义激活时
调用拾取并把最近命中映射回作者实体。

当前缓存按 `PrimitiveKey` 复用不可变三角数据。资源版本变化会自然产生新 key；调用方更换快照时
应清理 `PickService`。第一版暂不为骨骼变形建立局部 BVH，动态姿态使用后续扩展点处理。

后续性能路线：

1. 统计 `draws`、三角形数和查询耗时，确认线性遍历的适用范围。
2. 增加 Primitive 局部 BVH，几何不变时只构建一次。
3. 增加场景级 BVH，对节点变换执行 refit。
4. 对空间分布均匀且实例规模很大的场景评估 loose octree；不改变 `PickResult` 契约。

