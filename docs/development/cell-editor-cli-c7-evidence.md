# Cell Editor CLI C7 发行与平台验收记录（本轮macOS限定范围完成）

## 当前状态与来源

当前源码为 `/Volumes/App/codex/Cell-editor-cli/c7/source`，私有snapshot746358f7只作隔离，
不是验收提交。构建/运行使用source-build-diagnostic冻结：compiler2514+82实体、full Git
10934，registry2244b455…；最终两安装包、受影响Native正负例与final payload managed update
均已有Root独立复核。旧a47 OS14/Recipe及旧missing诊断缺口保留原窗口，不倒填新结果。

**C7本轮macOS限定交付范围已验收完成**：最终包安装/迁移、受影响Native及helper正负例、
final payload managed update与G0/G1 installed GUI同Run交互/作者纯度/正常退出均已核。
代码与本轮文档按同一C7独立阶段提交交付，实际提交身份见Git。X1/X2、Developer ID公证、
Native pending-start Cancel、实际OIDN SDK与完整RSS等未验项进入后续milestone，不计通过。
此前私有副本的10篇Markdown收口发生在构建与Native QA结束后，修改前逐项匹配冻结
清单；原full10934到runtime_end零漂移。本次Main只在已完成C6的7aafe父基线上三方整合
C7自有文档并补最终GUI结果。产品source_receipt与旧freeze/binary不修改，后续文案不冒充
已在构建输入中。

| 已核事实 | 当前证据与限制 |
| --- | --- |
| package 脚本 | `scripts/package_cell_editor_cli.py`，SHA a5525e7527e6d88eed12bb92bf634825e830dd122bfe2bd791e4051310452fb3 |
| pure 测试脚本 | `scripts/test_package_cell_editor_cli.py`，SHA 29266f2cfd8a3b453fc074cdaae37559d436a63e86dd6b190d3bf2b0d8ca59ec |
| 当前脚本回归 | Root在本combined源码执行pure17：17通过/exit0，原四文件before=after；`/c7/root-pure17/result.json` 与 test.log。两installer仍a5525e/29266f；该窗口registry为d33f2f，后来的C6手工审计追加不回填为当时SHA |
| 历史 pure14 | `/c7-prep/test-package-cli-pure-14.json` 只对应 e71dfd9c/7b162eeb 两旧脚本；旧 pure10 不与之相加 |
| 历史测试范围 | signer/verifier/mover/sync/build doubles；三 rename mover 只模拟最终状态，不证明真实 OS 原子交换 |
| reader 修订审查 | `/c7-prep/validation-prep/deployment-reader-quality-handoff.json` 保留旧/新 SHA、静态 AST/py_compile 与未执行项 |
| 平台 probe | `/c7-preflight/platform-probe.json` 仅 Darwin arm64/targets/工具存在性；Linux/Windows runtime_validated=false |
| 冻结与检查清单 | 新 `/c7/source-build-parent-complete-freeze.json` / source-build-parent-complete-inputs.json记录父Busy修与父QA target补齐后的物理输入；final-busy-parent-complete-freeze.json保compiler2514+82。旧两次freeze保历史，未来文案不回填本次build指纹 |
| 阶段 | 本轮macOS限定安装/Native/managed-update/installed GUI范围完成，代码与文档同一独立阶段交付；未验项另列 |

## 格式与依赖审计决定

部署文件以固定名称、真实 managed_by 和整数 schema_version=1 识别，没有 schema_id。
精确 reader/writer、128 KiB strict JSON、两代码文件、helper-policy、来源字段与权限边界见
[安装合同](cell-editor-cli-distribution.md#部署-manifest-的实际格式边界)。临时 lock/owner.json
只记 pid/output，不是额外作者或执行协议。当前格式登记以逻辑 ID `cell.editor_cli_deployment` / fixed_role / 空 Rust type 纳入该文件，
不新增 wire schema_id。针对明确 .py owner 新增指定 producer 的 AST 整数版本字面量检查；
原 Rust 规则不变，Python reader/writer 手工 codec 审计不冒充 Serde 自动扫描。新增后 87 family /
89 Rust header，原 86/89 保留为基线事实。自测覆盖真实单/双引号 producer、错误 int/bool/float、
注释/字符串/其它和嵌套函数、重复 producer/key 与坏语法；不宣称 Python 数据流证明。

本轮没有依赖声明变化。`workspace_dependencies.py --check` 会调用 Cargo metadata，受本轮
禁止 Cargo 的范围约束未运行；以全部 Cargo.toml、Cargo.lock、workspace-policy 与生成图逐字节
对照输入 snapshot 证明依赖输入未变。该继承检查不冒充新 metadata 解析/构建或平台验证。
文档、格式与diff的实际日志及输入哈希保存在新source-build-parent-complete-freeze；
本轮不重复Cargo metadata。后续validator可独立补fresh metadata；纯测试和实际OS门另列。

## 最终候选身份与实际门禁

| 门禁 | 当前状态 | 必须绑定的证据 |
| --- | --- | --- |
| 源码静态 | 本轮检查结果见冻结清单 | HEAD、Git tracked/untracked、物理资源、mode/type、完整 SHA 与检查日志 |
| 当前部署脚本纯回归 | pure17通过，只有编排double | Root实际result/test.log；保持a5525e/29266f身份，不将17与历史14、checker18或不同feature累加为独立总数 |
| Native CLI/helper build | 通过两final profiles，原helper-first/pin与输入身份已核 | --locked、本机 host/profile/features、签 helper→pin 编 CLI、编译 registry 与 source 前后窗口 |
| macOS 签名/发布 | 通过ad-hoc安装与原OS/final update范围；非Developer ID/公证 | 真实 codesign/排它 create/exchange/fsync；ad-hoc 不等于公证/Developer ID |
| 安装/整体迁移/源码不可用/PATH 无 Cargo | 通过final有界作者/冷开及Root deny/catcontrols；非全domain或嵌套helper sandbox | 同包全 SHA、cwd/env、源码访问限制与真实功能，不只 --version |
| 真 helper/缺失/篡改/错 pin | 通过final真实成功与三typed negatives，6原Popen0 | 正式 source/digest/显式 grant、child/reap/output、拒绝位置与作者不变 |
| managed update/rollback/cleanup | 旧a47 OS14与新final payload 02分窗通过，不重标fault来源 | old/new 完整树、OS 阶段/错误、stage/lock 与原包可运行性 |
| GUI attach/承诺端到端 | 已核最终App0af8/installedCLI97e，sameRun物理click/即时AX/Pause/Resume/Stop、formal纯度/20文件/原wait0 | exact App/CLI/source/Host startup/方法/回执与生命周期；不以 headless 代替 |
| Linux | 实际未验证 | 本机 helper/CLI/build/renameat2/运行，不推断 Darwin 结果 |
| Windows | 脚本拒绝，产品实际门未验证 | 不以 TCP、Wine 或模拟 helper 替代 |
| pathtrace/OIDN | 旧a47 Recipe已actual；新2244未重跑Recipe，实际OIDN SDK未验 | 独立 feature/输出/SDK/实际执行；前阶段证据不作为已安装产品通过 |
| 阶段交付 | 本轮限定范围验收完成 | 代码与验收文档按同一独立阶段提交，实际提交身份见Git；不虚构未来SHA |

每个失败须保留原命令、输入、stage、OS/typed 错误、是否安装、完整 old/new 树摘要与
child/credit/stage/lock。不能将异常当 NotInstalled、将 rollback 失败写成旧包完好，或把
installed cleanup failure 写成未发布后自动重试。manifest 不能批准函数、换 pin 或清 sticky quarantine。

配套[发行合同](cell-editor-cli-distribution.md)与[逐项矩阵](cell-editor-cli-c7-acceptance.md)
记录本轮已验收交付范围与明确未验项，不宣称全平台发行通过。C6父修复仍是C6能力，
不把exact1回归或已有Native窗口计为C7安装/运行通过。


## 父Busy修正后的当前构建输入

Root已按c5b-busy-parent-correction/manifest.json guard带入三个生产文件与原测试；
父阶段memory-first-authoring exact1通过，初次test脚手架E0308仅Ok包装修正，原失败保留。
本C7只合相同三处manual审计：same immutable Port读Busy最多九次、保原取消与固定输入，
不whole-export/refreeze或写retry，非Busy立即返回；worker原SourceLease预检与既有poststage/
final-install保candidate策略不变。无新family/header/freeSerde，deployment/fixed-role与
Python AST checker仍原字节，仍87family/89Rust headers，不重跑未改checker完整自测。

当前full Git指纹/编译map/82实体与检查见source-build-busy-freeze，旧source-build-freeze与
source-freeze及其输入文件不覆盖。pure17只证明原a5525e/29266f编排double，d33执行registry
不换成这次父审计SHA。该冻结时新打包/安装/运行仍待，后来实际见末节；GUI/未验平台限制保持；
后续验收文案不会倒填为当前build输入，不能据父exact1宣称C7发行通过。


同窗口Root补齐已在C5b正式built/run的父readonly target
`app/cell_editor/examples/package_versions_qa.rs`（ea35a937…），proof为
parent-qa-helper-correction.json；不是C7新功能/producer或Python格式变化。当前compiler2514、
full Git10934，旧input-only busy capture与旧freeze均保留。此前format/依赖检查复用，
没有因helper-only copy重跑Rust测试/构建或完整scanner自测；当前物理source/resource新哈希
重新捕获，文档小调整只做必要docs/diff，不冒称给QA helper新增实际运行证明。


## 已安装a47窗口与新诊断修复的界限

原a47 package的R3/R4、Recipe及实际OS14验证保持各自原binary/manifest/source身份；
`validation-results/root-os-case-review.json`为Root独立重读14个实际OS case结果、hash与
assertions，沿原生产发布函数执行，记录安装/拒绝/update/rollback/清理分类，并保留之前
QA夹具unexpected，不把它改写成当时通过。它们不是这次诊断投影新包已运行的证明，
更不是Linux/Windows或Developer ID/公证通过。两个installer/Python AST checker原字节未改。

`missing-helper-observation-review.json`保留原installed缺失helper Run的running/tasks1→
completed/tasks0、fault=null/faulted_instances0、无diagnostics字段。原任务错误在原Runtime
bounded诊断里，整实例错误阈值未达时可以合法完成；旧wire不足以指认helper rejection code，
不能因state完成或没有Print反推具体拒绝已证。旧负例raw/已安装包不热改、不回填typed诊断。

Root按c6-diagnostic-parent-correction/manifest.json old/new SHA guard带入两Rust路径；
原有Reply manual audit追加原diagnostics_total与4096诊断窗、明确snake_case RuntimeError.kind、
nullable原LibraryCallError.kind/code<=256及完整typed DebugScope/Source IDs。message/field/
path/reference/private values脱敏，原All-frozen-assets授权、VM状态/阈值/driver fault不变；
两个新增nested json!仅构造原error/library元信息，没有free Serde/new envelope/version/
debug grant/capture或operation。C6真policy→VM exact回归已1/0/0、2514输入零漂移，初始
四处test GraphData E0609仅字段修正保raw；该审计时新pack/runtime尚待；后来的最终新包实际在下节另列，不回填当时状态。

新 `source-build-diagnostic-freeze.json` / source-build-diagnostic-inputs.json冻结当前full Git
10934输入，final-diagnostic-registry-freeze.json保compiler2514+82。旧parent-complete冻结、
a47包及其OS14/R3/R4/Recipe证据不覆盖。后续已按Root范围补实际diagnostic三negative与
success/control及新payload managed-update-02；因installer/checker无变不重复14项
安装逻辑。这些后续实际单独绑定最终包，不把既有exact测试或旧包通过当新包成功；未来结果文案也不
倒填为本次构建前输入。


## 最终2244安装与受影响Native验收

build-final-qa/root-installation-review.json核两包manifest、4份交付代码SHA与4项签名，
实际registry2244b455217478fd1ce6a1d8063ba6472c416cd519724794c2404ca6ca6878fc。
author默认features=[]；runtime-render显式[oidn,runtime]，不是消除Editor默认传递依赖。

| 最终交付 | CLI SHA-256 | helper SHA-256/编译pin |
| --- | --- | --- |
| install-final/author | bfd84667836566658d52aaadce284ea60051253e9707e04ed98dd10098e91ce1 | bbece94abf83b167f29757f521fabbd7f135da850d3ad98d1fc476868999e0fd |
| install-final/runtime-render | 97eac6f5c742f081e14085dd949ddf688555c49436c098ebabc321f74c462606 | 0adf8a822f9d2d38d79e1d0e350ebd2c3a6954bd44bf96651524abc6f380197f |

产品manifest的source_inputs_sha256（构建source receipt摘要）为529af49225872ac60fb2a581a78bc0a8a42eeb7b7fe2e030e9980845ab3df435；
独立full-input freeze使用其自身canonical-row算法，二者不互换。Source full10934到
runtime_end无漂移，Root原始记录及runtime review已核；本次10MD随后修改不追写该receipt。

qa/installed-final-runtime-01/final-runtime-summary.json与root-final-runtime-review.json记录：
最终整包迁移、包外cwd、PATH=/usr/bin:/bin:/usr/sbin:/sbin且runtime期间无Cargo。
R3所有作者serve/client在同Root deny profile下，source/cache catcontrols确实拒绝；正式
Blueprint属性prepare/apply、一次Save与cold完整snapshot/文件相等。Root另在
root-final-author-review.json独立核8字段（除明确新Host context）及schema/PR/docrev逐字节
对照通过。一次pre-admission Busy后仅做有界新读，不盲重放作者写；范围非所有domain/
profile或嵌套helper sandbox。

R4用最终relocated原helper和显式原批准，观察C6_GUEST_OK原screen/console各一次，
真实active_jobs1/owned_credits2→0，revoke、sameRun Stop/Close、作者query/status/files保持。
有限guest可能自然结束，不把非零早期观察当Stop当刻kill证明。三负例missing/tampered/
wrong-signed-pin均原同Run诊断host/unavailable/cell.library.helper_manifest，typed scope/source
完整、private text/field/path脱敏，重复observe不增诊断；CLI和作者状态保持。错pin helper
本身签名有效且manifest改为其hash仍不能授权。原a47缺诊断raw只证明当时gap，不追写PASS。
六原Popen实际wait0、endpoint清空；Native Cancel因未观察sequence未发送，不填成功。

## final payload managed update与历史限制

qa/final-managed-update-02/summary.json及root-review.json实际验证已签author→runtime-render
payload：原生产发布入口EXCL1、SWAP1都实际返回，两次installer/help exit0，最终代码全
字节/签名及source receipts相符，原输入包不变、stage/lock清理；不是semver升级、再编译
或项目/GUI/helper执行。01 QA TypeError在发布前失败，02仅修QA，原失败现场保留。

旧a47 OS14仍是原14case/原payload窗口；postpublish rollback与installed cleanup failure
由QA故障注入触发而调用真实OS路径，不能伪称新payload重跑14项或真实磁盘坏损。
旧a47 relocated Recipe inspect/render保项目完整镜像，但2244新包未重跑Recipe实际；
OIDN只是feature/构建，未加载SDK/执行降噪。Linux/Windows、完整RSS/loader/driver上界、
Native pending-start Cancel未验。后来的G0/G1实际GUI窗口见下节，不回填为上述Native
窗口执行过GUI；本轮macOS限定交付范围完成，代码与文档同一独立阶段提交。

## 最终installed CLI与精确App的G0/G1闭环

真实GUI来源为`qa/installed-final-gui-01/final-gui-api-summary.json`，Root已独立核
同目录`root-final-gui-review.json`并亲看两张截图。本窗口installed CLI SHA为
`97eac6f5c742f081e14085dd949ddf688555c49436c098ebabc321f74c462606`、registry2244…；
GUI为C6最终诊断App，main SHA为
`0af8aa76fcc56e9acd5740d8e453a78ff421a7dd696d609dc486efa99513c8de`、registry7d3…。
App另行构建/验签，不是installer重发GUI；两端保各自真实身份，不能称相同binary。

精确startup instance为`20306fb1-6042-4a58-ae1b-dd94941566e9`，原Popen PID81464；
installed CLI的TestUi和原物理输入都作用于同一Run
`bprun:01a1569e-80bb-7282-9bac-93fe3b9fa274`。本最终窗口fresh一次物理click按钮未遮挡
右侧，原即时AX出现`C6_UI_ACTIVATED`，原记录为screenshots/run-immediate-click.ax.txt。
Root查看两张截图；Button/Label重叠仍是夹具布局限制，截图本身不冒充短暂marker，
不抹掉旧C6 GUI首click仅surface focus的历史，也不为GUI原RunObserve捏造Headless channel。

同Run Pause两次active_seconds均为48.497179644，Resume后为49.162050081，再Stop。
formal完整author query/status前后相等、运行时作者文件保持；无作者操作/Save/grant。
正常CUA CmdQ后原Popen真实wait0、endpoint空/退休，完整closed项目20文件字节镜像相等，
App/CLI前后SHA保持。这补齐本轮G0 installed GUI attach与G1承诺链的GUI leg，不以
headless/pure/image替代GUI；前述六个Native Popen与本GUI Popen分列，不混成一次执行。

原source-build-diagnostic冻结和产品source receipt维持原字节；该full10934来源已用于
实际build/Native QA到runtime_end零漂移，后续文案收口不倒填进旧构建指纹。本次Main
仅按父`7aafe089412b1ecc9e1c8042e733afc2cfce2d51`合入C7自有delta；C4/C5a/C5b f45a/
C5c858c/C6的实际closeout与原失败保持，不整份覆盖私有旧source。

## 本轮范围以外的后续milestone

本轮仅验收所列macOS ad-hoc包与限定功能链。X1 Linux实际构建/helper/renameat2/运行、
X2 Windows平台与连接、Developer ID/公证/跨机Gatekeeper、实际OIDN SDK/降噪、Native
pending-start Cancel、完整RSS/loader/driver上界均未验，不能填PASS。C7未实际触发sticky
quarantine、有限guest也不证明Stop当刻child仍跑或kill；私有Debug、物理音频、Headless
GPU presentation等仍按产品能力明确限制。后续按矩阵相应条目另立milestone，本次不新增
测试或扩大承诺范围。代码与本轮验收记录按同一C7独立阶段提交交付，实际身份见Git。
