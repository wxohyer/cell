# Native 外部函数专用 helper（M6C3a）

更新：2026-10-17。实现起点 `57695cef`，依赖
[C1 监督器](../../../blueprint_function_wasm/docs/native-process-c1.md)与
[C2 三 profile](../../../blueprint_function_wasm/docs/native-process-profiles.md)。
中心已在 `35d85b7a` 加当前工作树变更上完成正式 App 自动门、Native/Bridge/Web 产品构建
及 macOS manifest/签名检查；三类Web实际运行/冷重开与三类Native首轮/新进程
冷开、三类helper故障、故障后作者恢复及受控清洁环境新进程三profile已完成本机验收；
Linux/UX及完整OS边界继续单列，不据此关闭C3b或整个M6C。
[本版精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md)
区分各次源码/产物身份、原失败和新通过，不将构建替代 Native/Web 或 Linux 实跑。

## 正式执行入口

App 的外部 `cell.scalar.v1`、`cell.buffer.v1`、`cell.typed.v1` Task 默认交给
`cell-function-runner`，复用唯一 `ProcessBackend` / `Supervisor`。App 进程中共享一个监督器，
Stop、新 Run 或更换项目不能重置未完成回收的八 job 门或 `ReapOverdue` 隔离。
Builtin 路由（包括 UI 公开 Number 的 SDK Task）与 Web Worker 保持原入口。
不支持的 Native OS 明确 Unavailable；源码提供 Unix 进程实现，本轮实际验收为 macOS，
Windows 没有进程实现。

`PreparedFunctionLibraries::resolve` 先核验原完整引用、合同与当前 grant。App 从其已冻结的
Project/asset/revision 取完整 48 字节来源、从引用取精确 package digest，且原 module/entry
再核验。原 App 接纳时签发的 `Admission` 跨 typed/buffer 等待移动，启动不续期。
子进程只取得 module/entry/profile/原有界 Wire 与不透明关联来源；不取得 RunSession、
Project、ticket、permit、TypeSource、Bytes issuer、grant 或作者写入入口。没有业务 Host 桥。

完成通知由 C1 在实际 wait/reap 后发布，一次触发原 HostWaker；先完成再注册也通知。
后台 callback 只发送 Host 事件，不重入 RunSession，不轮询 UI、不循环自唤醒。
Paused 的 drain 仅把一次候选放进原 Runtime FIFO，不能自动 Step 或推进 active clock。
满 FIFO 持有同一候选，不再次执行。Stop、Owner 退休和撤权只取消原调用；迟到候选仍经
原 scope/Run/当前 grant 完成门，不能落到新运行。

## 预算与回收

scalar 原结果槽变成跨实际回收和结果接纳持有的父端 guard，App 进程总共最多八槽，
包括退休 Run。模块原始字节上限 8 MiB、控制帧 64 KiB，C1 原八 job 门仍限制执行并发。
这是逻辑驻留上限；不把 scalar 槽的 1 MiB 费用冒充 Wasmtime 私有堆或进程 RSS。

buffer 输入 IPC 的额外峰值有两份：HostCall 与父请求在复制阶段并存，之后父请求与 child
接收值并存。执行信用还包含原 32 MiB guest 池、module sender/child 原始字节及 128 KiB
帧预算。Job 输出 ceiling 从已验证 callable 的 Bytes 约束 checked 求和，至多 16 MiB，
无 Bytes 时最小为 1；helper 的 HostCall 使用同一 ceiling，在 `create_output` 预约前拒绝
超额。输出信用为原精确容量加原结果槽，候选到原 Bytes issuer 后仍持有 guard，直到原
完成门接纳或丢弃。typed 原 36 MiB staging 信用另计 4 MiB 原始 Wire/IPC、原始模块及
128 KiB 帧，并同时附着 execution 与 output 两个 guard。

取消、Stop 或关闭不会提前释放正在后台执行的输入/执行 guard。实际回收后才退款；
候选输出 guard 保持到原完成接纳或丢弃。默认 Run 64 MiB 保持原值，新增真实 IPC 费用
可能使极大 buffer 或并发 typed 明确 Budget；不静默扩大额度。

## 可信发行 manifest

可信组合根在构建 App 时注入 `CELL_FUNCTION_HELPER_SHA256`（64 个小写 hex）。
`option_env!` 将摘要编译进 App，policy 固定 1。运行时不读取同名环境变量、不读项目路径
或 guest 提供的 helper 配置，也不搜索 PATH、Cargo、Rust 或 checkout。

macOS 固定相对主程序为 `../Helpers/cell-function-runner`；Linux 固定为
`../libexec/cell-function-runner`。helper 与其专用父目录不得为软链接。缺 helper、摘要错误、
无构建摘要或不支持 OS 都显式拒绝外部 Task；不回退到进程内执行。目录写权限、签名、
更新发布仍是可信部署前提，路径摘要重验不封闭恶意并发替换的 TOCTOU。

macOS 现有 `scripts/package_macos_app.py` 按以下顺序工作：构建 helper → 复制到专用构建
生成物目录并 ad-hoc 签名/核验 → hash → 注入 hash 构建 App → 原样拷入固定 bundle 位置
→ 写可审计 manifest → 签名外层 App → 完整核验 → 原子发布。不会在 hash 后重签 helper。
受管更新将 helper 和 manifest 当作托管文件，不与旧 bundle 硬链接，失败保留旧包。
该脚本的 ad-hoc 签名不是 Developer ID、公证或 hardened runtime 沙箱验收。

```bash
export CARGO_TARGET_DIR=/Volumes/App/codex/cell/blueprint-function-library/m6/c3a-center/target
export TMPDIR=/Volumes/App/codex/cell/blueprint-function-library/m6/c3a-center/tmp
mkdir -p "$TMPDIR"
python3 scripts/package_macos_app.py --output /Volumes/App/codex/cell/blueprint-function-library/m6/c3a-center/apps --bundle-id dev.cell.m6c3a
```

Linux 实机由 `scripts/package_linux_function_app.py --output` 先构 helper/hash，再注入构建
App，生成 `bin/cell_editor_desktop`、`libexec/cell-function-runner` 与审计 manifest。无签名
机制的 Linux 部署须依赖受管目录完整性，实际系统库/图形依赖仍由发行环境提供。

## 中心回归与清洁环境配方

2026-10-17 中心父端 SDK 错误身份专项 **1/0**，r05 正式 source **2/0**、全部 Task 适配 **38/0/0 ignored**、共享
wasm32 all-targets check 通过；原 Native API 为 backend **8/0**、buffer **6/0**、typed
**4/0**。macOS packager Python 回归 **13/0**。Native 构建与 manifest/签名检查、Bridge
构建冻结、实际 Trunk Web 构建与 dist 检查五门均 exit0。具体 argv、来源与原日志见
[收据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/receipt.json)，这些组不重复累计。

Native 产品 `dev.cell.blueprint.process.m6c3av1` 的签后 helper 摘要为
`d9fefbe50fa640ac3af99d4967ad605cab9b2f8588ce6c80f8f92b0796bc4135`，与 manifest 一致；
签后 App 主程序与 Cargo 签前摘要分别记录。r02/r04 测试 helper 有各自 pin，不互换身份。
`source_equal` 只记录门执行期间的源码稳定，最终产品还保留独立字节、manifest 和签名证据。

历史原红保持：r02 scalar **10/2** 且 Stop 通过；r04 的 APFS clone scalar sequence 为
**11/1**，同 r04 artifact 隔离 Stop **1/0**；r04 全适配 **36/2**，r05 新编译全组
**38/0**。Buffer FIFO 原失败已由 gzip 的实际 Budget 诊断定位到夹具双链资源竞争；改用
轻量 idle invocation 填 FIFO，在原 64 MiB/原期限内保持同候选三次重试、两条输出与
八次真实调用。Stop 旧失败尚未确认根因，外部 cleanup 候选未应用，不宣称修复全局槽问题。

后继 Main cfgtest 清理版在独立 `build-main` 经全部56 workspace 包官方 clean 后重验，
全部 Task **38/0/0 ignored**、正式 source **2/0/0 ignored**。首轮 `-vv` 的39个
Compiling/Running workspace root 均来自 Main，无 workspace Fresh 或错误 root；9084项
源在完整测试窗口不变。签后 v1 helper 原件与缓存副本同为上述 d9 摘要，两处 strict
签名验证 exit0；完整配方、源摘要与压缩原日志见
[Main 重验](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#main-cfgtest-%E6%B8%85%E7%90%86%E5%90%8E%E7%9A%84%E7%8B%AC%E7%AB%8B%E9%87%8D%E9%AA%8C)。

新 C3b 满槽失败有明确 `Budget / cell.wasm.staging` 诊断；仅 cfgtest 等待自己填入的
8个 jobs 实际终态/reap 和槽账本归位，随后 C3b scalar12/0、Main38/0。该新证据不证明
旧 r04 的原因。新增 getter 仅 cfgtest，去除后 native.rs 与 v1 生产输入逐字节一致；
tests.rs 整模块不参与正常产品和 wasm，因此无需仅为此重建 v1 产品。共享 wasm 继承
原 r05 all-targets 结果，本次未重跑；外部生产 cleanup 候选仍未应用。

测试中心首先构建 `cell-function-runner`。测试二进制位于 target/debug/deps 时，macOS 放置
已签 helper 到 target/debug/Helpers，Linux 放到 target/debug/libexec；以**同一份最终文件**
摘要设置构建期 `CELL_FUNCTION_HELPER_SHA256` 后再构建/运行 App 测试。原运行包三 profile
算法文件不改字节，分别设置现有 `CELL_M3D_BUFFER_PACKAGE`、`CELL_TYPED_TASK_PACKAGE` 等真实
artifact 环境变量；复合参数组另需 `CELL_TYPED_PARAMETER_TASK_PACKAGE`，不能用发行 QA
项目后续 rebind 包替代测试硬锁的原包。精确路径、物理包 SHA 和 module/canonical digest
见本版证据。只在编译时设置 helper 摘要，运行时可清空。

现在可直接使用 `python3 -B scripts/run_editor_native_tests.py --target-dir ABS_CACHE
--output ABS_NEW_DIRECTORY --offline` 编排完整 Editor libtest。脚本复用上述生产 helper
构建/签名策略，按 Cargo 实际 compiler-artifact 选择原测试可执行文件，将其复制到本次
`bin/`，同一签后 helper 放到相邻 `Helpers/`（Linux `libexec/`），再清除运行时摘要并执行。
不会更改生产策略或把未固定的测试转为成功；每次输出保留命令、原 returncode、stdout/stderr 文本日志及
二进制 hash。默认 `headless-runtime` 与单测试线程，已 ignored 的测试仍不自动执行。
具体本轮修复前后结果见 [R32 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-regression-r32.md)。

```bash
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --test real_process_profiles -- --test-threads=1
cargo test --locked -p cell_blueprint_function_wasm --features native-process-profiles --lib process
cargo test --locked -p cell_blueprint_function_wasm --test native_backend --test native_typed --test native_buffer
cargo test --locked -p cell_editor --lib application_runtime_host::function_tasks::tests -- --test-threads=1
cargo test --locked -p cell_editor --lib application_runtime_host::function_tasks::capture_runtime_tests -- --ignored --test-threads=1
cargo test --locked -p cell_editor --lib application_runtime_host::function_tasks::buffer_tests -- --ignored --test-threads=1
cargo test --locked -p cell_editor --lib application_runtime_host::function_tasks::typed_tests -- --ignored --test-threads=1
cargo check --locked -p cell_editor --target wasm32-unknown-unknown
python3 -m unittest discover -s scripts -p test_package_macos_app.py
python3 scripts/check_docs.py
git diff --check
```

原 App 回归覆盖单次执行、FIFO 反压、Paused 回执、Stop、Owner、revoke 与 late 结果；新增
实际 helper 一次完成通知、迟注册通知，以及小 Bytes 合同在 output allocation 前拒绝。
测试中心还须运行真实 App 三 profile，验证原运行授权/来源、运行后停止仍能继续编辑；
helper crash 仅导致对应 Task fault，编辑器仍可用。构建或测试不得代替窗口验收。

发行验收须把整包复制到新 codex 目录，从该目录以 `env -i PATH=/usr/bin:/bin HOME=...`
直接启动主程序；此 PATH 不包含 Cargo/Rust，工作目录放空目录，运行机器不需要 checkout。
记录 scalar、buffer、typed 的 PID/退出、精确输出及暂停/停止/反压证据。对另外两个包副本，
分别删除 helper、修改 helper 一字节，启动后必须可编辑并在外部 Task 明确 Unavailable。
原签名包完整 `codesign --verify --strict`；破坏包是故障测试副本，不能称签名仍有效。

Scalar Web 已在18127的 C3a v1 新 dist 实际运行并冷重开复跑通过。Root 正式打开旧
WebM6CaptureQA（同 ProjectId），保留首次无 main 的 NotFound，经 SetMain＋保存建立
基线后全局 Run 输出 `Web M6A：声明业务错误已捕获`。reload、正式重开和重新授权后再次
运行完成；两轮 Stop 后均为原3节点/3连线，保存反馈 `no changes to save`。实际页面 DOM
精确绑定本版 JS/WASM，截图、产品绑定与运行范围见
[Scalar Web 证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#scalar-web-%E5%AE%9E%E9%99%85%E8%BF%90%E8%A1%8C%E4%B8%8E%E5%86%B7%E9%87%8D%E5%BC%80%E9%80%9A%E8%BF%87)。

Typed Web 也已在18125正式打开 WebTypedReleaseQA 并完成首轮与同 ProjectId 冷重开复跑，
包摘要可见前缀9155be816ce1、2函数。两轮均输出 `Web typed：发行包导入后编辑成功`，
Stop 后原3节点/3连线、保存无变更；本次未设 main 或编辑作品。Typed 页面独立 DOM 与
v1 库存核验、截图见[Typed Web 证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#typed-web-%E5%AE%9E%E9%99%85%E8%BF%90%E8%A1%8C%E4%B8%8E%E5%86%B7%E9%87%8D%E5%BC%80%E9%80%9A%E8%BF%87)。

Buffer Web 已完成首轮和同 ProjectId 冷重开复跑、Stop＋Save 无变更。当前 WebBufferQA
作者基线为8节点/9连线，额外 Print/Format 节点保留；旧6节点历史不适用。首轮无 main
错误保留，正式 SetMain＋保存建立运行基线属于有意作者变更。Inspector 的当前输入前缀
`Cell Bytes wxohyer` 与实际 Console 对应，图文本未改；可见转录不冒称 Unicode 字节校验。
[Buffer Web 证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#buffer-web-%E5%AE%9E%E9%99%85%E8%BF%90%E8%A1%8C%E4%B8%8E%E5%86%B7%E9%87%8D%E5%BC%80%E9%80%9A%E8%BF%87)
保留首轮、输入输出对应和冷重开终态，三类 Web 本轮实际运行/冷重开均通过。

Native三首轮已在原签后v1产品完成：Scalar/Typed/Buffer分别自然completed，实际Console
输出与各自proof对应；5份完整Query、本session的history/cursor、Stop和最终validated空Diff
Save均独立核对精确。Typed/Buffer的正式SetMain发生在运行基线之前，是有意作者变更。
Scalar还完成正常退出旧进程后同bundle新进程冷开：PID63745、新instance1edf15b6…，完整
Query与原基线相等。跨session cursor的session UUID变化单列，不宣称它跨进程身份不变。
Buffer机器完整Query只证明作者输入精确全宽中文串，Console仍为Root实际截图/proof，未作
机器Console字节读回。详[Native运行证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#native-%E9%A6%96%E8%BD%AE%E5%8F%8A%E4%B8%89%E7%B1%BB%E6%96%B0%E8%BF%9B%E7%A8%8B%E5%86%B7%E5%BC%80%E5%AE%8C%E6%88%90)。

Typed/Buffer也已完成同新进程正式冷开和新Run；Stop前自然completed由run-observe证明，
实际Console截图来自完成Stop后查看原Run日志，finish复用该Stop receipt不重发。
Typed两次show无runtime面板的UX仍pending，Stop后恢复查看不等于已修复或证明丢注册。
AudioXrun INFO的Run字段为空，另列全局日志，不能说全应用无日志。

Missing helper产品故障已完整验证：Buffer实际Run在UI显示
`cell.wasm.helper_unavailable: helper missing/unreadable`（Root截图/proof，非Bridge原文读取），
完整Query/history/cursor、Stop及最终validated空Diff Save保持。Root临时移走原helper的
受控窗口后finally恢复同signed bytes、d9摘要与原模式，helper/bundle strictverify均0且未重签。
[故障证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#native-helper%E6%95%85%E9%9A%9C%E7%9A%84%E5%8E%86%E5%8F%B2%E4%B8%8E%E6%96%B0%E5%A2%9E%E8%AF%81%E6%8D%AE)
分列实际故障与恢复。tamper先前仅机器failure/Stop及恢复已证，锁屏期间缺UI原文/图；
crash首轮未捕获child、未发信号且正常完成，closed_not_accepted，不算crash成功。

后继libproc轮已精确核child67519/PPID63745/startidentity并仅一SIGKILL；原Run实际host诊断、
Stop/完整Query/history/cursor/finalvalidatedSave及原helper双签恢复均机器核定。该机器时点UI与继续编辑仍pending，未替代旧pswatch负结果，当时Native完整接受case数仍7。另有4项指定源码
read-deny/正向对照真实通过，但不是App运行/物理无checkout证明；旧脚本/proof摘要与仅改
TMPDIR后的未执行新脚本分列，见本版[发行读取对照](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#%E5%8F%91%E8%A1%8C%E7%8E%AF%E5%A2%83r01%E8%AF%BB%E5%8F%96%E5%AF%B9%E7%85%A7%E7%9A%84%E5%8E%86%E5%8F%B2%E6%97%B6%E7%82%B9)。

Root随后解锁，在原PID63745/原Run保留的扩展Console确认tamper为
`cell.wasm.helper_unavailable: helper digest differs`；crash为
`cell.wasm.process_protocol: input transport failed`。crash分类child crash同时依据精确child
SIGKILL receipt，UI代码不改成Unavailable。两个journal已complete，原Query/history/cursor、
Stop及finalvalidatedSave再核精确；原pending/psnegative原字节保留。后继recovery7phase和cleanPATH/source-deny新进程验收另有真实闭环，未以本轮Query/Save代替。

后继Root完成7phase正式作者恢复：唯一Print String标题改名/恢复恰好两Command，完整
prepare review与accepted Diff相同、cursor0→1→2、history0→1→2、最终语义恢复；逻辑reopen
不冒称新进程。初生成检查器漏聚合投影的首红与修补、draft_active已知失败/Escape后的新
operation均保留，已接受作者Command没有重发。Buffer PR30→32/D53→55为有意作者变更。

Root再以PATH=/usr/bin:/bin、emptycwd、codexTMPDIR、同38cef已知源码根read-deny启动新
PID85011/instance3fa76e71…；launcher=inspection=三case实际pid，受监督原session最后正常
exit0。Scalar/Typed/Buffer均真实complete，Query/history/cursor/Stop/Save精确；Buffer仅Root
复核三header变化无semantic。r02实际4读取对照不覆盖r01，r01启动未见存活instance/无exitcode
保留negative。该验证仅已知两源码根不可读，不称源码物理不存在或完整sandbox；详情见
[最终恢复与受控运行](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md#%E6%95%85%E9%9A%9C%E5%90%8E%E6%AD%A3%E5%BC%8F%E4%BD%9C%E8%80%85%E6%81%A2%E5%A4%8D%E4%B8%A4%E6%AC%A1%E4%BA%8B%E5%8A%A1%E4%B8%8E%E9%80%BB%E8%BE%91reopen)。

历史TCC/锁屏/pending逐时点保留。Linux实机与Typed面板UX/声音观察未扩写为通过；Web图数
与保存clean、Root实际Console截图均不冒称机器Unicode字节读取或完整跨session历史相等。已通过构建、签名与回归不代替这些项目。OS 探针现有 CPU/NPROC 局部
结果不代表此版安装了完整限制；本版没有 RSS watchdog、硬内存上限、完整后代回收、
FD 白名单或完整 OS sandbox。内核不可中断回收的 `ReapOverdue` 边界继续保留。
