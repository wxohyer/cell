# Cell 静态资源格式 v1

正式代码位于 `cell_3d::asset`，项目入口为 `scene_editor::ThreeDResourceAdapter`。
本格式定义当前完整资源结构；来源解析、跨资源运行编译和画面验收属于各自模块。
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)区分各阶段证据。

## 身份、编码与预算

| 资源 | schema_id | 扩展名 | 数据 |
| --- | --- | --- | --- |
| Model | `cell.model` | `.cellmodel` | 静态节点、网格、三角面、稳定材质槽 |
| Material | `cell.material` | `.cellmaterial` | PBR、Unlit 或 MatCap 参数及纹理绑定 |
| Texture | `cell.texture` | `.celltexture` | RGBA8／线性 RGBA16F 原始像素、连续 mip、分块描述 |

外层必填资源对应 `schema_id`、`schema_version: 1`、
`data: { kind, value }`。Model、Material、Texture、Animation、Effect 共享该严格信封。
UTF-8 JSON 用声明字段顺序、两空格缩进、不加末尾换行编码；数组顺序保留。
同一新基线正文可以采用紧凑或格式化 JSON；实际输出继续遵守编码字节预算。
这保证同一作者值编码确定，不宣称所有等价 JSON 文本具有相同摘要。
所有结构严格拒绝未知字段/枚举/版本；v1 无隐式可执行扩展袋。
缺失格式身份、错误 schema 或未知版本明确拒绝；不存在旧格式转换入口。当前项目内的精确 Revision、Undo 和已成功发布继续保留。
固定 JSON 与二进制 fixture 位于 `three_d/tests/fixtures`。

顶层身份由 Catalog 持有，描述不复制 AssetId 为另一个权威入口。
`AssetRef { asset, revision }` 复用 db 身份；revision 为 null 时追踪当前版本。
项目校验完整的资产、预期种类及固定版本归属。`LocalId` 在 Model 内跨节点、mesh、
primitive、material slot 唯一，长度 1–128 UTF-8 字节且不含控制字符。
生产者负责在重导入时保留身份；数组下标、显示名称与内容摘要都不是来源持久身份。
当前没有可伪装成已解析对象的跨 Model 子资源指针；该 resolver 随后续消费者实现。

描述最多 1 MiB；节点/mesh/slot/primitive 与总 span 各至多 16,384；Model 单次完整数据
校验最多处理 1 GiB 的逻辑 span 字节（重复引用也计数）。Texture 像素总量至多 1 GiB。
每个辅助块最小 1 字节、最大 4 MiB，复用 db::BlobId
的 SHA-256，role 唯一且不能为 `content`。平台读取只需一次持有一个块。
实际 ProjectSession 暂存/图预算仍可施加更小限制，不能由描述自行提高。
Model 的逻辑 span 扫描上限与图的物理块读取预算分别计费：重复引用也消耗 CPU，
当前不把 16 GiB 图读取上限宣称为总 CPU 工作量或来源解码器内存上限。

`AssetDocument::decode` 在解析前检查字节上限，随后校验结构；`encode` 校验并检查编码大小。
直接使用 serde 解码后仍须 `validate`。目录 Blob 清单与描述的角色、长度、摘要必须完全
对应，`validate_blob` 检查实际字节摘要以及该 role 的全部模型数据段。
按角色校验不能被“这块已被另一资源校验”去重跳过。

## Model

- 右手系、Y-up、米；相机约定 local -Z，角度为弧度，quaternion 为 `[x,y,z,w]`。
  列向量，局部矩阵 `T * R * S`，世界矩阵 `parent_world * local`。
- f64 Model 节点 TRS 要求有限值和单位 quaternion；允许零 scale 表达来源动画中暂时隐藏的几何，渲染当前姿态时跳过退化绘制，动画恢复非零 scale 后重新显示。Scene 作者实体 TRS 仍要求非零 scale。非均匀和负缩放允许；来源 shear 不可静默拆成 TRS，D2 必须拒绝或显式烘焙并报告。
  世界矩阵到 GPU 精度转换、负行列式的绕序/切线修正由运行编译与 renderer 完成。
- 父节点使用稳定 ID，校验悬空父级及循环；null parent 构成有序根集。
  多节点可引用同一 mesh。可选 skinning 和 JOINTS/WEIGHTS 构成完整 skin；动画为独立 Animation 资源。
  可选 lighting 支持真实 Point、Directional、Spot 和稳定 node/light bindings；字段可缺省，显式 null 拒绝。
  以上能力固定在当前版本1，不按特性选择文件版本。morph 等未声明字段仍拒绝。
- 每个 primitive 必有 f32x3 position 与 u32 triangle-list indices，逆时针正面。
  可含 f32x3 normal、f32x4 tangent、0–4 组 f32x2 UV、f32x4 顶点色。
  所有属性数量与 position 一致；切线要求存在法线。索引必须小于顶点数量。
- 二进制 little-endian，stride 必须等于元素大小，4 字节对齐，不含行内填充。
  每条流的有序 span 共同形成连续元素序列，不跨块拆分一个元素。
  范围运算检查溢出与块边界；大模型通过多块表达，不把跨块数据拼回一份大 Vec。
- 每个位置必须落在 primitive 的局部 bounds 内；bounds 可保守扩大。
  所有浮点元素有限，normal/tangent XYZ 单位长度平方误差至多 1e-3；tangent W 为 ±1，
  表示 `bitangent = W * cross(normal, tangent.xyz)`。颜色各分量在 [0,1]。
- 材质槽按稳定 ID 引用 Material；null 表示未指定材质，由运行档案采用缺省材质。
  Mesh 的属性与所引用 Material 的 UV 要求须在后续跨资源编译时联合校验。

## Material 与 Texture

PBR 使用 metallic-roughness；base color（线性数值）、metallic、roughness、AO strength
在 [0,1]，emissive 允许大于 1 的有限非负值，normal scale 为有限非负数。
Unlit 使用颜色，MatCap 必须有唯一 MatCap 贴图绑定。Alpha 为 Opaque、Mask(cutoff) 或 Blend；
所有 cutoff 在 [0,1]，double-sided 明确记录。具体 shader 与 GPU 验证由 render 拥有。

PBR 的可选 `extensions` 严格对象包含 `ior`、`specular_weight`、`specular_color`、
可选 `transmission`、`clearcoat`、`volume`、`anisotropy`、`sheen` 与 `subsurface`。缺失扩展或字段分别取默认值；IOR/specular 的中性值
是 `1.5 / 1 / [1,1,1]`，薄片为 `thin_sheet factor=0`，清漆默认值见下表。显式 null、错型、
未知字段和重复键拒绝。全部字段精确等于中性值时省略整个对象；即使其它字段非中性，
中性 `transmission` / `clearcoat` / `volume` / `anisotropy` / `sheen` / `subsurface` 仍各自省略，默认块不改变既有 canonical bytes。
IOR 必须有限且为 0 或 >=1；weight 在 [0,1]；color 为有限非负 RGB，允许大于 1。

`PbrTransmission` 是 Copy 的作者参数块：`profile` 为 `thin_sheet` 或 `solid`，`factor`
是默认 0、有限 [0,1] 的 f64。缺块或块内缺字段取默认，未知 profile、显式 null、错型或未知
key 拒绝。非中性块保存明确 profile/factor；薄片为零厚度双界面，实体使用真实闭合几何。
透射不表示 alpha coverage 或 glTF transmission base 层，不添加人为厚度或纹理用途。
`PbrVolume` 保存 `attenuation_color`（默认白色，有限 RGB [0,1]）与
`attenuation_distance`（默认1，有限且严格大于0，场景世界单位）；表示该距离处的透过率。
factor=0 时仍保存非默认 profile/volume，休眠参数不要求活动透射能力。
参数可以与合法作者 IOR=0、roughness、metallic、Alpha/双面并存；这些组合的
渲染能力由消费者明确验证，不能通过作者校验修改或丢弃它们。

Trace 提供受控薄片与[实体玻璃](../../render/docs/solid-glass.md)，Raster 提供
[实时透射近似](../../render/docs/raster-transmission.md)。具体范围由消费者验证，超出范围
明确 Unsupported。基础六字段、旧三字段扩展操作与绑定操作保留完整 transmission/volume。
完整定义、Snapshot/Diff、预算与保存重开见
[材质薄片作者合同](../../editor/scene/docs/material-transmission-authoring.md)。
glTF 来源仍见[静态导入档案](../../three_d_tools/docs/static-gltf.md#ior--specular-作者映射)；
KHR transmission/volume 未自动映射为 thin_sheet，required 拒、optional 保留来源并报告 loss。

### 清漆标量作者块

`PbrClearcoat` 是 Copy 参数块，不新增资源引用、持久 ID、纹理用途或格式代际。

| 字段 | 默认值 | 作者校验 |
| --- | --- | --- |
| `weight` | `0` | 有限 f64，范围 [0,1]；0 关闭 |
| `roughness` | `0` | 有限 f64，范围 [0,1] |
| `ior` | `1.5` | 有限 f64，0 或 >=1；0 保留既有无限 IOR 作者约定 |
| `tint` | `[1,1,1]` | 三个线性 RGB f64 分量，均有限且在 [0,1] |

缺失块或块内缺字段采用默认；对象之外的形状、显式 null、未知键、重复键与错型拒绝。
只有整个块精确等于默认值才省略；`weight=0` 且其余参数非默认时仍完整序列化，关闭再打开
不会丢失已设置参数。存储中性与是否启用分开：仅休眠清漆不要求新增渲染能力，正权重必须
由消费者显式支持。Trace 清漆与 Raster direct/IBL 分别按其渲染能力验证；
合法作者 IOR=0 不是所有渲染器支持的证明。

完整 Definition 与 Snapshot/Diff 包含清漆的全部参数；旧三键 IOR/specular 操作保留清漆和
薄片块。glTF `KHR_materials_clearcoat` 本片仍未映射：required 拒绝、optional 保留来源并报告
loss，不把可保存的 Cell 标量误报为完整来源扩展支持。无独立清漆 normal 或 maps。
作者操作、预算及验证边界见[清漆作者合同](../../editor/scene/docs/material-clearcoat-authoring.md)。


### 布料光泽标量作者块

`PbrSheen` 的 weight、roughness 和线性 RGB tint 共五个 f64 分量，均须有限且在 [0,1]。
默认 `0 / 0.5 / [1,1,1]`，完整默认块省略；权重 0 时保留非默认粗糙度与染色。
对象之外的形状、显式 null、未知键、重复键与错型拒绝，wire 缺字段采用当前默认。
完整 `material.definition_set` 仍要求完整 Sheen 三键，不以 wire 默认补全截断候选。

活动 Sheen 的渲染模型为 LTC 微纤维层；来源 glTF optional 无纹理标量可近似映射，
明确记录与 Charlie 参考模型的差异；required 与纹理能力不伪称完整支持。
没有新增纹理用途或资源身份，旧字段操作保留 Sheen。详见
[布料光泽作者合同](../../editor/scene/docs/material-sheen-authoring.md)和
[渲染范围](../../render/docs/cloth-sheen.md)。

### 各向异性标量作者块

`PbrExtensions.anisotropy` 使用 `PbrAnisotropy` 保存强度与旋转，不新增资源引用、
持久 ID、纹理用途或格式代际。

| 字段 | 默认值 | 作者校验 |
| --- | --- | --- |
| `strength` | `0` | 有限 f64，范围 [0,1]；0 关闭 |
| `rotation` | `0` | 有限 f64，范围 [-π,π]，单位为弧度 |

缺失块或块内字段采用默认；显式 null、错型、未知键、重复键与非法数值拒绝。仅两字段
均为默认值时省略块；`strength=0` 且旋转角非默认时仍保存角度。保存不自动折返角度或
改变精度。`requires_rendering_extensions` 忽略仅由关闭的各向异性所保留的旋转角，
其它扩展的能力要求仍独立生效。合法作者组合的渲染资格由消费者检查。

`material.pbr_anisotropy_set` 一次确认完整两字段；旧 IOR/specular 三字段操作保留该块。
完整 Definition 要求包含全部九个扩展键，Snapshot/Diff 保留有效强度和旋转角。
首版活动各向异性渲染限制为无贴图、无活动清漆／透射、Opaque、metallic=1 且基础
roughness 在 [0.1,1] 的纯金属；强度为 0 沿既有路径。字段保存不代表 GPU 或 GUI 验收。
完整操作、预算与验证边界见[各向异性作者合同](../../editor/scene/docs/material-anisotropy-authoring.md)。

| 纹理用途 | 解码色彩空间 | 通道 |
| --- | --- | --- |
| BaseColor | sRGB | RGBA（alpha 不做 sRGB 转换） |
| Emissive / MatCap | sRGB | RGB |
| MetallicRoughness | Linear | G=roughness，B=metallic |
| Normal | Linear | RGB，切线空间 +Y |
| Occlusion | Linear | R |
| SpecularWeight | Linear | A |
| SpecularColor | sRGB | RGB |
| Transmission | Linear | R |
| Thickness | Linear | G |
| Clearcoat | Linear | R |
| ClearcoatRoughness | Linear | G |
| ClearcoatNormal | Linear | RGB，切线空间 +Y |
| Anisotropy | Linear | RGB（RG=方向，B=强度） |
| SheenColor | sRGB | RGB |
| SheenRoughness | Linear | A |

PBR 支持以上全部 14 种唯一用途绑定（含 `TextureChannels::Green` 通道）；Unlit/MatCap 的允许用途不变。引用枚举、复制、Diff 和资源
依赖覆盖所有已注册用途；`ResourceDemand` 只决定临时像素需求，不裁剪作者引用。glTF 导入按实际出现的扩展贴图分配 locator/身份，不为中性或缺失扩展消耗旧身份序列。

sampler、UV set、UV transform 属于绑定，不属于像素身份。同一像素数据允许不同用途绑定，
具体色彩空间不能根据 PNG 扩展名猜测。绑定的 offset、scale、rotation 为有限值，
变换为 `offset + rotation * (scale * uv)`。MatCap 使用 view-space normal 生成 UV：
`u=(nx+1)/2, v=(1-ny)/2`，不读取网格 UV；其 uv_set 固定为 0。

Texture v1 显式支持 `rgba8_unorm`（原有解释保持）与线性 `rgba16_float`，
均为 top-left、逐行无 padding、straight alpha。RGBA8 每像素4字节；RGBA16F 每像素8字节，
四个 little-endian IEEE binary16 通道，拒绝所有 NaN／Infinity；signed zero、subnormal及
有限负值作为中性浮点数据保留。环境等具体消费者另行验证非负 radiance／alpha／色彩角色。
每个 mip 按 span 顺序拼接像素，允许跨行分块但不拆一个 RGBA 像素。
最大边长 16,384；后续 mip 每边 floor(size/2) 且最少 1，允许只有 base 或部分连续链。
重复 1x1、跳级、缺像素、多字节或未引用块均拒绝。没有 mip 的采样降级由后续 renderer
明确实现；不据文件名声明 PNG/JPEG 已解码，也不把 GPU 压缩格式作为唯一作者数据。
新增16F是当前 baseline-1/v1 的显式增量格式，旧二进制会拒绝未知 variant，不能静默
转换或clamp到RGBA8。来源HDR codec及其量化档案、项目环境引用属于后续独立边界；
压缩／多层／立方体不在此档案中。8B float像素同样不得拆分或错位；blob长度／SHA与
每个role的全部typed spans须验证，解码与缓存／GPU准入按实际bytes-per-pixel计费。

## 项目发布与来源记录

`ThreeDResourceAdapter` 经候选图的稳定 slot 名将临时绑定替换为正式引用，要求精确 Blob
manifest，再由通用 ProjectSession 完成逐块校验、发布、History 与恢复。
普通只含 content 的导入/外改/保存调用 `validate_content_only_commit`，带辅助块的描述
明确拒绝，避免仅保存 JSON 就制造缺块版本。复制可复用已有辅助角色；若同时复制被固定
版本引用的目标，当前缺少 Revision 映射端口，明确拒绝而不留下错误的 pinned 身份。

`cell_3d::provenance` 定义 `cell.source_map` / `cell.import_report` v1：
source-project namespace + Persistent/Sidecar object identity → AssetId + local ID + baseline。
重复来源或重复目标拒绝；报告区分 Exact/Baked/Approximate/PreservedOnly/Unsupported/Failed，
非 Exact 必须解释损失，记录工具版本、语义档案、依赖摘要和导入预算/统计。
它们是有新基线头部的纯记录，由 ImportRecord 随实际生成图、来源摘要和最终 baseline 一起发布；不得创建 Model↔SourceMap 强依赖环。
纯校验不能证明外部生产者的 ID 稳定，也不能据声明统计断言真实解码器峰值内存。
### 次表面散射标量作者块

`PbrSubsurface` 位于 `extensions.subsurface`，保持当前代际与资源身份规则。

| 字段 | 默认值 | 作者校验与含义 |
| --- | --- | --- |
| `weight` | `0` | 有限 [0,1]，完整普通 PBR 与 SSS 的凸混合权重 |
| `radius` | `[1,1,1]` | RGB 有限正值；乘 scale 得到世界单位平均自由程 |
| `scale` | `1` | 有限正值，散射长度倍率 |
| `anisotropy` | `0` | 有限 [-0.9,0.9]，HG 平均散射余弦 |

基色 RGB 在活动 SSS 中表示单次散射反照率。缺块／缺字段采用默认；显式 null、
数组、未知键和重复字段拒绝。整个块精确中性时省略，weight=0 的其它非默认值仍保留。
原生 Material/ResourceImportDraft 保存同一份参数，完整 definition Command 与 Diff 包含
全部字段；旧三键 IOR/specular 操作保持 SSS 不变。渲染能力与作者合法范围分别校验，
细节见[次表面散射](../../render/docs/subsurface-scattering.md)。
