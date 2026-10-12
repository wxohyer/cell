# HDR Texture 来源转换

`import_hdr_texture` 将 Host 提供的不可变来源 bytes 转为一个规范
`ResourceImportDraft::Texture`。输出显式使用 `PixelFormat::Rgba16Float`、TopLeft、
单个基础 mip、每像素 8 字节 little-endian IEEE binary16。它复用 `BlobSink`、
`ImportLimits`、来源留存和 provenance，不读取本机路径、不分配 AssetId/Revision，
不创建 ProjectSession、GPU 资源或独立 Environment 格式。

Host 负责授权读取、稳定 `SourceIdentity`、相对来源名和暂存生命周期。文件名和文件
数组位置不是持久身份。后续 Project 准备阶段仍通过已有资源候选图分配正式目标。

## 显式转换档案

`cell.environment-hdr-rgba16f-v1` 定义为 **RGB as stored radiance / A discarded**：

- Radiance RGBE 或单层、非 deep 的 OpenEXR，输入 RGB 解释为线性 Rec.709/D65。
- 缺少 primaries/chromaticities 时依本档案解释并返回警告；显式非标准坐标拒绝。
  转换器不推断、转换色域，也不把文件内未知色彩语义称为已验证的 Rec.709。
- EXR 可含 A；本档案不推断 straight/premultiplied alpha、不执行 unpremultiply。
  存储的 RGB 作为环境辐射值读取，输出 A 固定为 1；只要来源含 A，就记录
  `environment_alpha` 损失并标为 Approximate。它不是通用 RGBA EXR 无损转换器。
- RGB 必须有限、数值非负且不大于 65504；负零保留。NaN、正负 Infinity、负 RGB
  和超范围数值拒绝。规范半浮点存储本身允许有符号有限值，这一非负限制属于环境来源档案。
- f32 到 binary16 固定 nearest-even，保留可表示 subnormal 与 signed zero；发生改变的
  RGB 分量数记录在 `quantized_components`，同时写入 `binary16_quantization` 损失。
  可表示值不降为 RGBA8；不 clamp、不应用 gamma、不进行 tone mapping。
- 不产生缩略、额外 mip、预滤波或环境引用；原来源按原 SHA-256 和完整 bytes 留存。

RGBE 仅接受 LF 行结束、`#?RADIANCE`、明确 `FORMAT=32-bit_rle_rgbe` 和 `-Y +X` 方向。
`EXPOSURE`、`COLORCORR`、`GAMMA`、`PIXASPECT` 出现时必须为单位值，重复的颜色档案字段
拒绝；不会把文件曝光校正与未校正像素混用。XYZE 需要独立档案，目前拒绝。

EXR 预检来自既有 Arena 环境解析的纯逻辑，在工具层增加布局与预算检查，未建立对
Arena/render 的依赖。当前接受 half/float、唯一未分层 RGB(A)、全分辨率通道、重合的
Data/Display Window、方形像素，以及单级 scanline/tile。压缩类型只接受 OpenEXR
0–7；DWA、HTJ2K、deep、multipart、mip/rip、UINT/子采样通道和隐式裁剪均拒绝。
重复属性、无效 chunkCount、越界/重复/重叠 offset、错误 block 坐标/长度在解码前拒绝。
RLE 非 raw-fallback 的 block 先无分配扫描全部正/负 token，每步累计不得超过声明像素
字节数，最终必须恰好相等；截断、越界展开或多余 token 在第三方解码前拒绝。
可选 preview 的像素大小须与属性 payload 严格相符；stringvector 累计最多 4096 项，
避免短元数据让第三方库分配额外大缓冲。附加 channel-list 属性不在本档案内。

## 预算与取消

`estimate_hdr_texture` 返回头与预算估算，不构成像素完整性证明。正式导入仍重新执行
相同预检、第三方解码、全部数值校验和 Sink hash 检查。上限只能收紧：

| 项目 | 档案上限 |
| --- | --- |
| 来源 bytes | 64 MiB |
| 单边 / 像素数 | 8192 / 4,194,304 |
| EXR 元数据 | 128 属性、每属性 1 MiB、总 2 MiB |
| RGBE 元数据 | 128 行、每行 16 KiB、总 64 KiB |
| EXR tile / chunk | 单 tile 262,144 像素、65,536 chunks |
| 单 Sink 块 | 原有 4 MiB；像素块向下取整到完整 8 字节像素 |

复用 `ImportLimits` 的输入、元数据、累计 decoded、working、输出 bytes/块、资产和对象
预算。`decoded_bytes` 统计 RGB32 解码输出与 canonical half 输出之和，即每像素 20 字节。
`output_bytes` 统计 half 像素与原来源的全部 Sink 提交，即使 Sink 内部去重也不减计。

工作集准入覆盖原来源、Sink 来源副本、全图 RGB32 输出与解码器内部 RGB32 副本、
压缩块 scratch、半浮点块及 Sink 副本、完整 Sink 像素输出、offset/候选/来源记录和描述符
编码。EXR 每种压缩的完整块尺寸参与估算，不能用短图最后一块的实际高度降低内部准入。
PIZ 另计独立 2 MiB 固定表准入，不提高调用方总额度。locked exr 1.74.2 在当前 64 位
布局中，Code 为 32 B，encoding/decoding/lookup/bitmap 合计 1,187,848 B；溢出到 heap
的 long-code 容量保守上界另计 524,296 B。block scratch 与这些固定表分开记账。
这仍是第三方解码器的保守工作集估算，不是拦截其每次分配的硬 allocator 保证。

取消检查覆盖预检、解码 reader 的 Read/BufRead/Seek、数值扫描、分块打包和每次 Sink
调用前后；单次内部解压计算不能被抢占，但块尺寸有上限。所有像素验证完毕后才首次
调用 Sink。取消或 Sink 失败不返回可发布的部分候选；已经被 Sink 接受的暂存块必须由
Host 取消原 staging run 清理，丢弃 future 不等于取消暂存。

## 候选和报告

返回 `HdrTextureImport` 包含既有 `ImportedAsset`、原始 `SourceFile`、
`GeneratedOutcome`、警告、统计、档案身份和精度损失。它使用导入局部 key
`hdr-texture`，不制造临时正式 AssetId。

`HdrTextureImport::source_record_draft()` 生成正式来源记录的未解析 draft：
`recipe.format=hdr.texture.v1`、`selected_scene` 显式 null、一个真实 `file/<root_name>`
locator，以及与 Texture candidate key 同名的 pinned target_slot。按 SHA 去重来源块，
将 SourceChunk 转为真实 `source-n` DataBlock 与保持顺序的 BlobSpan；不分配正式 UUID。
Host 必须把 Texture 像素块和 Record 来源块绑定到同一 Project 候选图，完整使用已暂存块。
领域边界和按档案严格规则见 [ImportRecord v1](../../three_d/docs/import-record-v1.md)。

Project 给出真实目标后，可调用 `HdrTextureImport::report(SourceTarget)` 生成、验证
现有 `ImportReport`。报告的 Exact 仅指本显式档案中数值转换无需量化且无 alpha 丢弃；
它不表示完成环境绑定、普通颜色纹理 alpha 语义或实际渲染验收。

PNG/JPEG glTF 路径仍输出原 `Rgba8Unorm`；启用 image 的 hdr/exr features 不扩张 glTF
纹理政策，高精度/HDR glTF 图像仍明确拒绝。格式与 typed proof 见
[规范资源格式](../../three_d/docs/asset-format-v1.md)。

## 验证范围

`tests/hdr_texture.rs` 使用真实 RGBE、half EXR 和 float EXR 来源验证大于 1 数值、LE、
负零/subnormal/65504、量化、alpha 损失、来源 SHA/留存、完整 canonical 解码、4 MiB
分块、预算边界、取消、Sink 错误和不支持的 EXR 输入。纯 half 测试枚举全部非负有限
half 及相邻 half 的 f32 中点与两侧，检查 nearest-even。

这些测试同时带现有 wasm 测试标记；编译通过不等于实际浏览器解码通过。正式 Project
导入使用 `scene_editor::ProjectHdrTextureImport`，它与 glTF 共用私有 import_sink 暂存
桥，但分别构建各自的 candidate graph；Texture 与真实来源 Record 一次提交。
默认 Cell Editor 冻结原作者 cursor，对同一准备计划调用 `accept_prepared_session_edit`，
一次 `AcceptedInSession` 进入项目作者状态与历史，显式 Save 才发布。会话接受 Unknown
保留原 job、会话、命令与见证；未推进持久 Head 不能证明未接受，不据此清理、重放或重置历史。
Texture 根展示、环境资产引用与 GPU 消费由各自接入验证。
