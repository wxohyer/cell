# EUI 性能架构

本文定义 EUI 常规帧的性能契约。它描述已实现的行为，不把后续设想写成现状。

## 帧级失效

Widget 只通过 `WidgetInvalidation` 报告三种状态：

- `Clean`：布局和绘制输出均可复用；
- `Paint`：跳过布局，只更新绘制；
- `Layout`：重新 measure/arrange，随后更新绘制。

状态改变但动画尚未进入 active 的 Widget 会推进一次，以便建立新动画目标；后续动画帧
通过 Scene 持久化的 active Widget 注册表，只按 Widget 索引路径调用 dirty 或
`needs_frame()` 的 Widget；真正 idle 的输入直接返回缓存帧，不扫描 Widget 树。容器的
`visit_children` 是 Scene 完整遍历子树的唯一入口。尺寸、结构、浮层集合或焦点作用域
变化必须在同一事务中提交相应失效，不能依靠下一次指针事件偶然修正。

`visit_children_mut` 只用于沿既有路径路由和遍历，不能调用会标记结构变化的公开
`children_mut` API。否则一次叶节点 Paint 会把 VBox/HBox 祖先错误升级成 Layout。

已知不改变 Widget ID 或子树结构的高频状态更新可以使用
`UiScene::with_widget_mut_preserving_structure`。该路径保留稳定路径索引，由目标 Widget
报告 Paint/Layout invalidation；增删子节点、替换 ID 或改变结构时仍必须使用普通
`with_widget_mut`，确保索引重建。

## CPU Mesh 保留

`UiScene` 拥有最终 `Arc<UiMesh>`。没有失效时，`UiFrame` 与 `UiRuntime::render` 只克隆
Arc，不复制 vertex、index、glyph 或诊断 range。普通子树变化时重建最终 mesh；Portal
浮层动画则把静态场景保存为 checkpoint，每帧截断上一次浮层尾部并只追加新的浮层 mesh。
Portal owner 集合变化会强制重建静态部分，避免层级、命中、焦点和绘制生命周期分离。
高频诊断面板使用 `PassThrough` Portal：指标刷新只截断并追加浮层尾部，不能通过普通
Label binding 每隔固定时间重建完整基础场景。
Scene 的保守输入路由失效不等于 mesh 变化。静态 base、完整浮层栈／原 descriptor、
owner 活动子树、焦点作用域和字体／图片／图标资格均未变时，直接复用已经合成的最终
Arc，不对它执行 copy-on-write、截断或重新追加静态 Portal。`UiFrame.mesh_changed` 与
`mesh_rebuilt` 反映是否实际重合成；cursor、焦点、IME 与 Action 输出继续按完整输入路径处理。
变化判断比较有界浮层／焦点／资源元数据，不逐帧比较整个 mesh 的顶点／字形内容。
显式 `EventContext::request_paint` 与保守路由观察分开处理：当前帧保留请求者身份；
基础树来源真正重绘 base，Portal 后代来源重绘所属浮层并继续复用 base。自定义控件即使
未保留 `is_dirty` 标记，显式 Paint 请求也不能被最终 mesh 复用判定吞掉。

Drawer 在进入边界安排一次最终内容矩形，动画阶段仅平移 Portal mesh 并更新遮罩透明度；
退出到完全折叠时再请求一次布局以同步 Overlay 与焦点索引。应用处理 Action 后改变动画
目标时，宿主还会读取 `UiRuntime::needs_frame()`，避免使用改变前的 `UiFrame` 状态错误休眠。

`RetainerPanel` 仍用于显式隔离昂贵业务子树；它不是修复普通 Widget 性能的必需包装器。
所有常规缓存都必须在无 Retainer 时成立。
屏外或隐藏的 Retainer 未在当前帧绘制时，只保留内部缓存重绘债；这笔债不报告 Scene 的
Paint 失效，也不让无视觉变化的指针移动重建基础 mesh。滚动／重新显示所触发的正常绘制
仍检查该缓存债及字体、图片、图标资格，暴露时更新缓存，保留原控件与草稿身份。

即时 `UiScene::render` 与显式 `mesh_snapshot` 在一次布局后只准备一遍浮层几何；纯 Paint
变化仍准备一次。真正的根布局会退休静态 base checkpoint，不能因容器在安排后已消费
Layout 标记而复用上一轮的几何或可见性。诊断快照若改变了真实布局尺寸，会同时使原 live mesh 失效，避免随后
同尺寸 render 错误复用旧尺寸网格。TabView 的颜色／悬停／按下反馈报告 Paint，切换活动页
仍报告 Layout 并更新活动输入／焦点路径。

## GPU 合批与增量上传

EUI 保留 `UiMesh::draw_ranges` 作为 CPU painter order 和导出信息。render 把分离存储的
geometry indices 与 glyph quads 编译为一条相同顺序的 GPU index stream。常规模式使用
一个 pipeline 和预绑定的 font/image atlas，因此每个 UI pass 为一个 batch/draw call。
Wireframe、overlay debug 和可选网格属于显式诊断 pass，不纳入这个单批契约。

vertex/index buffer 使用二次幂容量复用。内容未变时写入 0 字节；长度相同只写首尾公共
区间以外的连续变化区，长度改变则从第一个变化元素写到新结尾。`UiRenderStats` 的
`mesh_upload_bytes` 是 CPU 提交给 queue 的实际字节数，不是 buffer 容量。

## 字体、图片与常用几何

字体布局缓存按文本、字号、行高和后备字体链区分。整段单行结果记录字形 advance 和光标
边界所需的物理宽度。后续约束容得下该段时复用同一条目，其余结果按最大宽度缓存。
缓存保存原点为零的布局，调用处只平移 glyph。Glyph raster cache 与布局缓存分离，atlas 扩容时会清除布局
缓存，避免旧 UV 被继续使用。字体及图片 atlas 用合并脏矩形上传，扩容才上传完整纹理。

普通统一圆角矩形、描边与阴影用一个 analytic SDF quad，由 UI shader 计算边缘；只有
混合圆角等非统一形状回退到 CPU tessellation。这降低卡片、按钮和浮层的大量顶点生成，
同时保持裁剪、透明混合与现有 atlas pipeline 不变。

`FrameContainer` 区分 Paint/Layout 失效。fill、stroke color、rounding、shadow 和 alpha
更新不得触发布局；Margin 与 stroke width 才改变内容几何。约束小于 Frame 总边距时，
各层矩形按轴折叠为零尺寸，避免异常几何进入 Mesh。

NineSlice Image/Frame 使用 4×4 共享网格，而不是九个重复 quad：完整中心为 16 vertices /
54 indices，关闭中心为 16 vertices / 48 indices，并保持一个 primitive range。它只用于复杂
皮肤，不替换普通 analytic Frame；图片资源仍通过现有 image atlas 合批和增量脏矩形上传。

可选 `SdfNineSlice` 从 atlas alpha 通道恢复有符号距离，range 随 atlas entry/声明式资源保存；
fill、stroke、glow 分别是 16 顶点 grid pass，并与普通图片共享 pipeline/bind group。UI shader
用距离导数而不是固定纹理 alpha 做 AA。SDF 路径不会替代普通 analytic Frame，只有复杂且
需要缩放的单色皮肤才承担纹理采样与额外 pass 成本。

Frame mesh 基准命令为 `cargo bench -p eui --bench frame_render`。2026-08-26 的本机 1000
Frame 样本中，analytic fill+stroke+shadow 为约 65.6 µs、单 pass NineSlice 为约 68.0 µs，
而 SDF fill+stroke+glow 三 pass 为约 326.7 µs。该结果只衡量 CPU mesh 生成，不是 GPU
timestamp；它确认 NineSlice 可作为接近 analytic 的复杂皮肤路径，同时 SDF 多 pass 必须
保持显式 opt-in。

## 观测口径

`UiFrameTimings` 记录 layout、interaction、mesh、访问节点数、实际推进 Widget 数、布局
次数、是否重建 mesh、是否复用静态 base mesh。`UiRenderStats` 记录 draw call、CPU paint
range、GPU batch、顶点/索引/primitive、提交三角形、mesh 上传字节与 atlas 上传字节。
这些都是 CPU 阶段或提交计数，不是 GPU timestamp，也不能单独证明视觉流畅度。

性能修改至少验证：

1. `ui_showcase/steady_frame` 的历史兼容帧；
2. `ui_showcase/settled_idle_frame` 的干净帧；
3. `ui_showcase/drawer_animation_12_frames` 的 Portal 动画；
4. 常规渲染 draw call 为 1；
5. Desktop 与 Web 的实际视觉、浮层、滚动、焦点和动画行为。

基准命令与报告规则见[性能基准测试](../../docs/development/debugging-and-performance.md#性能基准)。
