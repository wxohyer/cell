# Cell Player

Scene 状态、相机、效果与光栅运行呈现的边界见 [Scene 运行模块](docs/scene-runtime.md)。

`cell_player` 提供编辑器预览、独立 Native 运行器和 WASM 运行器共用的应用运行生命周期。
产品编译输出由 [Publish](../publish/README.md) 提供，容器由 [Release](../release/README.md) 负责。

粒子与烟火的运行属性、单位和可写范围见[特效蓝图属性](docs/effect-blueprint-properties.md)。

## 当前职责

- `ApplicationRun` 唯一拥有 `RunSession`、根 Owner、根实例和首次普通 tick 标记。
- 实例安装、完整身份校验、对象注册、启动顺序、失败回滚、暂停/恢复、调试和停止均使用同一实现。
- `RuntimeDescriptor` 为独立运行器提供纯运行输入；`RuntimeInput` 是冻结输入的只读适配合同，
  编辑器保留既有冻结正文与库准入校验，通过泛型借用接入，不复制编译程序或资源正文。
- `ApplicationHost<A>` 承接运行资产物化、对象绑定、UI Slot 和子实例准备；运行 Host 继续实现
  `cell_runtime::HostDispatcher`。两者均不接受作者写入入口。
- 独立运行默认关闭编辑器诊断快照；编辑器通过 `start_with_options` 显式启用原诊断预算。
- `require_pathtrace` 明确返回 Unsupported；本版仅支持光栅，不链接光追管线。

## 原 Native helper 排空观察

`ApplicationRuntimeHost::native_helper_drain_state` 只读原进程级supervisor，公开
NativeHelperDrainObservation::{Unsupported,NotInitialized,State{active_jobs,owned_credits,
quarantined}}。原OnceLock.get不初始化helper/backend、不授执行、不重置隔离；Web/非Unix
Unsupported的is_settled为None，未初始化为Some(true)。State仅jobs==0且credits==0
表示已排空，sticky quarantine独立且仍禁止新launch。ownedcredits观察原execution/output
opaque guards，原guard析构返回后才退观察数；不新增budget/ledger或凭pendinglen0退款。

Host须保留原Stop/failure/failed-start owner直到原child+credits退休，不通过新Run清隔离。
默认作者查询不初始化运行 UI、GPU 或音频。无窗口和 GUI 共用驱动及输入核验；
[C6 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c6-evidence.md) 区分接口夹具、真实 helper 退出和产品验收。
一次排空结果不证明 Stop 时已杀掉仍在运行的子进程。

## 依赖与过渡边界

基础 feature 只依赖 `blueprint`、`blueprint_definition`、`cell_runtime` 和 `cell_id`。
`functions`、`ui`、`scene`、`hosts` 按运行能力引入 SDK、资源、UI、场景、音频与光栅依赖；
所有生产 feature 均不依赖编辑器、ProjectSession、frontend、制作编译器、publish 或 app。
Host 授权继续由实际宿主决定；库类型候选不等于授权。

`AudioDevice` 是应用共享的唯一输出设备。Web 宿主在真实手势内同步调用 `unlock`，随后通过
`activation_ready` 观察既有引擎是否已进入 Running；观察不创建后端、不另行解锁，尚无设备时
返回 false。设备尚未激活或拒绝激活不能投影为有声运行成功，宿主可保留准备候选供再次点击。

特效蓝图通过「获取绑定」将指定声音对象连到[声音命令](docs/effect-blueprint-properties.md#声音)的目标引脚。
编辑器试跑与发行运行器从各自冻结的声音资源读取数据，首次播放按需解码。多个对象可共用同版本音频片段，
但每个特效实例的每个声音对象都有独立的二维音源、播放位置、音量和循环状态。
单独绑定声音不会播放。预览烘焙通过 `set_effect_audio_enabled(false)` 禁用输出，
首次触发时只从解码结果保留片长，按相同规则处理定位、循环和结束，不启动声音设备。
实例退役时释放音源。发布时将项目音轨固定到本次冻结的已保存版本，加载时校验清单中的声音依赖。

`scene` 可以独立启用，不要求 `hosts`。其 Web 音频手势 Adapter 直接使用的 `web-sys` 与
`wasm-bindgen` 由 `scene` 自身声明；最小 WASM feature 门使用
`cargo check --locked -p cell_player --no-default-features --features scene --target wasm32-unknown-unknown`。
此编译检查不替代浏览器真实手势解锁或声音验收。

编辑器 `application_run` 仅保留作者检查访问器和薄适配器，所有入口委托本 crate，不保留第二份
循环或状态。`hosts` 中的共享应用、UI、Scene 与函数执行 Host 消费中立 `PreparedPlayerInput`；
App 薄适配保留作者证明验证、Project 授权、发行 helper 清单与输出显示。`RuntimeDescriptor` 是内存中的已准备输入，
不是发行文件 codec。共享 Host 的职责和接入详见 [Host 运行上下文](docs/runtime-host-migration.md)。

## 共享函数运行准备

内置`org.cell.math`提供严格标量数学和显式有效性的try系列，Native/Web共用正式SDK
catalog、版本与LibraryCall派发，约定见[数值函数合同](../blueprint/docs/numeric-functions.md)。

可选 `functions` 提供唯一的真实内置函数注册、精确外部模块容器、同步证书/代码准备、
可撤销本地执行 grant、任务诊断和同一 advance 的工作预算。编辑器经兼容重导出使用它们，
授权表与项目函数包发现/读取仍属于制作端。执行 grant 不序列化，撤销影响全部克隆；
同步实例复用策略由 App 显式注入，播放器不读取编辑器配置。
发行输入另外绑定不可序列化的 `FunctionInstallationLease`，核验 content id、精确来源/实现/能力，
在共享 `ApplicationRun` 单次认领；停止、准备失败与释放后不可复用，重新打开需要新安装上下文。
编辑器保留原会话审批方式，发行包不包含或恢复执行授权。

`platform::RuntimeWaker` 是不依赖窗口库的唤醒函数。Native process 与 Web Worker 的原任务后端
已迁入共享应用 Host；NativeHelperProvider 由可执行程序注入，保持进程级 Supervisor 和
quarantine，不能通过重新创建 Run 重置隔离。原内置算法、公开 Number 与 Animator
合同、类型化回执与同步来源校验均在共享 Host 中执行，见 [WASM 执行器](../blueprint_function_wasm/README.md)。

## 可选 UI 运行

`ui` feature 提供唯一的 UI 驱动与场景物化，依赖 `cell_ui`、`cell_ui_eui`、EUI 和 math，
不依赖 UI 编辑器、Project 或 Frontend。

`ui` 默认只编译基础控件。`border-beam`、`color-picker`、`date-picker`、`time-picker`、
`math-formula`、`inspector`、`floating-window`、`retainer` 为独立可选 feature，
按需转发到共享 EUI 与 `cell_ui_eui`；`all-widgets` 聚合全部八项。
例如 `--features ui,math-formula` 只增加公式控件，不连带启用日期、颜色等选择器。
缺失控件在 UI 准备阶段明确拒绝，不创建占位 Widget 或运行到一半再补加载。
Editor 显式启用完整控件集，独立运行器由应用选择，规则见
[EUI 条件编译合同](../eui/docs/widget-features.md)。

`ui::PreparedUiDocument<R>::from_runtime_data` 接收中立运行树，验证树、EUI 语义和公开 Slot，
生成稳定节点/来源/布局及资源挂载分区。资源引用 `R` 由宿主选择，并由其加载器核验完整来源。
`RuntimeUiInstance<R>` 保留原有独立模型、输入 lease、IME、剪贴板、自动化、隐藏/焦点退休、
有界值状态与 Caller-owned 分区机制。它只暴露资源挂载计划，不自行读取 Project 或作者文件。

作者 Frontend 使用薄准备适配器及重导出；两端没有第二份运行循环、输入驱动或资源 Proxy。

`hosts` feature 的 `ui::host::RuntimeUiHost` 直接消费 `PreparedPlayerInput.ui_documents`，
不解析作者 UI 正文。静态资源实例的构造值由制作侧预编译，按父资源键与 `UiInstanceId`
读取 `constructor_overrides`，即使空覆盖也有显式条目。运行 Host 只安装并校验类型，
不执行作者 literal 编译。动态创建、Slot、焦点、IME、输入路由和 Owner 生命周期使用同一实现。

App 的旧构造入口仅负责作者准备与类型映射。准备失败的上下文会被永久标记为拒绝，
不能进入 Owner 生命周期，也不会通过空运行输入伪造成功。
`test-support` 只用于运行身份/对象代际的窄故障注入回归，正式 Cell 不启用。


## 统一应用推进

`PreparedPlayerInput` 只保留执行程序、实例绑定、精确资源目录、已准备 UI/Scene 数据、构造变量
初值和本地函数实现。元数据不保存作者正文、dirty、作者 cursor 或 ProjectRevision；App 在
转交中立 Scene snapshot 前完成原作者 provenance/内容摘要核验。内容 stamp 用于等价比较，
不能授予权限。

`ApplicationRun::drive_frame` 是编辑器和独立运行器唯一的域/VM 推进入口：共享一个 advance
预算，接纳原函数回执，安装对象，推进场景并失效查询，再执行 VM、安装后续对象，并在 service
turn 重试原完成候选。Paused/Busy 仍消费允许的回执而不推进 VM；service turn 强制零模拟时间。
渲染读取运行 snapshot。输出捕获精确宿主 FrozenResourceRef 与 OwnerKind，App 另行恢复显示名。

`test-support` 对全部测试专用 hold/metrics 字段、初始化与分支设编译门，普通发行不保留这些状态。

Native/Web 表面可通过 `RuntimeUiHost::update_input_frame[_in_region]` 消费完整 canonical
Input 帧；多个区域使用 `update_input_frame_in_regions` 的同一全局事件循环，空区域也可供
Scene 输入仲裁。区域必须无正面积交叠（仅共边允许），无效几何在 AX、输入和 delta 消费前拒绝。
每个原始索引先应用排队的 AX，再按当前 UI 的遮挡、焦点和捕获调用只读
observer；消费的相机条目不会再送 UI。非 Running 表面通过
`observe_inactive_window_focus` 只顺序同步 OS 焦点并退休旧输入，不派发业务输入、AX 或 delta；
恢复运行不会伪造 OS focus gain。Native 在 Stop/Loading 期间也保留实际 OS 焦点事实，
通过仅构造时可用的 `new_with_window_focus` 初始化新 Host；未知焦点保守使用 false，等真实
OS gain。该构造口不能重设已有 Owner/已开始的 Host，默认 `new` 保留 Editor 原合同。
单区域入口委托该循环，每个组成 UI 的 delta 与批末
IME 清理各执行一次。相机接管清理 UI 捕获、输入焦点和旧指针，终末 idle 不重放相机释放。
IME 批次在同一入口结束；剪贴板回执先进入有界队列，在已有输入之后交给原场景校验。
`semantics_tree_in_regions` 发布实际运行树和嵌套资源 Proxy，平台动作队列在对应输入位置
验证 Root/Owner/区域/结构 lease 后复用原场景语义路由。静态 UI 与新项目切换不能复用已退役身份。
`synchronize_gate` 在进入 Paused/Closing 时退休尚未消费的 AX、剪贴板与捕获批次，
复用 driver 的输入身份/IME/编辑租约退休；恢复后只接收新输入。稳定暂停不重复退休，
逻辑焦点、已产生的剪贴板报告、已路由 VM 事件及任务/安装结果保持各自生命周期。

运行权威与测试边界的收口清单见 [Host 封装](docs/host-encapsulation-checklist.md)。

相机的窄输入适配器由 [`scene::camera_input::CameraInputAdapter`](src/scene/camera_input.rs)
唯一实现：只把 canonical UI 语义转换为 `NavigationIntent`，不读取作品或改变作者历史。
Editor 通过同名薄模块重导出，Native 组合根负责 owner、相机、来源和模式的生命周期。

独立 Blueprint 主入口的键鼠绑定沿同一有序 Input 批次进入该次 Run 的 Host 事件队列。
编辑器使用运行表面的真实焦点和命中，独立运行器使用窗口焦点及运行区域。已获得焦点或捕获的
运行 UI 和宿主全局快捷键优先。每个按下或释放使用当时的 Command、Control、Alt、Shift 快照，
四组修饰键必须与绑定完全一致。空组合只接收没有这四组修饰键的事件。每次新按下至多接纳一次；
释放要求同一输入作用域已接纳该次按下，且释放时仍匹配同一组合。已接纳的鼠标按下可以在区外释放。
失焦、暂停或表面退役会清除按下资格。声明有效键鼠绑定的运行在空闲时仍等待输入。

Command 对应平台的 Super/Meta 键（macOS Command、Windows 键等），Control 始终独立。
操作系统、浏览器或输入法可拦截组合，也可重映射按钮（例如 macOS 的 Control+主键点按）。
运行使用平台实际交付的事件。桌面字符绑定使用当前键盘布局的无修饰键字符；浏览器在修饰后无法
得到 ASCII 字母或数字时，使用标准键位作为回退。若进入浏览器运行表面前已按住修饰键，应先
在表面内松开并重新按下修饰键，让浏览器在组合键之前交付其状态。

通用函数绘图通过[Plot运行适配](docs/plot-runtime.md)复用现有RunSession及typed Host。
独立采样协调器只提交有界波次，控件与运行变量/时钟分离，实际阶段验收见
[Plot实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/plot-implementation-progress.md)。

`org.cell.polynomial`为普通Blueprint提供显式系数转换、数值稳定实根/顶点与有界公式/性质文本；
没有UI、Plot或教案状态。课堂模式、默认值、输入确认、轨迹家族和教学流程保留在普通作者图。

作者预览可显式调用 `PreparedUiScene::build_with_author_visibility`，在原共享物化流程中
启用与运行态相同的 post-style Visibility 包装。该选项继续使用作者资源占位器，保留
CSS source、内层 Widget ID、父边 StoredSlot 与 `slot_widgets` 映射；移除生成的可见性
包装时一并保留 Grid/UniformGrid 的 `row` / `column`，隐藏节点仍占用原父单元格。它仅支持已接受的
局部可见性投影，不引入 Project、作者修订或 Command。既有 `build` 调用仍沿原默认策略。

## 验证

```bash
cargo test --locked -p cell_player --features hosts
cargo check --locked -p cell_player --features hosts --target wasm32-unknown-unknown
```

共享测试覆盖真实 Blueprint 启动、暂停/恢复、停止、版本冲突和候选失败回滚。运行器与编辑器
还需分别验证真实 Native/浏览器、输入呈现及音频；见[整合记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)。

## Wasm 快照对象

从项目导入的对象经 [FunctionTaskHost](src/application_runtime_host/function_tasks/object.rs) 执行。
运行实例代次、项目来源和修订、包摘要、模块摘要与对象槽共同定位接收者。同槽按调度顺序串行，
跨槽可并行。Runtime 持有快照，在同一个任务票据进入完成队列时接纳新状态。队列满时保留回执，
不重复执行客体。释放 Owner 或关闭本次运行时取消未完成的任务并回收快照。
Web Worker 与 Native 独立助手均使用原始冻结模块。安装许可不可转成通用本地执行许可。

[对象绑定](src/functions/unified_v2/object.rs) 使用精确模块摘要和本地执行许可，将显式声明的方法
映射到蓝图事件。对象入口与独立节点分开注册，避免把隐藏状态作为普通参数暴露。
实例状态和输入队列由 Runtime 持有，Player 负责调用与投递。原生调用要求
`native-wasm-runtime`。见 [Rust 与 C 的同契约示例及验收](../examples/blueprint/object/README.md)。
