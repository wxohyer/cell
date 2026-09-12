# Gaussian Splatting 与 Mesh 共场景渲染研究

本演练研究一条可接入 Cell 既有渲染器的路径：从真实 Gaussian 模型数据解码中心、
各向异性尺度、旋转和颜色，在同一相机下投影为屏幕椭圆，与不透明 Mesh 共用深度和
线性颜色目标。Gaussian 资源格式与绘制器暂留在 Arena；正式 render 只提供通用的
线性合成回调，不反向依赖本项目。

基线为 `88e6c18755c2906097919859cf5b216913053cc2`，分支
`codex/gaussian-splatting-arena`。以下实现说明依据本次源代码；GPU、桌面与浏览器的
实际结论必须由运行证据补齐，不能从这些说明推出验收通过。

## 参考与选择

用户提供的 [Materials 页面](https://niujinshuchong.github.io/mip-splatting-demo/materials.html)
使用 Three.js 和改造后的 GaussianSplats3D，实际请求作者 Hugging Face 数据库中的
`materials.ksplat`。它不是一个实时计算材质参数的 Mesh 示例；颜色已由重建过程得到。
网页相机以 Z 为上方向，从 `[0, -4, 2]` 看向原点。

选择先使用兼容的椭圆光栅化方案，原因是它能复用 Cell 的 wgpu 设备、Mesh 相机、深度、
HDR 目标及 EUI 外部图像出口。训练、CUDA 可微渲染、场景作者格式、流式 LOD 与完整
透明体积积分均不在此轮原型内。

一手资料：

- [Mip-Splatting 论文](https://arxiv.org/html/2311.16493v1)：3D smoothing 与 2D Mip filter 的定义。
- [官方训练与 fused PLY 输出](https://github.com/autonomousvision/mip-splatting/blob/main/scene/gaussian_model.py)：尺度和 opacity 的融合。
- [参考网页的实际解码器、shader 与排序器](https://niujinshuchong.github.io/mip-splatting-demo/lib/gaussian-splats-3d.module.js)：旧 KSplat 布局与网页运行行为。
- [GaussianSplats3D 上游](https://github.com/mkkellogg/GaussianSplats3D)：独立 viewer、Mesh 接入及透明排序限制；当前上游 API 不等同于参考页面中的旧版构建。
- [固定模型修订的文件元数据](https://huggingface.co/api/datasets/ZehaoYu/mip-splatting/tree/3b392c0e54fc4c30290697fde6268caa7964d4e8)：文件大小、LFS SHA256 与出处。

## 模型来源与复现

下载清单位于 [sources.json](../assets/sources.json)，固定作者数据修订
`3b392c0e54fc4c30290697fde6268caa7964d4e8`，不跟随 `main` 自动变化。
默认只下载 Materials 和 Ficus，合计 9,642,344 字节。

| 模型 | 字节数 | 用途 |
| --- | ---: | --- |
| Materials KSplat | 5,387,524 | 与用户提供的页面相同，作为主展示 |
| Ficus KSplat | 4,254,820 | 独立植株，观察细结构、轮廓和 Mesh 遮挡 |
| Chair KSplat | 3,731,560 | 可选的独立物体 |
| Bonsai KSplat | 30,153,112 | 可选真实室内重建，包含背景，不是已裁出的盆景 |
| Materials PLY | 50,876,747 | 相关导出，保留 SH3；不由默认下载器拉取 |

在仓库根目录运行：

```bash
python3 arena/gaussian_splatting/scripts/fetch_models.py
python3 arena/gaussian_splatting/scripts/fetch_models.py materials
python3 arena/gaussian_splatting/scripts/fetch_models.py chair bonsai
python3 arena/gaussian_splatting/scripts/fetch_models.py all
```

文件写到 `assets/downloaded/`。脚本只使用 Python 标准库，先在同目录临时文件中完整下载、
校验精确字节数和 SHA256，再原子发布。已有正确文件直接跳过；不匹配的用户文件默认保留并
报告失败。只有显式 `--force` 才替换不匹配的普通文件，符号链接仍拒绝。默认发布使用原子
无覆盖链接，防止网络等待期间另一个进程创建的文件被覆盖；强制替换使用原子 replace。
失败删除本次临时文件，不删除既有模型。

每次调用选中的声明总量最多 100,000,000 字节；每文件流量也按清单大小截断。
默认每模型时间预算 180 秒，读块间检查期限，单次 socket 等待最多 30 秒。
`--timeout` 可调整读块间期限；这不是精确到毫秒的网络取消保证。
脚本不自动降级到未校验文件或其它模型地址。

2026-09-12 核查时，作者数据仓库是公开、无需访问申请的仓库，但 README 和数据元信息
没有明确模型许可。网页的 CC BY-SA、viewer 的 MIT、训练代码的许可不能作为这些模型的
再分发授权。因此下载模型只作用户授权的本地技术验证，不随 Git 提交或作为产品资源发布；
清单、下载脚本和本项目独立实现可以单独审阅。正式分发前需要补齐模型的许可来源。

### 旧 KSplat 的明确边界

参考文件为 legacy KSplat 0.0，不能据扩展名把最新版 KSplat 的分段布局直接套用。
本次实读 Materials 头部如下，数字均为 little endian：

| 字节偏移 | 类型 | 含义 | Materials 值 |
| --- | --- | --- | ---: |
| 0、1 | u8 | 主、次版本 | 0、0 |
| 2 | u8 | extraK | 0 |
| 3 | u8 | 压缩级别 | 1 |
| 4 | u32 | 存储条数 N | 224,000 |
| 8 | u32 | 每桶条数 | 256 |
| 12 | u32 | 桶数 | 875 |
| 16 | f32 | 桶边长 | 5.0 |
| 20 | u32 | 每桶中心字节数 | 12 |
| 24 | u32 | 坐标量化范围 r | 32,767 |

1024 字节头部后依次为 SoA 数组：中心 `u16[3N]`、尺度 `f16[3N]`、颜色
`u8[4N]`、旋转 `f16[4N]`，最后为桶中心 `f32[3 × bucketCount]`。
旋转原始顺序是 `w,x,y,z`；内部接口转换成归一化 `x,y,z,w`。

```text
bucket = floor(point_index / bucket_size)
center = (encoded_u16 - r) * (block_size / 2 / r) + bucket_center
scale = decoded_f16
opacity = alpha_u8 / 255
```

Level0 仍是上述 SoA 顺序，但中心、尺度、旋转用 f32，合计每条 44 字节；没有末尾桶数据，
桶相关头字段可以为零。Level1 每条 24 字节。压缩数据的 scale 和 opacity 已激活，
不再执行 `exp`、sigmoid。先跳过 alpha=0 的条目，再校验有效数据的尺度、旋转与有限值，
因为合法 padding 可有零尺度。

实测 Materials KSplat 存储 224,000 条，其中 alpha=0 为 284 条，有效 223,716 条。
同库 `materials.ply` 的头部是 205,142 个 vertex；这是不同导出，不能把两文件计数差
解释为 padding，也不能据此宣称逐 Gaussian 一致。模型发布者没有提供两份导出的映射。

PLY 的基础字段是 xyz、`f_dc_0..2`、opacity、`scale_0..2`、`rot_0..3`。
标准 3DGS PLY 用 log-scale、logit-opacity；SH0 色为
`clamp(0.5 + 0.28209479177387814 × f_dc)`。Materials PLY 另有 `f_rest_0..44`，
而旧 KSplat 仅保留 RGB。参考网页的 PLY loader 本身也只显示 SH0。
缺少 `filter_3D` 字段与官方 fused PLY 的结构一致，但单凭字段缺失不能证明具体训练配置。

## 投影、椭圆与颜色

每个 Gaussian 使用中心 μ、归一化旋转 R、三个正尺度 s、颜色和 opacity。
世界协方差是 `Σ = R diag(s²) Rᵀ`，对模型线性变换 A 使用 `AΣAᵀ`。
协方差的六个独立元素足够表达方向和各向异性，不使用固定像素大小的圆点替代。

透视相机可在相机空间计算 `C = J Σ_view Jᵀ`。本实现直接微分 Cell 的齐次投影矩阵，
避免引入第二套相机约定，并自然覆盖正交视图。设 `h = M × [μ - origin, 1]`，
`m_x`、`m_y`、`m_w` 是 M 的对应三元素行向量，W/H 为物理像素尺寸：

```text
Jx = (m_x * h.w - m_w * h.x) / h.w² * W/2
Jy = (m_y * h.w - m_w * h.y) / h.w² * H/2
Cxx = Jx · Σ · Jx
Cxy = Jx · Σ · Jy
Cyy = Jy · Σ · Jy
```

对称 2×2 协方差求特征值和正交基后展开一个 instanced quad。片元按椭圆坐标计算
`alpha = opacity × exp(-0.5 × radius²)`，在 3σ 半径外与 alpha 小于 1/255 时裁弃。
退化和非有限输入必须先拒绝，shader 对特征值做有限的数值保护。
实现入口为 [splat.rs](../src/splat.rs) 与 [splat.wgsl](../src/splat.wgsl)。

下载模型没有显式颜色空间元信息。本原型按参考数据的显示色处理 RGB，解码为线性值后，
输出线性预乘 RGBA：`(linear_rgb × alpha, alpha)`。这是一项明确的接入假设，不能代表
所有训练管线都输出相同的辐射度单位；正式资源合同需携带颜色空间与曝光约定。

### 2D Mip 补偿与完整 Mip-Splatting 的区别

普通 3DGS 的屏幕 dilation 将协方差对角线增加常数，但不补偿 Gaussian 的积分能量。
本原型的对照档案为 `C + 0.3I`、不补偿 opacity。
Mip 档案按参考 shader 用 `C′ = C + 0.1I`，再令
`opacity′ = opacity × sqrt(det(C) / det(C′))`。它主要减轻缩远时的小点膨胀与锯齿。
因此此开关比较的是两套屏幕过滤档案，不能标成“完全无过滤 / 完整论文”。

论文还有依赖训练相机采样率的 3D smoothing。官方实现可把它融合为
`s′ = sqrt(s² + filter_3D²)`，并按三维行列式比修正 opacity 后再写出 fused PLY。
运行时没有训练相机，也不重新估计这些参数。普通模型仅开启屏幕补偿不能补回训练时
缺失的频率约束；演示应称为“2D Mip 补偿”，不宣称复现 Mip-Splatting 训练。

## 与 Mesh 共用渲染路径

本轮新增的正式窄入口是
[encode_with_linear_overlay](../../../render/docs/static-scene-preview.md#宿主线性渲染扩展)。
Arena 在调用前准备 Gaussian 的 GPU 资源、视图参数与排序；回调只编码已准备的数据，
不查询来源文件、ProjectSession 或模型 URL。

```text
同一个 StaticCamera / Device / encoder
  → Mesh 和环境绘制，opaque/mask 写入 Depth32Float
  → Gaussian overlay：已有 Rgba16Float 颜色 + 只读深度 attachment
  → 共用显示变换、曝光和可选色调映射
  → Rgba8UnormSrgb 外部图像
  → EUI 画布合成
```

Gaussian 管线用 `LessEqual` 深度比较、关闭深度写入、预乘 alpha 混合。
不透明 Mesh 在前时遮住 Gaussian；Mesh 在后时 Gaussian 颜色混合到 Mesh 上。
此路径避免在已经显示编码的纹理上再次与线性 Mesh 颜色混合，也避免两次曝光。
这里的只读深度 attachment 只允许深度测试，不意味着可在 shader 中采样深度纹理。

Gaussian 数据目前为每点 64 字节 GPU 结构，加每点 4 字节排序索引。
Materials 的这两项逻辑驻留合计 `223716 × 68 = 15,212,688` 字节；它不含 CPU 模型、
HDR/depth 目标、uniform、Mesh、在途旧缓冲、驱动 staging 或峰值内存。
方向变化时用 CPU 稳定计数排序，把中心深度映射到 65,536 桶并从远到近绘制。
仅相机平移或焦距改变不会改变静态中心的深度顺序，因此复用排序索引。

每次准备使用独立、不可变的 uniform 与排序 buffer 引用；同一 encoder 先后编码两个
视图时，后一个相机不能覆盖前一个已准备视图。这里只保证按准备资源编码，不承诺零分配。
源模型 Z-up 到 Cell Y-up 的旋转、居中和统一缩放只存在于演练显示投影中，
不重写下载资产，也不创建项目作者状态。

### 近似范围

| 情况 | 本轮范围与限制 |
| --- | --- |
| 不透明、Alpha Mask Mesh | 共用深度测试；可验证前后遮挡 |
| Mesh 穿过一个大 Gaussian | 整个 quad 使用中心深度；与体积沿光线积分不同，交界可硬切或漏色 |
| Gaussian 之间交叠 | 中心深度、16 bit 桶排序，非逐像素精确透明排序；近似同深度保留输入顺序 |
| Blend Mesh | 现有 Mesh pass 已绘制 Blend 后才调用 overlay；未把 Mesh 三角形和 splat 放入共同透明顺序，不保证穿插正确 |
| 多个 Gaussian 物体 | 若分别排序并作为整物体绘制，交叉时可错序；正式实例化需共同排序或明确分层规则 |
| SH3 / 视角相关高光 | KSplat 已丢失高阶 SH；当前显示静态 RGB，不宣称保留反射随视角变化 |
| 动态光照 / 阴影 / 反射 | Gaussian 色包含训练场景外观；本轮没有法线、BRDF、互投影、IBL 或与 Mesh 的反射互作用 |
| 透明体积 | alpha splatting 是显示近似，未实现带 Mesh 截止面的连续透射率积分 |
| 极端近景与大椭球 | Jacobian 为局部线性近似；屏幕投影与中心近裁剪都可能失真，需另测预算与裁剪策略 |

## 验证记录与测量口径

以下是验收入口和应记录内容，不是执行结果。主代理应在项目交付记录中补上实际命令、
后端、截图和数值，再由本项目 README 链接；GPU、GUI 与 Web 状态分别记账。

| 层次 | 证据入口 / 场景 | 必须记录 |
| --- | --- | --- |
| 下载与解码 | [下载脚本](../scripts/fetch_models.py)、[数据解码](../src/data.rs) | SHA256、源字节数、有效/过滤点数、格式错误与预算拒绝 |
| 数学与排序 | [covariance / depth_order](../src/splat.rs) | 旋转各向异性、前后逆序、同深度稳定、相机方向改变 |
| 共用线性合成 | [render GPU 回归](../../../render/tests/linear_overlay_gpu.rs) | 真实像素、前后 Mesh 遮挡、线性混色、多视图编码顺序与错误前置 |
| Gaussian 光栅化 | [Arena GPU 回归](../tests/splat_gpu.rs) | 椭圆方向、alpha 能量、排序与 Mesh 深度的可区分像素 |
| 桌面视觉 | Materials、Ficus；Mesh / Gaussian 独立开关；遮挡板前、中、后 | 原图、相机方向/距离、物理分辨率、模型标签、肉眼缺陷 |
| Web | 同数据与同相机 | wasm 编译和浏览器实际 WebGPU 运行分别记录；不由 Native 结果外推 |
| 性能 | 静止、平移、连续旋转、缩放 | 点数、CPU 排序 ms、索引上传字节、CPU 准备 p50/p95、GPU 时间、帧间隔与峰值内存 |

界面显示的 sort ms 是最近一次 CPU 排序耗时，Mesh draw count 是编码计数；二者都不是
GPU 完成时间或稳定帧率。对比 0.1 补偿与 0.3 dilation 时保持模型、相机、分辨率、
颜色与曝光相同，建议至少记录近、中、远三个尺度。截屏相似不能单独证明排序、线性混色
或多视图 buffer 生命周期正确，须结合有区分度的像素回归。

## 正式提升的后续路线

1. 固定本轮可复现的 Native / Web 证据，量出解码、排序、上传、绘制和峰值内存；
   先定位主瓶颈，再选择 worker、GPU radix sort、压缩或 LOD，避免同时引入多条新管线。
2. 在 `cell_3d` 定义规范 Gaussian 描述、颜色/SH、资源预算、完整 AssetId/Revision
   与版本兼容；来源 PLY/KSplat 转换保留在 `three_d_tools`，render 只消费冻结快照。
   在迁移前给出来源到规范数据的映射和失真边界，不直接把 legacy KSplat 定为作者格式。
3. 将得到验证的 Gaussian GPU 准备、全场景实例排序和统计提升到 render，保留通用
   overlay 作为窄组合能力；正式模块不依赖 Arena。补多实例、非均匀变换和多视图回归。
4. Scene 接入经 Domain Adapter 与 ProjectSession Command。GUI、Agent、CLI 共享
   导入/实例化能力；连续变换使用 Draft，确认一次事务，取消不改作品历史，并测冲突和保存重开。
   具体边界遵守[输入与作品权威契约](../../../docs/architecture/editor-interaction-command-contract.md)。
5. 单独立项透明 Mesh / Gaussian 相交方案，比较共同分片排序、透明层、OIT 与沿光线
   积分的误差和成本；SH3、光照响应与阴影也各自给出数据前提和验收，不用现有不透明遮挡结论代替。

上述为后续候选路线，尚未表示已批准正式资源格式迁移或已完成编辑器接入。
