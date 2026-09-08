# scene_editor

`scene_editor` 拥有 Scene/Prefab 的项目 Adapter、语义发现、Action 与历史接入。
权威文档、稳定 ID、层级、组件、Transform 与纯校验由
[`cell_3d::document`](../three_d/README.md) 提供；调用方直接依赖新内核，本包不重导出旧路径。
`SceneProjectAdapter` 将 Scene 接入 ProjectSession。
`ThreeDResourceAdapter` 将 [Model/Material/Texture v1](../three_d/docs/asset-format-v1.md)
接入候选资源图，校验分块与具名引用。`ImportRecordAdapter` 留存来源与固定 baseline；
`StaticGltfImport` 将 [静态来源转换](../three_d_tools/docs/static-gltf.md) 接入正式暂存和准备端口，
同时生成引用真实 Model 的单根 Prefab，并将来源和初始 baseline 纳入同一次发布。
`SceneResourceSnapshot` 从授权端口读取作者草稿与固定资源版本，展开静态实例并复用不可变几何块，
见[静态场景快照](docs/static-scene-snapshot.md)。两个应用组合根已经注册三维资源与来源记录；
来源选择、场景放置和视口仍在后续增量，资源编辑 Action 尚未提供。
独立 `PrefabProjectAdapter` 支持[单根 Prefab Definition](../docs/architecture/prefab-definition.md)，
与 Scene 共享实体/组件操作内核，格式、语义路径和领域注册独立。

加载/操作验证父子双向关系、根归属、ID 与 map key、组件唯一所有权及唯一 Transform。
Action 引用绑定当前文档及完整组件 owner 路径。语义投影保留根/兄弟顺序和完整作者组件记录，
材质、动画与任意自定义属性名的变化均可观察。

本 crate 不依赖 `render`、`wgpu`、`winit` 或运行时 ECS。渲染场景、GPU Handle、空间索引、选择与
Gizmo 都是可重建投影，不进入持久文档或 Undo。

```bash
cargo test --locked -p scene_editor
cargo check --locked -p scene_editor --target wasm32-unknown-unknown
```

架构见[轻量 Scene、Prefab 与 3D 资源文档系统](../docs/architecture/scene-document-system.md)。

授权查询和审阅后应用使用[项目领域发现端口](../docs/architecture/project-domain-discovery.md)，
查询读取当前草稿，领域适配器不建立独立历史。
