# Scene 实体子树剖切

Scene/Prefab schema 1 的实体增加可选 `section_plane`。缺省或 null 表示继承最近祖先的
明确配置，显式 `enabled: false` 停止继承。完整对象四个字段都必填，未知字段拒绝：

```json
{"enabled":true,"normal":[0.0,0.0,1.0],"offset":0.0,"keep_side":"negative"}
```

平面在拥有者实体的局部坐标中满足 `dot(normal, local_position) = offset`；normal 长度必须为
1（1e-6 容差），offset 必须有限。positive 保留大于等于侧，negative 保留小于等于侧。
关闭时仍校验参数，避免重新启用时出现不可解释的损坏。None 不代表缺失参数的宽松对象。

Scope 是拥有者实体与后代中的 MeshRenderer、SkinnedMeshRenderer 和参数化网格，包括
Prefab 展开。它不创建封盖，不剖切 Gaussian、曲线参考线或 Effect 本身；Effect 用自身
体积边界/遮罩。配置随实体复制/片段复制和资源复制保留，删除实体自然删除配置。

`ProjectedSectionPlane` 携带真正的 `ProjectedEntityId` owner 及世界平面。逆转置转换覆盖
旋转、非均匀缩放、镜像和组合仿射变换。最近后代可覆盖，disabled 可明确取消继承。
Model 节点动画改变机械 draw 的 world，剖面仍固定于外层 author owner；实体运行变换
通过 `project_runtime_scene` 重新推导。变换 Draft 仅在 owner 属于受影响子树时调用
`ProjectedSectionPlane::transformed`，不移动来自外部祖先的剖面。

`SceneEditRequest::SetSectionPlane` 映射 `scene.section_plane_set`，target 为完整实体引用；
参数 `scene.section_plane` 为至多 1024 字节的完整 JSON Text 或 Null。Inspector 的连续编辑
先保留 Draft，确认一次 Project Command。实体 snapshot 暴露完整平面，正反 semantic Diff、
Undo/Redo、复制与保存重开均沿原 ProjectSession 路径。准备或取消不推进作者游标。

Raster 使用同一冻结平面计算 color、Mask depth、shadow、透明与透射出口以及选区覆盖。
world 半空间在转换为 f32 前随 camera.origin 重定位，仍保留 WebGPU 的 16 属性顶点布局。
拾取按每个三角形的真实世界交点筛掉隐藏半空间；同一网格的后续可见交点仍可命中，
不以剖切参数重建几何 BVH。渲染器未实现实体剖面封盖；Pathtrace 路径不由本次 raster 实现证明支持。

回归入口：

- [纯文档、投影与动画](../tests/section_plane.rs)
- [Project Command、复制、历史和重开](../../editor/scene/tests/session_structural_editing.rs)
- [真实 GPU 剖切和可采样深度像素](../../render/tests/linear_overlay_gpu.rs)
- [真实 GPU 剖切阴影](../../render/tests/static_scene/shadow.rs)
