# 场景编辑与 glTF/GLB 来源接入

调用方持有唯一 `ProjectSessionHandle` 和任务宿主；本模块不打开工程、不维护选择或第二份 Undo。
授权场景读取见[静态场景快照](static-scene-snapshot.md)，来源转换见
[静态 glTF](../../../three_d_tools/docs/static-gltf.md)。

## 编辑准备

`SceneEditTarget` 固定完整 Project/Scene 身份及预期项目 Revision。
`prepare_scene_edit` 读取授权作者文档并检查领域、身份、摘要和版本，再准备正式项目命令。
返回的 `ProjectPreparedCommand` 只能通过原会话 `apply_prepared` 应用；旧计划不能覆盖后续修改。
这也适用于 Save：准备后出现新编辑时，旧 Save 不会顺带保存用户尚未审阅的新内容。

支持显式 parent 的创建、显式实体删除、层级换父级与兄弟重排、单轴或完整 XYZ 平移、完整局部 TRS、显式 Prefab 实例化与保存。
平移保留完整旋转和缩放；`SetTransform { entity, transform }` 校验有限值、归一化四元数与非零缩放，
复用 `scene.transform_set`；负缩放合法，完整 Transform 精确相等时返回 `None`。
未变化的坐标、层级顺序与干净 Scene 保存也返回 `None`，不产生历史。
作者文档各自最多 16 MiB；传入的 OperationContext 还约束累计读取字节与取消。
Prefab 在同一项目 Revision 下经独立授权读取，不能以 UI 缓存代替。

应用必须把输入草稿绑定到用户所见的 Project/Scene/实体/Revision。完整 TRS 在手势结束时
一次提交；切换目标、失焦与取消不能把旧输入重定向到新实体。异步读取完成时再次校验目标代次。
Prefab 实例只修改 Scene 内的 placement root，不写展开节点或 Prefab 源。
已发布结果即使随后切换 Scene，也必须消费其项目 Diff/历史；只限制自动选择不能跳到新 Scene。

`ReparentEntity { entity, parent, index }` 与 `ReorderEntity { entity, index }` 分别准备已有
`scene.entity_reparent` / `scene.entity_reorder`。实体与父级必须存在于目标 Scene，不能将实体
移入自身或后代；`parent: None` 表示 Scene 根列表。两者都完整保留本地 Transform，
换父级后世界空间效果按新层级求值，不自动换算坐标。

`index` 沿用领域内核约定：先移除被移动实体，再按剩余兄弟列表的位置插入；超出列表末尾
按末尾处理。准备入口使用有检查的 `usize` 到语义 `i64` 转换，不截断或绕回索引。
同父级同位置及夹到末尾后仍未变化的请求返回 `None`。一次实际移动只有一个项目事务，
Undo/Redo 恢复完整父子关系、兄弟顺序和原持久身份；保存与重开沿用相同层级校验。

## 选择片段、批量删除与完整副本

`copy_scene_fragment` 只提取调用方当前授权快照，返回不可变的版本化 JSON 文本；不读取 Widget、
写入作品或增加历史。片段固定来源 Project/Scene 和 Scene schema，最多 8 MiB、8192 个实体、
65536 个组件。父子同时选择只保留最外层子树，根顺序沿用作者层级顺序。

`DeleteEntities` / `CloneEntities` 分别准备 `scene.entities_delete` / `scene.entities_clone`，
一次批量操作对应一次事务。已有 `CloneEntity` / `scene.entity_clone` 同样复制完整子树；
保留 name、active、局部 TRS、所有组件、子层级、Prefab 来源和材质引用，不再只创建 Transform。
副本位于各自来源的下一个兄弟位置，副本根名称追加 ` Copy`，后代名称保持。
当前 `attachment` 的 Slot 绑定目标及其祖先子树不可复制；
Inline 与 Shared 使用相同限制。菜单提前禁用并显示原因，领域 Command 仍执行相同预检。
原生菜单恢复窗口焦点只允许一次精确的激活代次，作品身份、修订和选择必须继续匹配；
失效请求显示取消原因。未绑定实体的菜单与快捷键复用一次可撤销的复制事务。

`PasteFragment { payload, parent }` 准备 `scene.fragment_paste`，支持同项目内同 Scene 或跨 Scene；
来源随后更改或删除不改变片段内容。目标父级为 `None` 时追加到 Scene roots，否则追加到该实体的
children。目标 Scene schema 较低时整体拒绝，要求用户显式迁移，不隐式改变文件格式。
最终作者文档最多 16 MiB；JSON 解析前检查字节预算，解析后验证记录数、层级和组件完整所有权。

每次 Paste/Duplicate 新建全部 Entity、Component、PrefabInstance ID。内部自定义实体引用、
Prefab local-to-entity 和 v1 实例属性覆盖中的实体值随同重映射；Model/Material/Animation/Prefab
资源及固定 revision 保持，稳定材质绑定中的 Definition entity/component 仍指向原 Prefab 定义。
同 Scene 的片段外实体引用仅在目标仍存在时保留；跨 Scene 的片段外实体引用整体拒绝，不能因偶然
出现相同 ID 而自动建立关系。删除会导致仍存活的自定义组件或 Prefab 记录悬空时同样整体拒绝。
Prefab Definition 根的不可删除/不可复制为兄弟根约束保持；实例的投影子节点不进入片段。

`created_scene_entities` 从 Applied 的完整 Diff 与 author containment 关系恢复新增根集合。
`created_scene_entity` 只在恰好一个新增根时返回它，允许该根同时创建多个后代；多个根不隐式挑选。
应用必须在原文档上下文仍有效时更新选择，迟到 Applied 的项目历史仍按既有协议消费。

## 稳定材质编辑

`SceneEditRequest::SetMaterialBinding` 通过正式 `scene.material_binding_set` Action 修改一个
完整 `SceneMaterialTarget`；Prefab Adapter 同样公开 `prefab.material_binding_set`。
直接 Renderer 固定 entity/component/Model/slot，实例额外固定保存 Definition 的
Prefab/entity/component/Model/slot。槽位序号只用于显示，不参与持久绑定。

值为 `Inherit`、`Material(AssetRef)` 或 `None`，分别移除覆盖、指定材质和显式无材质。
`prepare_scene_edit` 对相同 Material/None 返回 `None`，不创建事务；原始 SemanticAction
仍按独立事务处理。没有覆盖时重复请求 Inherit 明确拒绝，防止删除不存在的
记录跳过完整目标校验。移除已有记录前的授权读取与修改后的候选验证共同保护目标身份。
Material 种类、精确 revision 归属和完整目标关系沿用 Project 的读取、准备、发布与历史校验。
每次成功修改形成一个 Undo 步骤；保存和重开不采用 UI 的派生显示状态。

当前 Scene/Prefab v1 直接包含稳定材质绑定，通过上述正式 Action 编辑。
新项目无须启用格式或升级；旧工程与旧作者文件不再读取或转换。

属性输入必须捕获 Project/Scene/作者 Revision、实体、完整槽目标和选项映射。
切换槽位、实体、项目或版本时，旧下拉选项不能作用于新的对象；只读、忙碌和失败预览禁用写入。

## 自包含 GLB

原生文档工程的桌面文件选择器使用 `prepare_document_gltf_import`，独立 CLI 的自包含 GLB 入口
使用 `prepare_document_glb_import`。两者共用 `three_d_tools` 转换及 Scene 领域 Adapter，
构造同一个 `ImportDocumentResources` Project Command。导入保留模型块、纹理块、独立材质、动画、
Prefab、来源文件和固定版本 provenance。已导入资源在一次事务中进入 Author 与 Saved，现有文档的
待保存修改保留在 Author。资源批量导入最多 128 MiB，每资源最多 48 MiB，含其正文和附属块。
命令 ID 固定新资源的身份，回执关联原请求；取消在转换期间生效，命令提交后继续接收原结果。
终端调用见 [Cell Editor CLI](../../../app/cell_editor_cli/README.md#原生文档分区工程)。

`import_self_contained_glb` 接受最多 64 MiB 的 GLB 2.0，无外部 URI；文件选择宿主必须在
整块读取/复制之前限制文件大小。转换的 decoded、working、output 分别限制为 128 MiB，
不把这些独立预算相加后声称为进程峰值内存上限。

每次导入使用新 request ID 组成来源命名空间和候选目录前缀，因此重复同名文件不会碰撞旧资源。
校验身份、版本、输入与取消后才创建暂存；正式转换器输出 Model/Material/Texture、来源记录和
唯一 Prefab，并在一次发布中应用。前缀仅改变候选路径，不改变身份、内容、权限或 Revision。

准备失败由转换器清理暂存；准备后取消或发布失败由共享入口清理，清理失败保留原始和清理错误。
调用方请求取消后仍须等待 Future 完成，不能直接丢弃正在运行的任务。
一旦发布成功，即使随后收到取消也返回 Applied；调用方必须刷新 Catalog/History 并消费该结果。
返回的 Prefab 是本次计划中唯一新建身份，导入不自动实例化到场景。

Native 与 Web 使用相同领域操作。原生文件对话框、Web File/ArrayBuffer、相机与 GPU 编码均留在
应用组合根；该 crate 不依赖 UI、窗口或 renderer。

## glTF/GLB 来源包

`import_gltf_source` 与自包含入口共用准备、取消与一次发布实现，接受一个规范 `.gltf`/`.glb` 文件名、
root bytes 和 Host 绑定的 `SourceResolver`。根文件仍最多 64 MiB，root + 外部来源累计最多 128 MiB；
decoded/working/output 仍各自 128 MiB，不作为进程峰值承诺。错误类型统一为 `GltfImportError`。
Cell Editor 的 `import_gltf_source_auto_into` 由 Host 选择预算配置并检测动画：Web 使用标准配置；Desktop 为多部件模型使用扩展配置，累计 decoded/output 各最多 768 MiB，单次 working 仍最多 128 MiB，根文件和来源包上限不变。Animation 描述最多 2 MiB，其他 3D 描述仍最多 1 MiB；项目图全部描述合计仍最多 16 MiB。
tools 对 URI 解码和包内规范路径进行校验，Host 必须在实际读取时维持目录身份、拒绝根外访问及超预算读取。

Mac 正式 Editor 用已打开目录 FD 绑定来源，逐级 no-follow 打开依赖，拒绝特殊文件和符号链接。
“取消导入”只触发同一 OperationContext 的 token；任务继续被轮询，消费 Applied 或清理结果。
浏览器文件选择仍只支持自包含 GLB；本轮未安排其它平台验证。
