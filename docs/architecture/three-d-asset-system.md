# Cell 统一三维资源、场景与运行体系

日期：2026-09-07。状态：**提案，待评审；新类型和目录均未实施**。

当前暂缓实施。先按[图标资源管理首期方案](../development/icon-resource-management-plan.md)
完成 UI 验收闭环，再评审三维工作；本文保留已整理的需求与设计，不是本期任务清单。

本方案将“移出 math 的 3D Mesh”扩展为统一的三维领域项目，覆盖资源中间格式、
导入与生成、Prefab、场景搭建和蓝图驱动运行。用户已确认外部格式指 **glTF/GLB**，
不包含灯具 GLDF。配套见[图标与二维图形方案](icon-and-graphics-system.md)、
[实施方案](../development/icon-and-graphics-implementation-plan.md)和
[源码审计](../history/icon-and-graphics-audit-2026-09-07.md)。

## 1. 总体模型

**任何外部三维内容先转换为 Cell 自己的、平台无关的三维资源描述，再由 Prefab、
场景编辑器与运行系统使用。** glTF 是主要交换格式，不是 Cell 权威场景格式；
Render 的 GPU Model 也不能成为作者资产格式。

```mermaid
flowchart LR
    External[Blender / Unity / glTF / GLB] --> Adapter[来源适配与依赖收集]
    Generator[参数化工具 / 程序生成] --> Candidate[候选 Cell 三维资源]
    Adapter --> Candidate
    Candidate --> Validate[校验 / 来源映射 / 差异预览]
    Validate --> Commit[ProjectSession 原子提交]
    Commit --> Assets[Cell 三维资源图]
    Assets --> Prefab[Prefab Definition]
    Prefab --> Scene[Scene 作者文档]
    Assets --> Scene
    Scene --> Compile[校验 / 编译 / 按平台加工]
    Compile --> Instance[SceneInstance / 模型和动画实例]
    Blueprint[Blueprint 场景节点] --> Port[SceneRuntimePort]
    Port --> Instance
    Instance --> Snapshot[只读渲染快照]
    Snapshot --> Render[render GPU 资源与绘制]
```

这是一套统一三维领域及工具链，不是让所有相关代码依赖一个含窗口、GPU、编辑器与
第三方软件的巨型库。数据定义和核心语义统一，导入工具、项目适配与渲染仍有窄边界。

## 2. 四层数据必须分清

| 层 | 内容 | 权威与可重建性 |
| --- | --- | --- |
| 原始来源 | blend、Unity 工程/导出包、gltf/glb、图片及其依赖快照 | 用于追踪和重新导入；不直接作为场景执行数据 |
| Cell 规范资源 | Scene、Prefab、Model、Mesh、Material、Texture、Skeleton、Skin、Clip 等 | 平台无关、可校验、稳定身份；作者修改经项目事务 |
| 编译/加工产物 | 优化顶点布局、LOD、纹理 mip/压缩、动画采样块、空间加速与依赖包 | 由资源版本、工具版本与目标配置确定，可删除重建 |
| 运行实例与 GPU | 当前 Transform/Pose、播放时间、临时实体、可见性、GPU buffer/texture | 每次运行的可变状态；不写入作者格式或资产 ID |

“中间格式”不是一个临时中转 JSON：它应成为 Cell 对三维语义的正式描述，
拥有 schema、验证器和版本迁移。通用文件用确定性结构化描述，大块网格/像素/动画数据
用有类型、有长度、有摘要的二进制块；不把数百万顶点塞进 Scene JSON。

第一阶段沿用现有 `.scene`、`.prefab` 文档与工程容器。新增模型等资源的 schema 单独评审，
暂不定义一个取代整个 `.cell` 工程的单体 3D 文件包。

## 3. 一个三维项目，按模块组织

拟建 `three_d/`（package `cell_3d`）为统一三维领域入口；
`three_d_tools/`（package `cell_3d_tools`）为对应的导入、生成、校验和加工工具。
它替代前一版较窄的 `cell_model` 提议，不同时保留两套三维资产核心。

```text
three_d/src/
  document/       # 从 scene_editor 迁来的 Scene/Prefab 内核、稳定身份和不变量
  asset/          # ModelAsset、资源引用、schema envelope 和依赖描述
  mesh/           # 顶点流、primitive、索引、材质槽、morph、LOD 描述
  material/       # 材质语义与参数；不含 GPU pipeline
  texture/        # 图像/纹理/sampler/用途与采样描述
  rig/            # 完整变换层级、Skeleton、SkinBinding、Pose
  animation/      # 3D clip/track、采样、混合和播放状态；按阶段提供
  runtime/        # 场景实例、实例身份、命令/查询、只读渲染快照
  procedural/     # 有界、确定性的基础生成算法
  format/         # Cell 格式编码、解码、校验与版本迁移
three_d_tools/
  src/import/     # glTF/GLB、后续 OBJ 等来源适配，输出候选资源
  src/cook/       # 法线/切线、LOD、mip、压缩、动画处理等加工
  src/inspect/    # 能力/依赖/格式诊断，清单与报告
  src/bin/        # 按需启用的CLI；默认运行库不拉入命令行和软件宿主
  integrations/blender/
  integrations/unity/
```

| 现有模块 | 目标关系 |
| --- | --- |
| `scene_editor` | Scene/Prefab 数据内核迁入 cell_3d；保留编辑语义、Diff/Action 与 Project Adapter，可先 re-export 新内核兼容旧入口 |
| `math` | 迁出 Mesh3d/Material/Texture/模型 codec；保留空间数学与通用几何 |
| `animation` | 保留 EUI 也使用的 Key/Easing/Transition/通用调度；skeletal 数据/求值迁入 cell_3d，glTF 适配迁入 tools |
| `render` | 消费 Cell 3D 数据/运行快照；保留 GPU 布局、shader、上传和渲染场景投影 |
| `db` / `cell_project` | 保留唯一资源 Catalog、内容寻址、事务、Revision、依赖与恢复；不反向依赖 cell_3d |
| `blueprint` | 保持通用执行器；3D 节点在组合/桥接层注册，执行只调用场景运行端口 |

`cell_3d` 不依赖 scene_editor、eui、render、app 或窗口；可依赖 math、通用 animation 和现有 ID。
当前正式 `AssetId` 实际定义在 `db/src/resource_id.rs`，并非 cell_id 中现成公共类型。
第一批迁移复用 `db::AssetId`，不另定义同名新 ID；暂时保留这一现有类型依赖并记录理由。
若需进一步降低数据内核对 db 的构建耦合，另作公共资源 ID 抽取小包，保持旧路径 re-export
和序列化不变，不能在本次迁移顺手重建身份系统。

同样，cell_3d 依赖通用 animation 后，animation 不能反向 re-export 3D 类型；
迁移其有限调用方。cell_core 也不能反向依赖三维领域；ECS 适配在上层完成。

## 4. Cell 三维规范资源

| 定义 | 关键内容与边界 |
| --- | --- |
| `SceneDocument` | 实体/组件、父子与顺序、Transform、资源引用、Prefab 实例、场景环境配置；沿用现有权威文档 |
| `PrefabDocument` | 可实例化的对象定义、稳定局部实体与组件身份、依赖及覆盖；不等同于只含一个 Mesh 的 Model |
| `ModelAsset` | 可导入模型的节点层级、mesh/skin/clip 引用、默认材质槽绑定；同一模型可有多个实例 |
| `MeshData`（Model 子资源） | positions、normals、tangents、多个 UV、vertex colors、indices、primitive、材质槽与 bounds；可含 morph/LOD |
| `MaterialAsset` | 首版 PBR metallic-roughness 与 Unlit；参数、纹理绑定、alpha mode/cutoff、double-sided；不保存平台 shader handle |
| `TextureAsset` | 图像数据引用、尺寸/格式/mip 描述、导入设置；sampler/UV set/texture transform 属于绑定语义 |
| `SkeletonData`（Model 子资源） | 稳定节点/关节身份、完整祖先层级、bind/rest pose；不把源文件数组下标当身份 |
| `SkinBinding` | 对特定 mesh/实例的关节映射、inverse bind matrices、关节索引与权重；inverse bind 不混成全局骨架唯一属性 |
| `AnimationClipAsset` | 稳定 target/property、时间、STEP/LINEAR/CUBICSPLINE、TRS/morph tracks、明确长度；扩展事件另定义 |
| `AnimationController` | clips/状态/过渡、混合参数、root motion 策略；后续能力，不把当前原型当已支持 |
| Camera / Light / Environment | 相机、光源单位、环境/IBL 背景与曝光配置；GPU 光照资源由 render 派生 |
| Collision / LOD / Spatial | 碰撞代理、细节级、空间组织/加速数据；先预留描述，物理运行和流式加载分期 |

静态 D1 不含 morph，动画 D2 纳入 morph/权重动画；D1 遇到这类来源默认拒绝，
只有用户显式选择“导入固定姿态”时才烘焙并记录损失，不能静默忽略。
补充长期需要、按后续批次提供的功能：LOD、材质变体、贴图压缩与 mip、
资源缩略图、碰撞体、场景分块、光照烘焙引用、动画混合/重定向、音频空间源和自定义组件。
扩展字段必须有命名空间与版本；“保留未知数据”不代表运行时支持其行为。

### 格式与身份约定

- 沿用已有 Scene 的右手、Y-up、米制和 quaternion `[x,y,z,w]`；导入器承担轴向、单位、
  winding、法线/切线、负缩放等转换。不能只转换 position 而遗漏骨骼 bind matrix。
- 顶层资源使用现有 AssetId/Revision；模型内部 Node/Primitive/MaterialSlot/Joint/Clip
  使用稳定局部身份。数组下标只是某一版二进制数据内的索引。
- 首期 Model、Material、Texture、Animation 为既有 AssetKind 对应的顶层资产；
  Mesh/Skeleton/Skin 为 Model 内部子资源，用 `Model AssetId + stable local_id` 引用。
  不提前新增三种顶层 AssetKind。项目依赖指向所属 Model，三维校验进一步检查 local_id
  是否存在及类型/版本兼容；删除或重导入时不能只检查 Model 还在就跳过子引用校验。
- 资源身份与内容摘要分开：内容更新不应创建新身份；共享相同 bytes 可去重但不能合并
  不同作者对象的身份。引用可明确追踪当前版本或固定版本，构建快照固定完整依赖闭包。
- 图像与采样用途分开：base color/emissive 常用色彩纹理，normal/metallic/roughness/AO
  是数据纹理。色彩空间、通道和 normal map 方向需明确，不按 PNG 扩展名猜测。
- 大块数据描述携带元素格式、数量、stride、offset、长度与摘要；验证越界、整数溢出、
  非有限数、非法索引、权重和骨架循环，再允许创建运行产物。
- `schema_version`、importer version、cook version 是不同版本。已有 .scene/.prefab
  第一批仅移动 Rust 所有权，字节格式和 domain key 保持不变。

示意描述（字段待评审，不是现有可加载文件；实际 AssetId 由 Catalog 持有）：

```text
ModelAsset {
  schema: "cell.model", version: 1,
  nodes: [{ local_id, parent, transform, mesh_binding?, skin_binding? }],
  meshes: [{ local_id, typed_streams, primitives, bounds }],
  material_slots: [{ stable_slot_id, default_material: AssetRef }],
  skeletons: [{ local_id, node_refs, rest_pose }],
  skins: [{ local_id, skeleton_local_id, joint_map, inverse_bind }],
  clips: [AssetRef],
  bounds, provenance_ref
}
```

用户在 Cell 中做的材质替换、实例 Transform 和 Prefab 覆盖存入 Cell 作者文档。
外部导入的模型基础定义与这些覆盖分开，以便重新导入而不抹掉用户工作。

## 5. 导入管线：统一目标、多种来源

```text
SourceSnapshot + ImportRecipe
  → 探测与依赖收集
  → 格式解析/来源导出
  → Cell 候选资源图
  → 坐标/材质/骨架/引用规范化与完整校验
  → 与上次导入映射匹配，生成 ImportPlan 和差异/损失报告
  → ProjectSession 提交资源、子资源、依赖及来源记录
  → 生成可重建运行产物
```

`ImportRecipe` 包含来源快照和依赖摘要、工具/格式版本、导出范围、坐标单位、材质映射、
动画选项、生成/压缩选项与目标配置。平台加工设置另分组，避免换目标平台改变作者资产身份。
`ImportReport` 给出成功资源、能力、警告、失真/烘焙项目和不支持项目。

| 来源 | 第一期/后续入口 | 不能承诺的内容 |
| --- | --- | --- |
| glTF/GLB | 首个正式 importer；字节输入 + 受控依赖 resolver | GLB 不一定无外部依赖；不是任意引擎工程的无损映射 |
| Blender | 先手动导出 glTF/GLB；后续 Blender 插件或固定版本后台导出任务 | 不在 Rust 中直接解析任意 .blend；约束、Geometry Nodes、模拟和复杂材质需按对象烘焙 |
| Unity | Editor 导出插件，读取 Scene/Prefab/AssetDatabase，再输出交换包及身份 sidecar | 不直接解析任意版本 Unity YAML；C#、自定义组件逻辑、Shader Graph、Animator 行为不自动转换 |
| Unity package | 用匹配版本 Editor 的专用转换工程解析依赖后导出 | 资源包不是可直接运行的通用模型 |
| OBJ/后续 FBX 等 | 独立 importer，使用相同候选资源与校验接口 | OBJ 无完整场景/骨骼动画语义；每种格式明示能力 |

Blender 官方提供 glTF 导出与后台脚本接口，可据此做离线适配。
材质/shape key/修改器组合存在限制，导出配置应按样例固定。
参考 [Blender glTF 手册](https://docs.blender.org/manual/en/dev/addons/scene_gltf2.html) 和
[导出 API](https://docs.blender.org/api/main/bpy.ops.export_scene.html)。

Unity 应在 Editor 中读取已解析资产与 Prefab，而非依赖其内部文件结构；
参考 [AssetDatabase](https://docs.unity3d.com/cn/6000.0/Manual/AssetDatabase.html) 和
[PrefabUtility.LoadPrefabContents](https://docs.unity3d.com/6000.0/Documentation/ScriptReference/PrefabUtility.LoadPrefabContents.html)。
静态导出可评估官方 glTFast，但其导入/导出能力并不对称；动画导出另评估 UnityGLTF。
参考 [glTFast 能力表](https://github.com/Unity-Technologies/com.unity.cloud.gltfast/blob/main/Packages/com.unity.cloud.gltfast/Documentation~/features.md)
和 [UnityGLTF](https://github.com/KhronosGroup/UnityGLTF/blob/main/README.md)。

Unity/Blender bridge 可以附带 `source-map.json` 与 Cell 扩展描述，承载 glTF 不表达的
来源稳定 ID 或经过显式映射的元数据；仍必须进入统一转换/校验，不成为第二个内部格式。
Blender/Unity 是离线工具宿主；桌面/Web 运行 Cell 场景不要求安装它们。

### glTF 准入档案

1. 静态基线：多 scene/节点层级、TRS/matrix、三角 primitive、材质槽、UV/normal/tangent/color、
   metallic-roughness、纹理/采样器、alpha、double-sided。明确 selected/default scene。
2. 动画基线：完整节点层级、skin/inverse-bind、joint/weight、TRS clip 的三种插值、morph
   与权重动画。区分规范缺省值和非法数据；可选 inverse-bind 缺失按规范处理，不能一概报错。
3. 扩展逐项加入：Unlit、texture transform、punctual lights，再按需求支持压缩和高级 PBR。
   未支持 `extensionsRequired` 时拒绝；可选扩展只有存在有效基础表现时才允许带报告降级。
4. 约束、脚本、状态机、交互扩展需要显式行为映射；不能因为标准里有动画/交互扩展，
   就认为 Unity 行为可直接变成 Blueprint。

准入以 [Khronos glTF 规范](https://registry.khronos.org/glTF/specs/2.0/glTF-2.0.html)
和[扩展注册表](https://github.com/KhronosGroup/glTF/blob/main/extensions/README.md)为依据，
以 Cell fixture 实测决定支持声明；不从第三方库“支持 glTF”推断本系统已完整支持。

## 6. 重导入与项目事务

现有 `ImportFiles` 只是将文件作为资源保存，不能直接承担三维导入。
需要新增通用、可审查的批量资源准备能力，由三维项目适配器提交；
cell_project 不依赖 glTF、Blender 或 cell_3d 类型。

- 持久记录 `source object identity → Cell AssetId/local id`。Unity 资产/子资产带
  GUID + 64-bit local file ID；Scene 对象使用序列化 GlobalObjectId（包含 Prefab 实例身份），
  统一加 source-project namespace 后映射，不能把同一 Prefab 的多个实例当成同一个对象。
  Blender 插件可为对象带持久自定义 ID；普通 glTF 不保证稳定 ID，首次建立 sidecar 映射。
- 文件名/节点名、层级路径、数组 index 只能参与启发式匹配。无法可靠匹配时输出冲突，
  不能默默把旧 Mesh 引用指向另一个对象；删除 ID 不得复用给不同来源对象。
- 区分导入器拥有的基础字段、Cell 材质覆盖、Prefab override 与实例编辑。
  同一字段双方都变化时保留旧成功版本并要求解决冲突，而非“最后导入覆盖”。
- 完整 ImportPlan 包含创建/更新/删除、依赖边、来源映射、版本前置条件、引用修复和诊断。
  删除仍被使用的子资产需显式处理；不能只提交新增 mesh 而遗漏它的材质/贴图。
- 解析、生成和大块数据先写入隔离 staging；验证通过后由一个项目事务发布作者资源图。
  崩溃/取消/失败不改变旧可用资源；恢复与 Undo/Redo 覆盖来源记录和依赖变更。
- cook 可随后异步运行；新派生产物未就绪前保留旧完整运行快照或显示加载状态，
  不能混用新骨架与旧权重/动画。以资源图快照版本原子切换。
- 浏览器通过 bytes/VirtualPath resolver 导入允许格式，不使用原生路径；
  Blender/Unity 转换只在有工具的 Desktop 执行。

稳定 Unity 资产身份可参考
[TryGetGUIDAndLocalFileIdentifier](https://docs.unity3d.com/ja/current/ScriptReference/AssetDatabase.TryGetGUIDAndLocalFileIdentifier.html)。
场景对象身份参考 [GlobalObjectId](https://docs.unity3d.com/cn/6000.0/ScriptReference/GlobalObjectId.html)。
没有来源 ID 的通用模型无法保证任意结构改动后完全自动重导入，产品应保留冲突解决入口。

## 7. 生成工具与运行产物

基础生成也经过相同资源管线：`GeneratorId + version + validated parameters + seed`
产生候选 Model/Mesh/Material，再经同一校验、来源追踪和事务发布。
可先做立方体/球/平面/柱体、法线切线生成、网格检查、材质与纹理模板、缩略图。
LOD 简化、UV 展开、碰撞体/光照烘焙、地形等作为后续工具，分别报告近似误差。

每个生成器有输入 schema、输出类型、资源预算、确定性声明与诊断。
Agent 或蓝图可以提交有界生成请求，但不能用未验证参数直接分配任意规模 mesh。
编辑期生成持久资源走 ProjectSession；运行期临时生成只进入 SceneInstance，需显式操作才能保存。

cook 的键包括规范资源及依赖版本、工具版本、目标平台/能力、所有影响结果的选项。
相同输入可复用缓存；缓存损坏可重建。材质纹理按用途生成 mip/压缩；
法线/切线、骨骼权重裁减和动画重采样不能默默改变结果，记录质量策略与误差。
首版避免过早固定某 GPU 的顶点布局或压缩纹理为唯一资源格式。

## 8. 场景编辑器与蓝图控制

场景编辑器的 Hierarchy、Inspector、Viewport、资源浏览器与 Prefab 编辑使用同一
Scene/Prefab Working Copy。拖入 Model 可创建实体及资源引用；保存为 Prefab 后可复用实例。
仍复用当前 ProjectSession 的权限、Revision、Diff、事务与 Undo，不建立场景专用第二套历史。

现有 Prefab instantiate 只创建根和定义引用，不能直接显示完整定义层级。
D1 必须补受预算的 Prefab resolver：解析定义依赖、验证环和深度、应用已支持覆盖并投影
定义树；首期限制为当前单根/非嵌套格式。未修改的继承内容不复制为第二份作者实体。
定义传播、嵌套与 variant 仍单独分期；编辑器显示继承层级需要区分可编辑覆盖与只读定义。

场景还需新增 `BlueprintBehaviour`（暂名）作者组件：引用 Blueprint AssetId、入口事件、
初始参数、Self 与外部实体/资源绑定、启用状态；Prefab 定义可携带此组件，实例绑定可覆盖。
这是独立 schema 增量，不能夹带在 D0 搬迁中。Project Adapter 同步验证 Blueprint 类型、
目标绑定与权限，将引用纳入依赖/删除保护；图编译检查入口及参数 schema。
每个实例拥有独立 ExecutionContext/run_id，按 SceneReady、Start、Stop、Destroy 生命周期
创建、取消与释放执行；退出 Play 后的异步结果不能落到下一次运行实例。

### 作者态与运行态

1. 进入 Play 时对已确认的文档/依赖生成一致快照，并建立独立 `SceneInstance`。
2. 为实例建立 `(SceneInstanceId, PrefabInstancePath, DefinitionEntityId) → RuntimeEntityHandle`
   映射（普通 Scene 实体用空 Prefab 路径）；runtime handle 含实例归属与
   generation，不能用旧句柄误控制重建后的对象。
3. Blueprint 只对运行实例执行移动、旋转、显隐、播放动画、设置材质参数、生成/销毁等命令。
4. 动画系统拥有每实例时间与 Pose；Render 只消费输出的变换/skin palette/材质状态。
   同一 Model 资源的两个实例可以播放不同 clip，不共享一份可变骨骼状态。
5. Stop 默认丢弃运行修改。若用户选择“应用运行更改”，对允许字段生成可评审 Diff，
   经 ProjectSession 的版本检查与事务写回作者态；不直接覆盖源 JSON。

### 蓝图桥接边界

建议定义窄 `SceneRuntimePort`（名字为提案），以类型化命令/查询/事件连接三维实例。
场景节点在组合层注册；若需独立复用，建立 `cell_3d_blueprint` 桥接 crate，
其依赖 blueprint + cell_3d，二者核心都不反向依赖桥接。

这需要先补通用宿主调用扩展：当前 `blueprint::NodeKind` 是固定枚举，
`editor::BlueprintNodeRegistry` 只是固定 NodeTemplate 的元数据查询，尚非可插拔执行注册表。
拟增加有 schema 的 `HostCall`/宿主操作机制，并同步可视节点定义与图编译；
blueprint 只定义机制，3D 桥接注册具体操作。命令/有状态查询不能当纯表达式永久缓存，
场景变更后必须失效，异步操作沿用运行预算/取消/恢复语义。
现有 `Value::Object(String)` 也不是已验证实体句柄；需补类型化外部引用契约，
区分持久绑定与带 run/instance/generation 的临时引用，禁止任意字符串冒充有效场景实体。

```text
Scene.GetTransform(entity) / Scene.SetTransform(entity, value)
Scene.SpawnPrefab(prefab_ref, parent?) / Scene.Destroy(entity)
Animation.Play(entity, clip_ref) / Animation.SetParameter(entity, key, value)
Material.SetParameter(entity, stable_slot_id, parameter, value)
Events: SceneReady / EntityCreated / AnimationFinished / Collision(后续物理支持)
```

端口不暴露 Widget、wgpu 或 ProjectSession 可变引用。资源未加载、句柄失效、类型不匹配
返回明确错误/异步状态。执行线程和帧提交边界由宿主决定；有固定时步需求时单独定义。
变换写入要指定 local/world 空间，并规定蓝图、动画、物理的组合顺序与同帧冲突策略。
首版建议蓝图修改对象根变换，动画输出骨架局部 Pose；重叠控制必须显式配置，不能由调用顺序碰运气。

蓝图资产只记录稳定场景/资源绑定；运行句柄由启动时绑定解析。
运行时蓝图图与 EUI Widget 状态继续隔离，保持现有 blueprint/editor 边界。

## 9. 首版范围与后续增量

| 批次 | 交付闭环 |
| --- | --- |
| D0 | Cell 三维格式/身份/坐标契约 + 既有 Scene/Prefab 数据内核迁移，格式不变 |
| D1 | 静态 glTF/GLB → Cell 资源 → Prefab 定义解析/实例投影 → Scene 保存重开 → 正确显示 |
| D2 | 骨骼/蒙皮/TRS 与 morph 动画、完整层级、插值和多实例运行 |
| D3 | 可靠重导入、子资源稳定映射、材质/Prefab 覆盖冲突与失败恢复 |
| D4 | 先补 HostCall、类型化引用、节点定义/编译和 BlueprintBehaviour schema，再实现 Play/Stop 与有限场景控制节点 |
| D5 | Blender 自动导出桥、Unity 静态及动画导出桥，逐来源固定兼容样例 |
| D6 | 参数化生成、LOD/压缩/缩略图、按需求增加高级材质/物理/场景分块 |

D1 首次导入就必须保存来源记录和稳定映射，D3 才开放自动重导入与冲突处理；
不能先丢掉来源身份，等资源大量使用后再补。D4 基本变换/显隐可在 D1 后提前做，
动画控制依赖 D2。后续平台或高级功能未验收时，支持表保持“未验证/未实现”。

最终验收应包含：两个来源导入同一资源语义、重新导入后 Prefab 引用稳定、
骨架中非关节祖先变换正确、相同模型两实例独立动画、蓝图运行控制不污染作者态、
取消/断电恢复与保存重开，以及 Desktop/Web 实际运行。编译或文件扩展名识别不足以证明这些能力。
