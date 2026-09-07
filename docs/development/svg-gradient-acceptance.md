# SVG 矢量渐变交付

日期：2026-09-07，基线 `7dd52ca`。本次补齐前一批明确未实现的矢量渐变；
[旧验收记录](evidence/canvas-svg-2026-09-07/README.md)中的“渐变仅光栅”是历史状态。

## 能力

- 线性和径向渐变，支持 objectBoundingBox/userSpaceOnUse、gradientTransform、组变换。
- 多色标、stop-opacity、fill/stroke opacity、pad/reflect/repeat；偏心、圆周和外部焦点。
- 填充与描边保持原绘制顺序。单色 Symbolic 资源继续禁止渐变，原色资源正常支持。
- SVG2 非零 fr 和 linearRGB 插值明确拒绝；整体组 opacity、mask/filter 等旧限制未扩大。

## 性能与数据

顶点仍为12字节。渐变由独立参数表、色标表和索引区段表达，颜色变化不产生细分网格。
纯色来源保持单次绘制，不保存渐变区段或上传渐变表。渐变参数80字节/份、色标32字节/个；
同源输出尺寸变化复用 GPU 顶点、索引和渐变表。片元二分查找色标，在 sRGB 插值后转线性混合。

最多256份渐变、每份256色标、总4096色标、4096区段。CPU计入几何缓存，GPU计入原4 MiB
几何预算；resolve/MSAA预算不变。异常幅度和极小半径在上传前拒绝，不允许无限扩大shader工作量。
细节见 [graphics](../../graphics/README.md) 和 [render](../../render/README.md)。

## 验证

- graphics/icons 88项通过，涵盖新渐变预算、紧凑网格、顺序、描边共享和严格入口拒绝；
  [资源日志](evidence/svg-gradient-2026-09-07/resources.txt)。
- GPU 后端3项通过：含11组渐变与锁定光栅后端的真实像素回读对照，验证颜色、透明度、
  偏心/外部/近圆周焦点、重复、变换、退化轴；尺寸变化不重复上传。既有MSAA、缓存与限额测试通过。
  [后端日志](evidence/svg-gradient-2026-09-07/gpu.txt)；既有UI合成2项通过，
  [合成日志](evidence/svg-gradient-2026-09-07/composition.txt)。
- Vector Lab 7项通过，包含全部有效样本、非法输入清空恢复及渐变变换复用。
  [页面日志](evidence/svg-gradient-2026-09-07/lab.txt)。
- 最终[原生构建](evidence/svg-gradient-2026-09-07/native-build.txt)和
  [Web构建](evidence/svg-gradient-2026-09-07/web-build.txt)通过；格式、文档及依赖边界检查通过。
- 原生与Chrome Web，DPR2：线性400%显示正常；偏心径向800%、30°旋转、1000次复用正常。
  Web另切换浅色主题，颜色保持；左右矢量/光栅对照未见明显差异。
- 此操作序列诊断：解析3次、三角化6次、缓存命中1000次、GPU准备5次、几何上传6752 B，
  MSAA当前16,777,216 B。它们是累计操作计数，不是GPU耗时或FPS。

原生首次打开的自动化调用超时，后续按bundle ID读到真实窗口并完成交互；未把超时记为启动失败。
Windows与跨显示器未验证。SVG渐变继承href仍属于严格入口拒绝项，本次没有放开外部引用。

本机入口：`http://127.0.0.1:8097/` → 二维图形 → 线性渐变 / 径向渐变·偏心。
原生临时包：`/tmp/cell-vector-validation/Cell Gradient Lab.app`。临时文件不保证重启后保留。
