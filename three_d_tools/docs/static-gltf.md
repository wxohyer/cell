# 静态 glTF/GLB 来源转换

当前入口 `import_static_gltf` 由 Host 提供 root bytes、`SourceResolver`、`BlobSink`、
`IdGenerator` 和取消检查。它输出导入局部 key 的 `ResourceImportDraft`、来源清单、
identity sidecar、SourceMap/outcome 草稿与统计，不分配最终 AssetId/Revision、不写项目。

## 身份与来源

来源 namespace 由调用方维护。glTF 数组位置只作为某个固定 snapshot 的 locator；
首次转换为每个来源对象分配不透明 sidecar ID。再次使用 sidecar 必须匹配 root 和所有
外部依赖按规范路径排序后的 `(path, SHA-256, length)` 快照摘要及 namespace；
改变了来源的重导入目前返回冲突，不能把同一数组位置解释为原对象身份。

原始 root、外部 buffer/image、嵌入图像和生成 sidecar 均逐块交给 Sink 留存。
快照摘要和 input_bytes 只统计 root/外部依赖；嵌入图像及 sidecar 不重复计入输入。
output_bytes/output_blobs 统计每次提交到 Sink 的块，包括内容去重命中；不是独立 CAS 大小。

## 预算与转换档案

root/JSON、外部输入、解码累计量、工作集准入、输出字节/块、对象、几何数量与图像尺寸
分别受 `ImportLimits` 约束。每块上限 4 MiB，默认最多 4096 块；引用通过 role 和 BlobId
表达。root 当前由调用方一次提供，外部依赖返回单个有界 Arc，尚无浏览器 worker 或任意
大文件流式解码。第三方解码器内部瞬时分配不构成可证明的硬工作集上限。

静态档案保留节点层级、重复网格实例、三角形、UV/颜色、材质槽、PBR/Unlit、纹理变换
与采样器，PNG/JPEG 转为规范 RGBA8。矩阵转换的浮点误差在 outcome 中报告；
skin、morph、动画及无法表示的 shear 返回不支持。具体接受/拒绝与精度门限由转换器
及回归 fixture 共同维护；这不代表模型已经在视口绘制。

## 项目接入

`scene_editor::StaticGltfImport::begin` 开始正式项目暂存；Host 持有 job 并调用 `prepare`。
prepare 成功返回不可修改、一次性 `ProjectPreparedCommand`，Host 再通过同一 Session 的
`apply_prepared` 提交；准备前后 Project Revision 不变。应用失败不替换此前成功资源。

prepare 返回错误时执行取消清理；Host 放弃轮询一个 prepare future 后，仍须对保留的
job 调用 `cancel`。取消清理使用独立的未取消 OperationContext。丢弃 future 不发布资源；
成功 prepare 后仍保留 job，直到 apply 成功；放弃计划或 apply 失败时也调用 cancel。
会话重开会让旧 Run 句柄失效，但磁盘 manifest/CAS 仍作为保守保留根，当前不退休或删除。
若 Host 连 job 一起丢弃且不取消，会占用当前会话的活跃暂存名额，直至重开或 Head 变化。

项目桥接从图的 2048 个名额中为来源记录预留一个，生成资源有效上限为 2047。
一个图中包含 Model/Material/Texture 与 `cell.import_record`。来源记录固定真实资产和
版本 baseline，生成资源不反向依赖来源记录。撤销整体图后再重做保持同样身份和版本。
单独导入 `.cellimport` 文本被拒绝，避免生成缺少来源块的记录。

规范记录见 [ImportRecord v1](../../three_d/docs/import-record-v1.md)。
