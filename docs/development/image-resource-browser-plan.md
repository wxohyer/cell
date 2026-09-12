# 图片资源缩略图与中央浏览器实施规划

日期：2026-09-12。审计基线：`88e6c18`。分支：`codex/image-resource-browser`。
状态：已按阶段实施并完成自动回归与 Desktop 实机验收；结果及平台限制见
[验收记录](image-resource-browser-validation.md)。

## 目标与当前问题

Project Browser 的 Asset View 使用图片自己的内容作为缩略图；单击图片即可在中央工作区
浏览，双击或 Enter 固定页签。图片浏览器提供适应视图、原始尺寸、缩放、平移、旋转、
透明背景和图片信息，保持现有深色工作台及底部 Project Browser。

用户补充：缩略图机制同样覆盖材质与 Model。没有可用预览时显示原有类型图标；图片显示
自身内容，材质显示真实材质球，Model 在空闲时离屏渲染为缩略图。此补充与图片浏览器一起交付。

当前已经有部分实现，沿用正式入口修复，不建立第二份资源系统：

| 已核对的现状 | 本次处理 |
| --- | --- |
| Controller 生成 1024 边预览，GPU raster 入口却限制 512 边；错误被记录后跳过绘制 | 将通用 RGBA 图片的尺寸、条目和字节预算与 SVG resolve 预算分别定义，补真实 GPU 像素回归 |
| raster 只有 4 MiB / 16 项，同帧较多缩略图也可能缺图 | 有界提高图片容量，验证大图与 24 张以上缩略图同帧可见及旧资源回收 |
| `.celltexture` 的 content 是领域描述，却被当成 PNG/JPEG 解码 | 通过正式授权端口读取描述与像素块，复用 Cell Texture 校验/解码 |
| 单击图片只选中，List 仍使用类型图标 | 图片单击进入临时预览页签；Tiles/List 均显示真实缩略图 |
| 只开启 PNG/JPEG；TGA/HDR 被错误归为 Cell Texture | 扩展来源图解码与导入分类，保留已有 Catalog，不静默迁移旧资源 |
| 超预算静默跳过、缓存无总上限、旧任务可能阻塞新项目、旧图未清理 | 明确加载/失败状态、可见资源优先、字节预算、版本与会话失效、续队列及有限重试 |

正式边界遵守[输入、命令与作品权威契约](../architecture/editor-interaction-command-contract.md)，
工作台延续[Project Browser 产品规范](../product/ui/project-explorer.md)。

## 交互与视觉

```text
中央工作区： [图片名称 ×]  [其他编辑器页签 …]
┌─────────────────────────────────────────────────────────────┐
│ 适应视图  100%  −  +   旋转左  旋转右  背景                  │
│                                                             │
│                图片（等比例、可平移/缩放）                    │
│                透明区域使用低对比棋盘格                       │
│                                                             │
│ 4096 × 2048 · PNG · RGBA · 75%                               │
└─────────────────────────────────────────────────────────────┘
底部 Project Browser：目录树 | 图片内容缩略图 / List 小缩略图
```

- 首次打开自动适应可见画布；首次加载完成后才计算 Fit，窗口变化时 Fit 模式继续适应。
- 单击图片创建/替换临时预览页签；双击、Enter 固定为普通文档页签。多选、右键和重命名
  保持各自语义，不因预览修改作品或打断其他编辑器未保存状态。
- 工具按钮、快捷键及指针操作汇入同一 `ImageViewIntent`：Fit、Original、ZoomAt、Pan、
  BeginPan/UpdatePan/EndPan/CancelPan、Rotate、CycleBackground。
- 滚轮以指针处为缩放锚点；拖动平移并保持越界捕获；Escape、失焦及来源变化取消当前平移。
  `F` / Home 适应，`1` 原始尺寸，`+` / `-` 缩放，方向键平移。工具区阻断画布输入。
- 原始尺寸表示一个原图像素对应一个逻辑显示像素；高 DPI 与降采样情况在信息区明确说明。
  不分别裁剪宽高来缩放图片，不改变图片长宽比；90° 旋转仅为视图状态。
- 背景提供棋盘格、深色、浅色；图片信息包括原尺寸、当前预览尺寸、格式、位深/通道，
  对 HDR 色调映射、首帧/首幅图或 base mip 显示作清楚标识。
- Loading、TooLarge、Unsupported、DecodeError 显示具体原因；换资源后清除过期内容。
  失败不能静默留白，也不能让旧图冒充新版本。

## 格式验收范围

“支持格式”按容器和编码分别验收，不将文件扩展名识别算成图片已经可显示。

| 来源 | 本版实现范围 |
| --- | --- |
| PNG、JPG/JPEG、BMP、TGA | 常规二维图像；PNG 高位深生成显示投影；应用 JPEG EXIF 方向；TGA 使用扩展名辅助识别 |
| WebP、GIF、TIFF | 静态首帧/首幅图；界面说明，不宣称动画、多页或图层编辑 |
| HDR/RGBE、OpenEXR | 常规非 deep RGB/RGBA 图像；浮点数据生成明确的 HDR 色调映射显示投影；不改原文件 |
| DDS | 二维 base mip，RGBA8/BGRA8 与 BC1/2/3/4/5/6H/7；保留 BC1 alpha，区分 BC4/5 signed 与 unsigned，BC6H 按 HDR 显示 |
| KTX、KTX2 | 二维、单 face、非 array 的 base mip；白名单内未压缩 RGB/RGBA、BCn、ETC/ASTC LDR；校验 header、offset、对齐、方向及尺寸 |
| Cell `.celltexture` | 按 AssetDocument / TextureAsset 验证并通过授权端口读取 pixels blocks，显示 RGBA8 base mip；直接支持 glTF/GLB 导入产生的贴图 |

本版对 deep EXR/任意 AOV、DDS array/cubemap/volume、KTX BasisU/ETC1S/UASTC 转码及
超压缩明确返回具体“不支持此变体”。这些变体需要独立多子资源/转码能力，不以错误首图代替完整支持。
EXR 特定压缩档案以实际 decoder 与回归为准。后续若扩展，保持相同授权读取和查看器入口。

依赖沿用 workspace `image 0.25.10`，补 BMP/TGA/WebP/GIF/TIFF/HDR/EXR feature；
BCn 使用纯 Rust `bcdec_rs 0.2.0`，ETC 使用 `texture2ddecoder 0.1.2`，ASTC LDR 使用
明确返回非法编码状态的 `astc-decode 0.3.1`，版本集中在
workspace.dependencies，子包继承。仅添加必要锁文件条目，不升级工具链或既有依赖。
容器层先校验固定块长度、准确输出容量和 checked 尺寸计算，再调用解码器；不能把 safe API
当作任意坏输入都不会 panic 的保证。与实现有关的官方资料：
[image](https://docs.rs/image/0.25.10/image/)、[bcdec_rs](https://docs.rs/bcdec_rs/0.2.0/bcdec_rs/)、
[texture2ddecoder](https://docs.rs/texture2ddecoder/0.1.2/texture2ddecoder/)、
[astc-decode](https://docs.rs/astc-decode/0.3.1/astc_decode/)、
[DDS](https://learn.microsoft.com/en-us/windows/win32/direct3ddds/dds-header)、
[KTX1](https://registry.khronos.org/KTX/specs/1.0/ktxspec.v1.html)、
[KTX2](https://registry.khronos.org/KTX/specs/2.0/ktxspec.v2.html)。

## 所有权、读取与缓存

1. 原图/Cell 贴图仍属于 Project；通过同一 ProjectSessionQueryPort 读取。请求包含
   ProjectId、AssetId、精确 AssetRevisionId、role、预期 ProjectRevision 与字节预算。
2. 新导入经已有 `ProjectCommand::ImportFiles`；GUI 文件选择器只产生有界来源 bytes，
   不直接写 Content/Catalog。无窗口入口与 GUI 使用相同命令，目录和权限在执行时复核。
3. 图片视图的缩放、平移、旋转、背景属于非作品状态，各文档独立；不改 dirty、Revision、
   Undo/Redo 或文件。输入解释放在窄适配器，上层不接收键码、按钮或整个 UiInputFrame。
4. Controller 的图片队列与缓存拆成独立模块，优先活动图片及当前目录/可见项，不遍历全项目
   常驻全部全尺寸图片。缩略图与预览复用已解码投影，Arc 数据不在每帧复制。
5. 缓存使用完整项目/资源/版本身份，并绑定当前查询授权上下文；ProjectRevision 或会话变化
   时重新验证/失效。旧读结果不可落到新项目或资源；丢弃旧结果后仍需推进当前队列。
6. Busy/RevisionConflict 是暂时读取条件，按当前快照有界重试，不缓存为永久格式错误。
   超限和缺失内容都有明确状态；Browser 与中央画布同步清理失效缩略图/旧图。

初始预算：编码来源至多 64 MiB、原图至多 64M 像素，并在解码前按实际位深检查输出预算；
单次解码输出不超过 256 MiB。第三方解码器内部临时分配不冒充这个计数的硬上限。
缩略图最长边 160；中央显示投影最长边 4096，超出时明确显示降采样尺寸。
CPU 投影缓存总额 128 MiB，串行读取/解码；GPU RGBA 图片缓存独立于 SVG，初始总额
128 MiB、至多 256 项、最长边 4096。这些都是上限，不预分配；设备能力不足时返回诊断。
统计分别记录 cache hit、源读取、CPU 常驻数据、GPU raster 上传、驱逐；不把上传量当 GPU 耗时。

## 材质与模型缩略图补充设计

- Asset View 不按图片/材质/模型分别建立控件。通用条目有可用 thumbnail 就等比例绘制；
  缺失、等待、无权限、错误或超预算时都保留该条目的默认类型图标。
- 材质使用带 UV/法线/切线的临时球体和固定双灯 `MaterialPreview`；Model 使用自身几何、
  节点变换和默认材质，按 bounds 适应取景，skinned 模型使用 rest pose。缩略图采用一致深色
  不透明背景，避免将 HDR 离屏预乘 alpha 误当 straight RGBA8。
- `scene_editor` 提供以精确 Model/Material 版本为根的授权资源快照；提取并复用现有资源图
  读取、引用解析、manifest/hash、预算和最终版本检查，不读取或伪造作者 Scene。
- `cell_3d` 增加只读单 Model 投影，复用节点展开、默认材质槽和 rest-pose/bounds 计算；
  身份为资源版本、node/primitive LocalId，不生成虚构的 SceneEntity/Component 身份。
- `render` 为该投影复用现有静态资源渲染内核；作者 Scene 渲染入口保持兼容。材质球只是
  Host 私有派生几何，原 Material/Texture 仍来自授权快照，不发布任何新作品资源。
- GPU 对象由窄 `ThumbnailHost` 拥有并复用单一设备/renderer/target/readback；Controller
  只编排授权读取、来源 key、优先级和 CPU 结果。完成的 RGBA 缩略图进入现有 Asset View 通道。
- 连续交互时暂停新 3D 缩略图任务，至少 300ms 无交互后每次只推进一项；仅处理当前可见
  Material/Model，图片打开优先。idle 信号由窄 Input/Host 适配输出，上层不读取键码或按钮。
  Native 使用串行后台任务；Web 按空闲单项推进并异步回读，不承诺主线程同步 prepare 零开销。
- 初始每项预算：来源块 64 MiB、几何 16 MiB、纹理 32 MiB、解码 64 MiB、资源版本 128、
  draw 1024，192px 目标及回读；最多一个在途 GPU 任务，候选队列最多64个，CPU结果仍有总预算。
- key 包含会话 generation、ProjectId、ProjectRevision、根精确版本和预览配置版本；浮动依赖
  在冻结 Catalog 中解析。旧任务、权限/版本变化均不能回填错条目；失败恢复默认图标。
- 已发现 MaterialPreview 的 UV 索引、独立贴图 transform、emissive UV 与 normal scale
  处理需要受控复核修正。本批仅修与材质预览正确性相关的路径，并补真实金属度/粗糙度、
  不同 UV/transform/normal/emissive 像素回归；不扩展 IBL、阴影或作者材质编辑器。

## 实施分工与阶段

| 阶段 | 文件所有权与产物 | 退出要求 |
| --- | --- | --- |
| P0 规划 | 本文；独立审计现有读取、绘制、格式与输入链 | 文档先于代码，范围与失败原因可审查 |
| P1 图片解码/读取 | app 的图片解码模块、Controller 图片模块；Project 来源格式分类；必要 Cargo feature/依赖 | 常见格式、Cell 贴图、坏输入/预算/版本/切项目回归通过 |
| P2 渲染与缩略图 | render 的 raster 预算与 GPU 回读；eui_components 的 Asset View Tiles/List | >512 大图及 24+ 不同缩略图同帧有真实像素；SVG 预算不被放宽 |
| P2b 材质/Model 预览 | 单资源授权快照、单模型投影、ThumbnailHost、idle队列及真实材质球/模型GPU回读 | 缺预览默认图标、空闲生成真实内容、版本失效、只读不改作品；代表材质和不同模型像素可辨 |
| P3 图片浏览器 | ImagePreviewCanvas、窄输入适配、EditorDocuments 工具与状态；单击打开/导入接线 | Fit/100%/缩放锚点/平移取消/旋转/背景，独立页签，全部不改作品 |
| P4 集成验收 | 文档、测试、隔离样例工程、实际 Computer Use | 下列矩阵分层完成并记录限制，最后提交一个可解释的实现边界 |

## 验证与交付

- 环境：先实体化所需 LFS 字体、图标、图片 fixture；使用锁定 Rust 1.90.0 与 Cargo.lock。
- 解码：每个声明的格式用真实 bytes 验证尺寸/颜色/alpha；DDS BC1 alpha、BC5 signed、
  BC6H 浮点、BC7、边缘 block；KTX 范围/偏移/方向/不支持压缩；损坏、截断、极端尺寸和超预算。
- 项目：GUI 与无窗口 ImportFiles 等价；Cell 贴图通过正式多 Blob 读取；快速切图、切项目、
  版本变化、只读/权限变化不显示错图，不阻塞后续请求。
- 交互：真实 EUI 输入帧验证单击预览/双击固定、滚轮锚点、捕获、取消、页签状态；查看操作
  前后 ProjectRevision、dirty、History 与源文件相同。适用的导入验证一次命令、Undo、保存重开。
- GPU：真实大图、多缩略图、透明棋盘格、旋转裁剪与缓存复用；整帧 `vector_errors` 必须为空，
  不能只检查 decoded bytes 或 PaintImage 存在。
- 编译：受影响 crate 测试、fmt、wasm32 检查、依赖边界与 docs/diff 检查；失败保留原始日志。
- 实际程序：从本 worktree 构建独立 Cell Editor，使用隔离工程保留用户已有窗口/未保存内容。
  通过 Computer Use 实际导入/打开 PNG/JPEG、大图、透明图、Cell 贴图及代表性 HDR/压缩贴图；
  检查 Tiles/List、单击、缩放/平移/旋转、切图、错误态、只读及重开。实际图片必须可见。
- 交付：规划、代码、格式支持表、可重现 fixture/工程生成入口和验收记录；编译、自动测试、
  GPU、实际交互与视觉分开报告。环境阻断保留未验收状态，不冒称完成。
