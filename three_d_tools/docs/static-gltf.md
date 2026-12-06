# 静态 glTF/GLB 来源转换

当前入口 `import_static_gltf` 由 Host 提供 root bytes、`SourceResolver`、`BlobSink`、
`IdGenerator` 和取消检查。它输出导入局部 key 的 `ResourceImportDraft`、独立 `PrefabImportDraft`、来源清单、
identity sidecar、SourceMap/outcome 草稿与统计，不分配最终 AssetId/Revision、不写项目。
`KHR_lights_punctual` 的 Directional、Point、Spot 均转换为类型化 Model 光；
Model、ImportDraft、Prefab 和 Sidecar 均输出完整当前版本 1，校验明确格式身份与完整正文；Spot、skinning 和动画不会切换文件 schema。

## 身份与来源

来源 namespace 由调用方维护。glTF 数组位置只作为某个固定 snapshot 的 locator；
首次转换为每个来源对象分配不透明 sidecar ID。再次使用 sidecar 必须匹配 root 和所有
外部依赖按规范路径排序后的 `(path, SHA-256, length)` 快照摘要及 namespace；
改变了来源的重导入目前返回冲突，不能把同一数组位置解释为原对象身份。

原始 root、外部 buffer/image、嵌入图像和生成 sidecar 均逐块交给 Sink 留存。
快照摘要和 input_bytes 只统计 root/外部依赖；嵌入图像及 sidecar 不重复计入输入。
output_bytes/output_blobs 统计每次提交到 Sink 的块，包括内容去重命中；不是独立 CAS 大小。

## Prefab 与当前 sidecar

当前静态 importer profile 为 `cell.static-gltf-v2`，含真实灯光时为 `cell.gltf-punctual-v1`；
动画档案使用 `cell.gltf-animated-v1` / `cell.gltf-animated-punctual-v1`。这些是算法/单位档案，
所有输出文件均为新基线版本1。每次转换为选中 Scene 生成一个单根 Prefab：
恒等根 Transform + MeshRenderer，引用刚生成的 Model；模型层级继续归 Model，
材质列表为空并使用 Model 的稳定槽默认绑定。`ImportDraft.assets` 仍只含三种规范资源，
另有必有的 `prefab`；`output_assets` 是两者总数，资产预算至少需要 Model + Prefab 两个名额。

`scene/<index>` 的既有身份继续映射 Model。新增 `generated/prefab/scene/<index>` 独立身份
映射生成 Prefab，outcome 为 Exact 的包装结构，不表示 Model 内近似转换已经变为精确。
当前 sidecar 为全部源 Scene 预留各自生成身份，切换 selected_scene 不改变这些身份。
重放必须带同一基线、完整当前 locator 集、namespace、snapshot 摘要和唯一 opaque 身份；
旧表、缺失/多余 locator、未知版本或碰撞明确拒绝，不升级或自动匹配新来源。
校验发生在首个 Sink 输出前；留存 JSON 和返回的侧车表一致。

Prefab 通过 Project 候选 binding 拿到真实 Model AssetId，不分配占位资产 ID。
Scene/Prefab v1 的 Model 字段没有 revision，因此绑定明确为 unpinned；显式 pin 传入草稿会拒绝。
ImportRecord 同时 pin Prefab 与 Model 的初始 baseline，Prefab 单独保存的引用不具备传递性历史固定。
Project 必须注册 PrefabProjectAdapter、ThreeDResourceAdapter 和 ImportRecordAdapter。
两个正式组合根已经注册这些能力；来源文件选择、实例放置和 Viewport UI 仍在后续批次接入。

## 预算与转换档案

root/JSON、外部输入、解码累计量、工作集准入、输出字节/块、对象、几何数量与图像尺寸
分别受 `ImportLimits` 约束。每块上限 4 MiB，默认最多 4096 块；引用通过 role 和 BlobId
表达。root 当前由调用方一次提供，外部依赖返回单个有界 Arc，尚无浏览器 worker 或任意
大文件流式解码。第三方解码器内部瞬时分配不构成可证明的硬工作集上限。

静态档案保留节点层级、重复网格实例、三角形、UV/颜色、材质槽、PBR/Unlit、纹理变换
与采样器，PNG/JPEG 转为规范 RGBA8。矩阵转换的浮点误差在 outcome 中报告；
skin、morph、动画及无法表示的 shear 返回不支持。具体接受/拒绝与精度门限由转换器
及回归 fixture 共同维护；这不代表模型已经在视口绘制。

## 高级 PBR 扩展作者映射

当前 generic extensions 路径支持 `KHR_materials_ior`、`KHR_materials_specular`、`KHR_materials_transmission`、`KHR_materials_volume`、`KHR_materials_clearcoat`、`KHR_materials_anisotropy` 与 `KHR_materials_sheen` 的完整作者参数与贴图绑定映射。
数值从有界原始 JSON 读取 f64，保留各扩展因子与默认值；缺字段取 schema 默认，显式 null、错型、未知未表示字段及非法范围拒绝。
与 Unlit 或旧 specular-glossiness 同材质并存时拒绝，不隐式选择其中一种语义。

| glTF 输入 | Cell 作者值 |
| --- | --- |
| `ior` | `PbrExtensions.ior` |
| `specularFactor` / `specularColorFactor` | `PbrExtensions.specular_weight` / `specular_color`（linear RGB） |
| `specularTexture` / `specularColorTexture` | `SpecularWeight` (Linear/A) / `SpecularColor` (sRGB/RGB) |
| `transmissionFactor` / `transmissionTexture` | `PbrExtensions.transmission` / `Transmission` (Linear/R) |
| `thicknessFactor` / `thicknessTexture` / `attenuationColor` / `attenuationDistance` | `PbrExtensions.volume` / `Thickness` (Linear/G) |
| `clearcoatFactor` / `clearcoatRoughnessFactor` / `clearcoat*Texture` | `PbrExtensions.clearcoat` / `Clearcoat` (Linear/R) / `ClearcoatRoughness` (Linear/G) / `ClearcoatNormal` (Linear/RGB) |
| `anisotropyStrength` / `anisotropyRotation` / `anisotropyTexture` | `PbrExtensions.anisotropy` / `Anisotropy` (Linear/RGB) |
| `sheenColorFactor` / `sheenRoughnessFactor` / `sheen*Texture` | `PbrExtensions.sheen` / `SheenColor` (sRGB/RGB) / `SheenRoughness` (Linear/A) |

两种新贴图使用原 Texture 候选、Blob 与精确来源映射路径。材质绑定沿既有 glTF 策略保存
浮动 AssetRef；ImportRecord 的 SourceMap/report 保存初始精确 revision。index、实际 UV、KHR_texture_transform
及 sampler 全部保留。即使变换覆盖 texCoord，原 texCoord 的类型和整数范围也须合法。
选中的 UV 必须存在于使用该材质的每个 primitive；新角色不改变原 RGBA8 PNG/JPEG 转换政策。
仅实际存在的新贴图产生 `binding/<material>/specular_weight` 或 `specular_color` locator。
旧五种 locator 继续无条件保留，中性或缺失扩展不会消耗新身份；旧中性 Material/Draft
canonical bytes 与五贴图来源 ID 序列保持稳定。新增 locator 仍计入对象预算，侧车重放要求
相同来源 snapshot 与完整 locator 集。

依赖继续使用 gltf 1.4.1 已开启的 generic extensions，无新增 feature、版本或 lock 变更。
完整执行 gltf-json 的结构验证；仅精确匹配 `extensionsRequired[index]` 中已由本地完整校验的
IOR/specular 所产生的 Unsupported 错误可委托给此映射。原 required 声明保留，其余错误全部拒绝。
未知 required 扩展拒绝；未知 optional 扩展留存来源并报告 Loss，受影响的 Material／绑定
outcome 标记 Approximate。只有完整映射的已知参数/贴图才报告 Exact。

这里的 Exact 表示作者资源映射保真。当前 raster/Arena 渲染 profile 仍会明确拒绝非中性扩展
或任何 Specular map；导入成功不表示这些扩展已完成 GPU 着色或视觉验收。

## 项目接入

正式 Cell Editor 的 Mac 来源选择已通过 `scene_editor::import_gltf_source` 接入 root + 外部来源包。
该入口只扩展 Host 来源能力；动画、skin、morph 的静态档案拒绝规则仍然成立。

`scene_editor::StaticGltfImport::begin` 开始正式项目暂存；Host 持有 job 并调用 `prepare`。
底层 `scene_editor` 私有 `import_sink` 复用原 ProjectBlobSink、staged_blocks 与错误映射，
由 glTF 与 HDR 档案共用；glTF 的 Scene/Model/Prefab 图、身份侧车和统计规则仍独立保留。
ImportRecipe.selected_scene 的 Rust 类型为 required nullable，但 glTF 必须 Some(scene)，
JSON 仍是原数字，null/缺键都拒绝，不补默认场景。

prepare 成功返回不可修改、一次性 `ProjectPreparedCommand`，Host 再通过同一 Session 的
`apply_prepared` 提交；准备前后 Project Revision 不变。应用失败不替换此前成功资源。

prepare 返回错误时执行取消清理；Host 放弃轮询一个 prepare future 后，仍须对保留的
job 调用 `cancel`。取消清理使用独立的未取消 OperationContext。丢弃 future 不发布资源；
成功 prepare 后仍保留 job，直到 apply 成功；放弃计划或 apply 失败时也调用 cancel。
会话重开会让旧 Run 句柄失效，但磁盘 manifest/CAS 仍作为保守保留根，当前不退休或删除。
若 Host 连 job 一起丢弃且不取消，会占用当前会话的活跃暂存名额，直至重开或 Head 变化。

项目桥接从图的 2048 个名额中为来源记录预留一个，生成资源有效上限为 2047。
一个图中包含 Model/Material/Texture、单根 Prefab 与 `cell.import_record`。来源记录固定真实资产和
版本 baseline，生成资源不反向依赖来源记录。撤销整体图后再重做保持同样身份和版本。
单独导入 `.cellimport` 文本被拒绝，避免生成缺少来源块的记录。

规范记录见 [ImportRecord v1](../../three_d/docs/import-record-v1.md)。

## 后续动态来源身份约束

内燃机实施增量沿用当前不透明身份，禁止用 node 名称或数组位置作持久引用。后续 clip、skin、light
当前 locator 集是完整固定合同；新增源快照不通过旧表扩展或按下标猜测持久身份。
来源变更仍返回冲突，不按相同数组位置猜测重导入映射。动画绑定固定 Model/版本策略/稳定节点 ID；
Skin 绑定固定 Model/版本策略/稳定 Skin ID。新资源语义使用显式格式版本，不将未知字段塞入严格 v1。
这些约束是已批准后续阶段的输入合同，当前静态转换器尚未开放动态来源。
