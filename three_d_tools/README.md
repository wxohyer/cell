# cell_3d_tools

三维来源转换工具。`cell_3d` 拥有规范资源格式，本库将受预算约束的来源 bytes 转为
导入候选描述，并通过调用方提供的 Sink 逐块输出数据。本库不读取原生文件路径、不写
ProjectSession/Catalog/Head，不拥有 GPU 或编辑器状态。

`import_hdr_texture` 提供[有界 HDR/EXR 环境来源转换](docs/hdr-texture.md)，输出显式
线性 `Rgba16Float` Texture 候选、原来源留存与量化报告。PNG/JPEG glTF 路径的 RGBA8
语义保持原有档案；该转换器不拥有正式环境引用或 Project 发布。

临时展示几何可使用[有界规范封装](docs/preview-geometry.md)：先估算，再将一个静态
DecodedPrimitive编码为Model／Blob，通过正式解码取得VerifiedPrimitive。它不分配
Catalog身份，Host仍负责预览版本、整体内存准入与后续所有权。

`gaussian` 解析有界 `.splat`、Graphdeco Gaussian PLY 和 `.ksplat` 来源，输出 `cell_3d::gaussian::GaussianCloud`；
KSplat 支持 0.0 压缩 0/1、0.1 压缩 0/1/2 与 0–2 阶球谐，完整分节文件共用点数/字节预算。
`gaussian_splat_capacity` 复用有界来源头解析，在解码前提供点数容量供共享缓存
预留。该预检不代替完整 payload/数值校验，实际解码与缓存仍检查输出点数和驻留容量。
支持范围、预算与不支持的普通点云/压缩格式见[模型预览器](../docs/development/model-previewer.md)。

首个实现为 [静态 glTF/GLB 档案](docs/static-gltf.md)，由 scene_editor 接入包含 Prefab 与来源 baseline 的项目候选图。
IOR/Specular 的三字段与实际 Specular 贴图通过 generic extensions 保真映射；
未知 required 拒绝，未知 optional 报告损失，实际渲染支持由消费者独立判断。
输出描述、导入候选和Cell身份侧车均采用必填 `cell-baseline-1`、明确格式身份、版本1；
不按灯光、Skin、动画选择文件版本，不读取或补齐旧侧车。第三方glTF、PNG等格式版本仍由
来源解析器处理。纯转换、项目与视觉验收见[实施记录](../docs/development/three-d-implementation-progress.md)。
当前固定格式见[Cell 静态资源 v1](../three_d/docs/asset-format-v1.md)。
