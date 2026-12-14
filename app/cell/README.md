# Cell 运行器

`cell` 是已发布项目的独立可执行应用入口，与
[`cell_editor`](../cell_editor/README.md) 编辑器并列。
它加载发布时已剔除编辑信息的 `.cellapp`，不打开作者 `.cell` 目录。

已批准的[跨平台运行器与发布格式设计](../../docs/architecture/cell-player-and-release-design.md)
覆盖发布文件播放、与项目捆绑分发和 WASM 网页嵌入；
[分阶段重构计划](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-refactor-plan.md)列出模块迁移与验收顺序。
当前按计划推进，实际阶段与证据见[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)。

运行器使用光栅；[运行器 Cargo 配置](Cargo.toml)不提供 `pathtrace` 或 OIDN feature。两者在 Editor 的配方入口中另行配置。

## 当前实现与验收状态

已实现 `.cellapp` 范围读取、完整性核验、领域 DTO 解码、精确行为/实例/来源/构造覆盖交叉校验，
以及共享 Player 的 Native／Web 薄应用壳。窗口提供打开、停止、暂停与继续；业务 Host、UI 输入、运行推进、
Scene 光栅呈现和音频沿 `cell_player` 的唯一实现。当前阶段的编译、测试与真实窗口证据由
[实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md)逐项记录。

带烟火的 Scene 和 Prefab 运行时优先请求半精度着色器及适配器纹理格式能力。设备缺少所需能力时跳过烟火，继续绘制粒子和其他内容。

macOS 通用包、项目捆绑的历史实测与限制见上面的实施记录；Web 内燃机课件的 Chrome 验收单列在 [P6 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-web-runtime-p6-evidence.md)。

```bash
cargo run --locked -p cell -- /path/to/project.cellapp
cargo run --locked -p cell -- --inspect /path/to/project.cellapp
cargo run --locked -p cell -- --verify /path/to/project.cellapp
cargo run --locked -p cell -- --headless /path/to/project.cellapp --ticks 120
cargo build --locked -p cell --release
```

默认运行器不编译下列可选控件：BorderBeam、ColorPicker、DatePicker、TimePicker、
MathFormula、Inspector、浮动 Window、RetainerPanel 和 Descriptions。此外，`native-file-dialog`（`rfd`）与
`wasm-functions`（`cell_player/native-wasm-runtime`，用于本机 WASM 函数包执行）为可按需裁剪的默认 feature；
构建极简运行器（无原生文件对话框、无本机 wasmtime/cranelift）可使用 `--no-default-features`：

```bash
cargo build --locked -p cell --release --no-default-features
cargo build --locked -p cell --release --features color-picker,math-formula
# 需要完整控件集时显式启用：
cargo build --locked -p cell --release --features all-widgets
```

macOS 打包同样可使用 `--widget-features color-picker,math-formula`，省略时保持精简；
打包器在 `cell-dev-build.json` 记录规范化后的请求，详见[按需编译与打包](../../eui/docs/widget-features.md)。

这些 feature 沿 `cell → cell_player / cell_ui_eui → eui` 转发；关闭时相关 Widget、
工厂与注册入口不编译，不用隐藏控件或链接器裁剪冒充条件编译。
缺失控件在项目 UI 准备阶段报出所需 feature，不能用空白占位继续运行。
打包时选择的能力必须覆盖课件实际使用的控件，详见
[EUI 条件编译合同](../../eui/docs/widget-features.md)。

同源码、同 Release 配方的实际大小、启动和内存对比见
[精简与全量 Release 对比（2026-10-29）](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-release-feature-comparison-2026-10-29.md)。
结果区分程序包字节、项目安装终点、稳态内存和实际 UI 验收，不用体积降幅推算所有课件的运行收益。

VS Code 可选择 `macOS: Debug Cell (.app)` 或 `macOS: Release Cell (.app)`，先打包再运行。使用 Debug 做源码断点调试；配置与产物位置见[开发指南](../../docs/development/desktop-and-web.md)。

`--inspect` 完整解析运行 descriptor 与来源，但不安装运行对象或授予函数执行权；`--verify` 另外检查
全部载荷；`--headless` 使用同一共享 Host/生命周期/VM 推进作为输出等价验证，不能替代真实 GUI、
GPU 或可听验收。未指定 `--profile` 时按实际能力/资源格式筛选兼容目标，按 `native.raster`、`native`、
`portable.raster`、`web.raster`、`web`、其余标识字典序稳定选择；标签本身不授予平台能力。
`--profile` 是可选覆盖，覆盖也须通过相同合同检查。
Native 独立显示有界的项目运行诊断区并向 stderr 记录新诊断；它与作品自己的 Screen 输出分开，
单个 Blueprint 实例故障保留共享 Runtime 原来的隔离政策，不因此停止其余 UI。`--headless` 遇到
未捕获的 Tick 故障、故障实例或 RunState::Faulted 返回失败，不能以 Completed 或正常退出掩盖
执行失败；被图内错误分支捕获的业务结果不会仅因有诊断文本而误判失败。停止和换包会清除诊断水位。

通用 Cell 无路径启动显示空窗口，可使用原生“文件 → 打开”选择发布项目。项目捆绑版在无显式
路径时默认打开自身 `.app/Contents/Resources/Project.cellapp`；显式路径优先，`--inspect`、
`--verify`、`--headless` 同样适用。定位入口只返回路径，继续由原 Loader 和共享 Player 处理。
Native“打开”使用非阻塞文件选择：在运行中的Host主线程创建AsyncFileDialog并显式绑定真实主窗口，
不猜测AppKit全局窗口列表，也不在菜单回调内block_on/runModal。至多一个待选择请求，重复Open禁用；
结果通过已有HostWaker与service turn消费，Cancel不停止原Run。Stop、换包或故障退休使旧选择代次失效，
晚到路径不会重新打开项目。退出不再等待同步模态循环；future Drop并不承诺替rfd关闭sheet，真实Quit/Close
行为须由实际平台验收，不把FakeFuture回归当作系统面板验证。
Native 先显示 Loading，原单个后台CPU worker读取／核验不可变运行数据，继续使用同一
OperationContext、ResourceCache与来源预算准备Scene几何、Gaussian与纹理mip；只移动唯一CPU算法，
不在主线程重做。不可Clone的CPU候选在一个Preparing帧后被消费，主线程保留registry、UI转换、
执行授权、helper、Host／Run的完整安装，Widget、窗口、音频设备与GPU仍由原共享Host创建。
候选和最终Run续持同一准入owner，取消不提前退款；未完成的Run不发布给输入或播放。
共享公开prepare wrapper委托同一CPU准备与finish，不增加第二条Loader或Web线程实现。换包/取消以 generation 与取消票据丢弃迟到结果，
取消不会提前归还后台仍实际持有的候选数据；新加载失败不会恢复已退休的旧 Run。
独立 Host 通知形成新的有界服务 turn，零时间推进真正的 builtin/异步完成；同一普通 UI 帧内的
控制与服务继续共用原 quota，不延长共享软截止时间，也不依赖绘制才能取得后续执行预算。
暂停和继续立即同步共享 Host 的实际运行门。暂停时退休尚未消费的输入租约、辅助功能动作与剪贴板
请求；暂停期间收到的辅助功能编辑直接拒绝，继续后不回放旧输入。项目任务仍按共享 Player 的
暂停策略处理，继续运行后可接收新的有效输入。
Stop／换包／失败会记录最后实际注册的外部Scene图像，沿共享Host的控制／完成服务注销；
隐藏、字体故障或无surface也可退休，不依赖下一次encode。新Scene使用新的非持久图像ID，
迟到旧退休不会删除新图；空窗反复Stop不生成无效ID。注销只交回注册引用，在途FramePins继续
等原GPU完成回执，不调用destroy或等待GPU空闲。注册数归零不等于所有Device池或进程footprint归零。

Native只缓存最后一份区域合成与外壳合成mesh，按Run／Owner、精确资源、挂载代次、区域顺序、
尺寸／DPR、clip／translation、完整图集版本和强Arc身份判断复用；缺键、非有限参数或字体错误
均保守失效。Stop／换包清缓存，Scene外部图像仍在绘制时解析当前注册绑定。每turn继续消费
动作、事件、IME和剪贴板输出，不缓存或重放完整UiFrame。只复用投影，不复制作者状态、Widget或VM；
普通逻辑tick与播放／音频时序保持原规则，不能以缓存命中证明已进入低唤醒空闲状态。

暂停期间仍向共享 Host 交付 OS 焦点变化；失焦后仅继续运行不会恢复窗口输入权，须等真实焦点取得。
无 Host 和 Loading 期间观测到的 OS 焦点事实也跨 Stop/换包保留，用于新 Host 创建时初始化共享
输入门。尚未观测到焦点时按未聚焦处理；后续事件仍按原始顺序进入共享 Host，Native 不另行批准 AX。
Native Host 的一次性窗口显示在事件处理器安装之后执行，真实初始焦点经 Input 补入；Loading、
Stop/Open 和后续失焦仍遵守相同有序输入门。可用
`RUST_LOG=cell_host_trace=debug,cell_input_trace=debug` 追踪一次实际交互，从平台接收、门与命中、
控件动作、运行事件队列接纳到UI/Scene投影及帧提交。诊断默认关闭、有界且不记录业务文本/值；
队列接纳、投影变化和present各自报告，不能将工具返回或某一阶段成功替代真实可见结果验收。
短诊断可单独启用`RUST_LOG=warn,cell_load_metrics=debug`：沿现加载、CPU准备、主线程安装、
Stop分段与实际外部图像退休低频记录。默认关闭时不创建新增计时器或读取资源计数；不逐帧扫描，
不加后台采样线程。CPU cache／来源保守准入、Reader短借用、图像逻辑注册与Device声明物理bytes
分开记录，不能相加成RSS；scratch历史峰值、私有池与inflight物理细分未导出。
日志开启会影响耗时，尤其Stop总时间包含子段日志成本，必须与关闭诊断的成绩分列。

发布场景主相机带启用的相机控制器时，Native 复用 Player 的相机输入 Adapter。Orbit 的主键拖动
旋转、滚轮缩放、Shift 加次键拖动平移；PlanarMove/Fly 的按键规则同编辑器运行视图。控件、滚动
容器、覆盖层与实际 UI 捕获优先，经同一个有序 Input 批次仲裁，已由相机消费的事件不再次派给
项目 UI。暂停、换包、活动场景/主相机/控制器变化、失焦和 IME 会取消旧导航输入，不重置相机姿态。

## 运行与平台边界

- 播放器生产依赖不包含编辑器、ProjectSession、作者编译器或 `cell_publish`。作者保存/发布权威
  与原 `.cellpack` 资源交换留在制作端；发行运行路径不读取作者数据库或原项目目录。
- `.cellapp` 中的程序直接解码为 `CompiledProgram`；UI、Scene、Prefab 直接解码各自运行 DTO。
  固定资源版本、共享行为来源、公开接口及每个 UI 实例的预编译构造值保持完整身份。
- 运行授权由本地宿主启动动作与能力策略创建，包中不存“已批准”标记。检查模式不授予执行权。
  外部函数继续使用正式 `.cellfn` ZIP 校验、受控后端和独立 Native helper。
  对于 `cell.node.v2` 对象，构造与方法共享核验过的模块，每个调用入口分别授权。
  同一模块中没有被程序引用的方法只提供合同信息。重新打开同一发行包需要新的本地安装授权。
- Native helper 使用共享固定安装布局和构建时 `CELL_FUNCTION_HELPER_SHA256` 固定摘要；不从 PATH、
  用户环境或包内路径猜 helper，不以运行时自算摘要批准执行。helper 的实际签名/安装验收另列。
- macOS 项目捆绑复用同一运行器与 `.cellapp`，项目位于 Resources，函数 helper 位于 Helpers。
  运行时只从自身固定位置找项目，不读取打包回执的 `source_path`，不搜索作者工程或工作目录。
  内嵌声明存在但项目缺失时明确失败；回执有 64 KiB/结构预算，仅作存在性声明，不替代签名、
  载荷核验或运行授权。正式发行签名、其他平台和 Web 验收按后续阶段推进。

## 对象发行授权回归

将[四冲程对象示例](../../examples/blueprint/object/README.md)的 Rust 或 C 函数包导入项目。
在独立蓝图主入口依次调用 `create` 和 `advance`，保留 `read_angle` 未引用，保存并发布。
用该发行包验证逐入口授权、撤销和替换归档后的拒绝行为。

```bash
CELL_OBJECT_RELEASE=/path/to/engine.cellapp cargo test --locked -p cell --lib object_release_tests -- --ignored
```

## Web 运行入口

`shell::PlayerShell` 是 Native 与 Web 共用的唯一应用壳，负责运行安装、Input 路由、
UI 区域合成、Scene 光栅呈现、声音与停止退休。`native` 保留文件／线程／窗口启动兼容入口；
`web` 只适配浏览器传输、页面控制和生命周期，不复制 Player、VM、领域解码器或资源缓存。

安装 Trunk 与 `wasm32-unknown-unknown` 目标后，从仓库根目录启动示例页：

```bash
cd app/cell
trunk serve
```

[Trunk 配置](Trunk.toml)锁定依赖，开发使用 `web-dev`。需要隔离生成物和构建缓存时，分别指定 `--dist` 与 `CARGO_TARGET_DIR`。

先在 Editor 保存工程，再选择“文件 → 发布已保存项目（Web 目标）…”生成 `.cellapp`。
示例页可打开浏览器 File，或输入 HTTP(S) 项目 URL；`?project=URL` 自动下载和准备，
不会自动执行项目。下载完成后点击“开始运行”，在真实用户手势调用栈内解锁共享音频设备。
Native 目标包不能通过改后缀或改清单冒充 Web 发布包。

页面提供 `window.cellPlayer`，薄接口为 `load({url})`／`load({file})`、`start()`、
`pause()`、`resume()`、`stop()`、`dispose()` 和只读 `state`。`load` Promise 只表示准备完成，
运行成功由共享壳的实际状态回执报告；`dispose` 等待 VM／音频退休及浏览器 Host 退出。
浏览器平台层复用 `eui_winit::run_web_app`，Canvas 是调用方所有，销毁不会删除 DOM 元素。
嵌入者负责 Canvas 的 CSS 尺寸：winit 会写入初始内联宽高，自适应页面需为父容器提供明确尺寸，
并用 `width: 100% !important; height: 100% !important` 覆盖该内联样式。示例页将 Canvas 绝对定位
填满剩余空间容器，窗口缩放和顶部控件换行均由浏览器布局决定；固定尺寸 Canvas 仍可按嵌入者的设计设置，
共享 Host 不强制覆盖应用样式。

默认示例页存在 `#cell-canvas`，启动时自动创建一个 owner，并通过 `window.cellPlayer` 提供控制。
纯嵌入页面不设置该默认 ID 时，仅安装 `window.CellPlayer` 工厂并发送 `cell-player-ready`，
不抢先创建窗口或报告缺少默认画布。宿主在该事件后用自己的 Canvas 创建实例，例如：

```javascript
const player = await window.CellPlayer.create({
  canvas: document.getElementById("lesson-canvas"),
  onProgress: progress => console.log(progress),
  onError: error => console.error(error),
});
await player.load({ url: "/projects/EngineLesson.cellapp" });
startButton.onclick = () => player.start().catch(error => console.error(error));
```

`create` 返回后图形设备可能仍在初始化；运行成功以 `start()` 的实际共享壳回执为准。
同页重建须先 `await player.dispose()`，再调用 `CellPlayer.create`；旧实例句柄不能控制新 owner。

首版每页同时只允许一个 EUI Host；多个独立播放器用独立 iframe 隔离。URL／File 输入均限制
64 MiB，真实流读取期间累计计数并支持取消；HTTP 206 核对范围、总长度与可用的强 ETag，
200 仅作预算内整包回退。本版先取得有界完整文件，再沿同一 `ReleaseReader` 核验清单、
载荷与领域 DTO，不宣称按启动集合进行网络懒读取。跨域服务器需允许 CORS 并暴露范围／身份头，
WASM 应使用正确 MIME；项目文件不得使用改变范围语义的整体 Content-Encoding。

浏览器真实画面、交互、声音、取消与重建的本轮结果见
[P6 实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-player-implementation-progress.md#p6web-运行入口)。
构建通过不代表上述运行验收通过。Web 不提供 pathtrace，也不启动 Native helper。

浏览器传输回归不需要额外 npm 依赖，在仓库根目录运行：

```bash
node --test app/cell/web/bridge.test.mjs
```

## macOS 项目独立应用

使用与通用运行器相同的[打包脚本](../../scripts/package_macos_app.py)，将已发布项目复制进标准应用包：

```bash
python3 scripts/package_macos_app.py cell --release \
  --cellapp /absolute/EngineLesson.cellapp \
  --app-name EngineLesson --bundle-id dev.cell.project.enginelesson \
  --output /absolute/app-bundles
```

结果为 `EngineLesson.app`，双击应用默认加载内嵌课件，无需附带项目路径参数。已发布文件必须是
真实普通 `.cellapp` 文件，大小为 1 byte 至 2 GiB；实际运行器继续检查格式、完整性及解码预算。
打包器先对源文件执行实际运行器 `--verify`，独立复制后再对包内项目执行同一核验，最后签名并
原子发布；不会重编译课件、回写源项目或新建另一套运行格式。

`--app-name` 仅用于项目捆绑版，默认取输入文件名；默认 Bundle ID 取整个输入文件 SHA256 的前
24 位。相同字节改名不改变默认 ID，新版本或重新编码可能改变 ID；需要持续更新时显式使用
稳定的 `--bundle-id`，后续同名更新追加 `--update`。旧包身份、签名或受管资源不符会拒绝更新，
构建、复制或签名失败时保留旧包。项目包、helper 和运行器均进入最终签名封印。

macOS 的交付物是标准 `.app`，不是单个裸 Mach-O。脚本当前使用本机 ad-hoc 签名，尚未完成
Developer ID、Apple 公证或其他机器的 Gatekeeper 分发验收。只读 DMG 挂载受本机环境限制，已以只读权限目录和进程禁写/禁网完成运行验证；
逐项实测与后续性能事项见实施记录的 P5 部分。

## 加载身份与预算

v1 Player 的资源目录只有一个 Project 命名空间。加载及准备输入均检查所有资源、依赖、入口与
构造目标属于 Manifest.application.id；跨项目同 Asset/Revision 不得投影覆盖。一个 Asset 可保留
多个精确历史版本，只有唯一版本时才提供无 pin 别名；多版本必须使用显式固定引用。

在读取领域块前，加载器对整个选中闭包做最多 512 MiB 的保守驻留准入：包括 Manifest/目录副本、
每份 descriptor、每个唯一缓存程序、每份行为/构造计划及其后续克隆、payload 与 raw 组装重叠。
顺序程序转换只保留一份最大临时 workspace；codec 严格解析一次为不可变的 opaque DTO candidate，
在构造 Node 前按真实节点数量、隐式 arity 与库调用复用报告保守派生费用，再追加到全包准入。
小图不逐个保留整个程序的最坏费用；共用同一代码 Arc 只计一次，实例计划逐份计费。准入凭证随
LoadedPackage 和 PreparedPlayerInput 保留至退役。此数值是刻意收紧的准入 credits，不是进程 RSS
精确上界或性能结论；各领域解码、GPU、设备与 VM 仍执行自己的独立预算。
每次准备还使用一份 Run 专属 ResourceCache，并对所有 Scene/Prefab snapshot 通过共享的
SceneSourceBudget 累计真实来源及 cache 高水位费用，避免每个 Scene 各自重建缓存并绕过总量限制。

## UI 媒体的当前范围

`font-family` 使用与编辑器相同的系统字体管理器与明确的 fallback 列表，可选择当前平台已安装的
非默认字体族。现有作者 UI 尚无项目字体 AssetRef/发布依赖接入，因此不宣称支持嵌入项目字体。
EUI 的命名 `Image.source` 需要宿主注册图像，但现 Cell 作者验证没有 Project Image 到 registry 的
正式绑定；非空且未注册的来源在发布验证中明确拒绝，不从旧窗口 atlas 或路径猜测图片。
底层 showcase 的手动资源注册不等于作品媒体能力。

## 生成物与性能

测量时将生成物与缓存放到任务专用目录。小体积、快速启动、低内存和流畅运行是目标，须以实际发布作品分别测量冷启动、
首帧、帧时间、内存和完整发行体积；空骨架数据不能充当性能结论。
