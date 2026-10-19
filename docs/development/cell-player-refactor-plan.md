# Cell 共享运行层与发布格式分阶段重构计划

状态：用户已于 2026-10-18 批准实施，P5 的 macOS 项目独立应用本机验收已完成，Windows/Linux 待实施；各平台进度见[实施记录](cell-player-implementation-progress.md)。实施起点：`cell_app` / `14fb6ae1`。
本文件执行[设计方案](../architecture/cell-player-and-release-design.md)，冻结决策见
[ADR-0032](../adr/0032-cell-player-and-runtime-package.md)，实际证据与阶段状态见
[实施记录](cell-player-implementation-progress.md)。

## 1. 交付目标与完成定义

最终交付覆盖：Native Cell 打开发布文件；项目与运行器一起分发并自动启动；同一运行层编译为
WASM，在网页点击后运行与切换作品；按项目能力裁剪且具有实际启动、帧时间、内存和体积证据。
三模式必须共用执行、绑定、资源身份、任务取消和错误语义。只完成空入口、编译或一张首帧截图
均不能结束该重构。

用户已确认本版只做光栅渲染：pathtrace 仅保留扩展占位，排除光追实现、OIDN、专用资源准备与
发行依赖；Native 文件播放、项目独立应用和 Web 的验收范围一致。

每阶段一个可独立解释和回退的提交；范围过大的阶段按下列子阶段分别提交，不将数千行迁移挤为
一个提交。实现、相关测试、真实运行/视觉验收、文档同步完成后再提交，提交说明使用中文。
每阶段记录提交基线、使用的构建、命令原始输出、验证数据和未完成项。

## 2. 施工规则

- 保留现有 Project/Command、作者历史、保存、固定版本和权限语义；运行状态不写回作品。
- 数据模型先划归所有者，再迁调用方。兼容 re-export 仅转发唯一实现，阶段退出时清理过渡路径。
- 不拷贝第二套 ApplicationRun、RuntimeUiInstance、RuntimeSceneState 或函数执行器。
- 制作侧编译器仍属于作者工具层；独立播放器不依赖编译器、ProjectSession、editor 或 frontend。
- 新的运行 DTO/容器实施时同步格式登记、codec 测试、依赖政策和生成图；当前提案不提前登记。
- 平台差异只留在窄 Adapter；共享改动同时做 Native 和 wasm 检查，Web 真实运行从纵向样例开始。
- 使用锁定工具链与依赖；EUI 构建前按[验证矩阵](validation-matrix.md)检查 LFS 实体化。
- 可控构建、日志、QA 项目、下载、截图、应用包放 `/Volumes/App/codex/cell-player/` 的阶段目录；
  需要版本控制的证据按仓库规范保存。不得把作者源工程移动成测试夹具或覆盖它。
- 新失败先保留日志/复现再修复；门禁受环境限制时完成其它验证，明确保留未验证项。

## 3. 阶段依赖

```mermaid
flowchart LR
    P0["P0 评审与基线"] --> P1["P1 类型所有权与纯编译"]
    P1 --> P2["P2 共享应用运行骨架"]
    P2 --> P3A["P3a UI 运行迁移"]
    P2 --> P3B["P3b Scene/资源迁移"]
    P3A --> P3C["P3c 函数/平台接入收敛"]
    P3B --> P3C
    P3C --> P4["P4 发布文件到 Native 闭环"]
    P4 --> P5["P5 项目独立应用"]
    P4 --> P6["P6 Web 嵌入"]
    P5 --> P7["P7 性能与最终收尾"]
    P6 --> P7
```

依赖图表示验收顺序，设计与独立验证可并行。P3a/P3b 写不同领域文件；公共 Host 的改动由一个
负责人整合。P5/P6 共用协议与验证向量，不各自修改容器语义。性能计量从 P0 开始，并非到 P7 才优化。

## 4. 各阶段工作与退出条件

### P0：评审、冻结边界与基线

输入：本方案经用户审阅。完成职责/依赖清单、运行字段保留表、产品平台矩阵和可复现样例。

- 冻结新模块路径、`.cellapp` 名称、精确 Header 布局、各 DTO codec 身份与 ABI、content_id 投影、
  变体选择规则、取消/错误合同以及初始读取预算。
- 逐项记录当前 SourceMap/名称/稳定 ID 的运行使用方，不把“可能可删”标记为已可删。
- 冻结四个性能样例：最小 UI、UI+音频、3D+动画、外部函数；另外用专项夹具覆盖共享行为、
  UI 资源组合、Prefab、固定旧版本和动态资源选择。
- 用当前编辑器 Release 执行样例，记录版本与数据摘要；定义机器、分辨率、缓存、网络、采样次数。
- 核实 macOS、Windows、Linux、Web 的现有平台能力，尤其 Native helper；确定每个目标的验收设备。
- 以基线给出首帧、可交互、帧时间、内存、体积的项目预算和回退阈值，再开始性能验收。

退出：用户批准的设计决策和基线可复现。新 ADR/边界文档在批准后登记；尚不能用新平台目标代替
已有事实。预计提交边界：一份正式设计决策与基线证据，不包含运行行为迁移。

### P1：类型所有权、只读资源契约与纯编译

拆成 P1a/P1b/P1c 三个提交，防止 UI/资源变更掩盖蓝图编译差异。

| 子阶段 | 工作 | 验收 |
| --- | --- | --- |
| P1a 蓝图 | 提取 `blueprint_compiler` 和普通节点语义转换；消除临时 `BlueprintEditor` 包装；明确运行 DTO 与最小来源 | 相同作者输入生成语义等价程序，现有节点/函数/类型/绑定错误位置一致；compiler 无 Project/Widget |
| P1b UI | 抽 `cell_ui` 的稳定 ID、纯作者模型/校验与发行 DTO；拆开 EUI 注册表描述、作者转换和运行物化 | UI 保存正文与身份不变；布局/Slot/资源组合转换一致；编辑命令仍由原 Adapter 执行 |
| P1c 资源 | 提取 `cell_resources` 中立只读源、来源证明、CPU 缓存/预算；隔离 Project 读取适配 | 同内容缓存不绕授权；不同来源身份不混淆；失败/取消/最后引用回收保持预算 |

P1 不引入新的作者文件版本、不批量重写工程。领域运行 DTO 可以先定义内存结构，发行 codec 在 P4
随完整验证一并接入。新 `cell_ui` 不直接依赖 EUI 的 Widget/Project；必要的 EUI 合同由只读适配器
投影。`cell_resources` 不伪造 ProjectCatalog，编辑器由原 Session 给出受授权来源。

退出：新所有权的逆向依赖检查通过，现有调用方全部使用唯一实现；Native/wasm 编译和相关领域
测试通过，编辑器保存/重开与实际布局预览验证通过。临时重导出清单有明确删除阶段。

### P2：共享 Player 生命周期与纯 Blueprint 纵向样例

新建 `cell_player`，提取 ApplicationRun、实例安装、失败回滚、Host 分发框架及结构化输出。
输入拆成 RuntimeDescriptor、RuntimeAssetSource、PlatformServices；不接收完整 ProjectSession
或作者 PreparedRunInput。编辑器提供冻结/授权适配，菜单和图试跑政策保留在上层。

所有运行入口同时切换到迁移后的唯一 ApplicationRun 编排，先用纯 Blueprint 样例验证共享层。
UI/Scene 尚未迁出的 Host 通过 app 侧桥接实现共享 Host 接口，注入同一 Player；不能保留旧版
ApplicationRun 作为 UI/Scene 的另一运行循环。桥接代码属于 app，不使 Player 反向依赖编辑器。
P3 迁移 Host 后删除桥接。测试用的 fake Host 不是产品路径。

退出：Editor 的纯图运行/图试跑使用 Player，输出/错误/任务与基线等价；切换页签不影响运行；
停止、取消、失败、迟到结果、资源退休验证通过。独立无窗口 Host 可执行同一 RuntimeDescriptor。
UI/Scene 尚未迁移的状态明确列出，不宣称全项目运行已完成共享。

### P3：UI、Scene、函数与平台服务共享

#### P3a：UI 运行

迁移 RuntimeUiHost、RuntimeUiInstance、运行物化、子界面/Slot、输入和 Focus/IME/Clipboard
租约；编辑器运行区域通过窄接口提供 viewport。作者画布、Inspector、Palette、选区与 Draft 留原位。

退出：真实应用验证 UI 布局、点击、输入、中文 IME、Tab、滚动、嵌套资源、公开 Slot、动态挂载、
隐藏/关闭/重开与焦点退休；运行改变不污染作者默认值/历史。运行 UI 依赖闭包无 ui_editor/frontend。

#### P3b：Scene、资源与呈现

迁移 RuntimeSceneHost、RuntimeSceneState、只读 SceneRenderSource、动画/效果/音频绑定和运行
Surface；领域快照不再以 `scene_editor::SceneResourceSnapshot` 为公共运行输入。
GPU 呈现只读当前帧；模拟由 Player 推进，Gizmo、观察相机作者偏好、预览辅助线留编辑器。
本阶段只迁光栅运行呈现；pathtrace 留 Unsupported 占位，不迁光追执行或降噪流程。

退出：真实 Native/Web 样例验证 Scene/Prefab、相机、TRS/Active、Animator、灯光、材质、效果、
音频与暂停恢复；动态实例/切场景失败不留下半实例。截图和声音验收分别记录；GPU/CPU 资源释放
及缓存复用验证通过。未支持组件保持明确拒绝，不能用迁移新增占位实现。

#### P3c：函数后端与双入口收敛

提取内置函数注册、同步调用/Task 驱动、取消和完成交付；复用既有 SDK、Native helper 与 Web
Worker。用窄 wake/clock/policy 接口替换 App/EUI 特定回调；不把作者 Session 授权证明放进运行数据。
共享 Host 接收统一运行授权窄接口，原编辑器授权通过 app 侧适配接入；发行来源的政策在 P4c 实现。
Editor 的 UI 测试、场景预览、正式项目运行均接回同一 Player；来源 stale、断点 UI 留编辑器。

退出：既有 scalar/buffer/typed/同步函数支持矩阵逐项回归；授权撤销、截止、child crash、Worker
终止、错误捕获、预算和晚到完成不回归。编译器、发布器使用的合同目录来自相同执行注册。
此时 `cell_player` 的所有支持功能都不依赖 editor/frontend/cell_project/app；删完过渡执行路径。

### P4：发布格式、制作端构建与 Native 文件运行

建议分为 P4a 容器与领域 codec、P4b 发布构建、P4c Native 产品闭环，各自提交。

- P4a：实现 `cell_release` 的头/清单/索引、范围 Reader、none/deflate、预算和完整性；各领域
  实现运行 DTO codec。载荷读取边界与解码边界分层，正式登记新格式。建立固定黄金向量：
  重压缩/块重排/嵌包移动/符号变化保持 content_id；入口/DTO/变体/来源改变使其变化；
  伪造 content_id 即使同步重算 manifest_sha256，reader 仍拒绝。
- P4b：实现 `cell_publish`，沿最后保存基线冻结入口、静态/显式动态依赖、编译和资源转换，生成
  `.cellapp` 与发布报告；用正式 reader 完整重读验证后交付。dirty 作者状态保持原状。取消不写
  半文件，目的输出通过暂存和原子替换发布；源基线冲突不偷偷改用较新内容。
- P4c：让 `app/cell` 打开外部发布文件，显示加载状态/明确错误并运行；停止后可打开另一作品。
  editor 的“资源交换导出”和“发布运行项目”产品入口明确区分，并调用同一制作侧服务。
  实现脱离 ProjectSession 的发行宿主执行政策，授权绑定核验后的内容身份、确切函数实现、
  Run/generation 与能力。策略可由宿主配置，不强制增加审批窗口；文件签名/摘要验证本身不授予执行权。

退出：发布后关闭编辑器，将源项目改为不可访问，在新进程中运行 `.cellapp`；无源目录、Cargo、
作者数据库或编译器仍成功。检查包内无 presentation、Undo/恢复、编辑设置；精确旧版本、UI 外观、
动画与函数合同保留。Native 冷启动重开与无窗口事件输出等价通过；没有这些证据不进入捆绑验收。
额外验证缺授权拒绝、换包/换函数摘要不能沿用许可、撤销取消活动任务、迟到结果不生效；不得用
模拟的作者 Session 或可反序列化的“已批准”标记通过这些测试。

### P5：与项目捆绑的独立应用

先完成 macOS 标准 `.app`，再按平台分别提交 Windows/Linux 交付，避免用一个 Native 标签代替
实机验证。复用运行器与 `.cellapp`，包定位适配只提供有界数据源；用户双击直达作品。

- macOS：Resources 中放项目，Helpers 中放所需 helper；整套组装与内层/外层签名顺序固定。
- Windows：实现目标能力支持和 PE 资源内嵌；可在无外部 Task helper 的 profile 验收单 exe。
  需要外部 Task 的 profile 必须补完正式进程/资源策略及发行方式，不能降级成进程内执行。
- Linux：先目录包运行，再 AppImage；验证目标架构、发行版与 helper 所需路径。
- 每个平台分别记录项目外部文件与内嵌来源的等价性、非零包起点、只读路径、移动/重命名和离线运行。
- 实际签名/安装门禁按目标完成；本机 ad-hoc 检查不标作生产分发签名已完成。

退出：无需开发环境即可启动、运行、关闭和重开。发布报告准确列明执行器/helper/项目/总大小。
裸单文件不适用的能力组合必须说明用户实际得到的交付形态；用户的单文件诉求不能被目录包测试
默认为全部满足。Windows/Linux 尚未通过时，保留为未完成平台，不能宣布所有 Native 目标完成。

### P6：Web WASM 嵌入与项目切换

`app/cell` 增加库入口和薄 JS 包装，复用 Player 与容器 Reader；实现 URL/File 源，load/start/
pause/resume/stop/dispose 与进度/错误事件。示例页面演示点击运行、切换项目和销毁后重建。

- 引擎与作品分开加载；HTTP Range 校验、预算内 200 回退、CORS/缓存身份、坏块和断网路径实测。
- 音频在真实点击中激活，验证首次声音、暂停恢复；不能以设备创建成功代替可听验收。
- 浏览器正常部署条件下验证 Canvas resize/DPR、焦点/IME/Clipboard、标签页隐藏恢复与多实例。
- 验证 load(A)/load(B)、load/start、load/dispose 并发与失败切换：旧 Run 已退休，新候选遵守
  generation 和预算；Loading 不能 start，dispose 后调用拒绝，失败不自动复活旧作品。
- 外部函数沿 Web 后端运行，不使用 Native helper；服务器 MIME、CSP、Worker 路径与 GPU 能力
  失败给出可理解的错误，不把缺能力当空白页面。

退出：在实际浏览器中运行与 P4 相同来源作品，功能/绑定/输出等价；不同资源变体的视觉差异有
明示验收标准。冷缓存 load、热缓存 load、点击到可交互分别计时；反复切换和 dispose 后旧请求、
音频、任务不会继续影响新 Run。wasm 编译通过不能替代此阶段。

### P7：能力裁剪、性能与正式收尾

基于 P0 目标优化实际瓶颈，优先发布时转换、最小启动集合、资源分块、按需设备、字体策略和
减少重复准备。Release/LTO/strip 等构建选项分别测量，不以换编译参数冒充结构重构结果。

验证 logic/ui/scene 与已承诺扩展的隔离 feature 构建；不使用“和编辑器一起构建成功”证明裁剪成功。
检查所有 Cell 发行 profile 未启用 pathtrace/OIDN，并验证必须光追的内容明确报 UnsupportedCapability；
带编辑器光追预览信息的普通工程仍能发布光栅内容。本阶段不增加光追性能或视觉验收。
报告体积组成、首帧/交互延迟、帧时间分位数、CPU/GPU/WASM 内存、函数首用和音频首用延迟。
同时交付通用播放器和按项目打包器的使用说明、Web 嵌入示例、能力矩阵及已知限制。

退出：P0 约定的所有预算达标，或者用户明确接受有证据的调整；删除过渡重导出/旧运行入口，
修正 `.cellpack` 旧文档，依赖与格式登记检查通过。所有平台与产品模式分别标明已验收或未完成，
不能因为某一平台可运行就关闭全部计划。

## 5. 横贯阶段的验收矩阵

| 方面 | 必须覆盖的证据 |
| --- | --- |
| 语义等价 | 同一已保存版本在 Editor、文件播放器、捆绑应用、Web 的事件/变量/Host 输出；视觉和音频另验 |
| 作者权威 | 运行不改正文/Revision/历史；迁移后的 GUI 与无窗口 Command 等价、Draft/确认/取消、保存重开 |
| 身份与闭包 | 同 Asset 多版本、同字节不同来源、共享行为、接口/Slot、Prefab、声明的动态选择；漏项明确失败 |
| 容器与解码 | 截断、重复字段/身份、未知版本、重叠范围、整数溢出、坏摘要、超长/深 JSON、解压炸弹、非零包起点 |
| 安装与退休 | 初始/动态安装失败、停止中完成、切换作品、资产/函数撤权、Busy 阻输入但消费清理回执、后台任务真实退出后预算回收 |
| 跨平台 | 各 OS 架构及浏览器真实运行；字体/IME、音频手势、GPU/profile、helper/Worker 能力 |
| 独立分发 | 无源工程/编辑器/开发工具，移动位置、离线、只读安装目录、签名后运行 |
| 性能 | 固定夹具、设备、Release 和缓存条件；启动/帧/内存/体积分列，保留原始数据 |

容器测试需要有意义的负向和资源预算证据，不只做自己 encode 再 decode 的往返测试。
领域转换还需要已存在的运行案例作为 oracle，防止 writer/reader 同时错而测试通过。

## 6. 命令、证据和回退

文档阶段只运行 `python3 scripts/check_docs.py` 与 `git diff --check`。
代码阶段按实际改动运行 `cargo fmt --all -- --check`、受影响包的 `cargo test --locked`、
`python3 scripts/workspace_dependencies.py --check`、`python3 scripts/check_format_baseline.py --check`；
共享代码增加 `cargo check --locked --target wasm32-unknown-unknown` 的受影响包集合。
跨 crate 阶段结束根据风险运行 workspace/all-targets 门禁，实际 GUI/浏览器另列。
新增包名在实施时才加入命令；不把提案中的包当作已经可构建。

每阶段证据目录记录 `source.json`（提交/平台/构建/样例摘要）、原始 logs、metrics 和必要截图/音频
验证记录；不把私人项目、权限、token 或运行授权复制进发布报告。正式源码和文档按仓库位置保存，
本机可控生成物在 `/Volumes/App/codex/cell-player/<phase>/`。

回退单位为阶段提交和对应版本的运行器/发布产物。迁移期间源工程保持原作者格式，不做数据原地
迁移；已分发包不可由运行器改写。格式若在未发布阶段调整，重新生成测试包；发布后只能通过明确
版本/ABI 兼容规则处理，不拿旧 magic 读取新布局。禁止长期保留两套编译器/VM 作为回退方案。

## 7. 当前状态

总控负责调度、整合与用户沟通。独立测试 agent 按用户要求使用 GPT-6.1 Sol、轻度推理，统一执行
所有测试、编译、门禁与实际运行验证；开发 agent 依文件所有权并行，不各自争用构建缓存。
阶段实际完成状态、提交与未验证项只在[实施记录](cell-player-implementation-progress.md)维护。
P4 完成时单独通知用户；P5–P7 不冒充 P4 的已交付内容。
