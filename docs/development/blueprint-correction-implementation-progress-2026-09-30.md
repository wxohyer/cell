# 蓝图走查修正实施记录

日期：2026-09-30。实施依据为[已批准计划](blueprint-correction-implementation-plan-2026-09-30.md)。

## 当前进度

| 工作 | 状态 | 实际证据和限制 |
| --- | --- | --- |
| 基线与中文提交约定 | 已提交约定，完整作者备份已导出 | `4cac4fb8`；只读 ProjectSession 导出修订719的81资源包，包含 Scene119 未保存内容 |
| 同图多事件参数作用域 | 源码及无窗口运行回归通过 | Blueprint Editor 全包 118 通过，0 失败；其中 program_compiler 25 通过，新增 5 项；wasm 检查通过 |
| 主事件图创建、格式和转换 | 已实现，隔离工程保存重开通过 | epoch12；UI8图变为主图＋原任务图，Scene2图变为1图，保留原Node/Pin及声明 |
| 当前双发动机用例启动故障 | 已定位并恢复启动 | ForEach 与两个 CallTask 未配置且启用，导致依赖 UI 编译失败；真实运行已恢复 Ready，暂停后的双面板和模型画面已确认 |
| 运行时整周期特效取景扫描 | 窄修与回归通过，完整流畅性仍未验收 | Scene View46通过/1既有忽略，App运行调用方50通过，完整App wasm检查通过；新采样无旧扫描热点，运行期间原生读取仍慢 |
| 人工入口、Scene Preview、布局与首帧门控 | 代码及相关回归通过，部分原生交互已完成 | 主实现App609通过/22既有忽略；前端697通过/4既有忽略；完整wasm通过。双面板实测见下；场景预览、面板及人工创作窗口检查仍受锁屏阻挡 |

## 只读基线

源码基线 `/Volumes/App/worktrees/2030/Cell`，`interractive@f7defd9a`。原生运行包来自 `/Volumes/App/Cell`，构建清单也是 `f7defd9a`，不是本工作树的新构建。

原 QA 工程为 `/Volumes/App/Cell Projects/cell-embedded-m0-qa.cell`。首次完整分页查询 ProjectRevision709：Scene 文档116、UI文档343，均 dirty；81项资源目录无后续游标。主入口为 EngineTeaching.scene。

EnginePanel 共8图：main 0/0、Play/Pause/Reset 各3/2、Speed4/3、Progress7/3、Mounted40/51、Tick3/2。Scene 有 main0/0 与 SceneReady22/28。Progress 比下午走查文档多了3个未配置试验节点，因此不能用旧副本替代当前作者内容。

GUI 的全项目导出两次返回 `project session read author document failed (Busy): another operation owns the resource session`，没有生成可靠资源包。之后用户明确要求优先修正当前蓝图。未据此保存、丢弃或回滚整个原工程。

## 同图多事件编译修正

编译器现在先沿每个入口的执行边确定可执行节点，再检查这些节点的完整数据依赖闭包。两个遍历分别进行，数据读取不会把数据来源节点的执行后继误当成本入口的流程。

Click 没有 Value 参数时，不再被同图 ValueChanged 的参数节点阻止；另一事件实际读取了不属于自己的参数，或者在共享执行后继处发生非法读取，仍然拒绝，并返回具体图及参数节点。异步 Delay 后仍校验同一次入口的合同；编译与执行不改作者定义。

新增回归验证真实 Invocation 的变量结果及写入次数、跨入口深层数据依赖拒绝、执行交汇拒绝、延迟后参数保留、未连接参数不阻止无关入口。

实际命令：

```bash
cargo test --locked -p blueprint_editor --test program_compiler
cargo test --locked -p blueprint_editor
cargo check --locked -p blueprint_editor --target wasm32-unknown-unknown
```

结果分别为25通过、全包118通过、wasm检查通过。定向测试包含在全包计数中，不重复累计。相关文件 rustfmt、文档检查与 `git diff --check` 通过。未将这些回归作为新主图格式、GUI或旧工程迁移验收。

## 当前工程修复

用户澄清故障发生在修改蓝图之后，要求检查并修正当前作品。新查询 ProjectRevision712、Scene119/UI343：SceneReady 的节点/Pin/连线与709基线一致，仅画布位置改变。

真实“运行项目”失败信息为 `collection type unselected`，定位到 EnginePanel/ProgressChanged 的 `bpnode:01a0f16c-5a98-7fa1-bd69-0b1d118b4651`。同图还有两个未绑定任务的 CallTask，三者启用且未连线。

经原生 Inspector 正式作者路径逐个禁用三节点后，ProjectRevision715、UI346；完整分页语义比较只见这三处 enabled 改变及派生字节计数，身份、位置、连接和其他可见属性保留，Scene119不变。公开查询省略大正文，此比较不冒充原始字节完整对照。

随后工具明确报告用户操作了窗口，最新图变为4节点3连线，三试验节点已被移除。按该最新状态再次运行：ProjectRevision719、UI349 dirty=false、Scene119 dirty=true；Scene、2个Prefab、2个UI实例均 Ready，UI挂载到left/right，诊断为空、故障实例0、运行输入未改作者历史。原Scene未被保存。

原生截图请求随后超时。进程采样表明主线程停留在 `RuntimeSceneState::resample → SceneEffects::sample_inner → program_bounds_instance`：运行每帧重算整周期特效包围盒，该结果只供编辑器取景消费。

窄修将运行采样的 fit 参数设为 false，保留编辑器显式取景。回归对照相同时间、Animator状态和实体变换：当前特效帧与场景投影相等，编辑取景仍生成包围盒。Scene View 全库46通过/1既有忽略，App运行相关50通过，`cargo check --locked -p cell_editor --target wasm32-unknown-unknown`通过。

独立只读 QA 包位于 `target/blueprint-correction-qa/Cell Editor.app`，Bundle ID 为 `dev.cell.blueprint-correction-qa`，读取同一原工程但禁止作者写入。运行超过400秒，Scene/2Prefab/2UI均 Ready、诊断为空、故障0；新进程采样中不再出现旧整周期 bounds 热点。原生暂停控制成功，暂停后截图确认左右面板、Engine A/B标题和两个发动机模型均出现。

运行期间截图仍曾超时，AX读取约86秒、暂停交互约37秒；暂停后截图约0.5秒。这些实测不支持“完整流畅性已通过”。新短采样不足以将剩余延迟归为某个动画函数，不继续凭猜测修改动画算法。双面板的全部播放/速度/进度交互还需后续验收。

## 完整作者备份

原 GUI 导出受 Busy 限制后，临时无窗口工具通过 `DesktopProjectSession::open(..., ReadOnly)` 和正式 `read_author_document`、`export_resource_package` 完成导出，源存储明确只读。按同一 ProjectRevision719 获取 UI349（dirty=false）与 Scene119（dirty=true），导出结束复核版本，资源包校验通过；81资源，32,098,084字节。临时工具源码已移除，未增加正式写入通道。

可恢复内容保存到 `/Volumes/App/Cell Projects/Backups/蓝图修正-2026-09-30-修订719/qa-author-baseline.cellpack`，同目录含两份完整作者正文及版本摘要。资源包保留当前已确认作者内容与依赖，不冒充原项目历史、偏好及入口配置的完整克隆。后续验证项目导入仍需正式命令、身份映射和入口设置。

本机原始证据位于 `/tmp/cell-stage0-baseline/`，编译与测试日志为 `/tmp/blueprint-correction-*.log`。这些临时文件不保证长期保留，上述正文保留此次结论及限制。


## 2026-10-01 联合实现与回归

本版新增稳定 `main_event_graph` 以及事件保留合同 `host_event/entry`，格式门槛为 Project epoch12 / Intent10。旧字段为空时保留旧 wire；旧正文不会因打开、保存、导航而自动归并。新 UI/Scene/Blueprint/Library 采用同一主画布作者模式，函数/任务图继续独立。

`behavior.main_event_graph_normalize` 明确指定原有主图，一次正式命令归并事件。普通合图保留 Node、Pin、连接和声明身份，按组平移保持相对位置。原 UI 的 Mounted 与 RefreshOnce 任务共图，不能直接迁移：显式 `wrap_tasks` 保留原任务图和主体，原事件入口移到主图，通过新 CallTask 调用；原任务分配新入口并重写对应出边。其他混合作用域、非零端口和跨图局部变量仍拒绝。保留任务图不列入整图重写映射，其节点变更单独记录。

Inspector 提供创建、兼容绑定、打开和解除绑定。主画布中的孤立入口保留合同与 Port，能够重新绑定。候选按真实控件 payload 筛选，选择键含作者修订；Shared 正文导航至实际来源，固定版本经 `read_saved_author_document` 进入独立只读画布，不绑定作者 Inspector。宿主 Slot 与 Library 正文分开，必需 Slot 不被清空。新增变量表单使用正式 variable_create/set/delete；复合默认值保留原值，普通默认值只开放四类简单输入。

Scene Logic 提供按名称/ID 搜索自有实体、明确选择及禁用原因，并提供七项现有 Host 操作预设，一次命令创建且配置节点。UI Logic 补齐同一蓝图网格编码。图试跑按选中零参数入口启动，同入口多 Handler 去重，只执行一次；有参数事件需要实际控件输入。

场景行为预览冻结当前 Scene 及依赖，复用 ApplicationRun，不修改 main，拒绝全局 SceneLoad/SceneReplace。运行表面采用 Workbench 独占正文，准备阶段有独立停止租约，停止恢复文档布局及等价工具栏焦点。个人显示面板作为 secondary FloatingToolPanel，可拖动、折叠、隐藏和找回；偏好经原 user-state 端口保存，快速切项目时消费旧读回执后读取新项目。

首次呈现使用窄门控：GUI 仅暂留显式特效时钟所关联 Animator 的相位，不冻结其他时钟。成功 GPU 编码后必须匹配 Run、sample epoch、全部资源来源及有效视口，运行 Host 再核验 active Owner、render epoch 与本次实际 root/children，才能释放。旧图、零尺寸、绘制失败或其他未呈现 Scene 不能当作回执。等待有明确状态文案，停止退役状态。通用资源依赖 DAG 留下一版。

### 隔离工程与转换证据

通过正式 Create / MigrateDomains / sealed resource-package import / SetEntrypoint 建立 `/Volumes/App/Cell Projects/cell-blueprint-correction-qa-2026-10-01-v2.cell`。包导入发现并修复合法公开 Task 自引用被通用 DAG 拒绝的问题，提交 `fbe0ff8e`。原转换图环仍拒绝，领域关系继续校验 UI 递归组合。

隔离工程 ProjectRevision10 已保存并以只读会话重开，两个正文逐字节一致。UI 从8图到2图（主事件画布＋原任务图），62节点66边7 Handler；原60节点全部保留，增加两个明确的任务入口/调用节点。Scene 从2图到1图，22节点28边1 Handler。原工程 Scene119 未被保存或覆盖。

转换清单 `/tmp/blueprint-correction-normalization-report.json` 记录身份、图映射与 Task 特例。临时工具只通过正式 Project ports 操作隔离工程，不成为正式写通道。

### 当前验证结果

- `cargo test --locked -p blueprint_definition -p blueprint_editor -p ui_editor`：256通过、0失败；随后 Library 首次事件主图补充回归使核心合计257通过。
- `cargo test --locked -p blueprint_editor_frontend -p ui_editor_frontend -p scene_editor_frontend -p eui_components -p scene_view`：697通过、0失败、4既有忽略。
- `cargo test --locked -p cell_project --test resource_package --test import_graph`：11通过、0失败，含自引用复制、保存重开及原转换图环拒绝。
- `cargo test --locked -p cell_editor --lib`：609通过、0失败、22既有忽略。嵌套子进程单测不重复累计。
- 完整 `cell_editor` wasm检查通过；环境检查确认LFS实体化；文档、依赖边界与diff检查通过。修正过程中曾有失败，以上为后续通过的最终日志，不将早期失败日志计为通过。

新的隔离 release 包为 `target/blueprint-correction-v2-qa/Cell Editor.app`，Bundle ID `dev.cell.blueprint-correction-v2-qa`，Startup 指向上述隔离工程。源码和运行包已构建，2026-10-01窗口工具报告 Mac 锁屏且无法自动解锁；已请求用户解锁。新版真实窗口的双面板交互、网格、浮动面板及浏览器运行尚未记为通过。此前旧只读包的 Ready 和暂停截图属于此前证据，不能替代新版验收。

常见修改步骤见[人工流程](blueprint-correction-human-workflows-2026-10-01.md)。本版不会以“整个课件只能七次点击”或“任意复杂图只能七节点”限制现有作品。


转换复核已通过正式只读 Project port 完成：原 UI 的全部节点字段（除报告中的图组位置）及全部连线端点逐项一致，任务入口出边按明确新入口映射比较。复核后的转换报告与两份导入摘要已保存在 `/Volumes/App/Cell Projects/Backups/蓝图修正-2026-10-01-隔离验收/`。Library 首次事件也通过同一正式作者入口建立主画布；只含函数/类型的空 Library 不提前制造事件图，已有多入口正文仍需显式转换。临时导入、转换、只读复核工具源码已移除。


### 原生复核与目录读竞争补充

用户解锁后，`de9cd954` release 新包在隔离工程上成功启动项目：Scene、2个Prefab、2个UI均Ready，诊断为空，fault0；运行观察active230秒、source_stale=false、author_history_changed=false。真实窗口确认标题栏下完整正文、两模型及A/B面板；原生点击/拖动验证A播放、暂停、1.75×、445°定位而B保持0°/1×，随后B独立播放、双实例暂停与重置归零。停止恢复编辑侧栏及Project Browser。截图/控件操作存在约12–23秒工具耗时，不据此宣称全部流畅性通过。场景预览、面板拖动及最终重开仍需继续完成；工具随后再次报告锁屏，已请求保持解锁。

Library调用方定向回归出现可重复query_assets Busy，完整表单生命周期暂停刷新仍失败。采样表明worker处于Receiver::recv空闲，UI有短暂快照锁竞争，未见长期持锁。Native `query_assets` 改为与`query_domain`一致排队取得资源锁，保留授权/冻结修订及poison错误。相关App5项回归通过；新增确定性锁竞争及版本保持回归，Project授权查询相关3项通过，证明短暂锁占用不以Busy终止，释放后不改作者状态，旧冻结版本仍拒绝。未增加重试次数，也未改个人偏好端口。

### 收尾审计补齐

只读审计发现 Print String 默认属性超过七项，以及变换预设只支持完整输入。现将位置、日志键和签名版本列入可展开的高级属性；Print String 默认七项，展开不写作者状态。文字或 IME 草稿期间禁止切换；已提交字段等待确切回执时继续显示，不能因折叠丢失。

“设置变换”增加完整/只改位置/只改旋转/只改缩放选择，顶层仍为七项基础操作。分量预设要求当前 Scene/Prefab 自有 Entity，正式 `behavior.host_node_create` 一次生成 GetBinding、GetTransform、Vector 和 SetTransform 四节点五条边；目标输出供同一个 Query/Set 使用，两个未修改分量读取当前运行状态。节点、Binding、Slot 与连线均在一个候选中校验，失败不发布部分数据。不新增 Host ABI，不从作者初值补齐；普通同步事件内读取再设置，旋转保持等价方向，不承诺跨帧并发写入的原子分量更新。

GUI回归确认分量选择仅为视图 Draft、确认一次修订、旧控件来源退役、一次撤销恢复全部四节点及绑定，重做和保存重开正文逐字节一致。真实 Scene Host 连续修改三个分量，保留其余运行值和等价旋转，停止不改作者历史。

完整App回归初次结果610通过/1失败/22既有忽略。失败已单独复现于启动测试：作者工作完成后仍在原有Busy重试等待期，测试立即断言终态。测试现在明确令下一次尝试到期，并要求返回作者版本变化诊断；单独复测通过。没有改生产重试次数或放宽版本校验。最终完整回归结果继续单独记录，不将初次失败计为通过。

最终 `cargo test --locked -p cell_editor --release --lib`：611通过、0失败、22既有忽略，含上述真实Host与GUI回归。`program_compiler/embedded_behavior` 合计45通过；高级属性17项通过，含文字/IME草稿保护及高级开关零作者命令。完整 `cell_editor` wasm检查、环境/LFS检查、fmt、文档、依赖边界和diff检查通过。正式源码release构建通过。

随后完整 `cargo test --locked -p blueprint_editor -p blueprint_editor_frontend`：Blueprint Editor127通过；Blueprint Frontend181通过/1既有忽略；两包doc-test均通过。前述定向回归包含在全包计数中，不重复累计。

最新c964 release已原子更新验收包；运行中的旧实例尚未重启。此后属性与分量补齐的release也已构建，仍需更新包并重开。窗口工具在用户首次解锁后再次返回Mac锁屏，已经请求解锁并保持；尚未宣称整体验收完成，也不要求用户此时验收。

### 场景预览原生检查与浮动面板修复

用户再次解锁后，真实“场景预演”沿ApplicationRun启动当前EngineTeaching.scene：Scene、2Prefab、2UI均Ready，fault0、诊断为空、author_history_changed=false。运行表面占满标题栏下正文，A播放后暂停在约158°，B保持0°，模型与相应特效同步；全局暂停可用，终止恢复Scene作者布局与原0帧状态。

显示设置展开成功，但真实拖动没有位移。新增实际Scene视图回归也复现：同帧Down/Move/Up产生Moved后Cancelled。临时轨迹定位到WorkbenchViewGrid在每次布局中先把全部组排成零尺寸，再恢复活动组；面板因此把中间排版误认为真实视口失效。修正先计算最终位置，每组只按最终尺寸排版一次；未呈现组仍排成零尺寸，真正缩放和隐藏的取消规则保留。临时轨迹代码已移除。

实际Scene副面板的同帧/分帧回归通过：一次确认、零Cancel、位移下一帧保持、无场景相机动作、作者修订不变。低层回归额外检查已移动的临时Draft在切换隐藏组后取消且不提交。独立只读审查确认隐藏组仍不参与输入及辅助功能遍历，没有扩大视图访问。

修复后完整App回归612通过、0失败、22既有忽略；EUI Components单测269通过，主题调用方5通过，doc-test通过。完整App wasm、release构建、fmt、文档、依赖边界和diff检查通过。新增测试初次失败日志与最终通过日志分别保留；不把编译代替原生拖动复核。

验收包已更新到中文提交`2ed29e34`并正常退出旧实例后重启；项目打开当前等待macOS重新授权可移动宗卷。采样停在project.json的内核open，tccd日志确认本地签名变化后正在提示RemovableVolumes授权，未将此归为蓝图或资源锁故障，也未修改系统权限。已请求用户在系统提示中允许。本版原生人工创作、修正后拖动、隐藏/找回及最后保存重开仍继续完成，尚未交付整体验收。

## 2026-10-01 UI 事件、宿主 Getter 与 Value 输出

按用户追加的三个要求逐项实施，用户明确同意先在隔离工程启用 epoch13。

- `3e1af6c1`：Inspector 的 Events 独立折叠组、添加／跳转主按钮和绑定／解绑菜单；图标按钮有独立辅助功能名称，完整上下文冻结覆盖主按钮与菜单。
- `1dbcffd2`：Get Widget→Get Value/Get Text 正式原子预设、宿主读取能力校验、事件动态 Value 输出和 epoch13 / Intent11。旧构造器保留epoch12；旧无参数入口的通用签名刷新不改变编码。合成 Invocation Input 的SourceMap与跨入口参数校验已接通。
- `fad95441`：UI逻辑页搜索自有控件、默认获取值、即时启用按钮、紧凑工具栏；局部表单动作保留蓝图侧栏。Getter候选、确认、保存仍来自Project权威，容器／受保护值不会生成无效读取。
- `9ff74061`：补齐Scene显示设置隐藏／恢复按钮的正式命令注册；真实按钮、缓存重绘与作者修订不变回归通过。

### 本次自动验证

完整App：615通过、0失败、22既有忽略。核心定义／Blueprint Editor／UI Editor：265通过、0失败。UI Frontend：157通过、0失败、1既有忽略。epoch13迁移各故障边界1通过；直接事件输出执行／源映射／复制／Delay／跨入口拒绝2项定向回归通过（已包含在核心全包计数）。旧场景运行10项专项回归通过（包含在App全包计数）。纯图标按钮辅助功能1项通过。完整App wasm、release、环境/LFS、fmt、文档384文件、依赖边界及diff检查通过。

早期失败分别定位并修正：事件模板Slot属性、合成Input的虚假原节点Pin映射、纯无参数BeginPlay误生成动态签名、Getter选择后按钮状态未刷新。一次EUI编译出现系统SIGBUS，原日志保留，同命令后续回归通过；不把环境失败冒充测试通过。编辑器自动全库检查占用构建锁31分钟，取消该重复检查后完成本次门禁，未修改编辑器设置。

日志保留于 `/tmp/blueprint-three-*.log`、`/tmp/blueprint-epoch13-tests.log`、`/tmp/blueprint-event-legacy-runtime-retry.log`。交付前复制到隔离验收备份目录。

### 本次原生证据与收尾

隔离工程正式迁移回执：ProjectRevision32→34，epoch13；只创建检查点，没有改作者正文。指定New UI主图的显式输出转换，保留四个Node、Event/Handler、所有旧Pin与两条连线，只追加一个Value Pin。一次转换回执超过保留期后返回Unknown，未重放；通过当前权威查询中的新增Pin完整身份及保存状态完成结果对账。

Events行真实显示并可直接跳转同一主图，事件节点有绿色Value输出。Getter人工入口一次点击将主图4节点/2边变成6节点/3边，生成已连接的获取控件与获取值；已保存重开。实际UI项目运行中的Click显示“按钮验证通过”，Slider值变化进入对应蓝图显示Hello Cell；当次Run故障0、诊断为空、作者历史不变。

用户随后共同编辑了New UI的连线、位置和Getter节点，所有新修改保留。当前已保存的UI为doc67（项目rev90）；短暂验证提示时长10秒已恢复2秒。验证直接Value数值时，后台窗口被真实焦点门控拒绝；通过系统应用切换可恢复焦点，同值输入不会新增事件。最后不同值／数值显示、菜单实际解绑重绑及Scene隐藏找回复核继续完成。最近窗口工具再次报告Mac锁屏，已请求解锁；不将当前记录当作这些剩余原生检查已通过。

锁屏收尾保护：通过正式端口停止最后一次UI运行，确认New UI doc67为已保存，恢复EngineTeaching.scene主入口；隔离工程当前ProjectRevision93。没有回滚用户的新连线、位置或Getter节点。

### 2026-10-01 绑定图标与原生收尾补充

- `a7f0143c`：按用户截图绘制两种状态图标，未绑定为白色加号，已绑定为定位框四角与指针；正式图标包含独立16px源。原生点选发现Dropdown的菜单动作实际为Activated(Text)，修正原SelectionChanged接入；回归直接点击真实Dropdown并要求只派发一次冻结上下文的解绑意图。
- `d0f06833`：ApplicationRun先推进本帧，再同步消息。即时UI事件结束后，屏幕消息不再滞留到下一次输入；按真实needs_frame推进的Slider→Delay→Print回归在旧顺序下失败、新顺序下通过，作者正文、历史和入口均不变。

本轮完整App回归616通过、0失败、22既有忽略；最新UI Frontend全包157通过、0失败、1既有忽略；图标包40通过、0失败。编译器直接事件Value→Print执行专项1通过。最新Desktop release和完整App wasm检查通过，未运行真实浏览器验收。日志已复制至隔离验收备份的validation-logs目录；早期失败与后续通过分别保留，不重复累计定向回归。

原生实际点选Events菜单：ProjectRevision123→124解除绑定，主按钮变为白色加号；124→125选择兼容的保留入口重新绑定并进入同一主画布，随后保存至126。四个原节点、全部原Pin、Event及连线保持身份和正文；只改变Handler挂接。查询比较排除clean/dirty投影状态，完整保留证明见native-evidence/final-icons-and-value中的icons-final-preservation-proof.json。

ValueChanged实际运行显示数值0.375（原生辅助功能出现同文案Alert，截图可见），fault0、diagnostics为空、author_history_changed=false、source_stale=false。为跨工具截图只在隔离工程临时把该Print时长2秒改为30秒；停止后已正式恢复2秒并保存，项目main恢复EngineTeaching.scene。UI运行默认值仍为0，模拟变化不写作者设置。

Scene原生“显示/隐藏设置”使浮动面板消失，“找回显示设置”恢复到可访问位置；操作前后完整Scene查询、ProjectRevision131和作者doc2均相同。此前已完成的真实拖动结果仍单列，不用本次隐藏/找回替代拖动证据。

人工变量入口已创建中文QA变量、整数默认值7：表单编辑前后ProjectRevision131/doc95/dirty=false不变，点击确认一次变为132/doc96，正式保存至133。用户随后继续编辑UI和Scene；清理只针对本次生成的变量身份，未撤销用户节点、连线与位置。清理前后最新图节点/Pin/Event逐项一致，UI保存至142，Scene新修改经正式SaveAll保存至144/doc3。原验收工程没有自动迁移或覆盖。

本轮程序运行代码放在内置卷缓存路径 `/Users/wcr/Library/Caches/Cell/blueprint-correction-v2-qa/Cell Editor.app`，启动仍指向外置卷的隔离工程。外置卷旧实例曾出现映射代码读取卡顿；保留采样/系统错误，未据此猜改业务代码。只清理已确认死亡的旧PID孤儿租约并归档原字节；新的作者数据未被磁盘旁路修改。

最终重开接口返回draft_active。独立回归随后自然复现旧门禁缓存：声明已接受并保存、表单已重建、实时gate=Ready，上一帧缓存仍为DraftActive。中文提交`15627ebc`把门禁快照放到作者回执/表单刷新之后、真实输入之前；修复前失败、修复后1通过，生命周期保护组5通过。完整App617通过、0失败、22既有忽略；Desktop release与完整App wasm通过。同路径ProjectOpen可能复用旧Arc，字节一致仅证明切换保留内容，未冒充进程退出后的磁盘重开。

随后正式SaveAll返回faulted_session：租约后台心跳曾出现一次ENOENT，首个健康错误按现有契约保留。当前锁/PID存活、心跳继续，不据此清空错误或删除活锁。独立只读核对HEAD144及Catalog/Session摘要一致，82个WorkingCopy全部dirty=false，UI doc102、Scene doc3、main仍为EngineTeaching.scene。已保存状态的只读归档为备份目录中的saved-project-revision-144.zip，附有HEAD/ZIP摘要清单；归档不代表包含窗口未确认输入。

正常退出重启才能退休旧故障Session，原窗口中的临时输入仍保留，已请求说明其处理方式。未强制退出、取消未知草稿或覆盖作者文件；最新原生进程重开检查尚未记为通过。

## 2026-10-02 项目 JSON 保存格式化

按用户新增要求，将UI、蓝图、Scene/Prefab与三维资源的正式作者编码统一为两空格JSON；项目元数据同时区分可读HEAD存储像和canonical校验摘要，保持旧compact、中断恢复及外改检测合同。范围、编码策略与本次验证状态见[JSON格式化实施](project-json-formatting-2026-10-02.md)。
