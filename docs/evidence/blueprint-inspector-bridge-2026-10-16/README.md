# Blueprint Inspector Bridge 双端验收

日期：2026-10-16。实现基线 `680ecc8689405c35f59394528584b879f558c20c`，
M6A 已在 `f0c7d95b` 独立完成。本版补齐用户要求优先使用的编辑器 Bridge，
不是 M6B–M6E 的实现；五类路线图仍按[已批准方案](../../development/blueprint-function-library-m6-plan.md)继续。
本机全部原始日志、请求、回执、截图、测试项目与构建位于
`/Volumes/App/codex/cell/blueprint-function-library/m6/bridge-inspector/`。

## 实现与边界

新增 `editor.ui.observe`、`editor.ui.perform`、`editor.ui.select_node`，CLI 与 MCP 共用严格 schema。
范围为当前已加载、同图的独立 Blueprint LibraryCall Inspector；不覆盖内嵌 UI/Scene、运行 UI、
菜单、文件选择器或任意自定义 Widget。Native 使用既有同用户 Unix 端点；本版未添加 Web socket。
Web 使用相同 EUI/Frontend，并分别提供真实 Chrome 回归与实际页面验证。

输入保持原路径：有界观察 → 原来源和写授权复核 → 正常 EUI 输入帧 → 原 Inspector Draft →
确认控件 → 原 Project Command。`ui_consumed` 只说明输入已消费，`author_acceptance` 仍为
`not_reported`；作者接受由完整 Query、正式 Diff、Revision、Undo/Redo 与保存重开分别证明。
观察租约 30 秒，输入期限从 Engine 准入起 5 秒；不刷新旧基线、不自动重放输入。

EUI 仅对明确支持的基础控件与结构容器开放有界读取，保留完整祖先的禁用、可见性、裁切、
位移和全局焦点作用域。上限为 256 节点、32 深度、64 选项、单串 4096 字节、总串 32768 字节、
1024 子槽及 256 KiB 回应。敏感值与选项省略；索引未就绪、未知控件与预算超限整体拒绝。
单输入槽保留到原票据真实消费或排出，取消、过期与切换项目不能放行第二次执行。

## 实际发现与修补

1. Project Browser 的纯状态刷新错误地退休结构索引。改为既有 preserving-structure 更新，
   保留原拖放目标清除/刷新逻辑，不引入全树扫描后备或 None/None 提前返回。
2. Observe 入队被视为完全不需帧的读取，休眠窗口可能一直不执行采集。新入队请求一次正常
   Host 帧；轮询和缓存读回仍不产生帧。
3. Select 已经更新界面，但回执依赖第二次系统重绘。改为在同一次正常 `process_frame` 的
   既有渲染之后，独立核对原 Source、当前上下文、选择和实际 Inspector；不再次选择节点，
   不再次调用通用 after-frame，也不伪造额外 update。
4. 短暂 Session 资源竞争曾被当作权限拒绝。仅 typed Busy 保留为 Busy，其他授权错误仍
   私有且关闭。Pending 读取仅同步核对最小状态；终结读回保留完整 metadata 授权和前后来源
   检查。Busy 只影响此次读取，不改写已消费回执，不重放原输入。
5. Native 同轮迟到的后台通知可能在最终空闲 Wait 中丢失下一轮需求。真实 Query
   `37a0793e-2d0b-4e7e-a402-276e39925c0c` 连续两次读取超时，进程采样显示主线程在
   CFRunLoop 休眠；随后 Raise 使同一 Query 完成。核对锁定 winit 0.30.13 的 macOS
   proxy drain / AboutToWait 顺序后，单窗、多窗都保留下一平台轮，并防止最终 Wait 覆盖待办。
   只安排平台轮次，不递归服务、不增加模拟步或无界 Poll。

选择修复前的真实 socket 回归稳定失败于“正常单帧后尚未 Finished”；修复后通过。
渲染后 Inspector owner 改变、Source 退休仍失败，已经发生的选择不补偿、不重放。
极慢渲染越过输入期限也不授予新的来源；失败仍保留 `retry_safe:false`。

## 自动化、构建与源码

精确命令、原始日志摘要与 SHA-256 见 [gate-receipts.json](gate-receipts.json)，
最终代码清单见 [source-manifest.json](source-manifest.json)。各行测试有重叠，不相加。

| 门 | 结果与实际范围 |
| --- | --- |
| EUI + 组合控件完整 Native | EUI 646/0/1 ignored；组合控件 279/0/0。此后对应源码未改。 |
| Blueprint Frontend 完整 Native | 267/0/2 ignored；后继真实 Chrome 单独列出。 |
| App 完整 Native | 1194/0/52 ignored，444.38 秒；直接运行刚编译的同一测试二进制，SHA 单独留证。 |
| 最终 Host 完整 Native | 51/0/5 ignored，27.02 秒，含新增同轮迟到通知回归及原公平门。 |
| 最终 App/Host 接入专项 | 20/0，包含真实 socket、原 Inspector、作者确认、取消、私有回执及 Native Host 依赖重编译。 |
| 真实 Chrome Frontend | 10/0，包含模式 Draft、一次确认、连线保护、取消与有界语义；Chrome 155 / wasm-bindgen 0.2.128。 |
| wasm 检查 | App + Host all-targets 通过；Host 唤醒修补后 all-targets 再通过；EUI/组合控件生产 lib 通过。 |
| 产品 | Native v4、Bridge CLI、Web 构建通过；Native/Web 实际运行见下。 |

App 完整门早于最后的窄 Native Host 唤醒修补；App/EUI/Frontend 源码此后未改。
该 Host 改动另以完整 51 项、wasm 检查、重编译 App 的 20 项和最终实际 Native v4 闭合，
未把修补前的测试二进制冒充修补后的完整 App 重跑。

此前完整 App 的五个失败中，一项为 Bridge 读取 Busy 分类，另外四项是既有交互测试的
后台 publication 时序竞争。三份纯测试文件使用已有测试专用 publication hold，保留
完整作者/Revision/History、真实输入、Undo/Redo 和显式保存重开断言，并增加实际控件就绪检查。
四个原例先在未修改二进制中单独通过，再验证修改后的五个相关例（含共用 Tiles 路径）；
最后完整 1194 项通过。该测试隔离没有修改生产 autosave 或恢复 flush，独立提交为 `63eaefeb`。

Rust 1.99.0 与 Cargo.lock 保持锁定，未升级依赖。保留原 compact-unwind 大 section 警告和
wasm 的 `DeferredSurfaceConfiguration::pending` 未使用警告；默认忽略项（包括真实 GPU 项）未执行。
早期 EUI wasm tests 检查被 criterion 的 Rayon wasm compile_error 阻挡，因此生产 lib 检查
与真实 Chrome 执行分别列证，不宣称全部 EUI wasm 测试通过。

## 实际 Native

使用精确 executable 匹配端点，所有作品操作走原 Project Session。

- 原三节点、三连线项目：Bridge 选择、观察、传播模式 Draft、取消、连线保护确认和再次取消，
  完整未分页作者 Query 均保持一致。旧 generation 明确拒绝。
- 使用 Query 返回的完整图/节点引用、原 LibrarySpec、ExactCallableRef 和 package_source，
  正式 prepare 审阅后创建一个临时无连线 fail 节点。先发布干净基线，再通过真实控件确认
  捕获模式：作者 revision 15→16，一次接受；原四个 Pin 保留，新增四个业务错误 Pin，
  其他节点与连接不变。
- 正式 Undo/Redo 的完整 `behavior.attachment_record` 分别等于原值/接受值。保存后退出，
  新进程重开，完整 attachment、节点引用、模式与 Pin 身份相等。
- 正式 prepare 删除临时节点，Diff 的完整 attachment 等于验收前原件；apply、Save 后再次
  校验相等。最终为三节点三线，PR23/doc17、clean；这不是宣称整个作者验收零 Revision。
- 最终 Native v4 在没有 CUA Raise/输入的背景窗口中完成 **32 次空闲 Query**，每次完整
  结果均相等；**3 组 Observe→ACK→原观察 Focus** 成功，证明 ACK 不撤销 Host 观察。
  同一构建又完成 Draft/Cancel/连线保护、旧 generation 拒绝且作者不变。
- 当前会话授予原精确包权限后，新 Run 自然 completed：tasks=0、waiting=0、faulted=0。
  这发生在 CUA 接入之前；随后显式 Stop。作者完整 attachment 保留，实际输出打印正确 caption。

旧 v2 有两次 Confirm 被 stale guard 拒绝，作者 Query 未改变；未将它们推断为已执行，亦未重放
未知写。后续在当前稳定基线上显式重新建立草稿，通过确认、Undo/Redo、保存重开。
另有后台发布实际推进 PR20→21，旧 Draft 正确提示基线改变，取消后才允许新 Draft。
不将这些拒绝全部归因于单一原因，原始失败保留在本机证据目录。

![Native 最终原图、捕获模式与输出](native-final-output.png)

## 实际 Web

同一 Chrome profile 与原 `http://127.0.0.1:18127/` IndexedDB，打开 WebM6CaptureQA。
新版页面实际选择原 LibraryCall，建立传播模式 Draft、取消恢复捕获模式；再确认传播模式
得到 NeedsRebind，原三节点三线及错误分支保留，随后取消。

新页面的首个 Run 准备因缺少本次授权而拒绝；通过原“函数包执行授权”核对并允许同一精确
验收包后，真正运行打印“Web M6A：声明业务错误已捕获”，显式 Stop 后日志保留。
输出截图含这条预期授权拒绝历史，不能写成整个页面从未出现错误。
随后冷 reload、新会话重新打开同一项目，三节点三线、Capture、参数保留，Confirm/Cancel 均禁用。
本轮没有通过隐藏 JS 读取 IndexedDB，也没有从截图推断 Web 完整作者 JSON 相等或自然运行终态。

![Web 实际运行与停止输出](web-run-output.png)

![Web 新页面重开后的模式与原图](web-cold-reopen.png)

## 文档与未扩大范围

正式入口说明见 [automation.md](../../../app/cell_editor/docs/automation.md)，EUI、Frontend、
Host README 同步本版能力与边界。阶段事实见[实施进展](../../development/blueprint-function-library-progress.md)。
NativeBufferQA 中用户已有 gunzip/常量节点未操作。本版不改变 M6A 的业务捕获合同，
不授予任意对象访问、任意 Host 或外部 WASM 新权限。
M6B 日志/进度与可信绑定、M6C 子进程、M6B 外部业务 Host、M6D 同步 Function、M6E 复用
继续逐版实现、测试、实际运行、同步文档并独立提交。
