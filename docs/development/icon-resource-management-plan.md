# 图标资源管理首期实施方案

日期：2026-09-07。状态：**R1–R4 已交付，产品入口迁移及 macOS/Web 主流程已验证；DPR 连续模拟限制已独立复现**。
源码核对基线：`main@bbe9d6c8dab29c7869f1abbe3824dfdc0d9e7f8d`。

实际命令、结果、截图和未关闭项见[验证记录](icon-resource-management-validation.md)。

本期按用户最新范围只做图标资源管理，先在真实 EUI 中完成验收闭环。
本文是当前实施范围与顺序的依据；[总体规划](icon-and-graphics-implementation-plan.md)中的
三维、通用画布矢量渲染和 math Mesh 整体迁移暂缓。
此前[审计](../history/icon-and-graphics-audit-2026-09-07.md)继续作为问题依据，
[长期架构](../architecture/icon-and-graphics-system.md)提供后续演进方向。

本文保留原实施契约；实际公开 API 和目录以 [cell_icons README](../../icons/README.md)
与 [ADR-0025](../adr/0025-icon-resources.md) 为准。原方案中的独立 source/cache/descriptor 模块
在首版合并于 lib/registry/raster，避免仅为规划目录拆分文件。

## 1. 本期结束时应得到什么

开发者增加一份 SVG/PNG 和一条清单记录，通过校验后即可按名字注册、搜索，
在 Icon、Tree、Tab、ActivityBar 中显示；更换图标、切换主题或 DPI 后结果正确，
重复使用不会反复解析、光栅化和上传。用户能在 `ui_showcase` 中亲自完成这一整套操作。

### 本期交付

1. 一个独立 `cell_icons` crate：图标身份、分类、规格、清单、注册、SVG/PNG 处理及 CPU 缓存。
2. 一份可检查、可生成 Rust 引用的运行时图标包；迁移当前 40 个已批准共享 SVG。
3. EUI 统一的图标资源上下文、绘制前准备和 IconPainter；复用既有图片图集与 Renderer。
4. 独立 Icon、Tree 父/叶节点、Tab 页签、ActivityBar 的真实接入及声明式引用。
5. Showcase 新增“图标资源”页，提供分类搜索、预览、状态切换、复制引用和诊断。
6. 自动回归、macOS 实际交互/视觉证据，以及明确分列的 Web/Windows 验证结果。
7. 新增/修改/停用图标的维护说明和第一轮可验收记录。

### 本期范围边界

| 本期实现 | 后续推进 |
| --- | --- |
| SVG 和 PNG 图标的统一注册、规格、主题与 UI 光栅显示 | 画布 SVG 三角化、LOD、矢量 AA 与通用 SVG 图形 API |
| 按尺寸/DPI 光栅化；保留源 SVG，便于未来使用另一种绘制产物 | math::UiMesh / Mesh3d 全量迁移、新建 cell_graphics |
| 随应用打包的共享图标包、应用包、测试包；显式替换包用于验证 | 工程自定义图标持久导入、远程下载、自动文件监听 |
| 有界缓存、受检 atlas 插入、错误/fallback、多消费者一致性 | 多页 GPU 图集、自动回收/重排、后台大规模导入 |
| Showcase 四类真实控件闭环 | 三维资源/场景/蓝图执行；新的独立图标管理应用 |

原有画布与旧 math SVG API 保留现状，不声称本期修复其全部几何问题。
新图标链直接读取完整 SVG 源文件，不经过会丢失 shape/样式的旧 SvgIcon 提取器。
接口保留源身份、格式和原始字节；暂不暴露一个没有实现的 `VectorRequired` 成功路径。

### 已核对的现有缺口

| 当前源码事实 | 首期处理 |
| --- | --- |
| [Icon](../../eui/src/widgets/icon.rs) 的symbol/image/svg与content分别存储；set_image(None)可在image已为None时切换content却不标dirty | 合并内容状态，按完整source变化判断失效，覆盖清空和跨类型切换 |
| [旧SvgIcon解析](../../graphics/src/legacy/svg_icon.rs)只提取path，不能完整保留现有circle/rect等资源 | 新链从完整源SVG光栅化，旧画布API暂不搬迁 |
| [Tree](../../eui/src/widgets/tree.rs)生成行时仅保留叶子node.icon | Chevron独立，父节点也保留资源图标并调整命中区域 |
| [TabPage](../../eui/src/widgets/tab.rs)没有页面图标字段 | 增加可选IconRef，随页面移动与Workbench映射完整传递 |
| [图集](../../eui/src/image.rs)插入与扩容缺少本方案需要的预算/边缘契约；[Renderer](../../eui/src/renderer.rs)只读借用图集 | 增加受检插入，在渲染前统一准备资源，保留既有上传版本机制 |

因此本期需要调整Widget的内容与资源接入，但不要求重做整个Widget系统。
以上为源码审查结论；UI表现必须由R2–R5的实际运行验证，不能用该表替代。

## 2. 首期结构与所有权

```text
icons/                          # Cargo package: cell_icons
  Cargo.toml
  README.md
  src/
    key.rs                      # IconKey / IconRef
    descriptor.rs               # 分类、规格、颜色模式、来源元数据
    registry.rs                 # 原子注册/显式替换/查询
    source.rs                   # 编译嵌入或宿主传入的字节
    raster/                     # SVG 与 PNG 后端；不暴露第三方对象
    cache.rs                    # 规范化文档、光栅结果、预算和统计
    generated/                  # 从清单生成的 Rust 描述符和常量
  packs/cell/manifest.json
  packs/cell/assets/{actions,navigation,status,resources}/
  packs/cell/LICENSES/
  tests/fixtures/               # 多色、位图、透明、孔洞、非法输入等
scripts/generate_icons.py        # 已实现；生成与 --check
eui/src/icon_resources.rs        # 已实现；准备队列、图集绑定、版本观察
examples/eui/ui_showcase/src/icon_lab.rs  # 已实现；仅验证页数据/交互
```

一期只增加 `cell_icons`，不增加其它领域 crate。SVG 光栅后端先作为其内部模块，
未来画布需要通用能力时再抽取，保持图标公共引用接口稳定。

| 所有者 | 唯一权威内容 |
| --- | --- |
| cell_icons | 注册描述、源内容/修订、分类与规格、规范化结果、CPU raster 缓存 |
| eui::IconResourceContext | 指向同一注册服务的共享引用，以及该 atlas 的 raster→handle 派生绑定 |
| UiTextureAtlas | 像素位置、尺寸、UV、identity/revision；沿用既有 TextureVersion |
| UiScene | 当前视口的 DPR、布局、图标资源观察版本、绘制失效与下一帧需求 |
| Icon/Tree/Tab/Activity | IconRef、逻辑布局与主题状态；没有自己的解析器或图标表 |
| render | GPU 图片纹理、每个消费者的上传进度和绘制提交 |
| Showcase/应用组合根 | 注册所需包、注入资源、映射业务类型到图标名 |

`cell_icons` 不依赖任何 Cell crate，公共类型不暴露 math::SvgIcon、ImageHandle、wgpu 或
resvg/usvg 类型。尺寸和像素结构用自有小型值类型；EUI 负责与 Vec2/Color32 适配。
内部可评估 usvg/resvg 和已使用的 image PNG 解码，兼容锁定工具链与 wasm 后再确定版本。
所有版本集中在 workspace.dependencies，不顺带升级工具链。

必要依赖边只有 `eui → cell_icons`，以及注册包的 Showcase/应用 → cell_icons。
组件通过 EUI re-export 的 IconRef 接入，不要求新增组件到图标包的依赖。
内置 Cell 包作为可选 feature，由组合根启用；EUI 机制不默认打包全部业务图标。
同步修改 workspace-policy、生成依赖图、模块边界与资源导航，明确这是图标机制的新增边。

## 3. 资源规格与清单

### 身份、分类与格式

- 稳定 key 使用 `namespace/name`，例如 `cell/actions/save`。一旦发布，文件移动或 category
  修改不改变 key；路径看似类别的 name 部分也不能随分类变更自动重命名。
- 分类初始为 actions、navigation、status、resources、editor；tags 补充检索词。
  未批准编辑器候选图标不自动加入共享包。
- 格式首版支持完整源 SVG 和静态 PNG。位图测试与多色 SVG 测试放测试包，
  不把验证图片当作已批准产品图标。
- 每个包记录来源、许可证和版本；每项记录说明、来源文件、颜色模式、默认逻辑规格。
- SVG viewBox 从源文件读取。清单可声明期望 viewBox 作校验，不建立两个可独立修改的值。

完整源文件不等于首版承诺全部 SVG 特性。首期能力档覆盖当前共享包使用的
path/circle/ellipse/rect/line/polyline/polygon、分组与变换、fill/stroke、透明度和填充规则；
多色及渐变另有明确 fixture。文字须转轮廓；外部引用、嵌入图片、filter、mask、脚本、
foreignObject 暂不纳入图标包，遇到时返回具体特性诊断，不静默忽略。
局部 defs/use/clipPath 是否纳入由 R0 资产盘点与 R1 后端用例确定；未覆盖前按不支持处理。
解析前检查源尺寸、XML 深度/节点数和路径命令预算，解码 PNG 前检查尺寸与解码像素预算；
这些是资源导入的明确上限，不能仅靠缓存容量限制单次输入产生的中间内存。

清单示意，字段名在 R0 定稿：

```json
{
  "schema_version": 1,
  "namespace": "cell",
  "icons": [{
    "name": "actions/save",
    "category": "actions",
    "tags": ["file", "save", "保存"],
    "description": "保存",
    "source": {"kind": "svg", "path": "assets/actions/save.svg"},
    "color_mode": "symbolic",
    "default_size": 16,
    "expected_view_box": [0, 0, 24, 24],
    "variants": [],
    "license": "Cell-owned"
  }]
}
```

生成工具从清单产生 Rust 常量、嵌入字节与描述符；生成文件可入库，但只能由工具更新。
`--check` 检查清单、源文件和生成输出一致。避免为每个图标手写 enum、路径表、XML 映射三份内容。
工具只处理确定的包目录，不在构建时联网获取资源；资源相对路径必须留在所属包内。

### 尺寸与颜色

| 项目 | 首期规则 |
| --- | --- |
| 尺寸 | sm=16、md=20、lg=24、xl=32 逻辑 px；支持有界显式尺寸；既有控件尺寸先映射保留 |
| 设计画布 | 当前共享 SVG 使用 24×24；非正方形资源保持比例，默认 contain/center |
| DPR | 实际 raster 大小由内容绘制范围×DPR 决定，向上取整并保持明确对齐；16@2x仍占16逻辑px |
| Symbolic | 验证为单色来源，保留 fill/stroke/alpha，生成白RGB+coverage；状态着色在绘制时完成 |
| Original | 多色 SVG/PNG 保留原色；普通 Theme 换肤不能覆盖全部颜色 |
| 位图变体 | 记录真实像素尺寸和逻辑设计尺寸；按目标物理尺寸选择足够清晰的版本，不足时采用最高分辨率并可诊断 |
| 点击与语义 | Icon 默认装饰；按钮/树/Tab负责命中与名称；独立有含义图像可提供替代标签 |

Symbolic 不等于把任意多色图转白色。对既有 currentColor 资源在规范化阶段提供明确颜色，
不靠随意字符串替换，也不能把 fill=none 补成填充；多色输入错误标记 Symbolic 时注册报错。
PNG 默认 Original；只有显式 mask 来源才接受 Symbolic。
Original 的 disabled 状态通过统一透明度表现；hover/selected 使用宿主控件背景、边框或
清单中显式声明的资源变体，不能强制把多色图改成主题单色。

24×24/1.75 描边缩成16后约1.17px，不自动符合既有“16px描边至少1.5px”视觉规范。
R0 对40个资源逐项标记小尺寸问题，必要时新增经评审的 optical variant。
不能批量改线宽并假设所有图标都更清楚。首期保留原风格，单独验收这些光学修订。

## 4. 注册、接口与错误行为

| 拟议接口 | 明确契约 |
| --- | --- |
| IconKey / IconRef | 保存稳定命名身份和变体选择；可复制比较，不含源路径、SVG全文、UV或图集句柄 |
| register_pack | 完整预检后一次提交；重复key/无效资源导致整包失败，旧注册状态不变 |
| replace_pack(expected_revision) | 显式替换与修订前置条件；成功使派生产物失效，失败保留原可用包 |
| get / list / search | 按key/分类/tags查描述，不把查询结果作为第二写入口 |
| prepare_raster | 输入资源版本、物理尺寸、optical variant与颜色策略；返回受检RGBA及像素契约或错误 |
| Icon::from_ref / set_ref | 新入口；同槽替换一般只需Paint，metrics/尺寸变更才Layout |
| IconResourceContext | 与shared images一起注入，程序式UiScene和声明式DeclarativeUi共用 |

默认禁止隐式覆盖；需要改名时建立显式、有界、无环 alias，旧 key 的退役由清单记录。
停用时先迁移可静态定位的引用，再在下一版包中移除；残留动态引用按缺失处理并可诊断。
移除与新增都经同一次包替换提交，不能先清空有效注册表再逐项重建。
内置 missing 图标先于用户包就绪，保证错误状态不递归请求另一个缺失图标。
缺失key显示固定槽位fallback，输出带key/调用位置的一次诊断；恢复后能重新显示。
非法key/未知属性属于声明式构建错误；语法合法但未注册的动态key走可恢复fallback。
CI校验正式清单和XML中可静态确定的key，错误资源不得作为“正常发布资产”。
动态绑定的空字符串或None表示主动移除图标，与缺失key区分：独立Icon清空内容并保留
显式布局尺寸；Tree/Tab/Activity按自身既定槽位规则重新布局，不残留上一张图或显示missing。

保留 `Icon::new(symbol)` 当前语义；不能把原来显示字形的字符串悄悄改成资源key。
新增 `from_ref`，内部改为一个完整内容枚举，修复 source 切换漏失效。
旧 Glyph/Image/Svg 构造暂作兼容分支；`Arc<math::SvgIcon>` 已丢失的原文无法恢复，
不能声称包装它便支持完整 SVG。正式 UI 图标逐项用原始资源迁入新入口。

示意调用，均为待实现API：

```rust,ignore
registry.register_pack(cell_icons::builtin::pack())?;
let resources = DeclarativeUiResources::new(font, images).with_icons(shared_icons);
let save = Icon::from_ref(cell_icons::builtin::actions::SAVE).size(IconSize::Sm);
```

```xml
<Icon icon-ref="cell/actions/save" icon-size="sm" />
<Icon bind="selected_icon" bind-property="icon-ref" icon-size="lg" />
<ActivityItem key="files" label="文件" icon-ref="cell/navigation/folder-open" />
```

`icon-ref` 的单向绑定需要加入现有 BindingProperty/descriptor/adapter，不能只解析静态属性。
现有TreeNode/ActivityItem的 `icon` 仍表示字形，不按字符串前缀猜测并改变其语义。
同一元素同时指定 `icon-ref` 与旧的图标内容属性时返回带位置的构建错误；加入旧XML兼容回归。
静态 `icon-ref` 与同属性绑定同时出现，也按重复来源报错，避免出现第二个写入入口。
运行时切源不改变 WidgetId、Tree key、Tab key 或选中状态。
一般 Image/NineSlice 继续使用 WidgetFactoryRegistry.images；已迁移的同一图标不能继续在
该表里维护另一个独立注册副本。

## 5. 绘制前准备、缓存与图集

### 帧内顺序

1. 同步Theme、源修订和视口DPR，识别Paint/Layout变化；在Scene缓存早退前检测资源版本。
2. 布局完成后，收集可见Icon及Tree/Tab/Activity虚拟行的图标请求；包含实际可见的浮层。
3. 去重请求、命中CPU缓存，按预算准备缺失结果；同一线程分批即可，首期不要求后台线程。
4. 在没有Renderer/atlas只读borrow时，将结果通过受检入口插入图集、更新派生绑定。
5. 构造只读Renderer，通过统一IconPainter绘制；未准备好的请求显示fallback并请求后续帧。
6. 有待处理任务时 needs_frame 为真；完成后触发Paint，再回到正常dirty休眠。

当前插入点在 [scene/composition.rs](../../eui/src/widgets/scene/composition.rs) 的布局完成后、
Renderer::new前；程序式/声明式、正常帧/Portal/mesh_snapshot必须走同一准备协议。
通过默认no-op的Widget资源请求收集钩子或等价统一遍历接入，虚拟控件收集自身可见行，
不为每个树节点创建独立Widget，也不在Icon::render里修改atlas。

初始注册及常用可见尺寸可预热，避免首屏常见图标先空白。后续冷请求按可测预算分批；
时间预算只在任务边界控制，不能承诺强行中断一次同步raster调用。
完成结果再次校验key/源修订/物理尺寸，旧DPI或旧包任务不得覆盖新请求。

**资源失效必须穿透保留缓存：**仅设置UiScene.dirty不足以保证重建base mesh。
需把icon资源版本纳入早退、base/overlay复用和依赖控件mesh失效判断；必要时先保守
失效受影响子树。两个共享注册表的窗口各自记录已观察版本与DPR，不互相覆盖倍率。

### 缓存键与像素契约

- 源文档：content digest + parser/options版本 + 影响解析的设置。
- Raster：源修订/摘要 + 实际物理宽高 + optical variant + 已烘焙颜色/后端版本。
- Symbolic的Hover/Selected色不进RasterKey；单纯换色不新增栅格或图集条目。
- atlas绑定以RasterKey + atlas identity定位，不能跨atlas直接复用ImageHandle。
  atlas revision用于观察上传/UV变化，不作为每插一张图都会改变的绑定key。
- GPU上传：继续使用现有每Renderer的TextureVersion进度，不另建一套上传修订。

新raster统一输出明确的straight RGBA8/sRGB颜色约定；若后端输出预乘像素则在边界转换，
避免现有普通alpha混合再次乘alpha。mask alpha表示coverage，RGB保持白色。
透明边缘颜色延展、gutter、采样范围共同验收，不能只加一圈透明黑像素就视为完成。

### 必要的图集改动

- 新增受检 `try_insert_rgba8`：长度/尺寸/整数溢出、纹理上限、总分配上限先校验，失败不改旧atlas。
- 图标条目增加至少1物理texel gutter，输出UV只指向内容区；上采样/亚像素场景验收后确定最终padding。
- 新绑定始终校验atlas owner；建议ImageHandle携带现有atlas identity，image_info拒绝错误owner。
  首期不复用slot，generation留给后续回收；同时验证旧图片/NineSlice消费方。
- 第一版稳定分配、有硬限、不自动回收。超限用预注册fallback并诊断；不能淘汰CPU后继续无上限扩GPU。
- 保留atlas增长后的UV重映射、glyph/image顺序、多Renderer增量上传和旧帧生命周期。

建议初值：SVG源1MiB；单icon raster最长边512物理px；CPU raster缓存16MiB；
图标累计分配预算16MiB（含gutter/已退休变体）；源/规范化缓存也有总量上限，建议16MiB。
共享atlas总容量与设备尺寸上限由宿主配置并校验，不能只限制icon有效像素而放任底层倍增。
这些是启动基准用默认值，R2/R5以实际包和设备数据校准。热替换次数很多可能耗尽初版atlas，
属于显式有界限制；通过新资源域重建恢复，自动回收留后续。

## 6. 分批实施与提交边界

| 阶段 | 工作与主要文件 | 可验收产出 |
| --- | --- | --- |
| R0 清单与契约 | icons清单草案、40源资源盘点、bitmap/多色fixture、schema/接口/ADR；根manifest/policy改动计划 | 每个图标有key/来源/类别/规格/视觉状态；关键测试输入确定；无悬空的API决策 |
| R1 独立资源库 | cell_icons；生成/检查脚本；SVG/PNG导入、注册/替换、CPU缓存 | crate测试与wasm检查通过；整包原子性、真实40源图和非法输入通过；EUI尚不依赖新功能 |
| R2 EUI资源基础 | image.rs、icon_resources.rs、scene.rs/composition.rs、Renderer资源入口、DeclarativeUiResources | 一个SVG、一个PNG经共享资源在真实Icon显示；正常帧/快照一致；atlas/DPI/资源失效回归通过 |
| R3 四类控件接入 | Icon、Tree、Tab、Activity/SideBar/View字段、声明式binding/style/descriptor | 同一IconRef在四类控件一致；Tree箭头分槽；Tab移动保留icon和内容状态；兼容旧API |
| R4 Showcase验证页 | showcase XML/CSS、ui.rs路由、icon_lab数据；迁移40资源文件并修复导航/设计同步 | 可搜索/切换/复制key，在真实控件中验证；不新增第二应用或第二图标注册机制 |
| R5 回归与用户验收 | 自动测试、macOS运行/截图、Web实际运行、性能/错误路径、维护说明与验收记录 | 完整执行下述验收脚本；编译、测试、运行、视觉分列；当前图标UI闭环交付 |

R2开始即运行Showcase原有General页的小样，发现问题及时修复；R4扩展成完整目录页，
不等实现结束才首次看画面。每阶段可分若干小提交，提交必须包含相应测试和文档。

资源移动可在R1准备、R4正式切换：先确认旧直接include/文档链接，再一次更新路径。
若临时复制用于比对，要明确哪份权威，并在R4删除临时运行时副本；不能长期双份手工同步。

### 四类控件具体工作

| 控件 | 接入与行为验收 |
| --- | --- |
| Icon | 单一source状态；from_ref/set_ref；原色/单色；显式尺寸与fit；源切换Paint/Layout正确 |
| Tree | 拆Chevron和资源图标槽；父/叶行同时可有图标；展开/收起变体；可见行准备；点击与键盘命中不偏移 |
| Tab | TabPage增加可选IconRef；图标/标题/关闭/dirty分槽；into_parts和WorkbenchView/SideBar传播；不改稳定key |
| Activity | 增加引用入口并复用IconPainter；保留hover/selected/disabled、Badge/Tooltip；跨Host移动不丢图标 |

Menu/Collapse/ProjectBrowser及全部产品XML的批量迁移作为图标线下一批，安排在R5验收后。
它们使用已经验证的同一接口，不能重建另一套图标机制。R5交付不声称全工作区旧path已经清零。

## 7. Showcase“图标资源”页

当前不存在独立Icons页，首期新增 `icons` 路由；沿用Showcase布局/Theme/token，
在实现前提供基于现有风格的页面布局说明，不另起一套视觉系统。

| 区域 | 内容与动作 |
| --- | --- |
| 顶部 | 分类、名字/tags搜索、16/20/24/32尺寸、原色/主题色；沿用全局Dark/Light |
| 目录区 | 40个正式图标与独立test包；显示缩略图、key、SVG/PNG标识；可选中 |
| 详情区 | 来源/许可、viewBox/位图密度、逻辑尺寸/实际像素、颜色模式；复制key及Rust/XML用法 |
| 真实控件区 | 同一所选图标放进Icon、Tree、Tab、Activity；可切换SVG/PNG和状态；包含跨Host移动fixture |
| 诊断区 | 解析/raster次数、缓存命中/内存/图集占用；注入缺失key、重名/坏包、有效替换和小预算超限 |

倍率控件必须明确区分“采样倍率模拟”和窗口实际DPR。真实DPI验收通过宿主窗口/浏览器
倍率变化执行，不把放大PNG预览或改一个标签当DPI验证。
从源码改资源到生效的首期维护流程是重新生成/检查后重启；验证页的显式replace_pack
证明运行资源版本机制，不承诺文件自动监听。

应用层负责页面状态、过滤与按钮动作；注册、解码、缓存、绘制逻辑归正式模块。
验证页不读design目录，不在native.rs里复制一个“仅预览可用”的图标实现。

跨Host操作采用最小真实Workbench fixture，包含Primary、Secondary、Panel及带计数器或
输入内容的页面，复用现有移动协议和操作入口。先修改内容状态，再移动并检查图标、标题、
稳定key及内容状态。当前Showcase的WorkspaceShellPreview使用EditorWorkspaceShell，
不能直接把该预览当作已具备上述协议的Workbench验收载体；R4需明确创建这个fixture。

## 8. 可执行验收脚本与关闭条件

| 编号 | 操作/输入 | 必须观察到的结果 |
| --- | --- | --- |
| A01 | 启动icons页，浏览40个正式资源 | 图形不缺失；stop/layout-grid/search/info完整；样式保持已批准方向 |
| A02 | 搜索“保存”并按分类筛选，复制key | 结果与清单一致；复制得到稳定引用；分类调整不会改key |
| A03 | 单色SVG切换深浅/hover/selected/disabled | 颜色正确，fill=none不被填实；热状态切换无额外raster/atlas分配 |
| A04 | 多色SVG、透明PNG、mask PNG，黑/白底对照 | 原色保留、alpha正确、无黑边和邻图串色；错误Symbolic声明被拒绝 |
| A05 | 16/20/24/32；真实1x/2x及非整数DPR | 布局槽不随物理尺寸翻倍，清晰度正确，切回已缓存尺寸命中旧结果 |
| A06 | Tree父节点展开/收起、选择叶子、键盘导航 | Chevron与图标同时存在，切变体不改node key，点击位置与视觉一致 |
| A07 | Tab切换/关闭/移动，Activity跨Host移动 | 图标与内容一起移动，标题/关闭/Badge不重叠，选择/内容状态保留 |
| A08 | icon-ref绑定在SVG/PNG/另一key/空值间切换；加载旧icon字形XML | 新绑定立即重绘且不换Widget身份；空值清空内容，独立Icon保留显式尺寸，组合控件按槽位规则重排；旧字形含义不变，冲突属性明确报错 |
| A09 | 缺失key、重名包、损坏SVG/PNG，再恢复有效包 | 可恢复诊断；失败不污染旧包；恢复后能显示，不永久卡fallback |
| A10 | 同key有效替换、相邻两次替换/倍率切换 | 未改Widget也会更新；旧准备结果不能盖新结果；base/Portal/快照一致 |
| A11 | 预算充足、未淘汰时同图标重复1000次；放大图集后再看旧图 | 同批请求按唯一RasterKey去重，热重复零准备/插入；旧UV正确；无越界或错误图像 |
| A12 | 两Scene共享源、分别使用不同atlas/DPR | 各自尺寸/句柄正确；错误atlas owner被拒绝；两个Renderer都得到更新 |
| A13 | 注入极小CPU/atlas预算，连续请求/替换 | 内存有界、旧有效图仍可显示、fallback不递归；CPU淘汰不冒充GPU释放 |
| A14 | 反复主题/页面切换后停止操作 | 不重复解析/上传；准备队列清空；dirty模式恢复休眠 |
| A15 | 新增测试图标文件+清单、生成检查、重启 | 可搜索并在四类控件显示，无需新增代码里的path表或enum分支 |

R5关闭条件：A01–A15有证据；Windows/受限平台若无法实际运行，记录未验证项，不制造全平台通过。
macOS窗口运行与视觉为当前闭环必需；共享代码必须wasm编译，并完成可用的实际浏览器验收。
截图包含基线、主题、逻辑尺寸、实际DPR和操作；自动检查日志与人工视觉结论分别记录。

性能首期采用可验证的不变量：热重复零解析/零raster/零重复插入；稳定帧零图集上传；
内存不超过配置上限。冷启动和1000行滚动记录median/p95、准备/上传次数和包体积，
先建立同机基准，再决定优化阈值，不在无测量时保证某个毫秒数字。

## 9. 验证入口与代码检查

现有实际包名为 `ui_showcase`；`eui/README.md` 中的 `eui_test` 命令已经过期，
实施时修正相关导航。当前就可运行的主入口：

```bash
cargo run --locked -p ui_showcase
```

以下命令在R1/R4对应包和路由实现后才可运行：

```bash
python3 scripts/check_environment.py
python3 scripts/generate_icons.py --check
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo test --locked -p cell_icons
cargo test --locked -p eui -p eui_components -p ui_showcase
cargo check --locked -p cell_icons -p eui -p ui_showcase --target wasm32-unknown-unknown
UI_SHOWCASE_PAGE=icons cargo run --locked -p ui_showcase
git diff --check
```

Web实际运行：工作目录 `examples/eui/ui_showcase` 执行 `trunk serve`，通过导航进入图标页。
Rust依赖始终使用锁文件；启动前读取实际Trunk配置及其锁定构建选项，不自行升级工具。
资源由嵌入包提供，检查首帧及资源切换，不仅看wasm生成成功。

按改动风险测试：R1无需EUI构建；R2涉及image/scene/render资源契约时跑相关Render回归和
多消费者用例；R3更新受影响Workbench调用方。每批在必要检查通过后前进，
API整合阶段运行workspace/all-targets编译门禁，以发现未迁移调用方。
EUI相关构建前执行LFS环境检查；字体未实体化记录环境错误，不改依赖去绕过。

## 10. 验收后的推进顺序

2026-09-07 更新：下述 Menu/Collapse/ProjectBrowser 与四个产品 XML 接入已实施，
原生与 Web 实测、剩余兼容入口和平台限制见[产品接入验收](icon-resource-management-followup.md)。
下面保留原定推进顺序用于追溯。

先交付R5，保留可重复操作的Showcase页面和维护说明，供用户验收。
然后继续同一图标线：迁移Menu/Collapse/ProjectBrowser与产品XML，
通过 `cargo run --locked -p cell_editor --bin cell_editor_desktop` 检查真实项目的文件夹、
资源类型、页签与Activity图标；迁移其余应用时各自核验改动入口。
源缩略图继续是Thumbnail/Image，不因资源类型图标统一而混为同一种资产。

记录旧API/内嵌path剩余清单与具体owner：被迁移的UI入口不新增旧用法，
旧画布/测试fixture/程序几何明确排除。完成产品图标迁移后，再评审画布矢量和三维方案。

本方案已进入代码实施与验证阶段。最终执行结果应以独立验收记录为准；
计划中的关闭条件与实测结果分别保留，未执行的平台/视觉检查不得写成已通过。

源码位置更新：上述旧 math SVG/UI Mesh 入口已在 G1 迁至 cell_graphics；历史结论仍对应文首基线。
