# Recipe 光栅预览

`RenderRecipePreview` 复用 `ModelPreview` / `StaticSceneRenderer` 的现有 streamed 几何、材质与纹理路径。
不新建渲染内核、Project读取、作品状态或GPU预算。普通Model/Gaussian预览保持原行为。

## 来源与资格

Host从原Session封闭的FrozenRecipeInput构造 `RecipePreviewData`，只有Arc共享，不复制像素或预滤波。
new仅检查结构、完整Project/PR/Model exact version、Environment对应的Texture exact版本及sealed mip
fingerprint；它不证明当前权限，也不独立证明PreparedEnvironment的辐射来自该Texture。
后者由Host sealed HDR桥保证；Host安装前仍须完整原Session/开尾权限、cursor、作者身份和来源资格复核。
浮动根由Host在始尾Catalog独立解析/复核为精确root，snapshot.current_versions只枚举浮动子依赖；
frontend不要求根入该map，不改原Definition None pin，也不捏造current条目。
None必须是PreparedEnvironment的真实1×1黑辐射；Builtin固定1×1RGB .04，digest与固定来源相符，
不能转成renderer旧ambient fallback。

`RecipePreviewKey`包含完整Recipe version、session/view lease、options/candidate generation和kind、
Model ResourceVersion、环境Black/Builtin/Texture exact版本/content hash/mip fingerprint；
`RecipePreviewBaseline`还包含通用author_cursor、saved_revision、dirty、content_hash。
Document从Host独立 `render_recipe_preview_baseline` 获取当前author/readkey，不能从last-good Data反推资格，
不能每frame hash正文。Typed Ready/PendingBusy/Unavailable区分临时锁与真实撤权：
PendingBusy清fresh资格和图，但保desired stamp及仅供未来比较的baseline；fresh Ready同完整基线恢复同代Draft，
Unavailable与PR/hash/cursor等真变化退休，比较缓存不授权显示。旧Option getter仍兼容默认映射。
完整baseline改变，即使AuthorVersion相同也退休旧Draft、wholeData与输出。
相同key携带不同Definition拒绝；Source owner/source epoch变更清renderer资源；参数Draft共享原Model/HDR Arc。

PreviewProjectPort提供memoized request、data、error和独立baseline四种窄方法，旧Host默认false/None。
Root App read worker拥有I/O、缓存/授权、late结果与安装。Document用完整候选stamp过滤过期输入；
隐藏、读取错误、资格缺失/变化会在下一encode清外部图片registry，不能保留旧来源假装当前。

## 实际消费与能力

已消费静态Model、固定RecipeCamera（精确f64 origin，不auto fit）、共享PreparedEnvironment、
trace环境强度/旋转/background、output曝光与display profile、输出比率。
环境照明走Scene shading，Source使用真实Model灯，None为空灯；不会偷偷加MaterialPreview固定灯组。
透明、黑、灰、白、环境背景均明确配置；环境强度超现原光栅范围16直接Unavailable，不改作者。
预览像素仍受原ModelPreview viewport/device/2048edge预算约束，按请求输出比例letterbox，
不宣称已生成最终8192输出或pathtrace结果。

Stage非None、Studio/LightBox/Lights、非Beauty诊断、shadow catcher与grounded background尚未在此消费，
明确Unavailable并清图。SPP/batch/denoise/bounces/sampling/filter保存但仅光追执行；能力反馈不说已执行。
near0、不支持的正交farNone或相机系数不可表示，由共享fixed_camera_from_recipe拒绝，作者保留。

`rendered_key`只表示该完整键成功encode到可见target（并通过现帧预算），不是提交/回读完成的独立证明。
真实GPU提交、device验证及像素回读由Host或验收测试确认。

## 证据

独占ignored `recipe_raster_fixed_author_draft_cancel_environment_and_retirement_pixels` 走现host upload pump、
真实Metal128²并回读：Draft曝光变化/geometry不重建、Cancel字节恢复、黑与Builtin区别、
RGBA16F RGB>1 HDR照明及旋转、透明alpha、permission retirement清图、device Validation None。
生成物通过CELL_RECIPE_PREVIEW_OUTPUT指定到任务目录。
CPU回归涵盖完整baseline/候选键、source精确版本、f64 origin、曝光无clamp、unavailable能力与退休；
实际App窗口、鼠标/键盘、保存重开和用户真实模型仍须各自验收，离屏GPU不能替代窗口证据。
