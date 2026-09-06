# scene_editor

`scene_editor` 是 Unity 风格但保持轻量的 Scene/Prefab 权威文档层。它提供稳定
`SceneEntityId`、`SceneComponentId`、层级、内建/自定义组件、Transform、Prefab 实例和 AssetId
引用，并通过 `SceneProjectAdapter` 接入 ProjectSession。
独立 `PrefabProjectAdapter` 支持[单根 Prefab Definition](../docs/architecture/prefab-definition.md)，
与 Scene 共享实体/组件操作内核，格式、语义路径和领域注册独立。

加载/操作验证父子双向关系、根归属、ID 与 map key、组件唯一所有权及唯一 Transform。
Action 引用绑定当前文档及完整组件 owner 路径。语义投影保留根/兄弟顺序和完整作者组件记录，
材质、动画与任意自定义属性名的变化均可观察。

本 crate 不依赖 `render`、`wgpu`、`winit` 或运行时 ECS。渲染场景、GPU Handle、空间索引、选择与
Gizmo 都是可重建投影，不进入持久文档或 Undo。

```bash
cargo test -p scene_editor
cargo check -p scene_editor --target wasm32-unknown-unknown
```

架构见[轻量 Scene、Prefab 与 3D 资源文档系统](../docs/architecture/scene-document-system.md)。

授权查询和审阅后应用使用[项目领域发现端口](../docs/architecture/project-domain-discovery.md)，
查询读取当前草稿，领域适配器不建立独立历史。
