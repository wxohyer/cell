# 资源预览与作者表单

`asset_preview` 负责资源文档的预览界面、材质/特效/渲染配方的临时作者表单，以及派生缩略图协调。
它将 Host 已授权的数据投影为可丢弃视图；作品修改仍经原 ProjectSession，GPU 设备和提交仍归 Host。

Effect 工作台可在同一时间轴中预览粒子、烟火和 [FluidSystem 浅水槽](../../three_d/docs/effect-fields.md#fluidsystem-浅水槽)。[水面波纹样本](../../three_d/src/effects/fixtures/shallow-water.fx)只使用内置资源。水面与 [Scene 和 Prefab](../../player/docs/scene-runtime.md#混合特效的时间与实例)复用求解和绘制实现。

通过“导入声音”添加 WAV、MP3 或 OGG，再从项目浏览器拖到特效视口、“资源槽”、“声音”目录或已有音轨即可绑定或替换单个声音。选中音轨可设置音量和循环，点击“试听”会暂停特效，使用当前草稿参数播放。右键音轨、声音目录、资源槽或特效根节点可移除绑定，原声音资源保留。播放特效时，声音由特效蓝图显式触发。

**蓝图预览**。在特效的逻辑视图，从特效就绪事件启动 Timeline。将颜色轨直接连接到烟火模拟的火焰颜色或烟雾颜色设置节点，将事件执行引脚连接到发射器的启动、熄灭或粒子爆发节点。[蓝图属性列表](../../player/docs/effect-blueprint-properties.md)说明绑定和取值范围。

布局预览对只调用特效对象的内联蓝图使用正式图试跑编译器和独立运行实例。后台按 60 Hz 采样一个周期，按作者版本和视图租约丢弃迟到结果。暂停、定位和重复播放复用首周期的控制快照。依赖外部调用、函数库、共享图、交互输入或跨周期累积状态的逻辑请在逻辑视图中试跑。预览超出预算时会报告错误，不写入作品。

配音播放期间，预览按音频设备的播放位置采样。配音时长与循环周期相同时，混音器直接循环同一条音轨。慢帧不会暂停或回拨声音。首次启动配音前等待可见烟火场就绪。配音驱动时每帧最多补算八步，暂停定位与预热每帧最多两步。每一步按对应时刻采样发射器、碰撞体和蓝图控制参数。持续过载时模拟可能落后，进度只计入实际完成的步数。

## 职责与范围

- 显示 Image/Texture、Model/Gaussian、Material、Effect、Prefab 和 RenderRecipe 文档。
- 提供图像导航、3D 视口、播放/逐帧、材质展示台及配方预览工具。
- 管理作者表单 Draft、一次确认、取消及提交反馈；不建立另一份作品正文或历史。
- 协调可见缩略图兴趣、内存缓存、读取/GPU任务身份和派生缓存写入队列。
- 通过可选 `pathtrace` 接入共享光追任务；不另建渲染内核、调度器或发布格式。

## 核心模块与类型

| 模块 | 核心类型 | 作用 |
| --- | --- | --- |
| [文档入口](src/document.rs)、[注册](src/registration.rs) | `PreviewDocument`、`EditorModuleRegistration` | 按资源种类装配文档，向 Shell 贡献注册信息 |
| [通用资源](src/asset_document.rs)、[图像状态](src/image_view_state.rs) | `AssetDocument`、`ImageViewState` | 图像画布、导航、背景、元数据和工具栏 |
| [模型](src/model_document.rs)、[Prefab](src/prefab_document.rs) | `ModelDocument`、`PrefabDocument` | 模型/Gaussian、动画与 Prefab 文档视图；网格使用模型快照中的原始材质，3D 视口复用 `scene_view` |
| [材质](src/material_document.rs)、[展示台](src/material_preview.rs) | `MaterialDocument`、`MaterialPreview` | 球体、圆柱或项目模型的材质预览，以及当前来源状态 |
| [材质属性](src/material_definition_inspector.rs)、[属性行](src/material_definition_rows.rs) | `MaterialDefinitionInspector` | 正式材质定义资产面板，按折叠组挂载双列字段并投影临时草稿 |
| [材质作者接口](src/material_inspector.rs) | `MaterialAuthorVersion`、`MaterialApplyRequest` | 向 Host 提供材质来源身份、基础 PBR 命令和回执类型 |
| [特效文档](src/effect_document.rs)、[作者表单](src/effect_author_inspector.rs) | `EffectDocument`、`EffectPreview`、`EffectAuthorInspector` | 特效回放、参数 Draft 和一次 Apply |
| [配方文档](src/render_recipe_document.rs)、[表单](src/render_recipe_inspector.rs) | `RenderRecipeDocument`、`RenderRecipeInspector` | 配方相机、来源、环境、质量、展示及输出设置 |
| [配方渲染](src/render_recipe_preview.rs)、[光追生产者](src/trace_recipe_preview.rs) | `RenderRecipePreview`、`TraceRecipePreview` | 复用光栅渲染器或在 Host 帧中编码有限光追批次 |
| [读取端口](src/project_port.rs)、各 `*_request` 模块 | `PreviewProjectPort`、`ImagePreviewInterest`、`ModelPreviewInterest`、`MaterialPreviewInterest` | 只读兴趣、精确版本、迟到结果过滤和有界重试 |
| [缩略图协调](src/thumbnail_coordinator.rs) | `ThumbnailCoordinator` | 组合兴趣、内存策略、任务身份和缓存健康状态 |
| [图像解码](src/image_decode.rs) | `ImagePreview`、`ImageRaster` | 有界 CPU 解码、HDR 显示映射与缩略图生成 |

## 边界与依赖

| 依赖或协作方 | 分工 |
| --- | --- |
| `cell_project`、`db`、`cell_semantics` | 查询/命令与版本身份；Host 保留唯一会话、授权、回执和保存职责 |
| [`editor_resources`](../../editor/resources/README.md) | CPU 资源内容、精确版本与共享资源准备 |
| [`scene_editor`](../../editor/scene/README.md)、`cell_3d` / `cell_3d_tools` | 3D 作者规则、材质/配方定义、资源快照与模型工具 |
| [`scene_view`](../scene_view/README.md) | Scene 编辑与 Prefab 预览共用的只读 3D 视口 |
| [`effect_render_shared`](../effect_runtime/README.md) | 已授权特效的 CPU 绑定与呈现数据 |
| [`editor_ui_shared`](../shared/README.md)、`eui` / `eui_components` | 模板、稳定字段行、输入、主题和组合控件 |
| `render`、`eui_winit`、`wgpu` | 在 Host 共享帧中准备/编码显示；本包不提交 GPU 队列 |
| `cell_storage`、图像/纹理解码库 | 派生缓存协议和解码；实际项目读取和缓存任务仍由 Host 调度 |

Scene、Blueprint、UI 高层编辑前端不互相依赖；本包复用窄共享模块。
预览像素、缩略图、缓存命中和比较用 baseline 都不是授权凭据。
完整 key、项目/资产、精确依赖和当前租约必须由 Host 复核，旧项目或旧视图结果不能覆盖当前视图。

## 模型层级

打开模型时，Model Hierarchy 侧栏按模型节点的父子关系显示树。分组旁的数字为直接子节点数；搜索保留匹配节点的祖先。行尾的眼睛控制该节点及其后代在当前模型预览中的可见性。选择、展开、搜索和显隐由各模型页签保存，关闭页签即释放。点云预览显示相应空状态。搜索框随侧栏宽度伸缩，节点计数位于底部单行。

## 三维视口外观

[特效工作台](../../app/cell_editor/docs/workbench-workflows.md) 共用层级、属性、草稿、时间轴和相机。每个烟火系统按稳定 ID 拥有独立求解场，使用具名锚点的预览变换。Prefab 预览与 Scene 使用[共享三维场景视图](../scene_view/README.md)。包含烟火系统时，只读 Prefab 预览使用受光模式，缺少作者灯光时使用工作室补光。网格改变时重建对应场，反向定位分帧重算。设备缺少烟火能力时会提示，粒子仍可预览。烟火对象、力场和七种内置预设见[烟火定义](../../three_d/src/effects/fire_system.rs)。舞台、专用演示脚本和个人预设文件交换仍由独立试炼提供。

在特效视口的「视图叠加层选项」中勾选「烟火体素网格」，可查看可见烟火系统迎向相机的活动砖块表面。每格对应一个模拟体素，过密时淡出，放大视图即可看清。该选项默认关闭，随叠加层总开关隐藏，可与单个系统的「砖块」边线同时显示，不写入作品。

烟火预热只作用于当前特效预览。预热期间保持作品时间不动，每次呈现回执最多推进两步，不合成该层的中间结果；达到「预热步数 + 当前相位」后显示。含启用的持续发射器的系统在时间轴自然循环时保留流场，同场爆发仅作为初始条件。纯爆发系统仍按周期播放。手动定位和逐帧按周期内相位求值，停止重播从初值重新预热。

独立特效试跑支持内置粒子与烟火组合。预览使用宿主传入的冻结采样帧，烟火画面复用运行时渲染器并按呈现回执追赶宿主时钟。浅水与外部项目资源仍需使用作者预览。

传统粒子使用外部贴图时，预览只接受与当前项目、修订、资源及其依赖一致的快照。贴图缺失或访问被拒绝时，清除旧采样并注销视口图像，恢复授权后重新加载。切换已打开的粒子文档会保留各自的参数草稿与局部历史，恢复时重新校验作者版本和正文。

场景与预构建共用[视口调色板](../../render/src/three_d/viewport_palette.rs)。浅色使用雾蓝灰背景，深色使用石墨灰背景。X、Y、Z 始终分别用红、绿、蓝表示，选中用琥珀色，悬停用蓝色。粒子视口使用稍暗的底色，给叠加发光留出空间。勾选「白色背景」时使用白底和浅色辅助线。

模型与材质的展示台自动跟随主题，已有全景、材质、灯光、展台和渲染配方保持各自设置。模型光追新建视图默认为「自动」，选定全景时显示该环境，否则用透明输出叠加主题底色。显式「透明」保留透明输出。自动化 `set_trace_background` 支持 `auto`，原五项索引保持不变。切换主题只改变显示，无需重新累计光追样本。

## 三维视口输入

模型、预制件预览、材质和粒子特效与场景编辑共用 Blender 键位。中键拖动环绕，
Shift 加中键平移，Ctrl 加中键或滚轮缩放。Mac 触控板可用双指拖动，并用 Shift 平移、
Ctrl 或 Command 缩放。视口获得焦点后，小键盘 1/3/7 切换前/右/顶视角，加 Ctrl 切换相反侧，
小键盘 5 切换透视和正交，Home 取景全部。小键盘小数点优先聚焦已选中的模型节点或粒子空间对象，
其余预览取景当前主体。这些相机操作只影响视图。导航、显示模式切换或播放操作被拒绝时，工作台通过 Message 提示原因，视口保留原有的加载状态和渲染诊断。

## 模型控制

模型文档持有右侧[模型控制](src/model_controls.rs)的临时状态。选中网格会打开材质页。面板从同一份授权模型快照解析网格实际使用的槽、材质和贴图，复用材质预览器绘制球体。模型、槽或授权来源切换时更新材质和贴图，仅当前槽使用 GPU 预览目标。动画页将片段选择与播放按钮分开，实时显示视口采样时间，并支持暂停、速度和循环控制。Cell Editor 在模型文档激活时将显示模式切换放在窗口标题栏中间。六个控制页使用 Inspector 折叠分组，相机页与视口共用当前轨道相机。鼠标导航及 GPU 完成适应取景后，面板原位更新参数和滑杆范围。

模型图像使用整个文档区的宽高，右上角悬浮的四段分别为线框、白膜、材质和光追。线框显示三角网格边，白膜以统一的中性表面显示形体，材质模式使用原始材质与纹理。选择光追会暂停动画并打开参数页，按当前相机和姿态逐步采样。目标样本数和最大反弹次数交给共享光追任务。渲染比例以视口的物理像素尺寸为基准，默认 100%，可选 65%、50% 或 25%。设备纹理边长、8192 像素长边和 3840 × 2160 总像素共同限制最大尺寸。旋转、平移或缩放相机时，临时采样宽高不超过静止时的一半，最多 131,072 像素。选择每批 65,536 像素时限制为一批，选择 4,096 时最多用四批完成一张预览。相机静止 180 毫秒后恢复所选比例，面板显示当前采样分辨率。相机更新在同一光追任务中重开累积，首轮分批采样期间保留上一张完整画面。连续拖动时，当前视角完成首轮整图采样并显示后，直接转到最新视角，跳过中间积压的相机位置。曝光只更新显示转换。进度按 GPU 确认完成的整图采样轮次更新。

实时降噪沿用相机的运动判定。选择标准或强降噪时，移动期间临时使用轻度滤波，静止后与采样分辨率一同恢复。关闭和轻度档始终保持原设置。临时切换不改面板选项。

桌面 Host 已配置 OIDN 时，模型的「降噪与抗噪」提供「完成帧降噪」。静止视角采满后，默认用 OIDN 处理原始线性图。macOS 优先使用已预热的 Metal，未就绪、资源不足或执行失败时自动使用 CPU。采样完成后可在状态栏查看实际使用的后端。选择「保持实时效果」可立即对照 GPU 结果。关闭实时降噪时两者都关闭。切换完成帧选项不会重置采样。处理过程中继续显示完整的实时预览，具体阶段和回退原因显示在采样状态中。

模型光追预览在「显示设置 → 输出曲线」默认使用「电影感 · ACES」。可切到「高光压缩」对照原来的显示效果，或用「线性检查」查看未经曲线压缩的亮度。切换时复用已累积的采样，无需等待重新采样。此选项只影响当前预览，不改动渲染配方或导出结果。

模型光追的采样尺寸与显示尺寸一致且启用 GPU 降噪时，前 4 轮整图采样保留降噪原图，随后逐步增强细节，到 16 SPP 达到 0.40 的锐化强度。拖动降采样、按较低比例放大、关闭降噪和诊断视图均跳过锐化。该效果只用于模型预览，不写入渲染配方。

灯光页默认使用柔光三点，也可选择蝴蝶光、冷暖轮廓、金属条光、高调白棚或伦勃朗。六张缩略图用同一组金属球和瓷球展示光型。光栅与光追共用模型相对尺寸的矩形灯组，分别按内置棚拍环境和中性环境校准补光。模型光追隐藏相机直视的矩形灯板，保留照明与反射。辅光倍率只调整灯组的第二盏灯，适合在保留主光的同时控制阴影。曝光调整显示，灯组强度和旋转调整光照。切换预设保留微调，重置保留所选预设并将曝光和旋转归零、强度与辅光倍率恢复为 1。

HDR 全景环境第一排为实拍的林间晨光、水城暮色、纱帘日光，第二排为阴天柔光、日出、天窗。下方宽幅卡片开启程序化天空，支持导入本地 HDR/EXR。全景模式使用环境照明并隐藏棚拍辅光调节。模型页签持有当前选择和自定义全景，光栅与光追共用线性环境图及强度、朝向和曝光参数。所有布光调整只影响当前模型预览。

程序化天空支持太阳高度角、角直径、太阳强度、天空亮度、雾霭、冷暖和地面反射率。环境旋转控制方位。光源由圆盘和归一化的柔光分布组成，避免小太阳在低采样的光栅预滤波中产生孤立亮斑。调节时保留上一张完整环境图，取消过时请求，只安装与当前页签和参数一致的结果。切换预设后再返回天空会沿用本页签的参数，在程序化天空中重置可恢复默认值。

实拍素材来自 Poly Haven 的 [Forest Slope](https://polyhaven.com/a/forest_slope)、[Venice Sunset](https://polyhaven.com/a/venice_sunset) 和 [Lebombo](https://polyhaven.com/a/lebombo)，采用 [CC0 许可](https://polyhaven.com/license)。[内置资源](../../app/cell_editor/src/ui/model_controls/hdr)使用 1024 × 512 的 Radiance RGBE 版本。林间晨光和纱帘日光移除了全零的 PRIMARIES 占位属性，按项目缺省的线性 Rec.709 解读，像素数据不变。三张预览图从全景取景渲染，应用运行时不联网。

展台页提供九种样片。圆形展台、方形展台、双层圆台和阶梯展台适合承托模型，光环展台与拱形壁龛提供背景造型，平面地面、弧形摄影棚和墙角影棚提供布景。光环是实体圆环，不额外发光。

选中样片后，面板只显示该造型支持的参数。长度以完整模型最长边为 1，旋转使用角度。台高向下延伸，模型和相机保持原位。各造型的参数在当前模型页签内独立保留，形状复位只清除当前造型的调整。12 枚色样和取色器共用表面色，颜色复位恢复岩灰绿。光栅与光追使用同一份展台几何、变换和线性表面色。

相机页用同一台相机的三个视角示意正面、四分之三和右侧机位。预设只切换方位角和仰角。手动环绕时，标题和图卡跟随视口，偏离预设时显示自由机位。镜头和环绕角度可通过刻度滑杆或数值框调整，构图组的观察距离和目标高度显示四位小数。

动画页顶部显示当前片段、播放状态和只读进度。点击片段名切换片段并保留播放或暂停状态，点击行尾按钮可以直接播放或暂停，顶部按钮控制当前片段。支持 0.25×、0.5×、1×、2× 四档速度和单片段循环。没有动画时只显示片段空状态。展台、相机和播放设置都只影响当前模型预览。

### 模型预览光追

这是 Model 文档的预览能力，不等于 Scene、运行器或发布包的渲染模式。在模型页上使用宿主提供的显示模式开关；能否进入光追取决于当前构建、资源和设备，仍需用实际模型验证。模型播放与允许取样的暂停姿态应分开验。参见[模型视口](src/model_preview.rs)与[模型控制](src/model_controls.rs)。

## 材质预览

材质展示台、授权来源及完整表单的 Draft 预览从[展示台](src/material_preview.rs)与[材质草稿预览](docs/material-draft-preview.md)查起；预览不等于确认或保存。

## 作者表单与预览规则

连续输入仅改变本地 Draft；Apply 冻结原基线并请求一次正式命令，Cancel 仅丢弃未提交候选。
`AcceptedInSession` 与保存发布分开；表单的完成反馈不能解释成已耐久发布。
Unknown 保留原请求并禁止盲重试，切视图后 Host 仍消费原请求的确定回执。

材质来源显式区分 Saved、AuthorParameters、完整 Author、Draft 和 Unavailable。
未取得完整依赖时可显示真实作者基础参数，但不能把它标成完整纹理预览或偷偷回落到 Saved。
合法作者参数与 renderer 支持的画面能力分别判定；不支持的来源或功能明确反馈并清理旧输出。

缩略图默认内存上限为 16 MiB / 128 项，优先淘汰隐藏项；派生写队列最多 32 项。
磁盘缓存使用 `thumbnails/v1`，索引/像素对象分别为 `cell.thumbnail_index` / `cell.thumbnail_object` v1。
生成器 2 的索引记录所有影响像素的材质、贴图等资源修订。固定引用核对精确版本，浮动引用还核对当前版本。读取时重新检查这些资源的查看权限；较早生成器的派生图按未命中重新生成。

## 专题导航

- [HDR 贴图显示](docs/hdr-texture-display.md)
- [完整材质属性表单](docs/material-definition-inspector.md)与[完整材质草稿预览](docs/material-draft-preview.md)
- [特效参数编辑](docs/effect-authoring.md)
- [渲染配方编辑](docs/render-recipe-authoring.md)与[配方光栅预览](docs/render-recipe-preview.md)
- [配方文档光追模式](docs/trace-recipe-document.md)与[光追生产者](docs/trace-recipe-preview.md)

## 功能开关与验证

Material 文档的「交互光追」使用展示台当前形状和已授权的保存版本、完整作者状态或 Draft。
曝光只更新显示，地面和主体变化使用设备级几何驻留。等待首帧或来源不具备所需贴图资格时使用光栅预览。

`pathtrace` 启用配方、暂停模型和材质视口光追；`pathtrace-denoise-oidn` 为桌面模型视口增加[完成帧 OIDN](docs/trace-recipe-preview.md#模型完成帧降噪)，配方视口仍仅支持关闭降噪。`gpu-acceptance` 提供显式 GPU 验证所需依赖。
模型播放使用光栅；暂停的节点动画可请求冻结姿态光追，蒙皮仍明确不支持。

从工作区根目录执行：

```bash
python3 scripts/check_environment.py
cargo test --locked -p asset_preview
cargo check --locked -p asset_preview --target wasm32-unknown-unknown
python3 scripts/check_docs.py
```

CPU、编译、离屏 GPU、实际 Native/Web 交互和保存重开分别验收；上述命令不是本次运行通过声明。
详见[验证矩阵](../../docs/development/build-and-test.md#验证矩阵)。
