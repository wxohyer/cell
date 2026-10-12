# 静态场景快照

`SceneResourceSnapshot::load` 是渲染前的只读准备入口。项目权限、Catalog、作者草稿、
持久修改及历史仍归 ProjectSession；快照不建立新写入入口，不把派生实体保存到 Scene。

## 读取和身份

调用方指定 Scene AssetId，并通过 `SceneSnapshotRequest` 一次携带 ProjectId、当前
ProjectRevision、`SceneSnapshotLimits` 和取消 Context。Scene、资产预览和渐进读取共享这个请求合同。
先经 `read_author_document` 读取完整当前作者正文，再冻结可信宿主 Catalog。
Prefab、Model、Material、Texture 的 `content` 每次都经 `read_resource_blob` 重新授权，
并核对精确资产/版本/role、正文摘要和冻结 Catalog。读取前后检查项目版本；最后重读作者正文，
同时验证物理 Head 与草稿一致性。失败返回错误，调用者保留上次成功快照并明确显示过期状态。

Scene/Prefab v1 的 AssetId 引用固定到本次 Catalog 的 current_revision；
Model/Material 与 Scene/Prefab 绑定内显式 pin 按精确版本读取，同一材质/纹理的多个 pinned revision 可共存。
浮动引用使用独立 current_versions 表，不能任取已加载的旧 pinned 版本。
本批只消费保存的资源描述，Prefab 未保存草稿不自动影响其他场景实例。

规范块按 BlobId 去重。上次同一项目快照中的 Arc 字节可复用；新快照仍对该资源重新授权和
验证描述/typed stream，不因缓存命中绕过权限。纯 Transform 或材质引用修改后，未变化的几何块读取量可为零。
取消或错误不会改动旧快照、作者文档、Catalog 或历史；快照更新由宿主一次替换。

## 会话 scalar 作者回显

`with_scalar_author_image` 接收原 ProjectSession 返回的 `ProjectSessionAuthorImage`，
在投影前核对 Project、Scene Asset、发布版本、`cell.scene` domain 和旧快照来源证明。
调用方仍须核对原 Session 及当前完整 cursor，不能把任意旧 image 当作活动作者租约。

支持的 scalar 操作不得改变资源引用。投影保留新作者正文的 document revision、dirty、
精确内容摘要和 `Some(image.cursor)`；已加载的 Model 与规范块沿用同一 Arc，原快照
不可变。App 异步接受回显使用实际 Accepted 回执的目标游标，同步重同步使用当前 Core image。

`with_scalar_author_body` 仍是只有正文的纯投影入口，明确不产生完整会话游标；不得据此
授予新的会话作者输入。非法身份、来源、正文或超预算 image 失败时不改变旧画面或驻留。

该路径仍解码完整 Scene、重建纯投影并计算正文摘要，不宣称零全文 codec。
`SceneSnapshotStats` 属于原 loader 生命周期，scalar 回显继承累计统计；历史读取值不是
本次命令新增传输量。零 payload 读取须由实际端口计数或批次前后差证明，不能通过将
累计统计清零来伪造，也不能混淆驻留量、复用量和读取量。

## 展开规则

`cell_3d::projection::project_static_scene` 接收已授权的 Scene 与版本化 Prefab/Model。
非嵌套 Prefab 要求作者根的 prefab_source 与唯一 PrefabInstance 组件精确配对；
local_key 为 root，local_to_entity 只映射 root 到作者根。非空 overrides 暂时明确拒绝。
Definition 子树使用 `(instance ID, definition entity/component ID)` 派生身份；
移动、重命名及实例重排不会分配新持久 ID。作者根与 Definition 根各保留自己的 Transform，
作者自行附加的子实体只跟随作者放置根。inactive 祖先使后代无 draw，但结构仍可见。

f64 `Affine3d` 完整组合父子矩阵，保留负缩放与非均匀缩放产生的剪切。
世界边界用局部包围盒八角点求得，有限输入组合溢出时明确失败。
GPU 使用相机原点相减后的 f32 矩阵；不先把大坐标截成 f32。
重复实例只生成矩阵与 `PrimitiveKey(Model AssetId + Revision, stable primitive LocalId)`，
不复制几何。Model 内节点/材质槽按稳定 LocalId 关联，Vec 重排不改变绑定。

旧 MeshRenderer 非空 materials 列表没有稳定 slot 语义，本批明确拒绝，不能按下标隐式绑定。
当前 Scene/Prefab 按 Model 默认值 → Renderer 覆盖 → Scene 实例覆盖解析材质；
记录缺失表示继承，显式空值停止继承并保留几何。所有绑定先验证完整目标，包含隐藏 Renderer
与未使用槽位。覆盖索引按 Renderer / 实例隔离，不写回共享 Model 或改变几何身份。
快照同时加载 Scene 与保存 Definition 引用的覆盖 Material，保留原始 pin。
`material_slots(entity, max_slots)` 返回选中实体的全部静态槽位、完整目标、当前值与最终来源；
不依赖可见 draw，按 LocalId 排序，超过累计预算整体失败。属性列表与视口共用纯继承解析器。
SkinnedMeshRenderer 也明确拒绝；Camera/Light/Animator/Custom 原数据保留，但静态网格展开不求值。
这不是完整动画、Material 参数编辑、拾取或 GPU 渲染实现。

## 预算与限制

默认作者单次 16 MiB，累计描述读取 32 MiB（含结束时的作者重读），唯一规范块 512 MiB，
最多 2048 个资源版本和 4096 个唯一块。OperationContext 另限制本次实际累计读取字节，
缓存命中不计传输量，但仍计驻留块预算。资源队列在入队时去重与限制数量。
快照统计分别报告描述读取、资源读取、复用字节和唯一资源字节；不把它们称为总工作集。

展开默认作者每文档 65,536 entities / 262,144 components，派生实体 100,000，
展开模型节点 250,000，draw 200,000，深度 1024（根深度 0），派生名称共 16 MiB。
独特模型缓存与 inactive 实例也计预算，防止隐藏对象规避限制。
验证和迭代提供协作取消；已有文档/typed stream 单次验证不是可抢占 worker。
Catalog 来自可信宿主完整视图，其复制、JSON 解码的内部开销及旧快照同时驻留不计入上述传输统计；
块转 Arc 的临时复制受每块 4 MiB 上限约束。本批不提供磁盘/GPU缓存淘汰或跨设备恢复。

## 显示需求与完整资源描述

`load_with_demand` 保留完整descriptor图的授权、manifest和身份校验，再按实际材质用途合并Texture payload需求。
`ResourceDemand::FULL` 是原`load`兼容入口；`UNLIT`裁PBR附加贴图，`FLAT`仅保留必要base alpha，
`GEOMETRY_ONLY`用于自定义工作室模型。被裁掉的Texture descriptor仍存在，但其payload不在blocks中，不能视为已就绪。
Effect引用的纹理有独立用途，不随Mesh的无光照显示消失。已选Blob继续逐typed用途校验，旧缓存不授予权限。
需求变化不改作者revision，调用方必须同时比较snapshot.demand并隔离迟到的读请求generation。
具体显示映射见[视图显示策略](../../../render/docs/view-policies.md)。

## 参数化来源与后台准备

当前 Scene/Prefab 的八种 Mesh 与 Bézier/NURBS 组件直接由作者参数派生。
`GeometrySourceKey::Model(PrimitiveKey)` 保留真实 Model 版本身份；
`Generated(GeneratedGeometryKey)` 由 generator version 和完整几何参数指纹寻址，
不生成隐藏 Model、不写 Catalog、不创建 Blob 或持久顶点 ID。材质、TRS、阴影开关不进入几何指纹。
`SceneProjection.generated` 保存私有生成器构造的不可变结果，重复参数和 Prefab 实例共享同一 Arc；
`PreparedResources` 按指纹接入共享 CPU cache，`VerifiedPrimitive` 与生成器共享已经验证的流。

投影首先检查全部 Scene/Prefab 元数据，再对包括 inactive 在内的组件逐项检查完整参数和
派生证明；匹配缓存只免除生成，不免除作者结构与参数核对。Native 快照读取的纯派生工作
通过窄后台 `ProjectionTask` 执行，释放 Future 或取消读取会在生成器有界检查点停止。
Project/Storage 的授权读取继续在同一端口执行，返回前保留原作者/Catalog/Revision 复核。
浏览器无该 Native worker，超过单批计算预算时返回明确 BudgetExceeded，保留旧快照。

派生输出另限 256 个组件、262,144 条可见 Line 段和 128MiB CPU/GPU 驻留；
生成中的候选限64MiB，全部属于现有共享资源总预算的子额度。新旧结果同时驻留计费。
Line 有独立世界空间投影和正常深度测试，Tube 使用相同 PBR Mesh、材质与拾取路径。
