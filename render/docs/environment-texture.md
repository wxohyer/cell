# 已证明 HDR Texture 到光追环境

`pathtrace::environment_texture` 是开启 `pathtrace` 时可用的纯 CPU 桥。它借用
`cell_3d::asset::VerifiedTextureMips`，只读取 base mip 的规范 LE RGBA16F，生成现有
`TraceEnvironment` 的 row-major `Vec<[f32;3]>`；不读取 Project／文件，不改变源字节，
也不创建第二份环境存储、作者会话或 GPU 布局。

## 输入与数值

`estimate_environment_texture(proof, params, residency)` 在扫描／分配前检查格式、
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

专项 [CPU／浏览器及显式 GPU 测试](../tests/pathtrace_environment_texture.rs) 对照独立f64
半浮点数值、全部非负有限 half、所有有限 alpha、负零、负 RGB、预算、取消和真实 Texture
解码后进入现有 prepare 的输入摘要。ignored native GPU 用相同 seed／参数对照原始 f32
环境的 Raw／guides／samples；是表示桥的配对等价验证，不是独立光照正确性 oracle。

正式环境 AssetRef、授权 Loader、配方身份与 GUI 绑定尚未接入。浏览器纯CPU测试／wasm
编译不证明 WebGPU 环境采样；Native Metal结果也不能外推其它后端。
