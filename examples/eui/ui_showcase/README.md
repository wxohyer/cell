# Cell EUI Showcase

`Icons` 页面点击尺寸按钮右侧的“菜单图标”，可集中浏览 `cell/menu/` 的 9 个正式图标：
四格网格、新建文件夹、星光、类库、插件、闪电、图表搜索、火箭和节点关系图。
可切换 16/20/24/32px，选择图标查看实际来源、许可、DPI 与尺寸，并复制 key、Rust 或 XML 引用。

`ui_showcase` 是覆盖 [`eui`](../../../eui/README.md) 与
[`eui_components`](../../../eui_components/README.md) 的独立组件实验室。产品结构来自
[`design/products/cell-eui-showcase/`](../../../design/products/cell-eui-showcase/README.md)。

## 运行

先按[验证矩阵](../../../docs/development/build-and-test.md#验证矩阵)核对 LFS 字体，再从工作区根运行：

```bash
cargo run --locked -p ui_showcase
```

Web：

```bash
cd examples/eui/ui_showcase
trunk serve --locked
```

macOS 自动化或发布检查可把 `target/{profile}/ui_showcase` 放入标准 `.app` 的
`Contents/MacOS/`，并复用 [`macos/Info.plist`](macos/Info.plist)。这样窗口具有稳定的
`dev.cell.ui-showcase` bundle identifier，便于辅助功能和视觉验收工具定位。Desktop
优先使用系统 UI 字体，Web 使用逻辑 `system-ui`，两者最终都能回退到 Cell 内置字体。

窗口默认使用 1600 × 1000 逻辑像素，最小尺寸为 1180 × 720。
视觉检查时可用 `UI_SHOWCASE_PAGE=composites cargo run --locked -p ui_showcase` 直接打开指定分类；
可选值与左侧路由一致，例如 `general`、`data-entry`、`feedback`、`layout` 和
`diagnostics`、`icons`、`vectors` 和 `formulas`。

## BorderBeam · 边框流光

```bash
UI_SHOWCASE_PAGE=border-beam cargo run --locked -p ui_showcase
```

左侧“边框流光”或搜索 `BorderBeam`／“流光”进入独立页面；旧页面索引保持不变。
全部样本使用正式声明式 `BorderBeam` 单子内容装饰容器，没有示例专用绘制或计时器。
基础卡内包含真实 TextInput、Button 与点击次数读数，可核对动画不遮挡输入。
数量、周期、尺寸、线宽的 InputNumber 实时修改同一个正式控件；主题色／海洋渐变、
悬停模式、Light／Dark／密度切换均保留内容和参数。

页面覆盖 1／2／3 束均分、主题色与两种多色渐变、3／6／12 秒周期、56／100／160
方形渐变尺寸、1／2／4 线宽、Frame 根圆角继承、直角与裁剪容器中 `outset=0`。
默认仅主卡持续运动，其余样本悬停播放；“全部启动”用于并排比较，
“全部停止”停用全部流光，“恢复轻量展示”恢复默认开关组合并保留已修改参数。
减少动态按钮修改共享主题偏好，开启后隐藏装饰流光，不创建替代静态焦点边框。

`size` 是移动渐变方形的边长，不是沿边框的路径长度；过大的尺寸可能同时覆盖相对边。
流光只有视觉作用，不产生 ValueChanged 或业务完成语义。编译、自动回归、Native
窗口与浏览器视觉／交互验收分别记录，不由本页存在推断实际验收通过。

## Progress

`UI_SHOWCASE_PAGE=progress cargo run --locked -p ui_showcase` 直接打开 `Feedback & Overlay`。
也可搜索 `Progress`、`进度`、`Circle` 或 `Dashboard`。页首三张卡使用正式声明式 `ProgressBar`，
集中展示线形、圆环、仪表盘，自动／普通／成功／异常状态、默认／小号／自定义尺寸、
内外百分比与起中末对齐、隐藏文字、自定义文字、分段／多色、线性渐变、成功分段、
三种端点及四个缺口方向。主题颜色与几何均由正式组件提供。
尺寸卡的 `progress-demo-tiny-circle`／`progress-demo-tiny-dashboard` 使用精确 20 × 20 px 容器，
可真实悬停查看组件自己的 60% Tooltip。

`progress-demo-slider` 和“− 10% / + 10% / 归零 / 完成 100% / 重置 62%”按钮共同驱动
`progress.value`，同一个线形、圆环、仪表盘与百分比读数实时同步。读数分别记录 Slider Change、
按钮赋值及进度控件自身事件，后者应保持零。Progress 不进入 Tab 顺序，点击进度本体不会改变值；
宿主按钮使用正式焦点保留策略。此演示只管理应用视图状态，不写入项目作品。

圆环分段数和间距可通过真实 InputNumber 修改（例如 5 → 7 段、8 → 16 px），保持同一圆环实例。
第三张卡首个 Dashboard 的缺口角度由 InputNumber 在 0–295° 内调整，方向由正式 Select 切换
Top／Bottom／Start／End；旁边三个小样供对照。配置修改经同一 Progress 的 `set_config`，
跨主题保留；另有主进度 30%／成功进度 100% 的独立成功段示例。

第三张卡可真实开启／关闭活动高光、切换全局“减少动态效果”；初始高光关闭。
显式 Active 在 100% 仍保持高光，关闭后停止持续动画；减少动态效果使用共享主题偏好。
百分比、状态、事件计数和减少动态偏好在主题、密度与窗口尺寸变化后保留。
接口、语法和兼容范围见 [Progress 合同](../../../eui/docs/progress.md)。
编译、测试、Native/Web 实际交互与视觉效果分别验收，本页入口不代表这些门禁已经通过。

## Button

`General` 页通过正式声明式 Button 展示 primary / default / dashed / text / link、危险按钮、
深色舞台上的 ghost、24 / 32 / 40 px 尺寸、round / circle、前后图标和带语义名称的纯图标按钮。
示例 ID 使用 `button-demo-*`；不通过 CSS 假装悬停、焦点或禁用状态。

点击 `button-demo-loading` 的“开始任务”进入真实 loading，1.5 秒后恢复；旁边读数分别记录启动
和完成次数，loading 期间重复激活不会增加次数。静态 Loading、Disabled 和两行 block 同页展示。
Tab 切换焦点，Enter / Space 激活，Escape 取消按压。Overview 的禁用预览同样设置真实禁用属性。
接口、兼容边界与验证范围见 [Button 合同](../../../eui/docs/button.md)。

## Checkbox

`Data Entry` 页的首张卡片展示 Checkbox 基础三态、禁用三态、中英标签对齐、长文换行、
共享布尔绑定、外部选中／禁用控制，以及全选、半选、横纵排列、整组禁用。
示例 ID 为 `checkbox-demo-*`。两组布局共享三个选项值，主框 checked／indeterminate
由同一批选项派生；不维护另一套选择状态。Tab 聚焦，Space 松开切换一次，Enter 不切换。
对应接口和范围见[Checkbox 合同](../../../eui/docs/checkbox.md)。

## Switch

`Data Entry` 页的“Switch · 即时开关与受控状态”通过正式声明式 Switch 展示 Medium 44 × 22、
Small 28 × 16、中英文文案、正式图标、禁用开关、Loading 开关和只读状态。
文案根据两态中较长内容扩展轨道宽度，切换时不跳宽；示例没有覆盖主题尺寸和圆柄。
ID 统一为 `switch-demo-*`。Tab 聚焦，Space 松开或 Enter 切换，方向键左关闭、右开启，
Escape 取消按压。只读可聚焦，禁用和 Loading 阻止切换。

`switch-demo-controlled` 与 `switch-demo-mirror` 共享布尔绑定 `switch.value`；下方分别显示
当前绑定值、真实 Change 次数和最后事件值。宿主开启／关闭／重置只修改绑定，不增加 Change。
“设为 Loading／恢复可交互”直接修改这两个正式 Widget 的 Loading 状态，保留已确认布尔值；
恢复由宿主按钮显式完成，没有计时器或模拟后台任务。主题与密度切换保留绑定和事件读数。
本段说明演示入口，自动化测试、Native 运行与实际 Web 视觉验收仍需分别核对。

## SegmentedControl

`Navigation` 页在 Breadcrumb 后提供独立 SegmentedControl 卡片：24 / 32 / 40 px 三尺寸、
block 等分与窄容器、垂直排列、胶囊、中英文、正式图标和纯图标、单项／整组禁用、空值与
全部条目禁用。示例 ID 使用 `segmented-demo-*`；原顶栏主题选择及混合导航示例继续保留。
Tab 进入一组，四方向键循环并跳过禁用项，Space 选择焦点项；Enter / Home / End 不改变值。

受控两组仍使用已有 Number 下标绑定 `segmented.value`，用户只在实际选择改变时增加 Change；
“宿主选第 3 项／重置第 1 项”直接更新模型，“禁用／恢复”使用正式 Widget 状态，不伪造用户动作。
动态组沿真实 `push_segment` / `remove_segment` 更新，幸存项保留稳定 SegmentId；宿主选末项与
恢复原三项同样静默。移除当前项沿原 EUI 邻近选择策略，和 Ant 上游保留缺失 value 的行为不同。
动态读数观察同一个控件的当前下标和标签，不维护第二份选中状态。

本轮展示基础 Widget 与现有声明式数据项管线。SegmentedControl 在正式 UiTree 作者／Player 中
仍受 Data topology 边界限制，不能由本页演示推断已接入作者、Blueprint 或持久化。

同页 Rust API 的 ContextMenu 示例默认关闭，由“打开上下文菜单”真实按钮触发；选中条目、
点击外部或 Escape 后关闭，可再次打开。该 Popup 仍保留正式 BlockAll 策略；默认关闭使首次
进入 Navigation 时不会被离屏菜单拦截。根菜单按当前场景视口夹紧，不更改共享浮层透传规则。

## Splitter

`Layout & Container` 页首三张卡展示正式声明式 `Splitter`／`SplitterPanel`：横向、纵向、
像素／比例 min/max、三面板、固定面板、嵌套、禁用、空／单面板，以及 lazy 候选线。
每个舞台由零内距 SizeBox 给出明确尺寸，基础条宽 520px；分隔条保留组件主题默认值。
可用 `UI_SHOWCASE_PAGE=layout` 进入，搜索 `Splitter`、`分隔` 或 `分栏` 同样定位 Layout。

`splitter-demo-basic` 内真实 TextInput 与右侧文本共享 `splitter.note`；先输入文字，再拖动、
折叠、恢复并切换主题，核对相同子控件的内容仍保留。明确的折叠按钮使用 always 模式。
Tab 进入可调分隔组，方向键步进，Shift 加速，Home/End 到约束边；Escape 取消，
Enter 折叠前面板，Shift+Enter 折叠后面板。折叠保留子树，不销毁输入对象。

`splitter-demo-controlled` 与 `splitter-demo-mirror` 由真实 typed Splitter Action 协调：
一个源发出尺寸变化时，只静默更新另一个控件，不回写源的活动拖动草稿或编辑租约。
下面分别记录 Start／Resize／Complete／Cancel；读取实际尺寸、Host 50/50／重置与主题
刷新不增加用户计数。“禁用／恢复两组”使用正式 enabled 状态。

lazy 舞台拖动时只更新候选线与候选读数，面板内容在松手后更新；Escape 取消保留原尺寸。
这些是应用视图状态示例，没有增加正式 UiTree／Player 作者数据或保存协议。
编译、自动测试、Native 与 Web 实际交互和视觉需要分别验收，示例存在不代表已经通过。

## DatePicker

`Data Entry` 页首卡片展示单日期输入、显式确认、DD/MM/YYYY 双向绑定、日期范围、只读输入、
禁用、空值与 24/32/40px 尺寸。示例 ID 为 `date-demo-*`。文本输入 Enter 确认，点击年月快速
导航，Escape 取消；确认模式的下方读数只在确认后更新。接口与独立验收范围见
[DatePicker 合同](../../../eui/docs/date-picker.md)。

## TextInput

`Data Entry` 页的 TextInput 专用卡片展示 24 / 32 / 40 px、四种 variant、error / warning、
真实 disabled / read-only、前后文本与图标、clear、UTF-16 硬上限、扩展字素软计数、
中文 / emoji、密码显隐和既有多行模式。示例 ID 使用 `text-input-demo-*`。
受控输入与只读镜像共享 `text-input.value`，旁边分别记录 Change / Enter / Clear 次数。
“切换前后缀 / 计数”使用正式 Button 的 `ActivationFocusPolicy::Preserve`，指针点击时
保持原输入焦点、选区与 IME 预编辑，再修改同一个输入对象；键盘 Tab 仍遵循真实焦点导航。
“宿主赋超上限值”显示完整权威值，
不会伪造用户事件。顶栏切换真实主题与密度，示例 CSS 只指定宽度，不绘制假的交互状态。
接口与独立验收边界见[TextInput 合同](../../../eui/docs/text-input.md)。

## InputNumber

`Data Entry` 页的“InputNumber · 文本选择与纵向步进”提供整数、负小数、非整步起点、最小／最大
边界、前缀与单位、只读及隐藏按钮七组示例。可用 `UI_SHOWCASE_PAGE=data-entry` 直接打开。
文本区点击定位光标，鼠标拖选或全选后输入替换值；Enter 或普通焦点转移确认，Escape 撤销。
右侧按钮悬停淡显，当前上／下半区有放大微动画；单击增减一个 `step`，按住后纵向每 8 个
逻辑像素调整一个完整步长，向上增加、向下减少。`0.15` 起点以 `0.1` 调整后保留其小数偏移，
不会先吸附成 `0.2`。隐藏按钮示例只允许文本编辑，鼠标拖动文本只改变选区。

## Slider

`Data Entry` 页的“Slider · 数值与区间”集中展示连续单值、step、InputNumber 双向绑定、typed Range
区间绑定、整段拖动、marks/dots、仅刻度模式、included=false、reverse、disabled、提示控制和
纵向单值／反向区间。可用 `UI_SHOWCASE_PAGE=data-entry` 直接打开。圆柄位置不做追赶缓动，
颜色、尺寸和焦点状态使用主题动画；Tooltip 不参与指针命中或夺取编辑焦点。
温度示例 `slider-demo-marks` 只显示 0、26、37、100 四个显式刻度点，仍按 1°C 调节；
`slider-demo-dots` 单独展示每 10 一格的步长圆点，避免把每一度都画成重叠圆圈。

示例 ID 统一使用 `slider-demo-*`；`slider-demo-bound` 与 `slider-demo-input` 共享
`demo.slider-value`，`slider-demo-range` 与文本读数共享 `demo.slider-range`（`UiValue::Range`）。
区间读数只是展示格式，真实绑定事件保持 typed 数值对。接口、兼容边界与验收项见
[Slider 合同](../../../eui/docs/slider.md)。本段描述演示入口，不替代 Native/Web 实际验收。

## ColorPicker

`Data Entry` 页的“ColorPicker · 颜色与渐变”通过正式声明式入口展示单色及渐变绑定、
HEX／RGB／HSB 输入、透明度、清除、三档触发器尺寸、分组预设、禁用透明度、锁定格式、
禁用状态、Hover、弹出方向和内嵌面板。ID 使用 `color-demo-*`。
`color-demo-bound` 与 `color-demo-inline` 共享 `demo.color-value`；渐变触发器与文本读数
共享 `demo.color-gradient`，值通过规范化 CSS 文本传递。

接口、颜色精度、兼容边界和独立验证口径见 [ColorPicker 合同](../../../eui/docs/color-picker.md)。
演示存在不代表 Native／Web 实际验收通过，实际结果需核对对应运行证据。

## Runtime Console

按反引号键 `` ` ``，或点击底部状态栏的 `Console`，会从状态栏上方向上展开 Runtime
Console。再次按 `` ` `` 或 Escape 关闭并恢复之前的焦点。控制台复用正式
`ConsoleSession` 历史/输出模型和 Core 命令分发，不执行操作系统 Shell。

```text
ui.frame status
ui.frame fixed 30
ui.frame fixed 60
ui.frame max
ui.frame dirty
clear
```

`fixed` 和 `max` 持续绘制；`dirty` 只在输入、失效和动画期间绘制，空闲时停止请求新帧。
Showcase 默认使用 `dirty`，避免组件实验室空闲时持续占用 CPU；需要连续观察性能统计或
执行基准时，再显式切换到 `fixed` 或 `max`。PassThrough `StatOverlay` 每 250 ms 发布一个
采样窗口的平均帧间隔和平均 CPU 帧耗时，并作为 Portal 单独重建，不触发布局或基础场景
Mesh 重建。`dirty` 模式显示 `Redraw Hz`：它是事件驱动重绘频率，不等同显示器刷新率。

## 分层

- `ui/showcase.eui.xml`：产品壳、导航、分类页和当前声明式控件示例；
- `ui/showcase.eui.css`：使用 EUI 语义 `token(...)` 的 Showcase 外观层；
- `src/native.rs`：只通过 Rust API 提供的 EUI 控件，以及 `eui_components` 预览；
- `src/ui.rs`：路由、绑定、事件处理和真实宿主渲染指标。

自定义工厂仅属于示例应用，不会把 `eui_components` 或产品结构反向引入 `eui`。
`EditorWorkspaceShell` 预览同时覆盖 Activity Bar 与 Side Bar：48 px rail、Primary/Global
分组、Badge、Tooltip、键盘切换、再次点击折叠、Overflow 以及右键固定/隐藏。
Layout 页面包含使用共享命名 image atlas 的 NineSlice Frame Brush，用于核对四角、边缘和
中心拉伸，并显示 16 shared vertices 的性能契约。
同页 SDF Frame 使用 atlas distance metadata 与运行时 shader 解码，独立展示 fill、stroke、
glow 和缩放边缘；它用于视觉验收，不代表普通 Frame 默认切换为纹理路径。

顶部 `Dark / Light` 与 `Compact / Comfortable` 是可交互验收入口。Showcase 在切换时按新的
Theme 重新解析声明式 CSS Token，并让根 Canvas、基础容器、组合控件和状态栏使用同一外观；
切换使用 `DeclarativeUi::set_theme` 原地更新，保留 Widget ID、未提交输入、当前页面与字体
图集及其 Retina 缩放；不会重新构建组件实验室。

本示例显式启用 `eui/all-widgets`。页面是代表性视觉场景，不是控件或工厂标签盘点；
当前正式标签与 feature 见 [控件总表](../../../eui/docs/component-catalog.md)。

Navigation 页包含声明式 `Breadcrumb`：单级默认路径、祖先激活、整体禁用、空路径和
230 px 窄容器中的长路径；长路径还包含重复标签与禁用祖先。点击可用祖先或使用键盘
导航后，示例状态和底部状态栏显示 `UiSelectionKey`，区分显示名称与稳定身份。
可用 `UI_SHOWCASE_PAGE=navigation cargo run --locked -p ui_showcase` 直接打开。

Data Display 页的 Rust API 示例包含完整 Inspector：可搜索属性、Collapse 分类、收藏、
已修改过滤、高级属性、默认值恢复，以及由标准 TextInput/Switch/Select/Number Widget
组成的属性行。

Frame CPU mesh 对比使用 `cargo bench --locked -p eui --bench frame_render`，分别覆盖 1000 个
analytic、NineSlice 和 SDF fill/stroke/glow Frame。

## 验收证据

- `cargo test --locked -p ui_showcase`：构建、路由和首帧几何；
- `cargo run --locked -p ui_showcase`：桌面指针、键盘、浮层、滚动和视觉检查；
- `cargo check --locked -p ui_showcase --target wasm32-unknown-unknown`：Web 目标编译；
- `cd examples/eui/ui_showcase && trunk serve --locked`：浏览器 WebGPU、输入、浮层和视觉检查；
- 桌面运行与 wasm 编译都不能替代实际浏览器验收。

## 性能基准

Showcase 同时是 EUI 的消费方性能基准，覆盖历史兼容帧、transition 完成后的真正干净帧，
以及 12 帧 Drawer Portal 动画：

```bash
cargo bench --locked -p ui_showcase --bench showcase
```

常规渲染应保持一个 GPU batch/draw call；CPU paint range 数只用于验证 painter order，
不应再直接转化为 draw call。完整口径见
[EUI 性能架构](../../../eui/docs/performance.md)和
[性能基准测试](../../../docs/development/debugging-and-performance.md#性能基准)。

## 图标资源验证页

```bash
UI_SHOWCASE_PAGE=icons cargo run --locked -p ui_showcase
```

也可点击左侧“图标资源”。此页注册 51 个 Cell SVG 和 3 个测试资源，全部使用同一
`IconResourceContext` 与图片图集。搜索/分类、16/20/24/32 px、来源详情和复制引用用于
维护检查；Tree、Tab、ActivityBar 与 Workbench 使用正式控件。向 Workbench 输入文字后，
移动页面到 Primary / Secondary / Panel，再切换主题，检查图标与输入内容保留。

“错误与恢复”提供缺失引用、清空、重复注册、非法 SVG、同 key 替换和预算不足场景。
重复/非法输入验证真实共享库的原子拒绝行为，预算场景使用隔离的小预算实例；成功替换
只针对专用 live 包。状态区显示结果，统计按钮显示准备后的快照，不通过持续刷新制造绘制。
该页不负责文件导入、磁盘持久化或画布三角化。新增图标流程见
[`cell_icons` 维护说明](../../../icons/README.md)。

## 二维图形验证页

```bash
UI_SHOWCASE_PAGE=vectors cargo run --locked -p ui_showcase
```

左侧“二维图形”使用相同 SVG 文档对照 GPU 矢量合成与 CPU 光栅结果，包含孔洞、开放
路径填充、圆弧、变换、描边、线性渐变、径向渐变和非法输入。缩放范围 25%–800%；平移
与旋转同步作用于两侧视图，主题切换保留当前样本和视图参数。线性渐变包含三个色标，
径向渐变使用偏心焦点及旋转、非等比渐变变换，供矢量与光栅对照验收；非法输入清空旧结果。

64 逻辑像素的初始图形在 DPR 2、800% 时请求 1024 物理像素；光栅最长边限制为 512，
超限会明确显示像素放大提示。矢量最长边限制为 1024；DPR 较高时超限会停止提交矢量并
显示降低倍率提示，光栅对照继续显示。降低倍率后可恢复。解析只发生在样本首次使用时，平移、旋转、换主题与滚动
不重新解析、三角化或光栅化。CPU 几何缓存上限为 4 MiB，光栅只保留当前样本的一份结果。
“复用 ×1000”通过共享几何缓存重复请求当前有效结果，诊断显示操作计数与缓存字节，
不将这些计数报告为 GPU 时间。

GPU 诊断来自真实宿主帧统计，显示累计矢量准备次数、累计几何上传字节，以及当前受预算管理
的矢量、光栅、几何和 MSAA 字节。仅这些值变化才更新标签；GPU 缓存命中不会触发刷新，
避免诊断重绘再次产生命中而造成持续绘制。

定向回归：`cargo test --locked -p ui_showcase vector_lab::tests`。实际桌面与 Web 的
边缘质量、旋转、裁剪和交互仍须运行本页单独验证；测试通过不等同于视觉验收。

## Slot 布局验收

独立 Slot 分类提供 AnchorPanel / OverlayPanel 舞台（`UI_SHOWCASE_PAGE=slot-layout`）：父级 Slot 提供全部宽度与固定高度，
右上工具保持 16px 角落偏移，底部工具使用 50% 内容宽度。工具层空白点击更新场景状态，
工具自身点击独立命中。两种窗口尺寸的实际 bounds 有回归覆盖。
完整尺寸、主题 Slot 及兼容规则见 [EUI Slot 布局](../../../eui/docs/slot-layout.md)。

## CPU 全页性能走查

常规回归 `settled_showcase_pointer_motion_reuses_the_final_mesh` 检查稳定页面无命中指针移动
保持零 Layout、零 mesh_changed，并复用同一最终 mesh Arc。全页探针需要显式运行：

```bash
CELL_UI_WALK_OUTPUT=/tmp/cell-showcase-walk.json \
cargo test --locked -p ui_showcase --lib all_pages_runtime_performance_walkthrough -- --ignored --nocapture
```

探针遍历全部16页两轮，每页预热32帧并记录8空帧、8无命中移动；保留上一帧 Arc 来模拟真实消费方。
完整 mesh 内容及来源身份比较在计时外执行，输出另记活动动画及活动/保留 Widget 数。
这是固定1600×1000的 Debug CPU `update + process_frame` 诊断，不包含 Host、AX publish、GPU 或窗口；
不能代替 Native/Web 滚动、焦点、浮层和视觉验收。
对比、原始生成物和未完成门禁见 [UI 全链路走查](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/ui-full-audit-2026-10-17/README.md)。

## 数学公式验证页

```bash
UI_SHOWCASE_PAGE=formulas cargo run --locked -p ui_showcase
```

也可点击左侧“数学公式”，或在顶部搜索 `latex` / “二次函数”。页面通过正式
`MathFormula` 声明式工厂显示十组案例：一般式、顶点式、交点式、对称轴、顶点坐标、
判别式、求根公式、配方推导、分段函数，以及嵌套分式与根式。每例同时展示 LaTeX 源码，
所有公式复用 Scene 的字体、图集、缩放与绘制。

顶部多行源码输入框通过单向 Text 绑定驱动实时预览；14 / 24 / 40 px、Text / Display
按钮改变预览排版。载入推导、错误示例和恢复求根公式按钮用于检查切换与错误恢复。
状态栏读取 Widget 实际准备状态及诊断，非法公式清除旧图。极长公式只在实时预览框内
横向滚动，标题、源码输入和按钮保持原位；预览内纵向滚动可查看大字号推导，整页纵向
滚动可查看所有案例。顶部主题切换保留当前源码、字号与数学样式。
该页仅演示公式显示和应用视图状态，不修改项目作品。

当前支持有界 LaTeX 数学子集，输入不包含外层 `$...$` 或完整 document；能力与限制见
[MathFormula 设计](../../../eui/docs/math-formula-design.md)。Native 编译、实际窗口操作、
wasm 编译与实际浏览器显示分别验收，不以任一项代替其余验证。

数学公式视觉版增加28px上下标基准行，便于直接比较普通基底、括号、同时上下标和斜体f。
默认变量为数学斜体，数字/运算符保持直立；代码与Chrome参考见
[视觉优化记录](../../../eui/docs/math-formula-visual-tuning.md)。

内容区由 `AnchorPanel` 和百分比 `SizeBox` 将 Dock 分配的完整视口交给 TabView，
避免自动滚动 Panel 把当前页的自然宽度扩大为整个页面宽度。MathFormula 保留自然尺寸，
滚动与裁剪由其父 ScrollView 负责；不通过缩小字号或截断公式控制溢出。

## 通用函数绘图

`UI_SHOWCASE_PAGE=plots cargo run --locked -p ui_showcase` 可直接打开“函数绘图”。
sin、exp、倒数、对数、平方根、分段和静态点列共用 `eui_components::Plot`；
页面按钮切换数据源、轴策略、等比例、复位及当前数据适配。绘图区支持拖动平移、
滚轮/捏合缩放、方向键与Page Up/Down。通用组件与[独立示例](../plot/README.md)
不依赖蓝图或项目；正式蓝图和教案接入按[五阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)推进。

绘图页另有六个二次函数案例：三式同图、两实根、重根、无实根、开口向下和退化直线，
MathFormula预览与Plot一起切换，并显示顶点/轴/根标记。三式同图的三个普通Rust函数独立
求值；同一数学关系通过实际采样数据核对。长公式仅在自己的横向ScrollView中滚动。
正式可编辑Blueprint教案与课堂操作见[两课时教案](../../../design/products/cell-parabola-lesson/teaching-guide.md)。


“函数绘图”的“刻度在坐标轴/刻度在边框”按钮演示Plot的`tick-placement`显示属性；
切换不改变函数或视口，也不重新求值。连续导航保留上次完整曲线直到新结果替换，
更新中有明确标注；函数采样默认弦法向误差0.3逻辑像素并沿用连续AA绘制。

Icons 页面另有“函数与变量”入口，展示已确认的 B 方案四项：函数、纯函数（菱形内 ƒ）、
异步函数、实例变量。默认 24px，可切换尺寸并复制正式 `cell/editor/` 引用。

## TimePicker 验证卡

Data Entry 的 `time-picker-demo-*` 提供真实单值时间控件矩阵：默认确认、免确认、12h 午夜/中午、
隐藏秒且绑定保留完整秒、步长、禁用/隐藏禁用、只读输入、默认浏览/显式滚动选择、三尺寸、
四形态、error/warning、前缀/图标与四方位。默认受控框旁的只读 mirror 显示规范 `HH:mm:ss`，
计数器分别显示 Open / Close / Change / Clear；committed/draft 只读取正式控件公开观察接口。
宿主赋值按钮保留焦点，可核对相同值 echo、合法替换与非法宿主串保留最后合法值。

验收时分别记录选列未提交、确定/合法 Enter 一次提交、Escape/外部取消、非法输入纠正、
Clear 完整点击保焦，以及视口边缘面板与独立列滚动。编译/单元测试不替代 Native/Web、
中文 IME、真实剪贴板和本地此刻时间核验。接口与旧格式输出变更见
[TimePicker 合同](../../../eui/docs/time-picker.md)。

TimePicker 的默认包回归与作者 Session 回归是两个门：后者显式运行
`cargo test --locked -p ui_editor --features memory-first-authoring,time-picker --lib`，
覆盖正式 Command 接受未保存作者状态、非法候选原子拒绝、SaveAll 与冷开。

## Radio 验证卡

Data Entry 页的 `radio-demo-card` 使用正式 RadioGroup 工厂和双向值绑定，提供横纵共享值、
禁用选项、outline/solid、按钮三尺寸与 block。独立 RadioButton 保留 Checked 布尔绑定。
方向键在组内循环并跳过禁用项；重复选择不产生业务变化，主题切换保留选择。
合同与独立验证入口见 [Radio](../../../eui/docs/radio.md)。

## Tooltip 验证卡

Feedback & Overlay 页尾新增正式 Tooltip：默认 hover/focus、仅 focus、click、空内容、
disabled、十二位置、箭头与长文本，以及宿主显隐／清空内容。提示不抢焦点或阻断子按钮。
接口、专用提示兼容边界与验收口径见 [Tooltip](../../../eui/docs/tooltip.md)。

## Descriptions 验证卡

Data Display 页尾提供可选 Descriptions：边框、横纵、冒号和三尺寸切换，rich content 与
Extra 真实按钮、span/filled、空列表、窄宽容器响应式。搜索 `descriptions` 或“描述列表”，
Native 也可设置 `UI_SHOWCASE_PAGE=descriptions`。按钮只更新演示状态，不执行作品编辑。
合同与 feature 边界见 [Descriptions](../../../eui/docs/descriptions.md)。

## ContextMenu

Navigation 的 Rust 示例增加分组/分隔、shortcut、danger、checkbox/radio和级联。
网格/排序由示例Host接收StableId后回投，菜单不会伪造业务设置成功；主题继承由稀疏
StylePatch保留。菜单显式打开和周期重排使用不同API。
菜单接口与验证边界见 [ContextMenu](../../../eui/docs/context-menu.md)。
