# 封闭静态 Model 的 Trace 输入桥

`pathtrace::model_bridge` 将调用方已授权的 `SceneRenderSource` 转为独立 owned `TraceScene`。
它不读 Project、文件、Widget、Blob，不产生 Session、持久身份、作者 Revision 或历史，
不发布新的序列化格式或作者 JSON。内部规范 fingerprint 仍沿现 Domain 序列化哈希实现。
此模块只在 `pathtrace` feature 中可用。Cell Editor 的冻结 Recipe CPU 工厂与 Arena
来源适配复用该桥；当前接线不表示正式窗口、浏览器或完整性能验收已完成。

## 两阶段入口

`plan_model_trace_input(exact_model_version, source, options, cancelled)` 先计 metadata 上界，
再调用共同 `cell_3d::projection::project_static_model_and_lights_from_asset`，借 Model descriptor
构建实例与灯光，不复制 ModelAsset、不另写 canonical_worlds。Lighting None 使用同算法的
basic borrowed projector，不产生无用灯光输出数组。

计划对象私有持有 whole `SourceModelOwner`、sealed geometry/mips Arc、映射和因子，不在 build
阶段换 Source。`forecast()` 提供：

- `projection_metadata_peak_bytes`：projection、plan/mapping 与 validation/fingerprint临时上界。
- `plan_metadata_bytes`：计划实际直接容量，不含借用 owner/cache 的底层数据。
- `requested_input_bytes`：新 TraceScene 与输入 provenance 的直接容量。
- `managed_copy_peak_bytes`：计划与新副本保守共存上界及各类对象数量。

`plan.build(admitted_managed_peak_bytes, cancelled)` 不足就先拒绝，才用正式
`input_layout::{reserve,copy_geometry,copy_mip,copy_string}` 分配/复制。取消覆盖来源与共同copy
的4096元素/字节块。输出 actual capacity 大于forecast明确拒，失败不修改来源。

## 身份与能力

Model exact version、borrow指针和immutableowner必须匹配；equal-content的另一个Plain Arc
不能冒充同owner。缺 sealed `VerifiedPrimitive`／`VerifiedTextureMips` 返回Unsupported；不走
`source.block`、裸clone作为proof或同步decode fallback。几何／mip fingerprint匹配实际descriptor。
同完整PrimitiveKey只复制一次，同exact Texture version只复制一次；多个instance保留f64world。

材质直接复用 `material_input::map_material` 的basic PBR、IOR/specular与六sampled roles。所有
七角色包括AO先核完整asset＋pin解析、descriptor存在与合法性；AO不复制未采样像素，也不乘
积分。**身份解析不是权限证明**，Host仍负责完整七角色授权与真实Source closure。

原材质引用None表示一次明确neutral default；有引用却缺资源不能fallback index0。
Unlit/MatCap、RGBA16F材质图、skinning/frozen-palette缺口明确拒绝。UV、transform、sampler、
channel/colorSpace使用正式规则。Blend是随机coverage，不是玻璃透射。

输出可借读instance/node/PrimitiveKey与原Material AssetRef pin表达、material/texture exact
version到此input局部ordinal的映射；这些ordinal不得成为作者LocalId或跨input对象identity。
Source灯光只绑定完整Model owner/version及canonical binding顺序，本切片没有独立node/light
查询表。Domain灯定义最多32与placement数量不同：Source按Trace analytic最多256placement，
None不因多个节点复用同一灯而拒绝；33复用一个定义已覆盖回归。

## 相机、环境与f64frame

`options.coordinate_origin` 定义输入共同frame：instance translation和Point/Spot位置先在f64
减origin，才cast灯光位置；Directional不转换无关translation，Point不验证无关direction。
返回 `source_origin()` 保留exactf64。准备后的localorigin仍由正式prepare计算，固定相机应
按 `cameraRelative + (recipeOrigin-sourceOrigin) - preparedLocalOrigin` 在f64计算后一次narrow。
不能先将大绝对灯光坐标castf32，再减origin。

`unconfigured_scene()` 仅供输入检查/forecast，camera默认与黑1×1 stub不是作者事实。
`configure(camera, environment)` 移动安装相机与环境，返回私有包装
`ConfiguredModelTraceInput`；`scene()` 和原origin/model/instance/geometry/material/texture/refs
借读getter将已配置scene、provenance与wholeModelowner保留在同一个值中，不clone任何数组或
metadata。它只表示显式安装，**不是Recipe校验、当前权限或GPU能力证明**。兼容
`into_scene(camera, environment)` 委托同安装逻辑后提取scene；选择该旧路径的Host须另保来源资格。

桥不auto-fit、不补舞台灯组，environment move不复制；其decoder/预算由Host另准入。
HDR数组会使配置后 `retained_bytes()` 增长：原build forecast只含黑1×1 stub，不能当配置后
总预算。Host必须把真实environment bytes与源/cache、旧新input/prepare/job共存另计总账，
不能因为配置无allocation就忽略被移动进来的resident bytes。Root job provenance还应包括sourceOrigin
与固定Recipe origin bits，不能以相同relative prepared digest冒充绝对来源身份。

`model_trace_recipe_lights(settings)` 是来源投影策略：Stage只None，Source/None直接映射；
显式Lights按include_source_lights选Source或None，再经独立组合预估与准入生成作者灯。
Studio/LightBox仍Unsupported。该函数不声称执行Recipe追踪/输出/降噪参数；
后续Host才映射这些字段，不改变作者数据。

## 预算约束

metadata分配前扫描counts与nested ID/role/chunk长度。共同locked Rust B6 tree helpers计
Model.validate的identity/node/mesh/slot/world/block/used/light集合；descriptor fingerprint仍用
原Domain算法。其role树、block pointer Vec、序列化临时Vec均预估：role字符串按最坏6×UTF8
escaping，primitive固定4096字段裕度及各stream/chunk/block，JSON4×计增长旧/新重叠。
Texture validation与fingerprint同样在调用前admit。合法少draw多block／大chunk descriptor
不能绕过预算。无效未知role先被canonical validation拒绝，不进入fingerprint。

`estimate_texture_descriptor_scratch` 公开同一份 Texture 临时布局预测，供 Host 在读取
会重新核 descriptor 指纹的封闭 mip getter 前准入，包括独立 HDR 环境。它只扫描元数据，
不取证明、不读块、不授权版本，也不替代规范 Texture 校验；来源驻留和后续 HDR/CDF
分配仍须另计入同一总账，不能把本预测当作环境全部准备成本。

512 MiB是桥的局部metadata/copy profile上限，128 MiB combined geometry/mip copy与RGBA8
base16 MiB/chain32 MiB沿旧兼容范围，未提高Core/Host额度。caller必须从同一总账另记：

- source Model/geometry/mips、ResourceCache owner／实际capacity、旧input/job。
- projection/plan与新owned副本共存；prepare retained/scratch与HDR/CDF另forecast。
- GPU、上传、readback、目标纹理及在途pins重叠。

共享owner/Arc控制头、allocator/driver隐藏成本不在direct布局数值中；不能声称App全峰或RSS
已限制为512 MiB。预算拒绝不自动降低textureedge、SPP或材质功能。

## 验证与后续

CPU测试在 `model_bridge_tests.rs`：sharedmesh两个instance、六role＋AO、缺proof不block、
wrongowner/pin/UV、clone前metadata/copy准入、取消、1e12共同origin与actualcapacity、光源按kind、
33/257placement Source/None、合法4097block Model与4096chunk mip预算前置拒绝、Stage/Studio。
Native生产构建与wasm分列，未执行GPU或正式窗口，不以CPU通过宣称画面验收。

Arena后续须由单owner改为共同purebridge delegate，移除旧第二mapping/copy/light算法；
Importer、ledger、source-camera自动fit与路径型snapshot policy仍Host所有。正式App consumer与
Project/session/cache/permission/lease/options/candidate安装guard也由Host后续整合。
