# cell_3d

`cell_3d` 拥有平台无关的三维作者数据与纯校验。当前已从 `scene_editor` 提取
`document`：Scene/Prefab、Entity/Component/Instance 稳定 ID、层级、Transform、组件和资产引用。
已有 Scene/Prefab v1 的 JSON、ID 前缀和 Prefab 根派生规则保持不变。
显式采用的[稳定材质绑定 v2](docs/material-bindings-v2.md)提供完整目标身份、纯校验与无损迁移；
默认仍为 v1，持久升级由 Project epoch 5 屏障保护，静态投影解析稳定绑定，正式编辑入口由 scene_editor / Cell Editor 提供。
`PrefabImportDraft` 只在候选图中以真实 Model binding 生成规范 Prefab，不持久化导入局部 key。

持久修改继续由 [`scene_editor`](../scene_editor/README.md) 的 Project Adapter 经权限、
Revision、事务与恢复边界执行；本 crate 不提供第二个项目写入入口。
`PrefabDocumentError`、`SceneDocumentError` 是纯领域错误，项目错误映射由 Adapter 拥有。

直接 Cell 依赖为 `cell_id`、`db`（复用现有 AssetId）与 `math`（f64 仿射变换）。
本 crate 不依赖 ProjectSession、编辑器、UI、窗口、GPU 或具体来源格式 SDK。

`asset` 提供 Model/Material/Texture 的静态 v1 描述、typed Blob 与纯校验，
`ModelAsset::decode_primitive` / `TextureAsset::decode_mips` 在输出预算内检查元数据、
Blob 长度/摘要和现有内容不变量，再按小端顺序解码；不会直接将任意字节转成 GPU 顶点。
`provenance` 提供 SourceMap/ImportReport 和有界记录编解码。正式字段、坐标、字节布局
和预算见[静态资源格式 v1](docs/asset-format-v1.md)。

`import_record` 提供 [来源记录 v1](docs/import-record-v1.md) 及候选绑定解析。
`projection` 提供只读静态 Scene/Prefab 展开、稳定实例身份、共享 Primitive 引用与 f64 世界边界；
契约与限制见[静态场景快照](../scene_editor/docs/static-scene-snapshot.md)。
`picking` 提供屏幕射线、AABB 粗筛、三角形求交和最近命中结果；实现和后续 BVH 路线见[三维场景拾取](docs/picking.md)。
来源转换由 [cell_3d_tools](../three_d_tools/README.md) 实现；动画、动态实例运行、渲染和特效
尚未实现。设计与实际进度分别见
[三维资源设计](../docs/architecture/three-d-asset-system.md)和
[实施记录](../docs/development/three-d-implementation-progress.md)。

## 验证

```bash
cargo test --locked -p cell_3d -p scene_editor
cargo check --locked -p cell_3d -p scene_editor --target wasm32-unknown-unknown
```

固定 v1 fixture 检查字节、身份、重开及纯错误分类；项目权限、复制、引用、Undo/Redo 与
保存重开继续由 scene_editor 的项目会话集成回归覆盖。编译不代表三维渲染或 GUI 已验收。
