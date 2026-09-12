# Blueprint 画布平移性能优化

## 范围与验收口径

基线源码：`88e6c18`。对象是正式 `cell_editor` 的 Blueprint 编辑区，覆盖鼠标拖动画布、
触控板平移及惯性续帧；不改 UI/Scene 领域模型、作者文件、Project Command 或 Undo 语义。
此前 `0604085` 只缓存单节点移动时的静态部分，未覆盖画布平移。

固定 200 节点、有真实连线的蓝图，使用同一工作台尺寸、同一硬件和相同优化构建 profile，
比较优化前后结果。分别测试全部节点取景与 1:1 局部视图；至少预热 120 帧、记录 300 帧。

- 主目标：平移动作处理到渲染提交的 CPU 时间 P95/P99 ≤ 10 ms，报告最大值及超预算比例。
- 同时报告从输入处理到 GPU 工作完成的耗时，目标 P95/P99 ≤ 10 ms；这包含驱动等待，
  不冒充 GPU timestamp，也不等同于屏幕 input-to-photon 延迟或 vsync 周期。
- 稳态平移不得重新布局节点/控件、重新计算文字排版或采样不变的 Bezier 连线。
- 冷启动、首次构建缓存、缩放或修改后的缓存重建单独说明，不混入稳定帧而掩盖开销。
- 平移前后作者快照、Project/Document Revision 与 History 完全一致。

## 现状分析（源码证据）

| 阶段 | 现状 | 影响 |
| --- | --- | --- |
| 输入 | `blueprint_surface::View` 修改 pan，并 `request_paint` | 视图变化，不需要作者提交 |
| EUI invalidation | View 没有覆写 `Widget::invalidation`，默认 dirty=Layout | 平移引发工作台重新布局与 Widget 索引更新 |
| 画布绘制 | `render` 仅为 Node Draft 调用 `draw_cached_node_move` | 单纯平移每帧重新绘制所有可见节点与连线 |
| 连线查找 | 每条连接通过 `BlueprintEditor::node` 线性查两个端点 | 端点查找 O(E×N) |
| Pin 外观 | `BlueprintPaint::draw_node` 对每个 Pin 扫描 connections | 连接状态查询 O(P×E) |
| 文字和几何 | 每次 draw_node 执行标签、标题、属性布局和形状构建 | 字体内部即使有缓存，仍产生重复绘制/拷贝 |
| GPU 上传 | 每帧 compile_ui_mesh、颜色转换、变化 buffer 上传 | CPU缓存重放也仍可能上传全部移动顶点 |
| 缓存边界 | 既有拖动缓存带固定origin和viewport | 不能直接用于平移，边缘进入的新对象会缺失 |

测量测试另提供 EUI layout/interaction/mesh、应用 process、GPU 上传/编码/提交/等待及 mesh
规模的分布，以实际数据决定各项收益；上述为源码根因，不预填性能数字。

## 实施方案

### 第一阶段：分离布局与绘制并缓存画布内容

1. Canvas 的视图平移采用 Paint invalidation，布局/结构改变仍显式 request_layout。
2. 在同一缩放比例下缓存作者坐标对应的完整或有明确边界的画布绘制网格；缓存键使用
   文档身份/版本、选择、缩放、字体与图片 atlas、图标状态。平移量不进入缓存键。
3. 平移只调整缓存网格的显示变换及最终视口裁剪；全图缓存或预留范围必须保证新进入
   视口的节点/连线可见。边界与零位移同样应用裁剪，不能覆盖工具栏或其它编辑器。
4. 连接拓扑建立一次 NodeId 索引及 Pin 连接状态集，避免重建缓存时的平方级查找。
5. 节点移动、拖连、融合动画、行内编辑等动态反馈继续走已有实时路径，保持前后绘制
   顺序与释放时一次 Command。文档/atlas 失效后必须重建，不能显示过期正文。

### 第二阶段：消除重复 GPU 上传

基线实测发现 `render::linear_gpu_color` 在每个顶点上调用三次 sRGB 幂函数，全图
上传前的 CPU 处理 P95 达到 17.39 ms。因此先采用更窄的优化：用原函数初始化 256 项
通道查表，所有几何和文字颜色使用同一表；256 个字节值逐位验证与原浮点结果一致。
这不减少颜色精度，不改变 Shader 或绘制顺序。

第一阶段实测 CPU 网格重放的 P95 仍为 17–19 ms，而且 1:1 局部视图因为搬运完整网格
出现回退。因此实施保留式 GPU 绘制层：不变网格只上传一次，平移仅更新 32 字节视图
uniform。复用该文档已有的网格背景 render target，先画背景，再画缓存内容，由 Workbench
按原层级合成；动态覆盖保持原 CPU 路径。没有增加一张中间截图或每帧拷贝纹理。

缓存上限为 1024 节点、4096 条连接、64 MiB 源网格；超预算回退原绘制路径，并记住拒绝
结果，避免每次平移重新尝试。目标纹理受视口与 DPR 限制。设备、格式、atlas 映射变化
按各自范围失效，GPU 失败会清理旧外部图片并重新请求绘制。

### 第三阶段：清理实际工作台布局传播

完整应用采样发现仅修复 Canvas invalidation 仍会每帧布局：Hierarchy、节点库及 Project
Browser 的组合控件未清理其子控件状态。补齐递归 `mark_clean`，节点库把绘制变化与拖放
几何 generation 分开。Project Browser 的行内重命名在滚动改变位置时仍显式请求布局。

Data Pin 的常规圆形使用现有圆角矩形 Shader 的解析圆形表示，保留中心、半径、颜色、
描边和命中范围，减少原来的圆周三角形。融合反馈继续采用原路径。

## 正确性与回归

- 零位移/平移/返回原位与未缓存路径的真实GPU像素对照；离屏节点进入可见区。
- 选择/属性/增加删除/连线/Undo/Redo/重开/分屏切换/atlas更新后缓存失效。
- 节点Draft移动、连线反馈、取消、发布后旧覆盖清理和文字输入行为保持原合同。
- 性能harness通过正式Input和ProjectSession构造完整应用，保留原始逐帧JSON。
- 阈值门禁可明确启用；普通无GPU CI不把忽略的性能测试当作性能通过。

实施结果、测试分布、失败采样与验收限制见[测试报告](blueprint-pan-performance-report.md)。
原始逐帧记录与原版测试补丁保存在 [evidence/blueprint-pan](evidence/blueprint-pan/README.md)。
