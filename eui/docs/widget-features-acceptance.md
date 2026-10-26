# 控件按需编译验收（2026-10-26）

状态：8 项可选控件、独立 Native/wasm 矩阵、消费方、打包脚本与 Web 代表性交互已验证；
新 Native 全量候选取得用户人工通过回执。旧作者 fixture 和历史文档门失败单列，
没有把局部通过扩称整工作区全绿。
开始基线为 `2e51aa6ccb6c41af9aec10ba4317a5ccc9b8f499`，分支 `cell_app`，开始时工作区干净。
本轮生成物统一位于 `/Volumes/App/codex/eui-widget-features-20261026`，
使用仓库 Rust 1.99.0、现有 Cargo.lock 和 `--locked`，未升级工具链或第三方版本。

职责、feature 清单、生产依赖和构建/打包使用方法见[按需编译合同](widget-features.md)。
独立测试 agent 执行所有 Cargo 与运行验证，下面只按实际取得的证据更新，
不把源文件行数、模块被 cfg 或成功编译等同于包体积、内存及窗口验收。

## 编译与自动门

环境检查通过，所有可选功能按**独立 Cargo invocation**验证，没有把 Editor / Showcase
放进 EUI 最小门，也没有通过 dev-dependency 偷开完整控件。

| 门禁 | 已取得结果 | 证据 |
| --- | --- | --- |
| EUI Native / wasm | 各 11 组：default、none、八项单开、all-widgets，共 22 组全部通过 | `matrix.json`、`native-*.log`、`wasm-*.log` |
| 每项单开 / 全量注册表合同 | 9 组、18 项通过；关闭标签消失，纯作者和真实构建均明确提示所需 feature | `contracts.json`、`contract-*.log` |
| EUI 默认完整测试 | 1091 通过、0 失败、8 既有专项忽略 | `default-tests.log` |
| EUI all-widgets 完整测试 | 1294 通过、0 失败、9 既有专项忽略 | `all-widgets-tests.log` |
| 最后 Select 字形对齐复验 | default / full 各 1 项通过；关闭颜色控件仍验证普通 Select | `select-default-final.log`、`select-full-final.log` |
| 最后映射复验 | default / full 各 1 项通过；启用和关闭时仍复用同一 tag 归属表 | `mapping-minimal.log`、`mapping-full.log` |
| Player 最小 UI / 全量 | 15 / 18 项通过 | `player-ui-tests-final.log`、`player-all-tests-final.log` |
| Player functions + ui | 多项式 target 4 项通过；再加 math-formula 的正向分支 4 项通过 | `polynomial-minimal-final.log`、`polynomial-formula-final.log` |
| EUI 开启但 Player 未开启的反例 | 1 项通过，准备阶段提前拒绝，提示 Player 所需 feature | 独立 `ui,eui/color-picker` 日志与 `identity.json` |
| 默认 Cell | Native / wasm 检查通过，默认二进制实际构建成功 | `cell-default-check.log`、`cell-default-wasm.log`、`cell-default-build.log` |
| 当前格式 Cell 正式包 / Host | 默认 lib 60 通过、12 既有专项忽略 | `cell-default-lib-tests.log` |
| Editor / Showcase | 显式全量 Native / wasm 检查通过，Showcase focused 4 项通过 | `editor-showcase-*.log`、`showcase-focused.log` |
| Console arena | 独立 Native 检查通过，仅显式启用 Inspector | `console-native-final.log`、`console-tree-final.txt` |
| 共享 UI 适配器 | 最小 7 项、显式全量 11 项通过 | `consumer-minimal-tests.log`、`ui-eui-full-tests.log` |
| 应用组合控件 | 默认 lib 316 项 + integration 19 项通过 | `consumer-minimal-tests.log` |
| UI 作者本轮 BorderBeam | 3 项通过，保留原属性 Command / Diff 路径 | `editor-full-focused.log` |
| macOS 打包脚本 | 45 项通过，包含 5 项新功能参数与回执回归 | `package-script-tests.log` |
| 工作区依赖边界 | 通过 | `workspace-dependencies.log` |

完整测试总数与后续针对复验分别记录，不重复相加。默认缺少对应 feature 的测试不参与编译，
完整用例在 all-widgets 下保留；没有为减少测试数字删除控件或降低有效断言。
普通 Select 的真实字形/箭头对齐仍在 default 执行，仅 ColorPicker 紧凑样式分支随其 feature
开启；最后这 1 项 default / full 针对复验与前述完整测试计数分列，未重复相加。
schema 确定性回归在最小门继续运行，验证 49 基础标签加实际启用的可选标签，全开 59。
忽略项延续原字体、故障注入和专项性能门，本轮新增的 feature 合同均实际执行。

最后只读审查补齐两处遗漏，并由独立测试复验：Console 生产确实使用 Inspector，
其多窗口是 OS Host 能力，因此只启用 inspector，不误开 EUI floating-window；
Player 多项式测试的公式验证随 math-formula，而不是把 ui 当作公式必然存在。
后者在公式关闭/开启的两组 target 中分别 4 项通过，保留全部数值与文本断言。

生产依赖树分别保存为 `cell-default-tree.txt` 与 `player-ui-tree.txt`；八个可选控件与
all-widgets 均未由默认 Cell / Player UI 的依赖偷偷启用。
本轮没有升级工具链、修改 Cargo.lock 或引入新第三方版本。

## 本轮实际运行

### 全量 Native

`CellWidgetFeatures.app` 位于证据根，bundle ID 为 `dev.cell.widgetfeatures.qa.20261026`，
本轮新实例 PID 32541，直接打开 BorderBeam 页。Native 可执行文件 SHA-256 为
`60d66673060b20f1932e62904c6c02f5ae4fb9cd17d511c2b76b0f8570300688`。
程序已经本轮构建、签名、启动，没有把前一轮 BorderBeam 的人工回执冒充本轮结果。
Native AX 先前已证实可能长时间阻塞，本轮没有重复调用；已向用户请求核对
BorderBeam 与 ColorPicker / DatePicker / TimePicker。
用户明确回复：**“这些控件显示和交互均正常”**。该回执计为本轮独立人工验收，
不冒充自动 Native 点击、AX 或截图证据。

### 全量 Web

本轮新 Trunk 产物从 `http://127.0.0.1:18129/` 提供。Wasm 为
`ui_showcase-6088e17787cd889f_bg.wasm`，SHA-256 为
`494a89bcb693d525c3df8716301101dfb162dfbef74e33fbc04099a3e1347b51`。
独立测试 agent 使用真实浏览器和标准输入操作；Canvas 无控件 DOM / AX，观察基于截图和可见坐标，
没有以源码能力或点击指令发出代替实际结果。

已实际观察 BorderBeam 两时点位移、内部文本输入和按钮计数、Light 换肤后内容保留；
DatePicker 打开日历并选择 2026-10-25；ColorPicker 打开弹层并选择预设；
TimePicker 打开面板、选小时并确认，保留值为 14:30:56。截图为证据根 `web-*.png`，
包含 `web-beam-a/b.png`、`web-beam-content-light.png`、`web-date-open/picked.png`、
`web-color-open.png` 与时间控件操作截图。自有浏览器完成验收后关闭，用户 Native 窗口保留。

### 最小 Cell 与旧内燃机包

本轮默认 Cell Debug 二进制 SHA-256 为
`04e1eddfe4fceb9d8fbe226723b3b5802192936972fcd7c5c5469b2947c083bf`。
独立构建与当前 codec/包加载/Host 单测通过，不将它们称为窗口或声音验收。

额外尝试既有 `/Volumes/App/codex/cell-player/p4/engine-lesson/published/EngineLesson.cellapp`，
文件 SHA-256 为 `fe183b163ac39562540ec18c53fa714c63dd2bf39dda04a45c994b4517ddc0f3`。
`--inspect` 和 `--headless` 均以退出码 1 拒绝：`ui_runtime: missing field plot_curves`，
发生在旧发布包 DTO 解析阶段，尚未到控件 feature 准入。原始结果为
`engine-inspect.log`、`engine-headless.log`。本轮未修改该 codec，也未放宽解码、改写旧作品或
将旧包错误称为 EngineLesson 实际运行通过；需要按当前格式重新发布后再作课件验收。

## 暴露的基线缺口与范围

默认消费方测试中，ui_editor lib 100 项通过；后续
`constructor_compound_authoring` 的 5 项旧 Session fixture 失败并中止该次整库命令。
显式全量的 MathFormula 作者文件也有一项正式 Session 用例因同一原因失败。
这些 fixture 在开始 HEAD 调用已经停用的 `ProjectResourceSession::create/open`，
生产入口明确要求 owning writer guard / domain registry 和 `create/open_with_domains`。
证据为 `baseline-fixture-evidence.json` 与原始失败日志。它不是 memory-first 或 widget
feature 开关问题；本轮只为测试添加所属 feature 门，没有迁移作者会话、放宽断言或修改生产 guard。
因此不能声称 ui_editor 默认整库或全工作区全部通过。

全库文档检查仍有两条先前已核实的 ca75 历史绝对路径断链；本轮链接未报告新错误。
Rust fmt 与 diff 空白检查通过，最终原始日志及退出码写入 `identity.json`。

本版交付证明按需编译和能力闭包，不提供 Release 安装包 MB、GPU 开销、启动时间或内存降幅。
未用 Debug 二进制体积或代码行数推算这些收益；发行体积比较应在同平台、同 profile、
相同 helper / 资源 / 签名设置下分别独立打包精简和全量再测。

Native / Web Showcase 候选构建之后补了可选标签归属 API 和 Player 准备能力检查；
对全量 Showcase 已观察的控件交互没有行为变更。最后还补齐三处直接 EUI 依赖的
`default-features = false`，其生效功能集合与当前空 default 相同。
这些窗口产物只作为对应候选的 QA 证据，不声称等于最后提交逐字源码重建的发行产物；
最后能力闭包由映射、Player 最小/全量及刻意 mismatch 回归另行验证，身份保留于 `identity.json`。
