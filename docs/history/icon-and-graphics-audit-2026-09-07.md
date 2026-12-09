# 图标、SVG、Mesh 与三维资源审计

日期：2026-09-07。类型：**源码审计快照，不是实现完成或视觉验收声明**。
基线：`/Volumes/App/Cell`，`main`，`bbe9d6c8dab29c7869f1abbe3824dfdc0d9e7f8d`。
任务开始时 Project Browser 的 mod/projection 两文件有用户修改，本轮未写入任何生产源码。

对应提案：[图标与二维图形](../architecture/icon-and-graphics-system.md)、
[三维资源与场景](../architecture/three-d-asset-system.md)、
[实施方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/icon-and-graphics-implementation-plan.md)。

## 1. 已核实的资产和职责现状

- Cargo metadata 确认 workspace 有 `math`，没有名为 Mines 的 crate；用户所指按 math 理解。
- `eui/assets/icons/*.svg` 有 40 份：元素合计 40 svg、46 path、21 circle、21 rect。
  该口径只统计直接目录中的 SVG，不把设计候选稿或应用图标计入。
- [资源 README](https://github.com/wxohyer/cell/blob/bbe9d6c8dab29c7869f1abbe3824dfdc0d9e7f8d/eui/assets/icons/README.md)已有 24×24、currentColor、来源与命名规范，
  并明确公共注册 API/打包清单尚未实现。不能把问题概括成“完全没有资源管理”。
- 在 eui/eui_components/eui_project/editor/render/app/arena/examples 的 `.rs/.xml` 文件中，
  字面量 `icon-path=` 出现 46 次/8 文件，`svg-path=` 出现 4 次/3 文件；包括测试与示例，
  不等于独立图标数。还有 Rust 常量和程序绘制，迁移清单须继续按消费者盘点。
- 当前[模块边界](../architecture/module-boundaries.md)明确允许 math 拥有网格与格式转换，
  因此本次是对未来职责的调整，不把现状误称为违反现行规则。

## 2. Icon 与消费者

| 发现 | 源码证据 | 影响与建议 |
| --- | --- | --- |
| 已有 Glyph/Image/SVG 三种内容 | [icon.rs](../../eui/src/widgets/icon.rs)，16 行起 | 复用现有 UI 能力，统一来源和状态，不必重写整个 UI |
| 默认 SVG 强制 fill | icon.rs 328–338；[uimesh.rs](../../graphics/src/paint.rs) 450 | 源多色被覆盖；fill=none 闭合路径可能被新增填充；区分 Symbolic 与 Original |
| 内容变化漏置 dirty | icon.rs 138–150 | 当前态 SVG、image=None 时调用 set_image(None) 会改成 Glyph，但不标脏；单一枚举更新 |
| 绘制错误被忽略 | icon.rs 338 | `let _ = draw_svg_icon` 丢弃失败；统一带资源身份的诊断和 fallback |
| Tree 父节点没有资源图标槽 | [tree.rs](../../eui/src/widgets/tree.rs) 694–698 | 非叶行把 node.icon 置 None；Chevron 与文件夹图标需分槽 |
| 图标类型与绘制分裂 | tree.rs 26；[activity_bar.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui_components/src/activity_bar.rs) 26 | 各自 Glyph/SVG、无位图；统一 IconRef/绘制服务 |
| Tab/View 无图标字段 | [tab.rs](../../eui/src/widgets/tab.rs) 53；[view_grid.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui_components/src/view_grid.rs) 93 | 增加引用并贯通页签移动/拖拽预览，不能只改 Icon Widget |
| 声明式只有路径/text | [builtins.rs](https://github.com/wxohyer/cell/blob/bbe9d6c8dab29c7869f1abbe3824dfdc0d9e7f8d/eui/src/declarative/builder/builtins.rs) 634；[declarative.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui_components/src/declarative.rs) 910 | Icon 与 Activity/Sidebar 需要共同的命名解析入口 |
| 已有命名图片资源 | [registry.rs](https://github.com/wxohyer/cell/blob/bbe9d6c8dab29c7869f1abbe3824dfdc0d9e7f8d/eui/src/declarative/builder/registry.rs) 113–150 | 一般 Image 继续使用；图标旧入口迁移适配，避免两张图标表 |
| 无完整装饰/语义 Icon 契约 | icon.rs；[widget_trait.rs](../../eui/src/widgets/widget/widget_trait.rs) 245 | 默认装饰，独立图像可有替代标签，按钮由宿主提供名称 |

以上 Icon/UI 行为来自静态路径分析，未在窗口中逐一操作复现。
当前已有主题样式适配和 [SVG token 换色测试](../../eui/tests/declarative_theme.rs)，
不能将主题支持描述为完全缺失。Scene 也已有保留帧缓存，不能说 SVG 每个空闲帧全部重算。

## 3. SVG 能力与实测缺陷

当前链路为 [SvgIcon::parse](../../graphics/src/legacy/svg_icon.rs) →
[Renderer::draw_svg_icon](../../eui/src/renderer.rs)（512 行）→ UiMeshBuilder。
没有通用 SVG raster API；Cargo.lock 中出现 tiny-skia 等传递依赖不等于项目已集成此功能。

| 能力 | 当前结果 |
| --- | --- |
| M/L/H/V/C/S/Q/T/A/Z 大小写命令 | 有实现；其中 A 转换、A 后 S、Z 后续命令存在下述问题 |
| viewBox/min/size、width/height fallback | 有实现与非法尺寸检查；文档 preserveAspectRatio/单位转换不完整 |
| 文档元素与分组 | 只收 svg/path；基础 shape、组 transform/继承和作用域不完整 |
| fill/stroke | 根/路径有部分属性支持；缺 SVG 默认填充，currentColor 固定白色，linejoin/dash 等未实现 |
| 凹形、孔洞、fill-rule | 每 contour 三角扇，不能表示完整 SVG 填充语义 |
| defs/use/clip/mask/渐变/filter/text/image | 没有完整语义；有些元素跳过，有些属性报错，defs 下 path 还可能被错误绘制 |
| 错误预算 | 已有 1 MiB SVG、坐标范围、命令/点数、细分深度和 mesh 失败回滚；值得保留 |

临时 Rust probe 使用本次构建的真实 math API，输入与观察如下：

| 输入 | 实际观察 | 期望/解释 |
| --- | --- | --- |
| stop.svg、layout-grid.svg | paths=0，vertices=0 | rect 被忽略；不能直接按现 API 正确加载这些资产 |
| search.svg、info.svg | 只剩 path，circle 消失 | 这里证明 API 输出，未断言正式 UI 当前正在使用这些文件 |
| 无显式 fill 的闭合三角形 | vertices=0 | SVG 默认填充语义缺失 |
| 有 fill 但无 Z 的三角形 | vertices=0 | 填充时隐式闭合未实现 |
| `M5 5h0` + round cap | vertices=0 | 零长度圆帽点丢失 |
| defs 中未引用三角形 | vertices=3 | 不应作为可见内容绘制 |
| group translate(3,4) | 第一个点仍为 (0,0) | transform 未应用 |
| 10×10 外框 + 6×6 内框 evenodd | 三角形面积和 136 | 正确有孔面积应为 64；输出为两块填充 |
| `M1 0 A1 1 0 0 1 0 1` | 生成 cubic 中点半径 1.12132037 | 单位圆应约为 1；当前控制系数造成约 12.13% 偏差 |
| `A… S…` | S 反射前一圆弧生成的控制点 | 前一 SVG 命令是 A 时不应采用 C/S 反射规则 |
| `M0 0 L10 0 L10 10 Z L20 20` | 最后线段从 (10,10) 开始 | close 后应回到子路径起点 |
| `M0 0 C100 0 -100 0 1 0`，tolerance=.01 | 输出 x 为 [0,.125,1] | 丢掉回折曲线；仅看控制点到无限直线距离不足以判 flatness |

相关位置：[svg_icon.rs](../../graphics/src/legacy/svg_icon.rs) 36–63、381–382、473、739–740；
[path.rs](../../math/src/path.rs) 178–187、264–267、312–319；
[uimesh.rs](../../graphics/src/paint.rs) 1193–1204、1262–1279、1351–1353。
probe 原程序和原输出保存在[证据文本](icon-and-graphics-audit-2026-09-07-evidence.txt)。

普通 SVG fill 的 mode 直接输出颜色，UI 默认单采样，不能据现有 SDF quad 能力声称任意路径
都有 AA；stroke 已有透明羽化，也不能笼统说所有 SVG 都没有 AA。
圆帽固定段数及描边 join 是缩放验收点。相关实现见
[ui.wgsl](../../render/src/shaders/ui.wgsl) 195、
[mesh_renderer.rs](../../render/src/ui/mesh_renderer.rs) 335 和 uimesh.rs 1372–1474。

## 4. 图集与 UiMesh 边界

- [ImageHandle](../../eui/src/image.rs) 64–77 只有 u32，237 行查 entries 索引，不能验证来自
  哪个 atlas；错误来源句柄可能命中其它图片。需要 owner 验证，不能持久化这些句柄。
- 同文件 260–283 为紧邻分配与增长，无此处可见的 padding/预算/回收。
  Render 的 image sampler 为 Linear（mesh_renderer.rs 570）；存在邻图采样风险，未做视觉复现。
- 现有 atlas identity/revision、各 Renderer 上传进度和保留 mesh UV 重定位应保留，
  见 [texture_state.rs](../../eui/src/texture_state.rs) 与 renderer.rs 226。
- UiMesh 包含 glyph、painter order、TextureMapping、clip、shader mode/data，
  是 CPU 绘制协议。证据在 uimesh.rs 64–83、125、163–207；适合迁往二维 graphics。
- 图片纹理为 Rgba8UnormSrgb、普通 ALPHA_BLENDING、shader 直接组合采样 RGB/alpha，
  raster 接入必须处理预乘 alpha，不能直接上传未知编码像素。

## 5. 三维数据、导入与动画

| 发现 | 源码证据与影响 |
| --- | --- |
| Mesh3d 已含材质/纹理与文件 I/O | [mesh3d.rs](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/math/src/mesh3d.rs) 5、53、75、91、139；[io/mesh3d.rs](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/math/src/io/mesh3d.rs) 574 直接读取 mtllib 文件；纯数据与宿主 resolver 应分开 |
| math::Mesh3d 尚非公共渲染入口 | math 外精确类型族检索 Mesh3d/SubMesh/Vertex3d/GltfDocument 为 0 个 Rust 文件；Render 使用自己的 ModelVertex/SkinnedVertex 与 gltf::import，见 [model.rs](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/render/src/playground/model.rs) 16、41、103 |
| 已有 Scene/Prefab 权威内核 | [scene_editor/lib.rs](../../editor/scene/src/lib.rs) 14、21、304、410；[prefab.rs](../../editor/scene/src/prefab.rs) 17、57；需迁移这些定义，不能另造 Scene |
| 三维资源分类存在，schema 尚不完整 | [db/resource.rs](../../db/src/resource.rs) 13 已有 Model/Material/Texture/Animation；[project_controller.rs](../../app/cell_editor/src/project_controller.rs) 1529 当前只注册 Blueprint/UI/Scene/Prefab adapters |
| 资源身份实际在 db | [resource_id.rs](../../db/src/resource_id.rs) 8；迁移保持同一 AssetId，不新造 ID |
| 当前导入只是文件登记 | [command.rs](../../project/src/command.rs) 42、80 接 name/bytes；[transaction.rs](../../project/src/transaction.rs) 653–719 逐文件分配身份，1003 行按扩展名分类；尚非规范化三维资源图/重导入 |
| glTF 模型与动画重复解析 | render model.rs 与 [animation/io/gltf.rs](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/animation/src/io/gltf.rs) 39 各自导入；应一次生成共享映射和版本 |
| 动画插值与目标不完整 | animation/io/gltf.rs 115–165 忽略 interpolation，只收 joint TRS，忽略 morph；CUBICSPLINE 不能当普通输出 zip |
| 非 joint 祖先变换缺失 | 同文件 239–250 跳祖先，83–88 仅取 joint.local；需完整节点图而非只留关节 |
| 非循环播放末帧错误 | [skeletal.rs](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/animation/src/skeletal.rs) 291–301 clamp，但 194–203 sample 又取模回首帧；播放策略与采样分开 |
| Skeleton 与 SkinBinding 混合 | skeletal.rs 27–30 inverse_bind 位于 Joint；未来区分骨架层级、绑定与实例 Pose |
| 蒙皮空间和实例能力待验 | CPU palette 为 joint_global × inverse_bind，shader 再乘 model；需非单位 mesh/root 变换样本；当前只读4个影响且共享 skin buffer，不能宣称完整多实例动画 |

通用 animation 被 EUI 的 [motion.rs](../../eui/src/motion.rs) 3、83–105 使用，
不能整个并入三维。其现有骨架父索引、无环与拓扑求值保护值得迁移。
3D 动画问题目前为源码分析，未新增回归或完成 GPU 动画实测。

Blueprint 同样存在前置差距：[NodeKind](../../blueprint/src/graph.rs) 10 为固定枚举，
[ExecutionContext](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/blueprint/src/execution.rs) 152 没有场景端口，
[BlueprintNodeRegistry](../../editor/blueprint/src/semantics.rs) 154–181 只是固定模板元数据，
[Value::Object](../../blueprint/src/value.rs) 70 是字符串。
蓝图驱动场景需新增通用宿主操作、类型化引用与编译桥接，不能只“注册几个图标/节点”便称完成。

## 6. 已完成验证与限制

| 命令/验证 | 本轮结果 |
| --- | --- |
| cargo metadata --locked --no-deps --format-version 1 | 通过；确认当前包和依赖 |
| python3 scripts/workspace_dependencies.py --check | 通过，现有依赖符合现有政策 |
| cargo test --locked -p math svg | 5 个单测 + 1 个 public API 测试通过 |
| 临时 math API probe | 上述 SVG/路径问题已实际复现；原输入/输出附证据文本 |
| cargo test --locked -p animation --features gltf | 13 个测试通过 |
| 窗口/GPU、视觉、性能、真实 DCC 导出、Web/Windows | 未执行，不能声称通过 |

现有测试通过只说明当前覆盖范围通过，不否定新发现的问题。
本次没有更改 Rust 源码或依赖，也没有开展完整 workspace 构建。
文档检查结果在最终交付中报告；实施阶段应将关键临时 probe 转为维护中的回归，
不能把历史证据文本当作自动门禁。

源码位置更新：上述旧 math SVG/UI Mesh 入口已在 G1 迁至 cell_graphics；历史结论仍对应文首基线。
