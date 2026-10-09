# Cell Blueprint refactor icons v1

- 状态：`implemented`
- 最后更新：2026-10-07
- 目标平台：Desktop / Web；本轮仅正式图标包与设计交付
- 画布：默认 24 × 24；独立光学源 16 × 16
- 评审画布：1200 × 1728 SVG；HTML 可响应窗口宽度
- 许可：`Cell-owned`；本轮原创 SVG，无外部图标或生成式位图
- 规范：[设计工作区](../../README.md)、[Cell 图标系统](../../components/cell-icon-system/README.md)、[正式图标包](../../../icons/README.md)

用户已授权统一设计并直接完成资源集成。本状态表示源与内置包已集成，不能代表 Blueprint
功能实现、GUI 接入或目标平台视觉验收完成。

[打开主题与尺寸评审页](blueprint-refactor-icons-v1.html)；
[打开 SVG contact sheet](blueprint-refactor-icons-v1.svg)；
[机器可读映射](icon-mapping-v1.json)。

## 设计语言

默认源 24 px 使用 1.75 px 描边；16 px 使用原生 16 viewBox、1.5 px 描边、独立坐标与细节简化。
统一圆头与圆角连接、`currentColor` 单色、不嵌入业务状态色、文字、emoji 或位图。
正式 manifest 使用 `symbolic`，运行时由消费者着色。16 px 在 2× DPI 仍选 16 px 光学源。
24 px 源用于默认矢量画布；20/32 等无显式变体的尺寸遵循现有选择机制。
HTML 中 2× 样本展示光学源放大两倍，不声称已经完成真实设备 DPI 验收。

折叠/展开共用图容器与相反箭头；提取函数用选择边界到函数钩的转移。
变量使用括号包围值；注释使用带文字行的气泡边界，与执行节点区别。
普通重路由为连线上的空心点；命名重路由为带孔与短行的标签，16 px 减少细节。
六向对齐用参考边/中心轴和两个不同尺寸对象；分布用三个等距对象及间隙标记。
纯函数用等式菱形表达值变换；非纯函数用闪电及执行箭头表达执行效果。
纯度图标不能代替编译器对纯度的判断，须与 Pure / Impure 文本一起呈现。

## 复用与接入映射

正式包基线没有变量、注释或六向对齐引用，因此本轮新增 17 个缺失语义。
函数与自动布局保留原有 key、默认源和其他尺寸变体，仅更新/补齐 16 px 光学源。
自动布局仅用于自动排列，不能冒充单方向对齐或等距分布。
显示/隐藏复用眼睛两态，公开/私有复用解锁/锁定并配合文字；公开性不使用眼睛图标。
这四个既有 actions 引用新增 16 px 光学源，默认源、默认尺寸和身份保持兼容。

| 用途 | 稳定引用 | `cell_icons::builtin` 常量 | 变化 |
| --- | --- | --- | --- |
| Collapse to graph | `cell/editor/collapse-nodes` | `editor::COLLAPSE_NODES` | new |
| Expand graph | `cell/editor/expand-nodes` | `editor::EXPAND_NODES` | new |
| Extract function | `cell/editor/extract-function` | `editor::EXTRACT_FUNCTION` | new |
| Comment frame | `cell/editor/comment` | `editor::COMMENT` | new |
| Variable | `cell/editor/variable` | `editor::VARIABLE` | new |
| Reroute | `cell/editor/reroute` | `editor::REROUTE` | new |
| Named reroute | `cell/editor/named-reroute` | `editor::NAMED_REROUTE` | new |
| Align left | `cell/editor/align-left` | `editor::ALIGN_LEFT` | new |
| Align centers X | `cell/editor/align-center-x` | `editor::ALIGN_CENTER_X` | new |
| Align right | `cell/editor/align-right` | `editor::ALIGN_RIGHT` | new |
| Align top | `cell/editor/align-top` | `editor::ALIGN_TOP` | new |
| Align centers Y | `cell/editor/align-center-y` | `editor::ALIGN_CENTER_Y` | new |
| Align bottom | `cell/editor/align-bottom` | `editor::ALIGN_BOTTOM` | new |
| Distribute horizontal | `cell/editor/distribute-horizontal` | `editor::DISTRIBUTE_HORIZONTAL` | new |
| Distribute vertical | `cell/editor/distribute-vertical` | `editor::DISTRIBUTE_VERTICAL` | new |
| Pure function | `cell/editor/function-pure` | `editor::FUNCTION_PURE` | new |
| Impure function | `cell/editor/function-impure` | `editor::FUNCTION_IMPURE` | new |
| Function | `cell/editor/function` | `editor::FUNCTION` | reuse / optical 16 |
| Auto layout | `cell/editor/auto-layout` | `editor::AUTO_LAYOUT` | reuse / optical 16 |
| Show | `cell/actions/visibility` | `actions::VISIBILITY` | reuse / optical 16 |
| Hide | `cell/actions/hidden` | `actions::HIDDEN` | reuse / optical 16 |
| Public access | `cell/actions/unlock` | `actions::UNLOCK` | reuse / optical 16 |
| Private access | `cell/actions/lock` | `actions::LOCK` | reuse / optical 16 |

产品菜单、节点、Inspector 应共享上述正式常量；不能读取本目录的 HTML/SVG 或重新内嵌 path。
先注册 `cell_icons::builtin::pack()`，再通过已有 `IconRef` 接入路径消费。
本轮不修改 frontend、app、editor、Blueprint 定义或运行语义。

## 评审文件与验收

HTML/SVG 是从正式包读取并内嵌的可审查快照，避免独立设计源冒充运行时来源。
HTML 支持深浅底色、普通/强调/禁用着色，以及原尺寸和 2× 光学样本。
[generation 脚本](generate-review.py)读取正式 manifest 与[映射](icon-mapping-v1.json)重建这两个快照：

```bash
python3 design/products/cell-blueprint-refactor/generate-review.py
python3 scripts/generate_icons.py --check
CARGO_TARGET_DIR=/Volumes/App/codex/cell-blueprint-refactor/target CARGO_BUILD_JOBS=2 cargo test --locked -p cell_icons --features builtin,test-fixtures
```

限定测试覆盖正式包加载、所有图标 16/20/24/32/48 与 1×/2× CPU 光栅化、资源契约与矢量来源。
日志与专用构建缓存位于 `/Volumes/App/codex/cell-blueprint-refactor`；不使用主构建 target。
真实 Blueprint GUI、菜单交互、屏幕 DPI 与 Web 的验收由消费方集成阶段执行。

## 既有静态引用校正

基线 `app/cell_editor/ui/cell_editor.eui.xml` 引用 `cell/resources/prefab-3d`，而正式图标为
`cell/resources/prefab`。本轮增加包内 alias `resources/prefab-3d -> resources/prefab`，
复用同一 Prefab SVG、不新增语义或 Rust 常量；应用 XML 保持不变。这使正式生成器能够校验全部静态引用。

## 已批准使用规范与独立视觉检查

[正式图标使用规范](../../../docs/product/ui/blueprint-refactor-icons.md)为 `approved`，定义图标/字体尺寸、
角色复用、状态着色、标签要求与验收边界。
[独立视觉检查记录](visual-verification-v1.md)覆盖完整 contact sheet、全部 23 项的原生 16 px 栅格及
4× 像素放大、深浅背景和三种着色状态。旧 Quick Look 方形缩略图截断下部，完整证据使用重新渲染的 PNG。
设计状态维持 `implemented`；离线视觉检查不代表 Blueprint GUI、真实字体或设备 DPI 已通过验收。
