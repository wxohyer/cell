# Editor 输入、命令与作品权威契约

> **历史归档契约。** 本文已迁入历史归档供设计追溯与旧基线对照，不作为当前现行接口或工程格式依据。现行核心约束见[顶层架构契约](../architecture/architecture-contract.md)及 `.agents/rules/` 下的专项架构契约。

编辑回显、持久队列、保存、关闭和恢复同时遵守
[项目内存权威、异步持久化与可靠恢复契约](project-memory-persistence-contract.md)。
ProjectSession的已接受内存状态驱动当前作品，Draft保持临时；界面不以写后完整回读为
取得最新状态的条件，后台回执不覆盖更新作者状态，持久失败不隐式回滚已接受修改。

> 状态：已采纳的强制架构约束，自 2026-09-10 起适用于所有 Editor 及新增编辑能力。
> 本文规定必须遵守的边界，不表示现有调用链已全部完成迁移。
> 决策见 [ADR-0029](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0029-editor-input-command-authority.md)；当前缺口与验收里程碑见
> [边界收敛记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-boundary-adoption.md)。

本文适用于 Blueprint、UI、Scene、资源编辑器、Project Browser，以及其 GUI、Agent、CLI、
自动化和远程入口。正式应用与 Arena 接入作品编辑时遵守同一契约。

## 四条硬约束

1. **Input 是人机交互的唯一解释边界。** 设备事件必须经过统一 Input 处理；编辑器用例只接收
   用户意图，不读取鼠标键位、键盘状态、触控板事件或平台回调。把事件命名为 Action 并不使其自动成为语义。
2. **Command 是作品修改的唯一执行入口。** 所有改变作品状态的行为，包括尚未点击保存的修改，
   必须通过统一作品 Command 表达、验证和执行。GUI、Agent、CLI 不得各有一套业务写入路径。
3. **连续交互先 Draft，确认后一次 Command/Transaction。** Update 仅改变临时预览；一个完整
   交互确认形成一个逻辑 Command，进入一个原子 Transaction。取消不回滚已经确认的作品修改。
4. **Project/Document 是唯一作品事实来源。** 编辑器、Widget、渲染器、缓存和前端代理都是调用者
   或投影；不得另建作品正文、持久化、Undo/Redo 或 Revision 权威。领域规则通过 Domain Adapter
   接入 Project Core，平台存储通过 Storage Port 隔离。

新增能力必须满足四条约束。功能测试通过、仅未引用 WindowEvent、仅没有直接写磁盘，均不足以
证明已经满足本契约。旧实现只能作为待迁移事实，不能成为新增旁路的依据。

[ADR-0030](https://github.com/wxohyer/cell/blob/cbc8b55fb8d1331aa7a8a45081074856c4b77f8c/docs/adr/0030-memory-first-editor-authoring.md) 批准分离“会话接受作品修改”与
“正式项目发布”。确认时仍需完成接受前校验并安装完整作者结果；作者接受、恢复性持久化和
精确 Saved 的承诺以[内存与恢复契约](project-memory-persistence-contract.md)为准。旧路径用
`Applied` 表达其实际保证，不能推断为新路径已完成恢复同步或保存。

## 课件与引擎边界

**硬性规定：课件用到的逻辑必须全部通过蓝图完成，禁止硬编码。** 包括事件触发、时序、条件、参数变化、交互、提示消息、音画联动与流程控制。禁止将这些逻辑藏在引擎、编辑器、播放器、资源私有字段、脚本或自动化工具中。静态资源和初始属性可以由资源编辑器配置，运行行为必须能在蓝图中定位、修改和验证。


**不得为某个课件修改引擎。** 该约束同时适用于人工制作、Agent、CLI、示例及验收工程。

- 引擎仅提供与具体作品无关的通用能力。禁止按课件身份、资源名、对象 ID、特定时间点或业务阶段分支，也禁止为单个课件扩展专属格式、播放机制或求值逻辑。
- 蓝图负责行为编排。使用已有 Timeline 事件、曲线和通用节点进行时间判断、参数插值与运行控制。作品资源保存作者可编辑的配置和绑定。
- 课件必须能完全通过正式编辑器和蓝图制作。自动化复用同一 Project Command。即使参数存放在资源文件中，只要必须改源码、手写内部数据或依赖外部脚本才能维护，也不满足本契约。
- 发现能力缺口时，先明确现有入口和缺失能力。单独取得通用能力开发授权，单独设计、提交和验证。不得在课件交付中夹带引擎特判。通用能力应能在无关的新建作品中复用，提供可发现的编辑入口、运行语义和回归测试。
- 验收时，从编辑器定位控制逻辑，修改参数或事件，验证预览、保存重开与运行结果。涉及时间控制的作品还应验证暂停、定位和循环。没有经过这些检查的范围须明确列为未验证。

## 术语与现有模块的对应

| 术语 | 含义与落点 | 不代表什么 |
| --- | --- | --- |
| 统一 Input 层 | Host 设备适配、input 核心、EUI 输入路由及窄编辑器输入适配共同构成的逻辑边界 | 不要求将 Widget、Scene 或 Command 依赖塞入 input crate |
| 语义意图 | 选择目标、导航视图、开始/更新/确认/取消变换等设备无关操作 | 不等于 PrimaryDrag、KeyZ 或转发原事件的包装 |
| 作品 Command | 统一项目命令合同；已有项目经 ProjectSessionCommandPort 执行 ProjectCommand，生命周期命令按同一合同路由 | 不等于任意回调、GPU command buffer 或仅有名称的 GUI command |
| Interaction Draft | 尚未被项目接受的、可丢弃的交互候选值 | 不等于已接受命令产生的 ProjectWorkingCopy |
| Project Core | cell_project 的会话编排与 db 的资源、事务、历史和持久内核 | 不新增 ProjectCore crate，也不扩大 cell_core 的依赖 |
| Storage Port | 底层 Storage / AsyncStorage；编辑器上方使用 ProjectStoreProvider / ProjectSessionPort | 不要求编辑器直接持有字节存储端口 |

以下意图名称仅用于说明合同，不宣称已有同名 Rust API。

## 统一数据流

```mermaid
flowchart LR
    Human["人：键鼠 / 触控 / IME / 辅助技术"] --> Input["统一 Input 边界"]
    Input --> Intent["设备无关意图"]
    Intent --> Draft["可选 Interaction Draft"]
    Intent --> Command["统一作品 Command"]
    Draft -->|确认一次| Command
    Agent["Agent / CLI / 自动化"] --> Command
    Command --> Project["Project Core：授权 / 校验 / Transaction"]
    Project --> Adapter["Domain Adapter：领域候选与 Diff"]
    Adapter --> Project
    Project --> State["Project / Document 权威状态与历史"]
    Project --> Storage["Storage Port：Native / Web / Remote 适配"]
    State --> View["Snapshot / Diff / 渲染投影"]
    Draft -. 临时覆盖 .-> View
    Intent --> ViewState["非作品的视图状态"]
```

图中箭头表示调用或数据流，不表示新增 crate 依赖。所有查询也必须经过相应授权端口；只读能力
不是向外部 Agent 暴露完整内部 Session 的理由。

## Input 边界

### 事件、归一化输入与意图不能混用

| 层次 | 可出现的信息 | 允许的消费者 |
| --- | --- | --- |
| 平台/设备事件 | WindowEvent、DOM event、设备键码、物理像素、平台文件拖放句柄 | 登记的 Host / Input Adapter |
| 归一化输入 | 有序 UiInputFrame、逻辑位置、指针按钮、键盘/IME 条目、捕获和焦点事件 | Input 内部、EUI 路由、通用 Widget、窄输入适配 |
| 编辑器意图 | SelectTarget、OrbitView、PanView、ZoomView、BeginTransform、UpdateTransform、CommitTransform、CancelInteraction | 编辑器交互处理器与领域用例 |

1. input 核心负责设备归一化、Binding / Context / Trigger、消费优先级和帧时序，不依赖 EUI、
   编辑器、Project 或 Transaction。EUI 负责通用命中、焦点、捕获和控件编辑行为；需要领域上下文的
   输入解释由窄适配器完成，不能借“统一”引入反向依赖。通用 Widget 仅其通用输入解释职责可消费
   归一化事件；Widget 内嵌的领域处理器同样必须接收语义意图，不获得整个控件级的豁免。
2. 输入适配可以使用只读布局、相机、命中结果和纯几何求解器，把设备动作解释为明确意图。
   上层可以接收带坐标系、单位和约束的语义位置/增量，但不得再判断“左键平移、右键旋转”等设备映射。
3. 输入适配只报告意图，不直接修改 Document、执行事务或写作品存储。与用例同处 app crate
   不能混淆职责；适配接口须明确，禁止把整个 Controller 或整个 app 标作 Input 例外。
4. 工具按钮、快捷键、原生菜单、触控、剪贴板/拖放和辅助技术的同一用户意图必须汇入同一处理器。
   Agent、CLI 直接调用作品 Command，无须模拟鼠标或构造 Widget；通过 GUI 操作的 Agent 则遵守同一 Input 路径。
5. 输入必须保持同帧 Begin → Update → End 的顺序，正确处理捕获、焦点转移和取消。同一输入被消费后
   不得再次驱动相机或另一编辑器。不得通过 pointer_down 等聚合设备状态决定上层作品提交时机。

### 嵌套运行 UI 的焦点与平台租约

运行 UI 由应用宿主持有独立实例，资源子界面保有自己的 Owner；公开 Slot 内容仍使用
调用方的 Owner、模型和来源。物理场景代理只投影布局、绘制与辅助功能，不复制作者树或
注册第二份调用方 VM。

`UiInputCollector` 的 Tab/Shift+Tab 归一为 `UiFocusNavigation`。EUI 先向当前焦点 Widget
派发设备无关导航；未消费时继续原外层焦点环。运行表面按真实区域顺序和各 UiScene 的
active focus order 展开已挂载代理，跳过隐藏、禁用、关闭的目标并保留 modal scope。
不得读取平台按键或用作者节点顺序替代实际焦点顺序。

跨视图转移焦点先真实 blur、退役捕获与编辑租约，再接收新视图输入。IME 与剪贴板来源
包含有效叶节点的完整 Run/Owner/挂载/driver/view/focus 身份，不能仅使用外层区域身份。
无焦点子视图的指针和滚轮输入不抢键盘焦点，平台 caret 始终来自有效叶节点；滚轮仅在
实际消费后停止向挂载祖先回传。绘制刷新不是新的用户输入批次，不得清掉同批次的 IME
空 preedit 与 Text 提交回执。

## Command 边界与前端能力对等

### 唯一入口不等于一个庞大的命令枚举

沿用 ProjectSessionCommandPort 的 execute_command、prepare_command / apply_prepared 和正式导入
准备协议。领域编辑经 ProjectCommand::ApplySemanticAction 交给 ProjectDomainAdapter；专业领域
可以拥有类型化请求和纯校验，但最终必须收敛到同一项目执行边界。不得再提供“GUI 专用直接修改”入口。

每项作品编辑能力必须说明：

- 稳定操作标识、参数 schema、目标完整身份，以及坐标系、单位、范围和资源预算；
- 已有作品的基线 ProjectRevision 与适用的作者文档 revision；受信任宿主绑定的 Principal、能力与作用域；
- 校验和执行规则、是否可撤销、完整语义 Diff、稳定错误及执行结果；
- 异步请求的关联方式，以及重复提交、冲突和未知执行结果的处置。

当前底层 ProjectCommandRequest 已承载命令 ID、基线、Principal 等信息；高层端口可由 Session
绑定这些字段，并不要求把同一信封复制到每个 GUI 类型。对外入口不得接受一个自报的 Principal
就视作已认证，也不能靠前端禁用按钮代替 Command 授权。基于 Snapshot / Draft 构造的修改必须
保留其读取基线，禁止提交时静默替换成最新 Revision 来绕过冲突检测；便利 execute_command 接口
不能用于丢弃这项并发前提，具体操作应选用能保留基线的正式准备/执行路径。

### 所有作品改变都受约束

创建、删除、重命名、布局、节点/连线、实体 TRS、组件属性、资源引用、导入、作品设置、保存、
迁移、Undo/Redo、外改接收和检查点都必须走正式 Command 及项目发布路径。是否已写入 Content 文件
不影响此判定；已确认但未保存的作者工作副本同样是作品状态。

GUI 菜单/工具栏可以有轻量命令映射器，CLI 可以有语法解析器，Agent 可以有协议适配器；它们只能
构造、审阅或提交同一作品命令，不能复制业务规则、权限、历史或存储实现。新增编辑能力必须在
无窗口、无 Widget 的调用路径上可执行和测试；仅能通过坐标自动化完成，不能算能力对等。

同一能力不要求给所有调用者相同权限，也不要求每个前端实现相同交互外观。平台缺少文件选择器等
能力时可以明确返回 Unsupported；取得授权的 bytes / source handle 后，导入仍须使用共享领域与
Command 路径，不能使用平台文件路径绕过项目写入。

运行、暂停、调试、会话渲染参数可由 cell_core::control 管理。若某 Control 操作需要改变作品，
处理器必须委托 Project Command；Control 请求日志、Console 输入历史都不是作品 Undo。

## 连续交互与事务

### Draft 生命周期

1. **Begin**：从授权 Snapshot 建立 Draft，绑定 ProjectId、Document/AssetId、目标完整身份、
   ProjectRevision、作者 revision 与交互 generation；保留确认基线，明确字段和变换约束。
2. **Update**：只修改 Draft 和可重建预览覆盖。权威正文、dirty、项目/作者 revision、Undo/Redo
   不因 Update 改变。事件合并可以减少预览开销，不能丢失结束坐标或取消边沿。
3. **确认**：冻结最终参数并重新验证目标、基线、权限、当前交互有效性；有变化才构造一次逻辑
   Command，经 prepare / apply 等正式路径进入一次原子 Transaction。prepare 与 apply 不是两次作者修改。
4. **取消或失效**：Esc、失焦、选择/文档/项目切换、权限或基线变化，以及使求解失效的视口/相机变化，
   只丢弃尚未提交的 Draft，不发送补偿式反向写入。无变化的交互不新增历史或推进版本。

对文字、IME 和批量输入也必须定义可测试的提交边界，例如一次字段确认或一个编辑分段；不能把
整次文档打开期间算成一个无限 Draft，也不能用鼠标是否仍按住来猜测非鼠标设备的完成时机。
一次导入或跨资源批量操作应在同一候选图中验证、一次提交，不能逐资源写入后再假装原子撤销。

merge_key 仅可用于有明确产品语义的、相邻且已确认离散命令的历史压缩；不能代替 Draft，不能跨
目标、权限、冲突或事务失败边界合并，也不能用“最后只显示一条 Undo”掩盖每帧污染权威状态。

### Command 已发出之后

- 提交前取消可以拒绝候选；收到已接受或已应用的确定结果后，原项目必须消费成功结果及其历史与投影。
- 切文档后的迟到结果不得把选择、属性或预览应用到新文档；也不得因为视图已过期而吞掉原项目已成功的修改。
- 不得直接丢弃运行中的写 future 来模拟取消。取消请求之后仍应消费确定结果及恢复/清理回执。
- 结果未知时先查询或恢复，不盲目重试可能已经成功的非幂等命令；请求 ID 不能自行冒充服务端去重保证。
- 作者事务要么保留完整旧状态，要么安装完整新状态。已接受 Diff 可先回显，不能冒充已持久或已保存。
  后续持久失败不隐式回滚已接受的修改，旧 Draft 同样不能覆盖它。

## Project / Document、版本和存储

### 状态所有权

| 状态 | 权威所有者 | 编辑器的权限 |
| --- | --- | --- |
| 文档正文、已接受但未保存的 WorkingCopy、资源关系、作品设置 | Project / Document 及会话托管的领域模型 | 通过查询读取，通过 Command 修改 |
| Transaction、作品 Undo/Redo、发布与恢复日志、作品版本 | Project Core / db 内核 | 消费结果，不维护独立作者历史 |
| Interaction Draft | 一个交互会话 | 临时预览、确认或丢弃；不得作为外部正式查询的当前作品 |
| 焦点、悬停、工具选择、视口导航、展开与选择 | Input / 编辑器视图会话 | 通过语义意图更新，不改作品版本 |
| 面板位置、显示偏好、可选导航记忆 | 用户状态端口 | 与作品隔离；不得藏入作者正文或自建恢复副本 |
| 缩略图、GPU 资源、投影和可重建索引 | 带来源身份和版本的缓存 | 可删除重建，不反写成为作品事实 |

编辑器视口相机不是作品中的 Camera 组件；预览尺寸不是已保存的 UI 布局；蓝图节点的作者位置
不是画布平移。这些名称相似的值必须分别归属，不以“看起来只是界面变化”豁免作品 Command。
通用 TextInput 的局部撤销可以服务尚未确认的输入缓冲，但不得作为已接受作品编辑的第二个 Undo 栈。

ProjectRevision、会话托管的作者文档 revision、不可变 AssetRevisionId 各有作用域，并由项目与
领域内核统一维护。用于异步失效的 view generation / 布局 generation 合法，但不能替代写入并发校验，
也不能因切换 Tab、重建 Widget 或重开窗口而重置作品 Revision。Snapshot 与缓存必须校验完整身份
和基线；过期画面可有标识地保留用于显示，不得以其为依据继续陈旧写入。

### Domain Adapter 与 Storage Port

Domain Adapter 拥有领域解析、schema、校验、候选变更、正反 Diff、编解码与依赖描述。
Project Core 拥有授权、I/O 编排、Revision、原子发布、History 与恢复。Adapter 不能自行提交
Catalog / Head、保存旁路文件或创建另一个可写 Session；上层也不能绕过 Adapter 直接改底层字节。

编辑器通过 ProjectStoreProvider 发现/创建/打开项目，通过 ProjectSessionPort 查询和提交；
Project/db 经 Storage / AsyncStorage 做虚拟路径和字节 I/O。Native 路径、IndexedDB 数据库、OPFS
句柄、Web Locks、线程与浏览器 Future 留在窄 Host、Provider、Storage、TaskHost 或 Transport 内。
上层可以读取能力与稳定错误，不能按操作系统或具体存储类型分支实现作品规则。

项目创建、删除、迁移等生命周期写同样必须用类型化 Command 表达，纳入同一命令接入合同，
由唯一生命周期处理器完成授权、原子发布与确定结果；Provider 只承载平台能力，不能成为 GUI
直接写作品的后门。创建前尚无 Session，可在命令系统内部路由到 Provider；不得由不同前端各自
执行生命周期写，也不为形式统一伪造 ProjectId 或 expected Revision。现有 Provider 接口尚未完整
纳入统一命令合同的部分属于 EBC-2 待迁移项，不是永久例外。

纯查询、派生产物缓存和个人偏好不是作品修改；它们各走已有端口，不能借此绕过正文、资源身份
或恢复的权威边界。

同一逻辑项目只允许一个被授权的写入权威；跨窗口/Tab/远程端需要共享会话或遵守租约、并发与冲突
协议，不能为每个编辑器打开独立写会话。Web 的 OPFS 镜像与 Native 的 Content 投影也不能成为另一套
Catalog、History 或提交判据。保持 [Storage 边界](../architecture/storage-system.md)和[现有依赖政策](../architecture/dependencies.md)。

## 新能力的评审与验收门禁

每个改变作品的 PR 必须给出以下映射，名称可以沿用领域已有类型：

**人机输入 → 语义意图 → 可选 Draft → Command → 领域 Adapter 或 Project 资源/会话处理器 → Transaction → 权威 Diff / Revision。**

领域正文变更必须经过 Domain Adapter；通用目录、资源与会话命令由 Project 的相应处理器验证，
不强行增加无领域含义的 Adapter。生命周期命令须标明同一系统中的路由与原子执行边界。
同时标明无窗口调用入口、状态所有者、取消/冲突策略和对应回归。缺失适用的作品写入环节，或存在
只有 GUI 才能完成的业务修改，应视为架构未通过，而不是单纯“以后补测试”。

| 验收场景 | 必须证明 |
| --- | --- |
| GUI 与无窗口命令执行同一操作 | 在同基线、权限和参数下，语义结果、完整 Diff、错误和可撤销行为一致；新分配 ID 按对应关系比较 |
| 多设备表达同一意图 | 经过同一意图处理器；上层没有设备键位分支，无重复消费 |
| 连续大量 Update / 最终确认 / 取消 | Update 不改权威正文、dirty、版本或历史；确认一次事务，取消与无变化为零 |
| 切目标、旧版本、权限降级、异步乱序 | 不改错对象，不吞掉 Applied，不盲重试未知写结果 |
| Undo/Redo、保存、关闭重开 | 由同一项目权威恢复相同作品和身份，不依赖原 Widget 或进程内草稿 |
| 发布失败和恢复 | 旧/新状态原子可辨，完整 Diff 与实际修改一致，已成功内容不丢失 |
| Native / Web、缓存清理、只读偏好 | 同一命令遵守同一作品合同；偏好不污染作者状态，缓存可从权威重建 |

现有脚本只能证明其实际覆盖范围：check_docs 校验文档结构，workspace_dependencies 校验依赖边；
它们尚不能证明 app 内部事件语义、作品写入链或前端能力对等。当前仍需源码审查和上述运行契约测试。
后续源码边界扫描与豁免登记见[收敛里程碑](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/editor-boundary-adoption.md)；
不能通过全 app 白名单或压制诊断使违规路径“通过”。纯文档变更无需冒充执行了这些产品测试。
