# 通用 Plot Widget、函数采样与 Blueprint 接入设计

状态：**用户已于2026-10-21批准，按五阶段实施中**。
当前实现与验证见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)。

产品与教案入口：[二次函数互动教案](../../design/products/cell-parabola-lesson/README.md)。
本方案按工作树 `6272a368` 审计，相关公式能力已合并到 main `4c30430e`。
下文 API、类型、节点及预算凡标为“拟议”均不是现有能力；实施以批准后的合同为准。

## 1. 目标与首要决策

**Plot 是独立、可复用的二维函数绘图 Widget，放在现有 `eui_components` crate。**
它无需 Blueprint、Runtime、Player、Project 或教案也能使用。输入可以是点列，
也可以是普通 Rust 数学函数配合通用采样器；Blueprint 是外部可选数据来源。
二次函数只是首个产品案例，不能成为 Plot 的内置函数类别或依赖。

首版统一支持 `y = f(x; parameters)`：二次函数、三角函数、指数/对数、倒数、
绝对值和分段函数，以及用这些运算构造的用户函数。给定当前视口与定义域，
按有限采样精度生成曲线，不要求先把函数化成多项式。

推荐决策：

1. 一个公开 Plot Widget，提供点列入口与函数源便捷入口；采样器和控制器是可复用内部组合，普通使用者不必逐项组装。
2. 自主视图为独立使用默认；正式课件使用显式受控视图。任何时刻只有一个视图权威。
3. Plot 负责坐标、轴、网格、导航、曲线与通用注解；函数计算与教学分析有独立边界。
4. Blueprint 第一版使用“已有函数声明 → 专用曲线绑定”，不扩展通用闭包/一等函数值。
5. 函数必须通过额外的绘图资格校验；现有 `Pure` 标记不足以保证确定性。
6. 首版同时完成组件独立使用、Showcase、正式 `.eui` 作者编辑和 Native/Web 发布运行。

参数曲线 `(x(t),y(t))` 可复用后续采样结果与绘制层，列为扩展；隐函数、极坐标、
三维、符号求解和任意代码字符串解释不进入本版。所谓通用，指符合首版函数签名且
在明确计算预算内的函数，不意味着有限采样能够证明任意黑盒函数不存在遗漏。

## 2. 当前事实与需要补齐的能力

| 已核实事实 | 源码依据 | 设计影响 |
| --- | --- | --- |
| components 是组合控件层；已有 EUI 折线、抗锯齿、圆、文字及裁剪 | [组件职责](../../eui_components/README.md)、[Renderer](../../eui/src/renderer.rs) | 复用现有 GPU/字体/绘制，不另引图表引擎 |
| 当前未找到正式 Plot/Chart 函数控件；Canvas 是布局/视口容器 | [Canvas](../../eui/src/layout/canvas.rs) | Plot 为新增组件，不能把 Canvas 当作已实现函数绘图 |
| ImageViewport 已有捕获和 Begin/Update/End/Cancel 手势样板 | [image_viewport.rs](../../eui_components/src/image_viewport.rs) | 复用输入约定；Plot 直接绘制几何，不靠外部纹理 |
| Widget 有 `needs_frame` 与 `update_frame` | [widget_trait.rs](../../eui/src/widgets/widget/widget_trait.rs)、[Scene](../../eui/src/widgets/scene.rs) | 通用函数源可以按帧预算采样；render 只读取缓存 |
| 自定义组件目前不能直接进入正式作者文档 | [lowering.rs](../../ui_eui/src/lowering.rs)、[author_widget_tags](../../editor/ui/src/layout_document.rs) | 当前 builtin-only 门禁必须扩成显式受信任作者合同 |
| 现有声明式绑定不是任意属性绑定系统 | [BindingProperty / UiValue](../../eui/src/declarative/builder.rs) | 不能假设已有函数/区间/点列 binding，不能用 Text JSON 绕过 |
| Blueprint 有稳定 ExportId/PortId、函数入口及正式 VM | [behavior.rs](../../blueprint_definition/src/behavior.rs)、[program.rs](../../blueprint/src/program.rs)、[invocation.rs](../../blueprint/src/invocation.rs) | 函数图与执行复用现有能力 |
| Value 没有 Callable/Function 类型 | [value.rs](../../blueprint/src/value.rs) | “函数接 Plot”需要新的专用作者绑定，不是假造数字/字符串函数句柄 |
| Pure 描述外部效果，仍可能读取变量或 Host Query | [types.rs](../../blueprint_definition/src/types.rs)、[纯度检查](../../blueprint/src/program.rs)、[效果分类](../../blueprint/src/graph.rs) | 绘图资格须检查整个调用闭包与所有隐式输入 |
| 加减乘除、Compare/Branch 已有；常用超越数学函数尚缺 | [节点目录](../../blueprint_definition/src/types.rs)、[内置函数库](../../player/src/functions/builtin/mod.rs) | 首版补数学 compute 库，不能只验证二次式 |
| 系数 UI 有 Number 事件；运行视口事件尚不存在 | [UI Host](../../player/src/ui/host.rs)、[Host 目录](../../blueprint_definition/src/host_operation.rs) | 复用系数事件，新增正式 Plot 操作和多字段事件 |
| Input 有 pinch，通用 Widget 事件尚无对应入口 | [Input](../../input/src/event.rs)、[UI 事件](../../eui/src/widgets/widget/ui_event.rs) | 需共享 Input→EUI 手势桥，不能在 Plot 内监听 DOM |

参考网页当前为第 8 版，源码 `/Volumes/App/Sites/Parabola` 的 `ecbcef2`；
本轮已读取源码、此前交点式开发对话，并通过 Chrome 实际查看。
参考功能与改进映射详见[产品方案](../../design/products/cell-parabola-lesson/README.md#参考网页与改进)。

## 3. 独立使用合同

### 3.1 一个 Widget，两种数据入口

下例为**拟议 API 示意，不是可编译的现有 API**：

```rust
let measured = Plot::new()
    .with_points("measurement", points)
    .with_view(view); // 自主平移、缩放、设范围与复位

let functions = Plot::new()
    .with_function("sin", |x: f64| Sample::valid(x.sin()))
    .with_function("exp", |x: f64| Sample::from_finite(x.exp()))
    .with_function("reciprocal", |x: f64| {
        if x == 0.0 { Sample::gap() } else { Sample::from_finite(1.0 / x) }
    })
    .with_view(view);
```

函数源便捷入口内部组合 `FunctionSeries`、通用采样器和小型更新控制器；
它们不是 Blueprint 特例，也不要求另建第二种 Widget。普通用户可以只使用 Plot。
实现若需单独公开高级采样控制器，仍必须共享相同 Plot 绘制与导航实现。

拟议的 `Sample::from_finite` 把有限数值转为有效点，把溢出等非有限数值明确转为
带原因的无效点；它只处理数值结果，不捕获任意程序异常或VM错误。

- 点列可为已分段折线，另可提交离散标记；点之间是否相连由源数据表达。
- Rust 函数源使用不可变参数捕获；参数改变时更新源 revision，触发重采样。
  不支持闭包偷偷改变捕获值而不报告失效。
- 函数计算在 `update_frame` 中按预算进行；`render`、布局测量和命中不求值函数。
- 待采样或轨迹淡出时请求帧，完成后停止；隐藏控件暂停非必要工作。
- 普通 Rust 回调属于可信应用代码。调用次数预算无法抢占一次无限运行的闭包；
  任意用户蓝图使用外部受控 VM 路径，不直接转成本地回调执行。
- Blueprint 适配路径也复用同一通用采样规划器，向 Plot 安装已完成分段快照。
  Plot 公共 API 不包含 ExportId、RuntimeHandle、ProjectId 或 VM 对象。

### 3.2 视图权威与受控模式

| 模式 | 正式运行视图的所有者 | Widget 输入行为 | 典型使用 |
| --- | --- | --- | --- |
| 自主模式（默认） | Plot 自身的通用控制器 | 校验后更新视图，并通知订阅者 | Rust 应用、独立示例、静态数据查看 |
| 受控模式（显式选择） | 外部宿主；Cell 课件中为 Player | 发送 ViewIntent；收到宿主接受的快照后更新正式视图 | 蓝图控制、多个视图同步、统一运行状态 |

受控模式内部只保留捕获、hover、拖动草稿和可重建绘制缓存。Host 查询读取宿主
已接受的视图，不能反查 Widget 缓存作为业务事实。模式在构造时选择；后续切换必须
显式移交快照并取消进行中的手势，不允许中途暗换所有权。

无窗口测试必须能接受同一个 ViewIntent 并得出相同范围；这不要求纯点列用户引入 Player。

## 4. 代码边界与数据流

| 层 | 拟议职责 | 不承担 |
| --- | --- | --- |
| `math` | f64 区间、采样规划、有效点/断段、误差细分、数值裁剪 | UI 样式、Widget、Blueprint、项目 |
| `eui_components::plot` | Plot Widget、通用数据模型、函数源便捷组合、自主控制器、绘图与输入 | 教案公式分析、VM、项目写入 |
| `cell_ui::plot` | 中立的范围、轴策略、系列样式、注解及意图 DTO | EUI 类型、数学求值、运行句柄持久化 |
| `cell_ui_eui` | 受信任注册表与 Plot 的中立 DTO ↔ 组件投影/事件适配 | 运行变量权威、调度、作品写入 |
| `blueprint_definition / blueprint_compiler` | 函数接口、曲线作者绑定、签名与绘图资格校验、编译计划 | Widget 和采样绘制 |
| `blueprint / cell_runtime` | 原 VM 的受预算标量批求值、来源作用域、取消和版本检查 | Plot、坐标轴、math 采样规划或 UI 状态 |
| `cell_player` | 受控 PlotView、曲线绑定、参数快照、采样协调、typed Host 操作与事件 | 第二套函数解释器、作品正文权威 |
| Editor / Project | 创建 Plot、连接函数、修改默认配置、事务、保存与冷开 | 运行时每一帧系数/视口记录 |
| 教案行为 | 三式、系数、公式字符串、性质、任务和顶点轨迹 | Plot 内置二次函数识别 |

独立路径：

```mermaid
flowchart LR
    R[Rust 函数或点列] --> S[通用函数源与采样器]
    S --> P[Plot Widget]
    G[平移和缩放输入] --> C[自主 Plot 控制器]
    C --> S
    C --> P
```

正式课件路径：

```mermaid
flowchart LR
    UI[Slider / InputNumber] --> E[正式 UI 事件]
    E --> V[Runtime 系数状态]
    F[已编译的蓝图函数] --> J[Runtime 有界批求值]
    V --> K[一致参数快照]
    K --> C[Player 采样协调器]
    W[受控 PlotView] --> C
    C --> M[math 采样规划]
    M --> J
    J --> C
    C --> A[ui_eui 投影适配]
    A --> P[同一个 Plot Widget]
    P --> I[ViewIntent]
    I --> W
```

拟议新增必要依赖边为 `cell_ui_eui → eui_components`。Player 已依赖
cell_ui/ui_eui/math，借窄适配访问 Plot；Runtime 不增加 math/UI 依赖。
components 已依赖 eui/math/graphics，保持不依赖 blueprint/runtime/player/project/cell_ui。
`math` 点列结构可由 components 直接复用；cell_ui 中立元数据不引入 math 依赖。
投影副本不是第二份可修改权威，采样点列使用有界共享快照避免重复复制。

## 5. 坐标、导航与范围

首版为线性笛卡尔坐标：x 向右增、y 向上增；世界坐标用 f64，裁剪到有限绘图区后
再转换为绘制所需 f32。Plot 的尺寸来自父 Slot，不能被函数自然范围撑宽。
标题、图例、参数与公式区域不随曲线平移；公式使用既有 MathFormula 局部横滚。

扣除刻度和标签边距后的绘图区为 `(left, top, width, height)`，统一正逆变换：

```text
sx = left + (x - xmin) / (xmax - xmin) * width
sy = top + height - (y - ymin) / (ymax - ymin) * height
```

缩放、hover、框选和标记命中必须共用此变换。屏幕缩放以指针对应的世界点为锚；
键盘和按钮缩放以绘图区中心为锚。DPR 只影响栅格质量，不改变世界范围和逻辑手势。

| 概念 | 合同 |
| --- | --- |
| 可见范围 View | xmin/xmax/ymin/ymax，均有限且 min<max；整体原子校验 |
| 函数定义域 Domain | 可选有限区间集合；与当前 View 的 x 区间求交后采样；不会因平移而改变 |
| 导航界限 Bounds | 限制用户平移/缩放的硬界限；不是函数定义域 |
| X/Y 轴锁定 | `pan_axes`、`zoom_axes` 分开，Both/X/Y/None；限制人类导航，程序设范围仍需通过普通数值校验 |
| 单位等比例 | EqualUnits 保证 x/y 每单位相同像素数；Independent 允许独立范围 |
| 范围设置策略 | Exact 要求四边严格生效，使用 Independent；Contain 在 EqualUnits 下只扩大某一轴以容纳请求范围，并返回实际范围 |
| 复位视图 | 恢复作者/调用者声明的初始视图，与重置系数分开 |
| Fit | 仅适配声明区间、选定标记或当前已完成数据的有限包围盒；不声称适配整个无界函数 |

等比例模式与单轴缩放冲突时，不偷偷修改被锁轴；拒绝该组合并提示先解除等比例，
或显式请求双轴缩放。Resize 在等比例下以原中心保持单位尺度/扩大可见范围，报告新视口；
教学比较系数时固定当前实际范围，不自动 Fit。

输入约定：拖动平移、滚轮缩放、捏合缩放；轴锁和控制策略决定作用轴。
键盘焦点下箭头平移，`+/-` 缩放，Home 复位；按钮提供同等操作与辅助功能标签。
Begin/Update/End/Cancel 保留最终坐标，Escape/失焦取消当前手势草稿。指针捕获支持越界释放。
仅绘图区内可处理的输入才消费；锁死导航或不在绘图区时交给父 ScrollView。
快捷键映射使用统一 Input 配置，Plot 不读操作系统按键状态。

坐标跨度、最大刻度数、标签数须有上限。初始建议每轴最多200条网格线、最多64个文字刻度；
采用1/2/5×10ⁿ步长，不能按巨大的世界跨度逐单位循环。跨越极大数值时避免减法溢出，
不将 NaN/Infinity 或未裁剪的巨大坐标交给 Renderer。

## 6. 通用函数采样

### 6.1 函数与结果合同

通用采样器输入：可见 x 区间与 Domain、屏幕尺度、质量预算、源 revision。
数学函数输入为 `x:f64` 和一组不可变参数，结果为有限 y 或明确无效点。
这套合同不包含二次/三角/指数等函数类型枚举。

Blueprint 首版签名为 `f(x:Number, p1:Number, …) -> y:Number`，可选增加
`valid:Boolean` 输出。valid 省略表示每次结果都应有效；若返回非有限值则该作业诊断失败。
valid=false 表示该点不属于可绘区域，y必须是有限占位值（如0）；不能解释成曲线经过0，
也不能用NaN占位绕过VM输出校验。

必须区分：

- 明确无定义/超出有限数值范围的点：断段，并可展示计数。
- 采样规划达到点数/细分上限：仅发布已完成验证的分段，标记“采样受限”，不伪造点。
- VM单次/批累计步数、内存或深度超限：终止该系列作业并显示Budget诊断，不能当作空洞或普通降级。
- 类型、身份、权限、普通 VM fault：系列错误，定位原函数节点。
- Cancelled/过期结果：回收，禁止覆盖新画面。

现有 Divide 的失败是 VM 执行错误，不靠匹配错误字符串变成“空洞”。
函数应先用 Branch 防止非法计算，或使用下节拟议的 try 数学函数。

### 6.2 算法与失效

先在可见区间布有限粗网，再做中点/内部探测，以屏幕弦误差决定细分。
首次建议目标误差0.75逻辑像素，单条曲线最多4096次取值/点结果、最多12层细分，
最多4条活动函数曲线；这些是待基准校准的上限，不是已经测得的性能。
静态点列也有输入点数/字节上限，不能以“无需求值”绕过资源预算。

有效性变化、显式断点、异常跳跃或细分到上限仍不能确认连续的区间，分成独立线段。
`1/x` 和 `tan(x)` 即使未恰好采到奇点，也不能画出跨渐近线的长直线；
分段跳跃不能被斜线填平。作者可提供断点、区间端点开闭及最大采样间隔提示。
仅黑盒采样不能保证找出所有高频振荡/跳跃，达到预算时必须给出“采样受限”状态，
允许放大局部或调整质量，不声称获得完整数学曲线。

同一个源不在每帧重新编译。缓存键至少包含源精确版本、参数 revision、Domain、
视口 revision、绘图区尺寸和质量；颜色变化只重绘，hover只更新展示，参数仅失效相关系列。
缩放/平移生成新采样代次；同一条曲线分段结果一次交换，不能混合新旧参数。

独立 Rust 源在 Widget update_frame 分批工作；Blueprint 源由 Player/Runtime 统一调度。
建议每次 UI 更新的采样时间目标≤2ms并配确定的调用/VM步数限制；墙钟不是唯一停止条件。
每批仍有总点数、总 VM 步数、内存及调用深度上限；逐点创建调用不能重置整批预算。
首版批累计 VM 步数默认不高于现有100,000步上限，超限函数明确失败；
旧结果清除或灰化，其他系列可继续。仅采样规划预算允许发布受限质量结果。
遵守既有 Run 公平时间片，不让多个 Plot 各自独占同一帧预算。

请求身份包含当前 Run/Owner/Instance代际、精确代码来源、绑定revision、参数revision、
视口generation及job id。独立路径用本地源与视图代次；Blueprint完整身份由外部适配层校验，
不暴露到通用Widget。新输入合并尚未开始的过期任务，最终值必须执行；Stop/关闭/解绑取消。
结果过期只回收。失败不能保留旧曲线却配上新公式冒充成功；可清除，或灰化并明确标“旧结果”。

## 7. 蓝图数学能力与函数连接

### 7.1 基础数学函数库（新增）

通过现有 Function SDK、LibraryCall、精确 catalog 和 Native/Web 注册机制补齐：

| 组 | 首版拟议内容 | 数学约定 |
| --- | --- | --- |
| 三角 | sin/cos/tan、degrees_to_radians | 核心角度统一弧度，UI明确单位 |
| 指数/对数 | exp、ln、log(value,base)、pow | 实数定义域；log底数>0且≠1 |
| 基础 | sqrt、abs、floor、ceil；复用已有min/max/clamp | 定义域及非有限结果明确处理 |
| 可安全采样 | try_divide/try_sqrt/try_log/try_pow/try_exp/try_multiply等 | 返回(value,valid)，无效点不是系统错误 |

不为每个函数复制一套 VM NodeKind，也不在 Plot 中另写公式字符串解释器。
常规严格函数保留错误语义；try版专门表达数值有效性。实数 pow 明确规定：
0⁰视为未定义，0的负次幂无效，负底数只接受整数指数；其余非有限结果返回无效。
第一版不强求跨平台超越函数逐位一致，使用明确误差容限。

### 7.2 函数接到 Plot 的用户体验

教师创建普通 Blueprint Function，指定 x 输入与 y 输出，在“曲线源”面板选择该函数，
将函数连接到 Plot 的一个系列，并把其余参数端口连接到行为实例的系数变量。
编辑器显示专门的函数绑定线和签名（例如 `f(x,a,b,c)→y`），不会伪装成 Number 连线。
这一连接是新作者能力，必须与正式 Blueprint/UI 命令、编译及发行 codec 一起实现。

首版限定同一个 UI 行为 Definition 内的函数，可使用该 Definition 的私有函数。
稳定身份为定义上下文 + ExportId；GraphId只是实现图，不作为裸可调用身份。
编译计划使用 DefinitionSourceKey、ExportId、稳定输入/输出PortId、签名指纹和冻结代码。
删除端口、改变类型或换版本使绑定失效，提示修复，不能按同名函数猜测替换。

配对的作者权威明确放在UI文档：新增版本化 `PlotCurveBinding` 记录
目标UiNodeId/SeriesId、所属BehaviorSlotId、源DefinitionId/ExportId、x/y/valid PortId及参数映射。
cell_ui已依赖blueprint_definition，可持有这些中立身份；BlueprintDefinition不加入UI节点或Plot类型。
纯Blueprint编译器只校验中立函数请求并返回资格化入口；共享UI/Player准备路径将其与目标Plot组装为
不可变运行计划。UI/行为复制时沿既有身份映射原子重映射目标、系列、附件及函数/端口，
禁止仅复制名字或留下指向原作品的引用。复制、删除函数与解绑均纳入Command/Undo和冷开验收。

参数快照来自 Runtime 已接受的变量值；Slider/InputNumber只是输入和投影。
拖动更新沿既有 `ui.value_changed` 事件进入 Runtime，每次采样冻结整组参数，
不在不同采样点读取不同时刻的 a/b/c。格式化公式、性质和曲线使用同一参数revision。

示例计算图：

```text
一般式：x → Multiply(x,x) → Multiply(a,·) ┐
                    Multiply(b,x) ──────┼→ Add → Add(c) → Return y
顶点式：Subtract(x,h) → Square → Multiply(a) → Add(k) → Return y
交点式：Subtract(x,r1) × Subtract(x,r2) × a → Return y
三角式：Multiply(b,x) → Add(c) → Sin → Multiply(a) → Return y
指数式：TryMultiply(b,x) → Branch(valid) → TryExp → Branch(valid)
        → TryMultiply(a,value) → Return y,valid；无效分支Return 0,false
分段式：Compare(x,0) → Branch → 两个独立Return（只求实际分支）
```

这里 Square 可由 Multiply复用；Sin/TryExp/TryMultiply属于上节新增函数库节点。
只连一个 Select 并不保证非法分支不会提前求值，定义域防护使用有执行语义的 Branch。
每次复合计算都传播有效性；不能仅保护exp而放任其后的缩放溢出。合法分支最终也必须输出有限y。

### 7.3 额外绘图资格（新增，不改变既有 Pure 语义）

必须递归检查整个调用闭包：允许显式参数/常量、有限数值运算、比较、Branch、Return、
帧私有局部变量、已资格化的本地函数，以及受信任的确定性 Compute Function。
拒绝 GetVariable/SetVariable、HostQuery/Command/Task、对象或绑定读取、时钟/随机、
日志、事件、等待/Delay、可挂起Task及第一版递归。
系数必须变成显式参数，不能以“Pure函数”名义偷偷读取实时 UI/实例状态。

复用 PreparedProgram 与 ProgramInvocation；批次累计预算和取消受 Runtime 管理。
VM内部时间片让出仍允许，作者显式等待/异步副作用不允许。来源诊断保留真实节点/端口。
跨实例函数、外部资源函数及任意闭包捕获列为后续扩展，沿已有冻结资源/导出 ABI，
不在本版用跨实例 PublicCall 对每个像素调用一次。

## 8. Plot 对蓝图暴露的接口（拟议）

下面是正式 typed Host 目录的拟议操作，不是字符串 RPC。目标沿既有 UiWidget 句柄
解析，再校验确为 Plot、属于当前 Run/Owner 且代际有效。系列只接受当前绑定中的稳定ID。

| 操作 | 关键参数/输出 | 语义 |
| --- | --- | --- |
| `plot.set_viewport` | xmin,xmax,ymin,ymax,范围策略 | 原子设置；返回实际范围/是否变化 |
| `plot.set_x_range` / `set_y_range` | min,max | 只设对应轴；比例冲突明确拒绝 |
| `plot.get_viewport` | 输出四范围、view revision | 读取宿主正式运行视图，参与Host epoch失效 |
| `plot.set_navigation` | pan_axes,zoom_axes,单位比例 | 设置交互策略；枚举严格校验 |
| `plot.reset_view` | 无额外业务参数 | 复位视图，不重置系数 |
| `plot.fit` | 目标=当前数据/选定标记，padding | 有界已知数据适配；无数据返回明确状态 |
| `plot.set_curve_visible` | series_id,visible | 控制指定系列；不发起新函数绑定 |
| `plot.set_annotations` | 有界标记/辅助线快照 | 通用点/线/标签；不推断数学含义 |
| `plot.append_trace_point` | trace_id,x,y,segment_id | 接收有限点；宿主记录当前运行时间，按配置寿命淘汰 |
| `plot.clear_trace` | trace_id | 清除通用轨迹展示；“顶点”来源由教案决定 |

typed ABI载体固定如下，不能直接把Rust DTO作为VM参数：

| 值 | 首版载体与校验 |
| --- | --- |
| target | 既有UiWidget RuntimeHandle，验证完整作用域、代际及实际Plot类型 |
| AxisMask/比例/原因/Fit目标 | Name加封闭合法值集合，注册到Host签名；未知值拒绝 |
| series_id / trace_id | 规范稳定ID的Name编码，长度有界，必须命中当前Plot的已声明绑定表；不是任意对象句柄 |
| revision / interaction / segment_id | 非负Int(i64)，单调且有界；耗尽返回RevisionExhausted，禁止回绕复用 |
| 范围、坐标、padding | 有限Float(f64)，按操作进一步校验顺序、跨度和范围 |
| annotations | 正式注册的名义Struct/Enum及受控Array；最多128项、单标签256字节、整批32KiB |

注解类型由受信任Plot协议合同提供冻结类型描述及摘要，编译时纳入现有TypeTable，
接收时核验精确TypeKey/完整字段与容量，再转换为中立DTO。类型目录、Host声明和发行codec
必须在P3共同接入；未登记类型或摘要不符拒绝。禁止Any/Object/字符串JSON快照通道。
轨迹独立有界：首版每轨迹最多2048点、最多4条轨迹，超过后淘汰最老点；
每个实际系数revision至多追加一次，重绘不追加；30秒寿命是教案配置。

`plot.viewport_changed` 事件携带四范围、revision、原因与交互序号；
`plot.inspect` 可携带世界坐标及当前数据revision。新的多字段事件需扩中立事件schema与
现有仅处理value的Host路由，不能把对象塞进原Number事件。
初版 hover 默认只本地展示，订阅 inspect 才以有界频率发送，避免每像素蓝图事件。

反馈规则：相同规范化范围设置无操作；实际变化每次只增长一个revision。
人类连续手势可合并中间Update，保留Begin/End/Cancel及末坐标。
程序设范围默认不回送人类change事件；显式notify时带operation id，拒绝同源回环。
函数/参数绑定来自编译后的作者计划；本版不提供凭字符串随意安装未知函数的运行API。

## 9. 正式作者化注册与持久化

现有应用已有组件工厂组合入口，如
[author_run_service](../../app/cell_editor/src/author_run_service.rs)、
[publication_service](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/app/cell_editor/src/publication_service.rs)；Player生产API接收registry。
缺口是作者层builtin-only与缺少纯自定义属性验证，不是重新建立一套Player。

拟议最小接入：

1. EUI registry增加纯值author contract：可作者化、属性schema/默认值、事件schema、Slot叶合同。
2. eui_components提供Plot的正式descriptor、纯validator、factory与投影adapter所需公共接口。
3. cell_ui_eui提供静态受信任注册入口，仅批准Plot等明确列出的作者组件；私有Workbench壳不自动进入Palette。
4. 作者读取/校验/Palette/属性发现、前端预览、发布准备和运行组合根统一调用这个入口。
   未批准custom仍fail closed，不把Plot伪装为builtin。
5. 更新 [workspace-policy.json](../../scripts/workspace-policy.json) 允许边与理由，运行依赖检查器，
   同步 [依赖架构](dependencies.md)、[UI分层](ui-layering.md) 和 ui_eui README。

持久数据包括：Plot默认范围/策略/样式、系列ID与函数源绑定、参数PortId映射、函数图和默认参数。
采样点、函数闭包、运行句柄、Widget ID、GPU资源、hover、当前运行轨迹不写入作品。
绑定使用带版本的独立DTO/编译计划，未知版本拒绝；旧文档缺省为空列表，原有内容无损读取。
若发行codec需要变更，必须显式提高对应格式/feature版本；旧Player提示不支持，禁止静默忽略Plot。

所有作者修改复用Project Command与ProjectSession；连续作者调节使用Draft，确认一次事务，
取消不改历史。课堂运行时调系数、范围和轨迹只改当前Run；仅显式“保存为默认值”进入作者事务。
GUI与无窗口创建/绑定/修改/保存必须使用同一命令，签名不符、权限和Revision冲突不丢已有修改。

## 10. 分阶段实施与评审边界

用户已批准以下五阶段，按顺序实施。每阶段完成相关测试、实际运行和文档再提交；
自动测试与Computer Use延续GPT-6.1 sol / low，主代理负责实现、集成和证据复核。

| 阶段 | 交付边界 | 必须通过才进入下一阶段 |
| --- | --- | --- |
| P1 独立Plot与采样 | 通用点列/函数源、轴/范围/导航/裁剪/错误状态；独立Rust示例与Showcase | 无Blueprint/Player/Project依赖；sin/exp/倒数/分段均实际可画；自主与受控视图、空闲停帧 |
| P2 蓝图通用数学与有界求值 | 正式数学compute库、绘图资格、复用VM的批次预算/取消 | 三角/指数/对数等真实蓝图求值；隐式读状态拒绝；系统fault与无效点分开；Native/Web数值容限 |
| P3 正式作者控件与绑定 | author contract/可信registry、Plot Palette与Inspector、函数签名线/参数映射、codec | GUI/无窗口命令等价；默认值和绑定保存冷开；旧文档兼容；未知控件/旧格式拒绝；依赖边检查 |
| P4 完整运行联动 | typed Plot Host、系数事件、受控视图、原子快照、过期任务处理 | 同一真实.cell项目跑通UI→蓝图→Plot；快速拖动最终值准确；Stop/关闭无迟到覆盖；发布Native/Web |
| P5 教案与完整验收 | 两课时二次函数作品、三表达式、性质/轨迹/任务；通用函数gallery | 从作品启动并能修改；发布产物可运行；教师流程/数学结果/渲染/性能分别留证据 |

P3不是可省略的Showcase装饰工作；P5完成时必须有正式可编辑项目和发布运行产物。
本设计不预设性能已经达标；基准超预算时先收紧质量/点数，再依据测量决定优化。

## 11. 首版验收矩阵

| 编号 | 用例 | 关键断言 |
| --- | --- | --- |
| G1 | eui/eui_components/math及现有EUI窗口宿主的独立程序：点列、sin、exp | 无蓝图/Player/项目服务即可绘制、设置范围、缩放平移；组件库不增加这些依赖；render不执行函数 |
| G2 | `a*sin(b*x+c)` | 弧度；系数变化、缩放重采样、多个周期；限制下显示质量状态 |
| G3 | `exp(x)`与`2^x` | 指数增长、负侧趋零；巨大值裁剪安全，溢出明确无效，不产生不有限几何 |
| G4 | `1/x`、`tan(x)` | 奇点两侧断段；采样网格错开奇点仍不跨渐近线连线 |
| G5 | `ln(x)`、`sqrt(x)`、非整数次幂 | 定义域外留空，定义域边界正确，不吞系统错误 |
| G6 | Branch分段、abs、floor | 分段边界、跳跃、拐点；高频/极陡曲线有界退化，不假装完全采到 |
| B1 | 三种二次函数由普通蓝图构造 | Plot不检查quadratic类型；同参数revision下曲线/公式/性质一致 |
| B2 | 函数读取变量、HostQuery、递归、错误签名 | 定位拒绝；函数参数改成显式输入后可恢复 |
| B3 | 快速系数/视口更新、Stop/重新Run、删除Plot | 最终值必达；旧任务不覆盖；共享prepared回收；无队列无限增长 |
| U1 | X/Y/Both缩放平移、锁轴、等比例与Exact冲突 | 返回实际范围或明确错误；错误不覆盖最后有效视图 |
| U2 | Native/Web鼠标、触控板、键盘、越界释放、Esc/失焦 | 统一语义路径；嵌套滚动正确消费；可通过键盘完成导航 |
| A1 | 创建Plot/函数绑定/默认范围编辑、Undo/Redo、保存冷开 | GUI与无窗口Command等价；运行交互不改作者正文 |
| A2 | 无实根、重根、a=0、极小非零a、非法输入 | 课件解释正确；通用Plot照常绘制有效函数 |
| V1 | 1600×1000 / 1180×720，DPR1/2，深浅主题 | 图内裁剪、刻度可读；长公式不撑宽控制区；布局resize稳定 |
| P1 | 1/4曲线、4096预算、参数连续变化 | 记录P50/P95求值/采样/mesh时间、求值次数、峰值保留字节、响应延迟 |
| P2 | idle、隐藏、轨迹到期、错误/取消重复操作 | 无重复编译/采样、无泄漏、无持续无意义绘制 |

建议体验目标：普通教学函数在目标设备上参数到可见结果P95≤50ms；普通导航保持交互响应。
这属于待测目标，不能用编译通过或一次截图代替。跨平台不要求超越函数逐位相等，
要求数学容限、断段、视口及交互语义一致。

## 12. 实施边界

本设计已批准；阶段交付、准确测试/运行结果和未完成边界以实施记录为准。
批准的边界包括：通用y=f(x)首版范围；独立Plot与可选蓝图适配；函数签名/valid协议；
专用函数绑定而非通用闭包；自主/受控视图；二次教案的同函数三表示与严格/退化模式。
从P1开始逐阶段实施，若改变上述边界先更新本设计。
