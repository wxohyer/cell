# 可缩放 SVG 与二维图形下一阶段实施方案

日期：2026-09-07。状态：**G0–G4 代码、自动验证及打包已完成；原生/Web 主要可视与交互复核完成，待用户验收**。
实施结果与验证范围以[本次证据](evidence/canvas-svg-2026-09-07/README.md)为准。
下文保留获批计划及规划时源码事实，不把最初的目标参数当作最终实现值。
核对基线：`f6c3c42`，分支 `codex/icon-resource-management`，设计开始时工作区干净。

## 1. 下一步做什么

建议下一阶段完成：**同一份注册 SVG，小尺寸 UI 继续光栅显示，在可缩放画布中使用正确、
有界的三角网格显示，并在真实蓝图节点上形成闭环。**

交付分为 G0–G4。先固定可验证的能力范围，机械抽取二维代码，再改进 SVG，最后接入
实际画布。每阶段分别提交，完成对应测试、运行及必要视觉检查后推进下一阶段。
用户已授权连续实施 G0–G4；整个阶段的用户验收目标是 G4。

图标分类、注册、尺寸、产品控件接入已经有[交付记录](icon-resource-management-followup.md)。
本阶段延续这些入口，不重建图标目录。通用 SVG 插图可以直接消费二维图形 API，
无需为了显示而注册成系统图标。三维中间格式、场景编辑器和导入器继续按
[三维体系提案](../architecture/three-d-asset-system.md)另行推进。

本方案细化[总体图形提案](../architecture/icon-and-graphics-system.md)中的二维工作；
其中与本文不同的示例 API、完整 SVG 能力、自动降级和阶段顺序不能当作本批承诺。
当前正式依赖政策仍以 [ADR-0025](../adr/0025-icon-resources.md)及
[模块边界](../architecture/module-boundaries.md)为准，以下新边在实施时才生效。

## 2. 规划时复核得到的事实

| 位置 | 规划时事实 | 对计划的影响 |
| --- | --- | --- |
| [icons/src/raster.rs](../../icons/src/raster.rs) | 已用锁定的 usvg/resvg 规范化、光栅化；图标严格校验来源与预算 | 抽取共用 SVG 后端，保留图标准入规则和输出契约 |
| [math/src/io/svg_icon.rs](../../graphics/src/legacy/svg_icon.rs) | 旧解析循环主要识别 svg/path；部分形状、组与变换被跳过 | 不能直接把注册包交给旧接口并宣称矢量支持完成 |
| [math/src/uimesh.rs](../../graphics/src/paint.rs) | 各闭合轮廓独立三角扇填充；Vertex 含 shader mode、clip、UV；另有 painter order 与 glyph | 需要健壮填充；UI Mesh 是二维绘制协议，应整体调整所有权 |
| [eui/src/renderer.rs](../../eui/src/renderer.rs) | 直接 SVG 入口依赖旧 math 实现；已有受检 mesh 绘制 | 新准备结果应接入现有 Renderer，避免控件内解析 |
| [frontend/blueprint/src/blueprint_paint.rs](../../frontend/blueprint/src/blueprint_paint.rs) | 已绘制真实节点、Pin、连线 | 选择一个节点标题图形作产品验证 |
| [blueprint_editor/src/model.rs](../../editor/blueprint/src/model.rs) | CanvasView 默认缩放范围 0.25–2.5 | 产品按 25%–250% 验证；更大倍率在实验页验证 |
| [Cell Editor README](../../app/cell_editor/README.md) | Blueprint 节点画布已集成到正式应用 | SVG 接入在正式 Blueprint 绘制层验证 |

旧解析器还存在默认 fill、单位、继承、Arc 后接平滑曲线的语义核查点；旧 SVG 非等比
缩放的描边按两轴平均倍率处理。G0 将它们转为明确样本。本轮没有运行反例测试，
源码发现不能冒充修复结果或新后端的能力证明。

## 3. 代码归属与迁移映射

拟新增 workspace 包 `cell_graphics`，目录 `graphics/`，负责 CPU 二维绘制与 SVG。
不创建新仓库或新独立编辑器。以下名称和目录为待实施设计。

| 当前位置/能力 | 目标位置 | 本阶段处理 |
| --- | --- | --- |
| math 的向量、矩阵、颜色、Path、几何算法 | 保留 math | 通用几何不绑定资源或 Renderer |
| math::uimesh、geometry 辅助、Vertex、GlyphQuad、TextureMapping、绘制区段 | cell_graphics::paint | G1 搬迁，保留数据布局、顺序、检查点与现有行为 |
| math::io::uimesh 的 OBJ 调试导出 | cell_graphics 的调试导出模块 | 随类型迁移固有 impl；纯字节输出与桌面文件便捷入口分开 |
| math::SvgIcon、SvgIconOptions、SVG Builder 入口 | cell_graphics 的兼容模块 | G1 原样迁移；G2 提供新实现，G4 按调用方清单收敛兼容入口 |
| icons 内通用 SVG 预检、规范化、光栅执行 | cell_graphics::svg | G2 提取一套后端；图标独有的 Symbolic、规格与准入要求由 icons 传入并验证 |
| IconRef、包清单、注册/替换、变体选择、图标 CPU 缓存 | 保留 cell_icons | 消费 graphics，继续拥有图标语义和包修订 |
| PNG 图标解码与规格处理 | 保留 cell_icons | 本批不为抽 SVG 顺带建立全格式图片系统 |
| Widget、SharedUiMesh、retainer、图集绑定、可见性收集 | 保留 eui | 使用 graphics 类型；保持旧帧和多图集消费者契约 |
| GPU 顶点转换、绘制提交、抗锯齿后端 | 保留 render | 不让 CPU graphics 依赖 wgpu |
| eui Widget 快照与 glTF 诊断导出 | 保留 eui::export | 这不是三维作者资源，不按扩展名移动所有权 |
| math::Mesh3d、材质与 OBJ/glTF 模型 I/O | 暂留 math | 在三维领域迁移阶段统一处理；本批结束后不能称 math 已完全清理 |

目标依赖方向：

```mermaid
flowchart TD
    App[应用组合根] --> Eui[eui / eui_components]
    App --> Icons[cell_icons: 注册与图标策略]
    Eui --> Icons
    Eui --> Graphics[cell_graphics: CPU 二维绘制与 SVG]
    Icons --> Graphics
    Render[render: GPU 提交] --> Eui
    Render --> Graphics
    Graphics --> Math[math: 通用数学与几何]
```

G1 先引入 `graphics → math` 和绘制调用方的依赖，G2 再引入 `icons → graphics`。
后者会替代 ADR-0025 中“cell_icons 不依赖其它 Cell crate”的首期约束，必须在新 ADR
明确替代范围，同时更新依赖理由与可执行检查器；不能只改 Cargo manifest。
图标的注册、字节入口和 GPU 分离约定继续有效。

不得从 math 反向 re-export graphics，否则形成依赖环。一次迁移提交更新工作区内全部
编译调用方，包括测试、bench、Playground、Console、retainer 和导出路径。
需要兼容时由 EUI 等上层提供有截止条件的 re-export，不保留两份独立 UiMesh 类型。
`blueprint_editor` 和 `blueprint` 不新增图标、UI 或 GPU 依赖。

G1 特别保留 `SharedUiMesh = Arc<UiMesh>` 的旧帧引用、同图集增长时的 UV 重算、
不同 identity/content_epoch 的拒绝或重建，以及每个 Renderer 独立的上传进度。
geometry/glyph 继续按 paint ranges 编译成保序流，新矢量批次不能被统一挪到文字之后。
调用清单应显式覆盖 `renderer/sampling.rs`、`texture_state.rs`、Scene composition、
EUI export 和 `render/benches/ui_offscreen.rs`。

## 4. SVG 首版能力与准备契约

### 4.1 两条路径，分别验收

- UI 小图标：继续 `IconRef → 变体选择 → 光栅缓存 → EUI 图集`，保持 16/20/24/32
  及已存在的光学变体、主题与 DPR 行为。
- 画布注册图标：`IconRef → 源与修订 → SvgDocument → VectorGeometry → EUI 绘制适配`。
  画布默认使用设计源；不会随缩放切换小尺寸光学变体而改变轮廓。
- 一般 SVG：由调用方提供字节，直接创建 `SvgDocument`；不创建第二份图标注册表。

首个产品闭环使用显式 `VectorRequired`。实验页提供同源 Raster 对照和不支持特性说明。
**首版不开放任意复杂画布 SVG 的 Auto 自动降级**：复杂大图的像素预算、纹理回收、
缩放重采样是后续工作，不能不断向当前不回收槽位的小图标图集塞入大图。
总体方案中的 Auto 策略保留为后续能力，避免首版用静默降级掩盖缺画。

| SVG 特性 | 首版矢量目标 | 暂不支持时的处理 |
| --- | --- | --- |
| path 全命令、rect/圆角矩形、circle、ellipse、line、polyline、polygon | 规范化为路径，含 Arc、Close 与后续命令语义 | 输入错误给出诊断 |
| viewBox、非零原点、preserveAspectRatio、组仿射变换 | 保持比例、顺序、继承；覆盖平移、旋转、非等比与反射 | 非有限或退化输入受检处理 |
| 默认 fill、fill=none、currentColor、纯色 fill/stroke 及各自透明度 | 不新增原本不存在的填充；原色与 Symbolic 语义分开 | 不支持的着色行为明确报错 |
| 凹形、孔洞、复合路径、evenodd/nonzero、开放子路径填充 | 整个复合路径参与填充；开放 fill 隐式闭合，stroke 保留原开放语义 | 算法失败回滚本次输出 |
| stroke cap/join/miterlimit、正常随几何缩放的描边 | 先按正确局部语义构建轮廓，再应用变换 | 不用平均缩放近似非等比描边 |
| 元素/组整体 opacity、渐变、dash、clipPath、mask、filter、pattern、use | 本批不承诺矢量输出；整体透明度不能分摊成各次绘制透明度 | VectorRequired 返回具体特性；合法光栅样本只作明确标注的对照 |
| text、CSS/style、外部资源、嵌入位图、脚本/动画 DOM、non-scaling-stroke | 不进入首版准入范围 | 严格拒绝，不联网找字体或资源 |

图标的当前严格 profile 不因共享 SVG 后端而放宽；例如当前拒绝的 clipPath、text、style
仍须被拒绝。Canvas profile 与 Icon profile 显式区分，能力来自原始输入预检与规范化结果，
不能只用“解析成功”或清单中手写 `vector=true` 判断。

拟议公开概念：`SvgDocument`、`SvgCapabilities`、`SvgDiagnostic`、`VectorRequest`、
`VectorGeometry`。文档持有不透明的规范化数据；不把 usvg 的内部类型作为 Cell 公共 API。
错误区分非法输入、不支持特性和预算不足，附源位置/元素信息（后端可提供时）。
网格在源坐标中保存，不含图集 UV、Widget 状态和 GPU 句柄；EUI 在准备/绘制边界适配。
已经解析的旧修订结果不能覆盖新修订；失败保留上次完整有效结果并报告错误。

### 4.2 后端选择与质量

复用锁定的 resvg/usvg 0.45.1。优先验证 `lyon_tessellation` 作为填充/描边候选；其
[官方接口](https://docs.rs/lyon_tessellation/latest/lyon_tessellation/)提供 Fill/Stroke
tessellator、自定义顶点输出与曲线 tolerance。它只解决三角化的一部分，不保证 SVG
语义、预算或抗锯齿自动正确。G0 用 Rust 1.90.0 与 wasm32 验证后才确定精确版本，
在 workspace.dependencies 集中声明，只更新必要锁文件项，不顺带升级工具链。

建议几何误差目标为 **0.25 个物理像素**。依据源坐标到设备像素完整变换的最大放大量
换算局部 tolerance，包含 DPR、画布缩放、viewBox 和非等比变换；不能只除以 zoom。
缩放分档使用档位最大倍率确定误差，放大时先满足误差再复用；缩小时可暂用更细网格。
平移不重新解析或三角化，换主题只更新着色，视图变换不进入资源身份。
抗锯齿边缘宽度也按物理像素确定；如使用羽化几何，其派生数据必须随有效缩放更新，
不能把某倍率的边缘宽度永久烘入可跨倍率复用的源坐标网格。

三角网格并不自动消除锯齿。G0 对细斜线、孔洞、曲线、相交边界和半透明叠加进行
coverage 边缘与局部 MSAA 方案比较，优先评估复用现有 UiMeshBuilder 的 CPU 羽化几何
及 render 提交路径。
在新 ADR 中固定一种通过样本与成本门槛的方案后再进入 G2/G3；不在 G1 顺带修改全 UI
采样策略。必须检查内部三角形没有接缝、孔洞边缘没有双重 alpha、与文字和图像的
painter order 不变。抗锯齿路线尚未选定是 G0 的明确产出，不是已解决事项。

## 5. 缓存、预算与失败恢复

三种派生数据分别记账：规范化文档、源坐标网格、EUI/GPU 绘制资源。
网格缓存 key 至少包含源内容/修订、渲染 profile、几何选项和误差档位；Symbolic tint
和纯平移不生成新几何。多个相同来源实例共享 CPU 网格，各实例保留自己的变换。
局部可复用几何不等于旧的带 atlas UV 的 UiMesh 可以跨图集复用。

建议初始预算（G0 用 fixtures 校准，最终值随实现文档提交）：

| 预算 | 初始提案 | 验证要求 |
| --- | --- | --- |
| 源准入 | 延续图标 1 MiB、深度 64、节点 4096、路径复杂度 65536 的限制 | 进入后端前验证；不在新接口绕过旧限制 |
| 单份网格 | 65536 顶点、196608 索引、8 MiB 输出三者同时受限 | checked 算术，输出超限中止并回滚 |
| 共享 CPU 网格缓存 | 32 MiB，LRU，明确在用引用的计账 | 淘汰后不计为 GPU 自动释放；在用旧帧保持有效 |
| 每帧新准备 | 初始最多 4 个有界请求，命中优先、可见项优先 | 报告最坏单请求耗时；限数量不能冒充时间上限 |

输出预算不能限制三角化库全部内部临时内存。G0 必须测量复杂输入的时间和峰值，
检查后端是否能在内部工作/分配边界中止。达不到交互预算时，应收紧准入复杂度或先增加
可取消的分步/后台准备；不能仅在结束后看时钟便宣称有硬执行预算。
原生与 Web 使用同一契约，不能依赖只在桌面可用的线程来掩盖 Web 主线程阻塞。

错误样本之后必须能继续显示正常样本；替换失败保留上一成功版本。清理实验页、销毁
Renderer 和重开窗口要释放对应派生资源。新代码保留多 Renderer 的独立上传版本、
旧帧引用和源修订检查，不以清空共享缓存破坏其它窗口。

## 6. 分阶段实施与交付

| 阶段 | 工作和边界 | 交付/退出条件 |
| --- | --- | --- |
| G0 固定契约和基线 | 冻结上表 profile；制作正常与反例 fixtures；复核依赖；验证三角化候选、预算和 AA 路线；设计实验页 | 新 ADR、迁移清单、固定样本与参考图、依赖/AA 实测结论；不会因旧 parser 成功就判支持 |
| G1 二维所有权迁移 | 新建 cell_graphics；迁移 UiMesh/Builder/旧 SVG/必要导出；切换所有调用方与依赖检查 | 数据布局、绘制顺序、atlas 版本和既有画面不变；workspace/all-targets、相关测试及 wasm 通过；单独可回退提交 |
| G2 SVG 语义和矢量后端 | 提取一套规范化/光栅后端；icons 使用它；实现受限 fill/stroke、诊断、事务式输出与预算 | 孔洞/凹形/曲线/变换等 fixtures 正确；图标原有光栅/注册回归保持；新后端失败不破坏已有 mesh |
| G3 EUI 准备与 Vector Lab | 绘制前可见请求收集、源坐标缓存、误差分档、绘制适配和 AA；复用 ui_showcase 加二维图形页 | 25%–800% 连续缩放、平移/旋转/裁剪/主题及坏输入恢复；真实三角数、准备次数、缓存/上传统计；原生/Web 图像对照 |
| G4 一个真实蓝图节点 | 在 Cell Editor Blueprint 节点标题接入已注册的简单 SVG，映射留在应用表现层；根据调用清单处理旧接口 | 产品 25%–250% 下拖动、缩放、选中、连线、运行正确；图形与标题不挤占；Icon Lab 无退化；双端可运行交付 |

G0 可并行做样本/参考和只读调用审计；G1–G2 的 math、graphics、icons 和 manifest 变更
必须串行整合。G3 的实验页可以在接口冻结后独立开发；主代理复核跨模块契约和运行证据。

G4 优先复用现有 `cell/editor/node`，只增加一个受控标题图形槽，保持现有设计语言；
先提供一张现有节点上的尺寸/对齐稿。不得为了测试修改默认产品缩放范围、文档 schema、
节点身份、Pin 命中区或运行时数据。旧兼容 API 仅在全部消费者和行为替代检查通过后删；
未满足条件的入口列出具体调用方，不用机械弃用标注代替迁移。

首批 G0 + G1 完成后应交付迁移提交和不退化证据；G4 才能报告“画布矢量闭环完成”。
不预填缺乏测量依据的日历工期；G0 给出样本规模、后端成本和后续工作量修订。

## 7. 用户验收入口与证据

沿用 ui_showcase 风格新增“二维图形”页：左侧样本列表，中间同源光栅/矢量对照，
工具区提供缩放、平移复位和深浅主题；性能数字与不支持说明收在诊断区。
不重新设计全站导航，不把底层报错堆到正常产品节点中。

Raster 对照使用独立、受限的实验图像/纹理域，不向产品小图标图集累计分配。
首版建议最长边 512 个物理像素、单图 RGBA 不超过 1 MiB，只对预算内样本提供同尺寸
对照；超过上限显示“光栅对照超出分辨率预算”，矢量窗口仍按请求缩放。
图像域最多保留当前及待退役的两份结果，旧帧释放后回收，积压时停止新准备；页面关闭
销毁对应资源。显存分配按实际纹理尺寸与对齐另行计账。这是 G3 实验页的必要闭环，
不能把拉伸旧位图当作同分辨率参考，也不意味着产品已支持复杂 SVG 自动回退。

验收时依次检查：

1. 原有 Icon Lab 中 SVG/PNG、树、菜单、折叠、页签和工具栏保持当前规格与颜色。
2. 对照页中的凹形、孔洞、圆弧、开放填充、反射/非等比变换、cap/join 与参考语义一致。
3. 25%–800% 缩放、亚像素平移时边缘无明显接缝/闪烁；光栅对照不能替代矢量成功状态。
4. 注入不支持、非法和超限样本：错误说明准确；下一正常图形可显示，旧成功版本保留。
5. 真实蓝图节点在现有缩放范围内清晰显示；选择、拖动、连线、运行行为保持正确。
6. 平移不重新解析/三角化，相同来源实例复用几何；连续缩放和反复打开页面的资源记账有界。

几何拓扑/误差用性质和数值检查；光栅结果以同尺寸、同背景、同色彩/alpha 约定生成
对照。CPU 数值图不能替代 GPU 截图。边缘差异设单独阈值，不要求不同 AA 后端逐像素完全
相同，也不能用整图平均误差掩盖一个孔洞被填满。

| 验证层 | 需要的证据 |
| --- | --- |
| 文档与依赖 | check_docs、依赖边界检查、fmt/diff；新边与新 ADR 一致 |
| 测试与构建 | 锁定工具链，受影响包/测试/bench 调用方；G1 与整合时 workspace/all-targets；共享 crate 和产品 wasm 检查 |
| 实际运行 | macOS Vector Lab + Cell Editor；Web 启动、首帧及操作；不能仅交编译成功 |
| 视觉 | 固定样本、倍率、DPR、主题、前后截图；分别标注真实设备与模拟环境 |
| 性能 | 冷准备、热命中、mesh/上传字节、峰值和清理后占用；提交计数不冒充 GPU 耗时 |

EUI 构建前按[验证入口](validation-matrix.md)检查 LFS；使用 `--locked`。真实跨屏和
Windows 窗口仍是独立验收项。之前连续 CDP 模拟的通知异常已有独立 HTML 复现，
不能当作已确认的 Cell DPR 缺陷安排补丁，参见[当前证据](icon-resource-management-followup.md)。

## 8. 暂不并入本批的工作

| 后续事项 | 进入条件 |
| --- | --- |
| 项目浏览器剩余 Prefab/Code/Model 等字符图标 | 有明确语义和已评审设计后，沿现有清单流程入包；可独立小批进行 |
| 任意复杂 SVG 的 Auto 光栅降级、画布大图与纹理回收 | 矢量闭环完成，明确独立像素预算、缩放重采样与 GPU 生命周期；不能借用图标 CPU LRU 冒充回收 |
| SVG 编辑、点击内部 path、文本排版、滤镜/遮罩/混合 | 出现明确画布编辑场景后单独增加能力 profile 和验证 |
| 3D 场景/模型/材质/贴图/骨骼动画中间格式与 glTF/GLB 导入 | 本阶段验收后，复核三维提案，先做静态资源→Prefab/Scene 的最小闭环 |

G1 是源码/API 迁移，G2 是显示行为改进，两者独立提交。首次接入使用临时样本和现有
表现映射，不写入新的项目格式，因此回退不会使项目文件变成旧版本无法读取的格式。
已有测试、实际运行、视觉和性能的失败必须按层记录；本文件的完成不代表这些门禁已通过。

源码位置更新：上述旧 math SVG/UI Mesh 入口已在 G1 迁至 cell_graphics；历史结论仍对应文首基线。
