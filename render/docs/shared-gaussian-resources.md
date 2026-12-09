# Gaussian 共享源与冻结视图

正式预览通过 `GaussianRenderer::with_consumer(domain, color, depth, consumer)` 创建，
`prepare_managed` 消费经授权且验证的 GaussianCloud；GPU 不读取项目或文件。
Cloud 在规范构造时计算一次内容指纹，授权项目/资源版本仍由 ModelPreviewData 单独保留。

支持顶点 storage 时，协方差、透明度和 SH 为设备共享不可变源，每 splat 288 B。
每视图只保存相机 uniform（96 B）及按深度排序的相对坐标/源索引（每个可见 splat 16 B）。
坐标先在 CPU 做 f64 原点减法，再转 f32；不能把巨大绝对坐标提前转 f32，也不依赖
GPU 高低位加法避免精度损失。Metal 回归实际验证 1e12 世界坐标下 0.25 相对位移。
源 storage 超过设备绑定限制或设备不支持时，使用完整的私有实例 fallback，不截断数量。
`PreparedGaussian::uses_shared_source` 报告实际路径。

整个源与视图候选先完成预算准入，再分配。每个消费者计完整工作集，同设备物理源只计一次。
准备失败保留上一完整帧。`prepared()` 返回可持有的不可变帧，后续准备不覆盖相机或排序。
提交前调用 renderer/PreparedGaussian 的 `pin_frame`，在途资源完成后才可回收。
映射初始化buffer没有Queue写入。managed构造零GPU创建，首次准备按storage ABI、精确颜色/
可选深度格式共享Shader、绑定布局、管线布局及管线；分别计对象，连同源和视图一次准入。
Prepared持有辅助租约，fallback复用私有实例管线。未知驱动对象字节通过创建数说明，非免费。

CPU 指纹3项、渲染CPU2项和实际Apple M4/Metal2项通过；覆盖SH像素等价、视图隔离、
预算拒绝、fallback、巨大坐标与在途生命周期。原生结果不代表WebGL实测。

相关：[设备预算](device-resources.md)、[静态共享](shared-static-resources.md)、
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/render-pipeline-integration-plan.md)。
