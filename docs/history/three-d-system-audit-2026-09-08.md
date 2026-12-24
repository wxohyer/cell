# 三维资源、场景与渲染系统源码审计

日期：2026-09-08。基线：`/Volumes/App/Cell`，`main @ 6c1f17a`；任务开始时工作区干净。
状态：**源码审计快照；本次未运行测试、性能测量或图形验收，不表示规划能力已实现。**
范围：`scene_editor`、`db`、`project`、`animation`、`core`、`math` 与 `render` 的三维相关入口。
设计承接：[统一三维资源与场景体系](../architecture/three-d-asset-system.md)。
本文的行号指上述提交；后续迁移后应以相应模块的当前 README 与源码为准。
后续用户已明确旧三维实验可直接废弃。本文“保留旧playground作对照”等迁移建议已被
[当前实施步骤](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-plan.md)的退役清单替代；源码事实仍为原审计快照。

## 1. 当前正式入口与所有权

| 入口 | 已核实事实 | 对重构的约束 |
| --- | --- | --- |
| [Scene 内核](../../editor/scene/src/lib.rs)，14–27 行 | SceneEntityId、SceneComponentId、PrefabInstanceId 在本 crate 定义；SceneDocument 为 schema v1 | 抽取时保留 ID 前缀、字节格式和根/兄弟顺序，旧路径可 re-export |
| [Prefab 文档](../../editor/scene/src/prefab.rs)，17–85 行 | `cell.prefab` v1，固定单根、内嵌 Scene；根身份由 AssetId 命名空间派生 | 迁纯文档与校验，不能把 Project Adapter 也拖入数据核心 |
| [Scene Adapter](../../editor/scene/src/project_adapter.rs)，27–75、178–195 行 | 编解码校验、完整 SemanticRef、Revision 和正反 Diff | 留在 scene_editor；继续经过统一 ProjectSession |
| [资源身份](../../db/src/resource_id.rs)，7–17 行 | AssetId、AssetRevisionId、BlobId 正式定义在 db，内容摘要与对象身份不同 | 不在 cell_3d 另造同名资源 ID |
| [资源目录](../../db/src/resource.rs)，13–27、94–139 行 | 已有 Model/Material/Texture/Animation 等 AssetKind、版本、依赖与 Checkpoint | 保留唯一 Catalog；三维格式只定义领域语义 |
| [领域适配契约](../../project/src/domain.rs)，29–89 行 | 提供引用、复制、迁移、动作与提交校验 | Project 不反向依赖三维、渲染或具体来源格式 |
| [动画入口](../../animation/src/lib.rs)，10–22 行 | 通用曲线/补间与骨骼类型共存 | 通用能力留 animation，三维骨骼/片段可迁 cell_3d |
| [运行时 World](../../core/src/ecs/world.rs)，13–17 行 | 基于 TypeId/HashMap/Any 的轻量 ECS | 是可重建运行容器，不是作者文档或持久 ID |

依赖事实以 manifest 为准：[scene_editor](../../editor/scene/Cargo.toml) 依赖项目/语义/db，
不直接依赖 render、wgpu 或 core；[animation](../../animation/Cargo.toml) 依赖 math，glTF 为可选 feature。
[db](../../db/Cargo.toml) 还依赖 core、权限与存储，因此复用 db::AssetId 会保留相应构建耦合。
若另批抽取公共资源 ID，必须保持旧入口 re-export 与序列化，不能与数据格式迁移混为一个提交。

## 2. Scene 与 Prefab 可复用能力及缺口

- SceneDocument 使用 BTreeMap，父子与同级顺序显式保存；[结构校验](../../editor/scene/src/lib.rs)
  304–356 行验证无环、完整根归属、组件唯一所有权、唯一 Transform 与规范化四元数。
- [引用发现](../../editor/scene/src/discovery.rs) 156–214 行为 Model、Material、Animation、Prefab
  声明预期 AssetKind；Custom 与 override 的类型化 Asset 引用也被收集。
- [Prefab 实例创建](../../editor/scene/src/lib.rs) 85–120 行只建立实例根、Definition 引用、
  `local_key = root` 和空覆盖；没有加载、展开或绘制完整 Definition 树。
- [Prefab 校验](../../editor/scene/src/prefab.rs) 71–83 行显式拒绝嵌套与 variant。
  定义自动传播、实例冲突解决与 Unpack 不能从已有字段推断为已实现。
- 首个静态场景闭环需要有深度/实体数/依赖预算的 Prefab resolver，生成可重建实例投影。
  未修改的继承内容不复制成第二份作者实体；运行句柄绑定场景实例与 generation。
- [组件格式](../../editor/scene/src/lib.rs) 410–450 行的材质覆盖仍是顺序列表，skin 是可选字符串；
  Camera 缺正交 size，Light 缺 spot cone 与完整物理单位定义，尚无 BlueprintBehaviour。
- 当前 Scene 校验只对 Transform 做数值语义检查，未全面检查 Camera near/far/FOV、灯光值、
  Animator 参数和 Prefab 两处实例记录的一致性。渲染编译前需增补组件校验。
- PrefabDocument::validate 当前返回 ProjectCommandError（prefab.rs 57 行）；抽取时改为纯领域错误，
  scene_editor 再转译项目错误，避免三维核心依赖项目事务层。

早期回归入口 `editor/scene/tests/project_session.rs`（历史基线 `cce021c8`，当前已由 [document_pages.rs](../../editor/scene/tests/document_pages.rs) 替代）覆盖千实体 roundtrip、
复制身份映射、审阅后应用、独立 Prefab 格式、跨资源引用和保存重开；本次只查看测试源码，未重新运行。

## 3. 大 Blob 与导入事务是首期前置工作

| 当前证据 | 对未来大模型的影响 | 所需增量 |
| --- | --- | --- |
| [ImportFiles](../../project/src/command.rs)，42–45、80–83 行只有文件名和 Vec bytes | 不表达预分配资源 ID、跨资产引用、更新/删除及来源映射 | 通用候选资源图提交契约，具体三维类型留在领域适配器 |
| [导入实现](../../project/src/transaction.rs)，664–701 行新建 AssetId，并 clone 全文件进 clean WorkingCopy | 不能直接复用为稳定重导入；大 bytes 进入命令与工作状态 | 小描述与大块数据分离，计划引用校验后的 staging handle |
| [WorkingCopy](../../project/src/resource_operation.rs)，50–55 行保留正文 Vec | 网格、贴图、Mocap 不应作为可编辑大 JSON 反复复制 | 作者草稿仅存描述和引用；Undo 保存元数据与 Blob 引用 |
| [AssetRevision](../../db/src/resource.rs)，94–102 行已有 BlobReference 列表 | 数据结构可表达多 Blob，不等于端到端已支持 | 显式发布并保留主描述、网格流、图像与动画块的归属 |
| [commit_revision](../../db/src/resource_repository.rs)，160–207 行只写单 content Blob | 不能仅把 Blob 摘要嵌进描述就认为恢复与保留完整 | 增强多 Blob 校验、原子关联及版本闭包装载 |
| 保留报告（`../../project/src/retention.rs`），18–19、87–118 行只读、禁用删除、总扫描512 MiB | 不是面向大型三维工程的生产 GC 或流式索引 | 作者版本保留与可删除派生缓存分开规划 |

应复用 [PreparedProjectCommand](../../project/src/prepared.rs) 的不可改写输入、已分配身份、
版本绑定和一次消费机制。工具不得绕过 Session 直接修改 Catalog，也不得自建一套资源数据库。
候选图包含创建/更新/删除、依赖、来源映射、子引用修复和版本前置条件；它们共用一个 ChangeSet。
staging handle 需要 Project/ImportRun 归属、摘要、长度与校验状态，发布前校验完整候选闭包。
取消或失败不改变旧 Head；重导入不能将新骨架与旧权重/动画混成一个运行快照。

当前 [ProjectTaskHost](../../project/src/task_host.rs) 51–55 行在 Web 使用 spawn_local，
它不是 CPU Worker。大模型解析/cook 必须分片让出执行或使用专门 Worker；async 本身不消除阻塞。

## 4. 骨骼与动画必须修正语义后再迁移

可复用基础是 [Skeleton::try_new](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/animation/src/skeletal.rs) 56–99 行的长度、映射、父索引、
无环校验和独立拓扑顺序，允许父关节出现在子关节之后。以下是静态路径分析，不是本次运行复现：

| 源码位置 | 当前行为 | 新内核要求 |
| --- | --- | --- |
| [glTF 导入](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/animation/src/io/gltf.rs)，71–88、239–251 行 | 找最近 joint 父级，却只保留当前 joint 的 local TRS，跳过非 joint 祖先 | 保留完整节点层级；Skeleton 与特定 SkinBinding/inverse bind 分离 |
| 同文件115–119 行 | 非 joint 节点动画被跳过 | Clip target 使用稳定节点/属性身份，覆盖普通节点变换 |
| 同文件133–165 行 | 未读取 sampler interpolation；时间和输出直接 zip；morph 权重丢弃 | 显式 STEP/LINEAR/CUBICSPLINE、切线与 morph；不支持时明确拒绝或报告烘焙损失 |
| [片段采样](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/animation/src/skeletal.rs)，194–202、291–301 行 | Clip 总取模，Animator 非循环 clamp 到 duration 后仍回到起点 | 采样与播放循环策略分开，覆盖非循环终点回归 |
| 同文件220–250 行 | 每个 Animator 独占 Skeleton/Clip 与运行数组 | 共享不可变资源，每实例独立 time/pose/scratch |
| 同文件319–347 行 | 每轨道每帧线性扫描关键帧 | 顺序播放游标、随机 seek 二分、压缩与误差预算 |

现有三维骨骼消费端是 [render_playground](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/arena/render_playground/src/playground_app.rs)，
迁移面有限。animation 不能反向 re-export cell_3d；否则通用动画与三维之间形成依赖环。
Mocap 的骨架 profile、重定向、root motion、接触事件、面部/morph 曲线和时间码应有独立契约；
状态机、混合树、IK 与重定向不可作为当前 animation graph 原型的既有产品能力。

## 5. 渲染入口与资产边界

- [RenderGraph](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/graph/render_graph.rs) 5–41 行是按插入顺序执行的节点列表；
  没有资源读写声明、依赖编译、跨帧资源或暂存资源生命周期模型。
- [ForwardPass](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/graph/pass/forward.rs) 6–25 行是明确占位，尚未提交三维绘制；
  不能以 RenderGraph/ForwardPass 的名称宣称已有现代可配置三维管线。
- 实际三维绘制在 [playground renderer](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/playground/renderer.rs) 541–585 行，
  单个 pass 按 skybox、model、grid、UI 顺序绘制，尚未由资源依赖图编译调度。
- [StandardMaterial](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/scene/material/standard.rs) 7–22 行描述部分 PBR 参数，
  86 行起直接从 glTF 转换；应把规范材质语义移到 cell_3d，来源转换移到 tools。
- [model shader](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/shaders/model.wgsl) 242–265 行把 roughness 映射为 shininess，
  使用 `pow(N·H)` 近似高光；334–340 行 transmission 只是基色混合项，不能称为 GGX PBR 或真实透射。
- [环境描述](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/scene/light/ambient.rs) 有 IBL 字符串，
  [方向光](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/scene/light/directional.rs) 有 casts_shadows，但实际 model shader 未采样 IBL/阴影。
  [skybox shader](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/shaders/skybox.wgsl) 92–102 行只对天空盒 tone map，没有统一 HDR 合成链。
- [GPU Model](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/playground/model.rs) 119 行直接 gltf::import(path)，797–805 行烘静态 world
  transform，965–981 行按 primitive 建纹理，592 行只有一个 mip；共享模型与资源缓存需重新建立。
- 同文件986 行把 AO 开关绑到 metallic-roughness 纹理，991 行关闭 emissive texture；
  1378–1395 行统一 alpha blend 且开启深度写入，缺 Opaque/Mask/Blend 队列。
- 同文件196–203 行使用顶点阶段 storage buffer；[bootstrap](../../render/src/core/bootstrap.rs)
  69–85 行仅协商线框及 downlevel limits。需要显式能力分档，不能从 wasm 编译通过推断蒙皮可运行。
- 渲染保留 GPU buffer/texture、shader、pipeline、上传和只读场景投影；作者格式不得序列化 GPU Handle。
- `math` 中 [Mesh3d](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/math/src/mesh3d.rs) 与 [模型 I/O](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/math/src/io/mesh3d.rs)
  属于待迁三维领域。Mesh3d 139–144 行混合顶点、子网格、材质和纹理；I/O 18–61 行含 OBJ 文件操作与
  glTF 导出，应拆数据定义和来源工具，不把旧容器原样提升为中间格式；math 不反向依赖新三维库。
- 真实 UI 入口是 [UiMeshRenderer](../../render/src/ui/mesh_renderer.rs)，1191、1264 行维护 painter order；
  1127–1180 行 render_to_view 自建 encoder、Clear、submit。接入新图需要 encode/load 入口并保留兼容包装，
  不能破坏已经验收的 SVG 局部 MSAA、颜色、顺序和独立资源 consumer revision 契约。

材质字段存在不等于 shader 支持对应效果；导入支持、运行表示与渲染表现需分别验收。
旧 playground 保留为迁移对照，不应为它的局限扩充作者格式或直接宣称兼容全部来源资源。

## 6. 迁移顺序与验证边界

1. 抽取纯 Scene/Prefab/ID，保持 `.scene/.prefab` v1、domain key 和 golden bytes；Adapter 留原模块。
2. 建立小描述/大 Blob、稳定局部身份、来源映射及原子候选图发布；先验证失败恢复与内存上限。
3. 静态 GLB → Cell 资源 → Prefab resolve → Scene → 渲染 → 保存重开，首导即记录来源身份。
4. 修正 rig/skin/clip、完整层级、插值和 morph，验证同一模型两实例的独立动画。
5. 开放重导入与来源导出桥；保留 Cell 材质覆盖和 Prefab 编辑，明确冲突，不以文件名猜对象身份。
6. 接入独立运行实例与 Blueprint 端口；Stop 默认丢弃运行修改，显式写回仍经过项目事务。

性能应分别测作者文档、导入峰值、Blob 加载、运行更新、GPU 上传与帧时间，不能用一个加载耗时代替。
[World::query](../../core/src/ecs/world.rs) 63–101 行会分配 Vec；运行热路径不应每帧扫描作者 BTreeMap、
克隆全场景或默认使用该查询结果承载大型渲染数组。紧凑索引与共享资源是派生运行数据，不是第二权威文档。
第一批至少保留格式/身份/保存重开/Undo/失败恢复测试，新增恶意尺寸、越界块、非法索引与骨架循环夹具。
Native、Web、实际渲染和视觉/交互证据分别记录；Windows、来源软件版本与高级效果没有实测时标为未验证。

原 [Scene 文档方案](../architecture/scene-document-system.md) 的“不迁移旧示例状态”指 render Scene/ECS；
本轮提议的 Scene 作者内核抽取是新的所有权调整，不代表把旧 GPU 场景提升为持久文档。
