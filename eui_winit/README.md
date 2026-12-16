# eui_winit

`eui_winit` 是 EUI 桌面与 Web 应用的正式平台集成层，统一装配 winit、`input`、`render` 和
EUI。它负责窗口和 surface 生命周期、逐帧 `InputFrame`、逻辑像素转换、帧调度、
cursor、IME、字体/图片 atlas 同步与网格提交。

Web 嵌入可调用 `run_web_app::<U>(spec, canvas)`，复用同一 WebHost 与 HostState，返回所属
`WebHostHandle`。`dispose()` 请求退出；`is_closed()` 只有在事件循环退出且异步 GPU 初始化
候选完成退休后才成立，随后可在同页创建新 Host。调用方 Canvas 不被删除，Host 的窗口、
surface 和监听器随退出释放。每页同时仅支持一个活跃或正在退休的 Host，多个实例使用 iframe。
旧初始化、首帧验证和设备错误回调不能发布到新 Host；默认 `run_app` 的创建 Canvas 路径保留。
安装新 Renderer 时，Host 撤销主场景和应用内独立 UI 场景的纹理驻留标记。独立场景通过
`invalidate_detached_ui_surface_residency` 接收通知并保留控件焦点与输入租约。

窗口激活/失焦同样只经 `InputFrame` 进入 EUI：Host 不另存 Widget 焦点。失焦时 EUI
保留逻辑焦点用于返回窗口后的恢复，同时停止 IME 平台定位并隐藏焦点视觉。
macOS 的初始窗口保持隐藏，直到事件处理器已安装、AccessKit 和 Host waker 已接入后，才在
首次 Resumed 中显示；辅助窗口在已安装的处理器内执行同一一次性显示步骤。显示后读取实际
`has_focus()`，仅在 Input 尚未收到平台焦点事实时播种；后续平台事件保持原顺序。重复 Resumed
不会再次显示或激活窗口，也不会把未聚焦窗口默认当作聚焦。此措施封闭启动顺序风险，不代表
所有“切出再切回恢复”的症状已被归因于焦点丢失。
单/多窗口共用的macOS事件循环构造显式设置`with_activate_ignoring_other_apps(false)`，不请求忽略
其他活动应用。初显仍使用原生显示步骤；最终激活由系统决定，这项配置是否足以保持后台状态
须由真实`open -g`对照验证，不能用源码配方替代系统验收。

应用实现 `EuiApplication`，通过语义输入快照和 EUI `UiFrame` 驱动界面。原始
`winit::WindowEvent` 不会穿过应用接口；应用专属快捷键和手势通过 `InputConfig`
声明并从 `InputFrame` 查询。其 UI 子快照仍含归一化设备事件，只能供 Input / EUI 路由及窄
输入适配内部消费；Editor 用例只接收解释后的设备无关意图，不能将整个 app 视为宿主豁免。
参见[统一 Editor 边界契约](../docs/architecture/editor-interaction-command-contract.md)。

Web 画布把浏览器 `Ctrl+Wheel` 捏合事件转成统一的 `TouchpadPinch` 输入，并阻止同一事件
再次作为像素滚动进入 winit；普通像素滚动继续平移，LineDelta 滚轮继续由应用绑定处理。
原生 macOS 保留 winit 的 `PinchGesture` 路径。监听器随 Web 宿主释放，缩放数值按帧累加且有界。

`EuiApplication::frame_policy` 提供三种前台绘制策略：`Dirty`、`Fixed { fps }` 和 `Max`。
Dirty 模式在输入、Widget 失效或动画期间继续绘制，树恢复干净后进入事件等待；固定帧率
使用单调时钟推进 deadline；Max 只在前台活动窗口使用最大速率，失焦窗口仍按后台帧率
节流。应用可以通过 `eui_control::UiFrameControl` 将这些策略注册成统一的 `ui.frame`
Control 命令。

GPU 暂时报告 surface 遮挡时，Host 以 10 fps 重试获取首帧，成功后恢复应用帧策略。
Lost／Outdated 强制重配置后也使用同一有界 deadline 申请恢复帧；重复失败不重置 deadline，
不靠同尺寸 Resized 通知或用户输入恢复，也不直接创建无条件 RAF 循环。
只有真实窗口的遮挡/挂起事件会持续暂停绘制，避免启动时缺少可见性事件导致白屏。
当所有遮挡/挂起原因解除时，单窗口、多窗口与 Web 宿主显式请求一次重绘，使已进入
Dirty 空闲状态的窗口及时处理排队输入并呈现最新状态；不会清除仍有效的遮挡原因。

CPU界面改动已消费但GPU preparation因既有在途帧造成槽拒绝／Busy时，Host独立保留恢复需求。
最新主 UI 网格准备成功前保留上次已呈现画面，不执行新 GPU producer，也不消费对应的新图像退役，
避免把旧主网格与新外部图层混合（例如蓝图拖动时从 GPU 缓存切换为 CPU 节点绘制）。
资源退役后活动窗口只请求一次重绘，完整准备成功再恢复组合并回到空闲。
遮挡期间保留需求，设备失效清除；没有在途释放来源的固定错误不自动循环重绘。

Host 去重同物理尺寸的 surface resize，避免锁定 wgpu30.0.1 的 WebGPU configure 重设 canvas
width／height 并清掉当前画面。
Web 尺寸事件只登记目标，configure 延后到最新 UI mesh、viewport uniform 和提交准入都准备好
的 render 内、surface acquire 前；满槽或新 mesh 准备失败时保留旧 canvas 内容，不提前清空再等下一 RAF。
同尺寸 DPR 的逻辑布局变化也须等完整新帧；Native 继续原立即 resize。DPR 变化仍同步逻辑尺寸、Input／UI scale 和 screen uniform；
Lost／Outdated 的 surface 恢复继续强制同尺寸配置。viewport uniform 失败独立保留最新目标，
不由 mesh preparation 成功清除，已有提交退休后申请一次恢复重绘，producer 编码前重试；
没有待退休提交的固定错误不增加空闲循环。显式 ignored 的 viewport 回归使用真实队列、
受控提交槽退休与同一 UI mesh 的像素位置检查，CPU 格式检查不代替浏览器 resize 验收。

真实GPU交错、像素与调度回归见
[UI preparation恢复](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/evidence/pathtrace-ui-preparation-retry-2026-10-07/README.md)。

Surface 帧在调用应用 GPU producer 前检查真实 tracked submission 槽。UI preparation 已占满槽时，
Host 保留延期需求并等待既有提交退休，不先创建会被丢弃的 producer 编码批次。Web 沿现有合并的
queue completion 唤醒。Native 单窗口和多窗口都暂停该窗口的周期重绘，靠非阻塞轮询回收在途提交后恢复。
前台 Native Max 调度在重绘前为 UI 上传和呈现预留两个空槽，空队列允许单槽设备继续尝试。
前台 Max 因队列阻塞时，按需启动每窗口一个等待线程，等待最早未完成的窗口提交。
完成事件只唤醒事件循环，主线程重新检查可用槽和窗口状态。等待和宿主兜底期限均为 12 ms。
没有可等待的窗口提交或无法启动等待线程时沿用 1 ms 非阻塞轮询，失焦、隐藏及普通回收沿用 16 ms。
达到提交数上限后，空槽足够即可恢复，其他 Busy 和 UI 准备恢复仍按原规则处理。
可恢复的提交延期记为调试日志。后续唯一共享
upload pump 仍保留呈现槽，最终 `submit_tracked` 继续执行正式准入。该前置检查是 Host 线程上的
预算观察，不是跨线程独占 reservation；生产者不能自行 pump／submit 来消耗最后一个呈现槽。
producer、共享上传 pump 与完整资源 pin 完成后，Host 再检查一次最终提交准入，Web 与 macOS 随后才取得 surface
texture（Web 的延迟 configure 也在此处执行，其他 Native 平台保持 producer 前取得 drawable）。WebGPU 会自动呈现已取得的 canvas texture；
因此不得先取得画布，再因后续资源延期而放弃绘制，否则可能把未绘制的 drawing buffer 呈现为黑／透明帧。
Web 或 macOS 若在晚取得画布时遇到暂时 surface 错误，仍提交已准入的离屏编码并安装正常退休通知，
避免将真实 Trace batch 当作未提交作业丢弃；该帧不组合或呈现主 UI。
本轮修复和实际采样范围见[Web 蓝图拖动完整帧边界](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-web-drag-frame-coherence.md)。
CPU ledger 回归与显式 ignored 的真实 GPU encoder／callback 回归位于
[src/lib.rs](src/lib.rs) 和 [ui-preparation retry GPU tests](src/ui_preparation_retry_gpu_tests.rs)。

可用 `RUST_LOG=cell_host_trace=debug` 观察窗口事件类型、调度器状态、AX 唤醒、待处理输入数、
网格变更和上传字节数以及 surface 提交结果。诊断不记录键盘文本或剪贴板正文，默认关闭。
`update_ui` 同时报告 App 更新／处理总 CPU 毫秒和 UiFrame 的布局次数、基础网格复用、
布局／交互／网格阶段耗时；分阶段数据来自 App update，处理阶段追加的工作包含在总耗时中。
这些数值不包含 GPU 执行时间，`mesh_changed` 也不等同于实际 GPU 上传字节数。

需要追踪一次交互时，另加 `RUST_LOG=cell_host_trace=debug,cell_input_trace=debug`。
诊断默认关闭；每个同步 Input 批次最多输出63条阶段记录及1条截断摘要，窗口等待下个批次的
OS receipt最多保留64项。批次内复用事件index、Widget/Run/Owner身份，记录平台接收、输入门、
真实指针命中/捕获路径、Widget动作、VM事件队列接纳和投影版本；不记录文本、剪贴板、动作值或
密码。低层命中与动作日志来自实际执行点，不重新命中或重放动作。异步结果与最近输入的关联
只是观测线索，`latest_input_hint`不能单独证明因果关系。提交日志分别给出当前CPU批次与实际成功
准备的UI mesh批次；准备失败/延期不会把旧mesh重标成新输入结果，另标保留旧UI的可能性。
`frame_submitted`记录真实队列present，并明确`input_to_visible=unproven`，不等于显示器扫描完成或课件业务成功；真实可见结果仍需
由运行验收确认。Native日志使用毫秒时间戳，阶段耗时使用单调时钟；AX的Dispatched/Rejected
沿原SemanticsDispatchTicket，分发成功不代表作品动作结果成功。

每次 surface 成功提交后，Host 通过 `EuiApplication::observe_host_frame` 提供
`HostFrameStats`。其中包含相邻重绘间隔、CPU 侧本帧耗时和 EUI Renderer 的真实提交
计数；它不包含 GPU timestamp，也不代表 GPU 实际执行耗时。

macOS 的 Metal 窗口保留 FIFO 呈现。获取 drawable 等待至少 3 ms 且成功提交后，
随后的鼠标移动最多合并一个当前显示器刷新周期内的重绘请求，给在途 drawable 释放时间。
Input 层仍按序接收每个事件。按下、松开、滚轮和平台强制重绘继续即时调度，隐藏窗口取消待处理重绘。

macOS 无障碍适配器在首次激活前保留最近一次已准备的 EUI 语义快照。激活回调同步将该
快照转换为原生树，并沿用同一节点映射处理后续动作和增量更新。

桌面可用 `RUST_LOG=cell_host_gpu_timing=debug` 记录 drawable 获取、编码、队列提交和
`present` 调用这几个 CPU 侧阶段。这个日志无法观测 GPU 执行完成或屏幕实际扫描输出。

## 字体准备故障

共享Host把FontAtlas容量/字体准备错误作为整候选失败处理：不上传部分mesh，不发布未呈现的
新AX/IME/clipboard资格，退休内容输入但保留真实OS焦点事实。默认应用保持窗口故障门，
已有服务任务、GPU 完成和关闭保护继续处理。macOS 仍允许退出，暂停期间丢弃应用菜单命令
及其快捷键，避免画面冻结时仍然撤销或修改作品。
应用可通过显式hook提供一次完整、无输入的恢复候选，只有其实际queue.present成功后解除门。
macOS故障提示使用原窗口的原生标题；Overlay窗口临时显示原生标题并使用不透明标题栏背景，
不依赖已失败的EUI字体图集。首次故障保存原titleVisibility和透明属性，重复故障不覆盖；只有
既有完整恢复候选实际呈现成功后才恢复原chrome。窗口未恢复时保持提示可见，关闭时不额外访问
或重建原生窗口。该适配不激活应用、不改变Input、不创建阻塞alert或新窗口。
不以take_error清空诊断当作恢复成功，也不销毁在途旧GPU帧。Cell使用该hook停止失败Run并呈现状态；
Editor的已接受项目命令和保存回执仍通过原服务入口消费。

[Cell Editor](../app/cell_editor/src/ui/host_application.rs) 仅对 `AtlasCapacity` 自动清理图集并重画当前控件树。
若仍超限，缩放文字的采样上限在当前设备倍率下降至每 em 64 个物理像素，再重画一次。恢复不重放输入。
若在途 GPU 帧占满提交槽，Host 可等待其退役后用同一恢复网格重试一次上传。完整呈现后恢复输入并请求常规帧，
Editor 通过 Message 提示。再次自动恢复前必须先成功呈现常规帧。持续超限或其他错误保留窗口故障提示。

实现及验收见
[运行资源与启动性能实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-runtime-performance-progress.md)。

## 剪贴板

Desktop 与 Web 共用 [EUI 剪贴板事务](../eui/docs/event-system.md#剪贴板事务)。
桌面使用 arboard，失败同样返回回执，不能先删除剪切选区。Web 优先接收 canvas 上的
原生 paste payload；copy/cut 只在宿主保存的选区快照尚未被新输入失效时，同步写入
ClipboardEvent.clipboardData。否则使用浏览器异步 readText/writeText，并分别报告
权限拒绝、API 缺失和其它平台错误。原生事件与键盘命令合并，不重复插入。

`PlatformCapabilities::text_clipboard` 表示宿主实现该协议；它不代表当前网页权限、
安全上下文或系统剪贴板可用。异步回调仅持有窗口和回执队列的弱引用，关闭窗口后不再
投递；页面销毁时移除原生事件监听。应用可读取 `UiFrame::clipboard_reports` 显示操作结果。

## 无障碍

macOS 使用 AccessKit 的 NSAccessibility 适配器，在窗口首次显示前绑定 NSView。
辅助技术首次查询触发完整语义树，后续帧按节点差异提交更新，树内焦点与窗口激活
分别同步。EUI 逻辑坐标在窗口根节点乘 DPI；平台转换到系统坐标。
Host 在窗口首次显示前缓存已布局的完整树，首次 AX 查询可直接返回该快照，并继续唤醒
事件循环消费后续状态。`cell_host_trace` 区分初树已准备、首次查询是否命中缓存与完整/差异树发布；
这证明 Host 就绪，不承诺外部连接器的超时或裸进程发现行为。
密码 TextInput 使用 AccessKit 的 PasswordInput / macOS secure text field 角色，
不发布 value、文本选择或 TextRun；ShowContextMenu 映射为正式语义动作，再由控件输出原上下文意图。
请求进入 [EUI 语义动作事务](../eui/docs/accessibility.md)，按收集时的输入位置保序，
不直接调用应用业务服务。每个窗口持有独立桥、节点映射和动作队列。
AX 请求通过事件循环代理独立唤醒，窗口被遮挡时仍提交语义状态；surface 绘制继续遵守
窗口生命周期暂停策略，不能依靠可能被系统抑制的重绘事件处理辅助技术动作。
平台身份映射只保留当前完整语义树中的节点（包括屏外但可滚动进入的节点），移除节点的迟到动作
不再映射回旧 Widget。连续存在的节点保持平台身份，已退役的 NodeId 不复用。

`PlatformCapabilities::accessibility` 的 macOS 值为 `MacOsAx`；当前 Windows/Web/
其它桌面为 `Unavailable`，只保留平台中立语义树与适配入口。不能把原生桥结果视为
浏览器或 UI Automation 支持。Dialog 的 Dismiss 在核心协议中可调用，当前 macOS
桥通过 Escape 或对话框内按钮退出，不映射不存在的 AccessKit Cancel 动作。
TextRun 当前描述 UTF-8 字符单元，复杂脚本 shaping 与完整原生文本排版另有边界。

嵌入运行场景可覆盖 `EuiApplication::accessibility_tree` 与
`perform_accessibility_action_after_input`，发布真实运行表面并把平台动作送入同一保序输入路径。
默认实现继续使用原 `UiRuntime`；Host 不因状态/控制用的 Runtime 与作品场景分离而发布错误的树。
语义树仅在原生投影需要更新时惰性生成，保留静态界面的空闲路径。空表面会退休旧映射，
其迟到动作不能命中新项目；应用负责校验运行 Owner、区域与来源 lease，不建立另一套输入解释。
这些桥接回归不替代实际辅助技术的端到端验收。

macOS Adapter收到当前完整语义树后，精确比较上一份`SemanticsNode`快照、窗口标题和DPI scale。
身份、所有语义字段、边界及子节点顺序都相同时，可直接复用已转换的AccessKit节点、身份映射和
首次激活快照，跳过重复转换/clone/publish；首次准备或完整树请求仍强制转换。None与空容器不同，
进入None时正常退休旧映射，迟到动作不能命中新内容；窗口原生焦点通知仍独立交付。
此缓存最多保留上一份完整来源快照；不使用paint revision、输入lease或不完整hash替代语义身份。
既有`should_publish(changed)`调用策略保持，保守的运行器语义hint仍需提供本次完整树。
因此它只减少macOS平台转换，并不免除EUI构建当前完整语义树，也不代表全部语义dirty迁移已完成。

## 窗口图标

`WindowSpec::with_icon_rgba` 接收应用提供的非预乘 RGBA8 像素并校验尺寸，交给 winit 设置
Windows/Linux 窗口图标。Host 不读取图标文件或依赖品牌资源。macOS 的 Dock/Finder 图标由
应用 `.app` bundle 提供；Web 的图标由页面 favicon 提供，该窗口设置不替代这两个入口。

## 标题栏融合

桌面窗口默认使用系统标题栏。需要 VS Code/Codex 风格的工作台窗口可在 `WindowSpec` 上调用
`with_title_bar_overlay()`。macOS 会保留原生红黄绿按钮、窗口阴影、拖动和全屏行为，同时隐藏
系统标题文字、将标题栏设为透明，并让 EUI surface 延伸到标题栏下方。Workbench 需要在自身
Title Bar 左侧预留交通灯区域；`eui_workbench` 使用 `title-bar-leading-inset: 78`。

Overlay 应用通过 `EuiApplication::window_chrome_hit_test` 区分非交互的 `DragRegion`、
`InteractiveTitleBar` 与普通 `Client`。Host 只在 `DragRegion` 主动启动原生窗口拖动。
macOS 的透明标题栏仍可能把交互控件上的双击当作原生缩放。Overlay 应用同时通过
`window_chrome_interactive_regions` 提供已布局的控件及阻挡弹层矩形；Host 在 UI 更新后发布
每窗口快照，原生回调直接使用 AppKit 当前鼠标事件的 `clickCount` 和转换后的逻辑位置，
不依赖第二次 winit 点击通知已经送达，也不设置另一个固定双击时间/距离阈值。
同一次双击的重复缩放询问持续被拒绝；空白拖窗区域的显式最大化和原生绿色按钮仍可执行。
新增可选代理方法后重新登记原有 winit delegate，让 AppKit 刷新方法可用性。登记随窗口释放，
Web 与其它桌面平台不安装该回调。契约参见 AppKit 的
[缩放决定](https://developer.apple.com/documentation/appkit/nswindowdelegate/windowshouldzoom%28_%3Atoframe%3A%29)
与 [鼠标点击次数](https://developer.apple.com/documentation/appkit/nsevent/clickcount)。

当前 Overlay 平台实现仅启用 macOS；其它平台安全回退到系统标题栏。Floating View 没有
Workbench Title Bar，因此示例仍为它保留系统标题栏。

`WindowSpec::effective_title_bar_style()` 会把请求与 `PlatformCapabilities` 对齐。回退后的
实际模式同时用于窗口属性和标题栏交互，避免 Windows 保留系统标题栏却继续按 Overlay 热区
处理双击或拖动。

## 系统菜单

Native平台适配可通过默认空的`attach_host_window(NativeHostWindow)`接收其真实Host窗口的Weak，
没有强引用或窗口registry。需要文件选择的适配使用`native_dialog::parent`校验存活窗口；macOS另核
实际AppKit主线程、NSApplication运行状态及附着的NSView，拒绝rfd会回退同步模态的上下文。
`native_dialog::waker`只是std::task::Wake到既有HostWaker的安全转接，callback仅排入服务通知，
不在原生completion中直接poll应用。Native wrapper若封装了需要窗口的应用须转发此hook；未转发会
明确拒绝选择器，不从全局主窗或代理窗猜父窗。现WebMultiWindowApplication仅在WASM存在，Native hook
不参与Web编译；其它原应用沿默认空实现保持行为。此桥不增加新的Runtime、命令或对话框管理器。

应用可通过 `EuiApplication::native_menu_groups` 声明平台中立的菜单分组，并在
`handle_native_menu_command` 中消费稳定 command。macOS Host 使用 `muda` 把这些分组安装到
系统菜单栏，并通过 winit `EventLoopProxy` 把菜单事件唤醒并送回主应用；Web 和当前其它平台
不安装原生菜单。应用通过 `PlatformCapabilities` 在 Windows/Web 使用 EUI Quick Access 或
其它应用内入口。菜单只承载应用命令，不把 Widget 或领域服务下沉到 Host。

macOS应用菜单沿真实退出生命周期退休：单窗口主窗`Destroyed`或全局`LoopExiting`时，Host提前
释放原muda菜单owner，复用其已有Drop取消native tracking；多窗口仅primary的`Destroyed`或全局
退出退休应用菜单，普通辅助窗口关闭保留主菜单。退休后迟到的`Resumed`和`AboutToWait`不能重装。
原关闭guard、项目确认与业务命令路径保持；此清理不以失焦或可见性代替退出，也不主动激活/关闭其它窗口。
`cell_host_trace=debug`可低频记录退出事件收到、菜单owner取出及Drop完成；这些回执不等于进程已正常退出。
普通系统终止若尚未交付`Destroyed`/`LoopExiting`不会触发该接点，真实菜单展开期间的Quit仍须以native退出码0验收。

## 多窗口

现有应用继续使用 `run_app`。需要 Floating View 的桌面应用实现
`MultiWindowEuiApplication` 并使用 `run_multi_window_app`：

- 每个 WindowId 对应独立的 `HostState`、WGPU Surface、`UiRuntime`、`InputManager`、
  Clipboard 和 `FrameScheduler`；
- 应用通过 `AuxiliaryWindowRequest<Self>` 提交已经准备好的辅助应用实例；
- 辅助窗口关闭时，其应用实例经 `auxiliary_window_closed` 整体回交主应用；
- 辅助应用也可通过 `window_close_requested` 触发同一关闭与回交流程；
- 窗口或 GPU 初始化失败时，通过 `auxiliary_window_open_failed` 回交，不丢失 Widget 状态；
- 多窗口调度合并所有 Scheduler 的最早 deadline，任一 Max 窗口会选择 Poll；
- Web 仍使用单 Canvas，并立即走 open-failed 回调归还辅助实例。

通用宿主仍保留 Web open-failed 兼容协议；了解平台能力的应用应更早拒绝请求并保留原 View。
Workbench Web 组合直接使用单窗口 `run_app`，因此不会编译其 Floating Window 应用类型。

## 平台能力

`PlatformCapabilities::current()` 根据编译目标返回稳定能力快照；
`PlatformCapabilities::for_platform(...)` 用于矩阵测试。当前实现为：

- macOS：原生全局菜单、Overlay Title Bar、原生辅助窗口；
- Windows：应用内命令入口、系统标题栏、原生辅助窗口；
- Web：应用内命令入口、浏览器外壳、不支持辅助窗口；
- Linux/其它桌面：应用内命令入口、系统标题栏、原生辅助窗口。

这一协议让 `eui_components::WorkbenchViewGrid` 可以在创建成功时 detach View，并在窗口关闭
或创建失败时放回原 Group，而不让组件层依赖 winit 生命周期。

## 边界

- `eui` 继续只负责 Widget、布局、事件传播和绘制描述；
- `input` 是全部平台输入的适配和语义化入口；
- `render` 负责 GPU surface 和 EUI mesh 提交；
- `eui_winit` 只组合上述正式模块，不拥有应用业务状态；
- Desktop 与 Web 共用相同 `FramePolicy` 语义；Web 由浏览器事件循环决定 Max 的实际上限。
- Web 优先使用 Browser WebGPU；内嵌浏览器未暴露 `navigator.gpu` 时自动回退到 WebGL2。
- Web QA 可用 `?backend=webgpu` / `?backend=webgl` 强制后端。WebGL2 使用专用 downlevel
  limits，避免请求 WebGL2 不支持的 compute limits。

## 验证

```bash
cargo test --locked -p eui_winit
cargo run --locked -p layout
cargo run --locked -p widgets
```

窗口交互、滚动、IME 和高 DPI 仍需启动应用实际检查。

## 声明式容器的离屏绘制

Host 在应用普通 GPU 生产者之后处理 EUI 表面。独立布局的 Scene 使用宿主的字体和
图像图集，应用通过 `gpu_ui_surface_plans` 添加它的计划，经 `gpu_ui_surface_ready`
转发生效代次。Host 先处理显式导出及其依赖，拒绝循环或缺失代次。首次或失效时窗口
可使用直绘；连续变化的可选表面等代次稳定一帧后烘焙。先索引所有计划及重复身份，再从显式导出根开始，
按完整依赖链预留逻辑槽；某一根缺依赖、超深或放不下时，不保留该根独占的部分预留。必要时让可选
面板让出驻留槽，在途帧仍持有资源租约。有效计划上限 128，默认驻留 16，不提高单帧像素或显存预算。
这只保证准入顺序，不保证所有导出同时可见；同一内容可供平面、曲面和模型材质消费者复用，
不把相机或眼位当成内容代次。命中仍由成功呈现的消费视图发布，而非离屏生产者自行发布。

`encode_gpu_frame_after_ui_surfaces` 可在同一 encoder 后续 pass 通过
`UiSurfaceGpuFrame::ui_surface` 从独立的 `UiTargetPool` 读取目标并保留提交租约。`gpu_frame_presented`
在主窗口已提交呈现后触发，可发布匹配的命中快照。显式空间导出默认使用独立 sRGB 目标与 mip 链，
不依赖主窗口格式，也不受主 Scene 可选缓存开关控制。

整层 `RetainedUiLayer` 是独立的呈现策略：稳定帧复用静态 UI 段，实时 3D 视口仍逐帧合成。
Host 每次呈现查询 `EuiApplication::ui_retained_layer_enabled()`（trait 默认 `true`）。Cell Editor
覆盖该方法；桌面与 Web 的「系统设置 → 渲染 → UI 离屏渲染」默认关闭、无需重启，控制整层合成
和主 Scene 的可选容器缓存门。开关不创建缓存分区，也不修改文档的 `render-surface` 声明。
工作台左右侧栏、项目/输出面板、活动栏、标题栏、状态栏分别复用各自的表面，不冻结编辑区。
UI 设计画布、蓝图节点等若改变窗口网格，整层保留段仍需重新收敛，窗口底色、边框、分隔线等
仍会绘制；应检查相邻静态区域的 `reused owner`、代次及 CPU 是否再次捕获，而非要求整窗计数为零。
缩略图到达、FPS 文字、反馈动画、焦点/悬停、字体图集或 DPI 改变仍可触发重绘。
外部实时图像不可安全捕获时回退直绘。

桌面诊断中，`CELL_UI_SURFACE_CACHE=0/1` 覆盖 Editor 偏好（并改变传给 Host 的整层默认值），
`CELL_UI_RETAINED_LAYER=0/1` 覆盖 Host 最终的整层选择，不改变容器缓存门。第三方 Host 可用
后者独立对照。`RUST_LOG=cell_ui_surface=debug` 输出离屏计划、回退、提交和缓存统计。

正常模式成功呈现的窗口帧在 `present mono_ms=…` 后另记 `present_ui_work`。
`repaints` 是窗口静态绘制命令数（直绘或烘焙，含该路径采样的容器四边形）；
`composites` 是保留段全屏合成次数；`live_draws` 是实时外部纹理绘制次数；
`surface_bakes` 是单独重新编码的表面数，不把 mip 层重复计入。没有成功呈现的帧不发此记录。
仅当预热后 `repaints=0`、`surface_bakes=0` 且存在预期的合成和有效内容，才能判定窗口静态 UI
没有重绘；并非整个 GPU 零工作。结合 `cell_host_trace=debug` 的 `layout_passes`、`mesh_changed`
和上传量分别核对 CPU 与 GPU。对 3D 相机、UI 设计画布、蓝图平移分别采样，画布内容、选框、
节点或工具栏自身发生变化时应记录实际绘制，不能当作静止帧。此日志不包含独立生产者内部成本。

[EUI 表面 API](../eui/README.md#容器离屏绘制) · [GPU 纹理合同](../render/README.md#二维容器离屏缓存)

## GPU 图像生产回调

应用可实现 `EuiApplication::encode_gpu_frame(&mut UiGpuFrame)`，在 UI pass 前执行离屏渲染。Native 先取得 drawable；Web 先编码已准入的 producer，再取得 drawable。`UiGpuFrame` 提供本窗口的 `RenderContext`、同帧
encoder、该encoder的资源pins、外部图像注册表、共享`FrameResourceBudget`、逻辑/物理尺寸与 DPI。生产者须将已纳管资源的租约保留在pins中，
Host通过同设备域的tracked submit绑定到本次队列提交，GPU完成后再退休。Host 在生产者和 UI 都完成编码后
提交；取得 drawable 才呈现。Web 晚取得 drawable 失败仍可提交已编码的离屏工作；仅更新无障碍状态不执行生产者。
桌面、Web 及 Web 多窗口兼容包装使用同一回调契约。应用的持续画面更新仍通过
`needs_continuous_redraw` / `frame_policy` 调度；不必使 EUI mesh 每帧变脏。

应用可通过默认空的`retire_external_images`回调注销控制操作已退休的图像。Host在非呈现的
完成服务和encode之前调用，字体故障／隐藏／无surface不跳过这段控制回收；Web包装沿同一入口转发。
回调仅消费待注销注册，不创建target、不等待GPU或destroy纹理，在途FramePins按原完成回执归还。
调试target `cell_load_metrics`仅在实际注销改变注册计数时记录逻辑前后值和现Device声明物理计数，
不扫描完整ledger、不新增settled状态或timer，也不把注册归零称为GPU／进程内存全部清零。

图像目标须属于当前窗口设备；GPU 重建后应用重新创建目标。回调不携带领域资源、
项目会话或摄像机状态，具体生产者和错误展示由应用组合。
Native在AboutToWait以最多16ms的poll-only唤醒退休在途工作，不把pending当作持续重绘；
关闭/交回app前最多Wait 5秒，超时记录错误并保持保守账本，不假定GPU完成或销毁共享设备。
Web沿用浏览器队列完成回调；仅明确拒绝的提交在完成后重试，不以普通pending制造无限新帧。

Host 在 surface 获取与生产者编码前检查 tracked 提交容量；已满时保留被拒绝帧，
Web 订阅真实 `queue.on_submitted_work_done` 后唤醒重试，Native 沿用非阻塞 poll 与恢复需求。
编码期间其它上传耗尽剩余槽时，最终 submit 拒绝也经过同一回执路径。设备失效与固定预算
错误不伪装成临时背压。Renderer 初始 uniform 不占提交槽，后续上传与 busy 租约仍遵守原合同。
`ui_preparation_retry_gpu_tests::full_queue_constructor_and_host_retry_recover_initialized_pixels`
验证满队列、真实回执、一次恢复需求与构造初始 uniform 的实际像素；它是离屏回归，
不能替代完整应用 Web 冷重开验收。

## 资源准备、上传与回读

所有生产者在`encode_gpu_frame`内共享`frame.resources`，依次消费 CPU packing 额度，
并在动态 GPU buffer 创建或写入之前调用`reserve_dynamic_upload`。默认每帧 CPU 准备与
3D 上传各16 MiB，可由`gpu_frame_resource_limits`配置。Host在生产者之后仅调用一次
设备共享上传 scheduler；其 staging 字节包含行对齐填充，UI mesh/atlas 上传仍单独统计。
具体合同见[分帧资源上传](../render/docs/frame-resource-uploads.md)。

已知有排队上传时，Host先保护一半额度；`upload_remaining()`是扣除该份额后的动态有效余额，
`limits().upload_bytes`仍是整帧上限。余额不足可延期，单次工作超过整个上限应报告错误。
Host至少需要两个在途槽，并在pump前保留呈现槽，不能让上传持续抢占每次绘制。

`FrameDemand`将CPU准备待办、临时预算延期与执行动画分开。只有实际资源进展、有限公平重试
或完成通知才续帧；纯pending不启用continuous redraw。`completion_generation`让Host发现被其它
生产者收割的完成批次。Native在暂停/遮挡期间继续非阻塞poll和句柄退休，Web通过完成回调唤醒。

GPU回读生产者用进程唯一ticket填`gpu_readback_generation`，仅在已编码/已提交且映射尚未完成时
设置`gpu_readback_pending`。每个新map向`frame.resources.register_readback`登记
`GpuReadbackSignal`；callback或abandon guard先发布结果、释放自身锁，再调用`complete()`。
Host成功提交后才订阅弱窗口通知，早于订阅的完成也只通知一次。queue-done按ticket仅登记一次，
实际map完成信号补足queue-done早于映射的情况。回调仅持CPU token，不持GPU句柄。
未提交command buffer的guard须标记abandoned，生产者才能重排；等待已提交回读不授权新建隐藏缩略图。

严格静态 NoWake 配方不订阅 signal。Host 使用共享 checked 票据分配与需求合并，保留已提交的
旧票据（允许当前 ticket 不超过已成功提交的上界），避免新 map 先完成时遗漏较旧 map。
`retire_gpu_receipts` 是默认无操作的窄应用 hook；完成轮询后、判断剩余回读之前消费结果，
不启动作者操作或隐藏采样。迟到的 map 无须第二次 ApplicationWork 通知才能退役；暂停绘制
期间只保留一次恢复重绘需求。Native 使用既有非阻塞轮询，Web GPU 实际运行仍需单独验收。

EUI 的 `CursorIcon::Hidden` 允许视图在保留绘制层提供自定义光标；Host 隐藏系统光标，
切回任何普通光标时恢复可见性。自定义光标的命中和动作仍由原有 Input / EUI 路由负责。

## 后台控制与退出

`EuiApplication::set_host_waker` 接收属于当前窗口的窄唤醒器，后台生产者只发送通知。
`service_host_work` 在 Host 安全点消费应用结果；即使窗口被遮挡，控制结果仍可交接。
只有投影变更才申请普通输入 / 布局与重绘，后台查询不启动持续 GPU 绘制。

Desktop 与 Web 都在初始化完成后安装窗口所属的 `HostWaker`，通过同一 `ApplicationWork` 用户事件
进入应用安全点。光追批次、GPU 公平准入与后台准备完成通知也走这个入口；queue 已完成并不
代表应用已消费其回执。Web 使用正式 `EventLoopProxy` 发送通知，回调不直接借用应用或执行编辑逻辑。
已消费或其它窗口的通知不申请新帧，不把单纯 pending 转成 continuous redraw。

`ApplicationWork` 用户事件只登记有效窗口的待办；`AboutToWait` 一次取得当前批次，
每窗至多服务一次。服务期间的新通知留给下一平台轮，避免持续可运行的应用在同一
用户事件 drain 中阻塞窗口输入。Web 对安全点之后被提前取出的通知显式安排下一轮，
不依赖重绘或猜测等待时长。Native 单窗、多窗也为安全点之后到达的通知保留下一平台轮；
同轮再次进入 `AboutToWait` 时，未消费的待办继续保留该唤醒，避免被空闲调度结果覆盖。
这只安排平台轮次，不直接调用应用或增加模拟步；关闭窗口会撤回其待办。
只有 `service_host_work` 返回投影变化时才走普通帧处理；
Runtime 等后台接续可以消费结果并返回 false，不推进应用的独立模拟时钟。

`can_close_host_window` 默认允许退出。应用可在已接受作者任务尚未完成时拒绝关闭并显示原因；
Native 主窗口、辅助窗口及 macOS 菜单的正常退出均经过该门禁。
该机制不承诺拦截系统强制结束进程，作者持久性继续由 ProjectSession 发布 / 恢复合同保证。

## 可选计算档案与离屏任务

`EuiApplication::gpu_requirements` 在请求设备前汇总必需和偏好的 compute storage binding 额度；
默认不改变普通光栅启动。Host 单窗、多窗与 Web 走相同协商，运行中切换预览不另建 Device。

`gpu_surface_unavailable` 在窗口遮挡／挂起、零尺寸或 surface 获取失败时通知上层撤回只依赖
surface 的等待准入。已提交任务仍退休；无窗口依赖的 job 使用 service_host_work 与 HostWaker
继续编码有限批次。实际光追迁移与验收见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/path-tracing-implementation-progress-2026-10-05.md)。

`NativeMenuItem::submenu`提供嵌套菜单描述。macOS递归装配子项，叶项仍沿原生菜单语义事件回到应用；enabled、accelerator及动态描述比较保持。项目定位或最近记录由应用／Provider管理，Host不拥有项目状态。
