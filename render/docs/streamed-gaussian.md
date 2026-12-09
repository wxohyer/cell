# 分帧高斯预览

`GaussianRenderer::prepare_managed_with_budget` 使用宿主的 `FrameResourceBudget`，返回
`None` 表示本批扫描、排序、打包或上传尚未完成。调用方保留旧图，不能将 Pending 当成空场景。
`Some(PreparedGaussian)` 的相机、排序与源数据是同一候选；混合地面和 Mesh 时应使用
`prepared.camera()`，不能用已更新但尚未完成排序的新相机绘制旧高斯结果。

不可变高斯源在设备内共用。逐视图排序、相机和实例数据独立计量；扫描和增量合并排序遵守 CPU
准备额度，打包 scratch 取得共享许可。大实例 buffer 与相机进入同一分块上传服务，最后复制
完成才发布。相机变化保留当前工作进度，先发布连贯结果再追赶最新视角，避免连续拖动永不完成。

摄像机 uniform 只绑定其确切范围；不能把包含数十 MB 实例数据的整块 buffer 当作 uniform。
取消撤销本视图尚未提交的请求，不影响另一视图的同源消费者；提交中的分配由帧保活退休。

验证来自 R13 整合工作树：CPU 3项、Apple M4 / Metal 4项通过；其中包含大坐标精度及低额度
分帧路径。wasm 为编译检查，未声称高斯浏览器实机已通过。
[Metal](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/render-pipeline/r13-gaussian-metal.txt)、
[CPU](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/render-pipeline/r13-gaussian-cpu.txt)、
[wasm](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/render-pipeline/r13-gaussian-wasm.txt)。
