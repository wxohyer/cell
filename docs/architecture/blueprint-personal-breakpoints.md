# 蓝图个人断点配置与冻结运行绑定

本契约对应[调试实施记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/blueprint-debugging-implementation-2026-10-11.md)的
P2 配置与运行绑定，以及 P3 画布、离线列表和命中导航。实际验收范围见实施记录。

## 所有权与身份

断点是项目范围的个人调试配置，不是作品正文。它不写入 `.bp`、Library、UI 或 Scene，
不产生 Project Command，不改变作品 dirty、Revision、作者游标或 Undo/Redo。
`debug_breakpoints.rs` 保存唯一配置模型，Controller、GUI 和 Agent 复用其修改入口。

每条记录保存完整 Project、代码 Asset、Definition、Graph、作者 Node 身份及 enabled。
Shared 行为使用 Library 的代码身份，不以宿主 Blueprint/UI/Scene 资源替代。
配置不保存 Run、Instance、暂停租约或资源版本；运行实例句柄不能进入持久配置。

set/remove/clear 使用显式 generation，重复操作保持幂等。禁用保留记录且仍占预算。
每项目最多 4096 条，每代码资源与 Definition 最多 1024 条，JSON 总量最多 1 MiB；
条数上限不承诺一定能装入字节上限。分页最多 256 条、128 KiB，同次分页固定 generation。

## 用户状态与项目生命周期

用户状态键为 `cell.blueprint-breakpoints.v1`，通过
`ProjectStoreProvider::read_user_state` 和现有 `ProjectUserStateWriter` 保存。
App 不创建第二个文件通道，也不按 Native/Web 分叉配置规则。
编码仅接受当前格式与 schema version 1；测试项目按当前格式新建，不提供旧数据迁移。

加载绑定 Project、项目会话 generation 和单调 serial。同项目重开也会退役旧加载结果。
只有明确读取到不存在的配置才建立空模型；加载未完成、失败或损坏时拒绝修改，
不得以空配置覆盖原数据。读取任务接入现有 Host completion waker；隐藏窗口下仍可消费结果。

写入复用 Controller 的有序、可合并 writer 和项目关闭、切换、退出 flush。
模型 generation 与实际 writer generation 分开保存，只有匹配最新写入的完成回执才能
推进 saved generation。旧回执不能确认新配置已保存；退休项目的失败仍会报告。

状态区分 Closed、Loading、Ready、Dirty、Saving 和 Error。修改返回成功只表示内存配置
已接受，不表示持久化成功。写入失败保留内存配置，允许显式重试；失败加载不能通过
重试写入绕过。编解码往返测试和真实 provider 保存关闭重开是不同证据。

## 冻结运行绑定

应用准备器从已经授权、不可变的 `PreparedRunInput` 读取程序和 `debug_sites()`，
将稳定作者身份解析为完整 `DefinitionSourceKey`，包括确切冻结资源版本。
不同版本分别匹配可执行节点，不从另一版本、Pin、辅助节点或宿主资源补造位置。
删除节点、未纳入本次运行的代码或本版本不可执行的位置保留为未绑定配置。
相同冻结代码键出现冲突的可执行目录时拒绝绑定，不猜测其中一个目录。

`ApplicationRun::start_with_debug_policies` 在 Owner、实例和启动任务创建前安装完整策略批次。
准备器等待个人配置加载时保留已编译输入，不重编译、不消耗作者冲突重试预算，
也不令所有作品编辑进入 busy。取消和项目会话退休仍优先丢弃该输入。

`RunSession::set_debug_source_policies` 完整替换来源策略，空批次清除来源断点。
先预检程序位置、全部受影响 VM、内存与数量预算和暂停代际，成功后统一安装。
匹配该完整代码键的现有实例和后续三种正式注册路径均继承策略，首个任务不能漏装。
来源 registry 与展开后的实例断点受 Runtime 总量限制，超限原子拒绝，不能静默截断。

实例显式覆盖与来源策略分开；`clear_debug_policy_override` 恢复继承。
启动暂停只武装现有启动 VM，不清除作者断点，也不留下阻断后续来源更新的隐式覆盖。
跨实例同步公开调用沿[跨实例调试契约](blueprint-debug-calls.md)保留真实调用方与
被调用方，来源策略匹配各自确切冻结代码。平台与界面验收状态见实施记录，
不能将来源绑定或编译通过当作完整应用验收。

运行中只在 Run、会话或配置 generation 变化时重新解析与安装，不每帧扫描作者图。
布局变化不触发重绑定，当前 Run 始终使用自己的冻结代码。安装失败保留最后一次成功策略
并报告错误，不将 desired generation 当成已应用 generation，也不推进 VM 来读取调试状态。

## 画布、列表与暂停导航

F9 经统一 Input 进入聚焦画布；真实节点菜单与调试列表复用 Controller 的个人配置入口。
`BlueprintDebugContext` 独立于作者编辑上下文，保留完整代码、图、项目会话和配置 generation，
可附带确切冻结来源。只读冻结画布可以修改个人断点，不获得作者写权限。
旧菜单、旧配置代际、退休视图和不存在的节点均拒绝修改。

列表在首次选择调试页时初始化，支持离线启用／禁用、移除、明确清空、有界分页与保存重试。
期望代际、已保存代际、写入错误与运行绑定报告分别展示；选中列表项不等于清空配置。

标记区分已配置断点、enabled、确切版本已绑定和当前暂停位置。未绑定／离线为提示色空心，
已绑定且启用为红色实心，禁用为灰色，当前节点为黄色边框。只有暂停游标时不创建虚假记录。
标记使用独立投影代际，在节点缓存与 pan mesh 之外绘制，不写作者几何或连接。

普通 Run 命中后展示调试器。只有当前可见作者画布的完整版本匹配时才直接定位；
独占运行遮住作者区域时，保留的画布几何不构成可见性证据。
其他情况按完整代码来源从本次冻结输入读取实际字节，校验指纹、作者位置和运行节点，
建立只读视图并进入包含节点的折叠组。定位居中到固定工具条下方的有效区域。
代码 Asset 与宿主 endpoint 分别保留，不用最新作者正文替换历史或未保存的冻结代码。

导航持有完整 Run／Host／暂停租约；恢复、停止、运行替换或策略更新使租约退休时关闭旧视图。
独占运行使用只读冻结窗口，关闭窗口后可继续或单步；关闭本身不恢复运行。
普通命中的 Host 租约只在用户明确控制且原暂停仍有效时接管。

## 单次调试请求的粒度

`ProgramInvocation::debug_resume_with_granularity` 与
`RunSession::debug_control_with_granularity` 为单次请求明确指定粒度。
GUI 步入／步过／步出选择 Node；已接受请求捕获粒度并跨 CPU slice、效果安装和断点重绑定保留。
清除最后一个来源断点不会把该次请求改为内部 Checkpoint，也不创建阻断继承的实例覆盖。
旧入口在请求接受时捕获当前策略粒度，后续 Agent 请求可继续选择 Checkpoint。

单次事件的调试暂停不消耗墙钟执行预算，恢复后延续此前已使用的时间；总步数限制保持。

## 离线 Agent 入口

- `project.debug.breakpoints.list`：项目与会话校验、有界分页；续页带原配置 generation。
- `project.debug.breakpoints.set`：完整节点身份、明确 enabled 和 expected generation。
- `project.debug.breakpoints.remove`：按完整身份幂等删除。
- `project.debug.breakpoints.clear`：清除当前项目配置，不等于清除 Runtime 的显式实例覆盖。

这些工具不要求 live Run。修改需要独立的 `CELL_EDITOR_AUTOMATION_WRITE=1` Host 授权，
个人偏好不要求作品写租约；这不会放宽 `command.apply` 或 `run.debug.*` 的权限。
普通 `editor.view_intent` 不能绕过正式入口。请求绑定 Host 项目和会话，拒绝旧会话重放。
操作回执、存储回执和运行绑定报告分别返回，不把一次 accepted 回复当成三者均成功。

Native 当前通过本地自动化入口访问；共享实现保留 wasm 编译路径。
浏览器实际存储、输入和 GUI 操作仍需要单独验收，不由 wasm 编译结果代替。

## P4 调用现场检查

调用栈、变量、只读 Pin 监视、有界执行轨迹、故障现场与终态历史的当前契约见
[蓝图调用现场与只读调试检查](blueprint-debug-inspection.md)。这些状态属于 Runtime
检查数据，不进入个人断点持久化或作品正文。
