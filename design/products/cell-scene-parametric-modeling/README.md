# Cell 场景参数化建模设计

- 状态：approved
- 日期：2026-10-03
- 基线：`main@82169efb`
- 目标：Desktop / Web Scene 与 Prefab 编辑；1600 × 1000 工作区参考尺寸。
- 设计产物：交互、组件参数、图标草案与实施计划。用户已要求开始编码，按阶段实施。

在现有添加菜单里增加 **网格 Mesh** 与 **曲线 Curve** 两组。Mesh 有 8 个创建项，
Curve 有 4 个创建预设；生成后仍保留参数，随时可以在所属组件的 Inspector 调整。
本方案沿用当前 Cell 深色工作区、分级菜单、组件 Collapse、InputNumber、材质选择器与变换工具。
用户所说的“贝塞尔的原 / NURBS 的原”按“贝塞尔圆 / NURBS 圆”设计。

## 评审入口

- [全部参数、默认值、校验和 Inspector 规格](parameter-spec.md)
- [分阶段实施计划与验收条件](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/scene-parametric-modeling-implementation-plan-2026-10-03.md)
- [图标评审板](icon-sheet.svg)与 [PNG 预览](icon-sheet.png)
- [现有灯光与相机交互](../cell-scene-lights-camera/README.md)

## 视觉稿

以下三张为同一 Cell 风格的交互探索。不是运行截图，也不代表新增功能已经实现。
稿件 1 保持现有的紧凑结构；稿件 2 探索尺寸说明的空间；稿件 3 探索控制点编辑的上下文。
建议主体沿用稿件 1，仅在确有歧义的参数旁提供简洁示意，曲线编辑时显示相应控制点区。

![视觉稿 1](visual-1.png)

![视觉稿 2](visual-2.png)

![视觉稿 3](visual-3.png)

图片由 Image Gen 以已查看的实际 Cell Point Inspector 截图为参考生成。目标 1600 × 1000，
实际 1586 × 992，未上采样。提示词为 [1](visual-1-prompt.txt)、[2](visual-2-prompt.txt)、
[3](visual-3-prompt.txt)。

**落地时以本文与参数规格为准**：图中额外的相机子菜单箭头、全局工具栏变化、曲线“添加点 /
删除点 / 切换类型”、圆环的尺寸箭头与统计数值均不作为实现依据。相机仍直接创建；
曲线首版不做点增删或跨类型转换；圆环 R 从中心量到管截面的中心，r 是截面半径，
不是管径。选择必须同步层级与 Inspector，不能照搬稿件 1 残留的旧灯光选中状态。
图中的亮色网格只在选中或线框模式显示，不把线框烘焙进材质。组件表面字段仍留在组件内部。

## 菜单组织

| 添加菜单一级 | 子项顺序 |
| --- | --- |
| 网格 Mesh | 平面 Plane、方盒 Cube、圆面 Circle、UV 球 UV Sphere、圆柱 Cylinder、圆锥 Cone、圆环 Torus、网格 Grid |
| 曲线 Curve | 贝塞尔曲线 Bézier Curve、贝塞尔圆 Bézier Circle、NURBS 曲线、NURBS 圆 |
| 光源 Light | 保留 Point、Sun、Spot、Area |
| 相机 Camera | 保留直接创建 |

视口菜单无需额外嵌套一层“参数化建模”；“网格 Mesh”就是这一组，组提示说明“创建可持续编辑参数的网格”。
如果入口本身已有“添加”，就在其下放这四组。右键弹出菜单可直接显示“添加网格 / 添加曲线 /
添加光源 / 添加相机”。避免菜单、层级名称重复拼接两遍类型。

视口空白与对象右键的普通添加创建根对象，位置冻结为右击射线与工作平面的交点；
无有效交点沿用现有观察焦点回退。层级空白创建根对象；实体行“添加子对象”在该实体
本地原点创建；Prefab 只能在其唯一根之下创建。新物体中心是原点，不暗中移高半个高度。

菜单关闭零事务；选择类型一次创建 Entity、唯一 Transform、一个具体参数组件，
成功后选中、定位层级并显示 Inspector。名称为“平面 01”“贝塞尔圆 01”等；类型来自组件，
不能从名称猜。混合组件对象沿用组合图标，不假装只有一种几何。

右键打开菜单、Shift + 右键拖动平移的现行规则保留。控制点编辑不抢占该视图导航；
只有命中点或手柄的输入会成为参数编辑意图。按 Esc 先取消正在进行的 Draft，
无 Draft 时退出控制点编辑，再按现有规则处理其它临时 UI。

## 对象与组件

| 创建项 | 参数组件 | 说明 |
| --- | --- | --- |
| Plane | `PlaneMesh` | 长宽组成的一个平面，2 个三角形 |
| Cube | `BoxMesh` | 可不等边；产品仍显示“方盒 Cube” |
| Circle | `DiskMesh` | 填充圆面，区别于曲线圆 |
| UV Sphere | `UvSphereMesh` | 经向和纬向细分，带 UV 接缝 |
| Cylinder | `CylinderMesh` | 半径、高度和细分 |
| Cone | `ConeMesh` | 下半径、上半径、高度，支持截锥 |
| Torus | `TorusMesh` | 主半径与管半径，两方向细分 |
| Grid | `GridMesh` | 长宽与两个方向的格子数 |
| Bézier Curve / Circle | `BezierCurve` | `Free` 或 `Circle` 两个互斥作者模式 |
| NURBS Curve / Circle | `NurbsCurve` | `Free` 或 `Circle` 两个互斥作者模式 |

以上 Rust 名称是建议，实施时按正式 API 确认。八类 Mesh 独立组件，共用参数校验、
几何生成、表面设置与渲染接口。每个组件拥有自己的材质槽；不附加引用虚假 Model 的
隐藏 MeshRenderer。Curve 的四个菜单项是两个组件家族的四个预设，不建立四套求值器。

Circle 模式只有半径等参数，不同时存另一份可自由改变的控制点正文。
“转为可编辑控制点”是一次明确、可 Undo 的作者操作：保持形状和 ComponentId，
切换到 Free 并分配稳定控制点身份；转换后不再显示可编辑半径。Undo 可恢复参数圆。
不提供自动从任意 Free 曲线猜回圆的反向操作。

## Inspector 与场景操作

实体信息 → Transform → 对应参数组件；一个实际组件实例对应一个 Collapse。
组件内顺序为形状、细分、表面、高级、只读统计。普通字段只占一行，复用当前单位和校验提示。
Grid 示范字段为长度 X、宽度 Z、X 段数、Z 段数；“段数”指格子数，10 × 10 就是 100 格。

尺寸改动生成局部几何；Transform 缩放改变整对象和子树，两者独立。默认 Transform scale 为 1。
对象模式复用移动、旋转、缩放；参数模式显示少量尺寸手柄：Box 的三轴半尺寸、Plane/Grid 边中点、
径向对象的半径与高度、Torus 的 R/r。拖动时数值和轮廓同步，释放只确认一次命令。
专用尺寸手柄安排在基础 Inspector 与渲染链通过之后。

Curve 的“编辑控制点”是视图模式，进入退出不改作品。选中控制点时，位置/权重/左右手柄
字段仍位于同一个曲线组件内部；Transform 始终指实体变换。首次交付先支持已有点移动、
Bezier 手柄移动与模式、NURBS 权重和次数；暂不包含点增删、接合、切断、自由节点向量编辑。

几何生成较慢时字段旁显示“正在更新”，旧画面与旧拾取作为一组保留；临时参数仅是 Draft。
最终几何准备好之前禁用依赖新拓扑的手柄，但不阻断取消。超预算/非法组合显示明确原因，
不静默降低作者指定段数。所有失效/错误状态与具体组件和冻结基线绑定。

## 图标与辅助图形

延续 Cell-owned 单色轮廓：24px 网格、1.75px 描边、圆角端点；16px 采用约 1.5px 实际描边
与更少细节。菜单、层级、Inspector 使用同一稳定引用，运行时采用主题着色。
`icons/` 下是本轮新设计草案，不是正式资源；批准后再登记至正式图标包。

| 拟议图标 key 后缀 | 轮廓和区分规则 |
| --- | --- |
| `mesh-parametric` | 立方体加一条可调尺寸短线，表示 Mesh 类别 |
| `mesh-plane` | 无内部网格的透视四边形 |
| `mesh-box` | 三个可见面组成的方盒 |
| `mesh-disk` | 透视椭圆与半径线，表示填充面 |
| `mesh-uv-sphere` | 外圆、经线、纬线 |
| `mesh-cylinder` | 两个椭圆端面与平行侧边 |
| `mesh-cone` | 尖点、两侧边与椭圆底 |
| `mesh-torus` | 外椭圆、内孔和下侧弧，区别于 Disk |
| `mesh-grid` | 透视四边形中的 2 × 2 细分 |
| `curve` / `curve-bezier` | S 线穿过锚点、外伸切线手柄；类别复用 Bezier 图标语义 |
| `curve-bezier-circle` | 圆形、四个锚点和切线短段 |
| `curve-nurbs` | 光滑曲线与不被曲线逐点穿过的折线控制笼、方形控制点 |
| `curve-nurbs-circle` | 圆形外套菱形控制笼，方形控制点，区别于 Bezier 圆 |

拟议稳定引用前缀为 `cell/resources/`，落地时先查重；类别图标能复用就不注册别名副本。
辅助显示采用暖黄选中轮廓、蓝色控制笼、选中实心点与未选中空心点；XYZ 保留红绿蓝。
控制点命中区至少 10–12 逻辑像素，轮廓拾取容差约 6px，不能只用视觉描边宽度作为命中范围。
控制笼只出现在编辑模式，不进入最终场景渲染；曲线本体按组件的 Line / Tube 输出进入场景。

## 参考与范围

菜单命名与曲线四预设参考 [Blender 曲线基本体](https://docs.blender.org/manual/en/latest/modeling/curves/primitives.html)；
球、圆环的细分方向与圆面填充概念参考 [Blender 网格基本体](https://docs.blender.org/manual/en/4.5/modeling/meshes/primitives.html)。
Cell 采用已有的右手 Y-up 米制，平面默认为 XZ，圆柱轴为 Y；不照搬 Blender 的轴向。
本方案只借鉴基本体与控制点表达，不引入完整 Blender Edit Mode、修改器栈、布尔、雕刻、
NURBS 曲面、曲线放样、路径动画或 Mesh 顶点/边/面编辑器。
