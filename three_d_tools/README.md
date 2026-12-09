# cell_3d_tools

三维来源转换工具。`cell_3d` 拥有规范资源格式，本库将受预算约束的来源 bytes 转为
导入候选描述，并通过调用方提供的 Sink 逐块输出数据。本库不读取原生文件路径、不写
ProjectSession/Catalog/Head，不拥有 GPU 或编辑器状态。

`import_hdr_texture` 提供[有界 HDR/EXR 环境来源转换](docs/hdr-texture.md)，输出显式
线性 `Rgba16Float` Texture 候选、原来源留存与量化报告。PNG/JPEG glTF 路径的 RGBA8
语义保持原有档案；该转换器不拥有正式环境引用或 Project 发布。

模型预览通过 `decode_hdr_environment` 复用 HDR/EXR 来源校验和有界解码，取得线性 RGB32F 像素。

临时展示几何可使用[有界规范封装](docs/preview-geometry.md)：先估算，再将一个静态
DecodedPrimitive编码为Model／Blob，通过正式解码取得VerifiedPrimitive。它不分配
Catalog身份，Host仍负责预览版本、整体内存准入与后续所有权。

`gaussian` 重导出 `cell_3d::gaussian_decode` 的唯一纯实现，解析有界 `.splat`、Graphdeco Gaussian PLY 和 `.ksplat` 来源，输出 `cell_3d::gaussian::GaussianCloud`；
KSplat 支持 0.0 压缩 0/1、0.1 压缩 0/1/2 与 0–2 阶球谐，完整分节文件共用点数/字节预算。
`gaussian_splat_capacity` 复用有界来源头解析，在解码前提供点数容量供共享缓存
预留。该预检不代替完整 payload/数值校验，实际解码与缓存仍检查输出点数和驻留容量。
支持范围、预算与不支持的普通点云/压缩格式见[模型预览器](../frontend/asset_preview/README.md#模型预览光追)。

动画导入候选的展示名称直接使用规范动画的 clip 名称（来自 glTF animation.name），
无名 clip 沿用 `Unnamed Clip`。稳定身份和资源路径仍由来源映射及项目导入命令分配，
同名 clip 不会覆盖彼此。

首个实现为 [静态 glTF/GLB 档案](docs/static-gltf.md)，由 scene_editor 接入包含 Prefab 与来源 baseline 的项目候选图。
IOR/Specular 的三字段与实际 Specular 贴图通过 generic extensions 保真映射；
`KHR_materials_emissive_strength` 将有限非负 strength（缺省1）与原 emissiveFactor
在 f64 中相乘，复用现有线性 HDR emissive，不截到1；原两个因子继续保存在来源快照。
乘积溢出或正乘积下溢为零、未知成员、错误位置及与 Unlit 共用明确拒绝，required 仅对这个已验证扩展代理。
此 Exact 只表示发光强度语义转换；transmission／volume 等未表示扩展仍报告损失或拒绝，
不能据此宣称 Veach 等整场景已受支持，实际渲染能力仍由消费者另行验证。
未知 required 拒绝，未知 optional 报告损失，实际渲染支持由消费者独立判断。
输出描述、导入候选和 Cell 身份侧车均采用明确格式身份与版本 1，不写入格式代际标记；
不按灯光、Skin、动画选择文件版本，不读取或补齐旧侧车。第三方glTF、PNG等格式版本仍由
来源解析器处理。纯转换、项目与视觉验收见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md)。
当前固定格式见[Cell 静态资源 v1](../three_d/docs/asset-format-v1.md)。
