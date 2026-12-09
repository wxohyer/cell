# Scene / Prefab 稳定材质绑定

当前完整作者格式以明确 Scene/Prefab 身份和版本 1 创建，直接支持稳定绑定。
旧位置材质和属性覆盖不再属于正文，解析时拒绝这些字段。

## 目标与值

`SceneComponentKind::MeshRenderer` 保存 `material_bindings: Vec<MeshMaterialBinding>`：

| 字段 | 类型 | 语义 |
| --- | --- | --- |
| model | AssetId | 必须等于所属 Renderer 的 Model |
| slot | LocalId | Model 内稳定材质槽；不是数组位置或显示名称 |
| material | Option<AssetRef> | 指定 Material（可含精确 revision），或明确无材质 |

`SceneComponentKind::PrefabInstance` 保存 `material_bindings: Vec<PrefabMaterialBinding>`：

| 字段 | 类型 | 语义 |
| --- | --- | --- |
| prefab | AssetId | 必须等于当前实例的 Definition |
| entity | SceneEntityId | Definition 内实体 |
| component | SceneComponentId | 该实体拥有的静态 MeshRenderer |
| model | AssetId | 该 Renderer 使用的 Model |
| slot | LocalId | 此 Model 内的稳定材质槽 |
| material | Option<AssetRef> | 指定 Material（可含精确 revision），或明确无材质 |

没有目标记录表示继承；记录存在且 material 为 null 表示明确无材质。同一组件内目标不得重复，
即使覆盖值不同也拒绝。空绑定集合不序列化；格式基线与身份仍是必填字段。
每份文档最多 16,384 个绑定；没有增加 SkinnedMeshRenderer 覆盖或嵌套 Prefab 路径。

## 校验与依赖

纯内核拒绝错属与重复目标；当前 codec 拒绝位置材质数组和旧属性覆盖，
以及 Prefab 内外版本不一致。跨资源语义仍由 `scene_editor` 的领域 Adapter 解释，
通过[Project 通用协议](../../project/docs/domain-relations.md)读取经过授权和完整性检查的描述。

Definition entity → component → MeshRenderer → Model → slot 的完整链必须成立。
Material 为 null 也必须检查目标；Some 值必须是 Material，精确 pin 不得丢失。
依赖使用候选 Catalog 的保存版本或精确 pin，不以未保存草稿替代。
每轮对同一 Model、Definition、Material 描述只解析一次，复用解析结果；缺少的描述要求按
完整资产、种类和精确 pin 去重，不因大量绑定共享资源耗尽要求数预算。不加载几何或纹理块。

正式引用枚举包含 Definition、目标 Model 和 Some(Material)，为删除保护提供相同身份。
组件完整记录进入语义 Diff；领域根的格式身份与版本由当前 Adapter 严格验证。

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

## 仍未覆盖

- 槽来源身份必须遵守不复用规则；关系存在性检查不能区分任意重导入时冒用原 LocalId 的新槽。
  正式重导入入口须在后续来源身份阶段承接该不变量。
- PBR、Material 参数编辑 UI、SkinnedMeshRenderer、嵌套实例、variants 和任意属性路径覆盖
  不在本格式批次中。实际平台与视觉结果以[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)为准。
