# Cell 主分支审查与 3D 渲染管线核对（2026-09-11）

## 基线、范围与证据等级

审查仓库为 `wxohyer/cell`，基线为 `main@946fbd1466c585ee43ef2fb513af465298eb2b1c`，
提交标题为 `feat(3d): add engine four-stroke MVP acceptance`。本记录不是其他分支的状态摘要。

本轮覆盖根清单与架构合同、主分支 CI、文档一致性，以及 3D 资源快照、编辑器接入、
GPU 资源更新、逐视图编码、材质/灯光 WGSL 和显示转换的重点静态审查。
不是全仓逐行审计，也没有在本轮重新编译或执行 Rust、浏览器、Windows 或 GPU 测试。
性能条目是调用链和资源分配分析，不是测得的 FPS。历史验收不能自动继承到新增路径。

根 Cargo workspace 列出 40 个成员；配置使用 Rust 1.90.0、wgpu 29.0.4、winit 0.30.13。
这是配置核对，不是新的锁文件解析、构建或全仓源码体积统计。

## 总体判断

现有核心分层值得保留：Project/Document 是作品权威，领域 Adapter 负责文档语义，
授权快照冻结输入，render 消费可重建投影并管理 GPU 资源。没有必要为推进 3D 推倒这些边界。

当前主要问题是“内核已有代码、正式应用接入、文档承诺、真实验收”四者不同步。
渲染已经超过早期 D2 基础色实现，但不能据此声称正式编辑器已有经过验证的完整 PBR。
下一阶段应先修跨层契约和恢复验证能力，而不是继续叠加大型渲染功能。

## 已确认的 CI 状态

对应基线的 GitHub Actions run 为 `34550740298`，整体失败。

| Job | 已读证据 | 含义 |
| --- | --- | --- |
| native / Linux | `cargo fmt` 报 Rust 1.90.0 未安装 `cargo-fmt` | 配置阻塞；后续 Clippy、workspace 测试和 wasm check 未执行 |
| native / macOS | job 停在 formatting/Clippy 步骤 | 本轮未读取该 job 的完整日志，不单独断言具体错误 |
| windows-project | cell_project lib：90 passed、15 failed、1 ignored；多项 `Access is denied` | 多个 lease 测试在 `ProjectWorkspace::create` 夹具阶段失败，不能直接认定为租约算法错误；发布路径也出现拒绝访问 |
| web-storage-project | ChromeDriver 155 启动系统 Chrome 152，session not created | wasm 测试已编译，但首个浏览器会话未成功建立；不是已验证的浏览器存储业务失败 |
| dependency-security | cargo audit 成功 | 仅代表该次依赖审计结果，不是应用安全审计通过 |

Linux CI 的文档检查报告检查了 248 个 Markdown 文件，并通过依赖/架构脚本；
这些结果不证明文档的功能描述与实现语义一致。

## 当前 3D 架构与帧流程

### 作品权威与冻结输入

[SceneResourceSnapshot](../../scene_editor/src/resource_snapshot.rs) 通过
`ProjectSessionQueryPort` 读取作者文档与资源，绑定 ProjectId、Scene AssetId、ProjectRevision
和作者 revision；检查资源描述、Blob 身份、预算及版本。它可复用不可变资源字节，
不以缓存驻留代替本次授权读取。

`cell_3d` 拥有 Scene/Prefab/Model/Material/Texture 和 CPU 投影类型。
`scene_editor` 负责领域 Adapter 与项目端口接入；GPU handle、选择、Gizmo 和视口缓存不是作品正文。
输入、Command、Draft、作品权威仍受[统一合同](../architecture/editor-interaction-command-contract.md)约束；
合同已采纳不等于所有旧路径已迁移完成。

### 编辑器接入

[ScenePreview](../../app/cell_editor/src/scene_preview.rs) 组合 OrbitCamera、PlaybackSession、
交互 Draft、StaticSceneRenderer、StaticSceneView 和 ExternalImageTarget。
动画先形成临时 CPU 投影，随后交给 renderer；临时交互覆盖不直接修改作者文档。

`ShadingSettings::default()` 为 `BaseColor`。当前正式编辑器构造 view 后没有调用
`set_shading`；本轮 default-branch 搜索也只找到 setter 定义。因此 Scene/MaterialPreview
光照内核不能等同于用户界面已经启用的能力。

### 渲染资源与视图

[StaticSceneRenderer::update](../../render/src/three_d/scene.rs) 校验投影和资源，
按模型/primitive、材质、纹理的固定版本组织缓存，再替换已接受的资源集。
缓存命中仍检查快照资源存在，材质中的浮动纹理引用也重新解析。
输入错误保留原资源集；这不意味着 GPU OOM、设备丢失可自动恢复。

[StaticSceneView](../../render/src/three_d/view.rs) 拥有逐视图相机、实例 buffer、HDR、深度、
Gizmo 容量和 shading 设置。每帧进行相机 f64 重基、矩阵准备、不透明批次构建和透明中心排序。
几何/材质/纹理的缓存复用与每帧实例上传是两件事。

```text
Project/Document 权威状态
  -> 授权 SceneResourceSnapshot + SceneProjection
  -> ScenePreview 的可丢弃动画投影
  -> StaticSceneRenderer::update：校验、版本缓存、上传变更资源
  -> StaticSceneView：相机、临时变换、批次、透明排序
  -> Pass 1 / linear-hdr-scene
       Rgba16Float + Depth32Float，单采样
       天空 -> opaque/mask -> 参考网格 -> Blend
  -> Pass 2 / display-and-editor-overlay
       Rgba8UnormSrgb
       HDR 显示转换 -> 无深度附件的 Gizmo
  -> ExternalImageTarget -> EUI 外部图像合成 -> 宿主提交
```

这是固定顺序的前向渲染。当前没有通用资源依赖图、自动 pass 调度或可插拔 Render Feature 合同。
8 个 mesh RenderPipeline 是 Blend、double-sided、镜像绕序的状态组合，
不是 8 个可配置渲染阶段。场景 encode 借用宿主 encoder，不自行 submit；
不能据此推断整个应用所有渲染路径每帧只提交一次。

### 着色与色彩

[lighting.rs](../../render/src/three_d/lighting.rs) 提供 BaseColor、Scene、MaterialPreview。
Scene 使用最多 32 个方向/点光源；MaterialPreview 使用内置方向灯。
[static_preview.wgsl](../../render/src/three_d/static_preview.wgsl) 已包含 GGX 风格直接光照、
金属粗糙度、法线/AO/emissive 分支、MatCap 分支及线性混合蒙皮代码。
这些代码有下述已确认缺陷，不能当作完整 PBR/MatCap 的验收声明。

[tonemap.wgsl](../../render/src/three_d/tonemap.wgsl) 从预乘 HDR 恢复直通 RGB，
按模式应用曝光和可选 ACES 风格拟合，再重新预乘输出。
BaseColor 仍走 HDR 中间目标，但不应用曝光乘法和 tone mapping。
Gizmo 在显示转换之后，EUI 不应再次应用场景曝光。
程序化天空仅是背景，不是 IBL；本路径未实现阴影、环境反射或全局光照。

## 需要优先修复的渲染问题

### P1：多贴图 UV 与独立纹理变换合同不一致

位置：`scene.rs::CpuMaterial::new`、`StaticSceneRenderer::update` 与 `static_preview.wgsl`。
CPU 先将 BaseColor UV 放入 `uv_set[0]`，随后按 MR、Normal、AO、Emissive 的顺序写入
`uv_set[0..4]`，覆盖原槽位。Shader 则按 BaseColor/MR/Normal/AO 读取 x/y/z/w，
emissive 又复用 MR 的 UV。只有所有贴图碰巧使用同一个 UV set 时问题容易被掩盖。
额外贴图的独立 transform 没有进入对应 GPU 参数，准入也只跟踪一个主贴图 UV set。

建议：给五种采样建立明确的 CPU/GPU 布局合同；每个采样槽携带 UV、变换和颜色语义。
对所有实际使用的 UV 做准入验证。验收使用 UV0/UV1 明显不同的棋盘与 emissive 图，
并分别测试每张贴图的平移、旋转、缩放和缺失 UV。

### P1：线性数据纹理错误地统一使用 sRGB 视图

[MaterialAsset](../../three_d/src/asset/material.rs) 明确要求 MR、Normal、AO 为 Linear，
BaseColor、Emissive、MatCap 为 Srgb；但 `upload_texture` 总是创建 `Rgba8UnormSrgb`。
因此问题出在 GPU 绑定没有兑现已有资源合同，不应通过修改作者资源格式来掩盖。

建议：分离纹理字节缓存与采样视图，按绑定颜色语义选择 Linear/Srgb，
必要时使用允许的兼容视图格式或分别缓存；同一资源被不同语义绑定时也要正确处理。
验收使用中性法线图、灰度 roughness 阶梯和同一贴图的两类绑定。

### P1：normal_scale 与 occlusion_strength 数学语义错误

当前 Shader 将 normal_scale 乘在 Z 上，而标准切线法线强度缩放的是 X/Y；
AO 使用 `sample * strength`，而弱化遮蔽应为 `1 + strength * (sample - 1)`。
例如 strength=0 应关闭遮蔽，而不是清空环境贡献。
应在修正纹理线性采样后补像素回归，避免色彩空间错误掩盖参数错误。
规范依据为 Khronos glTF 2.0 §3.9.3 Additional Textures。

### P1：MatCap 不是正确的视空间采样

资源合同写明 MatCap 使用视空间法线，Shader 实际用世界法线 XY 构造坐标，
且 MatCap 结果又乘以已经用普通模型 UV 采样过的同一纹理。
CPU 仍将 MatCap 当作需要 mesh UV0 的主贴图，可能拒绝合法无 UV 网格。
验收应涵盖相机绕转、无 UV 网格以及改变模型 UV 不影响 MatCap 外观。

### P1：骨骼调色板缓存身份过粗

`StaticSceneRenderer::update` 的 palette_cache 仅以模型 ResourceVersion 为 key，
对同一模型的不同 draw，后续皮肤调色板被第一份缓存替代。
因此不能安全扩展到同模型的不同皮肤或不同 pose 实例；这不是“实例化自然共享”的资源。
应区分可共享几何和逐实例皮肤/pose，缓存及批次身份至少覆盖实际 palette 身份。
验收为同一模型两个实例、不同姿态，以及同模型多皮肤。

### P2：播放会话、模型绑定与逐帧更新

ScenePreview 的更新条件为 `version changed || playback.is_some()`，
因此暂停但仍保留 PlaybackSession 时，也会反复做动画投影和 renderer.update。
当前动画又通过第一份模型 draw 选择模型，而非明确的 clip-to-model/instance 绑定。
应引入 pose revision/dirty key，并明确多模型动画目标；不要靠绘制顺序决定绑定。

渲染临时动画投影与交互使用的原快照可能产生包围盒、拾取、Gizmo 不一致，
这是本轮识别的待运行验证风险，不是已复现的点击错误。

## 性能与可扩展性

`encode_internal` 当前遍历所有 draw；本路径未见视锥剔除阶段。
不透明对象按状态批次实例化，Blend 按实例中心排序并逐实例提交，
没有 OIT，也不保证相交透明表面正确。应先用简单视锥剔除和分层计数发现实际瓶颈。

实例目标 buffer 复用容量，但每次 encode 仍创建相机/实例等上传 buffer 并复制数据。
相机 uniform 当前 1648 字节，实例为世界矩阵加法线矩阵共 112 字节，材质 uniform 为 112 字节。
16 MiB 逐视图实例预算最多容纳 149,796 个实例，低于 Scene 的 200,000 draw 准入上限。
这些分层预算可以不同，但必须给出一致的上层容量说明和失败反馈。

HDR、Depth32Float、显示颜色目标分别约 8、4、4 字节/像素。
3840×2160 单视图附件约 126.6 MiB，四份约 506.3 MiB，尚未包含几何、纹理、staging 或在途重叠。
这是理论逻辑占用，不是测量值。需建立跨视图总预算、隐藏视图释放与渲染分辨率策略。

3D 目标和 pipeline 当前为单采样；参考网格的解析过滤及 EUI 矢量 MSAA 不等于模型轮廓抗锯齿。
正确性稳定后可先做受设备能力与显存预算约束的 MSAA 档位；TAA 需要额外历史、运动信息与失效合同。

建议先将当前固定流程拆成明确的 Prepare/Collect、Scene、Display、EditorOverlay 边界，
保留简单显式调度；等多个效果真正产生资源依赖时再引入小型 Frame/Render Graph。
不要现在照搬大型引擎框架，也不要把渲染参数加入 Project/Document 的另一套权威状态。

## 文档同步结论

[场景预览文档](../../render/docs/static-scene-preview.md) 中“无 HDR”“MatCap 拒绝”
和 64 字节相机/实例/材质描述已经落后于实现；本轮同步了当前模式、pass、字节数和预算。
本轮同时更新了 `render::three_d` 模块头注释，避免继续宣称内核仅包含基础色。

根 README 的基础预览描述接近正式应用的默认行为，但不足以表达内核进度。
`render/README.md` 的旧 D2 概述与当前实现仍需进一步合并梳理。
[3D 进度记录](three-d-implementation-progress.md) 开头是 2026-09-08 的历史分支状态，
不应覆盖其历史事实，也不能把其中 D3–D9“未开始”当作当前代码唯一依据。
本轮没有宣称全仓所有文档已经同步。

## 本轮修改与验证

修改放在 `audit/main-render-review-2026-09-11`，不直接修改 main。
已提交两项有界配置修复：补齐 pinned toolchain 的 rustfmt/clippy；
将浏览器测试显式绑定到 setup-chrome 同次安装的 Chrome 与 ChromeDriver，
通过临时 WebDriver JSON 传入浏览器 binary 路径。
不升级 Rust、wgpu 或依赖锁文件，不调整主分支保护或绕过任何测试。

本轮实际执行：原始待改文件 Git blob SHA 核对；YAML 解析；
确认其他 job、触发器和浏览器测试命令未改变；执行新 JSON 生成脚本的含空格路径与缺失文件用例。
另在由原始文件重建的临时 Git 工作树中通过 `git apply --check` 与 `git diff --check`。
Rust/Cargo、完整 check_docs、Windows、浏览器业务和 GPU 像素回归均未在本轮运行。
配置修复不等于已确认 CI 全绿；Windows 发布失败和本文列出的渲染运行时问题没有顺手盲改。

## 优先级最高的三个下一步

1. 恢复可信验证：合入并验证 CI 配置修复，定位 Windows ProjectWorkspace 创建/发布拒绝访问，
   确认 native 测试和浏览器测试实际运行，而非停在环境启动阶段。
2. 收敛渲染合同：先修 UV/transform、Linear/Srgb、normal/AO、MatCap 与皮肤实例身份，
   建立 BaseColor/Scene/MaterialPreview 的 GPU 像素回归；通过后再接正式编辑器模式切换。
3. 做可交付的最小 3D 闭环：明确动画目标与 pose dirty key，加入剔除/上传/附件预算统计，
   验证抗锯齿、多视图和动画拾取；随后再评估 IBL、单灯阴影或更多后处理。
