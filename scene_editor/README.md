# scene_editor

`scene_editor` 是 Unity 风格但保持轻量的 Scene/Prefab 权威文档层。它提供稳定
`SceneEntityId`、`SceneComponentId`、层级、内建/自定义组件、Transform、Prefab 实例和 AssetId
引用，并通过 `SceneProjectAdapter` 接入 ProjectSession。

本 crate 不依赖 `render`、`wgpu`、`winit` 或运行时 ECS。渲染场景、GPU Handle、空间索引、选择与
Gizmo 都是可重建投影，不进入持久文档或 Undo。

```bash
cargo test -p scene_editor
cargo check -p scene_editor --target wasm32-unknown-unknown
```

架构见[轻量 Scene、Prefab 与 3D 资源文档系统](../docs/architecture/scene-document-system.md)。
