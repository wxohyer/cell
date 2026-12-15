# 蓝图编辑器前端

`blueprint_editor_frontend`（`frontend/blueprint`）负责蓝图的可视化编辑：画布、节点库、
属性、声明表单、图组织和调试展示。它将交互转为带身份与版本的意图，由 Host 执行正式命令。

## 在画布上写数学公式

在节点菜单搜索「数学表达式」「LaTeX」或「二次函数」，添加 **Math Expression**。
单击节点的公式区，直接输入等式。编辑时在同一节点预览，按 Enter 确认一次，Esc 或移开焦点取消。
公式错误时先修正或取消，草稿不会替换已确认的公式。

| 二次函数 | 节点上输入的源码 | 左侧输入引脚 | 右侧输出 |
| --- | --- | --- | --- |
| 一般式 | `y=ax^2+bx+c` | x、a、b、c | y |
| 顶点式 | `y=a(x-h)^2+k` | x、a、h、k | y |
| 乘积式 | `y=a(x-x_1)(x-x_2)` | x、a、x_1、x_2 | y |

等号表示从右向左计算一个值，不执行方程求解。字母相邻表示相乘，数字下标支持
`x_1` 和 `x_{1}`。还可以写 `y=\frac{-b+\sqrt{b^2-4ac}}{2a}`。
没有单等号时使用程序表达式语法，如 `speed * t ** 2`。
详见[支持的数学语法](../../blueprint_definition/README.md#数学表达式)。

在支持创建并连线的画布中，悬停或选中节点，单击未接线数值输入旁的「…」并填入数值，
确认后会生成一个已连线的常量节点。换公式时同名同类型的输入保留连线，输出改名不影响
类型相同的下游连接。若公式移除了已连接的变量或改变了类型，确认前会提示将断开的连线数。
公式和连线变化可一并撤销。

## 声明面板

变量和函数共用侧栏。点击 **+ 变量**、**+ 局部** 或 **+ 函数**，直接在相应树表的表头下输入名称。新变量可同时选择类型、填写默认值；新函数默认私有，可在同一行展开输入和输出参数、切换纯度及设置可见性。函数被接受后会选中新行，通过「打开实现图」进入函数。

函数面板的名称前分别显示普通函数、纯函数和异步任务图标。悬停在可添加参数的“输入”行时，点击名称列右端的 **+**，在签名编辑器中填写新参数，确认后生效。拖动声明名称到蓝图画布空白处可创建绑定该声明的调用节点。

编辑时双击实例或图局部变量的 **名称**、**类型**、**默认值**，输入框或下拉列表出现在原行。默认值列使用对应类型的控件；只读类型不开放默认值编辑。运行或试跑期间不能通过树表改写默认值。

在名称或值输入框按 Enter，或点击行内确认按钮，提交一次已有声明命令；Esc 或取消丢弃未提交草稿，不增加撤销记录。展开的下拉列表优先处理 Esc。输入不合法或命令明确拒绝时，保留行内草稿并显示原因。创建行不进入作品数据，等待回执时不重复提交。

现有函数及异步任务的签名编辑、任务创建和删除确认沿用原有窗口。仅函数显示纯度开关；公开任务仅可改名，存在调用方时不允许直接删除。

实例变量与局部变量按各自的声明范围检查重名。创建或改名冲突时，名称保留在输入框中，可直接修改；提示和操作按钮分行显示。当前图存在同名变量时，默认读写节点在名称前标出“局部·”或“实例·”，自定义标题保持原样。

## 节点操作

- 只有 BeginPlay 的可编辑新图会在空间允许时显示入门提示，可点“关闭”。单按 F 聚焦，按住 F 点击空白处创建 ForEach。
- 节点库搜索节点类型。筛选后只有一个展开结果时可直接按 Enter 添加；有多个候选时先用 Tab 选行。没有匹配类型时可带着查询转到画布搜索。Print String 支持“打印”“打印字符串”和“输出文本”，引脚搜索仍受连线类型约束。
- 创建回执成功后按需平移，让新节点进入视野，保持缩放和作品坐标；用户已经移动视野时不强行拉回。
- 按住 Alt（macOS 上为 Option）拖动节点或多选集合，在松手位置生成副本。复制集合保留相对位置与内部连线。粘贴时优先把片段中心放到发起粘贴时的指针位置，落点被占时在附近找空位。指针位于画布外时仍优先放在可见空位。绑定到声明的变量节点请在同一图中用 Alt 拖动复制，普通剪贴板不会携带声明绑定。
- 移动或复制节点时，靠近其他节点的边缘和中心会出现参考线。移动已接线的节点时也提示相连引脚的水平对齐。参考线不改变落点。拖节点、拉线和框选时，指针靠近画布边缘可连续平移，越靠近边缘速度越快。
- 画布获得焦点后按 Alt/Option + ← 或 →，在当前图内后退或前进，恢复聚焦、适配前后的视野。最多记录 64 步，切换图时清空，与作品撤销独立。
- 双击可编辑图上的变量 Get 或 Set 节点主体可定位声明。变量面板中的“查找引用 · 当前图”按声明身份循环定位，不会混入另一作用域的同名变量。
- 分支条件已接线时，节点提示连线驱动，开关保留断线后使用的备用值。最近手动展开的 Print String 临时显示在其他节点之上，折叠后恢复原层序。
- 整理预览会重新取景，可点击“取消布局”或在画布按 Esc 退出并恢复预览前的视野。节点搜索、弹层与文本编辑优先处理自己的取消动作。

- 从引脚拉到空白处时，搜索输入框与结果行等宽，整行均可点击。
- Get 节点悬停、按住和拖动时，描边贴合可见的胶囊。按下分支等标准节点时，渐变光带沿顶部轮廓扫过一次。启用减少动态效果后只显示静态反馈。
- 单击节点上的开关即可切换布尔常量或分支条件默认值。分支节点的默认值文字仅供阅读，按下开关不会选中或拖动节点。条件引脚已接线时，运行时仍使用连线传入的值，修改默认值不会断开连线。

- 按 [Unreal Engine 的键位](https://dev.epicgames.com/documentation/en-us/unreal-engine/blueprint-editor-cheat-sheet-in-unreal-engine)，在可编辑画布空白处按住下列键再单击左键：**B** Branch、**D** Delay、**S** Sequence、**G** Gate、**F** ForEach、**M** MultiGate、**N** Do N、**O** Do Once、**P** BeginPlay。
  拖动不创建；点节点、引脚或连线保持原行为。创建沿用右键搜索的命令，可一次撤销。事件图已有启动入口时，**P** 定位它；函数图不添加启动入口。单按 **F** 松开后，画布平滑居中并缩放到选区，无选区时适配全图，自动放大最多到 150%。
- 触控板滚动平移按输入距离的 65% 移动，右键拖动保持跟手，松手后短距离滑行。水平和垂直方向分别判断边界。能放下的方向保留完整内容，放大后可从一端平移到另一端。靠近边缘继续拖动会产生阻尼，松手后回弹。
- 在支持注释的画布中，单按 **C** 给选区加注释；无选区时在视口中央创建空注释。只支持布局整理的独立蓝图不会写入注释。

- 主动点选图中节点时，如果右侧属性页被其他页签盖住，会切回属性页。清空选择、调试定位和后台刷新不会切页；手动关闭的侧栏保持关闭。

- 导入[对象函数包](../../examples/blueprint/object/README.md)后，节点库以对象类型分组，标明构造对象与对象方法。
  可按方法名、字段名或事件名搜索。拖入时沿用创建库调用的 Project Command，属性面板中的对象槽决定同一实例里的调用目标。

- 从变量面板拖动时，指针对齐预览标签右上角。在画布空白处松手后选择 Get，或按住 Ctrl / ⌘ 直接拖放，读取节点的胶囊中心对齐松手点。

- 从变量面板拖到兼容的数据输入引脚可直接创建并连接 Get。已有连接时，新 Get 会替换原连接，一次撤销可移除新节点并恢复原连接。拖到数据输出引脚可创建 Set 并接入数据，执行线仍由作者连接。类型不符或修饰键方向冲突时，保留原图并给出提示。

- 在支持自动接线的独立画布搜索变量名即可读取或设置已有变量。可组合输入 `get speed 局部` 或 `set speed 实例` 区分同名声明。从引脚拉线时只列出方向、类型兼容的读写操作，选择已有声明不会重复建变量。

- 节点库和画布搜索支持直接输入 `+`、`-`、`*`、`/`、`×`、`÷`、`!` 和中文运算名称。拉线搜索时，节点名后会列出匹配的数据引脚，创建后该引脚对齐松手点。多个引脚兼容时每个引脚单列一项。输入 `- b` 可接到减数，输入 `print duration` 可接到打印时长。

- 悬停或选中独立蓝图的紧凑算术、数值赋值节点时，点击未接线数值输入旁的 `…` 输入常量，确认后生成可见的常量节点并接线。展开 Print String 可就地编辑未接线的持续时间。输入中按 Esc 不会修改作品。

- 在独立蓝图中，从空闲输入或输出引脚拉到画布空白处，搜索框按方向和类型过滤节点。选择后创建并自动接线，Esc 取消。支持的值引脚还可提升为实例变量，输入生成 Get，输出生成 Set，后者需要另接执行线。

- 在特效内嵌蓝图中，从层级拖入粒子系统、粒子发射器、烟火模拟、烟火发射器或锚点，会在松手处创建引用胶囊。同一对象的多个胶囊共用绑定。纹理资源槽无法作为控制目标，拖入时会显示提示。
- 从胶囊的输出引脚拖到空白处，可按对象类型搜索操作。例如在粒子发射器的菜单里输入「速率」或 `rate`，按回车即可创建「设置发射速率」并接入目标引脚。按 Esc 取消，确认后的节点和连线可一起撤销。

- 变量读取使用单行胶囊，赋值和常用算术、比较、逻辑节点使用紧凑布局。Print String 默认只显示执行、文本和后续执行引脚，点击标题右侧箭头可展开高级输入。高级输入已接线时保持展开。折叠只影响当前画布，不写入作品或历史。

- 独立文档支持在原图内生成节点副本，变量读写节点保留原声明绑定。跨图剪贴板只接受不依赖原图声明的片段。
- 独立文档的整理操作限于不含折叠组的图，支持自动排列、对齐和分布。自动排列在画布中预览，确认后才提交。

- `Timeline` 双击打开曲线面板。播放、循环、事件和等待由 VM 驱动。自动播放和忽略时间膨胀仅保留文件字段，面板不提供无效开关。参见 [Timeline](../../docs/architecture/blueprint-timeline.md)。
- 支持动态执行输出的 Switch、Sequence 与 MultiGate 可以在节点上添加引脚、右键移除动态引脚，沿用正式属性命令路径；固定引脚不走这条移除路径。

## 职责、范围与边界

- **负责**：节点/Pin/连线绘制，选择、拖放与缩放，属性和声明的本地草稿，层级投影，以及运行消息、断点和现场的只读展示。
- **作品规则**：图结构、类型与签名、属性解析、组织 reducer、Command 参数映射属于 `blueprint_editor`。
- **作品权威**：Host 接入唯一 ProjectSession，管理权限、修订、事务、历史、保存和迟到结果；前端不另建写入或 Undo 通道。
- **运行边界**：试运行、事件触发、调试控制复用 Host 的 `ApplicationRun` / `RunSession`；前端不编译、执行作者图或持有 Delay 续体。
- **文档边界**：`BlueprintDocument` 挂载保留式画布。保存、历史和运行控件由 Host 标题栏提供，图组织命令从画布对象的右键菜单进入。

## 功能模块与核心类型

| 模块 | 核心类型 | 主要作用 |
| --- | --- | --- |
| [`document`](src/document.rs) | `BlueprintDocument` | 文档画布与模板的生命周期；最后一个文档画布关闭后释放可丢弃来源和未发送意图 |
| [`blueprint_surface`](src/blueprint_surface.rs) | `BlueprintViews`、`CanvasGeometry` | 协调作者/只读图投影、选择、视图变换、交互草稿与画布几何 |
| [`blueprint_actions`](src/blueprint_actions.rs) | `BlueprintEditContext`、`BlueprintEditAction` | 冻结项目、资产、图和版本；将核心 `BlueprintEditKind` 排入正式编辑队列 |
| [`blueprint_palette`](src/blueprint_palette.rs) | `BlueprintPalette`、`PaletteDrop` | 搜索及拖入注册节点、精确函数库调用；目录变化退休旧拖放 |
| [`inspector`](src/inspector.rs) | `BlueprintNodeInspector` | 按工作台、项目、资产、图、节点和字段身份挂载属性行，管理输入草稿、租约和确认反馈 |
| [`node_inspector_domain`](src/node_inspector_domain.rs) | `NodeInspectorFrame`、`NodeInspectorCursor` | 从已交付作者投影定位选中节点，按来源、代次和字段分发变化 |
| [`author_members`](src/author_members.rs) | `BlueprintAuthorForm`、`DeclarationContext`、`LibrarySourceView` | 变量、类型、函数/任务、库引用和复用声明表单 |
| [`member_variables`](src/member_variables.rs) | `MemberVariablesPanel` | 按实例与当前图分组的变量树表。创建、修改、删除以及拖入画布创建 Get / Set 均按来源图和声明身份提交一次命令。切图会丢弃旧图草稿与局部选择 |
| [`member_functions`](src/member_functions.rs) | `MemberFunctionsPanel` | 可独立挂载的函数树表、签名草稿、精确图导航与删除确认 |
| [`slot_inspector`](src/slot_inspector.rs) | `SlotInspector`、`SlotTypes`、`SlotRequest` | 嵌套值表单保留真实字段、变体和库类型身份。数组增删只更新末项子树。切换参数或追加元素超出路径预算时，保留原选择、草稿和修改状态 |
| [`debugger`](src/debugger.rs)、[`debugger_inspection`](src/debugger_inspection.rs) | `DebuggerView`、`DebuggerModel`、`DebugInspectionModel` | 变量、监视、堆栈、断点和现场独立分页，当前页填满调试侧栏，输出 `DebuggerIntent` |
| [`variable_inspection`](src/variable_inspection.rs) | `BlueprintVariableInspection` | 向独立变量查看器提供已授权调用帧、实例成员、Pin 与故障快照的展示投影 |
| [`blueprint_debug`](src/blueprint_debug.rs) | `BlueprintDebugContext`、`BlueprintDebugRequest`、`BlueprintBreakpointMarker` | 精确冻结源码上的断点意图及标记，不进入作者历史 |
| [`blueprint_messages`](src/blueprint_messages.rs) | `BlueprintMessages` | 将 Host 已授权的运行输出投影为消息 |
| [`geometry_receipt`](src/geometry_receipt.rs)、[`content_receipt`](src/content_receipt.rs) | `BlueprintGeometryReceipt`、`BlueprintContentReceipt` | 校验来源连续性后更新局部展示；失败回退重新投影，不重发已接受命令 |

画布的 [Widget 入口](src/blueprint_surface/widget_impl.rs) 负责布局、失效和子控件访问。
[输入路由](src/blueprint_surface/widget_impl/input.rs) 先处理焦点和快捷键，再把指针意图交给
[指针路由](src/blueprint_surface/widget_impl/pointer.rs)。[按下](src/blueprint_surface/widget_impl/press.rs)
冻结操作目标和几何，[松手](src/blueprint_surface/widget_impl/release.rs) 复核当前操作并提交意图。
调用焦点、捕获等外部接口前释放共享状态的可变借用。

[画布绘制](src/blueprint_surface/widget_impl/paint.rs) 决定基础层与反馈层的顺序。
[绘制入口](src/blueprint_paint.rs) 保留共享 API，整节点和单独引脚的重绘使用相同的
[可见性与卡片布局](src/blueprint_paint/node.rs) 和 [引脚几何](src/blueprint_paint/pin.rs)。
平移缓存由 `blueprint_pan_cache` 和 `blueprint_pan_gpu` 管理。
层级投影位于 [`hierarchy`](src/hierarchy.rs)，图组织界面位于 [`organization_view`](src/organization_view.rs)。
这些是派生展示，不构成另一份可写作者图。节点族属性 schema 来自 `editor/blueprint`。

## 主要功能与交互合同

### 画布、属性与图组织

画布、节点库和时间轴跟随工作台主题。深色画布使用石墨灰底和低对比度网格，节点正文跟随工作台面板色，标题以低饱和度底色区分用途。切换主题会刷新平移和拖动画面，保留搜索文字、节点展开状态与编辑草稿。作品中的颜色值、注释色和时间轴颜色预览不随主题改变。

引脚、连线、变量、函数参数、拉线搜索与调试查看器共享[蓝图类型色表](src/blueprint_theme/type_palette.rs)。
16 个类型族各有深浅配色。执行线在深色下接近白色，在浅色下用深灰蓝。数据线沿用输出引脚色，隐式转换在输入端用目标类型色的小菱形提示，缩放低于 55% 时隐藏。
类型名和方向仍用文字表达，连接资格由领域模型判断。同一色族不保证可互连。

- 空白画布右键点击打开“添加节点”搜索弹层；复用共享注册表的中文、英文、别名与描述过滤。
  点击候选或用 ↑↓、Enter 选择，Esc／外点取消；创建位置冻结为打开处的图坐标。
  右键拖动仍是平移；弹层内滚轮只滚结果。切图、能力变化、Busy、视口／相机／租约变化
  会关闭旧弹层，搜索和取消均不产生作品历史。弹层使用正式 TextInput／Button、焦点作用域
  和 Portal 绘制，输入框和候选按钮上的键盘输入不会交给底层作品快捷键。
  文字输入、剪贴板完成、ValueChanged、辅助技术设值及 IME 提交共用查询同步点；
  确认前读取实际当前文字，同帧粘贴后 Enter 不会沿用旧结果，旧按钮动作不套新索引。
- 独立蓝图的主事件画布可通过搜索添加 InputEvent，也可按住 **I** 单击空白画布创建。两种方式均默认绑定 Enter；**I** 只是编辑器快捷键。
  节点提供 Pressed、Released 两个执行输出及 Name 类型的 Key 数据输出。Key 返回绑定的稳定输入 ID。
  Inspector 的 Input Key 可改绑鼠标按钮、触控板手势或键盘键。节点标题、属性面板标题和当前键位使用对应的设备图标。
  旧的单边沿输入事件按原有连线运行，Inspector 继续提供 InputEvent 的键位和修饰键配置。
  「鼠标」「手势」「键盘」三组默认收起，可分别展开。搜索时显示匹配选项。
  键盘选项包括字母、数字、常用导航和编辑键，鼠标选项包括左键、右键和中键。
  手势选项包括支持原生手势阶段的触控板捏合和旋转。开始对应 Pressed，正常结束对应 Released，取消结束时不执行 Released。
  改绑保留事件阶段、节点身份和已有连线，作为一次作品编辑进入撤销和保存流程。
  Modifier 区域的 Command、Alt、Shift、Control 可分别勾选。运行时要求修饰键与勾选组合完全一致，
  全部未勾选时匹配无修饰键输入。释放事件要求按下和松开时均匹配所配置的组合。
  试跑后点击运行画面取得焦点，再按键或点击鼠标触发事件。运行中的绑定来自本次冻结的蓝图版本。
- Host 通过 `BlueprintAvailability` 投影实际操作能力，缺失、未知或不匹配的能力在受管
  视图禁用。节点库、画布确认和属性／组织入口都复核能力，导航和复制保持只读用途。
  正式 Host 构造及文档重绑定时立即提供默认未知投影，不能等待输入发生后才建立能力边界；
  未接此能力桥的独立 Rust 视图保留原宿主合同，不借输入快捷键标志推断授权来源。
  前端不查询 Session，也不将可用状态当作最终授权；所有确认仍走原 Project Command。
  操作失败通过工作台 Message 播放中文提示并更新状态栏，保留此前成功的作者状态和已提交等待回执的投影。
  画布保留操作失败的辅助技术说明，不绘制错误横幅。Sequence 等待顺序警告在选中时通过 Message 提示一次。
- 普通节点使用 30 px 标题和 24 px 端口行距，标题填充贴合边框内沿。选中使用 2 px 细边，深浅主题均使用工作台强调色。
  新建 Event BeginPlay 默认宽 200、高 80，InputEvent 默认宽 200、高 126 以容纳三个端口。
  参数较多的事件会按端口数量增加高度，已有图沿用保存的节点尺寸。
  新建四则运算节点按端口数量收紧默认高度。
  指针移入或移出端点时，柔光和相连线的粗细在约 100 ms 内过渡。悬停显示类型与方向。
  拖线提示区分可连接、隐式转换和不可连接。预览模式或视觉目标与松手候选冲突时隐藏提示。
  执行 Pin 保留箭头，数据 Pin 的空心与实心分别标识未连接与已连接。
- Pin 与已有连线重叠时，按住 Pin 开始拖线；点击 Pin 以外的线身可选择连线。拖动连线时，自由端跟随指针，控制点约束在两端之间。指针与起始 Pin 重合时只显示端点反馈。
  悬停仅突出指针下的线。选中时用外轮廓标明断开该输入会影响的所有线，保留线芯颜色。
- 调试流光沿当前节点轮廓和实际执行线移动，按路径长度采样渐隐尾迹。连续两个节点间只有一条执行线时才点亮该线，持续一秒。缺少连线或存在多条候选分支时只标出节点。减少动态效果时使用静态节点轮廓。
- 从画布空白处左键拖框替换选区，按住 Shift 拖框追加。Ctrl/Cmd 拖框只移除框内已选节点，Ctrl/Cmd 单击仍切换单个节点的选中状态。
  从左往右只选完全包含的节点，从右往左选与框相交的节点。按住 Shift + Ctrl（或 Shift + ⌘）可从节点内部强制开始框选并替换选区。
  框选期间按 Esc 取消预览，保留原选区和主选节点；随后松开鼠标也不会提交选区或新增撤销记录。
  画布聚焦时，Ctrl/Cmd+A 选中当前层级可选的全部节点，包括视口外的节点。折叠区块隐藏其成员，进入区块后可以选择该层级的成员，嵌套折叠区块遵循同一规则。

- 在节点库的「流程控制」分类或画布右键搜索中，可找到整数／字符串开关、限次执行、交替、门控、序列与循环节点。支持按英文节点名（如 `ForLoopWithBreak`）或中文别名（如「可中断循环」）搜索。节点库、搜索结果、画布标题、层级与属性面板共用每类流程节点的图标。
- 内置节点库遵循 `NodeTemplate::ALL` 和共享分类；动态 Pin 使用作者签名及稳定 `PortId`，不由前端补造 `Any` 端口。
- 节点库目录的外观与文档更新分离。节点移动、属性修订、项目历史状态及短暂 Busy／
  能力核对不改变列表颜色、提示条、展开、搜索或滚动位置；只在目录、搜索、主题或
  实际创建能力变化时刷新。完整来源、几何和能力仍立即退役旧拖放，暂态保留的外观
  不能用于授权。原因及本轮验证见[节点库刷新修复](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-palette-refresh.md)。
- 画布上的 Print String 节点提供独立的文本行，双击可在原处编辑打印文本。
- 拖动、连续输入和布局整理只更新 Draft；确认一次命令，取消零命令。
  前一次编辑的回执到达后，若同一修订的移动权限仍在核对，画布会保留下一次节点拖动。即使先松手，也要等权限通过、目标和版本校验成功后才提交。权限被拒绝时取消这次拖动。
  拖动期间按 Esc 会取消当前指针捕获，以及节点移动或连线草稿。松手落空或目标 Pin 不兼容时，保留原连线和撤销历史。
  默认按 Alt 或 Ctrl 单击引脚或线身可断线。在支持组合连线命令的画布上，按 Ctrl 或 ⌘ 拖动只有一条连接的引脚，可把这一端迁移到另一个兼容引脚。拖回原处、落空或取消均保留原连接。
  将未接线的单个节点拖到线身，出现“松手插入连线”时松手，按引脚顺序使用第一对可见且兼容的输入和输出。移动、接入两端一起撤销。未出现提示时只移动节点。
  可以从已连接的数据输入 Pin 拖到另一个兼容输出，也可以从另一个兼容输出拖到该输入。
  两个方向都在松手确认后以一次连接命令替换旧连线，撤销一次即可恢复原连线。
  再次连接已有连线的同一对端点时，两个方向均结束草稿，保留原连线和撤销历史。
  松手落在不兼容 Pin 上时，工作台使用标准 Message 显示警告。
  进入 Busy 或编辑上下文变化时，尚在前端队列中的节点移动立即失效。已交给 Host 的移动仍消费原回执，后续指针草稿按原输入规则独立校验。
- 节点、连线、注释和区块的右键菜单提供对齐、等距、布局预览、注释框、折叠组、组内边界 Pin、连线命名，以及普通/纯函数/异步任务抽取。布局预览期间显示确认和取消，进入区块后显示返回上层。画布空白处仍可右键搜索节点。
- 组织数据写入 `GraphData.presentation`；边界节点和 sockets 是真实图的投影，不增加运行包装节点。组织 reducer 和成员移动由核心领域实现。
- 注释/组尺寸与颜色有独立属性 Draft；未操作色板不量化原浮点颜色。已发送命令继续消费原结果，取消不补偿已接受修改。
- 右键事件节点可请求“触发此事件一次”；前端仅输出完整 `EventOnceRequest`，Host 校验、准备并运行，不合成参数输入。

独立 Pin 效果调试宿主可以使用 [`PinEffectsTuning`](src/pin_effects.rs) 的参数范围和步进生成滑杆，
通过 `BlueprintViews` 更新吸引、融合和排斥的绘制。固定预览使用当前图投影的端口与图坐标偏移，
只读手动预览可在真实画布拖动 Pin。两种预览均复用画布绘制，调参状态随视图保留，
作品的连接资格仍由原有命中、类型和命令校验决定。

融合感应距离、磁吸强度、柔度和连接颈判定统一按图坐标计算，缩放只转换显示尺寸。默认连线吸附半径为 48 图坐标单位。
排斥默认感应距离为 32 图坐标单位，按原始指针到 Pin 圆心的距离平滑增压，相切后保持最大压力。
可视线头被限制在最近两个不兼容 Pin 的外缘之外，执行 Pin 按实际圆角矩形及双方描边计算相切。此约束不改变松手命中。
单目标取修正后线头与目标的中点，双目标取三个圆心所成三角形的内心，压力取两者较大值。
若中点或内心落入线头或附近可见 Pin，则移到可用轮廓边界。重叠遮挡导致找不到安全位置时跳过该帧笔刷。
融合连通时，按磁吸后线头的位置感应邻近互斥目标，保留融合液滴并将液化压力乘以融合时排斥压力比例（默认 70%）。
画笔半径默认 24，压力上限 65%，膨胀系数 0.12，膨胀次数 8。
每帧从刚绘好的画面逆向采样，次数控制当前帧内的坐标变换。

### 节点属性面板

- 工作台挂载 `BlueprintNodeInspector`。面板复用编辑器的双列属性行、标题和单滚动区。
  节点／参数／高级使用原生 Collapse；前两组默认展开，高级默认收起。收起组卸载对应行和订阅，
  输入草稿期间点击组头会保留展开状态和输入焦点。工作台在每次按下鼠标主键前核对组头资格，
  因此同一帧中先键入、再点击也能保留刚输入的内容。按 Esc 取消后可继续折叠。
  标题显示节点类型，实例名称在「名称」行编辑。普通字段使用 Checkbox、TextInput、Select、
  ColorPicker 或 InputNumber，复合函数库值使用 Slot 表单，错误模式使用独立确认和取消按钮。
  画布双击值和重命名入口仍可使用画布输入，确认与属性面板共用 `BlueprintViews` 的字段反馈和作者意图队列。
- `InspectorPanel` 按完整目标、字段键和控件类型保留行。结构变化读取字段和选项并核对挂载，
  来源游标连续的值变化经 `InspectorController` 找到可见订阅，再读取实际变化字段。
  上下文变化及时更新准入和回执，稳定字段控件保留光标、焦点和输入法组合。
- 高级区的「位置」和「尺寸」各占一行，分别显示 x/y 和 w/h。数字框显示整数并支持横向拖动。
  位置和尺寸分别核对移动与属性能力，未确认的编辑保留为临时草稿，未编辑的字段保留作者值原有精度。
- Print String 的颜色行显示色块与 HEX。点击可在字段旁打开 ColorPicker，支持八个常用色、
  HEX、RGB、HSB 和透明度。点选预设、结束拖动或确认数值经原属性命令应用颜色，未改动时沿用原始作者值。
- Host 的 `Qualified`／`BusySuspended`／`Invalid` 状态控制展示来源。`BusySuspended` 暂存同一来源的
  控件与 Draft，确认须等待有效上下文。`Invalid` 清退本地草稿，已发送 Command 由原会话消费。
  恢复时核对授权来源和与原请求匹配的回执。取消文字草稿由 TextInput 抑制对应的当次失焦提交，
  仍聚焦时的新输入沿用原字段的确认策略。
- 桌面可设置 `CELL_INSPECTOR_TRACE=1`，选中浮点常量并水平拖动后松开。收起高级组时预期
  `reads=0 writes=[]`；展开后预期 `reads=1 writes=["position.x"]`。两次拖动均预期
  `mounted=0 removed=0 layout=0 structure=false`。计数范围是属性面板字段读取、回写和布局。

### 注释与方法边界外观（2026-10-28，待验证）

- 注释使用独立标题带和透明正文，选中仅显示细描边，不绘制边／角 handle 或角部抓手。
- 标题栏拖动沿用原有注释与成员移动；四边及角部使用屏幕逻辑像素感应带和对应缩放光标，
  缩放只改变注释位置／尺寸，不移动成员。过程为本地 Draft，确认一次 `PutComment`，
  取消、无变化或失效上下文不提交；回执退休同时核对位置和尺寸。
- 注释标题沿用原字段；多行时首行展示标题，后续行展示说明，不增加作品格式字段。
- 方法 FunctionEntry／Return 及折叠区块输入／输出卡片共用双行紫色标题、轻量表面与
  名称／类型分列，绘制、Pin 命中和连线使用相同端口几何，不修改参数身份或执行语义。

按本轮用户要求，只完成源码与格式整理；未构建、未运行单元测试或 Native/Web 验收，
没有创建／打开蓝图。项目重构完成后再核对多缩放级别、四边／四角、取消与回执、只读／
Busy／切图失效、零／多参数及长名称，并补保存重开和实际界面证据。

### 声明、库类型与控件引用

- 函数/任务使用唯一入口与返回节点表达签名；声明表单管理接口，普通节点库不直接新增这两个节点。
- 独立函数面板按名称与签名筛选，展开函数查看输入与返回值。选中函数后使用「打开实现图」或按 Enter，宿主按当前作者上下文和 `GraphId` 导航。
- 新建函数复用声明草稿，输入名称、类型及返回值后确认一次。高级选项提供纯度与可见性，初始可见性为私有。删除前展示实现图和本地引用，宿主命令校验完整依赖并返回拒绝原因；作者投影更新后刷新行。项目或图切换会关闭旧草稿，同一来源的旧版本草稿可取消。
- 库字段保留完整导入身份、`FieldId` / `VariantId` 和真实签名；Record/List/Enum/Color/Vector 使用有界嵌套表单，不改写为本地类型或 JSON 文本。
- 已连线输入的属性值是断线后的 fallback，不是上游运行值；重置只移除显式覆盖，不制造缺省零值。标量和复合字段均只在重置按钮发出 `Activated` 时请求一次重置：按下不提交，移出按钮后松开不提交；在按钮内完成点击、键盘 Enter 或 Space 确认与辅助技术激活使用同一入口。
- 对象绑定与公开 Number 属性选择器使用已授权目录和不透明选择键；业务错误模式沿既有作者意图确认，不由前端创建运行端口。
- UI 控件引用来自 Host 的精确 UI/画布上下文；前端不读取运行 Widget 值作为作者选项，也不展开资源私有控件。

### 视图、来源与运行展示

`BlueprintEditContext` 完整绑定项目、资产、定义/图、项目版本和文档版本。
同资产切图也须退休旧输入、几何和回执；已发送请求继续由 Host 消费，冻结运行不随作者导航停止。
平移/缩放偏好按 `view_key()` 保留，最多 128 项；普通缩放为 10%–800%，适配大图可低于 10%，均不写作者历史。

声明投影使用已验证的共享 Definition；几何与内容回执只更新可丢弃展示缓存。
续租必须证明完整来源和相应 readset 不变；来源不匹配、旧快照仍被强持或语义资格失效时拒绝热补丁。
隐藏面板只延后 Widget 投影，不阻止 Host 消费命令、运行和授权结果；相同展示不反复请求布局或重绘。

运行控制位于宿主工具栏。断点请求绑定冻结源码和个人配置代际，调试模型只展示 Host 提供的帧、值、监视与轨迹。
调试面板挂载后才缓存已展示的模型。重新挂载只延续折叠和滚动位置，旧控件的操作立即失效，挂载失败时由宿主在下一次可见刷新重试。
暂停光标不等于已配置断点；定位源码、控制运行及权限判断仍由 Host 执行，前端不创建调试租约。
运行准备失败、运行诊断和操作提示使用工作台的标准 Message。控制台保留运行记录，状态栏保留运行状态。
Print String 的屏幕输出继续使用各运行区域的 Message。

2026-11-02 S2 输入限定片将 Inspector 刷新分为 Values／Structure／Context；值变化只
更新实际字段，仅上下文推进不重建字段和选项。字段 ACK 绑定原请求、binding、view 与
Draft 代次，旧确认不清新草稿；IME preedit 不被规范化值覆盖。显示延续只使用 Host 核准的
旧 snapshot／root lease，确认仍需原 Project Command 准入。Native 与真实新包的
编辑／取消／SDK运行／保存冷开范围及 Web、慢盘未验项见
[S2输入证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-storage-s2-input-2026-11-02/README.md)。

## 界面入口

- [`ui/document.eui.xml`](ui/document.eui.xml)：文档画布根。
- [`ui/hierarchy.eui.xml`](ui/hierarchy.eui.xml)、[`ui/palette.eui.xml`](ui/palette.eui.xml)：层级和节点库挂载点。
- [`ui/inspector.eui.xml`](ui/inspector.eui.xml)：挂载到共享面板外壳内的属性分组。
- [`inspector/templates`](src/inspector/templates.rs)：注册 `ui/inspector_*_row.eui.xml` 中的字段模板和样式。
- [`ui/author-members.eui.xml`](ui/author-members.eui.xml)、[`ui/slot-inspector.eui.xml`](ui/slot-inspector.eui.xml)：声明和嵌套值表单。
- [`ui/organization.eui.xml`](ui/organization.eui.xml)、[`ui/organization-properties.eui.xml`](ui/organization-properties.eui.xml)：图组织与属性 Draft。
- [`ui/debugger.eui.xml`](ui/debugger.eui.xml)：调试面板。

## 依赖关系

以下为主要**直接依赖**；完整列表以 [`Cargo.toml`](Cargo.toml) 为准。

| 依赖 | 用途 |
| --- | --- |
| [`blueprint_editor`](../../editor/blueprint/README.md)、[`blueprint`](../../blueprint/README.md) | 作者图、编辑意图、类型/组织规则，以及运行协议与只读定义来源 |
| [`editor_ui_shared`](../shared/README.md) | 模块注册、模板、稳定字段行、层级与颜色等共享前端基础 |
| [`eui`](../../eui/README.md)、[`eui_components`](../../eui_components/README.md)、`eui_winit` | 正式控件、组合输入、主题和平台 UI 适配 |
| `cell_project`、`cell_semantics`、`db` | 目标身份、版本、语义值和资源契约；不创建另一 ProjectSession |
| `cell_graphics`、`cell_icons`、`math`、`render`、`wgpu` | 节点/连线几何、图标和可选 GPU 绘制缓存；设备与提交归 Host |

本包不依赖 UI/Scene frontend 或 `app/cell_editor`；跨领域装配由 Host 完成。
执行边界见[输入、命令与作品权威契约](../../docs/architecture/editor-interaction-command-contract.md)。

## 验证与详细记录

当前文档工程的普通独立蓝图编辑见[领域接入](../../editor/blueprint/README.md#按文档打开的工程)。
[节点编辑第一版](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-node-editing-v1.md)与[连线编辑第二版](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-wire-editing-v2.md)保留 Reference 阶段的验收范围。前端意图不代表当前会话一定支持该操作。

普通独立图的常量与节点参数按原 Inspector schema 编辑，经 `blueprint.property_set`
进入同一个 Project Command；文字输入仅更新本地缓冲，Enter 或字段失焦确认一次，
Esc 取消。布尔和下拉选择以一次明确选择确认。忙碌、只读、多选、切图或旧修订不接纳
迟到字段提交；同值不排作者命令，普通 Float 的正负零仍保留实际作者字节区别。
高级行的 X/Y 使用 `blueprint.nodes_move`，宽高使用 `blueprint.property_set`。
两项能力独立更新相应行。核对能力期间，同一图保留上次可编辑的草稿，确认和出队核对当前操作能力。
Print String 的持续秒数使用 InputNumber，按 1 秒步进，保留输入的小数精度。
键入仅更新草稿，Enter 或字段失焦确认；方向键步进和步进器手势各确认一次变更，Esc 取消。
第四版的精确支持范围、历史／保存冷开及 Native 验收结果见
[节点属性编辑第四版](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-node-properties-v4.md)。

```bash
cargo test --locked -p blueprint_editor_frontend
cargo check --locked -p blueprint_editor_frontend --target wasm32-unknown-unknown
```

构建前运行[环境与验证检查](../../docs/development/build-and-test.md#验证矩阵)。修改作者能力还需 Host 集成、
保存重开及 Native/Web 实际交互；测试与历史证据不能代替当前运行验收。
调试接入见[调试实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-debugging-implementation-2026-10-11.md)，
局部投影及来源验证见[大文档 P1 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p1-progress.md)。
