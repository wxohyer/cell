# EUI 整库维护验收（2026-10-26）

> 状态：源码、自动门禁与最终包身份已验证（UI 前端两条基线失败保留）；
> 用户已独立确认代表性 Native 显示和交互正常。CUA 自动读取阻塞的事实独立保留。

## 范围与基线

本轮维护范围为 `eui`，整理中文文档与核心类型、公开方法和关键流程注释，
并对少量已审查的失效传播与真实未使用代码进行独立清理。
`eui_components` 与 UI 前端仅作为受影响调用方验证；没有扩大到应用架构迁移。

开始基线为 `1479253e8e32a3eba5e949c52dbe28a742e24213`，工作区干净。
生成物统一位于 `/Volumes/App/codex/eui-library-cleanup-20261026`，缓存复用
`/Volumes/App/codex/cell-player/target`，使用 Rust `1.99.0`、现有 lock 与 `--locked`。
环境检查和 LFS 实体化已通过，完整记录见证据根 `logs/environment.json`。

开始时只读复核上一阶段实际日志：EUI lib 1007 通过/7 忽略、组合控件 lib 318 通过、
UI 前端 lib 201 通过/2 个基线失败/1 忽略。这些是此前证据，不代替本次最终源码验证。

## 注释等价与授权代码变化

使用输出目录的独立 `proc-macro2` 词法器建立全部 228 个原 EUI Rust 文件的
精确提交基线。普通和嵌套注释不进入真实 token 比较；源码 doc-comment 生成的属性单列，
显式 `#[doc]`、`#[cfg]`、字符串/rawstring、字面值、生命周期及其他 token 保留。
文档中 fenced Rust doctest 代码独立抽取和比较。7 个词法器自检通过，工具与结果为
`token-audit/`、`audit_tokens.py` 与 `tokens/baseline/report.json`。

允许真实 token 改变的生产文件仅有：

- `src/widgets/dropdown.rs`：hover/press 的纯视觉变化不再请求布局，开关与浮层几何保持原路径。
- `src/widgets/message.rs`：Loading 旋转和 hover 只重绘，消息增删与到期仍更新真实几何。
- `src/widgets/date_picker.rs`、`src/widgets/date_picker/interaction.rs`、`src/widgets/text_input.rs`：
  内嵌输入复用已有解析样式入口并明确样式所有权；颜色只重绘，输入排版失效向父级合并，真实布局集中执行。
- `src/widgets/input_number.rs`：删除未使用的 `estimate_text_size` import。
- `src/font.rs`、`src/font/manager.rs`、`src/font/backend.rs`：删除已审查的无调用包装及未读取字段；
  保留形状数据字节累加的 `checked_add` 溢出校验。

独立新增 `tests/library_contract.rs` 为行为回归，不计作注释等价。
冻结后词法审计覆盖 228 个原有 Rust 文件及新增回归；真实 token 差异仅上述九个生产文件
及新增回归，其他源 token 一致。既有 Rust doctest fenced 代码无差异
（该基线源注释没有 Rust 可执行 fenced 例子）；报告为 `logs/token-audit-final.json`。

## 已完成的小范围回归

既有控件过滤回归 DatePicker 26、Dropdown 9、Message 8 均通过，日志为
`logs/date-picker-focused.log`、`logs/dropdown-focused.log` 和 `logs/message-focused.log`。

`tests/library_contract.rs` 的五组真实保留场景回归已通过，原始日志为
`logs/library-contract-final.log`（最终 5 通过；仅另去掉测试自身两处 Copy 类型冗余 clone）：

- Dropdown hover、按下、移出和外部释放均零 layout、无 Opened/Closed；匹配点击产生原动作和真实浮层。
- Message 旋转确实更新 mesh、悬停只绘制；显式关闭更新几何并保留原 Closed 身份。
- DatePicker 颜色主题变化零 layout、同主题 mesh 复用；字体和字段高度变化重排真实字形与控件几何。
- DatePicker 的未确认输入、焦点与 IME 位置跨主题保持，Escape 恢复原日期。
- Message 动态新增、到期事件身份、空 bounds 和浮层移除正确。

首轮测试输入与阶段计数假设错误的原始日志保留：任造低对比度主题被正式校验拒绝；
Dropdown 开浮层和 Message 到期的后交互几何不能仅由一个阶段的 `layout_passes` 代替，
因此对应测试检查真实动作、bounds 与浮层拓扑。纯视觉零布局断言保持。

## 最终自动门禁

命令、退出码与耗时分别记录在证据根 `final-command-results.json` 和
`supplemental-command-results.json`，完整原始日志位于 `logs/`。

| 门禁 | 最终结果 | 证据根相对路径 |
| --- | --- | --- |
| 词法等价/授权例外 | 九个生产文件及新增测试单列，其余 token 相同；doctest 代码无变化 | `logs/token-audit-final.json` |
| EUI all-targets，builtin | 41 个测试二进制，1247 通过、0 失败、9 忽略；所有 bench targets 完成 | `logs/eui-all-targets-smoke.log` |
| EUI doctest | 命令通过，实际 0 个测试，不扩称执行过文档示例 | `logs/eui-doctest.log` |
| rustdoc 内部链接 | `-D rustdoc::broken_intra_doc_links` 通过，EUI 文档告警修后消除 | `logs/eui-rustdoc-final.log` |
| Clippy all-targets，builtin | 正常退出，未加 `-D`；已有类别告警保留 | `logs/eui-clippy.log` |
| 新回归最终复验 | 5 通过；该测试文件 Clippy 无新增告警 | `logs/library-contract-final.log`、`library-contract-clippy-final.log` |
| eui_components lib | 318 通过、0 失败 | `logs/components-lib.log` |
| UI 前端 lib | 201 通过、2 个已复现基线失败、1 忽略 | `logs/ui-frontend-lib.log` |
| wasm32 | `eui`、`eui_components`、`ui_editor_frontend` 检查通过 | `logs/wasm.log` |
| 正式 Showcase Native 构建 | 通过，未以其他应用代替 | `logs/showcase-build.log` |

首次 all-targets 运行包含自定义 debug benchmark 的默认 120 次采样与 30 次预热，
不属于本轮维护的性能目标。此前功能测试无失败；主控明确授权后只终止本任务拥有的
`layout_slots` 子进程，保留未完成日志 `logs/eui-all-targets.log`（exit 101）和
`default-benchmark-interruption.json`。随后完整命令使用现有配置
`EUI_BENCH_SAMPLES=2 EUI_BENCH_WARMUP=1`，所有断言、数据规模和 benchmark target 保持，
525.095 秒正常退出。Criterion smoke 有 15 个 Success；自定义 bench 也打印最终 cache/采样统计。
没有修改 benchmark 实现，没有将 debug 采样当作性能提升结论。

UI 前端两条失败与此前精确复现的基线相同：
`layout_icons_are_specific_and_aliases_keep_their_semantics`（ColorPicker 图标）和
`runtime_capacity_rejects_host_write_and_rolls_back_input_without_partial_events`。
本轮不声称 UI 前端整库全绿。

初轮 rustdoc 发现 redundant explicit link 和 `Box<dyn Widget>` 未加代码标记两条文档告警，
仅修正文档后补跑最终严格链接门。最终仅保留 vendor `harfrust::shape` 警告。
Clippy 正常退出但不为清警告扩大生产范围：EUI lib 初轮报告 89 条，类别主要为
`clone_on_copy`、`collapsible_if`、`unnecessary_mut_passed`、`manual_is_multiple_of`、
`chunks_exact_to_as_chunks`、类型复杂度和参数数量等。
10 条编译期 `dead_code` 位于保留的字体 backend 方法/实例/边界、字形布局诊断元数据及
`heap_bytes`、测量诊断载荷、生成 Unicode 表；保留理由见[维护记录](library-maintenance.md)。
本次新增测试两条 `Theme: Copy` 冗余 clone 已仅在测试中清除并针对性复验。
没有运行 `clippy --fix`，没有为清零改动领域行为，也未做旧基线 Clippy 逐条差分。

## 最终 Native 包与工具受阻记录

正式入口为 `examples/eui/ui_showcase`。冻结源码构建后制作独立 ad-hoc 签名应用：

- 应用：`native/apps/Cell EUI Cleanup QA.app`。
- bundle ID：`dev.cell.eui.cleanup.qa.20261026`。
- 可执行 SHA-256：`d8494b4d58307f854b95344e86dc4d029f09496c8000a4928db65dbc03d98a8c`。
- 参数环境：`UI_SHOWCASE_PAGE=general`，未通过打开对话框定位。
- 构建时全部 EUI Rust 文件 hash、dirty diff 与签名后二进制见 `native/identity.json`。

首次后台启动 PID41640 后续已不存在，未取得其退出原因，不推断为崩溃或工具导致。
随后使用正常前台运行会话 `51598` 启动相同包，实际 PID43354 已确认存活，stderr 为空。
CUA `getState` 在 1.64 秒内返回唯一 bundle `isRunning=true`。
上述事实只证明进程启动存活，不能代替窗口呈现、交互和视觉。

CUA 对应用路径的只读 `getApp` 自动附带完整 AX 读取，配置 30 秒超时仍持续挂起，
646.5 秒后被主控中断；按已确认运行的 bundle 做一次只读绑定仍挂起，70.6 秒后被中断。
尝试的 JavaScript 15 秒竞争超时也未约束工具的自动 AX 输出。
检查确认两次均未得到可用 app 对象，因此没有合法绑定可用于轻量截图。
至此停止重型读取，没有绕过工具保护使用 OS 注入，也没有发出任何 UI 输入。
原始错误和实际进程状态记录在 `native/process-and-tool-status.json`。

本代理没有 Showcase 新截图，也没有通过 CUA 执行主题切换、按钮、输入、弹层或滚动。
随后主控向用户发出针对当前“Cell EUI Cleanup QA”的人工验收问题，明确要求核对
Dark/Light 切换、按钮、文本输入、下拉弹层和滚动；用户独立回复原文：“显示和交互正常”。
该回执确认了本轮独立最终包的上述代表性 Native 显示和交互，来源为用户人工操作，
与自动 Scene 回归及 CUA 的零输入/无截图事实分别记录。
不将此回执扩称为 57 个控件的全部状态矩阵或 Web 浏览器验收。
旧 Alignment QA 应用与项目没有被本任务操作、关闭或覆盖，也没有拿旧截图替代新包证据。
Web 本轮仅 wasm 检查，没有浏览器实际运行。

## 交付复核

最终验收文档更新后，`cargo fmt --all -- --check`、`python3 scripts/check_docs.py`
（919 Markdown，含仓库相对链接）与 `git diff --check` 均通过。源码与包 hash 区分生产源、
后续测试/文档变化；其中新增测试两处冗余 clone 清理不会改变已签名 Showcase 运行逻辑。
本轮可报告自动门通过（UI 前端两条已复现基线失败单列）和用户人工代表性 Native 确认；
CUA 读取阻塞未解除，不声称取得自动 GUI 操作或截图证据。最终包及进程保留供用户查看。
