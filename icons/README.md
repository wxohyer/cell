# cell_icons

平台无关的图标包、分类、稳定引用、SVG/PNG 光栅化和有界 CPU 缓存。
只依赖 Cell 的 `cell_graphics` 共享 CPU SVG 后端，不直接依赖 EUI、math、GPU、存储或项目领域。SVG 使用
[resvg](https://docs.rs/resvg/)，关闭字体、系统字体和外部位图支持；精确版本以
[workspace manifest](../Cargo.toml) 和 [Cargo.lock](../Cargo.lock) 为准。

共享源文件位于 [Cell 图标包](packs/cell/manifest.json)，由应用启用 `builtin` feature 并显式注册。
EUI 只依赖机制；来源加载由 `IconPack::from_manifest` 的字节回调提供。
包头仅接受 `schema_id = cell.icon_pack` 和版本 1；缺失或错误的身份、版本在任何来源读取前拒绝。
Orbit、PlanarMove、Fly 三个 Camera Controller 使用自有 SVG，均包含 24 与 16 逻辑像素版本。

原 `eui/assets/icons/` 的 40 个 SVG 已按类别迁入 `packs/cell/assets/`，包括 Cell 小图标
系统 v1 的 39 个图标和公共项目身份缩略图。当前包包含 4 个方向/收起状态引用，其中 Project Browser
与 Hierarchy 的文件夹、展开文件夹、蓝图场景、UI 场景和 3D 场景提供专用尺寸变体。
这里是运行时唯一正式源；
[设计目录](../design/components/cell-icon-system/README.md)保存评审快照，应用不读取它。

```rust,ignore
let mut registry = cell_icons::IconRegistry::default();
registry.register_pack(cell_icons::builtin::pack()?)?;
let icon = cell_icons::builtin::actions::SAVE;
let pixels = registry.prepare_raster(&icon, 32, 32, 16)?;
```

`IconRef` 是命名空间内的稳定身份，例如 `cell/actions/save`；`category`、标签和文件
路径用于组织，不代替身份。`IconSize` 提供 16/20/24/32 逻辑像素规格；光栅请求独立给出
实际像素宽高，按逻辑尺寸选择源变体。文件夹与三类场景图标提供 16/20/32/48 逻辑像素
变体，24 使用默认源；模型与预构建提供 16/20 变体。16 像素布局在 2× DPI 仍使用 16 像素光学校正源。未指定变体的尺寸使用
默认 SVG 缩放，缩放不会自动改写描边宽度或完成小尺寸视觉校正。

| 场景 | 稳定引用 | Rust 常量（`cell_icons::builtin` 下） |
| --- | --- | --- |
| 收起文件夹 | `cell/navigation/folder` | `navigation::FOLDER` |
| 展开文件夹 | `cell/navigation/folder-open` | `navigation::FOLDER_OPEN` |
| 视口模式（线框、白膜、材质、光追） | `cell/editor/view-{wire,clay,material,trace}` | `editor::VIEW_*` |
| 模型控制面板 | `cell/editor/model-control` | `editor::MODEL_CONTROL` |
| 模型层级面板 | `cell/editor/model-hierarchy` | `editor::MODEL_HIERARCHY` |
| 模型网格节点 | `cell/editor/model-mesh-node` | `editor::MODEL_MESH_NODE` |
| 动画资源 | `cell/resources/animation` | `resources::ANIMATION` |
| 音频资源 | `cell/resources/audio` | `resources::AUDIO` |
| 蓝图场景 | `cell/resources/blueprint-scene` | `resources::BLUEPRINT_SCENE` |
| UI 场景 | `cell/resources/ui-scene` | `resources::UI_SCENE` |
| 模型（立方体、球和圆锥） | `cell/resources/model` | `resources::MODEL` |
| 3D 场景（山景与地面） | `cell/resources/scene-3d` | `resources::SCENE_3D` |
| 预构建（叠层拼图） | `cell/resources/prefab` | `resources::PREFAB` |

这些 Symbolic 图标由消费者统一着色；树与列表使用 16，Asset View Tiles 使用 48。
场景文件身份图标不替换领域子节点的实体、组件、Widget 或蓝图节点语义。

## 编辑器设计资源

[设计导入映射](packs/cell/design-imports.json)记录 UI V2、Scene、Blueprint 和三种 Hierarchy
设计资源的稳定引用、来源包与导入源 SHA-256。保留 31 个既有 UI 引用；Scene 的 group 复用
`cell/editor/hierarchy`，Blueprint 的 run/stop 复用 `cell/actions/play` 与 `cell/actions/stop`。
UI 与 Blueprint 的事件共用 `cell/editor/event`，不创建重复语义身份。新增 43 个语义图标与
4 个方向/收起状态引用，默认源为 24，附带设计交付中的 16/20 尺寸文件；这些文件中的描边
补偿或同比缩放不等于逐图小尺寸光学校正。

| 用途 | 稳定引用前缀与名称 | Rust 模块 |
| --- | --- | --- |
| 三种层级 | `cell/editor/scene-hierarchy`、`ui-hierarchy`、`blueprint-hierarchy` | `builtin::editor` |
| 场景工具 | `cell/editor/move`、`rotate`、`scale`、`transform`、`wireframe`、`axis` | `builtin::editor` |
| 三维对象与资源 | `cell/resources/camera`、`light`、`prefab`、`model`、`material`、`texture`、`animation`、`component` | `builtin::resources` |
| 蓝图节点 | `cell/editor/event`、`branch`、`delay`、`function`、`boolean` | `builtin::editor` |
| UI 控件 | `cell/widgets/canvas`、`panel`、`vbox`、`hbox`、`label`、`button`、`text-input`、`slider` | `builtin::widgets` |
| 布局收起/展开 | `cell/navigation/sidebar-left-closed`、`sidebar-right-closed`、`panel-bottom-closed`、`chevron-down` | `builtin::navigation` |

上述编辑器设计源采用 Cell-owned 许可与 Symbolic 着色；后续外部导入以各条 manifest 的许可字段及原 SVG 声明为准。
设计导入不代表对应交互功能已实现。
运行时仍只从正式内置包加载，不读取设计交付目录。

UI 编辑器设计模式使用 `cell/editor/design`（画布与铅笔），提供独立16px源，随主题统一着色。

UI 设计器的控件库、拖动预览和层级树共用 `frontend/ui/src/author_view.rs` 中的控件映射。
布局图标新增 `frame`、`anchor-panel`、`dock-panel`、`grid-panel`、`uniform-grid-panel`、
`wrap-box`、`scroll-view`、`overlay-panel`、`size-box`、`visibility`、`input-number`、`checkbox`、`switch`，均位于 `cell/widgets/`。
Frame 与 FrameContainer 复用 Frame；Canvas 与横纵 Box 的别名保留同一语义。
默认 24px 源采用 1.75 描边，16px 源采用 2.25（实际 1.5px）描边。
Grid 用不等分格线，UniformGrid 用等分格线；ScrollView 以独立滚动轨道区别通用容器。
未知扩展控件保留各入口原有后备图标。

## 可创作反馈控件图标

UI 前端为全部正式可创作 tag 使用可解析的嵌入图标。BorderBeam、ColorPicker、ProgressBar
分别使用 `cell/widgets/border-beam`、`cell/widgets/color-picker`、`cell/widgets/progress-bar`，
对应 `builtin::widgets::{BORDER_BEAM,COLOR_PICKER,PROGRESS_BAR}`。均为 Cell-owned 原创
symbolic SVG，提供24px默认与16px光学源；未知扩展 tag 仍使用原节点后备，不借用错误语义图标。
工厂注册/可创作发现和图标映射共同验证，新增正式 tag 后不能只绕过完整覆盖测试。

## Blueprint 重构图标

[Blueprint 重构图标 v1](../design/products/cell-blueprint-refactor/README.md)提供完整常量映射与深浅主题评审页。
正式包新增 17 个 `Cell-owned` / `Symbolic` 图标，默认 24 px 使用 1.75 px 描边，独立 16 px 源使用
16 viewBox 与 1.5 px 描边。新增稳定引用位于 `cell/editor/`，对应 `builtin::editor`：

| 用途 | 名称 | 常量 |
| --- | --- | --- |
| 图折叠/展开 | `collapse-nodes` / `expand-nodes` | `COLLAPSE_NODES` / `EXPAND_NODES` |
| 函数提取 | `extract-function` | `EXTRACT_FUNCTION` |
| 注释与变量 | `comment` / `variable` | `COMMENT` / `VARIABLE` |
| 重路由 | `reroute` / `named-reroute` | `REROUTE` / `NAMED_REROUTE` |
| 横向对齐 | `align-left` / `align-center-x` / `align-right` | `ALIGN_LEFT` / `ALIGN_CENTER_X` / `ALIGN_RIGHT` |
| 纵向对齐 | `align-top` / `align-center-y` / `align-bottom` | `ALIGN_TOP` / `ALIGN_CENTER_Y` / `ALIGN_BOTTOM` |
| 等距分布 | `distribute-horizontal` / `distribute-vertical` | `DISTRIBUTE_HORIZONTAL` / `DISTRIBUTE_VERTICAL` |
| 纯度标记 | `function-pure` / `function-impure` | `FUNCTION_PURE` / `FUNCTION_IMPURE` |

复用 `editor::FUNCTION` 与 `editor::AUTO_LAYOUT`，更新/补齐其 16 px 光学源；自动布局与六向对齐语义独立。
显示/隐藏复用 `actions::VISIBILITY` / `HIDDEN`；公开/私有复用 `actions::UNLOCK` / `LOCK` 并配合文字，
四个 actions 引用补齐独立 16 px 光学源。所有复用项保持既有身份、默认源和默认尺寸。
纯度标记配合 Pure / Impure 文本使用，不能作为编译器判定依据。运行时仅加载本包，不读取设计快照；
本轮资源集成不代表 Blueprint 编辑功能或 GUI 接入已经实现和验收。

## EUI 接入

场景参数化建模的 Plane、Cube、Circle、UV Sphere、Cylinder、Cone、Torus、Grid、Bezier/NURBS
曲线与圆及网格类别共13个独立图标位于 `cell/resources/mesh-*` 与 `cell/resources/curve-*`。
每个提供24px默认源及16px简化源；Curve类别复用Bezier曲线引用。菜单、层级和Inspector
共享正式引用，来源为[本轮Cell-owned设计](../design/products/cell-scene-parametric-modeling/icons/README.md)。
图标注册不等于相应编辑能力已经通过平台验收。

将注册表交给 `eui::IconResourceContext::shared`，通过 `UiScene::set_icon_resources`
或 `DeclarativeUiResources::with_icons` 装配。详细示例见 [EUI 注册图标](../eui/README.md#注册图标)。

| 消费方 | 入口与行为 |
| --- | --- |
| Icon | `Icon::from_ref`；声明式 `icon-ref` 和动态绑定，空字符串清空 |
| Menu / SubMenu | `with_icon_ref`；水平/垂直条目和弹出菜单按可见状态准备资源 |
| Collapse | `CollapseItem::with_icon_ref` / `set_icon_ref`；标题图标与展开箭头独立 |
| Tree | `TreeNodeIcon::Ref`；独立展开与类型槽位，可选 `expanded-icon-ref`；仅请求可见行 |
| Tab | `TabPage::with_icon` / `set_icon_ref`；页签隐藏、滚动和转移保留内容及图标 |
| ActivityBar | `ActivityIcon::Ref`；可见条目与拖动预览共享来源 |
| SideBar / ViewGrid / Workbench | 将引用传递给实际绘制控件，保留页面和拖动浮层状态 |

EUI 在 Renderer 借用图集前收集并准备资源，控件绘制只消费已准备的图像句柄。
CPU 光栅缓存和 EUI 图集绑定分别计账；源修订、设备像素倍率和图集身份参与资源失效。
图集预算与每帧准备数量可配置，默认每图集 16 MiB、每帧 64 次新准备；未完成请求继续
触发绘制。当前图集不回收单个图标槽位，频繁替换包或 DPI/尺寸切换会累积绑定直到预算
上限；CPU 缓存淘汰不会释放图集。图集销毁后，其派生绑定在下一次准备时按 Weak 生命周期
清理，也可显式调用 `prune_retired_atlases()`。宿主以实际设备纹理上限约束图集；提升预算
或图集容量后允许失败请求重试。缺失、超限或格式错误有诊断并显示后备图形。

## 维护

1. 在包 assets 的适当类别添加 SVG 或 PNG，记录来源及许可证。
2. 修改 manifest 的 name/category/tags/description/source/color_mode/default_size。
3. 执行 `python3 scripts/generate_icons.py`，提交清单、源文件和生成常量。
4. 执行 `python3 scripts/generate_icons.py --check` 与 `cargo test --locked -p cell_icons --features builtin,test-fixtures`。
5. 产品 XML 优先使用 `icon-ref`，不要把 SVG path 重新嵌入代码；生成器检查静态引用是否存在。
6. 运行 `cargo run --locked -p ui_showcase`，在图标页检查 16/20/24/32、深浅主题、真实 DPI
   与树展开、页签移动、Activity/Workbench 拖动；编译和测试不代替视觉验收。

新设计经批准后进入本包；源修订只维护本目录和生成常量，不要求同步改写设计快照或
`eui/assets/icons/`。设计版本归档与运行时资源维护是两种不同操作。

key 发布后不随类别和文件位置变化。重名注册失败；replace_pack 使用包修订前置条件，
先完整校验再原子替换，失败保留旧包。alias 仅包内且最多16层，无环并最终指向真实资源。
缺失图标由 EUI 显示后备图形；空字符串绑定表示主动清空。源文件修改需生成后重启，
显式运行时包替换不等同文件监听。

## 能力与预算

SVG 支持形状、路径、分组、变换、填充/描边、透明度、填充规则及原色渐变。
暂拒绝 text、use、clipPath、mask、filter、样式表、inline style、外部引用和嵌入位图；
不静默忽略这些特性。包加载阶段先校验并规范化，错误不会部分注册。
Symbolic 来源必须单色，输出白 RGB 和 coverage；Original 保留颜色。
PNG symbolic 需显式声明单色 mask。输出为 straight RGBA8，RGB 按 sRGB 使用。

源文件上限1MiB；SVG深度64、节点4096、路径复杂度65536；PNG最长边2048且解码不超过16MiB。
光栅最长边512。默认源/规范化记账和 CPU raster 像素各16MiB；raster 缓存同时最多4096项，
按原 LRU 同时满足像素与条目限制，避免大量小图使元数据远超像素体积；返回的旧 Arc 在淘汰后仍可用。
`RegistryLimits::raster_bytes` 仍只计缓存内的像素 payload，不代表完整 Rust heap 或进程 RSS。
规范化成本保守按源字节32倍计入，
PNG另计解码像素。PNG缩放采用浮点预乘，源临时缓冲最多约64MiB，另有受尺寸上限约束的
中间/目标缓冲；缓存容量不能当作导入瞬间峰值内存。清单先完整结构预检，再按路径去重加载；
累计载入字节上限16MiB，宿主resolver自身也须遵守单次读取预算。缓存以内容摘要、像素尺寸和颜色模式去重，不包含运行时主题 tint。
源资源及缓存没有 GPU 句柄；CPU淘汰不会释放 EUI 图集。

小图标继续输出光栅。画布通过 `vector_source(&IconRef)` 获取共享 `Arc<SvgDocument>` 和颜色模式，
再由 graphics 的有界 VectorCache 准备几何；默认设计源不随缩放选择光学变体。PNG 明确返回
NoVectorRepresentation，不自动转换。包替换后旧文档/几何引用仍有效，新来源不会冒用旧身份。
旧 EUI 直接 SVG 入口仍走 `cell_graphics::legacy` 的兼容实现，其能力不因新后端接入而改变。
二维图形与三维资源边界见
[总体方案](../docs/architecture/icon-and-graphics-system.md)。

决策见 [ADR-0025](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0025-icon-resources.md)，首期实施与验收见
[实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/icon-resource-management-plan.md)。

## 应用品牌图标

程序窗口、macOS 应用包与 Web favicon 使用独立的[应用图标资源](assets/app/README.md)，
包含用户提供的六份 SVG 原稿、平台派生图和可重复生成命令。

## UI 事件绑定状态

`cell/editor/event-bound` 使用定位框四角与指针，`cell/editor/event-unbound` 使用加号，
参照本轮用户提供的UMG事件面板截图绘制。两者是纯图标操作状态，附带16px描边变体，
由Inspector统一着色；事件本身仍使用已有 `cell/editor/event` 身份。

## Blueprint 流程控制图标

`cell/editor/` 下的 `switch-on-int`、`switch-on-string`、`do-n`、`do-once`、`flip-flop`、
`for-loop`、`for-loop-with-break`、`gate`、`multi-gate`、`sequence`、`while-loop`
为原创 Cell-owned Symbolic 图标，各提供 24 px 源和独立的 16 px 光学源。
数字与对话框区分开关输入，转臂表示门控，回环和离开回环的箭头区分普通循环与可中断循环。

## Blueprint 输入类型图标

`cell/editor/input-keyboard`、`cell/editor/input-mouse`、`cell/editor/input-gesture`
分别用键盘、鼠标和双点捏合手型表示输入类型，对应
`builtin::editor::{INPUT_KEYBOARD, INPUT_MOUSE, INPUT_GESTURE}`。三个图标均为
Cell-owned 原创 Symbolic SVG，采用 24 px 默认源和 16 px 独立尺寸源，颜色由消费者提供。

## 项目设置图标

项目设置导航使用 `cell/editor/project-info`（折角资料页）和
`cell/editor/project-entry`（进入目标的箭头），分别对应基本信息和项目入口。
默认 24px 源采用 1.75px 圆角描边，16px 变体采用等效 1.5px 描边；
均为本项目原创、Cell-owned、Symbolic 图标，颜色由控件主题提供。
16px 变体只调整描边，不宣称完成逐图光学校正。

项目标记可复用以下四个来源，不覆盖模型、预览或原项目身份缩略图的既有资源：

| 标记 | 稳定引用 | Rust 常量（`cell_icons::builtin` 下） |
| --- | --- | --- |
| 立方体 | `cell/resources/mesh-box` | `resources::MESH_BOX` |
| 书本 | `cell/resources/project-book` | `resources::PROJECT_BOOK` |
| 模拟实验 | `cell/resources/project-simulation` | `resources::PROJECT_SIMULATION` |
| 演示 | `cell/editor/preview` | `editor::PREVIEW` |

设置页签、项目文件夹与保存继续复用 `cell/editor/settings`、
`cell/navigation/folder`、`cell/actions/save`。标记是界面展示选择，
不表示资源类型改变；项目元数据的存储与校验属于项目层。

## 既有静态引用校正

基线 `app/cell_editor/ui/cell_editor.eui.xml` 引用 `cell/resources/prefab-3d`，而正式图标为
`cell/resources/prefab`。本轮增加包内 alias `resources/prefab-3d -> resources/prefab`，
复用同一 Prefab SVG、不新增语义或 Rust 常量；应用 XML 保持不变。这使正式生成器能够校验全部静态引用。

Blueprint 重构图标的消费方遵循[已批准使用规范](../docs/product/ui/blueprint-refactor-icons.md)，
其中定义 16/24 px、字体角色与字号、状态着色及标签要求。
[独立视觉检查](../design/products/cell-blueprint-refactor/visual-verification-v1.md)是离线设计证据，不代表 GUI 验收。

帮助菜单使用用户提供的 SVG：`cell/status/documentation` 对应 Cell 文档，
`cell/status/about` 对应关于 Cell Editor（来源 `helper.svg`）。保留 20px 几何与 1px 描边，
移除浏览器导出的冗余样式并使用 Symbolic 主题着色。

输出面板及“输出控制台”菜单共用 `cell/editor/output`，来源为用户提供的
`changelog.svg`，保留 20px 几何与 1px 描边，使用 Symbolic 主题着色。

Project Browser 活动栏入口和面板标签使用 `cell/editor/project-browser`（文件夹＋蓝图节点连线）。
正式 SVG 由[已确认的 Figma 设计](https://www.figma.com/design/FCdadbjAoWd3dtdoyUXgUf?node-id=3-31)
直接导出，仅清理运行时 SVG 校验不支持的根元素 `display:block` 样式及无引用的图层 ID（几何不变），默认 20px，附带 16/24px 源；16px 版本有描边补偿。使用 Symbolic 主题着色。
项目资源本身继续使用独立的项目身份缩略图。

菜单图标使用 `cell/menu/` 前缀：`grid-2x2`、`folder-plus`、`sparkles`、`library`、
`plug`、`bolt`、`magnifying-glass-chart`、`rocket`、`diagram-project`。
Rust 常量位于 `builtin::menu`，默认 24px，提供 16/20/32px 等比尺寸源；均按 Symbolic 主题着色。
原始素材、来源及许可说明保存在[设计来源清单](../design/components/cell-icon-system/menu-candidates-v1/sources.json)。
Showcase 的 Icons 页面点击“菜单图标”可集中查看这 9 项，并切换尺寸、查看来源和复制引用。

函数图标采用已确认的 B 方案：`cell/editor/function`、`function-pure`（菱形内 ƒ）、
`function-async`、`instance-variable`；默认 24px，另有 16/20px 源。`function-impure` 保留旧引用，
使用普通同步函数的新造型；通用 `variable` 仍用于局部变量，避免与实例成员混淆。
来源和规范化记录见[函数图标 B 方案](packs/cell/function-icons-b.json)。
Showcase 的 Icons 页面点击“函数与变量”集中展示四项，可切换尺寸并复制引用。

TimePicker 使用 `cell/widgets/clock`（`builtin::widgets::CLOCK`），为本项目原创、
Cell-owned、Symbolic 圈形时钟，默认 24px 源采用 1.75px 圆角描边，16px 源采用
等效 1.5px 描边并保留两根指针。颜色由控件主题提供。

## Inspector 拉伸对齐

`cell/editor/align-stretch-x` 与 `align-stretch-y`（`builtin::editor::ALIGN_STRETCH_X/Y`）
表示 UI Slot 的横／纵拉伸：两条等长条形抵达两侧虚线参考边界，原 18px 几何迁为正式 SVG。
资源为 Cell-owned、Symbolic，交由基础分段控件统一着色和光栅准备。
Inspector 其余六向对齐复用已有 `align-left/center-x/right/top/center-y/bottom`，不再手工绘制。

## 重置图标

`cell/actions/reset`（`builtin::actions::RESET`）表示恢复初始值或默认状态，
采用用户提供的 24×24 SVG 路径，使用 Symbolic 主题着色。保留原始几何，
移除浏览器组件属性和固定字号；显示尺寸与颜色由消费控件决定。
该引用与撤销 `actions/undo`、刷新 `navigation/refresh` 的语义独立。
