# 编辑器地面网格过滤与尺度交接

本页记录 Scene 参考网格的实现合同与质量回归。网格由 render 的程序化 fullscreen Shader
生成，使用 StaticCamera、StaticEnvironment 和可选的视口调色板；不生成作品实体或修改 Project / Document。
输入、Command 和作者事务仍遵守[统一 Editor 边界](../../docs/architecture/editor-interaction-command-contract.md)。

## 参考与取舍

2026-09-10 核对的一手资料：

| 参考 | 借鉴内容 | 本实现的取舍 |
| --- | --- | --- |
| Ben Golus：[Pristine Grid](https://bgolus.medium.com/the-best-darn-grid-shader-yet-727f9278b9d8)、[固定 Shader 版本](https://gist.github.com/bgolus/d49651f52b1dcf82f70421ba922ed064/13ef3e78fd19721f5af9286aa6308ebf2a97d092) | 连续坐标导数、亚像素能量、宽足迹抑制、两方向覆盖合成 | 独立推导方形像素对线条的解析面积覆盖，避免仅以 smoothstep 近似细线 |
| Ben Golus：[Infinite Grid 固定版本](https://gist.github.com/bgolus/455a3666188f12cf13189839480e7120/06c2d8624aed9b42de5a18b93fe78f253b3b5dcc) | 连续对数 LOD、三档交接；切档前求导 | 三个固定世界格距上交叉混合相邻两套细/主线样式，保持密度渐隐区的端点一致 |
| Blender：[v2.83.20](https://raw.githubusercontent.com/blender/blender/v2.83.20/source/blender/draw/engines/overlay/shaders/grid_frag.glsl)、[v3.6.0](https://raw.githubusercontent.com/blender/blender/v3.6.0/source/blender/draw/engines/overlay/shaders/overlay_grid_frag.glsl) | 分级、屏幕密度、独立坐标轴与深度遮挡 | 保留 Cell 的颜色、Y-up 和 WebGPU 0–1 深度；不移植历史深度偏置常数 |
| Rust [bevy_infinite_grid](https://github.com/fslabs/bevy_infinite_grid)、[grid.wgsl](https://github.com/fslabs/bevy_infinite_grid/blob/main/src/grid.wgsl)、[render.rs](https://github.com/fslabs/bevy_infinite_grid/blob/main/src/render.rs) | 每视图 uniform、程序化平面、深度测试但不写深度、轴与网格分开 | 继续使用 Cell 已有 renderer、encoder 和授权快照；不引入 Bevy 依赖 |

以上是算法与工程结构参考，不是整段第三方源码移植。Golus Gist 未声明为 MIT；Blender 为 GPL，
bevy_infinite_grid 为 MIT/Apache-2.0 双许可。本实现的像素面积积分和接口代码独立编写。

## 稳定平面坐标

从 view_projection 取参考平面上两条基向量及平面原点，构成将 `(u, v, 1)` 映射到
`(clip.x, clip.y, clip.w)` 的 3×3 单应矩阵。CPU 在 f64 中求其伴随矩阵并归一化，上传三行 vec4；
片元直接进行齐次除法得到相机相对平面坐标。

这使网格位置不依赖两个接近的深度反投影点相减，减少 near/far 比例和掠射角造成的坐标噪声。
透视、正交、平面两侧和非零法向原点共用同一公式。平面精确侧对视线时无投影面积，仅禁用网格，
仍可画天空。片元使用同一 view_projection 输出 0–1 深度，保留既有模型遮挡和 encoder 顺序。

CPU 为 10^-7 到 10^14 的 22 个固定格距分别准备相机原点周期相位；片元只读取选中的三档。
小于一米的十进制细分先约减到小数米，再乘整数细分数，避免巨大原点对近似 0.01 等浮点除数
取模时放大舍入误差。Shader 不加回巨大世界坐标；真实坐标轴另用世界零点相对当前原点的距离。
同一世界档位从 B 转为 A 时读取同一条相位记录，不通过另一档的相位重新计算。

## 导数与解析抗锯齿

对连续平面坐标先求 dpdx / dpdy，再执行 fract、格距换算和任何片元丢弃。导数规则遵循
[WGSL 的一致控制流要求](https://www.w3.org/TR/WGSL/#derivative-builtin-functions)。

每组线有各自的梯度。物理 footprint 为 `sqrt(dx² + dy²)`；逻辑 footprint 在计算前分别将 dx、dy
乘以该方向的物理/逻辑像素比。两者分别负责实际像素覆盖与稳定的逻辑线宽，不能用平均 DPR
替代两个方向的比例。缩放计算用于避免平方溢出。

方形像素沿线法向的投影，是宽度为 `abs(dx)` 与 `abs(dy)` 的两个均匀分布之和。
其分布具有线性中段和二次尾部；轴对齐时退化为单个均匀分布。以该分布的累计函数 F，线条
覆盖率为：

```text
coverage(d, w) = F(w / 2 - d) - F(-w / 2 - d)
```

d 是到线的距离，w 是线宽。该区间概率直接包含低于一像素的能量，不需要先把细线画粗再任意
调亮。两组线以 `a + b - a*b` 合成，避免交点直接相加过亮。

当前细线、主线、坐标轴分别为 0.75、1.1、1.35 逻辑像素。线条变细本身不是质量改善的证据；
回归同时测相对能量波动、最低可见能量和可分辨线条的局部对比。

## 三档尺度交接

StaticEnvironment.spacing 表示以米计的**连续网格层级下限**，实际格距还取决于各线族当前位置的
屏幕 footprint。StaticEnvironment::editor 保留观察距离与逻辑高度得到的连续参考值，不再 ceil
后突然切十倍。远区在细档退出前选择更粗的相邻档，让原主线继续承担次级角色，避免只删除细线
产生空白分区。此设置属于临时渲染环境，不涉及作者格式迁移。

```text
wanted = clamp(max(spacing, logical_footprint * 18), 10^-7, 10^12)
lod = log10(wanted)
k = floor(lod)
A = 10^k, B = 10*A, C = 100*A
t = smoothstep(0, 1, fract(lod))
lower = max(A 的细线覆盖, B 的主线覆盖)
upper = max(B 的细线覆盖, C 的主线覆盖)
result = mix(lower, upper, t)
```

每组线独立选择三档；两方向可因投影压缩程度不同而显示不同细分，不能把显示档位用于作品吸附。
18 像素是 LOD 参考，不是每条次线恒定间距：A 约在 1.8–18 像素范围退出，B 同时接替次级角色。
同一 B 格距分别评估细线和主线宽度。跨档时，旧 B/C 与新 A/B 的宽度、
透明度和密度过滤完全对应。C 必须随 upper 淡入；始终保留一个满权重粗档，会在远处旧粗档
已经被密度淡出、新粗档仍清晰的位置突然跳亮。不能仅在近处验证尺度交界。

## 屏幕密度与独立坐标轴

每档、每组线分别按格距/footprint 求可分辨密度。逻辑间距在 3–8 像素之间渐隐；实际采样还受
物理间距 2–4 像素的保护。超宽足迹具有平均覆盖率后备；当前密度门槛优先在周期不可采样前淡到透明，避免远景蒙灰。
一组线过密不得连带删除另一组仍可分辨的线。

三档中的世界零线由独立坐标轴拥有；周期网格不会叠加其亮度。轴线有独立的线宽、颜色和 alpha，
不参与 LOD 或周期密度渐隐，仅遵守共享可见距离、视锥和模型遮挡。XZ 地面中 Z=0 是红色 X 轴、
X=0 是蓝色 Z 轴；XY/ZY 标准视图按同一规则显示对应轴。

颜色先转线性，再以预乘 alpha 合成。网格不是不透明地板；顺序继续为天空、Opaque/Mask、
不写深度的参考网格、既有 Blend、编辑器 Gizmo。相交透明模型的既有限制没有改变。

## 编辑器主题

[ViewportPalette](../src/three_d/viewport_palette.rs) 为每个视图提供显示空间的天空、地面、网格、
坐标轴、线框和轮廓颜色。通过 `StaticSceneView::set_viewport_palette` 切换。
传入 `None` 恢复渲染器原有配色。渲染器不读取应用主题，也不修改作品灯光或环境贴图。

天空、网格和线框在显示变换前绘制。编码时按当前曝光和显示曲线逆算辅助色。
亮背景上的深线在线性 HDR 中混合后会被色调映射冲淡，因此按地平线与地面分别估算
四分之一覆盖率处的混合权重，片元按视线方向插值，保留零覆盖与实线两个端点。
选中和悬停轮廓在显示变换后合成，直接使用线性化的主题色。

## 接入与预算

- 正式入口仍为 StaticSceneRenderer::encode_with_environment / encode_with_editor_overlay。
- 每视图环境 uniform 为 720 字节，含三行平面投影、22 条格距与相位记录以及 8 个颜色和样式向量。相机增加 16 字节线框色，轮廓参数含缩放与两种颜色共 48 字节。上传和目标预算按实际大小计算。
- 每线族三档在同一 fullscreen 网格 draw 内计算，不生成网格顶点或纹理，也不增加场景资源上传。
- 环境参数和视图范围仍在编码前校验；无效矩阵、非有限数和无效尺寸不污染已有目标。
- 相关源码：[environment.rs](../src/three_d/environment.rs)、[environment.wgsl](../src/three_d/environment.wgsl)。

## 质量回归与证据

源码基线 2a2db27 的旧 Shader 已在 Apple M4 / Metal 真实复现尺度跳变、亚像素能量波动和掠射断线。
独立回归位于 [editor_grid_quality_gpu.rs](../tests/editor_grid_quality_gpu.rs)，保留 Native 与浏览器入口。
默认严格执行全部质量断言；CELL_GRID_QUALITY_BASELINE=1 仅用于捕获待比较实现，并明确报告未通过的条件。

```bash
cargo test --locked -p render --test editor_grid_quality_gpu -- --nocapture
```

设置 CELL_GRID_QUALITY_OUTPUT 可保存原始 RGBA / PPM 和指标；相对目录以工作区根解析。
2026-09-10 验证产物在 `target/scene-grid-validation/2026-09-10/`：

| 指标 | 原始基线 | 最终实现 |
| --- | ---: | ---: |
| 三个十进制交界的 alpha MAE | 5.823/255 | 0 |
| DPR1 八档亚像素线条能量波动 | 51.67% | 1.64% |
| DPR1/2 逻辑积分差 | 0% | 0.20% |
| 30° / 45° 八档相位能量波动（Metal） | 本轮新增用例 | 0.044% / 1.159% |
| 四处掠射纵线对比 | 0 | 0.282–0.388 |
| 大原点相位像素差 | 0 | 0 |

额外审查发现的中间实现粗档交界跳亮，先以独立密度不足夹具复现最大 alpha 差 83/255，再修正为 0。
该 83/255 属于中间实现，不混作原始基线指标。原始失败、该次失败、最终通过分别保留日志和源码摘要。

用户实际观察又指出远处次级网格消失。针对上一版全局 LOD 新增回归，先复现再改为局部 LOD：

| 远区角色与交接 | 全局 LOD 版本 | 最终局部 LOD |
| --- | ---: | ---: |
| 非主线位置的次级线积分 | 0 | 0.20 |
| 主线积分 / 格间积分 | 0 / 0 | 0.553 / 0 |
| 真实透视远区横向次线积分 | 0.0026 | 0.2113 |
| 真实 footprint 跨档局部最大 alpha 差 | 空图，不能算通过 | 1/255，两侧各 41,340 可见像素 |

原生 Metal 与 Chrome 152 / BrowserWebGpu / Apple metal-3 的严格质量测试均通过，浏览器不是
软件回退。29 条指标中 28 条完全一致，30° 斜线相位波动为原生 0.044% / Web 0.059%，都远低于
5% 门槛，不宣称全平台逐像素相同。额外六组正/负大原点在 0.01、1、1000 米参考档位下均与
同相位较小原点逐字节一致。测试页唯一 404 是 favicon，测试资源没有失败。完整记录在
`browser-local/README.md`；这不等于 Windows/DX12、Linux/Vulkan 或所有浏览器均已验收。

最终捕获包含透视、掠射、顶/前/右正交、DPR、旋转线条、密集尺度交界与大原点，共 42 组图片。
静态图与相位扫描提供过滤证据；远区总变化量也会因有效线恢复而增加，不能单凭一个高频统计量
断言摩尔纹完全消失。

本轮完整 render 包检查 65 passed、2 ignored（无关的矢量 GPU 显式忽略项）；cell_editor 的 Desktop scene-demo
与 wasm32 Trunk release 构建通过。局部 LOD 的新原生验收窗口通过正式 Provider 创建独立
双模型示例，并检查 Workbench 中的实际网格画面；用户操作中的视角被保留。二进制摘要与观察记录在产物目录 native-local-lod/；
它与独立 Shader 图片、浏览器测试结果页分别记账。
