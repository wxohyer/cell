# M3A 数值扩展验收

2026-10-14，分支 `codex/blueprint-function-library`，基线 `8c7583c2`。
M3A 数值扩展已完成实现、相关测试、真实双宿主执行和 Native/Web 作者冷重开。
[验收收据](receipt.json)绑定本阶段源文件与精选证据；完整日志、QA 项目、应用和 Web
产物位于 `/Volumes/App/codex/cell/blueprint-function-library/m3/numeric/`，下文称 Q。

## 实现与契约

SDK 支持 i8/i16/i32/u8/u16/u32 和 f32。窄整数的固有范围来自真实 Rust trait，
与声明范围取交集；转换使用 TryFrom，不截断或回绕，alias 和 tuple 遵循同一规则。
f32 声明 `number32`，运行仍携带 Number(f64)/Value::Float。共同适配执行有限性检查、
binary32 舍入、再次有限性检查、负零归一，再检查声明约束；边界本身不舍入。
默认值、Native/Wire/VM 输入输出、静态记录和摘要使用相同规则。

原 Number binary64 语义不变，ScalarValue/Wire/raw 版本仍为 1；raw 的 Number32 字段
使用新增 tag 4。独立内置库 `org.cell.numeric` 提供七个函数，标准库六个函数身份不变。
应用按完整库身份、冻结 exact reference 与完整签名授权，不按同名函数回退。

## 真实 guest 与自动化

真实 Rust fixture 提供六种整数、f32 舍入/相加/默认值与有界输出。Native Wasmtime 与
真实 Chrome Worker 使用同一 module digest 各完成 31 个向量，包括端点、越界、alias、
精度舍入、subnormal、负零、溢出、错误类型与输出约束。最终源码重建与被测模块逐字节相同。

模块 digest 为 `sha256:b0fa40a83156a1b03fe351aa7ec17b29d6663202aaf55b049a0443aac408955b`，
374293 字节，零 imports，无 start，memory 最大 512 pages。未放宽既有 profile。
[双宿主汇总](numeric-guest-evidence.json)、[模块与源码核对](numeric-byte-proof.json)和
[Native](native-guest-report.json)/[Web](web-guest-report.json)原始报告分别保留。

| 验证 | 结果与 Q 原始记录 |
| --- | --- |
| SDK、宏与 static WASM | 76 通过；`sdk-tests.log` |
| 定义函数契约 | 23 通过；`definition-tests.log` |
| fixture raw/Native 合同 | 1 通过；`fixture-final-tests.log` |
| 数值专项最终复验 | 4 通过；`numeric-final-tests.log`；与前述测试有重叠 |
| 内置应用目录与实际调用 | 5 通过；`app-numeric-tests-final.log` |
| 正式作者 Command、稀疏 Diff、Undo 与重开 | 4 通过；`editor-author-tests-final.log` |
| Blueprint / Runtime | 139 / 152 通过；`blueprint-runtime-tests.log` |
| Chrome 实际 Worker Cargo harness | 1 通过、0 跳过；`web-test.log`，显式 `--include-ignored` |
| Native 应用与 Web Trunk | 通过；`native-package.log`、`web-build.log` |
| 环境、文档、格式、依赖、fmt、diff | 通过；对应最终门禁日志 |

Web 的 14 个坏输入在请求预检拒绝，15 个接纳、2 个真实输出约束失败；结束后 active、
queued、preparing、prepareQueued、staging 均为零。记录的是 31 个向量的不同受控结果，
不将预检拒绝伪称已执行 guest。测试默认显式忽略，因为需要已构建 artifact server；本次
启动服务器并使用 `--include-ignored` 实际执行。两个探针临时服务器已停止。
GUI Web 实际 HTTP 产物和磁盘逐字节一致，见[HTTP 核对](web-http-proof.json)。

## Native GUI 与正常冷重开

通过原生保存面板创建 Q/`NativeNumericQA.cell`，正式菜单创建 `New Blueprint.bp`，
Palette 添加“32 位浮点舍入”。默认值为 `0.10000000149011612`，输入 0.3 后确认值为
`0.30000001192092896`；Undo 恢复默认，Redo 恢复确认值。创建 Print String 并手工排布、
连接 BeginPlay→Print.exec 与 Round.result→Print.In String；实际输出确认值。

最终应用 build 为 `cell_editor 0.1.0:346775328:1791948329692160929`。通过应用菜单正常
退出 PID93822，确认退出后由相同构建的新 PID94344、实例
`22398bef-cae0-4fb9-9487-81c65393e4b7` 冷重开原项目。完整正式作者查询前后逐值相等，
包含身份、Pin、连接、来源、覆盖值、布局、PR10/doc7 和 clean。再次实际运行输出相同值，
Run 短 ID `e0414a9ea1a5`，停止后完整查询仍相等；host trace 确认 present 成功。
见[Native 正常冷重开证明](native-cold-reopen-proof.json)。

早期候选进程有一次退出原因未完整观察，且期间 GUI 布局已变化，未将该对旧样本记为正常
冷重开或完整相等。最终采用上面的受控正常退出和完整查询样本。输入控件仍有焦点时的
Undo 操作不能代表 Project Undo，验收已将焦点移回画布后使用正式 Undo/Redo；未改输入或渲染路径。

![Native 正常冷重开后作者参数与真实输出](native-final.png)

## Web GUI 与新页面冷重开

实际 GUI 创建 IndexedDB 项目 `NumericWebM3A`，完整 ProjectId
`project:01a138b0-171e-7f83-8ddb-61fb33d4585c`。正常确认 0.3、画布焦点下 Undo/Redo、
创建 Print String 与两根手工连线、实际运行输出和停止均通过。默认视口为 1710×896，
没有调整视口。已确认错误快捷键造成的临时无效文本，使用 Web 正常 Ctrl+A 完整选择后
重新确认；无效 draft 没有被作为作品成功状态。

原页面1849944310关闭后，新页面1849944317与新 WASM 实例重开同一完整 ProjectId。
三节点、两连接、相对布局与确认值恢复；资产短 ID 均为 `7b4ea9ff6bad`。再次实际运行，
Run 短 ID `daf825f743af`，输出 `0.30000001192092896`，停止后作者图保持原样。
见[Web 冷重开证明](web-cold-reopen-proof.json)。这里核对 GUI 可见字段、连接与运行，
没有声称完整 Web 作者 JSON 比较或重启整个 Chrome。

![Web 新页面重开后作者参数与真实输出](web-final.png)

## 后续范围

M3A 的门禁已通过。本阶段没有实现 Bytes，没有以数值 guest 的双宿主探针冒充其 Editor
文件导入 GUI。M3B Runtime Bytes、M3C buffer Host/真实压缩、M3D 作者双端闭环继续实施；
整个 M3、M4 和 M5 尚未完成。
