# cell_graphics

CPU 二维绘制数据、SVG 规范化和有界三角化。依赖 math，不拥有 Widget、GPU、图标注册或项目事务。
三维 Mesh 和三维资源格式不属于本包。

## 正式入口

- `paint`：UiMesh、Builder、GlyphQuad、TextureMapping 和保序绘制区段。原 math 实现整体迁入。
- `paint::open_polyline_aa_bounds`：Flat/butt cap 开放折线的真实AA包络，复用规范化和miter算法，
  不生成临时网格；用于将结构墨迹和最终抗锯齿尺寸分开，非法/退化输入返回None。
- `UiMeshBuilder::add_colored_polyline_aa_with_clip`：有界的逐点颜色 AA 描边，支持闭合路径和独立圆端帽；
  新入口最多 2048 点，完整验证后再追加网格。实色与彩色复用连接几何，旧实色入口保留原点数兼容。
- `svg::SvgDocument`：从字节严格校验并规范化一次，提供光栅与矢量两种输出，不暴露后端类型。
- `svg::VectorGeometry`：源坐标网格，12 字节顶点（位置与 RGBA8）、u32 索引；不带图集 UV 或 GPU 句柄。
- `vector_cache::VectorCache`：按文档身份、颜色模式和缩放档位共享网格，平移与主题不进入 key。
- `paint_image::PaintImage`：帧持有共享几何或显式光栅对照；绘制时仅追加四顶点占位，GPU 在原顺序合成。
  准备图像按旋转后四边形的包围盒与 clip 做保守剔除；完全不可见时不保留来源或生成占位网格，
  部分可见仍由原片元裁剪，旋转后进入视口的图像继续绘制。
  普通矩形填充、采样 quad、analytic 圆角与阴影也按实际发出的外缘剔除；闭合描边联合
  outer/inner/AA fringe 全部顶点判定，字形按自己的 quad/clip 判定。此过程不跳过 Widget 绘制或
  改动布局、文本语义和离屏可访问节点；无 clip 的捕获保留完整源网格，局部相交与 AA/阴影外延不裁掉。
  nine-slice 按全部行列坐标判断；普通 polygon/AA、路径 contour 和开放折线按实际填充点、AA outline、
  miter row、端帽外圆处理，不用逻辑路径宽度猜测外缘。连续 AA 线复用一次计算的临时 outline。
  polygon/mixed-corner shadow 提供显式 `*_with_clip` 入口，填充与渐隐环共用同一 clip；旧无 clip API 保留原契约。
- `legacy::svg_icon`：旧 path SVG 兼容实现。现有直接 SVG 控件继续沿用其受限能力；新消费者使用 SvgDocument。
- `export`：UiMesh 的 OBJ 调试导出。EUI Widget 快照与 glTF 诊断导出仍归 EUI。

```rust
use std::sync::Arc;
use cell_graphics::{svg::SvgDocument, vector_cache::VectorCache};
let doc = Arc::new(SvgDocument::parse(
    br#"<svg viewBox="0 0 24 24"><path d="M2 2H22V22H2Z"/></svg>"#, 65536)?);
let mut cache = VectorCache::default();
let geometry = cache.prepare(&doc, 2.0, false)?; // 每源坐标单位对应 2 个物理像素
assert!(!geometry.indices.is_empty());
# Ok::<(), cell_graphics::svg::SvgError>(())
```

## SVG 能力与失败

支持规范化形状/路径、组仿射变换、默认填充、纯色填充/描边、cap/join、复合路径孔洞、
evenodd/nonzero、开放 fill 隐式闭合。描边先在局部构建轮廓再变换，保持非等比语义。
半透明描边轮廓按整体填充，避免自交三角形重复叠加 alpha。

矢量支持线性和径向渐变，包含 objectBoundingBox/userSpaceOnUse、渐变仿射变换、
偏心/外部焦点、pad/reflect/repeat 与色标透明度。渐变通过共享参数和保序索引区段描述，
不会为了颜色插值增加顶点；纯色网格不保存渐变区段。GPU 插值遵循当前光栅后端的 sRGB 语义。

严格入口接受有限的内联 `style`，包括纯色/渐变填充、描边、透明度、`currentColor` 和渐变色标。
同一元素上，内联声明覆盖对应呈现属性；同优先级的重复声明取最后一个，`!important` 优先。
这些声明被规范化为已有呈现属性，光栅和矢量共用同一棵树。只支持已列入校验的属性，不支持
CSS 样式表、选择器、变量、注释或转义语法；Vector Lab 的「内联样式」可并排核查两条输出。

矢量仍拒绝虚线和整体 opacity/blend/isolation；严格字节入口继续拒绝 text、use、
外部引用、clip/mask/filter 和嵌入位图。非零 SVG2 径向起始半径 fr、linearRGB 色彩插值
明确拒绝。失败不自动降级。
错误区分 Invalid、Unsupported、Budget；输出以完整 Result 返回，失败不发布半份网格。
当前通用入口与图标共用严格准入，没有另一个更宽松的 Canvas profile。

## 性能与资源预算

- 规范化：每源 ≤1 MiB，深度64、节点4096、路径复杂度65536；源估算成本按字节数32倍、最低1 KiB。内联样式每元素最多 4 KiB、32 条声明。
  没有内联声明的 SVG 直接借用原来的字节，无需复制全文。
- 网格：≤65536顶点、196608索引，紧凑输出最多约1.5 MiB；总展平段4096、单 path 512、
  段对检查131072、候选交叉2048，描边另限制分辨率/宽度/miter。
- 渐变：最多256份、每份256色标、总计4096色标、4096保序区段；参数与色标计入缓存。
  逆变换系数/坐标绝对值≤10000，径向半径大于1/4096且≤10000，避免片元运算溢出；超限明确失败。
- 几何误差：以缩放档位上界换算0.25物理像素；内部仿射变换使用保守最大放大量。
- CPU 网格缓存：默认32 MiB、最多256项；仅淘汰未被帧引用的结果，在用结果仍计账；如果可淘汰项不足以容纳新网格，保留原缓存并返回错误。
- 缓存以 Weak 保留源身份，旧规范化树可释放，旧帧几何仍有效。GPU 预算由 render 独立维护。
- 光栅：通用输出最长边4096且≤4M像素；图标调用方继续限制512。输出 straight sRGB RGBA8。

预算不等于硬实时保证；三角化库临时工作内存、运行时间不能仅用输出字节数推断。
首批实验页和蓝图每次只准备一个可见来源，无后台队列或通用多来源调度器。

## 验证与设计

`cargo test --locked -p cell_graphics`；共享路径另执行 wasm32 检查。
测试覆盖 SVG 语义、恶意复杂度、缓存旧帧、帧追加/分离/回滚引用。
[实施计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/canvas-svg-implementation-plan.md)、[ADR-0026](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0026-cpu-graphics.md)。
[渐变交付与验证](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/svg-gradient-acceptance.md)。

## 外部图像引用

`paint_image::ExternalImageId` 是不可序列化、不会复用的进程内标识。
`PaintImage::External` 与 Vector/Raster 共用 UiMesh 图像表和保序索引流；append、split、
compact 仅重映射表索引，不改变外部身份。此协议不包含像素、设备或纹理句柄。
渲染宿主在真正绘制时解析当前绑定，允许首次延迟注册和相同 ID 的纹理更新。
