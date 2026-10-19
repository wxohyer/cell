# Cell 运行器

`cell` 是已发布项目的独立可执行应用入口，与
[`cell_editor`](../cell_editor/README.md) 编辑器并列。
目标类似游戏引擎打包后的播放器：加载发布时已剔除编辑信息的项目，执行其运行内容。

已批准的[跨平台运行器与发布格式设计](../../docs/architecture/cell-player-and-release-design.md)
覆盖发布文件播放、与项目捆绑分发和 WASM 网页嵌入；
[分阶段重构计划](../../docs/development/cell-player-refactor-plan.md)列出模块迁移与验收顺序。
当前按计划推进，实际阶段与证据见[实施记录](../../docs/development/cell-player-implementation-progress.md)。

本版渲染范围已明确为光栅。`pathtrace` 仅保留未来能力占位，不接入光追执行、OIDN、
光追资源准备或发行依赖；Native、项目独立应用和 Web 均遵守这一范围。

## 当前实现与验收状态

已实现 `.cellapp` 范围读取、完整性核验、领域 DTO 解码、精确行为/实例/来源/构造覆盖交叉校验，
以及共享 Player 的 Native 窗口壳。窗口提供打开、停止、暂停与继续；业务 Host、UI 输入、运行推进、
Scene 光栅呈现和音频沿 `cell_player` 的唯一实现。当前阶段的编译、测试与真实窗口证据由
[实施记录](../../docs/development/cell-player-implementation-progress.md)逐项记录。

P4 的 macOS 发布文件与 Native 运行闭环已完成：正式 Debug/Release 包均用
EngineLesson.cellapp 完成实际窗口、相机、播放控制、正常退出和新进程重开验证；用户分别确认
两个包的声音正常并与冲程对应。最终 Editor 包的工程打开、项目运行、返回和重开也已验证。
本版仍为光栅运行器；项目捆绑分发、Windows/Linux 实机、Cell Web 嵌入及完整性能预算
按后续阶段推进，具体证据与限制见实施记录。

```bash
cargo run --locked -p cell -- /path/to/project.cellapp
cargo run --locked -p cell -- --inspect /path/to/project.cellapp
cargo run --locked -p cell -- --verify /path/to/project.cellapp
cargo run --locked -p cell -- --headless /path/to/project.cellapp --ticks 120
cargo build --locked -p cell --release
```

VS Code 可选择 `macOS: Debug Cell (.app)` 或 `macOS: Release Cell (.app)`，先调用共享
macOS 打包脚本，再运行 `Cell.app` 内的 `cell`。Debug 包输出到
`/Volumes/App/codex/cell-runtime/dev-app-bundles/Cell.app`，Release 包输出到
`/Volumes/App/codex/cell-runtime/release-app-bundles/Cell.app`；缓存共用
`/Volumes/App/codex/cell-runtime/native-target`。Release 使用打包器的 Thin LTO、符号剥离和
单代码生成单元配方，源码断点调试使用 Debug。完整配置见[开发指南](../../docs/development/desktop-and-web.md)。

`--inspect` 完整解析运行 descriptor 与来源，但不安装运行对象或授予函数执行权；`--verify` 另外检查
全部载荷；`--headless` 使用同一共享 Host/生命周期/VM 推进作为输出等价验证，不能替代真实 GUI、
GPU 或可听验收。未指定 `--profile` 时按实际能力/资源格式筛选兼容目标，按 `native.raster`、`native`、
`portable.raster`、`web.raster`、`web`、其余标识字典序稳定选择；标签本身不授予平台能力。
`--profile` 是可选覆盖，覆盖也须通过相同合同检查。
Native 独立显示有界的项目运行诊断区并向 stderr 记录新诊断；它与作品自己的 Screen 输出分开，
单个 Blueprint 实例故障保留共享 Runtime 原来的隔离政策，不因此停止其余 UI。`--headless` 遇到
未捕获的 Tick 故障、故障实例或 RunState::Faulted 返回失败，不能以 Completed 或正常退出掩盖
执行失败；被图内错误分支捕获的业务结果不会仅因有诊断文本而误判失败。停止和换包会清除诊断水位。

无路径启动显示空窗口，可使用原生“文件 → 打开”选择发布项目。Native 先显示 Loading，单个后台
CPU worker 读取/核验不可变运行数据，再用一个 Preparing 帧显示主线程物化阶段；Widget、窗口、
音频设备与 GPU 均由主线程共享 Host 创建。换包/取消以 generation 与取消票据丢弃迟到结果，
取消不会提前归还后台仍实际持有的候选数据；新加载失败不会恢复已退休的旧 Run。
独立 Host 通知形成新的有界服务 turn，零时间推进真正的 builtin/异步完成；同一普通 UI 帧内的
控制与服务继续共用原 quota，不延长共享软截止时间，也不依赖绘制才能取得后续执行预算。
暂停和继续立即同步共享 Host 的实际运行门。暂停时退休尚未消费的输入租约、辅助功能动作与剪贴板
请求；暂停期间收到的辅助功能编辑直接拒绝，继续后不回放旧输入。项目任务仍按共享 Player 的
暂停策略处理，继续运行后可接收新的有效输入。
暂停期间仍向共享 Host 交付 OS 焦点变化；失焦后仅继续运行不会恢复窗口输入权，须等真实焦点取得。
无 Host 和 Loading 期间观测到的 OS 焦点事实也跨 Stop/换包保留，用于新 Host 创建时初始化共享
输入门。尚未观测到焦点时按未聚焦处理；后续事件仍按原始顺序进入共享 Host，Native 不另行批准 AX。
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
- Native helper 使用共享固定安装布局和构建时 `CELL_FUNCTION_HELPER_SHA256` 固定摘要；不从 PATH、
  用户环境或包内路径猜 helper，不以运行时自算摘要批准执行。helper 的实际签名/安装验收另列。
- 本阶段只接 Native 文件运行；项目捆绑、正式签名/安装与 Web 页面嵌入属于后续阶段，不将
  wasm 编译检查标记为浏览器运行验收。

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

构建生成物遵循本机生成物目录约定，通过 `CARGO_TARGET_DIR` 指向 `/Volumes/App/codex` 下的
任务专用目录。小体积、快速启动、低内存和流畅运行是目标，须以实际发布作品分别测量冷启动、
首帧、帧时间、内存和完整发行体积；空骨架数据不能充当性能结论。
