# 展示、工作室与项目作者配方

`render_recipe` 提供与 GPU、来源路径、UI 和项目无关的临时参数。当前共享 `RenderRecipeParameters`、`StageRecipe`、
`StudioRecipe`；它们是嵌套 DTO，调用者在使用和解码后必须执行 `validate`。项目资产、稳定
SemanticRef、Command 和独立作业快照的 envelope 由对应 Adapter/Host 管理。
本模块还提供下面独立项目作者 envelope。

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

`RenderRecipeParameters`已包含相机rebase frame／完整光学、当前追踪／输出参数、Stage／Studio
与临时材质覆盖；Source locator、HDR文件引用和独立envelope仍属于Host。
[Native作业快照](../../arena/raytrace/docs/render-job-snapshots.md)复用此DTO；项目作者 DTO 与 scene_editor Adapter 已提供；App 注册、GUI 和实际消费仍需后续接入。shadow catcher及高级材质仍按后续阶段推进，不能因DTO存在而标记完成。


## 完整请求参数

相机原点以f64位词保存，相对pose保持f32，projection／aspect／near／far都显式保留。
追踪参数含独立diffuse／glossy bounce限制和roulette；输出含实际二维size、SPP、batch、
曝光及明确降噪选择。校验保证数值有限、相机轴不退化、固定输出预算及最多128个唯一材质
覆盖。覆盖的数值index只在Host完整输入摘要限定的同一GPU材料表内有意义，不是持久Slot ID。
Stage／Studio的可空preset显式存在，编辑后的完整参数不靠默认值重建。
纯DTO解码后必须validate；外部字节、原始Value树与typed输出的资源准入由Host承担。


## 接地环境投影

`GroundedBackground`为纯相机可见背景参数，`dome-plane-v1`定义有限球穹顶与水平地面。
参数位于配方camera的同一rebase frame；正值capture_height小于radius，数值与半径有界。
`direction`和`rebase`提供CPU参考；render的两种背景pass复用相同GPU公式。
它不产生几何、不参与照明／反射，也不是shadow catcher。RenderRecipeParameters中的
`grounded_background`必须显式提供null或完整对象；未知／缺失字段仍拒绝。

## 项目作者正文

`RenderRecipeAsset` 为独立 `cell-baseline-1` / `cell.render_recipe` / 1 envelope，
限256 KiB、16层、8192节点；streaming admission 拒绝重复键，typed 解析拒绝未知/缺失字段。
Source 显式 None 或真实 Model AssetRef；Environment 为 None、固定 Builtin 或 Texture引用。
AssetRef 的 revision 必须显式提供；null 为浮动保存版，非null为完整owner限定的精确pin。

`ProjectRecipeSettings` 聚合原 camera/trace/output/stage/lighting 五组；共享 validate，
没有 material_overrides/index 作者字段。相机 origin f64 位词不变，强度/旋转仅由trace持有。
`new` 创建合法未绑定作品；`require_bound_source` 拒绝未绑定渲染，永不制造 Model AssetId。
Builtin `cell.neutral-studio-v1` 明确定义为 linear Rec.709/D65、1×1、RGB `[0.04;3]` 常量源，
没有灯组；`constant_radiance` 供正式消费者复用。Texture mapping 仅允许
`equirectangular-linear-rec709-radiance-v1`；纯DTO不读取像素或授权它作为环境。

[scene_editor 作者合同](../../editor/scene/docs/render-recipe-authoring.md)拥有正式Project
关系/Command/Diff与复制；本模块纯编解码不代表环境渲染、GUI或作业运行已验收。
