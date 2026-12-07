# 模型预览器设计与实施

## 目标与入口

在 Cell Editor 中央工作区直接检视导入模型的渲染效果，不创建作者 Scene。
保持现有深色 Workbench、底部 Project Browser 与文档页签。单击 Model 或高斯资源打开
模型预览，重复打开复用页签；双击固定。预览页只拥有可重建视图状态。

预览器包含两种渲染路径：

| 类型 | 显示合同 | 本轮来源 |
| --- | --- | --- |
| Mesh | 保留节点变换、默认材质槽、PBR 因子、基础色/法线/金属粗糙度/AO/自发光贴图、透明与双面设置 | 正式 glTF/GLB 导入后的 Cell Model |
| Gaussian | 各向异性椭圆高斯、尺度与四元数、透明合成、相机深度排序、0–3 阶球谐颜色 | 标准 32-byte `.splat`、Graphdeco `.ply`（ASCII / binary little endian）、`.ksplat` 0.0 / 0.1 |

普通点云或三角网格 PLY 不冒充高斯数据；缺少必需属性或不支持的格式显示原因。
高斯颜色通常已包含采集光照，不套用 Mesh 的 PBR 材质或重新打灯。静态 `.ply` / `.splat` / `.ksplat`
没有时间维度；本轮不声称支持动态 4D Gaussian 格式。

## 模型预览光追

Cell Editor 的“系统设置”在“渲染”分类提供“模型预览光追”，默认关闭。切换即时应用，偏好保存于桌面设备或
浏览器站点存储，适用于由该编辑器打开的各个项目。关闭会退役旧采样并回到光栅。历史项目文件的
`raytracing_enabled` 字段继续随项目读写，模型预览使用系统设置。未包含 `pathtrace` 的构建使用光栅预览，
光追准备和采样仍需设备及模型符合各自的能力与来源要求。

新打开的模型默认使用材质模式。视口可切换线框、白膜或材质。开启系统设置后，视口工具栏才显示光追入口，选择光追会打开参数页。
正在预览模型时开启该设置，未播放动画的 Mesh 会切到光追。
参数页可暂停、恢复、取消和重新采样。
节点动画冻结当前片段与暂停时间，Raster 与 Trace 共用规范节点取样；播放切回光栅并退役
旧 Trace，暂停后按新姿态恢复采样。显式选择光追会暂停动画并使用当前姿态重新采样。选片段和播放控制只改视图，
不写作者 Model/Animation、Revision 或 Undo。
相机沿用当前 orbit、投影与 rebase 原点；首次适应复用既有光栅准备。右侧光追页默认以
65% 渲染比例、64 SPP、6 次反弹和每批 4096 像素进行交互预览。渲染比例在长边最多
1024 像素的逻辑视口上等比缩放，面板回显任务使用的分辨率和 GPU 已完成的整图采样轮次。材质交互贴图最大边256，
复用按用途的线性 mip 派生路径。由单层生成的交互 mip 直接以线性 f32 交给光追准备阶段。
显式作者 mip 按原字节选层，原始贴图与材质参数不变。法线保留均值与长度，交互派生不授予法线方差 AA 资格。
普通 Model 视口从当前已授权输入取得准备坐标系，相机移动直接在同一 GPU 任务上更新相机并重开累积。
初次输入仍在准备时，连续相机动作只更新当前视口，准备完成后使用最新相机。
相机移动期间保留上一张已显示的同来源光追图，直到最新相机的完整采样结果接替。暂停时保留画面，
恢复后按最新相机继续。首次准备显示光追状态，取景适配只计算相机。曝光 EV 与显示曲线（`RecipeDisplayProfile`）仅执行零延迟 GPU Resolve，保留累积和已完成样本。
采样配置和尺寸变化通过现有 Host 路径重新准入，可复用仍存活的冻结场景和 BVH。
姿态、环境、展台与灯光变化改变场景内容，仍完整重新准备。光追使用灯光页当前选择的工作室灯组或线性 HDR 全景。更改光照后按当前机位重新采样。
模型展台在光栅和光追中使用相同的几何、表面颜色与定位。改变展台会使当前光追结果失效并重新采样。
当前使用已保存的 Mesh 与模型依赖，未保存模型正文和不支持的蒙皮保留原作者状态并明确拒绝。
材质支持域沿用正式 RenderRecipe 核心；缺作者切线时从三角形UV导数和法线派生，
镜像UV保留方向，退化UV采用有诊断的确定性正交基，作者切线优先。
Unsupported 显示具体原因；
高斯、Effect、Prefab 和蒙皮不被冒充为普通 Mesh 光追；动画存在本身不再作为拒绝条件。

临时请求不生成持久配方、Scene 或项目写入。Host 按应用偏好决定是否请求光追输入，
从同一 Session 读取模型与依赖，以当前 ProjectRevision、作者 cursor/内容 hash、模型版本
和视图 generation 核实输入。
光追复用现有模型依赖 resolver、冻结输入工厂与统一 `PreparedScene` 加速结构。
Pending/Busy 不授予新采样资格，迟到结果只消费清理；切页暂停采样，切项目撤销来源。
首次同步Raster fit完成通过一次Host唤醒交给Model窄服务，不依赖额外用户输入。
前端以真实retained DTO的Arc身份报告CPU存量，Host仅保留Weak身份；复用当前同Arc时去重，
新工厂仍全额计入旧输入。退役后自动回报真实存量，512MiB总预算不变。

GPU 编码、暂停/取消、发布与退役复用 Recipe producer；所有保留 Model/Recipe 文档共用
CPU共存上界汇总和公平 GPU 调度，隐藏页的已提交回执继续退役。
设备按着色器变体复用光追管线。Native 在有界后台工作线程调用驱动编译，Web 使用浏览器
的异步编译接口。首个采样批次等待当前管线就绪，窗口继续处理输入。关闭光追会撤销视图
请求，后台保留在途编译的预留直至驱动返回。

初次接入的实际测试与 Native 验收见[历史记录](project-model-pathtrace-2026-10-21.md)。

## 界面与交互

3D 图像铺满模型文档的内容区域。右上角悬浮线框、白膜、材质和光追四段按钮。线框显示网格三角边，白膜使用统一中性表面，材质显示模型原材质。选择光追会打开右栏参数页，显示实际完成的 SPP。参数修改仅作用于当前页签。

- 相机页可切换正面、四分之三和右侧机位，或通过滑杆与数字框调整垂直视场角、方位角、仰角、观察距离和目标高度。目标高度对应环绕中心的 Y 坐标。左键拖动、滚轮缩放和右键平移后会回显当前相机参数。恢复默认相机会按模型重新取景，并在取景完成后回显新的距离和高度。
- 灯光页可切换三点布光、蝴蝶光、轮廓光，或选择阴天柔光、日出、天窗三种程序化全景。HDR 和 EXR 文件按线性辐射值读取，经预过滤用于网格光栅预览，光追使用同一全景像素。环境旋转和强度作用于当前灯组或全景，曝光以 EV 调整显示。取消选择或读取失败时保留当前光照。
- 从模型层级选中网格会打开材质页。面板按网格图元实际使用的材质槽列出绑定，并用当前槽的确切材质版本渲染材质球。PBR 通道显示已绑定贴图的缩略图、名称、UV 集及通道取值。切换网格时选中首个槽，也可在多个槽之间切换。
- 展台页可切换圆形展台、平面地面和弧形摄影棚，颜色选择器实时调整展台表面。展台锚定在完整模型静止姿态的底部中心，按模型尺寸缩放。切换形状、调色和播放动画时，展台与相机各自保持稳定。线框与白膜模式仅覆盖模型着色，展台保留所选颜色。
- glTF/GLB 与高斯资源继续通过正式项目导入入口接入。

### 自带动画

右侧动画页列出模型自带片段的名称和时长。点片段名称切换到新片段的起始姿态，并延续当前播放或暂停状态。每行右侧按钮可直接播放该片段，播放中再次点击会停在当前帧。关闭循环后到达末帧自动暂停，再次播放从片段开头开始。播放进度与视口共用同一个时间，速度可选 0.25×、0.5×、1× 和 2×。
支持既有节点 TRS 与骨骼蒙皮路径；未支持的 morph 动画不能标记为已支持。
没有动画时，该页显示空状态。切出页签暂停推进，重新激活保留时间和相机。
初次适应按当前节点动画姿态取景，播放过程不自动追踪相机；当前规范投影的边界
尚不包含逐顶点骨骼变形，因此极端蒙皮姿态可能需要手动缩放。

当前 Model/Animation/Scene/Prefab 使用完整 v1，直接支持已实现的骨骼资源。
新项目经正式导入 Command 接入，旧项目不再读取或转换；没有 epoch 门禁或启用材质覆盖的升级入口。
`three-d-acceptance s6` 使用正式 Adapter 验证新项目的导入与重开；历史验收结果仍按原日期记录，
不表示已经重新完成本基线的人工窗口验收。

## 所有权、接入与兼容

- `app/cell_editor`：Model 文档路由、控件、活动预览读取调度和 GPU 组合；复用原有 ProjectSession。
- `cell_3d`：高斯纯数据、有限值/数量/包围盒校验；既有 Model、Animation 语义不变。
- `cell_3d_tools`：有界高斯来源解析，不读取路径、不写工程。
- `render`：环境贴图卷积/预滤波、Mesh IBL、独立高斯投影及合成，不依赖 app。
- 新高斯来源使用现有可扩展 `Custom("gaussian-splat")` 资源类型；保留来源字节，不迁移旧资源。
  扩展名分流不是有效性证明；预览读取后仍完整验证格式，错误保留可诊断信息。
- Mesh 使用授权精确版本的 ResourceSnapshot 及相关动画；高斯通过同一 Session 查询来源字节。
  活动请求绑定项目、资源版本、ProjectRevision 与 generation，迟到回执消费但不能回填新页。
- 相机、曝光、环境、地面、动画时间是视图状态，不写资源、dirty、作品 Revision 或 Undo。
  导入沿统一 Project Command / Transaction；取消选择器零写入，只读项目可浏览但禁止导入。
- 新环境为显式启用，旧 Scene / Material 默认渲染保持兼容；不为模型预览生成持久 Scene。

## 预算与生命周期

Mesh 复用现有描述/依赖读取与绘制预算；预览目标最长边 2048，保持宽高比。
灯光页可读取最多 64 MiB、8,388,608 像素的 HDR / EXR 文件。预览全景最长边为 1024 像素，缩小时对线性辐射值求平均，以保留明亮光源对反射和照明的贡献。
独立 Mesh 预览读取的几何/贴图块合计最多 512 MiB，GPU 几何最多 128 MiB、贴图最多
512 MiB，累计解码最多 768 MiB；描述预算仍为 8 MiB。此预算不改变材质缩略图或 Gaussian 来源限制。
Gaussian 来源最多 128 MiB、最多 500,000 个 splat；解析前验证声明数量和实际长度，
拒绝 NaN/Infinity、退化四元数、无效尺度和不完整球谐属性。CPU 排序仅在来源/相机变化时执行，
同源 GPU 数据和目标可复用；不承诺该上限下固定帧率。
每次只加载一个活动文档的重资源，非活动页保留轻量设置；关闭/切项目释放缓存。
超预算、加载/解析/GPU 错误在当前页显示并清除不再有效的图像，不污染 Scene 编辑错误状态。

## 分阶段实施与验收

1. **Mesh 与环境**：中央路由、原材质、交互、地面和真实 IBL；核对金属/粗糙度/环境旋转的像素变化。
2. **自带动画**：节点动画及蒙皮片段、播放控制与时间定位；核对非零时间姿态和静态回退。
3. **Gaussian**：标准来源导入与有界解析、协方差投影、排序/SH、共用文档导航与显示设置。
4. **整合验证**：正式命令导入、只读与关闭重开、预览不改作品历史、旧请求失效、GPU 回读、
   原生窗口操作、Native/Web 编译、格式与文档检查。

每阶段由代码和本次测试决定实际状态。当前投影阴影、morph 动画和动态
Gaussian 均不在已实现承诺中；环境反射不能仅用背景图替代，高斯不能用普通圆点替代。

## 实施记录

内燃机四元数边界、场景时钟和加载性能的后续修复见[专项调查](engine-animation-loading.md)。

2026-09-13：完成中央文档、PBR 环境、高斯来源与渲染、节点/骨骼播放及导入接线。

| 验证 | 结果与证据 |
| --- | --- |
| 环境 | LFS 全部实体化，锁定工具链/依赖可用 |
| 集成 | `cargo check --locked -p cell_editor`、原生 desktop 构建、wasm32 编译通过 |
| 模型专项 | 12 passed；两项显式 GPU 用例独立执行通过；含临时/固定页签、真实控件输入、seek/循环/速率、跨页签保留、只读、迟到回执、完整导入身份和零作者写入 |
| 页签回归 | 13 passed，包含图片、材质、模型、Scene/UI/Blueprint 切换、分屏、关闭和历史恢复 |
| 高斯纯逻辑 | `cell_3d` 2、`cell_3d_tools` 3、`render` 1 passed；格式分类 1 passed；文件选择/命令/UI 相关过滤回归 5 passed（包含与模型专项重叠的用例） |
| 环境纯逻辑 | 2 passed，验证卷积常量保持、HDR 有限预算与参数拒绝 |
| 渲染回归 | `material_preview_gpu` 9、`static_scene_gpu` 13 passed；旧 BaseColor、材质贴图、透明度、蒙皮、描边、深度和视图顺序继续正确 |
| 新 GPU 用例 | Apple M4 / Metal：Gaussian 椭圆/排序/遮挡 1 passed；Model 原材质/skin/地面/曝光/失败清图 1 passed；当前节点姿态适应 1 passed |
| 原生窗口 | 独立 `05-node-animation.cell` 工程观察到中央模型页、2 个原材质、贴图、环境/地面、片段和播放中的时间滑条；窗口由用户继续操作，未为后续后台修正强制重启 |

原始日志在本机 `/tmp/model-previewer-*.txt`；GPU 读回图片为
`/tmp/cell-model-preview-{mesh-rest,mesh-skin,mesh-no-floor,gaussian,gaussian-bright,animated-fit,rest-refit}.png`。
高斯基础椭圆图片位于平台临时目录的 `cell-gaussian-ellipse.png`。这些是实际 GPU 结果，不是设计稿。
Web 本轮确认编译，未宣称浏览器交互验收；骨骼格式门禁与当前取景限制见上文。

### Petrol Engine 大模型回归

2026-09-13 在实际内燃机项目复现两处阻断：后台缩略图与模型读取争抢同一资源会话，
瞬时 Busy 被缓存为永久失败；随后模型与贴图的 485,032,804 字节超过旧 128 MiB 读取限制。
该模型包含 17 材质、32 贴图、406 个唯一块；五段动画合计约 3.38 MB，未超过现有动画描述限制。

Model 读取现在等待已派发的图片/材质/缩略图读取回执，加载期间后台新读取及元数据查询让位；
自身在途时不重新查询元数据或清除请求 key，尚未取得 key 的请求仍保持可轮询。
图片重试保留既有缓存，不在等待期间每帧抢占资源会话。仅结构化
Busy 允许间隔 100ms、最多 32 次重试，预算/格式/身份错误仍明确失败。显式重试重置等待计数。
读取与 GPU 预算按上文分别约束，保留完整 PBR 贴图，不修改或重新导入项目资源。

模型专项 17 passed、3 ignored，图片读取回归 5 passed；真实项目的显式只读 GPU 回归通过，
覆盖同时存在目录图片/缩略图兴趣的 Controller 调度，逐段验证 Power、Exhaust、
Cycle_720、Intake、Compression 的多个时间点，均有实际像素变化；项目 Catalog 与 Revision 保持不变。
最终原生窗口已打开该内燃机模型，显示 17 材质/5 动画，并观察到 Cycle_720 的 8 秒循环持续播放。
受影响的资源缩略图回归 13 passed、1 ignored，材质预览回归 10 passed、1 ignored。
原生构建与 wasm32 编译通过；此处的 Web 结论仅为编译。
复验入口（需要真实 GPU，项目路径由调用者指定）：

```bash
CELL_MODEL_PREVIEW_PROJECT_PATH='/path/to/Petrol_Engine.cell' CELL_MODEL_PREVIEW_GPU=1 \
  cargo test --locked -p cell_editor --lib model_preview_existing_project_read_only -- --ignored --nocapture
```

### Gaussian 来源和渲染合同

数学依据为作者发布的 [3D Gaussian Splatting 论文与项目](https://repo-sam.inria.fr/fungraph/3d-gaussian-splatting/)。
来源字段与 SH 排列对照 [Graphdeco 来源模型](https://github.com/graphdeco-inria/gaussian-splatting/blob/main/scene/gaussian_model.py)，
透视协方差和 SH 基函数对照[作者光栅器](https://github.com/graphdeco-inria/diff-gaussian-rasterization/blob/main/cuda_rasterizer/forward.cu)。
这里独立实现数学过程，不引入其 CUDA 代码或运行时依赖。

- PLY 接受一个 `vertex` 元素、最多 96 个无重复标量属性，ASCII 或 `binary_little_endian 1.0`。
  必须包含 `x/y/z`、`scale_0..2`、`rot_0..3`、`opacity`、`f_dc_0..2`；可带连续的
  `f_rest_0..N`，数量只能为 0 / 9 / 24 / 45，对应 degree 0 / 1 / 2 / 3。
  `f_rest` 按 RGB 通道优先排列，scale 经 exp、opacity 经 sigmoid，四元数为 wxyz 并归一化。
  普通点云、压缩 PLY、多元素和 list 属性不在此合同内；不会自动猜测缺失高斯参数。
- `.splat` 对照 [antimatter15 的 32 字节来源格式](https://github.com/antimatter15/splat)：
  小端 float32 位置 12 字节、已激活尺度 12 字节、RGBA 各 1 字节、wxyz 各 1 字节；
  四元数分量为 `(byte - 128) / 128` 后归一化。RGBA 颜色等价转成 degree 0 SH。
- `.ksplat` 对照 [GaussianSplats3D SplatBuffer 格式](https://github.com/mkkellogg/GaussianSplats3D/blob/main/src/loaders/SplatBuffer.js)：
  旧版 0.0 支持压缩 0/1、1024 字节头、分离数组及定长桶；0.1 支持压缩 0/1/2、4096 字节头、
  最多 1024 个分节、满桶/部分桶及 SH degree 0–2。压缩位置按桶中心还原；尺度/四元数采用 binary16，
  压缩 2 的 SH 使用文件指定范围反量化。RGBA alpha 保留，透明填充记录不计入渲染点。
  声明的点数（包括填充）受 500,000 预算约束，来源仍限制 128 MiB；未知版本、非法桶及未完成的流式文件拒绝。
  所有来源保留原始字节，经统一 ImportFiles Command 导入；大小写扩展名、旧 Binary 资源均可路由到预览器。
- PLY 头部最多 64 KiB；非有限值、零/负尺度、零范数四元数、截断及多余 payload 均拒绝。
  领域尺度和位置绝对值上限 1e12、SH 系数绝对值上限 1e6，防止进入 GPU 的无界计算。
  解码最多约 118 MB（500,000 × 236 字节，不含容器）；GPU 实例每点 64 字节，最多 32 MB。
  排序和上传的临时 CPU 空间另计，来源/相机变化时 O(N log N) 排序，无变化不重复准备。
- 使用三维旋转协方差，经透视 Jacobian 投影到二维，加 0.3 pixel² 低通，再由 Cholesky
  因子生成 3σ 椭圆。片元按高斯核衰减 alpha，读取地面/不透明几何深度但不写深度。
  相机深度从后向前排序；当前以每个高斯中心深度处理，不声称实现逐像素深度排序或
  与透明 Mesh 的全局交错排序。源位置在 CPU 以 f64 减相机 origin 后交给 GPU。
- SH 视角颜色作为已烘焙 display RGB，经 sRGB 解码进入线性 HDR 合成，最后共享场景曝光。
  高斯不被材质灯光或 IBL 再次照亮；环境图仍可作为背景。

回归入口：`cargo test --locked -p cell_3d -p cell_3d_tools -p render --lib gaussian`；
真实 GPU：`cargo test --locked -p render --lib gaussian_gpu_ellipse_alpha_sort_and_depth_occlusion -- --ignored --nocapture`。
后者核对椭圆长短轴与旋转、高斯透明度衰减、前后混合、地面深度遮挡，以及失败准备不继续绘制旧实例。

### 与既有 Gaussian Arena 的关系

[Gaussian Splatting Lab](../../arena/gaussian_splatting/README.md) 仍是独立的只读实验。
已提升的正式共享能力是 `StaticSceneRenderer::encode_with_linear_overlay`，本预览器复用
这一 HDR / 深度 / 显示变换入口；正式 crate 不依赖 Arena，也不接入实验的原生路径读取。

| 能力 | Arena 实验 | 本次正式模型预览 |
| --- | --- | --- |
| 来源 | SPLAT、PLY、legacy KSplat 0.0 | 有界 SPLAT、Graphdeco PLY、KSplat 0.0 / 0.1，经 Project 授权读取 |
| 颜色 | 静态 RGB / SH DC | degree 0–3 视角相关 SH |
| 过滤 | 可选 2D Mip 能量补偿 / 传统膨胀对照 | 传统 0.3 pixel² 低通，不执行 `filter_3D` 融合 |
| 准备 | 65,536 桶排序、不可变多视图准备资源 | 精确中心深度比较排序，单活动视图准备后绘制 |
| 坐标 | 展示副本可做 Z-up 转换、居中和归一化 | 保留来源坐标；宿主相机采用 Y-up，来源无轴向元数据时不猜测转换 |

本次实现不表示实验能力已完整迁移，尤其不把 Mip-Splatting 和多个视图连续编码
列入当前正式支持。若后续提升这些能力，应迁移至 `cell_3d_tools` / `render` 并补齐相应
回归，再让 Arena 使用正式接口；不增加从正式模块到实验 crate 的反向依赖。
Arena 的历史性能与截图不能代替本预览器当前的测试、运行和视觉证据。
