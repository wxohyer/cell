# 普通 UI 图元 clip 外无效 mesh 补修

基线 `31b308a5689350935b23ae45d37a528f9c37bf36`。生产仅修改 graphics，已冻结，未提交、未操作 Native UI。

## 事实与最小边界

`Renderer::render_widget`不根据Widget bounds省略render，这是保留越界子绘制与正常mark_clean/绘制确认的正确边界。
但原 `UiMeshBuilder::add_rect_with_clip`、sampled quad、analytic圆角/阴影及glyph会把完全clip外内容直接追加至mesh；
`finish`只返回mesh，`render::compile_ui_mesh`完整搬运这些顶点/索引并展开全部glyph，直到片元shader才discard。

真实PaletteRows对expanded内容逐Card调用render；Card背景analytic fill、屏外未准备图标的fallback矩形stroke、两行文字仍走上述路径。
其500px实际fixture已由另一代理确认存在屏外Card；本补修未冒称量化了该fixture总Card数。

本阶段在primitive入口按实际即将发出的几何外缘做保守判定，不修改Widget traversal、布局或清债：

- rect仅对fill自己的rect独立判断，不用逻辑rect一并剪掉可能向外伸出的stroke。
- sampled quad使用自身rect；analytic rounded使用现成outer（含AA和stroke）；shadow使用spread/offset/blur+1之后的outer。
- closed stroke先计算outer、inner、outer/inner fringe，联合所有实际顶点AABB判断；不用width/2猜测。原顶点属性、索引、环顺序、stroke kind与AA数值保留。
- glyph按自己的quad min/max与clip判断；`add_text_quad`共享此入口。TextLayout与字体准备仍照常执行，不以mesh字形数量作为文本语义。
- touching edge、部分相交、未确定/非有限bounds和无clip的capture保守保留；现有source-space inverse clip使translation/正缩放后的可见内容不被误剪。

closed stroke的两份fringe临时Vec同时参与判定，避免二次offset计算；相比原先逐份追加，其临时生命周期最多重叠多一个ring，
没有增加长期缓存。在一般polygon/path的预三角化、开放stroke、retained mesh append阶段未增加宽泛重构。

## 确定性同输入计数

`primitive-clipping-before.log`来自未修复实现，单条回归真实失败；`primitive-clipping-counts-after.log`来自冻结实现。

| 完全clip外输入 | before顶点/索引/glyph | after顶点/索引/glyph | before CPU payload | before GPU编译流 |
| --- | ---: | ---: | ---: | ---: |
| rect fill | 4 / 6 / 0 | 0 / 0 / 0 | 248 B | 296 B |
| sampled quad | 4 / 6 / 0 | 0 / 0 / 0 | 248 B | 296 B |
| analytic fill + stroke | 8 / 12 / 0 | 0 / 0 / 0 | 496 B | 592 B |
| analytic shadow | 4 / 6 / 0 | 0 / 0 / 0 | 248 B | 296 B |
| Middle closed stroke | 16 / 72 / 0 | 0 / 0 / 0 | 1184 B | 1376 B |
| Inside closed stroke | 12 / 48 / 0 | 0 / 0 / 0 | 864 B | 1008 B |
| Outside closed stroke | 12 / 48 / 0 | 0 / 0 / 0 | 864 B | 1008 B |
| glyph | 0 / 0 / 1 | 0 / 0 / 0 | 52 B | 296 B |
| text quad | 0 / 0 / 1 | 0 / 0 / 0 | 52 B | 296 B |
| 合计 | 60 / 198 / 2 | 0 / 0 / 0 | 4256 B → 0 | 5464 B → 0 |

CPU payload按实际Rust size_of计量，不含Vec容量/元数据；GPU编译流按现有repr(C) GpuVertex 68B及glyph展开4顶点/6索引计算，
不是独立采集的GPU传输计数或执行耗时。逐case数据与日志SHA保留在 `primitive-clipping-report.json`。

## 文本语义与验证

`eui/src/widgets/scene/semantics.rs::build_tree`沿Widget与semantics_children构造完整活动语义树，不按clip删除节点；
`Label::semantics`直接取self.text，`TextInput::semantics`直接取self.text和selection，`Select::semantics`直接clone完整option.label。
macOS AX TextRun与UTF-8 offsets来自SemanticsNode.value；ScrollIntoView使用语义节点bounds，不读UiMesh.glyphs。

- graphics全库：57 lib + 3 external_images + 2 paint_images + 2 public_api = **64通过**。
- 新回归验证部分相交quad、仅AA fringe触达、shadow外延触达、三种StrokeKind及40px超大Inside内环，完整比对保留下来的顶点/索引/glyph/primitive/draw ranges；无界capture和部分glyph保持。
- `render --test image_raster`真实GPU：**5/5通过**，Apple M4/Metal，18.03s，含alpha/旋转/clip/painter order、empty恢复、独立条目与128MiB预算拒绝/保活。
- EUI全lib原始结果：**648通过、1旧断言失败、1ignored**，日志原样保留。唯一失败为Select长标签回归强切mesh.glyphs[..60]，现在仅17个可见glyph（包含独立箭头）而越界。
  Root负责仅cfg(test)更新：按文字槽clip识别label与arrow、单行/可见交集/clip不变、完整60字符label/value/semantics.value保留；本代理未改EUI。
- EUI已通过inverse source clip、unclipped retained capture、translation/zero-delta clip、scroll translation、virtual ScrollIntoView、文本/Select语义、焦点/IME等原回归；最终EUI与调用方整合结果由Root补录。
- scoped rustfmt/diff检查通过；Web编译与最终Native验收由Root完成。未以编译或GPU回读代替Native体感验收。
