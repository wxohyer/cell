# Scene / Prefab 稳定材质绑定 v2

Scene/Prefab 默认仍创建 v1；`SCENE_DOCUMENT_SCHEMA_VERSION` 仍为 1。
显式迁移后使用 `SCENE_MATERIAL_BINDINGS_SCHEMA_VERSION = 2`，Prefab 外层与内嵌 Scene
版本必须相同。Model、Material、Texture 继续使用[静态资源 v1](asset-format-v1.md)。

当前已提供文档格式、纯校验、Project 关系校验、引用枚举、复制与迁移，以及正式材质绑定
Action、属性区和静态继承解析。编辑流程见[场景编辑](../../editor/scene/docs/scene-editing.md)，
读取与显示规则见[静态场景快照](../../editor/scene/docs/static-scene-snapshot.md)。

## 目标与值

`SceneComponentKind::MeshRenderer` 新增 `material_bindings: Vec<MeshMaterialBinding>`：

| 字段 | 类型 | 语义 |
| --- | --- | --- |
| model | AssetId | 必须等于所属 Renderer 的 Model |
| slot | LocalId | Model 内稳定材质槽；不是数组位置或显示名称 |
| material | Option<AssetRef> | 指定 Material（可含精确 revision），或明确无材质 |

`SceneComponentKind::PrefabInstance` 新增 `material_bindings: Vec<PrefabMaterialBinding>`：

| 字段 | 类型 | 语义 |
| --- | --- | --- |
| prefab | AssetId | 必须等于当前实例的 Definition |
| entity | SceneEntityId | Definition 内实体 |
| component | SceneComponentId | 该实体拥有的静态 MeshRenderer |
| model | AssetId | 该 Renderer 使用的 Model |
| slot | LocalId | 此 Model 内的稳定材质槽 |
| material | Option<AssetRef> | 指定 Material（可含精确 revision），或明确无材质 |

没有目标记录表示继承；记录存在且 material 为 null 表示明确无材质。同一组件内目标不得重复，
即使覆盖值不同也拒绝。空集合不序列化，因此现有 v1 编码字节保持不变。
每份文档最多 16,384 个绑定；没有增加 SkinnedMeshRenderer 覆盖或嵌套 Prefab 路径。

## 校验与依赖

纯内核拒绝 v1 携带非空新绑定、v2 携带旧 `materials` 数组或旧 `overrides`、错属与重复目标，
以及 Prefab 内外版本不一致。跨资源语义仍由 `scene_editor` 的领域 Adapter 解释，
通过[Project 通用协议](../../project/docs/domain-relations.md)读取经过授权和完整性检查的描述。

Definition entity → component → MeshRenderer → Model → slot 的完整链必须成立。
Material 为 null 也必须检查目标；Some 值必须是 Material，精确 pin 不得丢失。
依赖使用候选 Catalog 的保存版本或精确 pin，不以未保存草稿替代。
每轮对同一 Model、Definition、Material 描述只解析一次，复用解析结果；缺少的描述要求按
完整资产、种类和精确 pin 去重，不因大量绑定共享资源耗尽要求数预算。不加载几何或纹理块。

正式引用枚举包含 Definition、目标 Model 和 Some(Material)，为删除保护提供相同身份。
组件完整记录进入语义 Diff，文档根另暴露 schema_version，使纯版本变化也可观察。

## 复制

绑定跟随已有 Project 资产映射，slot LocalId 始终保持。Material 单独映射；集合内的 pinned
Material 因缺少精确 revision 映射而拒绝复制，集合外 pin 原样保留。

| 复制集合 | Definition 身份 | Model 身份 |
| --- | --- | --- |
| 仅 Scene | Prefab、entity、component 全部保留 | 保留 |
| Scene + Model，未复制 Prefab | 全部保留 | 实例绑定仍锚定原 Definition 的 Model |
| Scene + Prefab + Model | 用新 Prefab 命名空间映射 entity/component | 跟随被复制 Definition 的 Model |
| 直接 Renderer / 单独 Prefab | 本文档实体/组件采用已有复制规则 | 与本 Renderer 的 Model 引用同步 |

Definition 的 entity/component 采用 `Namespaced(新Prefab).derive("entity/旧EntityId")` 与
`derive("component/旧ComponentId")`，不得使用当前 Scene 的命名空间或 `prefab/root` 标签。
保存 baseline 与草稿共享同一映射。

## 显式迁移与项目屏障

`migrate_material_bindings()` 只产生隔离的文档副本。v1 中旧材质数组和旧覆盖均为空时，
可升级为 v2，所有实体/组件/实例身份保持不变；v2 再迁移返回 None。
非空旧覆盖没有可靠槽映射，明确拒绝，原字节不变。

持久迁移通过 `prepare_domain_migration` / `apply_domain_migration`，保留旧正文、草稿、
历史备份和恢复记录，形成历史屏障。新建和打开 v1 项目不会自动升级。
`minimum_document_epoch` 对 Scene/Prefab v1 返回 2、v2 返回 5；新建项目 Head 默认仍为 4。
准备计划暴露 target_epoch，取当前版本、迁移基础版本及所有相关作者正文要求的最大值。

采用 v2 时显式推进项目 epoch 5，阻止仅接受 2–4 的旧客户端继续修改 Model/Prefab，
从而绕过关系校验。新迁移意图使用 schema 3 并持久化 target_epoch=5；第一条屏障 Journal
就记录 after Head 5。恢复核对完整目标版本和单调性，不能将 5 降回 4。
Session 继续复用 epoch ≥4 的既有引用式草稿格式；Model/Material/Texture 的文档版本不变。

已注册领域的候选、保存 baseline、作者草稿及关系读取的精确版本共同决定最低项目版本。
Undo/Redo、恢复、读取和 raw content 描述读取也检查必要屏障。MetadataOnly 打开不执行
全领域正文验收，未知或未注册领域不会自动获得此保障。

## 仍未覆盖

- 槽来源身份必须遵守不复用规则；关系存在性检查不能区分任意重导入时冒用原 LocalId 的新槽。
  正式重导入入口须在后续来源身份阶段承接该不变量。
- PBR、Material 参数编辑 UI、SkinnedMeshRenderer、嵌套实例、variants 和任意属性路径覆盖
  不在本格式批次中。实际平台与视觉结果以[实施记录](../../docs/development/three-d-implementation-progress.md)为准。
