# EUI 通用布局能力实施方案

状态：L0–L6 已完成本轮约定验收；平台与测量范围见 [L6 验收](eui-layout-l6-acceptance.md)。日期：2026-09-09。

本方案覆盖 EUI 布局、声明式构建、UI 作者文档和编辑器视口工具的接入。
目标是一次明确完整契约，分阶段交付可验收能力；不重写 EUI，不实现浏览器级 CSS 引擎。
详细规则见[统一布局契约与编辑器接入详细设计](../architecture/eui-layout-system.md)；
最终 API 与兼容行为已由源码和回归固定。本文保留原阶段安排供追溯，
当前交付以下方实施记录和 [L6 验收](eui-layout-l6-acceptance.md)为准。


## 实施记录（2026-09-09）

实施分支：`codex/eui-layout-foundation`，开始基线 `b92ba915`。
[ADR-0028](../adr/0028-eui-slot-layout.md)记录采纳决定和兼容边界。

| 阶段 | 当前交付 |
| --- | --- |
| L0 | 契约、预算、兼容边界与可执行回归已固定 |
| L1 | 纯几何、确定轴、精确排列、叶子/包装器、统一根入口；旧 Scene 根默认保持旧行为 |
| L2 | AnchorPanel、OverlayPanel、ChildrenOnly、禁用阻断、捕获取消与裁剪 |
| L3 | Linear/Grid/UniformGrid/Wrap/Dock 的运行 Slot、静态 XML/CSS、动态主题事务、类型元数据、纯校验及 SourceElementKey |
| L4 | FloatingToolPanel/ViewportTools、真实场景接入、按项目用户偏好保存与恢复 |
| L5 | schema 3 有序边、原子批量操作、完整 Diff、显式迁移、正式层级/画布/Inspector、多选、预设/单位转换及真实文本输入 |
| L6 | 综合矩阵、100/1000 子项 Release 基线、Desktop/Web 保存重开、真实 IME 与作者无障碍验收完成；见 [L6 记录](eui-layout-l6-acceptance.md) |

作者 schema 3 已持久化 Anchor、Overlay、Linear、Grid（含 UniformGrid）、Dock、Wrap 和 Content 关系。
新增容器的 Palette、属性和 Slot 由同一能力筛选及整体校验覆盖；字段边界见 [ui_editor](../../editor/ui/README.md)。
自定义作者控件缺少完整属性 schema 时拒绝保存。不能等价的旧格式迁移按具体字段阻断并保留原文。

验证证据：

- 受影响七包的 `--all-targets` 检查覆盖单元、集成与基准冒烟；结果与本机日志位置见[验收记录](eui-layout-validation.md)。
- `cargo check --locked --workspace --all-targets` 通过；Cell Editor / Showcase 及依赖 wasm 检查通过。
- 原 Breadcrumb 异键释放测试在 `b92ba915` 同样失败；已按既有“另一按键 Down 先 Cancel”契约
  拆分测试，未改原捕获规则。10,000 节点基准现明确包含根节点，符合新增预算。
- Desktop 实际观察到锚点/百分比舞台、空白点击穿透和独立工具命中；正式 Scene 工具拖动未改变相机。
- Web 实际运行 Showcase 与正式 Editor；创建 UI、修改文字、设为 35%、保存、刷新应用、重新打开
  同一工程后，文字及 35% 属性保留。预览尺寸改为 1024×768 后控件随百分比变宽，文档保持已保存。
- L6 已从本地缓存实体化全部 185 个 LFS 对象，完整环境检查通过。真实系统 IME 候选窗、
  确认和取消已实际观察；VoiceOver 的朗读与字段激活由用户实测确认。
- 最终受影响包结果合计 1084 passed，3 个常规忽略项另有明确用途；作者 Release 夹具已
  显式运行。复制、重排、重设父级、无障碍入口及滚动坐标的补缺与回归见 [L6 验收](eui-layout-l6-acceptance.md)。

性能记录来自 Debug 构建，不等同发布帧率：Showcase 稳定帧约 12.26µs，完全静置帧约 0.55µs。
冷态抽屉十二帧基准约 1.05s，包含首次布局/字体等工作；修正基准后不再把整个宿主析构计入帧段，
该结果仅记录本机 Debug 冷态成本。L6 另提供固定 100/1000 子项的 Release 排列、文字、绘制、
分配和作者预览更新基线，不将 CPU 耗时解释为 GPU 帧率。


## 1. 交付目标与范围

完成后应能用同一套布局能力表达：

1. 右上角固定边距的导航控件，父视口缩放后仍靠右上。
2. 视口内可拖动的横向或纵向工具条，不挤占内容、不误触摄像机。
3. 宽度占父内容区 50%、居中、同时受最小和最大尺寸约束的面板。
4. 左右锚定、随父区域拉伸的底部状态条。
5. 自动内容尺寸、固定尺寸、剩余空间分配共同组成的属性面板和工具栏。
6. UI 编辑器中编辑这些规则，预览、运行、保存重开与撤销重做一致。

| 本轮完成 | 明确留到后续 |
| --- | --- |
| Auto / 逻辑像素 / Percent 尺寸、最小最大约束 | 任意表达式、calc、vw/vh、约束求解器 |
| 四边 Padding / Margin、Gap、水平与垂直对齐 | 文本 baseline 对齐、完整 CSS Flexbox 兼容 |
| 单点锚定、双锚点拉伸、自身对齐点和偏移 | 相对任意兄弟节点的约束链 |
| 局部叠放、明确裁剪、与绘制一致的命中 | 新建全局图层体系、跨原生窗口浮动 |
| 线性容器对齐及按权重分配剩余空间 | 自动 shrink、复杂多轮伸缩求解 |
| 现有网格、Dock、Wrap 的公共参数接入 | 新的网格轨道语言、网格跨行跨列扩展 |
| 浮动工具条、四角放置、横竖方向、边界限制、偏好恢复 | 拖拽吸附动画、跨视口拖放与完整浮动 Dock 系统 |
| 声明式元数据、作者属性、锚点预设与可视操作 | 完整响应式断点系统、UI 动画时间线 |

导航 Gizmo 的视角切换、相机插值和三维物体变换不属于布局系统。本轮提供其容器、
位置和输入边界；场景编辑器按已有能力接入命令，不以占位图形宣称相机功能完成。

## 2. 当前基线与必须处理的差异

本次源码审阅基线为工作区提交 `0d766dd`。实施前重新核对源码与工作区状态。

| 已有入口 | 已有能力 | 本轮处理 |
| --- | --- | --- |
| [Widget 布局协议](../../eui/src/widgets/widget/widget_trait.rs) | measure / arrange、约束、失效与子节点遍历 | 复用协议，补足明确尺寸基准与 Slot 安排语义 |
| [布局模块](../../eui/src/layout/mod.rs) | HBox、VBox、Panel、Grid、UniformGrid、Wrap、Dock、SizeBox | 原有调用默认保持行为，逐容器接入公共参数 |
| [Canvas](../../eui/src/layout/canvas.rs) | 工作画布坐标、平移缩放、单内容宿主 | 保持职责，不把它改造成 UMG 式锚点容器 |
| [浮层规范](../../eui/docs/layer-management.md) | 局部覆盖与全局 OverlayManager 已有区分 | 不新增第二套全局排序、焦点或输入系统 |
| [声明式注册](../../eui/src/declarative/builder/registry.rs) | 属性名、child policy、工厂与适配器 | 增加布局属性类型、单位、默认值和适用 Slot 描述 |
| [UI 作者模型](../../editor/ui/src/lib.rs) | 八种节点、position/size、attributes、自有 layout_node | 新布局不继续扩充独立预览算法 |
| [UI 项目 Adapter](../../editor/ui/src/project_adapter.rs) | schema 校验、事务、语义操作、保存与迁移入口 | 增加布局操作与显式文档迁移，不绕开会话 |

### 2.1 现有预览与运行差异

- 作者模型的 `layout_node` 把 Canvas / Panel 的子节点按 position 绝对放置，并使用
  固定 18 像素内边距；运行时 Panel 是纵向排列容器，默认内边距为 12。
- 作者模型与 EUI 分别计算 HBox / VBox 几何，不能默认视为同一布局算法。
- 作者 XML 输出把 position/size 格式化为整数，并与 attributes 一并输出。
  新增百分比属性时若保留两个宽高来源，会出现重复属性、舍入或权威来源冲突。
- 当前作者模型 Cargo manifest 已依赖 EUI；不能依据“UI 无关”描述推断完全没有依赖。
  本轮不扩大到依赖重构，作者文档仍不得存储 Widget、GPU 或窗口状态。
- 作者 Canvas 允许多个直接子节点，运行时 Canvas 是单内容宿主。迁移必须显式增加内容容器，
  不能只改 position/size 而保持原子节点结构不变。
- 当前 `UiProjectAdapter::validate_commit` 只解析 XML / CSS，没有执行工厂 child policy、
  Slot 或控件属性构建校验。语法通过不能视为运行布局有效。
- 现有 DockSize::Fraction 及声明式 `fr` 按逐步剩余区域求比例，且拖动后可使用当前尺寸；
  旧 Dock 的 auto 在构建时使用 preferred size。它们不等于新 Percent、Grow 或动态 Auto，
  保留原有解释，不能顺手统一语义。

因此，“给现有字段加几个选项”不足以完成本任务。预览一致性和存储边界是正式工作包。

## 3. 设计组成与职责映射

| 设计组成 | 关键交付 | 详细规则 |
| --- | --- | --- |
| 公共布局契约 | 明确已确定尺寸；兼容桥接；最终 Slot 矩形与实际 bounds 一致 | [接口与求解](../architecture/eui-layout-system.md#4-测量排列与兼容协议) |
| 尺寸和 Slot | Auto/px/%、min/max、Inset、对齐、Grow；父级拥有完整子项关系 | [公共模型](../architecture/eui-layout-system.md#3-公共参数与-slot-模型) |
| AnchorPanel / OverlayPanel | 定位与简单层叠两种薄容器，共用几何与遍历 | [容器契约](../architecture/eui-layout-system.md#6-anchorpanel-与-overlaypanel) |
| 输入一致性 | ChildrenOnly、禁用阻断、有效裁剪、捕获取消 | [局部命中](../architecture/eui-layout-system.md#7-局部命中裁剪与全局浮层) |
| 声明式 | slot-*、typed metadata、纯验证、样式来源 | [声明式接口](../architecture/eui-layout-system.md#8-声明式接口与统一验证) |
| UI 作者能力 | 有序 ChildLink/StoredSlot、正式操作、预览来源表、属性与画布操作 | [作者接入](../architecture/eui-layout-system.md#9-ui-作者模型操作与预览) |
| 兼容 | 显式格式迁移、稳定身份、样式转换、saved/dirty 与恢复 | [迁移规则](../architecture/eui-layout-system.md#10-兼容与显式迁移) |
| Scene 工具层 | ImageViewport 外的覆盖层、浮动工具条、工作区偏好 | [场景接入](../architecture/eui-layout-system.md#11-场景编辑器工具层) |

## 4. 实施工作包与正式入口

| 阶段 | 交付 | 主要范围 | 退出条件 |
| --- | --- | --- | --- |
| L0 契约与兼容基线 | 固定尺寸/锚点/Slot 规则、旧文档夹具、转换映射，采用决定进入 ADR | EUI 布局、作者模型、声明式入口 | 边界冲突有结论；旧行为与新预期都有可执行几何夹具 |
| L1 公共几何内核 | 尺寸/Inset/Align、已确定外部尺寸、约束与诊断；单向兼容桥接和精确排列 | eui/layout、Widget 协议、包装器和 Scene 根入口 | 基准穿过包装层不丢失；按钮实际 bounds 生效；Auto/Percent/文本/无界轴测试通过 |
| L2 定位与叠放 | OverlayPanel、AnchorPanel、Slot、ChildrenOnly 与禁用阻断 | eui/layout、Scene 路由与 interaction signature | 锚定/拉伸、空白穿透、禁用阻断、滚动裁剪、取消与无障碍几何一致 |
| L3 容器与声明式 | 线性 Slot、Grow/对齐，Grid/Dock/Wrap 公共参数，纯验证、typed metadata、SourceElementKey | eui/layout、declarative | 老 API 回归通过；新 Rust/XML 布局一致；不支持的控件能力和参数明确拒绝 |
| L4 视口工具组合 | 可拖动工具面板、方向、角落、偏好适配，Showcase 和 Scene 接入 | eui_components、app/cell_editor | 真实拖动、取消、缩窗、重置和摄像机输入隔离通过 |
| L5 UI 作者与持久化 | 有序边与 Slot、新格式、预览共用内核、完整 Canvas/Inspector、显式迁移 | ui_editor、项目 Adapter、app/cell_editor | 编辑/运行一致；样式与身份迁移、保存重开、撤销、故障和完整 Diff 测试通过 |
| L6 综合验收 | 多视口示例、Desktop/Web 运行、性能记录和文档更新 | Showcase、正式应用、验证文档 | 完成本节下方验收矩阵，未通过项明确阻止对应交付声明 |

主顺序为 L0 → L1 → L2 → L3；L4 与 L5 在契约稳定后可分开实施；最后进入 L6。
每个阶段以独立可回退变更交付，必要时拆为核心/接入两个提交。
本方案不以未调查的工时承诺排期，以退出条件推进。

旧 public API 先兼容默认值，不全库替换构造方式。调用方按正式入口升级；不以 Arena 实验实现
替代正式 EUI 能力。单个阶段没有完成迁移或运行验收时，不标记整个系统完成。

### 4.1 文件级工作包

下表为实施时建议的代码归属，不要求为每个类型机械创建一个文件。

| 工作包 | 正式入口与建议新增位置 | 实施约束 |
| --- | --- | --- |
| L0 契约固定 | eui/docs、docs/adr、已有布局/作者测试夹具 | 先明确默认值、数值预算、旧 API 能力表和迁移差异；ADR 采用前仍为提案 |
| L1a 纯计算 | eui/src/layout 下 contract/resolve 模块 | 不持有 Widget、全局变量或文档状态；计算函数独立测试 |
| L1b Widget 协议 | eui/src/widgets/widget/widget_trait.rs；scene.rs；scene/composition.rs | 根布局入口统一；新旧方法单向桥接；无递归回调 |
| L1c 包装与叶子 | layout/size_box.rs、canvas.rs；widgets 的 Frame、ScrollView、ApplicationLayerHost、基础叶子 | 逐项声明精确排列能力；保持旧布局路径；字体测量与最终矩形一致 |
| L2 容器与路由 | 新 layout/anchor_panel.rs、overlay_panel.rs；scene/routing.rs 与语义几何路径 | 绘制顺序、命中、阻断、裁剪、捕获失效读取同一状态 |
| L3a 原容器 | layout/linear.rs、hbox.rs、vbox.rs、panel、grid.rs、uniform_grid.rs、wrap_box.rs、dock.rs | 不重新解释旧 Dock fr；网格未定单元比例明确拒绝 |
| L3b 声明式 | declarative/builder.rs、builder/registry.rs、builder/builtins.rs、style_sheet.rs 与样式适配 | 父读取 Slot；校验与构建共用规则；增加独立构建来源表 |
| L4 组合与 Scene | eui_components 新 floating_tool_panel；app/cell_editor 的 ui.rs、scene_ui.rs、声明式布局 | 工具层在 ImageViewport 外；偏好由控制器持久化；相机业务不进入组件 |
| L5a 文档与操作 | ui_editor/src/lib.rs、project_adapter.rs、discovery.rs 与新增 DTO/转换模块 | 有序父子边唯一持有 Slot；发现、投影、Diff 与权限事务同步更新 |
| L5b 作者视图 | app/cell_editor 新 UI 作者视图/预览适配；project_controller.rs | 跨平台会话与任务宿主；不复制 Arena Desktop 专用控制器 |
| L6 验证与导航 | examples/eui/ui_showcase、受影响 Arena、app/cell_editor、模块 README | Showcase 提供布局实验；正式应用证明产品接入；两者证据分别记录 |

### 4.2 依赖、回退与阶段交付

- L0 完成后固定公共语义；L1/L2 先用 Rust 构造验证内核，L3 形成可保存声明式入口。
- L4 可以先用布局演示控件检验工具交互；正式场景接入必须使用真实 ImageViewport 事件。
- L5a 的格式迁移与 L5b 的预览来源映射均完成，才启用新作者格式的创建/保存入口。
- 新能力启用前保留旧文档读取路径；旧 API 继续默认使用旧行为。迁移失败只返回诊断和原资源，
  不生成部分新格式；回退新程序时通过版本化资源/迁移备份恢复，不让旧程序有损降级新文档。
- 每个阶段交付变更说明、相关测试结果、已知限制；有运行界面的阶段追加 Desktop/Web 实际记录。
  只有新失败、代码变化或未解风险才扩大/重复测试，不用反复全库构建代替具体问题的验收。
- 最终采用详细设计中的明确范围；不因“统一契约”顺带调整 Workbench 结构、Blueprint 执行、
  Scene 文档格式或第三方依赖版本。

## 5. 验收矩阵

| 场景 | 必须验证 |
| --- | --- |
| 父内容区 800×600，子项 50%×25% | 无 Margin/限制时为 400×150；父区变化后按同一基准更新 |
| 父区 800×600，右上锚定 100×80，内偏移 16×16 | 左上为 684×16；增宽仅改变水平位置 |
| 父区 800×600，横向双锚点、左右各 16 | 宽 768；加入 min/max 时按 pivot 钳制 |
| 两个等权 Grow 子项，主轴 600，Gap 8 | 无边距/限制时各 296；达到最大尺寸后剩余空间重新分配 |
| Auto 父、Percent 子、长文本、无限滚动轴 | 无循环/NaN；确定宽度后换行正确；不支持的基准可诊断 |
| 局部工具覆盖场景 | 空白命中场景，按钮命中工具；拖动不带动摄像机；弹出菜单仍符合全局层级 |
| Hidden / Collapsed / disabled | 尺寸、绘制、命中、焦点和无障碍状态一致 |
| 多层滚动与不同 DPI、画布缩放 | 裁剪、命中、工具位置和文本几何一致 |
| Frame / SizeBox / ScrollView / Canvas 包装 | 已确定尺寸穿透正确；未知轴不被错误提升为窗口尺寸；无旧新调用递归 |
| min 超过父可用空间 | 父宽 100、子 min-width 200 时子测量约束与确定尺寸均为 200，父仍按 100 分配/裁剪；冲突上下文被拒绝 |
| Button / Label / TextInput 的 Slot 宽度 | 实际背景、文字布置、bounds 与命中区符合新矩形，不只是外部包装变大 |
| 连续工具拖动 | 自身 Slot 更新不取消下一次 DragMove；父视口尺寸/变换或宿主变化才取消 |
| UI 操作与迁移 | 多选、复制、重排、重设父级、单位转换、锚点转换；一次拖动对应一次撤销 |
| 多子节点旧 Canvas | 显式迁移后满足单内容宿主契约；能够由正式工厂构建、显示和重开 |
| 作者来源和样式迁移 | #id/标签/通配规则效果可比较；NodeId 映射不覆盖作者名称；新包装 ID 可重复派生 |
| 构建与提交校验 | 语法合法但 Slot/child policy 非法的文档被拒绝；新自定义控件没有可验证 schema 时不进入可保存作者文档 |
| 持久化故障 | 非法输入、旧格式冲突、外改 Revision、提交失败不丢失前一成功状态 |
| 性能 | 静止帧不持续重排；悬停不无故触发布局；连续拖动不重建整棵树与 ID；记录布局耗时和分配 |

性能用固定规模的 100 / 1,000 子项夹具比较本次基线，并区分排列、文字测量与绘制成本。
不在无机器基线时承诺固定毫秒数；不要求为本轮新增虚拟化或全新局部布局调度器。

### 验证入口

按[验证矩阵](validation-matrix.md)先执行环境与 LFS 实体检查。
使用仓库锁定工具链和 `--locked`，不顺带升级依赖。

```bash
python3 scripts/check_environment.py
python3 scripts/check_docs.py
python3 scripts/workspace_dependencies.py --check
cargo fmt --all -- --check
cargo test --locked -p eui -p eui_components -p ui_editor
cargo check --locked -p eui -p eui_components -p ui_editor --target wasm32-unknown-unknown
git diff --check
```

涉及正式应用和跨 crate 边时补受影响调用方验证，必要时执行 workspace/all-targets 门禁。
UI 作者模型阶段额外执行项目 Adapter 的迁移/恢复测试；运行入口以当时各应用 README 为准。
最终分别报告编译、自动测试、Desktop 运行、Web 运行、视觉/交互和性能，编译不能代替运行。

## 6. 主要风险及约束

| 风险 | 控制措施 |
| --- | --- |
| 旧 UI 预览与运行差异扩大 | L0 留夹具；新功能只用共享布局；显式迁移列出行为变化 |
| Percent、Auto、文本形成相互依赖 | 每轴确定基准；单向测量/排列；限定重新测量，不做固定点迭代 |
| “同名宽高”出现多个来源 | 规范化 Layout/Slot 字段，拒绝重复声明，编码与提交共用校验 |
| Slot 与父级不匹配或身份失配 | 类型化专用 Slot；移动事务同时转换；稳定 ID 与完整 Diff 验证 |
| 工具浮层遮住场景或误吞输入 | 局部叠放、统一命中和裁剪；复用 capture/cancel 与全局 OverlayManager |
| 改一个布局控件影响所有旧界面 | 原入口默认兼容；逐容器接入；典型 Workbench 与 Showcase 回归 |
| 为完善引入过多新机制 | 仅公共值类型、两类薄容器、专用 Slot 与工具组合；不新建全局布局服务或基础 crate |

方案批准后，首先实施 L0 的契约和回归夹具，再逐阶段扩展。这里的“完善”指规则、接入、
迁移和验收闭环完整，不意味着一次性加入所有可能的布局模式。
