# Cell 项目结构与可靠性审查 — 2026-09-07

状态：审查记录与改进建议，不是已采用的架构变更，也不表示缺陷已经修复。
审查仓库：`wxohyer/cell`；基线：`main` 的 `6c1f17abdb7835b4c3ea8b84e95c33f2b23a88dd`。
本次文档修订从该提交创建独立分支，不修改主分支或运行时代码。

## 结论

现有大分层值得保留，不建议推倒重来或立即增加一批细粒度 crate。
ProjectSession 统一修改入口、领域文档与运行态分离、CPU graphics 与 GPU render 分离、
正式应用与 Arena 分离，都已经有实际契约或实现，不能再当成尚未开始的工作。

当前优先问题是：验证链存在盲区；Windows 项目创建出现真实失败；蓝图的等待预算与旧应用
输入路径存在可从源码推导的缺陷；大项目查询与多来源图形准备尚未形成稳定的延迟预算。
下一阶段应从“继续增加能力”转为“把已有能力形成可复现、跨平台、可恢复的产品闭环”。

## 审查范围与证据等级

本次通过连接的 GitHub 读取固定提交的工作区、边界文档、模块 README、选定关键源码与
GitHub Actions 作业日志。覆盖项目会话/存储/发布、Blueprint 执行、输入/EUI/宿主、图形/图标/
渲染、领域适配器、正式编辑器及文档入口。这是跨模块关键路径审查，不是每个文件的逐行审查。

没有在本次环境执行 Cargo 构建、测试、Windows 复现、浏览器或 GPU/GUI 验收；当前环境没有
可用的 Cargo 和完整工作区检出。历史验收记录与基线 CI 日志不能代替本次运行结果。
文档修订后的完整 `scripts/check_docs.py`、依赖守卫和 Rust 测试仍需在完整工作区或 PR CI 执行。

证据等级：

- **日志确认**：该基线的既有 CI 确实出现了失败；不自动说明所有相关功能都失败。
- **源码推导**：存在明确调用链或状态转移反例；尚未在本次环境运行对应回归。
- **设计建议**：用于限制未来耦合或扩展成本，不冒充当前已发生的故障。

基线 CI：[Rust run 34129607123](https://github.com/wxohyer/cell/actions/runs/34129607123)。
所有行号描述均对应上述固定提交；后续修复应记录自己的提交与同输入前后结果。

## 优先问题

P1 表示应在继续扩大使用面或发布前处理；P2 表示下一轮结构/性能收敛工作。
本次没有足够证据宣布存在 P0 数据丢失或远程利用漏洞。

### R1 — P1：CI 的验证链没有完整执行

**日志确认。** Ubuntu 原生作业 `101766291201` 在 Format / Clippy / Tests 阶段报告
`cargo-fmt` 未安装。仓库的 [rust-toolchain.toml](../../rust-toolchain.toml) 使用 minimal profile，
组件只列出 rust-analyzer；[Rust workflow](../../.github/workflows/rust.yml) 没有在执行格式检查前
补齐该工具。后续检查没有执行，不能称为“测试全部失败”，也不能称为“已有 CI 所以验证完备”。

Web 作业 `101766291165` 已构建测试目标，但 Chrome 会话创建失败：设置步骤提供的
ChromeDriver 主版本为 155，实际打开的是系统 Chrome 152，而不是相应安装的 Chromium。
这是浏览器工具链选择失败，不能据此判定 Web 项目代码测试失败或通过。

建议显式安装仓库工具链的 rustfmt/clippy；绑定浏览器、驱动和 runner 的实际路径与版本。
格式、依赖边界、平台测试、浏览器运行应有可独立观察的结果，避免一项环境失败隐藏全部后续信号。
浏览器驱动匹配说明见 [wasm-bindgen 官方指南](https://wasm-bindgen.github.io/wasm-bindgen/wasm-bindgen-test/browsers.html)。

验收：干净 runner 可重复安装；输出实际工具版本；原生测试真正执行；Web 测试真正创建浏览器会话；
不能只凭 wasm 编译或下载浏览器成功关闭此项。

### R2 — P1：Windows 多项项目测试共同失败在工作区创建

**日志确认，根因高度可信但待 Windows 回归。** Windows 作业 `101766291105` 的
`cell_project` 单元测试结果为 59 passed、16 failed、1 ignored。多项租约测试在
[lease.rs](../../project/src/lease.rs) 的公共 fixture 创建项目时就失败，并未进入各自的租约断言。
因此不能把它们统计成 16 个独立租约缺陷；其中还包含单独的 HTTP 测试失败。

[project_layout.rs](../../db/src/project_layout.rs) 的 `ProjectWorkspace::create` 经 staging 进入
`publish`，发布前 `sync_workspace` 对 `File::open(manifest_path)` 调用 `sync_all()`。
`File::open` 是只读打开，而 Windows
[FlushFileBuffers](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers)
要求句柄具备 GENERIC_WRITE。该调用链与 CI 中创建阶段的 PermissionDenied 相吻合。

建议保留创建时可写文件句柄，或以不截断内容的可写方式执行同步；不要通过忽略同步错误使测试变绿。
同时明确文件刷新、目录刷新、原子发布和发布后失败各自的承诺与平台差异。
若提取共享耐久写入原语，应保持 storage 只拥有字节/路径机制，不能把 Asset 或项目事务下沉进去。

验收：Windows 的 `db` 工作区创建/重开、Project Store 创建/并发目标保护、租约全套回归通过；
Linux/macOS 不回退；失败不暴露半成品，不覆盖已有目录。

### R3 — P1：HTTP 响应预算/超时的回归出现真实失败，尚未定位具体子场景

**日志确认。** 同一 Windows 作业的
`remote_http::tests::native_transport_bounds_body_size_and_body_read_deadline`
在 `unwrap_err()` 得到了状态 200、128 字节正文的成功结果。

[remote_http.rs](../../project/src/remote_http.rs) 的测试在一个循环中混合两个场景：
128 字节响应超过 64 字节预算；以及响应正文延迟 200ms、客户端超时 50ms。
现有失败文本没有说明是哪个循环分支，不能直接宣称生产代码存在确定的超时绕过或大小限制漏洞。
实现已经配置 ureq 全局 timeout 与 body limit；应核实实际行为，而不是重复增加同名配置。

建议拆为独立测试，给断言附场景信息，使用服务器握手减少 Windows 调度抖动干扰；覆盖声明长度、
流式正文、无长度正文、慢速分块与取消。若证实实现不符合契约，再针对实际锁定依赖修复。
Native HTTP 的阻塞调用已由正式应用的 ProjectTaskHost 放到工作线程，不应误报成当前 UI 线程阻塞。

验收：每个契约独立、重复执行可靠；错误码稳定；未改变写操作的重试/幂等语义。

### R4 — P1：Delay 等待消耗运行步数，执行结果依赖宿主轮询频率

**源码推导。** [execution.rs](../../blueprint/src/execution.rs) 的 `advance_flow` 在检查
`delay_remaining` 之前调用 `ctx.budget.step()`。因此即使没有执行新的图节点，单纯等待也会
消耗同次运行的 100,000 步预算。同样的图和同样的累计 elapsed，在不同调用次数下可能产生不同结果。

最小回归建议：进入非零 Delay 后反复以 `Duration::ZERO` 推进；仍处于等待状态时不应仅因
轮询次数耗尽“图执行步数”。取消检查仍须在等待期间生效，不能为了节省 fuel 而取消检查。

[独立蓝图应用](../../app/cell_blueprint/src/ui.rs) 的 `tick` 还会每次构造 Executor；构造计算
纯节点集合，推进又校验图。等待阶段重复这些工作没有必要。总运行步数上限也不是单帧耗时保证。

建议把取消检查、真正执行的指令 fuel、等待计时和单次推进预算分开；为长计算增加可恢复 Yield。
将验证与纯度分析绑定到不可变运行图版本，仍保留输入变化/循环/恢复时正确的值缓存阶段。

验收：等待不消耗执行 fuel；不同帧率下语义一致；取消仍及时；大计算能让出 UI；
副作用不因 Yield 重复执行，Delay 不重复登记。

### R5 — P1：独立 Blueprint 应用失焦后保留拖拽状态

**源码推导，作用域是 `app/cell_blueprint`，不是整个 EUI。**
[ui.rs](../../app/cell_blueprint/src/ui.rs) 把 PointerLeave 与 WindowFocus(false) 都映射到
`pointer_left()`；该方法只清空指针位置，没有取消 DragState 或 details_pointer_down。
随后 `pointer_moved()` 在 DragState::Node 时直接移动节点，没有要求新的按下事件。

[input/src/ui.rs](../../input/src/ui.rs) 的 `focus_lost()` 会清空按下状态并设置聚合 release 标志，
但有序事件流中发出的是 WindowFocus(false)，没有额外 PointerButton release。
旧应用只消费有序事件，不能依靠聚合标志结束拖拽。

反例：按下并拖动节点 → 窗口失焦 → 在窗口外松开 → 返回窗口普通移动。
源码路径会保留旧 Node drag，使没有按住鼠标的移动继续改变节点位置。

建议把窗口失焦/捕获丢失作为明确的交互 Cancel，清除瞬态状态，不伪造成功释放来提交连线或拖入资源。
把可复用画布交互提升到正式层，并与 EUI 的统一输入/捕获/取消契约对齐，避免在多个应用复制状态机。

验收：节点、连线、Palette 拖入、Inspector 按压都覆盖失焦/恢复；取消不产生额外事务；
正常释放与 Escape 仍保持原行为。

### R6 — P2：当前目录查询限制了输出，但仍是全 Catalog 扫描

**源码确认的复杂度，不是测得的卡顿。**
[explorer_projection.rs](../../project/src/explorer_projection.rs) 的 DirectChildren 投影仍遍历
`catalog.assets.values()` 后逐项筛选，并包含完整目录骨架。Remote 则从完整缓存快照裁剪。
这比构造所有资源条目更节省输出，但尚不是按目录索引或分页的查询协议。

Asset View 已有可见范围绘制与键盘滚动定位，不能继续写成“完全没有虚拟化”；
也不能把绘制虚拟化当成存储查询复杂度已经解决。

建议建立由项目 Revision/ChangeSet 驱动、可重建的 parent→children 索引；后续分页游标绑定版本。
导航/搜索/缩略图取消与优先级由读服务管理，不能为 UI 分页截断权威语义 Diff 或提交校验。

验收：1k/10k/100k 资源分别测冷/热目录切换、刷新与增量更新；记录扫描量、输出量、CPU 分位数与内存。
在数据证明前不宣称查询已从 O(N) 变为 O(当前目录条目)。

### R7 — P2：图形资源有驻留预算，但还不是多来源实时准备系统

**设计风险，现有文档已坦诚说明。** [graphics](../../graphics/README.md) 已拥有严格 SVG 准入、
有界几何、共享缓存和在用帧保活计账；[render](../../render/README.md) 已独立限制 GPU 几何、
resolve、MSAA 暂存和对照光栅。不能再把“需要加缓存/预算”写成完全未实现。

[vector_cache.rs](../../graphics/src/vector_cache.rs) 在新来源上先三角化，再按输出检查缓存准入。
输出和驻留预算不能单独约束算法临时内存、总运行时间或多来源同时准备的尾延迟。
首批消费者仅准备少量可见来源；扩大为复杂 Canvas/资源浏览器之前，应补充统一准备调度。

建议按来源修订、可见性与交互优先级排队，限制每帧 CPU 工作量，支持取消和失败诊断；
动态资源替换保留上一完整有效结果。GPU 清理应继续遵守旧帧引用，不牺牲已有正确计账。

验收：多来源冷启动、连续缩放、源替换、缓存压力、多个 Renderer 与旧帧存活；
区分准备 pass、合成 pass、普通 UI draw 数和真实 GPU 时间。
现有显式 ignored GPU 像素回读测试必须单独运行，普通 `cargo test` 不代表它们已执行。

### R8 — P2：可信宿主端口与外部自动化入口应进一步收窄

**设计建议，不是已确认权限绕过。** [session_port.rs](../../project/src/session_port.rs)
已明确标注 Catalog/Snapshot 为可信宿主视图，领域 query 是授权入口；Query/Command/Adapter/
External 已拆为子 trait，但组合 Handle 仍把这些能力同时暴露给持有者。
[project/src/lib.rs](../../project/src/lib.rs) 还公开底层与兼容发布入口。

建议保留核心实现，先通过窄 facade 区分：组合根注册 Adapter；编辑器调用受约束 Query/Command；
Agent/远端只使用授权领域发现与审阅后应用。不要把完整可信 SessionHandle 直接交给不可信插件。
兼容入口需标注合法消费者和淘汰条件，不能在未核对调用方前全部删除。

`dry_run` 仅校验，不是保证后续提交同一候选的令牌。需要“用户审阅哪个 Diff 就提交哪个 Diff”时，
使用已有 prepare_command / apply_prepared，重新核对 Revision、授权、Adapter 与源状态。

验收：权限撤销、版本变化、跨 Session 计划、重复 apply、失效分页游标等负例；
可信宿主元数据与面向外部的授权读取边界明确。

## 应保留与进一步明确的责任表

此表是对既有边界的归纳与下一步收敛建议，不授权新增依赖或格式迁移。

| 状态/能力 | 权威所有者 | 消费者应持有什么 | 不应发生 |
| --- | --- | --- | --- |
| 项目写入、Revision、保存、撤销/重做、恢复 | ProjectSession 编排；db 提供持久内核 | Session 窄端口、命令结果、只读投影 | 每个 Editor/Widget 各存一套项目历史 |
| Blueprint/UI/Scene/Prefab 作者语义 | 对应领域文档与 Adapter | 稳定 ID、明确属性、领域 Action | 把 GPU Handle、窗口状态或运行缓存持久化 |
| 字节/路径/原子替换 | cell_storage；工作区布局由现有 db/project 组合 | StoragePath、字节与稳定错误 | Storage 知道节点、Asset 语义或权限决策 |
| Widget 焦点、捕获、浮层和交互状态 | EUI UiRuntime/UiScene | 规范输入、UiAction、受控树访问 | 多个宿主/旧应用复制第二套焦点或捕获真相 |
| Browser 选择、导航、视图布局 | 应用/组件的用户表现状态 | 由 Session 投影的资源身份 | 把滚动/选择放进项目 Undo |
| 图标命名、包修订、光学变体 | cell_icons；应用选择包 | IconRef、源身份/修订 | 业务代码硬编码 SVG path 或 GPU 对象 |
| CPU 绘制数据、SVG 规范化/三角化 | cell_graphics | 源坐标几何、绘制区段、显式错误 | graphics 依赖 Widget、窗口、项目或 GPU |
| GPU 几何、纹理、MSAA、提交 | render | 中立绘制数据与准备结果 | 渲染负责保存项目或修改作者文档 |
| 时间推进、取消、输入事件与平台生命周期 | 对应宿主；Blueprint 定义执行语义 | 时间增量、取消、执行状态 | 等待轮询次数改变图语义 |
| Agent 对系统的操作 | 应用编排 + 授权语义端口 | 受限观察、prepare/apply、Diff/审计 | 以屏幕坐标、私有字段或磁盘写入绕过事务 |

`render → eui` 在当前依赖政策内，不能称为违规依赖。以后需要独立渲染后端或减少传递依赖时，
可评估把中立 atlas 上传描述与帧资源协议抽离；不应为了画出更漂亮的依赖图立即重拆所有 crate。
同理，ui_editor 当前依赖 EUI 做作者格式验证，不等于它应拥有窗口或 GPU。

## 三个下一工作包

### 1. 恢复可信的基础验证与正确性

优先处理 R1–R5：工具链和浏览器配对、Windows 工作区刷新、HTTP 两类独立回归、
Delay fuel 与失焦 Cancel。先补同输入失败用例，再修复，再执行真实平台回归。
完成标准是日志能定位失败层级、关键路径实际运行，不是扩大测试命令列表。

### 2. 统一产品入口与编辑事务闭环

正式交付以 `app/cell_editor` 为统一组合根；独立 Blueprint 应用、三个 Arena Workbench 和
Showcase 保留明确验证角色。每提升一种领域操作，都验收：打开项目 → 编辑 → 审阅/提交 →
跨编辑器切换 → Undo/Redo → 保存 → 关闭/重开 → 只读打开 → 外改冲突。

把 transient preview 与最终命令分离，定义开始/更新/提交/取消/失效。
一次拖拽不能把每个 PointerMove 无界扩张成永久历史，也不能让取消留下半次编辑。
这是一组需要补齐的验收契约，不代表所有现有编辑器已存在上述问题。

### 3. 建立规模预算，再继续增加重型能力

读路径先做目录索引与版本绑定分页，图形准备先做多来源调度，执行器先做可恢复时间片。
为输入延迟、CPU p95/p99、目录查询、几何准备、GPU 驻留/暂存与首帧分别建立基准。
大文件导入、复杂 SVG、库/包系统和更完整 3D 预览应逐项沿这些边界接入，避免同时扩张所有方向。

## 文档同步原则

本次修订面向当前入口与事实：系统总览的 graphics/icons 依赖、Browser 实现状态、prepare/apply
边界，以及文档导航、构建预检和 render 依赖/验证说明。

历史 ADR 的原始决策、获批计划中的“当时拟新增”、既有验收日志不应伪装成今天刚运行过的结果。
例如可缩放 SVG 计划已在页首记录实施状态，其历史方案正文可以保留；文档中心则应更新过时的“提案”标签。

以后每次修改跨 crate 所有权，要求源码/manifest、可执行依赖政策、当前总览和模块 README 同步；
验收记录带提交、平台、后端、输入规模与未执行项。文档检查器可以检查链接与结构，不能证明行为属实。

## 本次仍未覆盖的验证

完整工作区编译与测试、真实 Windows 修复验证、macOS/Windows/Web GUI、GPU 像素回读、
长时间运行、真实大项目性能、全量模糊测试与安全审计、全部平台故障恢复组合均未在本次环境执行。
现有 Mac AX 适配不等于 Windows UI Automation 或浏览器无障碍桥；生产 Remote 服务、
Library/Package 发布与多用户协作也不能因存在协议类型而宣称已交付。

后续修复应在本文各项下关联实际 Issue/PR 与证据，不仅把“待办”改成“完成”。
