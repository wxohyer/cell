# 临时展示与工作室配方

`render_recipe` 提供与 GPU、来源路径、UI 和项目无关的临时参数。当前共享 `StageRecipe`、
`StudioRecipe`；它们是嵌套 DTO，调用者在使用和解码后必须执行 `validate`。项目资产、稳定
SemanticRef、Command 和独立作业快照的 envelope 不由本模块代管。

## 灯光

内置 8 组：softbox、clamshell、product、highKey、dramatic、rembrandt、split、daylight。
前七组由 3 或 4 个矩形灯组合；daylight 为 1 个方向灯加 2 个矩形灯。位置、矩形边长以模型
最大 extent 归一；方向灯 direction 在渲染适配时归一化。辐亮度为线性 Cell 配方值，未直接
复用 Three.js intensity。`enabled` 与 `include_source_lights` 分开，环境由调用者独立提供。
最多 32 个灯，尺寸、方向、强度与颜色均有有限值及范围校验。

## 展示

内置 8 个组合：cyclorama、arch-niche、corner-studio、halo-stage、round-pedestal、
square-pedestal、tiered-pedestal、stepped-pedestal。由 floor、wall、round-pedestal、
square-pedestal、arch、halo、cyclorama 七类构件组成。地面、墙、圆台和光环复用
`parametric::generate_mesh_with_cancel`；无缝背景、圆角方台、拱门生成专用的有界表面。
它们不是 Scene 作者组件，也不另建作品文档或持久 ID。

尺寸、偏移、旋转、表面颜色／粗糙度／金属度、可见、锁定均保留在配方。修改生成内容后
`preset: None` 表示自定义；再次选择预设才重新生成初值。最大 32 个构件，每个固定有限分段。
`fit_model` 选择相对模型最大 extent 或世界米制；整体 offset 使用世界距离。

| 构件 | 有效几何参数 |
| --- | --- |
| floor | X／Z 尺寸；Y 不参与生成 |
| wall | XYZ 尺寸 |
| round-pedestal | XYZ 尺寸（椭圆圆台）；不使用 radius |
| square-pedestal | XYZ 尺寸、平面圆角 radius |
| arch | XYZ 尺寸、拱环／腿厚度 radius；真实空洞 |
| halo | XY 椭圆开口、Z 管截面总深度、平面管半径 radius |
| cyclorama | X 宽、Y 墙高、Z 纵深、切线圆弧 radius |

`StagePartKind::uses_size_axis/uses_radius` 供控件禁用无效字段。标准生成器或专用生成器
返回 `DecodedPrimitive`，复用原验证／准备入口；取消不修改输入配方。
当前拱门分段内部存在相对的封闭面，全部在实体内部，不是新的布尔几何建模器。

### 生成前的几何分配估算

`estimate_stage_geometry` 返回精确顶点／三角形数量、逻辑常驻与临时几何字节，先校验
参数。标准构件与生成共用相同primitive参数；专用形状与生成共用分段常量。标准路径
计入切线／副切线f64累加数组和保守的完整输出复制，专用路径计入section／ring。
Builder以`try_reserve_exact`预留完整输出，避免增长容量低报；标准构件当前独占Arc可
直接移出解码数组，未来共享时退回copy-on-write，估算仍覆盖该分支。

这是几何heap分配口径，不包含参数编码元数据、栈、allocator／RSS、规范Model编码／
proof、来源输入或Host其它快照。Host需要在生成前取得统一工作集预算；这个接口本身
不拥有全作业内存准入。所有预设、无直墙cyclorama及极小半径halo的实际count／capacity
由回归对照，取消仍不发布候选。

## 当前接入与限制

Arena 从不可变 base 场景组合派生结果，反复切换不累加构件。Native 的对象／场景／输出
页签保留实例，场景包含环境／工作室／展示页；编辑单灯、单构件后只重建临时预览。
锁定仅控制参数编辑，不改变渲染；加载失败或取消不能撤销已确认锁定。

本模块尚未包含完整 RenderRecipe 的来源、相机、输出、HDR 引用或 shadow catcher。
光栅分屏、项目保存与正式材质修改仍按光追升级阶段推进，不能因 DTO 或控件存在而标记完成。
