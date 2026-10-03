# 场景参数化 Mesh 与 Curve 实施计划

状态：P1–P5核心已实施，P6自动/GPU/原生主要操作及Web基本闭环已验证；范围与限制见实施证据。日期：2026-10-03至2026-10-04。源码审计基线：`main@82169efb`。
本方案对应 [设计总览与视觉稿](../../design/products/cell-scene-parametric-modeling/README.md)
及 [参数规格](../../design/products/cell-scene-parametric-modeling/parameter-spec.md)。

目标是在当前 Scene/Prefab 添加菜单中增加 8 类 Mesh、4 个曲线预设，创建后长期保留参数，
在 Inspector 与场景中编辑，支持真实渲染、选择、Undo/Redo 和保存重开。
用户已审阅设计与实施计划并要求开始编码；视觉图和图标快照仍是设计产物，实际验收另记录。

已实施状态与[测试、实际操作、性能和七张工作区截图](evidence/scene-parametric-modeling-2026-10-03/README.md)
统一记录。下文阶段和预算是原确认方案；实际API与已验证限制以上述证据及当前源码为准。

## 1. 范围与建议决策

1. Mesh：Plane、Cube、Circle（填充圆面）、UV Sphere、Cylinder、Cone、Torus、Grid。
   八种独立参数组件，复用生成和表面设置；Entity + Transform + 对应组件一次创建。
2. Curve：Bezier / NURBS 两种组件家族，各有 Free / Circle 模式，对应四个菜单预设。
   Circle 半径和 Free 控制点不并存为两份可写事实。转为 Free 是显式可撤销操作。
3. 保持 Y-up 米制；XZ 平面、Y 轴柱/锥。参数尺寸与 Transform scale 分离。
4. 首版 Mesh 每组件一个稳定 surface 材质槽；曲线支持 Line 与简单圆截面 Tube。
5. 支持现有控制点移动、Bezier 手柄、NURBS 权重/次数；不含点增删、跨曲线类型转换、
   Mesh 顶点/边/面编辑、修改器栈、布尔、雕刻、NURBS 曲面、放样、路径动画或 Bake to Model。
6. 本轮沿用用户无需兼容旧工程的取舍，不投入旧项目自动迁移；仍保留明确 schema/epoch
   和旧 writer 拒绝边界，不能让旧程序无声丢弃新组件。

## 2. 当前实现与真实缺口

以下结论来自源码和 README 核查，未为本设计运行构建或产品验收。

| 入口 | 当前能力 | 需要扩展 |
| --- | --- | --- |
| [SceneComponentKind](../../three_d/src/document/scene.rs) | Entity、唯一 Transform、导入 Model 的 MeshRenderer、灯光/Camera | 参数化几何组件、曲线作者模式与稳定点身份 |
| [SceneCreateMenu](../../frontend/scene/src/scene_create_menu.rs) / [app 创建处理](../../app/cell_editor/src/ui/scene_create.rs) | 固定五个 Light/Camera 项与冻结创建上下文 | 改成按类型登记的项目映射，加入 Mesh/Curve，避免继续写固定数组索引 |
| [SceneEditRequest](../../editor/scene/src/editing.rs) / [Project Adapter](../../editor/scene/src/project_adapter.rs) | 原子创建、完整参数替换、权限/基线/事务/Diff | 新类型化操作、精确组件/点身份、发现 schema、Scene/Prefab 同步 |
| [静态投影](../../three_d/src/projection.rs) | PrimitiveKey 必须是 Model ResourceVersion + LocalId | 正式区分 Model 与 Generated 几何来源，带版本和稳定身份 |
| [资源快照](../../editor/scene/src/resource_snapshot.rs) / [拾取](../../editor/scene/src/picking.rs) | 从授权 Model 解码几何，快照保留资源关系 | 派生生成结果的同版本渲染/拾取/边界/材质/运行投影 |
| [Renderer](../../render/src/three_d/mod.rs) | PBR 三角形、静态资源准备、阴影等 | 派生几何准备和世界空间 Line 输出；不在 shader/Widget 内解析作者参数 |
| [曲线数学](../../math/src/geometry/curve/bspline.rs) | f32、无权重 B-spline，构造中含 assert；已有 f32 Bezier | 可验证、有预算、f64 的三次 Bezier 与真正 rational NURBS 求值 |
| [球预览](../../frontend/asset_preview/src/asset_thumbnail/sphere.rs) / [材质几何](../../frontend/asset_preview/src/material_preview/geometry.rs) | 私有固定细分 Sphere、Cylinder、Plane | 提取可用算法，不让领域层依赖 frontend，也不复用预览随机 Model ID |
| [Inspector](../../frontend/scene/src/inspector_components.rs) / [分组契约](../../frontend/scene/docs/inspector.md) | 一个组件一个 Collapse；灯光/相机类型化 Draft | 每种参数表单、曲线选中点子区、完整候选预览和取消 |
| [辅助图形](../../frontend/scene_view/src/scene_helpers.rs) | 灯光/Camera 屏幕覆盖 | 正式曲线本体须有深度、运行显示和拾取；控制笼才是编辑辅助 |
| [图标包](../../icons/README.md) | 稳定 IconRef、24px 与 16px 变体 | 评审通过的矢量源登记、生成常量、所有入口一致映射 |

不能把 `math::BSpline3D` 换个名字就作为 NURBS；不能为了让现有 PrimitiveKey 接受新数据，
创建不存在于 Catalog 的持久 AssetId。两处均是本轮需要处理的真实结构缺口。

## 3. 所有权与数据流

作者正文只保存生成器版本、类型化参数、材质等表面配置，或曲线点/手柄/权重/节点；
不保存每次拖动生成的顶点 Blob，不让 Inspector 持有第二份可发布正文。

| 层 | 所有权与边界 |
| --- | --- |
| math | 通用 f64 曲线求值与必要几何运算；纯函数、返回错误、有界工作量，不依赖 UI/render/project |
| cell_3d | 八类 Mesh 与两类 Curve 作者类型、纯校验、生成器版本、派生数据与投影、边界、几何预算 |
| scene_editor | Scene/Prefab 领域 Action、Diff、依赖声明、快照/资源读取、Project Command 接入 |
| frontend/scene_view | 已授权只读参数的临时预览、选择/控制点视图状态、Input 窄适配与 Gizmo |
| frontend/scene | 声明式 Inspector/菜单/层级类型映射，类型化 Draft 交互 |
| render | 已验证几何/Line 的 GPU 准备、绘制、缓存和退役；不读取 Widget 或 Scene 作者正文 |
| app | 组合正式菜单/命令/任务宿主，不复制生成规则或作品写入 |

持久链路继续是 Intent → Draft → SceneEditRequest → prepare_scene_edit →
ProjectCommand::ApplySemanticAction → Domain Adapter → ProjectSession Transaction → Diff / Revision。
Agent/CLI 使用同一正式操作，无须生成 Widget 事件。
约束来源为 [输入、Command 与作品权威契约](../architecture/editor-interaction-command-contract.md)。

### 正式几何来源与缓存

建议引入明确的几何来源判别：`Model(PrimitiveKey)` / `Generated(GeneratedGeometryKey)`。
生成键包含生成器版本、规范化参数指纹与稳定部件键；作者目标单独保留完整
Project / Asset / Prefab 实例链 / Entity / Component / Revision 身份。
相同参数可共享不可变几何，但选择、材质和历史不得合并为同一作者对象。

生成器版本进入作者参数格式，算法变化不得偷偷改变保存作品的形状；内容缓存键包含版本，
错误/过期任务结果不能复用另一组件的身份。尺寸、UV、法线、分段、Tube 截面均参与指纹，
Transform 与材质不参与局部几何指纹，避免移动和换色重建网格。

Generated 数据必须通过有界验证后成为不可变准备结果。复用或抽取现有 verified decoder 的
公共验证内核，不开放任意裸数组构造 VerifiedPrimitive 的旁路。模型来源的验证保证继续成立。
DrawIdentity 的 node/primitive 同样不能假冒导入 LocalId：使用类型化来源/稳定 GeneratedPart，
或正式定义经验证的局部键映射，并同步所有比较、Diff、picking、GPU 和实例重映射调用方。

SceneResourceSnapshot、运行冻结快照、CPU/GPU 资源准备、包围盒、三角形拾取、
Prefab 展开同时支持新来源。没有正式 Line 顶点面，曲线 Line 使用世界折线 + 屏幕距离拾取，
不能用 AABB 代替最终命中或将 Editor overlay 当作运行几何。
材质依赖仍通过授权资源计划加载，不滥用只支持无资源引用变化的 `with_scalar_author_body`。

### Draft 与异步生成

Begin 冻结目标、基线、参数和交互代次；Update 只更新可丢弃 Draft，去重/合并过时生成。
生成完成后作为一组替换候选几何、包围盒与拾取代理，不能出现新画面拾取旧网格。
释放/Enter 冻结最后候选，只有完整合法参数才发一次命令。候选预算计算在分配前完成。
需要异步准备时 UI 明确等待该代次，Esc 可取消尚未发出的命令；已发出的结果仍由项目会话消费。

大候选未就绪期间保留上次完整预览，但显示更新状态且不允许旧参数手柄伪装为新形状。
新拓扑准备失败不回滚已确认作者状态，也不使旧缓存变成权威；提供重建诊断和边界后备。
权限/目标/版本失效立即退休 Draft，旧任务不得覆盖新视图。未知写结果按现有回执协议恢复，
禁止盲目重试。Web 通过有界任务分片/宿主调度保持取消可响应，不能依赖 Native 专用线程。

## 4. 格式与命令

当前 Scene/Prefab v8、Project Head epoch15。提案为 v9 / epoch16，编码前再核对占用情况。
八类 Mesh、Bezier/NURBS、Circle/Free 与输出设置纳入同一能力版本。
旧 writer 在项目 Head 打开/写入时拒绝，不只依赖遇到新组件后 JSON 恰好报错。
新建作品采用新版本；不自动改写旧工程。正式 Model 格式本身不变，因为本期不 Bake 为 Model。

需同步检查 `project/src/domain_migration.rs`、`project/src/publication.rs` 的 epoch15 上限，
以及 Scene/Prefab 编解码、复制、共享/内嵌 Blueprint、资源包导入与主相机引用规则。
不因新增格式而丢失 v8 的灯光、相机、行为和材质关系。

拟议操作名如下；若发现已有等价正式能力，以扩展原能力为准，不另建平行接口。

| 操作 | 原子范围 |
| --- | --- |
| `scene.parametric_mesh_create` | kind + 完整参数 + surface + 初始 TRS + parent；一次创建 Entity/Transform/组件 |
| `scene.parametric_mesh_set` | 精确组件的完整同类型参数；不隐式换组件类型 |
| `scene.curve_create` | family + Free/Circle 预设 + 参数 + 输出 + 初始 TRS + parent |
| `scene.curve_set` | 同一组件的合法参数/输出整体更新，稳定点 ID 不随普通移动重建 |
| `scene.curve_make_editable` | Circle → Free；保持组件与形状、分配点 ID、一次可 Undo |
| 材质引用替换 | 扩展现有正式 asset slot / reference 操作；保留授权、依赖/Diff与保存合同 |

所有新能力同步 Prefab Adapter，保留唯一根及派生实例只读规则。Action schema/affordance
公开参数单位、范围、预算、完整组件/点身份与稳定错误，字段名不依赖 GUI 文案。
复制子树时重映射持久点 ID 以及闭合端引用；Undo/Redo 恢复原身份；派生顶点没有持久 ID。

## 5. 几何质量与预算

几何生成先 checked 算术估算顶点、索引、字节和求值量，再做分配。预算按最终法线分裂、
UV 接缝、端盖、管道截面、旧新候选同时驻留计费。单字段合法不代表其乘积合法。

| 项目 | 候选初始上限 | 验证方式 |
| --- | --- | --- |
| 单 Mesh / Tube | 300,000 渲染顶点；600,000 三角形；32MiB 派生 CPU 数据 | 包含 UV/法线/切线/索引，任一超限均拒绝；最大 Grid 可因组合预算而被拒绝 |
| 单 Free 曲线 | 256 个独立控制点；degree≤5；16,384 条采样线段 | 新建/反序列化/外部命令同预算；UI 首版不提供点增删 |
| NURBS 求值 | 每次生成最多 2,000,000 个基础递推单元 | 采用有界迭代算法；工作量估算在求值前，禁用无界递归 |
| 单场景驻留生成结果 | CPU 128MiB；GPU 128MiB；进行中候选另限64MiB | 是现有共享 Frame/资源预算的子额度，不额外放大总预算；重复内容去重 |
| 派生对象/线段合计 | 256 个可见派生组件；Line 总线段≤262,144 | 跨 Prefab 与 Run Owner 最终组合计数，不能静默截断 |
| 任务并发 | 每视图1个最新预览任务；其余合并/取消 | 显式代次与取消；验证释放后的最终参数不被丢弃 |

以上是待性能实测的初始值。作品预算超限需在 Command 候选校验时拒绝；临时 GPU/设备预算
不足是驻留诊断，不改变作者参数。运行组合也须执行预算规则。缓存可淘汰和从作者参数重建。

质量检查包括：三角形绕序、有限流、包围盒、UV接缝、球极点、锥尖点、盖面硬边、法线切线、
负缩放后的正反面一致；平面不复制重叠背面；Torus 无退化孔；NURBS 圆与 Bézier 近似误差区分。
Tube 需要处理闭合缝、重复采样点和退化切线；失败为稳定错误，不输出 NaN。

性能目标是提案：默认单对象参数编辑 CPU p95≤16ms；常用样例工作区目标60fps；
重候选分片后仍可在100ms内处理取消。需记录硬件、窗口分辨率、场景规模、CPU/GPU耗时和内存；
不能将这些目标写成已通过结果，也不以减少最终段数掩盖性能失败。

## 6. 实施阶段

| 阶段 | 工作与主要路径 | 完成条件 |
| --- | --- | --- |
| P0 评审 | 本设计、参数、图标、范围与版本方案 | 用户审阅并明确启动编码；此前只维护设计产物 |
| P1 作者数据与命令 | `three_d/document`、新参数类型/纯校验；`editor/scene` Action/schema/Diff；Project版本屏障 | 12预设无窗口创建，权限/冲突/复制/Undo/保存重开通过；非法候选零事务 |
| P2 派生几何基础 | `three_d/projection`、验证结果、快照、render、picker；先 Plane/Cube/Grid | 真实三角形显示/选择/边界/材质/Prefab/运行；修改参数不创建隐藏 Model；清缓存可重建 |
| P3 完整 Mesh 与 Inspector | Disk/Sphere/Cylinder/Cone/Torus；菜单/层级/组件表单；图标登记 | 8类全可创建和编辑；UI与无窗口等价；UV、极点、端盖、法线和段数预算通过 |
| P4 曲线求值与输出 | math f64 Bezier/NURBS、Circle模板、Line深度路径/拾取、Tube | 4预设、真实NURBS权重、Circle半径；编辑/运行可见；管道质量/预算，非覆盖层假曲线 |
| P5 曲线控制点与尺寸 Gizmo | 控制点身份/选择、Bezier手柄、NURBS字段；Circle转Free；Mesh尺寸手柄 | Inspector/Gizmo共用Draft；移动点/半径等100次Update零作者写，确认1次，Esc/冲突零写 |
| P6 平台与视觉交付 | Native、wasm、Chrome、性能、图标16/24/高DPI、文档 | 每项单独给出构建/自动测试/GPU/原生/Web/性能证据，不将未完成项记成通过 |

每阶段作为可解释、可回退的独立提交；新版本启用应与其支持代码一起落地，
不能让中间提交默认生成尚无法渲染/重开的新正文。P1可先以内部测试/未公开能力准备，
按已通过端到端验收的类型逐项开放：P2只开放Plane/Cube/Grid，P3开放其余五种Mesh，
P4开放已完整支持的Curve预设，P5开放控制点/尺寸手柄。未实现项不出现在菜单和对外动态
affordance中，命令端同样拒绝尚未支持的能力。各阶段不增加另一个保存器、Undo栈或项目写入入口。

## 7. 验收矩阵

| 维度 | 必须提供的证据 |
| --- | --- |
| 菜单和输入 | 视口/层级12预设；Shift右拖继续平移；键盘菜单；焦点/旧菜单租约失效；点编辑不抢视图导航 |
| 作品与身份 | 原子创建、GUI/无窗口等价、只读/权限、精确组件与点引用、复制重映射、Undo/Redo稳定身份 |
| 连续编辑 | Update不改权威/dirty/revision/history；确认一次；Esc、失焦、切Tab、版本冲突退休；迟到Applied消费 |
| Mesh几何 | 每类默认及边界参数；法线/UV/极点/盖面；细分乘积溢出；稳定材质槽；负缩放/层级非均匀缩放 |
| 曲线 | 端点/切线/权重影响、NURBS重复节点/分母/非法输入、有理圆精度、Bezier近似、Line深度和Tube闭合 |
| 保存重开 | 12预设字段、材质、Free点ID、闭合引用、半径模板模式；关闭程序并清派生缓存后重开复核 |
| 渲染与拾取 | Mesh/Line/Tube均可选；相同代次几何与拾取；极近/远、遮挡、1×/2×DPI；Line在运行可见 |
| 资源与性能 | 不重复创建Catalog资产；TRS/材质不重建几何；旧新候选内存计费；取消/过时任务；CPU/GPU测量 |
| 回归 | v8灯光/相机、主相机运行、材质绑定、Prefab、共享/内嵌Blueprint与旧writer拒绝 |
| 平台 | Native真实创建/编辑/Undo/保存重开；wasm检查与Chrome实际运行分别验收 |

既有 Web 风险：上一轮 Chrome 在图形初始化时 `memory access out of bounds`，
尚未进入 Scene；详见 [灯光相机证据](evidence/scene-lights-camera-ui-render-2026-10-03/README.md)。
P2应早期复核此问题，避免到最后才发现Web链路不可验。修复需先获得当前堆栈/最小复现，
不能把历史报错直接归因于本轮几何代码；若仍受阻须明确报告，不拿 wasm 编译代替Web验收。

构建前读取锁定工具链/Cargo.lock，运行环境/LFS检查。按阶段执行 math/cell_3d/scene_editor/
scene_view/frontend/render 等受影响包测试与必要调用方回归；真实GPU测试覆盖几何和Line像素。
新增跨crate依赖同步理由/检查器，共享代码增加wasm门禁。文档执行 check_docs、diff --check；
Rust执行fmt和受影响测试。已通过的门禁不无故扩大或重复。

## 8. 本轮交付记录

已完成源码只读审计、三张视觉探索、13个独立24px/16px图标草案、参数规格与本实施计划。
图标Curve类别复用Bezier，不计为额外图标。产物均位于design或docs；没有修改Rust、
生产XML/CSS/shader、Cargo、正式图标manifest或用户作品。设计图不是运行验收。

关键复用决策与未验证边界已写入上文。用户已授权执行P1–P6，后续完成状态以代码与实测证据为准。
