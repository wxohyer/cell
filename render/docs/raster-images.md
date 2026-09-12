# RGBA 图片预览与缩略图

`PaintImage::Raster` 是已解码 CPU 图片进入 UI GPU 合成的正式入口，服务图片浏览器、
Project Browser 缩略图及 SVG 光栅对照。来源文件读取、格式解码、HDR 显示变换、
版本和授权由调用方负责；render 不读取工程，也不拥有作品状态。

## 数据与颜色

`Renderer::draw_raster` / `draw_raster_rotated` 记录 `Arc<[u8]>`、原始上传尺寸、目标矩形、
tint 与视图旋转，`UiMeshRenderer` 经 `VectorRenderer::upload_raster` 准备纹理。
输入必须恰好是 `width × height × 4` 字节的 straight sRGB RGBA8；alpha 是线性覆盖率。
HDR、压缩纹理等来源需要调用方先生成这个显示投影，不能将源压缩 bytes 直接上传。

GPU 使用 `Rgba8UnormSrgb`，过滤时按线性预乘颜色插值，再按既有 UI 合成合同应用 tint。
完全透明像素的隐藏 RGB 不应污染边缘，alpha 不能重复相乘。绘制保留 painter order，
旋转和裁剪由同一 mesh/UI 合成路径处理，不为中央预览另建图片 shader 或图集副本。

## 容量、缓存和失败

| 资源 | 最长边 | 逻辑驻留上限 | 条目上限 |
| --- | --- | --- | --- |
| 通用 RGBA 图片 | `min(4096, device.max_texture_dimension_2d)` | 128 MiB | 256 |
| SVG resolve | `min(1024, device.max_texture_dimension_2d)` | 8 MiB | 16 |
| SVG geometry | 保持既有顶点/索引/渐变校验 | 4 MiB | 64 |
| SVG MSAA 暂存 | 与单个 resolve 尺寸相同 | 至多 16 MiB | 一个可复用目标 |

这些是独立上限，不预分配。RGBA 图片不会占用 SVG 的 16 个 resolve 名额，也不能通过
图片扩容放宽 SVG 几何和 resolve 预算。两者仍共用 GPU 实现与统计类型，避免平行上传路径。
4096² RGBA 图片占 64 MiB；缩略图与中央预览尺寸由调用方明确选择，render 不静默降采样。

缓存键使用源 `Arc` 身份及上传尺寸；同一 `Arc` 的重复绘制、平移或旋转不重复上传。
调用方应复用不可变像素 `Arc`，不应每帧重新分配相同 bytes。两份内容相同而身份不同的
`Arc` 仍是独立来源；render 不逐帧计算内容 hash。

当前帧持有的 `Arc<PreparedVector>` 固定纹理，继续计入完整驻留量。需要空间时只在相同
资源类型内按 LRU 驱逐未固定条目。驱逐前先核对所有固定资源加新请求的最低占用：
若预算或条目限制仍无法满足，直接拒绝，不删除此前已接受的未固定缓存。
显式 `clear_unused` 清理闲置纹理，固定资源仍有效并计数；常规有图片的帧保留热缓存。

零尺寸、超过设备/产品最长边、尺寸乘法溢出、字节数不匹配分别返回诊断；预算与固定条目
不足也返回明确错误。失败不会把图片改成 atlas 内容或替换已接受的图片。
`UiMeshRenderer::vector_errors()` 提供本帧准备错误（最多保留 16 条），调用方必须检查；
被拒绝的绘制不会提交，因此“有 PaintImage”不能作为可见性证据。

`VectorGpuStats` / `UiRenderStats.vector` 保留累计 `raster_uploads`、`raster_upload_bytes`、
`cache_hits`、`evictions`，以及当前 `raster_bytes` 与去重后的 `retained_source_bytes`。
CPU 源保活与 GPU 驻留是两份计数。驱动 staging、在途释放和调用方持有的解码缓存不计入
GPU 128 MiB 逻辑驻留上限；累计上传量不是 GPU 耗时。

## 回归与运行

[image_raster.rs](../tests/image_raster.rs) 的四个异步测试体在 Native 和 WebGPU 共用：

1. 1536×768 预览与 24 张各160×160的不同缩略图同帧实际回读，验证 alpha、旋转、裁剪、
   像素位置、painter order 和源复用；重复帧不增加 raster 上传，空 mesh 释放闲置资源。
2. 零/超大/溢出尺寸与截短 bytes 产生诊断，之前和之后的有效图片仍实际可见，失败位置无错误采样。
3. 同时固定256张 RGBA图片与16份SVG resolve；分别拒绝下一项，只回收已解除固定的 LRU 条目。
4. 使用真实纹理接近128 MiB上限，拒绝无法满足的新请求并保留之前的闲置缓存和在用图片；
   解除固定后可继续上传。此项测试需要约128 MiB CPU来源与128 MiB GPU纹理工作集。

原生执行入口：

```bash
cargo test --locked -p render --test image_raster -- --nocapture --test-threads=1
```

Web 使用工作区既有 wasm-bindgen-test 浏览器运行器，运行同一 `image_raster` 测试目标；
要求真实可用的 WebGPU adapter。测试记录应包含当前提交、实际执行条数、平台、Adapter
及后端，单纯 wasm 编译或 `0 tests` 不代表像素回归通过。

已有透明边缘精细过滤对照继续保留在
[vector_composition.rs](../tests/vector_composition.rs)。GPU 回读不代替真实应用的加载、
资源身份、页面布局或 Computer Use 交互验收，应用证据须分别记录。
