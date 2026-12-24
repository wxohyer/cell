# 已证明 HDR Texture 到共享线性环境

`three_d::environment_texture` 在 feature-off 构建也可用，是唯一的规范 half→RGB32 解码核心。
它借用
`cell_3d::asset::VerifiedTextureMips`，只读取 base mip 的规范 LE RGBA16F，生成现有
共享 `RadianceImage {width,height,pixels}` 的 row-major `Vec<[f32;3]>`；不读取 Project／文件，不改变源字节，
也不创建第二份环境存储、作者会话或 GPU 布局。

## 输入与数值

Trace 原 `pathtrace::environment_texture` API 保留为薄 wrapper，移动同一 RGB Vec 到
TraceEnvironment。`estimate_environment_texture(proof, params, residency)` 在扫描／分配前检查格式、
尺寸、字节数、参数和峰值。`environment_from_texture` 另接受 Host 已准入峰值和取消闭包。
任意 Vec 或 DecodedTextureMip 不能代替 sealed proof。proof证明规范解码；不证明权限、
资源身份或某张图片确实采用经纬映射。Host 明确选择环境角色。

Texture 当前仅有 `TopLeft` origin，规范 decoder 保证这个行序；桥把它解释为现有
equirectangular 环境的顶行 +Y，不旋转／翻转像素。其余 mip 不消费但仍计驻留预算。
RGB 保留线性辐射，包括 >1、次正规数、最大有限 half65504 和负零；实际负 RGB 拒绝，
不夹为0。所有 alpha 必须有限，但不参与环境照明；环境没有透明背景语义。
不进行曝光、色调映射、sRGB 编码或材质贴图转换。

强度与现有 prepare 一致：有限且0..1e6；rotation 为有限弧度，不额外限幅。
强度／旋转保存在 TraceEnvironment，不预乘进 radiance。RGBA8 显式 Unsupported，
不得猜测其色彩空间后冒充 HDR。有限性已有解码证明，桥仍防御性检查。

## 内存与取消

估算包含 `proof.retained_bytes()` 的全部 mip **实际 payload capacity 和直接元数据**，
再加 output12N 和 `size_of::<TraceEnvironment>()`（含 Vec 头）以及调用方声明的
`EnvironmentTextureResidency::additional_host_bytes`。后者补齐 source blocks、descriptor／
maps／字符串、Arc control headers 和其它同时驻留的 Host 分配；也可由 Host 独立准入，
应避免遗漏或重复记账。该声明不是权限凭证，不能据此声称 allocator／RSS 全局硬上限。

总峰值直接复用 prepare 的512MiB上限；texel 数直接复用8Mi上限，并为现有16641项
BSDF表预留。后续材质 texels 和环境 CDF scratch 仍由完整 prepare 另行估算／准入，
桥的准入不能替代后续场景准备准入。没有放宽任何旧预算。

先完成可取消 radiance 检查，再 `try_reserve_exact` 一次 output；实际容量若大于请求，
立刻按实际容量复核已准入峰值，失败释放候选而不返回环境。Allocator实际分配粒度无法
在 reserve前知道，元数据／allocator／固定栈成本须区分，不声称 RSS 硬限制。
两遍扫描均每1024像素检查取消，分配前后及最终返回前也检查；分配器本身不是硬实时可取消。
没有完整 RGB32 暂存或输出之外的全量数组。

## 验证与未接入

专项 CPU／浏览器及显式 GPU 测试（`../tests/pathtrace_environment_texture.rs`） 对照独立f64
半浮点数值、全部非负有限 half、所有有限 alpha、负零、负 RGB、预算、取消和真实 Texture
解码后进入现有 prepare 的输入摘要。ignored native GPU 用相同 seed／参数对照原始 f32
环境的 Raw／guides／samples；是表示桥的配对等价验证，不是独立光照正确性 oracle。

正式环境 AssetRef、授权 Loader、配方身份与 GUI 绑定尚未接入。浏览器纯CPU测试／wasm
编译不证明 WebGPU 环境采样；Native Metal结果也不能外推其它后端。

## feature-off Raster 的窄消费入口

共享模块公开 `estimate_radiance_image` / `radiance_image_from_texture` 以及
`estimate_raster_environment_texture` / `prepare_environment_from_texture`。后者在同一个
worker 生命周期内解码一次 RGB Vec，然后借它调用原 `PreparedEnvironment::prepare`，
保留原64px／7级radiance、16px diffuse、64样本预滤波和GPU内容表示。返回仅保留原packed结果，
临时RGB Vec释放，没有第二份环境算法或长期RGB32存储。

| 合同 | Trace wrapper | Raster 新 sealed 入口 |
|---|---|---|
| 辐射值 | 全部非负有限half，含65504 | 原预滤波范围≤60000；更大值Unsupported，原源不夹取 |
| 输入上限 | 直接prepare8Mi texels，扣现有BSDF表 | EnvironmentPrepareLimits原8192单边／4194304像素／48MiB RGB |
| 管理峰值上限 | 直接prepare512MiB | 收紧后的max_source_bytes＋原PreparedEnvironment.managed_peak_bytes |
| 输出头 | 保留原TraceEnvironment头估算 | RadianceImage头＋原packed preparation管理峰值 |

Raster 对调用方 limits 和原默认值逐项取min，不能借开启pathtrace放大上限。
转换阶段的 proof全部mip实际驻留＋additionalHost＋**一份**12N RGB Vec及其头，整体限制在
max_source_bytes；预滤波阶段再加原固定packed preparation峰值（含旧Arc头保守项）。
不会再把 source12N 加第二次，也不按实际需求计算一个更大的新额度。
因此附加proof/Host重叠可使新Texture桥比原借用f32入口更早拒绝，属于明确限制；原f32入口未改。
实际 RGB／packed capacities再次资格校验，失败无返回候选。Host其他独立owner仍需真实声明／准入，
这些布局上限不是allocator或RSS硬限。

强度／旋转不进入 prepared 源，不参与预滤波。Host继续使用同一个PreparedEnvironment，
通过原 `StudioEnvironment` 视图参数更新它们；不会为factor变化重做卷积。
原Raster强度0..16与Trace强度0..1e6依旧不同，Host必须按实际消费者校验。

新feature-off CPU／窄Metal回归（`../tests/environment_texture.rs`）覆盖共享解码、角色拒绝、
准入／取消、同原f32 PreparedEnvironment摘要，以及实际生产sky管线的相同像素和
更新factor/rotation零环境上传。只验证环境背景消费，不宣称PBR IBL或App／Recipe R3已闭环。
Trace原专项测试（`../tests/pathtrace_environment_texture.rs`）继续核对API/header与全部half数值。

粗糙 PBR 清漆的额外能量/联合归一化表由 prepare 根据实际材质资格单独计入预算；
环境导入阶段的基础表预留不代替最终场景准备的完整预算校验。
