# ADR-0018：采用 Unity 风格的轻量 Scene 文档并放弃旧渲染场景迁移

- 状态：Accepted
- 日期：2026-08-31

## 背景

现有 `cell_core::World` 与 `render::Scene/SceneGraph` 面向运行时和渲染，没有持久 Entity/Component
身份、确定性格式或编辑事务。新产品目标是轻量、实用、灵活、易扩展，并天然支持 Agent 语义
操作；强行迁移旧结构会把运行时 Handle 和 GPU 机制带入权威文档。

## 决策

1. 新建独立 `scene_editor` 领域 crate，不依赖旧 Scene/ECS 作为权威模型；
2. 使用 Unity 风格的 Asset + Hierarchy + Component + Prefab Instance 心智模型；
3. Scene/Prefab/Material/Texture/Model/Animation 都是项目 Asset，以 AssetId 引用；
4. SceneEntityId、SceneComponentId 和 Prefab local key 是持久身份；
5. SceneDocument 可确定性编码，运行时 ECS/GPU 状态由其投影重建；
6. 所有写操作进入 ProjectSession 的同一 History；
7. 旧 3D 代码暂时保留但不迁移、不兼容、不继续扩展为编辑文档。

## 后果

- 新场景编辑器可以独立演进，不背负旧渲染结构；
- Prefab 与资源引用保持简洁且便于 Agent 理解；
- 需要新增 Scene 文档、组件 schema、Adapter 和投影层；
- 完整嵌套 Prefab、复杂导入和性能空间分块延后；
- 删除旧 3D 项目必须另行评审，当前不做破坏性清理。
