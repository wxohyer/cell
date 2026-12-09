# ADR-0025：图标资源注册与 EUI 绘制前准备

- 状态：Accepted
- 日期：2026-09-07
- 范围：首期图标资源管理；通用 SVG 画布、UI Mesh 和三维资源迁移留待后续决策与实施

## 背景

图标直接在 Widget 中保存 SVG path 或源文件路径，会把资源身份、格式处理、颜色和
显示尺寸分散到调用方。现有 SVG 入口主要服务 path 网格，不能完整表达公共图标源中
使用的形状和继承样式。小尺寸 UI 图标还需要按真实设备像素倍率光栅化，并与图集缓存
生命周期协调；这些职责不应继续堆进 Widget 或数学基础库。

## 决策

1. 新增独立 `cell_icons` crate，目录为 `icons/`，不依赖其它 Cell crate。它拥有图标包、
   分类与搜索、稳定 `IconRef`、来源与许可证、颜色模式、尺寸变体、注册校验和有界
   CPU 光栅缓存。文件与网络加载由调用方提供字节回调，GPU 和项目事务留在各自层。
2. 图标通过命名空间 key 引用，分类和路径不是身份。重复注册报错；包替换要求匹配
   修订，完整校验后原子提交，失败保留旧包。包内别名必须无环并最终指向有效资源。
3. 原 `eui/assets/icons/` 的 40 个共享 SVG 迁入 `icons/packs/cell/assets/`，清单和源文件
   是运行时权威；生成常量由脚本维护。内置包使用显式 `builtin` feature，由应用选择和
   注册，EUI 不隐式加载。设计目录保留版本快照，新设计批准后进入正式包，不双写副本。
4. 首期 SVG 采用 resvg 的 CPU 光栅路径，PNG 使用明确格式的解码入口。导入边界拒绝
   当前不支持的文本、引用、裁剪、遮罩、滤镜、样式表与嵌入位图，并限制源字节、节点、
   路径复杂度、解码像素与缓存容量。Symbolic 必须单色，缓存 coverage 并由控件着色；
   Original 保留颜色。具体支持范围与预算以 crate 源码和 README 为准。
5. EUI 拥有 `IconResourceContext`。Scene 在 Renderer 借用图集前收集控件自身和活动
   子树的请求，按逻辑尺寸与设备像素倍率准备光栅，再绑定当前图集。源修订、资源上下文、
   图集身份和设备像素倍率参与失效，Renderer 只消费准备结果；缺失和超限显示后备图形。
6. Icon、Tree、Tab、ActivityBar 使用相同 `IconRef`。Tree 的展开指示器与节点类型图标
   分开布局；SideBar、ViewGrid 与 Workbench 在页面转移和拖动浮层中保留引用及内容状态。
   声明式 `icon-ref` 与旧字符/SVG 属性互斥，动态 Icon 绑定允许空值清空，非法 key 保留旧值。
7. 旧直接 SVG API 保留兼容，仍采用原有实现。本轮不迁移 `math::SvgIcon`、UI Mesh 或
   三维模型，也不将光栅图标当作缩放画布的通用矢量方案。

## 后果

- 应用先注册资源，再创建或装配 UI；缺失包不能通过猜测文件路径补救。
- 更换颜色不重复解析或为每种主题生成 CPU 光栅，尺寸和真实 DPI 变化可以生成新采样。
  16/20/24/32 规格是逻辑尺寸，不承诺自动修正描边；需要专用视觉效果时显式提供尺寸变体。
- CPU 与 EUI 图集分别有预算；当前图集不会回收单个图标槽位，包替换及尺寸变化可能累积
  分配直到上限。资源域与图集生命周期仍由宿主控制，CPU LRU 淘汰不表示 GPU 已释放。
- Desktop 与 Web 共享字节入口与光栅算法。编译、自动测试、实际启动、真实 DPI 和视觉交互
  验收必须分别报告；本 ADR 的 Accepted 不表示应用视觉验收已通过。

## 替代方案

- 继续在控件内嵌 SVG path：无法集中管理身份、授权来源、颜色模式、规格与缓存预算。
- 把注册表放进 EUI 或 math：分别把纯资源机制绑定到 Widget，或给基础数学层增加图标语义。
- 所有 SVG 一律三角网格化：小图标仍需处理抗锯齿与设备采样，复杂 SVG 特性也不能由网格
  三角化本身解决。缩放画布需要独立的矢量表示、细分误差和抗锯齿方案。
- 首期同时迁移所有图形与三维资源：扩大兼容范围，难以独立验证图标注册和渲染行为。

## 实现与验收入口

- [Cell Icons](../../icons/README.md)
- [EUI 注册与绘制准备](../../eui/README.md#注册图标)
- [模块边界](../architecture/module-boundaries.md)
- [依赖理由](../architecture/dependencies.md#图标依赖理由)
- [首期实施与验收方案](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/icon-resource-management-plan.md)
- [UI Showcase](../../examples/eui/ui_showcase/README.md)
