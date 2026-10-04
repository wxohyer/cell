# 单根 Prefab Definition

当前 Scene/Prefab 权威文档与纯校验位于 [`cell_3d::document`](../../three_d/README.md)，
Project Adapter、语义发现与编辑位于 [`scene_editor`](../../editor/scene/README.md)。
当前唯一格式为 `cell-baseline-1` / schema 1，采用[当前稳定材质绑定](../../three_d/docs/material-bindings.md)，
完整格式身份与拒绝旧输入合同见[格式基线](format-baseline.md)。

当前 `PrefabProjectAdapter` 独立支持 `AssetKind::Prefab`，`SceneProjectAdapter` 只支持 Scene。
`cell_editor` 分别注册并路由两种领域，不将 Prefab 包装成可编辑的 Scene 格式。

## 格式与身份

PrefabDocument 使用必填 `format_generation: "cell-baseline-1"`、`schema_id: "cell.prefab"`、
`schema_version: 1`、固定 root 和内嵌当前 SceneDocument。内外仅接受自己的完整当前身份。
它必须保持同一个根 Entity；实体/组件沿用 Scene 类型化 ID 和校验内核。
新文档根/Transform ID 从 AssetId 命名空间稳定派生，查询初始投影没有持久副作用。
复制为目标资产重映射根、实体、组件及内部引用；保存基线和草稿共用映射。
Scene JSON 与 Prefab JSON 互相拒绝解码，不依据扩展名或放宽 supports 判定格式。

## 能力与边界

`cell.prefab` 投影使用 `prefab/` 路径与 `prefab.*` 操作/参数，沿项目查询端口发现。
Definition 支持根下层级、兄弟排序、Transform、内建/自定义组件、保存、复制与项目 Undo/Redo。
固定根不能删除、重新挂接或变为第二个根；查询不会提供这些操作。

Prefab 的实体/组件编辑直接复用 Scene 的文档操作内核；没有第二套事务或 Undo。
嵌套 Prefab、variant、自动传播和 Unpack 不支持；包含 PrefabSource 或 PrefabInstance 的
Definition 编码被拒绝。Scene 当前实例保存 Definition AssetId、稳定实例根和 root local key；
已有[静态定义树展开](../../editor/scene/docs/static-scene-snapshot.md)，新材质绑定预览仍明确拒绝。

## 跨资源引用

模型、材质、动画、Prefab 槽声明预期 AssetKind；Custom 的类型化 AssetId 可引用任意活动资产。
ProjectSession 在准备、应用、查询及 Undo/Redo 恢复引用时先检查读取权限，再检查活动身份和类型。
文字中形似 ID 的内容不作为引用扫描或重写。

变更的工作副本生成 `domain:<adapter-domain>` 角色的 Catalog 依赖；普通导入、复制和外改接收
也经过这一检查，已有其它角色不被覆盖。依赖关系与正文共用 ChangeSet 和历史。
为保护旧 Catalog 缺少索引的项目，删除前还核对注册领域的当前正文引用；读取预算 256 MiB，
完整性或预算失败时拒绝删除，且不在诊断中输出被扫描源文档内容。

权威接口见[领域发现](project-domain-discovery.md)，实例系统后续方向见
[Scene 文档系统](scene-document-system.md)。当前应用的领域入口与实际完整 Viewport 产品能力应分别验收。
