# scene_editor

`scene_editor` 拥有 Scene/Prefab 的项目 Adapter、语义发现、Command 和资源读取。
`SceneProjectAdapter::new()` 与 `PrefabProjectAdapter::new()` 使用当前完整格式：
必填 `format_generation = cell-baseline-1`、独立 `schema_id`、`schema_version = 2`。
正常 codec 拒绝旧版本，不进行隐式转换；显式格式迁移与正常编辑/读取分离。
格式契约见 [当前格式基线](../../docs/architecture/format-baseline.md)。
作者 JSON 使用两空格缩进；紧凑与格式化编码在相同当前合同下具有相同语义和身份。

权威文档、稳定 ID、层级、组件、Transform 和纯校验由
[`cell_3d::document`](../../three_d/README.md) 提供。本包不依赖 UI、渲染或运行 ECS。
投影、空间索引、选择、Gizmo 和 GPU Handle 都不进入持久文档或 Undo。
所有作品修改经 ProjectSession 统一 Command；连续交互先建立临时 Draft，确认后提交一次完整候选。

## 作者能力

- Entity、层级、完整局部 TRS、实体启用、组件添加/删除、Prefab 实例化、片段复制/粘贴、批量删除。
- Point、Sun、Spot、Area 独立灯光组件与 Camera 光学参数、显式主相机引用。
- 八种独立参数化 Mesh 与 Bézier/NURBS 的 Circle/Free 组件；模板转换、闭合变化和普通参数编辑各有明确 Command。
- Orbit、PlanarMove、Fly 相机控制组件，使用完整 JSON 参数。
  `scene.controlled_camera_create` / `CreateControlledCamera` 在一个事务中创建 Entity、Transform、Camera 和控制器；
  保留已有主相机引用。普通 `CreateCamera` 独立可用。
  `scene.camera_controller_add/set/replace/remove` 与类型化 `SceneEditRequest` 共用相同执行路径。
  Set 保留相同类型和 ID；Replace 要求不同类型并分配新 ID；删除 Camera 同事务删除控制器并清除主相机。
  任何仍绑定退休组件的精确引用均导致候选拒绝，调用方须先显式解绑。
- 稳定材质槽经 `material_binding_set` 编辑；参数化组件的 `surface` 槽持有真实 Material 引用。
  MeshRenderer 使用具名绑定；SkinnedMeshRenderer 使用 Model 默认材质。
- Animator、Gaussian 和 Effect 绑定经正式类型化参数与资源引用修改。

创建几何、灯光或相机一次产生 Entity、Transform 和具体组件；普通曲线修改保留点 ID。
复制、片段和资源包统一重映射实体、组件、Prefab 实例、曲线点及闭合别名；引用固定版本时
必须提供真实 revision 对应关系。完整语义 Diff 描述持久正文变更，资源复制不猜测外部身份。

## 行为与资源关系

Scene/Prefab 仅使用 `attachment`：Inline 持有定义，Shared 持有真实 Library 资源与宿主 Slot。
编辑委托 blueprint_editor 的共享 reducer 和来源解析器，以所属 Scene/Prefab 的一条
`ApplySemanticAction` 提交完整作者候选与正反 Diff。局部目标校验实际 Entity/Component/Animator。
`behavior.extract_shared` 经 Project 的原子提取入口建立 Library 与替换来源；其 owner 正文仍须明确保存。

Scene 公开 `scene.ready/closed`，Prefab 公开 `prefab.ready/closed`；AudioSource 局部目标公开
`audio.ended(serial: Integer, reason: Text)`。其他实体/组件没有通用局部事件。
来源解析经 Project 授权描述符，固定版本不回退 current，浮动引用绑定同一冻结候选。
绑定目标子树不能携带 Owner 行为复制；完整资源复制保留行为并重映射其所有稳定身份。

`ThreeDResourceAdapter` 接入 Model/Material/Texture/Animation，`EffectAdapter` 接入 Effect，
`ImportRecordAdapter` 保存来源与固定 baseline。只读资源发现暴露真实节点、片段、材质槽与通道元数据，
不返回顶点或关键帧载荷，不建立作者工作副本。
可移植资源包校验描述符和附属块清单，引用改为导入事务分配的新资源与精确 revision。

## 静态读取与来源转换

`SceneResourceSnapshot` 从授权端口读取作者正文与固定资源版本，展开实例并复用不可变 CPU 块。
`SceneLoadPlan` 分批读取完整校验后的描述符与载荷，保留独立就绪度、预算、授权、取消和故障边界。
`SceneSnapshotReadPort` 统一正式 Project Reader 与冻结运行 Reader；Busy 有界退避不改变冻结身份。
来源含确切领域、作者来源与授权资源来源；没有来源证明的纯 fixture 不能用作运行输入。
缓存命中仍需当前描述符授权，复用快照必须核对依赖、物理 Head 和 ProjectRevision。

`AssetResourceSnapshot` 可独立读取 Model、Material、Effect 及纹理依赖，供资源预览和缩略图使用。
`StaticGltfImport` 与正式 glTF/GLB 导入接入同一准备/暂存/发布端口；有动画时生成真实 TRS/Skin 资源，
同时建立 Prefab 和来源记录。未知发布结果保留暂存清理句柄并查询回执，不能盲目重试。
普通导入、资源包导入与复制均沿 Native/Web Storage Port 的同一作品规则执行。

## Memory-first 会话与 Inline typed shell

真实 Cargo feature `memory-first-authoring` 转发
`blueprint_editor/memory-first-authoring` 和 `cell_project/memory-first-authoring`。
组合根须启用 `scene_editor/memory-first-authoring`。Accepted 作者修改与正式发布分离，
ProjectSession 唯一拥有作者状态、edit cursor、Undo/Redo、保存和恢复；没有 GUI 作者 shadow。

[SceneProjectAdapter](src/project_adapter.rs) 与 [PrefabProjectAdapter](src/prefab.rs) 的
`open_working_state` 通过 [blueprint_incremental](src/blueprint_incremental.rs) 复用
[EmbeddedBlueprintHost](../blueprint/src/embedded_incremental_adapter.rs)。冻结的 typed shell 保留
完整宿主和 wire image；Scene 的 `/attachment`、Prefab 的 `/scene/attachment` 路径、slot、
bindings 与完整资源引用不能由增量 delta 改写。宿主/引用完整校验在冷打开完成，引用授权由 Project 负责。

受支持的 Blueprint scalar、move、member delta 校验完整语义 scope、声明类型及引用不变性；
warm 编辑及 Undo/Redo 不做整宿主 codec/snapshot。Shared、无 Inline 附件或其他宿主修改保留
完整 Adapter fallback，不丢失已接受的 pending 修改。字节读取、保存及完整 fallback 可以 materialize
当前宿主，保持所有 Entity、Component、Transform、settings 与附件身份。

当前 generic cold opener 仍有一次 `encode_with_definitions`，用于 canonical 字节预算上界；
不将这次冷编码计入 warm 零 codec 承诺，也不声称结构编辑或所有读取都无需完整编码。

### 正式 Scene session planner

[editing](src/editing.rs) 的 `prepare_scene_session_edit` 与原 `prepare_scene_edit` 共用同一领域
operation mapper。新入口读取当前 accepted author document，保留调用方的 published revision，
并在异步读取及返回时校验精确 `ProjectEditCursor`；返回 `Option<ProjectCommand>`，自身不修改
作者状态、历史或发布 Head。调用方经正式 `accept_session_edit` 在相同 baseline 接受命令。

结构修改允许受控完整 materialization/Adapter fallback，不强制保存，不复制 App 领域语义，
不丢弃 pending Blueprint 编辑。`SceneEditRequest::Save` 不进入此 planner；保存使用独立的
`save_all_session_edits` lane。`created_scene_entities_from_changes` 从 accepted changes 提取新建
实体供选择，不伪造具有耐久发布含义的 `Applied` 回执。

契约与回归导航：[Memory-first 决策](../../docs/adr/0030-memory-first-editor-authoring.md)、
[结构会话回归](tests/session_structural_editing.rs)、[领域 inventory/history 回归](tests/project_session.rs)。

## 导航与验证

- [场景编辑与自包含 GLB 接入](docs/scene-editing.md)
- [静态场景快照](docs/static-scene-snapshot.md)
- [渐进场景读取](docs/progressive-scene-loading.md)
- [共享 CPU 资源](docs/shared-cpu-resources.md)
- [轻量 Scene、Prefab 与 3D 资源架构](../../docs/architecture/scene-document-system.md)
- [输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)

```bash
cargo test --locked -p scene_editor
cargo test --locked -p scene_editor --all-targets --no-fail-fast --features memory-first-authoring
cargo check --locked -p scene_editor --target wasm32-unknown-unknown
```

## 声音作者入口

`SceneEditRequest` 的 Source 创建/添加/替换、Listener 添加/替换/主引用设置，
统一映射 `scene.audio_*` 语义 Command。数字交互先 Draft，确认一次事务；
未绑定 clip 的 Source 可保存，绑定后依原始 Audio 资源路径授权读取，固定版本不回退。
声音仍是 WAV/MP3/OGG 原始内容，无额外声音描述文件或 Audio Adapter。
完整配置进入语义 Diff，Undo/Redo/保存沿用 ProjectSession；解码与设备在 App/音频模块。

Scene scalar 回显保留 Core image 的完整作者游标和已有资源 Arc，正文投影本身不授予会话租约。
来源、累计统计与完整 codec 限制见 [静态场景快照](docs/static-scene-snapshot.md)。
