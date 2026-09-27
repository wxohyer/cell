# cell_3d_tools

三维来源转换工具。`cell_3d` 拥有规范资源格式，本库将受预算约束的来源 bytes 转为
导入候选描述，并通过调用方提供的 Sink 逐块输出数据。本库不读取原生文件路径、不写
ProjectSession/Catalog/Head，不拥有 GPU 或编辑器状态。

`gaussian` 解析有界 `.splat`、Graphdeco Gaussian PLY 和 `.ksplat` 来源，输出 `cell_3d::gaussian::GaussianCloud`；
KSplat 支持 0.0 压缩 0/1、0.1 压缩 0/1/2 与 0–2 阶球谐，完整分节文件共用点数/字节预算。
`gaussian_splat_capacity` 复用有界来源头解析，在解码前提供点数容量供共享缓存
预留。该预检不代替完整 payload/数值校验，实际解码与缓存仍检查输出点数和驻留容量。
支持范围、预算与不支持的普通点云/压缩格式见[模型预览器](../docs/development/model-previewer.md)。

首个实现为 [静态 glTF/GLB 档案](docs/static-gltf.md)，由 scene_editor 接入包含 Prefab 与来源 baseline 的项目候选图。
完整验证正在实施，进度与验收见
[实施记录](../docs/development/three-d-implementation-progress.md)。
当前固定格式见[Cell 静态资源 v1](../three_d/docs/asset-format-v1.md)。
