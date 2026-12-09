# 图标管理与二维图形系统方案

日期：2026-09-07。状态：**提案，待架构评审；本文中的新 crate、类型和接口尚未实现**。

当前范围已收敛为[图标资源管理首期实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/icon-resource-management-plan.md)：
只新增 `cell_icons`，SVG 光栅后端先置于其内部，先在现有 `ui_showcase` 完成真实控件验收。
本文的 `cell_graphics` 抽取、画布矢量和三维结构属于长期目标，不能作为首期前置任务；
阶段顺序与首期接口以新的实施方案为准。

图标产品接入现已完成一批原生/Web 验证，见[交付记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/icon-resource-management-followup.md)。
下一阶段的二维范围、迁移映射与验收已细化为
[可缩放 SVG 实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/canvas-svg-implementation-plan.md)，目前仍为提案；
本次不自动启动三维迁移或完整复杂 SVG 支持。

本方案整理图标分类、注册、规格、位图与 SVG 双路径渲染，以及 `math` 中 SVG、UI Mesh、
3D Mesh 的职责调整。三维部分已按补充需求扩展为
[统一三维资源、场景与运行体系](three-d-asset-system.md)，不再仅抽取模型库。
源码事实见[审计记录](../history/icon-and-graphics-audit-2026-09-07.md)，
迁移顺序与验收见[实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/icon-and-graphics-implementation-plan.md)。
当前正式边界仍以[模块边界](module-boundaries.md)、Cargo manifest 和源码为准。

## 1. 需求归纳与范围

| 需求 | 目标行为 |
| --- | --- |
| 资源集中管理 | SVG、PNG 等以文件和清单维护；业务代码、XML 使用稳定图标名 |
| 分类与注册 | 按来源包、语义类别和用途检索；内置包与应用扩展通过同一入口注册 |
| 统一规格 | 逻辑尺寸、设计 viewBox、光学尺寸、颜色规则、对齐、DPI 和状态有明确约定 |
| 小尺寸 UI 图标 | 树、页签、菜单、工具栏等默认将 SVG 按实际显示尺寸光栅化并缓存 |
| 可缩放画布图标 | 简单 SVG 使用三角网格；按屏幕误差重建细分，维持缩放质量 |
| Widget 一致性 | 独立 Icon、树节点、页签、Workbench 共用资源引用和绘制入口 |
| 一般 SVG 图形 | 画布可直接使用 SVG 文档能力，无需把每张插图注册成图标 |
| 代码职责清晰 | 数学、二维绘制协议、SVG、图标目录、三维模型、GPU 生命周期分别归属 |

本次交付为审计与设计。实施分阶段重构，不重做图标视觉风格、不重做三个编辑器布局，
也不把通用 SVG 变成一个完整浏览器 DOM/CSS/脚本引擎。

“单独一个项目”按同一 Cargo workspace 中的独立 crate 理解；预览管理复用
现有 `ui_showcase` 新增页面。第一期无需另建应用、仓库、服务端或独立图标管理 SaaS。

## 2. 核心决策：资源格式与渲染策略分开

一个图标有一个语义身份，可以有多个资源变体；同一 SVG 可用于工具栏和画布，
不需要复制成“光栅图标”和“网格图标”两个目录。

| 来源 | 用途/请求 | 默认处理 | 限制与失败行为 |
| --- | --- | --- | --- |
| 位图 | UI / Canvas | 解码并选择合适像素密度变体 | 放大仍受源分辨率限制；不自动描摹成矢量 |
| 简单 SVG | `UiChrome` | 按逻辑尺寸 × DPR 光栅化，上传既有图片图集 | DPI/尺寸变化命中新缓存项；单色只存 coverage |
| 简单 SVG | `Canvas` | 曲线与描边三角化，按缩放误差选 LOD | 三角化与边缘抗锯齿分别实现和验收 |
| 复杂 SVG | UI / 默认 Canvas | 完整 SVG 光栅后绘制 | Canvas 随缩放提升分辨率，受像素预算限制；明确是光栅降级 |
| 复杂 SVG | `VectorRequired` | 仅接受已支持的矢量特性 | 返回不支持特性清单，不能静默丢渐变/蒙版后画“近似图” |

接口分两个维度：`IconUsage::{UiChrome, Canvas}` 与
`RenderPolicy::{Auto, Raster, VectorRequired}`。`Auto` 先看用途，再看资源能力；
不依赖 Widget 猜文件扩展名或用一个模糊像素阈值反复切换。
缺少 SVG 的位图资源在 `VectorRequired` 下报 `NoVectorRepresentation`。

## 3. Crate 与模块归属

| 拟建/保留位置 | 负责 | 禁止进入 |
| --- | --- | --- |
| `math/` | 向量、矩阵、颜色、路径命令、曲线、包围盒、布尔/相交等通用几何 | SVG XML、图集协议、glyph、shader mode、PBR 材质与模型文件读写 |
| `graphics/` / `cell_graphics` | **CPU 二维图形**：`paint` 绘制数据/UiMesh，`svg` 文档与 raster/tessellation，`image` 像素类型与可选解码 | Widget、业务图标分类、工程会话、窗口、wgpu、3D 模型 |
| `icons/` / `cell_icons` | IconKey、图标描述、包清单、注册表、资源解析与 CPU 图标准备；共享内置资源包 | Widget、Theme 实例、ImageHandle、GPU Texture、项目事务 |
| `three_d/` / `cell_3d` | 三维规范资源、Scene/Prefab 内核、模型/材质/贴图/骨骼/动画、场景实例；配套 cell_3d_tools 做导入与加工 | GPU Buffer/BindGroup、窗口、图标与 UiMesh；ProjectSession 事务仍由适配层调用 |
| `eui/` | Icon Widget、统一 IconPainter、图标资源到现有图集的适配、布局/主题/无障碍与失效 | 图标文件路径、应用图标类别、SVG XML 解析 |
| `eui_components/` | Tree/Workbench 等组合控件的 IconRef 展示字段和布局 | 重复的 SVG parser、图标缓存、业务资源目录 |
| `render/` | 既有 GPU 上传、图集消费版本、绘制管线、AA 和 3D GPU 模型 | 图标语义注册表、工程持久化 |
| 应用/适配层 | 注册内置与应用包；资源类型/状态到 IconKey 的映射；平台字节获取 | 在控件里写路径或绕过 ProjectSession 修改项目资源 |

箭头表示依赖；只展示本方案相关边，未列出既有其它依赖。

```mermaid
flowchart TD
    App[应用组合根] --> Components[eui_components]
    App --> Icons[cell_icons]
    App --> Render[render]
    Components --> Eui[eui]
    Eui --> Icons
    Eui --> Graphics[cell_graphics: 二维绘制与 SVG]
    Icons --> Graphics
    Graphics --> Math[math: 通用数学与几何]
    Render --> Eui
    Render --> Graphics
    ThreeD[cell_3d: 三维资源与场景] --> Math
```

`cell_icons` 与 `cell_graphics` 不反向依赖 EUI。内置 Cell 图标包通过可选 feature 暴露，
由组合根显式注册；通用 EUI 不因依赖图标机制而强制嵌入所有编辑器图标。
不新增 blueprint/runtime → icons 依赖；蓝图节点图标映射留在 editor 的表现侧。

后续进行 `cell_graphics` 抽取时，将二维 paint 与 SVG 放在一个有明确二维边界的 crate：二者当前紧密协作，
可保持 `UiMeshBuilder::add_svg_icon` 的合法实现和单向依赖。
将来有独立消费者、不同发布节奏或构建成本证据时，再考虑拆分。
三维领域独立，因为其场景、资源、动画与文件语义和 UI 绘制协议并不相同。

**不能采用的搬迁方式：**把 UiMesh 放进 `render` 会形成 `eui → render → eui`；
在 `math` 中 re-export 依赖 math 的新 crate 会形成循环；把所有东西改名为一个大 mesh
crate 也没有解决职责混合。暂不重写 Playground 现有 glTF → GPU 导入路径。

## 4. 图标包、命名与资产权威来源

建议目录如下，均为规划路径：

```text
icons/
  Cargo.toml                     # package: cell_icons
  README.md
  src/{key,descriptor,registry,resolve}.rs
  packs/cell/manifest.json
  packs/cell/assets/actions/*.svg
  packs/cell/assets/navigation/*.svg
  packs/cell/assets/status/*.svg
  packs/cell/assets/resources/*.{svg,png}
  packs/cell/LICENSES/
examples/icons/icon_catalog/     # 搜索、预览、校验和复制引用的独立示例应用
```

- `namespace/name` 是稳定键，例如 `cell/actions/save`、`cell/navigation/folder-open`。
  `category`/`tags` 是可调整分类，不能靠移动文件改变身份。改名时提供有期限的 alias。
- 清单为唯一资产注册来源；构建工具从清单生成 Rust 常量和 `include_bytes!`，
  不再要求开发者同时手写 enum、路径表和 XML 映射。文件路径集中在清单中是正常的。
- `eui/assets/icons` 迁入 `icons/packs/cell`，保留 SVG 原始文件。当前已批准的形状和
  24×24/currentColor 方向继续使用；16 px 等光学修订另行视觉评审。
- `design/` 保留草稿、来源和评审快照；批准后的运行时文件以 icons 包为权威，
  设计总览由其生成或执行一致性检查，不继续手工维护两份“正式文件”。
- Blueprint/UI/Scene 的专属图标留在所属应用/编辑器资产包，由组合根注册到同一个表。
  未批准的候选设计不因迁移自动转为正式图标。
- 每个包有来源、许可证、版本与内容摘要；每项有语义说明、格式、规格、着色模式和能力。

清单示意（字段为提案，非已存在格式）：

```json
{
  "schema_version": 1,
  "namespace": "cell",
  "icons": [{
    "name": "actions/save",
    "category": "actions",
    "tags": ["file", "save"],
    "description": "保存",
    "source": {"kind": "svg", "path": "assets/actions/save.svg"},
    "view_box": [0, 0, 24, 24],
    "color_mode": "symbolic",
    "size_tokens": ["sm", "md", "lg"],
    "optical_variants": {},
    "mirror_in_rtl": false,
    "license": "Cell-owned"
  }]
}
```

位图记录像素尺寸、逻辑设计尺寸、像素密度变体、alpha/色彩约定；SVG viewBox 从文件
读取并与清单声明校验，不能让两个值彼此矛盾。`capabilities` 应由导入检测产生，
清单仅允许声明预期要求，不能靠手填 `vector=true` 绕过验证。

## 5. 注册、引用与生命周期

拟议接口职责：

| 类型/入口 | 契约 |
| --- | --- |
| `IconKey` | 可序列化、可显示的命名键；内置图标无须人为分配持久 UUID |
| `IconDescriptor` | 来源、摘要/修订、分类、尺寸与颜色策略；不含 GPU/图集句柄 |
| `IconRegistry::register_pack` | 预检完整包后原子注册；重复键默认错误，不受加载顺序暗中覆盖 |
| `replace_pack(expected_revision, ...)` | 显式热更新；失败保留上一成功版本；别名无环且解析有界 |
| `IconRef` | Widget 持有的命名图标引用与可选变体，不存路径或全量 SVG 字符串 |
| `PreparedIcon` | 有版本的 raster 像素或 vector 几何准备结果；可返回缺失/不支持/预算错误 |
| `IconPainter` | EUI 内统一测量和绘制入口；把 CPU 准备结果转换为现有 UI 绘制与 atlas 数据 |

资源层注入到现有 `DeclarativeUiResources` / UiScene 生命周期中。
使用一个共享注册表及派生缓存，不在每个 Widget 中解析、注册，也不采用进程全局可变单例。
多个窗口可以共享 CPU 资源；每个图集/Renderer 维护自己的上传状态和句柄作用域。

加载状态为 `Unresolved → Loading → Ready / Failed`。缺失图标保留布局槽，
显示预注册 missing 图标，产生一次带 IconKey 和来源位置的诊断；重试有节制。
资源完成、替换、主题和 DPI 变化通知依赖控件 Paint/Layout 失效。
异步完成必须核对请求 key + revision，旧请求不得覆盖新请求。

项目自定义图标沿用 `AssetId`/资源版本，通过项目适配器取字节并注册为临时展示包。
持久文档保存资源引用，仍经 ProjectSession 权限、事务与保存/重开边界；
`cell_icons` 不建立第二套 Catalog、Revision 或项目数据库。
运行期 `ImageHandle`、UV、atlas epoch 不允许写入项目文件。

## 6. 尺寸、主题、对齐和 Icon Widget

建议尺寸 token：`xs=12`、`sm=16`、`md=20`、`lg=24`、`xl=32` 逻辑 px。
16 用于紧凑树/页签/菜单，20 用于普通工具栏，24 用于较强导航入口；
现有已评审控件尺寸逐项映射，不借迁移统一改变全部 UI 密度。

- 设计 viewBox、布局槽大小、光学内容边界、实际缓存像素尺寸分别记录。
- 默认 `contain + center`，不拉伸；非正方形源保持比例。点击命中框由宿主控件决定，
  例如 16 px 图标可放在更大的按钮中，Icon 不拥有点击行为。
- 24×24/1.75 描边缩成 16 px 时约为 1.17 px，不能自动满足现有 16 px 最小 1.5 px
  视觉规范；通过经过评审的 optical variant 调整，避免全局强改所有路径线宽。
- `Symbolic`：保留 fill/stroke 的存在性与源 alpha，只将语义颜色替换为控件颜色。
  `Original`：保留多色 SVG/位图的源色；默认不着色。显式 tint 是单独操作。
- Hover/Selected/Disabled/Danger 由 Theme/宿主状态提供；不能把 `fill="none"` 当作
  缺省颜色，更不能为了主题给描边图标新增填充。
- `Decorative` 为默认无障碍行为；有文字的按钮/树项由宿主报名称。
  独立有语义图像提供本地化标签；图标按钮用按钮角色和标签，避免重复朗读。

重构 Icon 内部为单一内容枚举，取消 content 标志与多个 Option 并存的非法组合；
保留 Glyph 兼容，但字体符号只是一个明确来源，不能承担系统图标目录的默认职责。
Icon 的职责是引用、测量、失效、语义与调用 IconPainter。

拟议调用形式：

```rust,ignore
let icon = Icon::new(cell_icons::builtin::actions::SAVE)
    .size(IconSize::Sm)
    .usage(IconUsage::UiChrome);

// 画布插图直接使用 graphics::svg，不要求注册为 UI 图标。
let drawing = SvgDocument::parse(bytes, import_options)?;
let geometry = drawing.prepare_vector(view_transform, error_budget)?;
```

```xml
<Icon icon="cell/actions/save" icon-size="sm" render-policy="auto" />
<ActivityItem key="project" label="项目资源" icon="cell/resources/project" />
```

Tree 将展开 Chevron、文件类型图标、标签、状态装饰分槽，父节点也能显示文件夹图标；
Tab 增加可选 IconRef，关闭按钮/dirty 标志仍为独立槽；Workbench 使用相同绘制入口。
一般 Image/NineSlice 继续使用现有图片资源机制，不强制把所有图片都改成 Icon。
旧 `WidgetFactoryRegistry.images` 保留一般图片职责；涉及图标的旧注册仅作迁移适配，
不能与新 IconRegistry 同时成为同一图标的独立写入来源。

## 7. SVG 与缓存实现方向

### 7.1 解析与能力边界

建议验证并引入 `usvg` 规范化静态 SVG，`resvg` 做 CPU 光栅化；
简单 path 的 fill/stroke 三角化评估 `lyon_tessellation`。
这些是依赖选择提案：实施时检查锁定 Rust 工具链兼容性、wasm feature、包体积和许可证，
版本集中在 workspace.dependencies，不能直接跟随 latest 或升级整个工具链。

`usvg` 能规范化基础形状、路径与继承属性，但会忽略一些不支持的内容；因此导入层仍要
对原始输入做能力预检和诊断，不能将“解析成功”视为完整支持。
参见 [usvg 官方文档](https://docs.rs/usvg/latest/usvg/) 与
[resvg 官方文档](https://docs.rs/resvg/latest/resvg/)。

| 特性 | 首版网格路径 | 光栅路径/后续 |
| --- | --- | --- |
| path 全命令、基础 shape、viewBox、组 transform | 必须支持并经过回归 | 同语义显示 |
| 纯色 fill/stroke、继承、currentColor | 必须；主题替换在语义层完成 | 单色可复用 coverage |
| 凹形、孔洞、evenodd/nonzero | 必须使用健壮 fill tessellator | 作为两后端对照样本 |
| cap/join/miter、描边宽度 | 明确支持范围；目标包含 round join | dash 在通过实现验收前光栅降级 |
| group opacity、clipPath | 未做完整合成前光栅降级 | 不能把组 opacity 简单分摊到重叠子路径 |
| 渐变、mask、filter、pattern、嵌入图像 | 首版不承诺网格保真 | 经允许的光栅能力处理；VectorRequired 报错 |
| 文本 | 图标优先转轮廓；网格首版不支持 | 如开放，显式注入固定字体资源，避免平台字形漂移 |
| 脚本、事件、SMIL/交互 DOM、foreignObject | 不支持 | 拒绝或报告，不能宣称完整浏览器 SVG |

初期对复杂 SVG 整幅光栅降级，避免逐 path 混合破坏 mask、组透明度和 painter order。
后续若画布需要渐变网格或矢量裁剪，按独立图形功能增量开发；Icon Widget 不承接这些算法。

### 7.2 Raster

实际像素尺寸从逻辑尺寸、DPR、已选 optical variant 与变换计算；例如 16 px @2x 输出
32×32，有非整数 DPR 时使用明确的像素舍入和内容对齐策略。离线预烘焙是冷启动优化，
源 SVG 仍保留；运行时补充未预烘焙尺寸，不把 24 px PNG 拉伸成任意尺寸。

单色图标缓存白色 RGB + coverage alpha，着色在既有 image shader 里完成，
不为每个 Hover 色重新光栅化。多色/主题相关图形缓存 resolved palette。
`resvg/tiny-skia` 输出预乘 RGBA，而当前 UI image 管线使用普通 alpha 混合；
需要在上传边界明确转换/编码，避免二次乘 alpha 产生黑边。
参见 [tiny-skia Pixmap 数据契约](https://docs.rs/tiny-skia/latest/tiny_skia/struct.Pixmap.html)。
沿用现有 sRGB 图片纹理约定，做黑/白背景半透明边缘对照，不在字体 coverage 曲线上套用图标。

### 7.3 Vector 与抗锯齿

保留源曲线；按总变换（viewBox → 布局 → 画布缩放 → DPR）的最大放大率选择 tolerance。
拟定屏幕轮廓误差上限 0.25 个物理像素，反推局部容差；非均匀缩放使用最大奇异值，
平移不触发重建。LOD 使用保守分档与滞回，避免缩放每一帧重新细分。
到达顶点预算时报告质量限制；`VectorRequired` 不得暗中改用位图。

三角化把曲线近似为折线，并不自动解决边缘 AA。
现有解析 quad/stroke 的 SDF 能力保留；一般 SVG 填充需要单独验证 coverage fringe 或
MSAA 路径及多边形重叠接缝。先用离屏对照确定可用方案，再决定是否修改共享 UI pass。
参考 [lyon 曲线展开与 tolerance](https://docs.rs/lyon_tessellation/latest/lyon_tessellation/)。
描边要区分图形缩放与屏幕固定宽度；首版采用 SVG 正常缩放，`non-scaling-stroke`
在实现前列为不支持特性，不能用平均 scale 冒充精确结果。

### 7.4 缓存、预算与图集

| 层 | 关键键值 | 所有者/失效 |
| --- | --- | --- |
| 规范化文档 | 内容摘要 + parser/options 版本 + 会影响解析的颜色/字体/资源修订 | graphics/icons CPU 资源层 |
| Raster | 文档版本 + optical variant + 实际像素大小 + 已烘焙 palette + alpha/色彩策略 | CPU 缓存；纯单色 tint 不入 key |
| Vector | 文档版本 + tolerance 档 + 描边/几何参数 + 必要材质参数 | CPU 几何缓存；不能只按 IconKey |
| atlas 绑定 | 准备结果身份 + atlas owner + generation/epoch | EUI 资源适配；重排/替换后重新解析 UV |
| GPU 上传 | 每个 Renderer 的 atlas identity/revision | 复用现有各消费者版本协议 |

第一版扩展既有 `UiTextureAtlas` 的受检插入、padding/边缘扩展与容量上限，
保持稳定句柄；Icon 适配层必须核对 atlas owner，后续有 slot 复用时增加 generation。
CPU LRU **不会**释放当前单调增长图集的 GPU 空间，二者不能混为一个缓存预算。
初版对新增图标上传设硬限，超限复用预注册 fallback 并报告；不要边淘汰 CPU 边无限扩图集。
需要回收时，以独立阶段增加图集重建/页回收，保证仍被帧引用的资源不失效。

建议初始可配置预算：SVG 原文 1 MiB，图标路径/输出顶点预算不低于现有保护；
单个图标 raster 最长边 512 物理 px，CPU raster/geometry 缓存各 16 MiB，
每个共享 UI 资源域图标图集占用上限 16 MiB（计入 padding）。这些为待测默认值。
一般画布 SVG 使用另一套显式、更高但有界的图形预算，不继承小图标的 512 px 上限。
外部 SVG 在解析前检查字节、XML 深度/节点，引用展开、像素与输出几何均设上限；
禁止 parser 隐式访问任意文件/网络，字节和允许的内嵌资源由宿主 resolver 提供。

## 8. 待评审决策与默认建议

| 决策 | 默认建议 | 影响 |
| --- | --- | --- |
| 独立项目形式 | 同 workspace 的 cell_icons + 预览应用 | 便于共享版本、打包与平台验证 |
| 拆分粒度 | graphics/icons/3d 三个领域库；三维导入和工具为外围工具包；math 留通用几何 | 先消除职责混合，再按证据细分 |
| Canvas 复杂 SVG | 完整光栅降级；显式 VectorRequired 可拒绝 | 不承诺所有 SVG 可纯网格保真 |
| 视觉规格 | 延续既有风格和尺寸映射；光学修订单独评审 | 正确性迁移与形状重画分开验收 |
| 首期管理能力 | 清单、注册、校验、搜索预览、复制 key | 图形化编辑包/远程分发可后续增加 |
| 预算及性能阈值 | 用本方案默认值启动基准后校准 | 不把建议数字写成已实测性能 |

批准实施时记录 ADR，并按实施方案逐批迁移；本文不构成已批准的架构迁移或现有 API 文档。
