# Nine-slice / 一般图元 / 阴影祖先 clip 独立补修

基线 `b1eb941cee044fc3685393d94faa4e579d4b3858`。本阶段生产与测试源码已冻结，未由本代理提交，未操作 Native GUI。
原 `5fafb2ae` 普通图元裁剪阶段与历史证据保持原样；本报告是后续补齐。

## 已确认的问题

1. `add_nine_slice_grid` 完全在clip外仍追加共享16顶点、48/54索引。
2. 一般polygon fill/AA、开放折线及path contour仍可把完全clip外的几何写入mesh。
3. `Renderer.draw_polygon_with_shadow` 与mixed-corner圆角阴影fallback调用无clip的Builder入口，丢失当前祖先clip。
   ScrollView会在平移后补上外层viewport，因此只测该外层会漏报；内容内部更窄的clip仍会丢失。

before使用真实公开Renderer + ScrollView + content内更窄push_clip，polygon/mixed-corner、部分/完全clip外、offset0/10共8组合全部失败。
旧阴影只保留外层viewport，完全在内部clip外但仍位于viewport内的阴影仍有mesh；回归没有按Widget bounds剪掉render。

## 最窄修正

- Nine-slice对全部row/column坐标的实际AABB判断，保留非单调内部坐标进入clip的情况与无clip原契约。
- polygon fill在规范化后的真实填充点判定；AA在已经算出的inner/outer outline判定。
- classic open stroke按每段真实8个角点跳过无效append，端帽按该helper实际outer radius的圆包围盒；不是按miter宽度猜测。
- 连续AA开放线复用当前算法实际miter生成的4点row作判定/发出，不重新flatten、不改miter、端帽、AA或索引算法。
  有clip时使用一次临时outline；无clip不新增该outline缓存。临时outline的代价是32B/输入点，函数退出释放，不增加长期缓存。
- Path保持原坐标/宽度/clip校验、contours展开、预算和错误路径，只复用现有fill/stroke append入口的剔除。
- 新增显式 `add_polygon_shadow_with_clip` / `add_rounded_rect_shadow_with_clip`，填充与blur环都携带相同clip。
  老无clip API及公开tessellate入口委托None保留契约；阴影原顶点/颜色/环算法不变。
- Renderer正式入口传递当前clip，包括mixed-corner分支；ScrollView外层补剪继续保留，内部更窄clip不再丢失。
- Widget traversal、布局、mark_clean、文本/AX、项目Command/权限与依赖均未修改。

## 同输入实际计数

| 完全clip外输入 | before顶点/索引 | after顶点/索引 |
| --- | ---: | ---: |
| Nine-slice不填中心 | 16 / 48 | 0 / 0 |
| Nine-slice填中心 | 16 / 54 | 0 / 0 |
| Polygon fill | 3 / 3 | 0 / 0 |
| Polygon AA | 9 / 21 | 0 / 0 |
| Open Flat / Round / Square | 16/36、70/252、16/36 | 全部0 |
| Open AA Flat / Round / Square | 12/36、66/252、12/36 | 全部0 |
| Closed path fill/stroke | 3 / 3 | 0 / 0 |
| Cubic path Round stroke | 118 / 360 | 0 / 0 |

上述两组共357顶点、1137索引→0；CPU payload 24540B→0，按现有68B GPU Vertex ABI的编译流28824B→0。
CPU payload不含Vec容量/元数据；编译流是现有ABI展开，不当作实测GPU执行时间。

真实ScrollView的部分阴影保持polygon9v/21i、mixed-corner147v/435i，当前clip元数据精确变为内层clip并随offset正确平移；
完全clip外的四组合全部0。before8组合全失败→after8组合全通过。
所有before计数来自真实失败回归，不是模拟expected值，原日志与SHA见 `clip-followup-report.json`。

## 验证

- graphics全库 **68/68通过**：61 lib + 3 external_images + 2 paint_images + 2 public_api。
  覆盖非单调nine-slice、部分/极端stroke、急角miter、仅Round/Square cap进入clip、所有原公开/无clip API与预算回归。
- EUI全lib **650通过、0失败、1既有ignored**，69.92s；新增ScrollView内层阴影和所有clip/capture/translation、语义、输入、布局、控件消费回归通过。
- 串行、排他真实 **Apple M4 / Metal 6/6通过**，44.59s。保持原image_raster五项语义，新第六项实际回读polygon/mixed-corner shadow：
  clip内白色可见、clip外黑色，完全屏外mesh为空、GPU提交三角形和mesh上传字节均0，包含无wgpu validation error断言。
  GPU与material agent明确互斥，结束后已释放窗口；没有与新Native交互验收并行。
- scoped rustfmt与diff检查通过。正式总README/正式证据页由Root整合，本代理未修改。
- 这是库路径真实运行与像素验收；最终Cell新包、Web编译和无构建竞争的Native滚动/切换验收由Root另列，不能用此代替。

## 文件与原始证据

需stage：`graphics/src/paint.rs`、`graphics/src/paint/clipping_tests.rs`、`graphics/README.md`、
`eui/src/renderer.rs`、`eui/src/renderer/shadow_clip_tests.rs`（新文件）、`eui/README.md`、`render/tests/image_raster.rs`。

同目录保留 `nine-slice-before.log`、`generic-clip-before.log`、`shadow-clip-before.log`、
`clip-followup-graphics-after.log`、`shadow-clip-after-counts.log`、`clip-followup-eui-after.log`、`clip-followup-gpu-after.log`。
