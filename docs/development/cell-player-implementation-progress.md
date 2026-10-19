# Cell 共享运行层与发布格式实施记录

启动日期：2026-10-18。分支：`cell_app`。初始基线：`14fb6ae1`，起始工作区干净。
授权范围与退出条件见[计划](cell-player-refactor-plan.md)，设计见
[共享运行与发布格式](../architecture/cell-player-and-release-design.md)。

## 当前阶段

| 阶段 | 状态 | 证据与限制 |
| --- | --- | --- |
| P0 冻结与基线 | 部分完成 | 原版 Release 已构建并实际打开；尚缺四类样例的统一启动/帧/内存数据 |
| P1a 编译器 | 代码已提交 | `732e4c7f`；纯编译4、作者100、wasm与精确提交快照静态门通过；全App运行另验 |
| P1b UI | 基础类型已提交 | `106cb9bf`；中立3、作者91及wasm通过；EUI适配与运行转换在P3a迁移 |
| P1c 资源 | 代码已提交 | `4eed5513`；中立53、作者桥接1、Scene及wasm通过；Scene traversal 属P3b |
| P2 运行编排 | 代码已提交 | `45456ed9`；唯一 ApplicationRun、冻结输入与原 App 适配；完整 Host 与呈现验收在 P3 |
| P3 三域/函数 | 共享 Host/Scene/函数代码已提交，平台验收中 | `5e789930`、`5e619b46`、`addd716e`；Player 完整 108 项通过；精确 Core all-targets/wasm 与来源 6+前端 9 项通过，实际平台缺项单列 |
| P4 发行与 Native | macOS 发布文件与 Native 运行闭环已完成 | `6be431eb`、`100f43db`、`addd716e`、`6a7fbee0`、`879de366`；两种正式包交互/冷重开、GUI/headless 输出对应及最终 Editor 窗口已验证；用户分别确认 Debug/Release 声音与冲程对应 |

## 调度与所有权

总控负责全局 Cargo/依赖政策/格式登记、文档、整合及提交。测试 agent 按用户指定使用
GPT-6.1 Sol、轻度推理，统一运行自动测试、编译、GUI/Web 验收并维护原始日志。
编译器、UI、资源、Player、发行容器五个开发 agent 按独立文件边界并行；不各自运行测试或提交。

## P0 环境与已知基线问题

本机证据根：`/Volumes/App/codex/cell-player/p0/`；共享构建缓存：
`/Volumes/App/codex/cell-player/target/`。初始工具链为 Rust 1.99.0，Native aarch64-apple-darwin，
已安装 wasm32-unknown-unknown。字体 LFS 指针经本地 checkout 实体化后环境预检通过。

- 文档与现有格式登记初始检查通过；初始依赖图文档过期，须在登记新边前保留原失败记录。
- Blueprint 测试编译存在原有 E0507：两处断言从共享引用移动非 Copy 的 ValueType；改为 clone
  以恢复原测试意图，不修改生产行为；修复后 Blueprint 235 项通过。
- 原版 Release 基线取 `9bd3a6bc`（仅含原测试借用修复），使用仓库标准 Cargo Release 参数，
  构建耗时约 286 秒；裸 Editor 为 114,842,448 字节，SHA-256 为
  `e23c23dc314b77ef2687548e3fc6a304318b781acce764d3d4f0c91d661b1dac`。
  未使用额外 thin-LTO/strip 参数，也未由此推断新旧运行器的性能差异。
- 基线应用位于 `/Volumes/App/codex/cell-player/baseline/apps/Cell Player Baseline.app`。
  用户解锁桌面后已实际打开并读取工作台 AX；截图为
  `/Volumes/App/codex/cell-player/baseline/screenshots/empty-workbench.png`。
  此记录不是首帧计时，也不是新 Cell 的运行验收。
- P3 实际离屏 Metal 绘制/读回在 Apple M4 上通过，Orbit/Planar/Fly 均产生不同图像；
  原始数据在 `/Volumes/App/codex/cell-player/p3/logs/gpu-controller-evidence.json`。
  离屏结果不能代替窗口交互、IME、系统 AX 或声音验收。
- 浏览器、完整性能基线和可独立运行的发行包验收尚未完成，不能由上述检查推断。

## 交付记录

已提交：`9bd3a6bc` 修复原蓝图测试借用；`842273b9` 采纳方案并启动；`732e4c7f` 提取纯编译器；
`106cb9bf` 下沉 UI 身份与数据；`4eed5513` 提取中立资源缓存与读取适配；
`45456ed9` 提取共享运行生命周期；`5eb1959e` 修复既有 Scene 能力清单测试基线；
`5e789930` 下沉共享 UI 物化与 EUI 运行转换；`6be431eb` 实现发布容器与蓝图执行数据 codec；
`9c551d45` 提供同 Session 保存发布根的受权只读接口；`745f7b2e` 修正分阶段 UI 依赖与本地锁文件；
`5e619b46` 下沉纯三维运行描述及高斯来源解析；`42825f44` 刷新应用包发布时的根目录时间戳。
`100f43db` 实现有界 UI 发布数据 codec 与中立校验；精确暂存树完整解析、UI 9 项、
EUI/作者调用方编译及文档/格式/依赖门通过，证据为 `control/ui-runtime-codec-logs/`。
`ca542413` 下沉中立 Scene/Prefab 快照、发行来源准备与预算；精确树资源 66 项、
作者资源/Scene 调用方编译及各静态门通过，证据为 `control/neutral-scene-inputs-logs/`。
`ef59d26b` 标注当前已缺失的本机历史证据路径，不改历史结果或仓库复制原件；
`7a25f44d` 提交共享输入/嵌入辅助功能桥接与 Window 同帧布局，精确源的 1+5+1 项、
受影响 all-targets 编译及各静态门通过，证据为 `control/eui-platform-logs/`。
`addd716e` 提交共享 Scene/UI/函数运行 Host、作者薄适配及唯一发布编译服务；精确树
`c14b4149` 完整 workspace all-targets、共享 wasm 与各静态门通过，新增来源 6 项和原
Scene Frontend 9 项同源通过，证据在 `control/shared-core-logs/`。阶段快照曾误带后续
发布交付字段的两处测试初始化，已按所属阶段拆回，原失败日志保留。
`6a7fbee0` 接通 `.cellapp` 的正式 Native/Web 目标菜单、保存发布调用与 Project/Session 绑定
交付；运行源码一致的精确树 `18eeaf8c` 的真实 Controller 4 项、文件交付 4 项、菜单 1 项、Editor all-targets/
wasm 及全部静态门通过，证据为 `control/p4b-logs/checks.json`；最终树 `aaaccf49` 同步模块 README，文档门另通过
`control/p4b-logs/readme-checks.json`。Native 独立文件运行器仍按
下列实际窗口结果验收，不将发布器提交等同 P4 完成。
`879de366` 提交独立 Native 运行器、加载/取消/预算、共享输入与相机适配、正式打包和两项
launch 配置，以及安装摘要回归；精确树 `620f28b7` 的七项最终静态门通过，证据在
`control/native-closeout-logs/checks.json`。该提交保留当时尚待人工听声的真实状态；
本次收尾记录在用户完成两种正式包听声确认后关闭 P4 的 macOS 发布文件运行验收。
P1a/P1b/P1c/P2 的精确提交快照在统一测试 agent 下复核 metadata、
依赖图、文档、格式登记及 Rust 格式，证据在 `/Volumes/App/codex/cell-player/control/` 对应目录。
原有 Blueprint235、Runtime270、新 Player默认4与发布容器14也通过；不等同 GUI/浏览器验收。
主测试日志在 `/Volumes/App/codex/cell-player/p1/logs/`；实际测试缓存已隔离为
`/Volumes/App/codex/cell-player/qa-target/`，IDE 使用原 target，未终止用户IDE进程。

后续每个记录须附源基线、命令、exit、日志、运行/视觉证据与未验证项。
P4 达到计划退出条件时单独通知用户。

## P3/P4 当前整合结果

以下结果针对当前尚未全部提交的整合工作区。测试代理保留每次运行的命令、时间、exit 和原始
日志；本机证据均位于 `/Volumes/App/codex/cell-player/`。专项通过只覆盖实际执行的源快照，
不能拼接为“最新整库全绿”，也不替代实际窗口、声音或性能验收。

### 分阶段快照验证补充

总控发现 P3a 暂存脚本把 Player 的 `cell_ui_eui` 路径误写成 `../eui`；完整工作区的
`workspace = true` 是正确的，因此完整构建没有暴露分阶段快照中的错误。此前
`cargo metadata --no-deps` 和静态图未验证目标 package 名称；不能把这些静态门写为精确快照
已经编译通过。`745f7b2e` 已修正 workspace 继承与本地锁文件一致性；精确快照经完整
`metadata --locked --offline` 解析、LFS 实体/哈希预检、Player(ui)/ui_editor/ui_editor_frontend
三个包的 lib 编译通过，第三方 name/version/source 不变。证据在
`control/player-manifest-logs/`，原始失败和静态日志保留，不覆盖失败历史。

### 唯一运行路径与发布入口

- 运行 Host、UI/Scene 实例、函数后端及驱动集中于 `cell_player`；Editor 保留作者冻结、
  来源授权、viewport、调试显示和交付适配。Cell 的生产依赖闭包静态审查未发现
  editor/frontend/ProjectSession/compiler/publish，实际生产依赖树随最终门禁复核。
- 制作侧只使用 `cell_publish` 与唯一作者编译器；`.cellapp` 通过 Blueprint 显式程序 codec、
  UI/Scene/Prefab 运行 DTO 直接加载。发布 UI 的作者构造表达已编译成逐实例计划并清除。
  历史、恢复、编辑布局与偏好不进入运行格式；稳定身份、执行端点、接口、类型和固定来源保留。
- Editor 正式菜单为“发布已保存项目（Native）…”与“发布已保存项目（Web 目标）…”，
  输出 `.cellapp`，使用实际 EUI registry 验证；资源浏览器继续以 `.cellpack` 交换作者资源。
  交付/取出均校验 Project/Session，并复用项目外路径门、暂存与原子替换。
  Controller 4 项、picker 4 项通过；菜单入口 1 项通过。
- Manifest、领域块、解码与准备分别有预算。修复累计程序/实例计划驻留准入、跨项目身份投影、
  嵌套 Prefab 精确来源与跨 Scene 缓存总预算问题。小程序按解析出的真实节点/arity/合同计费，
  不是每个小图预留完整最大 workspace。预算 credits 不等于进程 RSS 上限或性能结论。
- 发行函数许可绑定 content id、安装代次、确切实现/来源/能力及单次 Run 认领；停止、失败、
  释放和换包退役。Native helper 使用构建期固定摘要与实际安装布局，scalar/typed/buffer 统一
  经过核验策略；包中没有可反序列化的“已批准”标记。

### 已实际完成的自动化与无窗口证据

| 验证 | 实际结果 | 原始证据 |
| --- | --- | --- |
| 共享 Player lib，含 ignored | 108 passed / 0 failed / 0 ignored | `p3/logs/player-complete-final.log` |
| 发行授权与 driver | 去重 5 个唯一用例通过 | `p3/logs/installation-final.log` 等原始运行 |
| UI 运行 wire | 9 项通过 | `p4/logs/ui-wire-final.log` |
| Scene release / 来源预算 | 分别 8 / 2 项通过 | `p4/logs/` 对应最终专项 |
| 保存项目 publisher | 完整 14 项通过；新增真实外部调用另 1 项通过 | `p4/logs/` publisher、external-call producer |
| 共享行为及三挂载独立 Cell | 1 项通过；输出 `[1, 6, 12]`，共用代码 Arc、独立实例并退役 | `p4/logs/independent-shared-final.log` |
| 40 MiB 原始来源独立加载 | 1 项通过 | `p4/logs/independent-large-raw-final.log` |
| 真实外部函数独立运行 | 1 项通过；真实 helper 输出一次“已发布 Cell：真实外部函数🦀” | `p4/logs/external-call-independent.log` |
| Native 未捕获故障 | 打包除零与正常专项通过；实际 CLI 分别 exit 1 / 0 | `p4/logs/headless-fault-cli.log`、`headless-normal-cli.log` |
| Native 独立 Host 通知推进 | 真正 100k builtin，无绘制/零运行时钟、连续自唤醒通过 | `p4/logs/native-service-fixed-4.log` |

最终 Native 候选快照 `7075a279` 的默认 Cell lib 完整 20 项（含 Native 8 项）通过，
Cell all-targets、打包器 19 项、两项 JSONC launch→task→输出路径验证及全部静态门通过，
证据在 `control/p4c-logs/`。第一次 JSONC harness 已完成配置断言，但在无 HEAD 的导出树内
记录 git HEAD 失败；仅把 harness 改记 tree 后通过，原日志保留，不归为产品失败或省略记录。
三个依赖外部保存夹具的 ignored oracle 没有在本批默认 lib 中执行，既有专项证据另列。

Shared UI 实际包为 20,016 字节、4 个资源、10 个块，content id 为
`blob:0f7fd49025e7d886f9e36831dc50f2dc6dc6c918052304198e14bd718a8e39b6`。
真实外部调用包 content id 为
`blob:95628c102e63ee915f481e1a81eaf1b57d7dd20b664fd793755834fc8684b04e`。
它们来自正式 Memory Project authority 的受控保存夹具，使用真实保存、编译与发布能力；
仍须另验 Desktop 工程的 GUI 保存/发布，以及关闭编辑器后的独立窗口。

首次函数迁移专项 93 项中有 33 项失败，原日志保留。核验 helper provider、统一后端策略并修复
授权缓存后，上述完整 Player 108 项通过，没有把旧失败抹去或以少数专项代替最终整组。

### Editor 完整回归与修复边界

首次完整 Editor lib 结果为 **1303 passed / 50 failed / 42 ignored**，实际测试约 1406 秒，
原始日志 `p4/logs/editor-complete-final.log`。这不是通过记录。失败已按实际状态逐项定位：

- 28 项 Busy fixture：只需要隔离用户状态的测试改用 provider-only helper，防止无关 Recent
  读取与作者激活竞争；保留生产默认和专门的 Recent 测试。scope、hierarchy、scene-drop、camera
  对应整组已通过。
- 4 项生命周期：测试等待器漏服务后台 continuation，补用正式 Controller poll 并消费原 outcome；
  保留原 sequence、nonce、10 秒限时及 Recent fixture。整组 5 项通过。
- 8 项库诊断：真实独立 Host 通知沿用了已过期的时间 epoch。App/Native 在独立服务 turn 开始/结束
  原有预算，帧内仍共用 quota，没有放宽截止或指令上限。诊断 9 项、预算 2 项已通过。
- 公开 Pin/watch 1 项：测试先拒绝已退休 Widget action，再正式同步新投影；保留 stale guard。
  菜单 1 项更新产品文案；SpatialSurface 1 项以正式 active child 迭代核对保留式布局。
- 浮动窗口 2 项：EUI Window 在实际移动/缩放/折叠/关闭时请求布局，修复同帧子区域滞后。
  原 2 项和 Window 模块 5 项通过，空闲输入仍不重复布局。
- deferred 4 项：保留完整身份、attachment shell、ABI 与 before 值证明，仅接受固定 literal
  及正式 Diff 的精确 canonical 镜像；保存后 inactive deferred Layout 等激活才读取一次正文。
  原 4 项和新增正反例通过。真实 publication-handoff 模块 7 项另已通过；首次空 filter 0 项不计通过。
- Material overlay 1 项：实际作者读取从 Busy 转 Ready 后漏发通知，已补一次资格状态回执，真实
  Core Busy→Ready/撤权回归通过。暖组另暴露基础 scalar Draft 被完整异步路径抢走的问题，
  已修复 scalar/full 路由及完整 Draft idle Ready 通知；最新暖组 6 项与真实 Core 资格恢复
  1 项通过（`material-draft-idle-notification-fixed.log`、`material-ready-idle-notification-fixed.log`）。
  原有 5 项断言保留，新第 6 项允许正式同步 Ready 但严格核对原 Begin Arc、完整候选与资格 proof；
  没有延长 10 秒限时。完整 Editor 最终批次另验。

第二次完整 Editor 批次已结束：**1354 passed / 6 failed / 42 ignored**，实际 1303.94 秒，
`p4/logs/editor-complete-after-fixes.log`。6 项分别为 Material Core 3 项测试 Authority wrapper
漏转发新保存读取、函数包 capture 直接取 cursor 时 Busy、Transform 测试后台 settle 超时、
UI Resource form 来源退休。测试 wrapper 已窄补同一真实权威并保留 no_io/计数/取消等 hook；
Material Core 6 项、Draft Preview 8 项、Author Preview 18 项及 Scene Scalar Probe 1 项均已通过。
Capture 使用同一 Session 的有界只读 backoff，并在重开前等待真实读租约退休，整组 4 项通过；
Transform 等待器只过滤经结构化观测确认的展示缩略图 GPU 债务，继续等待真实来源/metadata/cache
读取、作者发布与恢复，原 30 秒不变，整组 7 项通过。UI Resource form 的独立原例通过，
已补真实权威的暂时 Busy 注入：ready、contract、实际 SelectionChanged 三阶段均有效注入，
连同原实际 Command 正例整组 4 项通过（`ui-resource-busy-final-group.log`，实际 18.79 秒）。
完整 context、verified、按钮均可恢复，作者正文/cursor/历史/命令数不变；临时 Busy 拒绝本次只读选择，
未发生永久来源退休。原全量一次失败尚未复现，不能据此归因已确认。Busy 被误报成“已退休”的
反馈已按同次查询错误类别窄修，生产身份/撤权 guard 不放宽；最终文案源码整组 4 项与错误分类
1 项通过（`ui-resource-feedback-final-group.log`、`ui-resource-feedback-classification.log`）。
不能据这些专项覆盖整批失败。后续以受影响整组补测闭合，
不把这次全量记为“最终全绿”；未执行的用例不计为通过。

2026-10-19 最新完整工作区 `cargo check --locked --offline --workspace --all-targets`
已通过（47.65 秒，`p4/logs/workspace-all-targets-scene-borrow-fixed.log`）。迁移包装快照后，
四处测试借用以预取版本、节点或投影拆分，原断言保留；Scene View 的 Effect、Gizmo、
Parameter 三组实际 39 项通过、2 项 ignored。此前 SDK glob 名称歧义及调用方借用编译失败
日志仍保留，不作为成功记录。Scene Frontend 的冻结来源比较曾有 1 项真实语义失败：
无关外层项目修订被计入来源摘要。作者 Adapter 现仅排除冗余外层 PR，完整 proof 内的
PR/cursor/内容/根/依赖身份及 Effect pin 授权校验保持严格；新增来源整组 6 项、原 Frontend
整组 9 项在精确 Core 树 `88c19f08` 均通过，原失败断言未弱化。日志为
`control/shared-core-logs/final-identity6.log` 与 `final-frontend9.log`。

### 实际浏览器 UI 纵向样例

现有 Editor Web（非 P6 Cell Web）已通过正式 UI 操作创建工程及 VBox/Label/TextInput/Button，
Inspector 确认文本后保存；从“测试当前界面”进入真正 UiTest，完成中文 paste、按钮按下/释放、
窗口移动和缩放，关闭测试后作者 TextInput 仍为空。总控已视觉复核运行、缩放、作者未污染截图。
截图在 `p4/screenshots/web-uitest-*.png` 与 `web-after-uitest-author-unchanged.png`；
`p4/web/console-before-read-port.json` 仅记录工具当次日志 API 返回 0 条，不能证明所有浏览器
日志都不存在。该构建在保存目录只读端口修复前完成，冷重开和最新接口后的浏览器回归另验；
中文 paste 也不代替系统 IME 组合输入验收。随后已实际刷新浏览器，通过正式打开项目入口
重开保存工程与 UI，再次 UiTest 从空初值输入；记录为 `p4/web/minimal-ui-acceptance.json`。

### 保存基线合同审查

最终只读审查发现，`SavedPublished` 原读取器使用当前已接受 metadata/主入口，再读取其不可变
保存正文。作者未保存地切换 main、移动、重命名或删除时，可能将两种基线混合；游标不变检查
只能防读取过程变化，不能证明开始读取前不存在未保存 metadata。已沿 ProjectSession 正式
只读端口实现保存 catalog/entrypoints 快照及保存 blob 读取，复用同一 Session 的 published state
和唯一字节读取逻辑，继续核验当前 Principal 权限、Head、取消与恢复状态。Desktop/Web 显式
实现，不支持的 Provider 返回 Unsupported，不回退到 current metadata。主入口、路径、浮动
引用、正文和原始载荷统一来自保存基线；`ConfirmedAuthor` 保持原路。新增 Project 2 项、App
2 项真实权威回归已通过，覆盖保存前后切换、未保存目录改动/删除、当前撤权、取消及读取期间
作者变化拒绝。Project 完整 lib 304 项、运行读取 13 项、正式 Controller 4 项通过，
publication 组 8 项通过/1 项外部归档用例 ignored；Project/Editor/Player 合并 WASM 检查通过
（`p4/logs/saved-port-wasm.log`）。保存基线合同自动化验证已关闭，实际新版发布窗口另验。

### 实际 Native 首轮与用户指定工程

新版 Editor 已通过正式菜单发布 `gui-minimal-ui.cellapp`，独立 `--verify` 通过，
content id 为 `blob:54b1be41e44b0bfb36feafe404433fb63ccba4ba73c49cd1303d0b1f97dac712`。
Cell 新进程实际渲染了 Label/TextInput/Button，总控已复核截图。源隔离、进程环境及操作记录
分别保留在 `p4/minimal-source-quarantine.json`、`p4/gui-cell-minimal.json`；尚以测试代理
最终回执核对，不凭截图文件名推断隔离成功。

首轮真实 AX 暂停操作暴露缺陷：暂停期间 SetValue 未立即生效，却在恢复后回放。已定位到
Native 菜单没有像 Editor 一样立即同步共享 Host 输入门，旧 canonical action 也未在门退休时
清除。已复用正式 `synchronize_gate` 编码修复：Native 立即同步实际 RunState 并拒绝非 Running
AX/剪贴板上下文；共享层在真实非 Running 门转换时退休旧输入，保留任务、安装与已产生传输
报告。共享 AX/Paste 1 项与 Native 容器 1 项已通过。新二进制实际 GUI 按 Running→Pause→Resume→
新输入连续验证：暂停写入不立即生效，恢复后也不回放，恢复后的新 AX 正常。截图
`p4/screenshots/native-cell-pause-fixed.png`，进程/source/cwd/PATH 回执
`p4/gui-cell-minimal-pause-fixed.json`。总控已视觉复核，源恢复逐文件摘要一致。

用户追加要求以 `/Volumes/App/Cell Projects/EngineLesson.cell` 验证第一阶段。总控已建立
APFS 隔离副本 `p4/engine-lesson/source/EngineLesson.cell`，1265 个文件、194,901,223 逻辑
字节、无符号链接；复制前后原文件摘要不变，副本全部文件摘要相同，回执为
`p4/engine-lesson/source-copy-receipt.json`。仅操作副本，不手改原工程或用 JSON 修补绕开
格式/权限错误。验收单列四冲程 UI、曲轴定位、Prefab/动画/特效、相机及声音与冲程匹配，
不能由最小 UI 样例或首帧截图代替。该工程已在正式 Editor GUI 发布约 8.4 MiB 的 `.cellapp`，实际闭包 57 资源/905 块，
content id 为 `blob:b0f056185cdbb2cd32b06574209ed45610db7a31d13c9502778e5efdb6c5b8ef`，
独立 Cell 全部载荷/领域验证通过，副本仍为 Revision 51、Clean。实际新进程在副本隔离后运行，
四个冲程按钮、360° 滑块定位、逐帧增减、持续播放、活塞/相位特效和说明变化已观察；用户明确确认
“声音正常，能与冲程对应”。暂停后角度稳定，停止退休运行树并正常退出；副本恢复与原工程全部
1265 文件摘要一致，记录在 `p4/engine-lesson/runtime-progress.json` 和
`user-original-after-acceptance.json`。首轮滚轮与拖动无相机响应，已定位 Native 未接共享相机输入，
正在复用唯一 Adapter 和全局有序输入仲裁修复，不能将首轮相机验收写为通过。

基础 Audio Demo 已另由 GUI 正式发布并脱离源工程在新 Cell 运行；用户亲耳依次确认
起始铃声+循环背景音、暂停静音、继续恢复、停止完全静音。原始用户确认与运行记录进入
`p4/audio-acceptance.json`，原 QA 工程 152 文件恢复摘要一致。此证明声音生命周期，
不能替代 EngineLesson 的声音与冲程匹配。

### Native、Web 与实际运行的剩余门

新版 Editor 浮动 UiTest 已实际真键入、移动、缩放、缩放后继续输入及命中按钮，关闭后重开为
新空实例；作者文档仍 Clean、TextInput 为空、Undo/Redo 禁用，源文件 52 项摘要相同，记录为
`p4/native-editor-floating-acceptance.json`。系统输入源是 WeType 拼音，逐键只出现 ASCII 而无
候选；工具不能发送独立 Shift 切换中英文，原输入源已恢复。因此真实 IME 组合输入未通过，
不能把 AX SetValue、中文 paste 或编译检查替代该项。

- 新版 QA `.app` 包含构建期固定摘要的签名 helper，属于本机 P4 验收壳，不是 P5 打包产品或
  正式发行签名。最新构建的源隔离、窗口启动/重开、输入/中文 IME/Tab/剪贴板/AX、缩放、停止、
  换包与错误显示仍在验收，声音与截图分别记录。
- 旧版 Editor 的 MinimalUI 已由 GUI 创建、保存并设主入口；
  `baseline/screenshots/minimal-ui-running.png` 仅证明原版路径，不计新 Cell 证据。
- 共享 wasm 检查通过后，现有 Editor Web 实际构建曾先后受 ENOSPC、工具 PATH 和并发源快照
  变化影响。已保留原始错误，清理只限任务自己的缓存，并以 web-dev opt=2、debug symbols=0
  复用当前缓存重建；不改仓库工具链、依赖、debug assertions 或 overflow 检查。
  随后完整 Trunk 离线构建通过（145.4 秒，`p4/logs/editor-web-tools-fixed.log`），包含 Rust 与
  本机缓存 wasm-bindgen 后处理；最小 UI 的实际浏览器保存/运行/冷重开已通过，
  最新保存接口后构建及其它 Web 功能仍需分项验证。这不是 P6 Cell Web 入口。
- 本机 Release 基线仅有旧 Editor 的构建与窗口记录，缺四类作品的统一启动/帧/内存数据。
  小体积、快速启动和流畅性仍是待测目标，不能由空壳体积或离屏 GPU 数据推断。
- P5 项目捆绑、Windows/Linux 实机、正式签名/安装、P6 Web 嵌入及 P7 性能收尾均不由 P4 的
  Native 本机证据代替。P4 实际退出条件全部满足后单独通知用户。

### Editor 包体积追加审查

用户指定旧包在 Finder 根应用精确显示 304,607,868 字节；同一 URL 的逐文件、Spotlight 和
Finder 子目录统计为约 401.89 MB，主程序单文件约 364.46 MB。已确认读取结果冲突，未确认
Finder 的内部失效机制，不能判定用户观察错误，也不能把旧 304.6 MB 的历史文件集合视为已知。
初次新 Dev QA 包约 424.66 MB；按逐文件口径增长约 22.77 MB，包含真实代码及链接符号增长。
未发现双份完整 Host/VM、测试支持、OIDN 或 pathtrace 默认混入；Helper 原包已经存在。

正式 packager 保留旧根目录 mtime 的更新缺口已修复并提交 `42825f44`，17 项 Python 回归通过。
真实签名的小包控制/修复对照均正确报告增长，没有复现旧 Finder 读数，故不把根 mtime 修复
宣称为已证实的 Finder 根因或实际体积下降。同优化 Release 配方的新旧包对照已完成：旧包
87,515,533 字节，新包 92,028,491 字节，增加 4,512,958 字节（约 5.16%）。Helper 和图标完全
等大，主要是主程序增长；最终包 `__TEXT` 增加 4,407,296 字节，其中机器码增加 3,784,064 字节，
`__LINKEDIT` 仅增加 56,496 字节。不能将这份真实 Release 增量再归因于 Debug 符号或根 mtime。
完整 stripped 二进制无法提供逐 crate 精确账单；新增 codec/运行 DTO/发布验证与 Serde 实例化
是后续优化候选，不能按早期 Debug 的重叠估算给这 4.51 MB 强行分摊，更不能删除正式发布
结果的 decoder 核验或既有同步函数后端。作者来源比较修复后，Editor 再按相同配方实际重包
（559.76 秒、exit 0）并严格签名通过，总大小仍为 92,028,491 字节；修前实体已在
`size-audit/pre-identity-fix/` 保留。新回执为 `p4/formal-editor-release-identity-fixed-artifact.json`，
完整构建输入清单为 `p4/source-formal-editor-release-identity-fixed.json`；包内 postbuild HEAD
不能代替含未提交源码的完整输入清单。最终 Editor 已按同一签后主程序身份完成工作台、
Main.eui 作者画布、实际项目运行、终止返回 Clean 工作台及正常退出/新进程重开，详见下文。
原包未改，取证与签名/原子更新证据在 `/Volumes/App/codex/cell-player/size-audit/`。

### 正式 Cell Debug / Release 包（2026-10-19）

已按新增 launch 配置的真实输出目录，使用同一正式打包器生成两种 `Cell.app`。构建缓存为
`/Volumes/App/codex/cell-runtime/native-target`，由已有任务缓存作 APFS seed；不把构建耗时
当作全新缓存构建或程序冷启动数据。两次构建前的 10,853 文件清单逐项一致，digest 为
`f542803f…`，实际构建参数和完整源码清单进入 `p4/source-formal-cell-*-package.json`。

| 包 | 主程序字节 | Helper 字节 | 全包逻辑字节 | 实际阶段 |
| --- | ---: | ---: | ---: | --- |
| Debug | 201,886,992 | 36,899,952 | 239,187,853 | 严格签名、inspect/verify、真实外部函数、EngineLesson 交互/新进程重开通过；用户确认声音与冲程对应 |
| Release | 44,083,264 | 8,934,608 | 53,418,993 | 上述验证及原生菜单暂停/继续、换作品、GUI/headless 输出对应通过；用户两次确认声音与冲程对应 |

Release 较 Debug 少 185,768,860 字节，约 77.67%；这是同源码下构建模式的差异，不能称为重构
本身的体积改善。全包均为 7 文件、单 ARM64，分配字节另记；APFS 分配观察不等于唯一物理占用。
最新正常生产依赖树以 `cargo tree --locked --offline -p cell -e normal` 及
`-e normal,features` 复核，不含 Cell 的 editor/frontend/ProjectSession/compiler/publish、
test-support、pathtrace 或 OIDN；第三方 `cranelift-frontend` 不是 Cell 展示模块。
默认包含 dev 边的另一份 features 日志另留，不混作正式生产闭包证据。
课件为外部 `EngineLesson.cellapp`，8,792,376 字节、content id `blob:b0f056185cdbb2cd32b06574209ed45610db7a31d13c9502778e5efdb6c5b8ef`，
未内嵌到应用包，P5 仍未由此完成。原工程到运行包的差额同时来自闭包/历史与未用资源裁剪及
压缩，不能全部归因于蓝图布局剔除。

初轮 Debug 窗口证据明确分项，`formal-debug/power.png` 实际是 239° 压缩，不能因文件名计为
360° 做功通过。`p4/formal-debug/acceptance.json` 保留已观察的初始、180°、排气、逐帧、停止与
退出结果，以及当时其余缺项；本轮随后已补真正 360°及完整窗口矩阵。Debug 新包已通过自身 Helper 执行真实外部函数，中文输出一次、exit 0；
当前外部样本 content id 为 `blob:bc2d1936a783aa0e6007a48f7b4cad6a6fb61e287a2c4d1a3b95153900e0db11`，
不能混用旧回执中的另一个内容身份。

Release 的正常 LaunchServices 启动已成功，PID、系统 PATH、任务 TMPDIR、实际 cwd `/` 与
源副本不可访问状态分别记录。先前带 app stdout/stderr 外卷重定向的验收启动被 SystemPolicy
拒绝，原始日志证明失败发生在 main 前；去掉该重定向后正常启动，不改变包权限或系统保护。
工具超时、未决动作与直接启动进程正常退出的原始记录均保留，不推断为产品崩溃或成功。
正常 LS 进程的 worker 随后停在文件 `open`；系统日志精确关联同一 PID 的
`SystemPolicyRemovableVolumes` 授权请求，进入 `AUTHREQ_PROMPTING` 后尚无结果，不能写成
已拒绝或已批准。已请求用户亲自处理系统隐私弹窗，并尝试正式 OpenPanel 仅选择同一课件。
不自动增加全盘权限，也不以其 Loading 首帧充当课件运行通过。
随后桌面工具再次明确返回 Mac 锁定，实际交互暂停并已请求用户解锁；后台验证继续。
后台门结束后的最后一次只读桌面检查仍为锁定，因而结束本任务的 Loading 进程并保留原始状态：
精确 PID/路径核验后主动 SIGTERM，进程状态 15，不能写成正常退出 0 或项目停止通过。
随后正式 Release 自身通过 headless 真实外部函数调用：当前 `bc2d1936…` 内容身份、
自身签名 helper 固定摘要 `167e4c3d…`、中文输出一次、Completed、exit 0，回执为
`p4/formal-release/external-helper-acceptance.json`。这项不能替代 EngineLesson 的窗口/相机/声音。
QA 源副本已恢复，原工程和副本全部 1265 文件摘要均与各自初始清单一致，回执为
`p4/engine-lesson/source-restored-final.json`。当时 Native 代码与 launch 配置仍待完整实机门补齐，
未宣布 P4 完成；后续已由本轮真实窗口与听声记录闭合，两个正式包仍可复验。
包与实际运行回执见 `p4/formal-cell-{debug,release}-artifact.json`、
`p4/formal-cell-release-ls-minimal.json` 和 `size-audit/packaging-comparison-live.json`。

### 解锁后复验（2026-10-19）

用户确认解锁后，专职测试 agent 继续使用同一正式包，没有重建或修改程序包。正式 Release
新进程 PID 17921 已实际加载同一 EngineLesson，QA 源再次隔离，实际 cwd 为 `/`，不再停在
系统授权等待。360° 做功、540° 排气、Orbit 改变透视及滚轮改变模型尺度已有真实截图，
总控逐张复核；相机变化时 HUD 和曲轴 540° 保持。压缩 180°、滑块真实拖动到 360°及连续
播放角度跨周期变化已有 AX/指针证据；操作工具的超时与迟到动作另记，未盲目重放。
该批回执为 `p4/formal-release/resumed-acceptance.json`，当时声音、暂停恢复、倍率、
Stop/换作品/重开、Debug 与最终 Editor 窗口验证尚未补齐；后续按下方最终矩阵及人工反馈闭合。
没有用本段部分结果提前宣布 P4 完成。源隔离期间 1265 文件摘要一致，见
`p4/engine-lesson/resumed-quarantine-sha.json`。

独立 P4 退出审查发现原发行许可回归未实际修改 Wasm 摘要。仅在
`player/src/functions/installation.rs` 的 cfgtest 补两项反例：从真实 ZIP 的条目克隆，
分别改变合法 package/module digest，先通过正式 `entry.validate`，再核同 lease 的旧许可
验证与新许可 mint 均拒绝，原条目前后仍可用。原 1 项和新增 2 项整组 3/3 通过，日志为
`p4/logs/installation-digest-final.log`，未改生产逻辑或重包。此 host-free 夹具的正式 profile
限定空能力集合，未冒称另有独立合法能力集合变更测试。逐项退出证据和剩余 GUI 条件在
`control/p4-exit-audit.md` 与同名 JSON 中独立复核。

后续窗口验证已收口，简洁原始矩阵为 `p4/resumed-final-matrix.json`：

| 目标 | 已实际完成 | 进程与结果 |
| --- | --- | --- |
| 正式 Debug | 初始/做功/排气、Orbit、缩放、滑块、三档倍率操作及持续播放、作者暂停保持/恢复、正常退出与新进程重开初始 0° | 19080、19784，均正常 exit 0；压缩与逐帧另有同一正式包上轮证据 |
| 正式 Release | 初始及四冲程、相机/缩放/滑块、三档倍率操作、作者和原生菜单两种暂停恢复、Stop 空壳→另一作品→Engine、新进程重开、GUI 确定输出对应 | 17921、19870、19892，均正常 exit 0 |
| 最终 Editor Release | 隔离用户状态与 QA 副本、Clean 工作台、完整 Main.eui 作者画布、真实项目运行画面、终止回 Clean 作者状态、正常退出与重开 | 19965、19997，均正常 exit 0 |

总控视觉复核了两种正式包的 360°、540°及相机前后图，以及
`p4/editor-final/running.png` 中真实“项目运行·Main.eui”画面。Debug 初期的无效输入来自只切换
工具目标而没有真实激活 OS 前台；正常 `open Finder → open exact Debug.app` 后，
同一 PID/同一坐标成功，未修改程序焦点门。自动化超时、迟到动作与 AX 操作限制均保留；
倍率只验证真实点击与播放，不据不稳定的工具间隔声称精确速度比或 FPS。

确定输出样例使用原真实保存发布的 `external-call.cellapp`（`bc2d1936…`）：正式 Release 普通
GUI 模式不带 `--headless`，实际窗口进程 19892 输出一次“已发布 Cell：真实外部函数🦀”，
正常退出 0，与既有相同包的 headless 输出对应。作者设置只向 Console 输出，因此不要求在
画面显示此字符串。回执及原始 stdout 在 `p4/formal-release/external-gui-final/`。

Editor 用户状态通过正式 `CELL_USER_DATA_PATH` 隔离到任务目录，`CELL_PROJECT_PATH`
仅指 QA 副本。首次启动 harness 错猜 executable 后误开一个无隔离参数的进程，已精确终止，
没有算作验收；改读真实 `CFBundleExecutable=cell_editor_desktop` 后顺序启动验证。
原工程与 QA 副本随后各 1265 文件摘要均与初始一致，差异为空，见
`p4/editor-final/final-project-hashes.json`。Editor 运行区域内部 AX 显示未实现，未声称该项通过。

最后联合工作区 `cargo check --locked --offline --workspace --all-targets` exit 0、76.93 秒，
日志为 `p4/logs/workspace-alltargets-resumed-final.log`。本次没有重跑 Editor 全量或 Player 全量，
不将历史失败批次改写为一次新全绿；受影响整组与新增安装摘要 3 项分列。

### 最终听声与 P4 收尾（2026-10-19）

用户在本轮明确回复三条实际听声结果：首次正式 Release 播放“声音正常，能与冲程对应”；
正式 Debug 片段“听到了，声音与冲程对应”；最后正式 Release 新进程 20022、默认 1×
持续播放再次“声音正常，能与冲程对应”。两种正式包的听声均已确认，未用旧 QA 听声替代。
原始答复、实际 PID 与签后主程序摘要一并写入 `p4/formal-audio-confirmation-final.json`，
`p4/resumed-final-matrix.json` 的两个 profile 已更新为 `human_confirmed_matches_strokes`。
本轮没有另行人工逐步确认暂停/继续/停止的静音变化，不把上述三条答复扩成未观察的听声用例；
既有 Audio Demo 的四步听声与本轮窗口暂停恢复证据仍分别保留。

听声后精确核验正式 Release 20022，正常 CmdQ 退出，Native/launcher 均 exit 0。
临时 caffeinate 已结束，无本任务 Cell/Editor 或临时保活进程残留；QA 副本正常路径存在，
隔离目录不存在，1265 文件摘要一致。收尾回执为 `p4/final-cleanup.json`，源恢复回执为
`p4/engine-lesson/resumed-restored-final.json`；用户原工程始终未写入。

P4 的 macOS 发布文件/Native 运行退出条件现已闭合：真实保存发布、运行数据裁剪、精确版本、
无作者依赖和源隔离运行、两种正式包窗口与冷重开、真实函数许可/撤销/迟到结果、GUI/headless
输出对应和本轮实际听声均有证据。源码功能提交为 `879de366`，本次仅同步最终验收文档。
Windows/Linux 实机、项目捆绑分发、P6 Cell Web 与 P7 冷启动/帧时间/内存预算仍属后续阶段；
P3 更广的 IME/Web 和 Editor 运行区域内部 AX 限制继续单列，未扩大本次完成范围。
