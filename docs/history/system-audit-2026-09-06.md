# Cell 系统审计：代码、架构与 Astra 协作基线

审计日期：2026-09-06。源码基线：`10f5d5f660eb93b3e5c38ec2871ddfe109b3795b`。
工作区：`/Volumes/App/worktrees/bdb3/Cell`。

本文是该提交的审计快照与整改建议，不是新的权威架构，也不表示问题已经修复。
本次只新增审计材料，没有修改生产代码、Cargo manifest、现行 AGENTS.md 或现有架构文档。

配套材料：[Agent 指令改进草案](astra-repository-guidance-proposal-2026-09-06.md)、
[验证摘录](system-audit-2026-09-06-evidence.txt)。

## 结论

Cell 已有明确的基础层、领域模型、ProjectSession、事务、语义协议和平台适配边界。
本次检查未发现正式 crate 反向依赖 app/arena/examples 的 normal dependency，
ID、Permission、Semantics 等低层 crate 的当前依赖也基本符合主要边界。
这套方向值得保留。

需要优先修复的是跨模块契约：**提交成功的项目不一定能重开；恢复可能覆盖后续成功修改；
真实文档变更可能返回空 Diff；部分标为稳定的对象身份会被重用。**
这些问题会同时影响人工编辑、自动化测试和模型操作，不能靠更强模型或更多提示词补偿。

仓库对 Astra 的主要阻碍是：旧文档与新实现冲突、约束只有部分被工具执行、
构建基线没有固定、UI/Scene 的查询和 Action schema 尚未形成统一可发现入口。
应先建立可信的观察、修改、验证和恢复链路，再扩大模型自动写入范围。

## 方法与证据边界

- 盘点 38 个 workspace package、509 个 Rust 文件，共 189,342 行；包含测试、示例和实验代码。
- 盘点 164 份已有 Markdown；检查所有 manifest 和完整声明依赖图。
- 并行深查存储/权限/项目、运行时基础、领域编辑器；主审检查规则、文档、依赖、CI 和复现证据。
- 高风险调用链采用源码追踪及临时合成数据复现。没有把 `unwrap`、文件行数或重复片段数量直接当漏洞。
- **这是全工作区覆盖的首轮审计，不是 18.9 万行逐行证明，也不是无漏洞认证。**
- P1：应优先处理的数据丢失、不能重开、进程终止或重要审阅契约失效。
  P2：一般正确性、公开 API 契约或工程维护问题。本文没有确认 P0 事件。
- “运行确认”表示独立用例观察到错误行为；“源码确认”表示调用链明确但未做完整产品运行；
  “候选”表示还需要确认产品契约或运行条件。
- 两个子审计曾被工具侧安全检测中断；之后停止扩展相关安全用例，只继续普通数据完整性验证。
  已有局部日志保留证据边界；权限、symlink 和远程安全复现未执行。

## 已确认的代码问题

### C01 · P1 · 复制和删除已保存资源后，项目无法重新打开

**复现：** 新建临时 Desktop 项目，导入 `source.txt`，分别执行复制或删除。
两种命令均返回 `Applied`；关闭再打开，复制返回 `RevisionAssetMismatch`，
删除返回 `revision ... references missing asset ...`。

复制在 [transaction.rs](../../project/src/transaction.rs) 393–400 行克隆 AssetRecord 后只更新
ID、路径和时间，仍引用源资源的 current_revision；该 Revision 的 asset_id 属于源资源。
副本没有 working_copy，因此这条路径也没有发布副本的 Content 正文。

删除在同文件 458–470 行移除活动 AssetRecord，但留下 Catalog 中的 Revision。
Tombstone 位于项目会话状态中，db 的加载校验不知道它代表仍可解析的历史身份。

共因是两套不一致的校验：
[ProjectResourceState::validate](../../project/src/resource_operation.rs) 79–145 行不检查
Revision 归属；[db 的 validate_catalog](../../db/src/resource_repository.rs) 458–484 行严格检查。
会话可以成功发布 db 自己拒绝重新加载的状态。

**建议：** db 提供共享 Catalog 不变量校验，提交和加载都调用；复制创建归属新 AssetId 的
首个 Revision、复用 Blob，并明确 dirty 工作副本的复制规则。删除需要统一活动身份、
Tombstone 和历史版本的关系，不能通过直接删除历史 Revision 来掩盖问题。

**验收：** 导入/编辑保存 → 复制/删除 → Undo/Redo → 关闭重开 → Checkpoint/恢复的组合测试。
证据：两项 Desktop 合成用例运行确认。

### C02 · P1 · Checkpoint 失败后，恢复会覆盖之后成功的修改

[history.rs](../../project/src/history.rs) 460–469 行的 Checkpoint 提交错误分支只返回失败，
未像普通命令的 506–510 行那样设置 `recovery_required`。
[staging.rs](../../project/src/staging.rs) 492–500 行恢复 Prepared/Applying 日志时，又没有
根据当前 generation 判定旧日志是否已经过期。

**复现：** 仅让一次 Checkpoint 的发布批次失败，Prepared 日志保留；随后 CreateFolder
返回 Applied，目录在内存中存在；重开会话，成功创建的目录消失。

**建议：** 所有持久写入口共享失败状态机；留下恢复日志的失败必须阻止新写入。
恢复另加 generation/提交顺序验证，避免旧日志覆盖新状态。

**证据：** MemoryStorage 包装器故障注入，运行公共 ProjectResourceSession + ProjectStaging；
未模拟物理断电或真实 IndexedDB 故障。

### C03 · P1 · 外部 Content 修改被“成功重载”后仍会丢失

[history.rs](../../project/src/history.rs) 204–218 行只重载
`.cell/session/resource-state.json`；[open.rs](../../project/src/open.rs) 520–524 行随后
刷新外部变化基线，清除告警，没有把已变化的 Content 字节同步进工作副本。

**复现：** 导入文本并重开 clean 会话 → 外部修改 Content → 收到 ReloadAvailable →
reload 成功且 watcher 变为 Unchanged → 重命名资源。
最终新路径内容变回 `original`，外部修改所在的旧文件被删除。
写回路径见 [staging.rs](../../project/src/staging.rs) 158–174 行。

**建议：** 根据变化路径读取、验证并合并 Content，成功接收之后才能刷新 watcher baseline。
尚不支持接收的外部修改应维持 Conflict/ReloadAvailable，不能报告完成。

证据：Desktop 合成项目运行确认。

### C04 · P2 · Desktop 同路径移动会删除文件

[desktop.rs](../../storage/src/desktop.rs) 353–362 行实现为 copy 后 remove。
`move_path(p, p)` 会先覆盖自身，再删除唯一文件，最终返回 Ok。
MemoryStorage 的同路径行为则保留文件，跨后端契约不一致。

**建议：** 同目标定义为 no-op 或明确错误，在删除前检查目标身份；增加所有后端共享的
存储契约测试。大小写不敏感卷和路径别名应后续单独验证。

证据：临时目录运行确认完全相同 VirtualPath 的情况。未证明 Project Browser 会直接走该 API。

### C05 · P1 · Blueprint 数据环导致进程栈溢出

[execution.rs](https://github.com/wxohyer/cell/blob/10f5d5f660eb93b3e5c38ec2871ddfe109b3795b/blueprint/src/execution.rs) 331、553 行递归求上游值，未检查 active node、
数据深度或求值预算。执行流的步数限制不能约束这条数据递归路径。

编辑器在 [model.rs](../../editor/blueprint/src/model.rs) 821 行附近只禁止同节点自连；
1051–1078 行编译数据连接，1136 行只调用控制流校验。
历史正式调用路径见 `app/cell_blueprint/src/ui.rs` 463 行附近；独立应用已移除。

**复现：** 两个 Add 互连，Graph::connect 都成功，求值子进程以 stack overflow / SIGABRT 退出。

**建议：** 编译期校验数据环；运行期仍需 active set、深度/节点预算和取消，返回领域错误。
不能依赖 catch_unwind 捕获栈溢出。

证据：直接编译原 Blueprint 模块的隔离进程复现；应用调用链源码确认，未在真实 GUI 中制造崩溃。

### C06 · P1 · SVG/Path 曲线细分对极端数值不能收敛

[path.rs](../../math/src/path.rs) 152–165、181–200 行细分没有有限数检查、最大深度、
顶点预算或无进展退出条件。[svg_icon.rs](../../graphics/src/legacy/svg_icon.rs) 393 行附近
直接把 f64 坐标转为 f32；合法文本数字可能超出 f32 范围。

EUI 声明式入口见 [builder.rs](../../eui/src/declarative/builder.rs) 1268–1271 行，
绘制调用见 [uimesh.rs](../../graphics/src/paint.rs) 1174 行。

**复现：** 极大 SVG 坐标被成功解析为 infinity；contours 在 100ms watchdog 到期后被终止。
普通坐标对照立即完成；全部有限的 f32::MAX 控制点也会因中间算术溢出而进入相同路径。
不收敛原因由控制流确认，未长期运行以测量实际内存耗尽。

**建议：** 解析和变换后都验证数值；细分必须有深度、输出量及无进展限制，失败返回 Diagnostic。

### C07 · P1 · 有限正数时长仍能触发 Duration 转换 panic

[execution.rs](https://github.com/wxohyer/cell/blob/10f5d5f660eb93b3e5c38ec2871ddfe109b3795b/blueprint/src/execution.rs) 242–249、507 行附近只检查 finite/non-negative，
然后调用 `Duration::from_secs_f64`；编辑器编译在
[model.rs](../../editor/blueprint/src/model.rs) 970、1000 行附近也只有相同检查。

**复现：** Delay 接收 f64::MAX，转换发生 panic；PrintString 同类路径由源码确认。

**建议：** 使用可失败转换并映射领域错误，给时长设明确业务上限。所有入口共享同一验证函数。

### C08 · P2 · UI/Scene Action 未绑定完整 SemanticRef

[UI reference_widget](../../editor/ui/src/project_adapter.rs) 407–418 行和
[Scene reference_path](../../editor/scene/src/project_adapter.rs) 625–655 行只解析 path，
忽略 document/kind。Scene component 路径还没有核对所属 entity。
上层 [transaction.rs](../../project/src/transaction.rs) 57 行没有补充此校验。

已有局部合成日志显示：传入资源 B 的 SemanticRef，但操作资源 A 的工作副本，
UI/Scene 操作仍应用于 A；UI 错误 kind 也被接受。不同 UI 文档复用局部编号使普通错引用就可触发。

**建议：** 写入口校验 kind、document、完整路径及组件 owner；参数内嵌引用同样验证。
解析为经过验证的类型化目标后再执行领域操作。

**边界：** 已确认对象身份绑定问题，不代表绕过了项目 ACL 或远程认证。
工具安全中断后未扩展相关复现；较早日志中的其他测试夹具后来失败，不能称整份旧 harness 通过。

### C09 · P1 · Scene decode 接受不一致层级，后续编辑 panic

[SceneDocument::validate](../../editor/scene/src/lib.rs) 296–340 行从 roots 沿 children 遍历，
没有核对 root.parent、child.parent 与实际父节点是否一致。
[reorder](../../editor/scene/src/lib.rs) 197–204 行却直接 `expect("parent exists")`。

已有局部复现：root.parent 指向不存在的实体，decode 返回 Ok，reorder 随后 panic，已用
catch_unwind 捕获。父环、map key/内部 ID、组件清单双向一致性与 Transform 唯一性是额外源码风险，
不能一并算成已运行验证。

**建议：** 在 decode/validate 建立双向层级和组件不变量，消费者仍返回可处理错误。
此处应修复输入校验，不能只删除一个 expect。

### C10 · P1 · Blueprint 使用分页快照计算权威 Diff

[project_adapter.rs](../../editor/blueprint/src/project_adapter.rs) 120–133 行调用默认 SemanticQuery；
[semantics.rs](../../editor/blueprint/src/semantics.rs) 579 行默认 limit=256，Adapter 没有消费 next_cursor，
随后直接比较两个有限页。

**复现：** 300 个普通节点产生 601 个语义节点，移动第一页以外的普通节点，持久字节改变，
forward Diff 却为空。不能简单说“几十个图节点必定触发”，实际取决于 SemanticRef 排序和节点类型。

**影响：** Agent 审阅、Trace 和依赖 Diff 的投影遗漏修改。
当前 History 保存状态操作，不能据此直接断言 Undo 的文档内容损坏。

**建议：** 权威比较使用明确不分页的内部投影或遍历全部分页；外部查询继续分页。
验证 256/4096 边界、分页外修改和分页边界插删。

### C11 · P1 · UI/Scene 快照省略作者数据，真实修改返回空 Diff

[UI 节点投影](../../editor/ui/src/project_adapter.rs) 265–305 行缺少同级顺序；
[Scene entity 投影](../../editor/scene/src/project_adapter.rs) 370–395 行同样没有顺序；
同文件 479–500 行附近只投影部分 Renderer/Animator 字段。

**运行确认：** UI 同级排序、Scene root 排序、MeshRenderer material 替换均改变文档字节，
Diff 为空；UI 的 reverse_diff 也为空。
其他未逐项运行的遗漏包括 materials/shadow、controller/clips、Camera projection、
Light kind/color、Prefab mapping/overrides。属性名 normalize 还存在有损编码风险。

**建议：** 所有可修改的持久字段都必须有无损语义表示，顺序用有序 ID 列表或 index 表达。
同类 snapshot_diff 可共用底层比较器；各领域投影保持独立。

**验收：** 对每类 Action 验证“实质字节变化可以被 Diff 完整解释”，同时校验 reverse_diff。
只断言 Action Applied、History 长度增加或 Undo 成功不足以覆盖此问题。

### C12 · P2 · UI 任意位置 reorder 实现成交换

[widget_reorder](../../editor/ui/src/project_adapter.rs) 200–213 行把绝对 index 转成偏移，
调用 [move_sibling](../../editor/ui/src/lib.rs) 398–411 行的 `swap`。

**复现：** `[A,B,C]` 把 A 移到 index 2，实际 `[C,B,A]`，预期 `[B,C,A]`。
Scene 相同概念使用 remove/insert，跨领域行为不一致。

**建议：** 任意位置移动使用 remove/insert；相邻上移/下移可以复用它。
覆盖跨两个以上位置、越界及 no-op，并同步修复 C11 的顺序 Diff。

### C13 · P2 · 删除后新对象会重用旧的语义身份

[UI 编码](../../editor/ui/src/project_adapter.rs) 27–49 行不保存 ID 分配状态；
[from_document_parts](../../editor/ui/src/lib.rs) 204–218 行用现存最大 ID+1 重建。
每次 Adapter Action 都 decode/encode，所以无需关闭重开就能发生重用。

**复现：** 删除 Button ID=2，下一次创建 Label 又得到 ID=2，同 asset/path 指向另一个对象。
Blueprint [model.rs](../../editor/blueprint/src/model.rs) 730–740、762–767 行存在相同设计，后者仅源码确认。

**建议：** 使用类型化持久 ID，或保证分配历史在删除、重载和 Undo 后都不回退。
不能只加一个会被 Undo 回滚的 next_id 字段。Undo 恢复原对象的同一 ID 属于正确行为，
新建另一对象重用旧身份才是这里的问题。

### C14 · P2 · Control 的敏感值只在文本中脱敏

[service.rs](../../core/src/control/service.rs) 327–335 行 Describe 返回已脱敏 message，
但仍携带完整 Entry；[variable.rs](../../core/src/control/variable.rs) 123 行附近的快照包含
当前值、默认值及来源层；service 255 行又复制响应到事件队列。

**复现：** 注册合成 sensitive 文本变量，Read principal 获得的 message 为 `<redacted>`，
结构化 payload 和 event 仍包含合成原值。

**建议：** 分离内部快照与对外 DTO，在统一响应/事件边界处理敏感字段。
测试 JSON/payload/event，不只测试显示字符串。

**边界：** 当前只在测试中找到 sensitive 变量注册，未发现真实凭据泄漏或已部署的远程泄密。
List 已过滤 sensitive，持久变量注册也有保护，不把这些路径列为漏洞。

### C15 · P2 · Loop 缓存副作用，body 实际只执行一次

[execution.rs](https://github.com/wxohyer/cell/blob/10f5d5f660eb93b3e5c38ec2871ddfe109b3795b/blueprint/src/execution.rs) 285、338 行对所有节点结果查写缓存；
414 行附近的 Loop 反复读取同一 body，没有新的迭代求值范围。

**复现：** count=3、body=ConsoleLog，成功结果只有一条日志。
已有 [interpreter_tests.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/blueprint/tests/interpreter_tests.rs) 96 行附近只测试常量 body 最终值。

**建议：** 区分纯值计算与效果执行；缓存按运行/迭代限定，循环纳入统一预算、取消和 yield。
当前编辑器模板未暴露 Loop，因此这是 runtime 公开契约问题，不宣称当前 GUI 已出现该循环错误。

### C16 · P2 · Graph 静默接受不存在的数据 pin

[graph.rs](../../blueprint/src/graph.rs) 221 行附近把缺失 pin 视为 Any；
[execution.rs](https://github.com/wxohyer/cell/blob/10f5d5f660eb93b3e5c38ec2871ddfe109b3795b/blueprint/src/execution.rs) 553 行忽略 `_from_pin`。

**复现：** 从 Const 的不存在输出名连到 Output，connect 返回 Ok，求值仍返回 42。
模型生成拼错 pin 时可能得到貌似成功的错误图。

**建议：** connect 校验两端 pin 存在性和方向；求值显式接收输出 pin，其他图构建入口也调用 validate。
编辑器交互层已有部分 pin 检查，不把 runtime 缺口扩大成所有 GUI 连线都缺少校验。

### C17 · P2 · Vector/Object 同类型兼容判定缺失

[value.rs](../../blueprint/src/value.rs) 18 行附近的 can_cast_from 手工列举恒等转换，
遗漏 Vector/Object，而 cast_to 支持它们。

**复现：** Vector 输出连 expected=Vector 输入，报 `Vector -> Vector type mismatch`；
Object 同类遗漏由源码确认。

**建议：** 先统一接受 `self == from`，再处理跨类型转换；验证所有枚举值的恒等性及
can_cast_from/cast_to 一致性。

### C18 · P2 · 骨骼矩阵隐含父关节必须排在子关节前

[skeletal.rs](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/animation/src/skeletal.rs) 80–90 行按数组顺序计算，直接读取 out[parent]。
[glTF 导入器](https://github.com/wxohyer/cell/blob/45c60cf67ed0985035782b467a22f0ac8576a719/animation/src/io/gltf.rs) 53、67 行保留文件 joints 顺序，未建立拓扑求值顺序。

**复现：** 子在 index 0、父在 index 1，父 x=10、子 x=1，子全局 x 得到 1，期望 11；
父在前的对照得到 11。复现使用原 skeletal.rs 和 math rlib，Key 为仅提供字段的最小占位。

**建议：** 保持 joint index 与蒙皮数据对应，单独建立经校验的拓扑求值顺序。
未针对关节乱序执行 glTF 导入及实际渲染的端到端复现；本项运行确认的是公开 Skeleton 数学行为。

### C19 · P2 · Prefab 路由与 Adapter 能力不一致

[EditorRegistry](../../app/cell_editor/src/editor_registry.rs) 53–57 行将 Scene/Prefab 都路由到 Scene，
但 [SceneProjectAdapter](../../editor/scene/src/project_adapter.rs) 57–59 行只支持 Scene。
[transaction.rs](../../project/src/transaction.rs) 31–39 行会拒绝 Prefab 领域写入。

**运行确认：** supports(Scene)=true、supports(Prefab)=false；最终事务拒绝路径源码确认。
实例化 Prefab 引用是另一能力，不能证明 Prefab Definition 编辑已完成。

**建议：** 实现明确的 Prefab 文档与 Adapter，或将当前不支持的定义编辑表现为只读 Inspector，
让路由、能力查询、文档保持一致。

## 待确认安全风险

### Q01 · Project 授权丢失资源目标作用域

[history.rs](../../project/src/history.rs) 594–604 行 authorize 只接收 principal/capability，
固定使用项目根 scope；命令及 Undo/Redo 没有把 affected_assets 转成目标 scope。
db 的 AuthorizedResourceRepository 则按资源 scope 授权。

**推断：** 若产品允许用项目 capability 在子资源 scope 上设 Allow/Deny，
项目根请求不会匹配这些更具体规则，可能放行受保护资源，也可能拒绝本应允许的局部操作。
需先明确 project.* capability 是否刻意只定义项目级授权。

建议把每个 ChangeSet 的 capability/scope 集合作为受检目标，覆盖批量操作与 Undo/Redo。
本次仅源码审计，没有运行权限用例，不能称为已确认 ACL 提权或远程漏洞。

### Q02 · Web Remote 超时只覆盖响应头

[remote_http.rs](../../project/src/remote_http.rs) 983–997 行 fetch 返回后立即清除 abort timer，
然后才等待完整 array_buffer。响应正文没有保留这个 deadline，也没有显式正文大小预算。
这是源码层面的超时/资源边界缺口；本次没有慢响应浏览器或远程服务复现。

建议 deadline 覆盖完整读取，统一正文大小、取消及错误码。Remote 目前明确只有客户端，
不把尚未部署服务或账户系统本身当认证漏洞。

## 冗余与不合理设计

### D01 · 多份持久状态与多套校验形成真实分叉

`.cell/catalog.json`、session JSON 内嵌 Catalog、working copy bytes、Content 和 Blob 各有合理用途，
问题是缺少统一的权威关系及联合不变量。C01、C03 已证明写入与重开/重载会分叉。

建议先定义每类信息的唯一权威和投影更新协议，再统一验证。
不要直接删除看起来重复的 Content 或 session 文件，否则会破坏现有作者文件、恢复或工作副本契约。

### D02 · 每次局部编辑都持久化大量重复数据，journal 缺少容量策略

[staging.rs](../../project/src/staging.rs) 51–69 行序列化完整 ProjectResourceState 与独立 Catalog；
状态中含所有 working_copies 的 bytes，stage 又存完整 before/after。
同文件 511–512 行保留已完成 journal，本次未找到配套压缩/清理路径。
内存 History 的限制不能限制磁盘 journal 增长。

这是源码确认的写入与存储放大设计，尚无本次大项目性能测量，不能编造性能倍数。
建议先测 1/100/1000 次编辑的写入字节、磁盘增长、峰值内存和重开时间，再设计内容块引用与保留根。
活动 Undo、Checkpoint、恢复窗口必须进入保留策略，不能简单按时间删文件。

### D03 · 三套语义比较器及手工字段表重复维护

Blueprint/UI/Scene 各自实现 snapshot_diff，见
[editor](../../editor/blueprint/src/project_adapter.rs) 273 行、
[ui_editor](../../editor/ui/src/project_adapter.rs) 315 行、
[scene_editor](../../editor/scene/src/project_adapter.rs) 557 行。
领域字段、Action 分派与投影重复手工维护，C11 已证实字段投影遗漏。
C10 另暴露内部权威快照与外部分页查询边界混用，需要分别修复。

建议公共层只抽取确定性比较与协议校验，领域 schema 决定可观察、可写字段。
不得把 Blueprint/UI/Scene 文档模型和高层页面一起合并。

### D04 · 三个 Arena Controller 重复项目接入，验证入口逐渐偏离正式应用

三个历史 Arena Controller（`arena/cell_blueprint_workbench/src/project_controller.rs`、
`arena/cell_ui_workbench/src/project_controller.rs`、
`arena/cell_scene_workbench/src/project_controller.rs`）从 30 行附近开始
重复 Desktop session、Explorer view state 和错误处理。
正式 cell_editor 则使用 ProjectSessionHandle/异步任务队列。

精确 30 行片段扫描有 190 个重叠匹配窗口，**这不是 190 个独立重复实现**。
代码相似本身不等于应该合并。真正应复用的是低层 Provider/Session/投影契约与契约测试，
保留用户已选定的三个独立高层布局。Arena 应标清“独立演练入口”及与正式路径不同之处。

### D05 · 基础依赖存在只为满足历史规则而保留的边

[math](../../math/Cargo.toml) 和 [blueprint](../../blueprint/Cargo.toml) 直接依赖 cell_core，
本次源码搜索未找到使用；input 的 core 使用在 ECS plugin，关闭 ecs 仍硬依赖 core。
这会让 animation/math 等纯算法路径传递带入控制/权限基础。

建议先用依赖使用工具与 no-default-features 构建验证，再移除无用途边或改为 feature 可选。
这是候选瘦身范围，不应为了统一形式反向给 EUI/UI/Scene 补更多 core 依赖。

### D06 · Astra 操作 Cell 的可发现接口尚未闭环

[ProjectDomainAdapter](../../project/src/domain.rs) 13–27 行只有 create/apply/validate；
[QueryPort](../../project/src/session_port.rs) 98–129 行主要返回项目与资源视图。
UI/Scene snapshot 是私有方法，affordances 为空；不能从统一公开接口完整查询领域 schema 和可执行操作。

[Scene 架构文档](../architecture/scene-document-system.md) 124–125 行却描述 Agent 可先读组件 schema/当前值。
方向合理，但应明确当前能力层级，避免下一次模型任务把目标当现成接口。

建议先补公开只读 query/schema/affordance，再修复 C08/C10/C11/C13 的身份和 Diff 契约，
最后接工具层。业务内核继续保持模型无关，不为 Astra 直接耦合 OpenAI API。

### D07 · Control 队列缺少接入持续自动化时的预算

[service.rs](../../core/src/control/service.rs) 78、135–140 行使用无界 mpsc，并一次收集处理所有请求。
生产调用未找到，因此这是接入前门禁，不是现存远程拒绝服务事件。
后续需定义容量、每帧预算、请求大小、取消及过载错误。

## AGENTS.md、架构文档与工程门禁

### G01 · 规则和事实互相冲突，会诱导重复实现

| 位置 | 当前问题 | 应修正为 |
| --- | --- | --- |
| [AGENTS.md](../../AGENTS.md) 24 行 | 声称所有 UI 组件都封装在 eui，与 eui_components 正式职责矛盾 | 基础 Widget 属 eui，应用组合控件属 eui_components，业务页面属组合根 |
| [module-boundaries](../architecture/module-boundaries.md) 11 行 | 仍称资源事务、Web 租约、编辑器接入未实现 | 以现有 session/transaction/web_lease 与测试更新当前事实 |
| [dependencies](../architecture/dependencies.md) 48 行 | 仍称 Project 只有 M1 契约和内存状态机 | 已落地能力与未完成事项分开 |
| 同文件 31、50–51 行 | 要求所有非基础项目直接依赖 core，实际多个正式 crate/app 没有且不需要 | 依职责和实际使用声明依赖 |
| [input README](../../input/README.md) 104–106、142 行；[design](../../input/docs/design.md) 210–215 行 | 同一模块同时描述新版无 EUI 依赖和旧 eui feature/UiInputFrame::apply | 删除失效契约，保留 Cargo.toml 的 ecs 当前事实 |
| [build-and-test](../development/build-and-test.md) 35 行附近 | 将每个任务导向已完成 M0–M8 的实施计划及 Stop Gate | 新任务按当前门禁执行，历史计划只供追溯 |
| [AGENTS.md](../../AGENTS.md) 55 行 | 尾部残留不成对代码围栏 | 清理格式残留 |

根 README、overview、dependencies、module-boundaries、生成依赖图与 ADR 同时描述相近事实。
建议生成图负责当前边，dependencies 负责规则与理由，module-boundaries 负责职责；
overview 保留摘要和导航。ADR 保留历史并明确 superseded，历史计划不要重新成为日常执行指令。

### G02 · 架构检查“通过”并不代表主要规则已被检查

[workspace_dependencies.py](../../scripts/workspace_dependencies.py) 35–42 行只检查部分 normal 边：
正式→应用、Storage→内部 crate、Project 的允许集合；没有执行 ID、Permission、Semantics、
Core、Blueprint/Editor、EUI Components 等完整规则，dev/build 边直接跳过。

**隔离验证：** 模拟 metadata 加入无须形成 normal 依赖环的违规边，先生成图再执行 --check：
`cell_id→cell_storage`、`cell_permission→cell_storage`、`cell_semantics→cell_permission`、
`cell_core→cell_storage`、`eui_components→cell_project/eui_winit` 都未报错。
测试还显示 `math→cell_editor` dev 边未检查。
这是对检查器的合成输入测试，没有修改 manifest，也不宣称这些边目前真的存在。

**建议：** 规则放入可审阅的允许/禁止表，覆盖 normal/optional/target/dev/build 的明确政策；
每条禁止规则有一个负向测试。图生成与规则检查分离，更新图不能自动使违规边合法化。

### G03 · 构建不可复现，严格 Clippy 基线也未通过

- [.gitignore](../../.gitignore) 14 行忽略根 Cargo.lock；仓库没有跟踪 lock，也没有 rust-toolchain 文件。
  这个 workspace 包含应用，开发机与 CI 会受依赖解析时间和工具链漂移影响。
- [CI](../../.github/workflows/rust.yml) 65 行固定 wasm-bindgen-cli=0.2.126，依赖侧采用范围版本且未锁定，
  将来容易出现 test runner 与 wasm-bindgen schema 不匹配；本次尚未遇到此错误。
- 本次 Rust 1.90.0 下执行仓库要求的严格 Clippy 失败：
  [execution.rs](https://github.com/wxohyer/cell/blob/10f5d5f660eb93b3e5c38ec2871ddfe109b3795b/blueprint/src/execution.rs) 229、239 行 needless_borrow；
  [font/system.rs](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/eui/src/font/system.rs) 237 行 too_many_arguments。
  本地结果不能代替线上 CI 状态，但同一门禁在当前基线上不能通过。
- Cargo profile 还保留已不存在的 `wasm_debug_demo` package override，构建输出持续警告。

**建议：** 跟踪应用工作区锁文件，固定经过 Native/Web 验证的工具链；CI 使用 --locked，
runner 与锁定依赖共同更新。历史 Clippy 清理做单独的小提交；不要全面 allow 警告。
当前工具链验证成功不等于已经测得项目 MSRV。

### G04 · 主要平台与回归组合没有完全进入持续验证

现有 CI 已有 Linux、Windows 子集、Chrome Web Storage/Session 测试，以及单独的定时 Browser 性能任务；
不能说项目没有 CI 或没有 Web 测试。

但 [rust.yml](../../.github/workflows/rust.yml) 没有 macOS job，主平台的菜单、IME、Metal 与文件系统行为
缺少相应持续门禁。CI 测试命令是 cargo test，不等同于文档的 --workspace --all-targets；
Cargo 默认在 workspace 根会选择成员，不能误报为“只测试一个根包”。

现有单功能测试没有覆盖 C01–C03 的组合生命周期，也没有用完整变更结果约束 Diff。
建议加入“创建→编辑→保存→复制/删除→Undo→重开→恢复”的矩阵；UI/Scene/Blueprint Adapter 共用
身份、Revision、dry-run、Diff 与能力一致性契约测试。GPU、浏览器和交互测试独立报告。

本机没有 cargo-audit，本次没有完成依赖漏洞数据库扫描，不声明“无已知 CVE”。

## 面向 Astra 的工作方式

OpenAI 的 Astra 指南明确建议审计 AGENTS.md/skill 指令冲突，并明确自主推进、子代理分工和测试范围。
这与本次发现的仓库问题相符。模型相关建议只采用这类工作方式，不将模型能力当作代码契约。
来源：[Astra 官方指南](https://developers.openai.com/api/docs/guides/latest-model)。

建议分清两件事：

1. **Astra 帮助开发 Cell：** 简洁一致的仓库指令、可复制环境、路径到验证命令的映射、证据化交付。
2. **Astra 作为 Cell 中的 Agent：** 稳定可发现的 query/schema、完整目标身份、权限、Revision、可靠 Diff、
   事务与恢复。这一项必须先通过 C01–C14 涉及的底层契约验收。

配套 [指令草案](astra-repository-guidance-proposal-2026-09-06.md) 包含可评审的根 AGENTS 结构、
模块导航方案、验证矩阵和固定任务评测建议；它尚未替换当前生效规则。
没有必要把全部模块知识堆进根 AGENTS，也没有必要把提示词写进 Rust 领域模型。

## 建议整改顺序

以下是新审计的四个阶段，区别于历史 M0–M8；每阶段按问题拆独立可回退提交，不做一次性全库重构。

| 阶段 | 范围 | 完成门禁 |
| --- | --- | --- |
| A · 可信开发基线 | G01–G04；修正文档事实、根指令、锁文件/工具链、Clippy、架构负向测试 | 文档无冲突；全新检出可验证；每条架构禁令能被检查器拒绝 |
| B · 数据与运行安全 | C01–C09；确认 Q01 授权范围 | 每个复现转为失败前/修复后回归；保存后可重开；失败后成功结果不丢；输入异常可控返回 |
| C · 语义与身份 | C10–C19、D06 | 所有持久操作 Diff 完整；ID 不误复用；路由/能力/schema 一致；只读查询可发现 |
| D · 有证据的去重与容量治理 | D01–D05、D07、Q02 | 根据测量减少重复写与磁盘增长；低层复用；三个高层布局保持独立；跨平台契约不退化 |

不建议同时重写 Project、db、三个 Editor 和 EUI。先把最小失败用例纳入回归，
再按不变量逐个修复；结构性迁移要先给数据格式映射、兼容/回滚策略和运行门禁。

## 本次验证结果

| 检查 | 结果与边界 |
| --- | --- |
| 起始 Git 状态 | 干净；默认 status 因共享 Git LFS tmp 写权限失败，使用仅本次命令禁用 fsmonitor/LFS filter 的只读 status 确认；未改 Git 配置 |
| cargo metadata | 成功，38 个 package；所有声明内部边纳入盘点 |
| 文档检查 | 原始 164 份 Markdown 通过；新增审计材料后 166 份通过，diff --check 通过；检查的是结构/链接/生成资产，不证明语义与代码一致 |
| cargo fmt --all -- --check | 通过 |
| 依赖图 --check | 通过；G02 已证明规则覆盖不足 |
| 原目录全量测试首次尝试 | 被未展开的 LFS 字体阻断，不计为业务代码失败 |
| 原目录基础 13 包测试 | 350 passed，0 failed，包含该次执行的 doctest；不是全库总数 |
| 隔离副本 | 复制 1002 个 Git 跟踪文件；100 个 LFS 对象均从现有本地缓存读取并校验 SHA-256；原文件未改，未下载新资源 |
| 副本全量 --workspace --all-targets | 首段 1063 passed、1 ignored，随后 1 个 GPU 用例因沙箱找不到 Metal adapter 失败，中止 |
| GPU 与剩余包补跑 | 在已获工具审批的非沙箱环境补跑 render/scene_editor/sdf/ui_editor/ui_showcase/widgets：71 passed，包括 shared_ui_atlas；与首段存在重复，不把数字简单相加，不称为单条全量命令一次通过 |
| 严格 Clippy | 失败，见 G03；首批错误后停止，不声称已列完所有 lint |
| WASM 编译 | cell_storage/cell_project/cell_editor/cell_blueprint/cell_app 五包检查通过；相关依赖随之编译 |
| 独立复现 | 存储 5 项；编辑器普通用例与早期局部日志；运行时隔离用例。用例断言错误行为成立，不能当产品验收通过 |
| GUI/浏览器/Windows 运行 | 未执行实际窗口交互、浏览器页面或 Windows 运行；GPU 离屏测试不等于视觉验收 |
| 依赖漏洞数据库、远程服务、权限攻击复现 | 未执行；没有给出安全通过结论 |

### 覆盖清单

| 区域 | 本次深度 |
| --- | --- |
| AGENTS、README、docs、38 manifests、CI、scripts | 规则/导航/依赖/验证全域盘点，关键冲突逐处核验；未逐段审阅所有产品 PRD |
| storage/permission/db/project | 深查 Desktop/Memory、scope/policy、Catalog、transaction/history/staging、open/external；Web/remote/lease 重点抽样 |
| core/blueprint/math/animation | 深查 Control、图求值、SVG/Path、骨骼；其他算法/格式/运行时结构抽样 |
| id/semantics/input/perf/console | README/契约/依赖检查，ID/协议、配置生命周期、Console 脱敏、perf 抽样 |
| editor/ui_editor/scene_editor | 领域模型、编码、身份、Action、snapshot/Diff 和 Project 接入深查 |
| eui/eui_components/eui_control/eui_winit/render | Widget/语义/布局状态、Browser/Workbench、宿主/剪贴板、渲染输入/Surface/Atlas 重点抽样；自动化测试覆盖更广 |
| app/arena/examples | 组合边界、Controller/Registry、正式运行调用点及重复代码检查；没有逐函数审阅全部演示 |

下一轮仍值得单独安排：Web 多 Tab/锁与恢复竞态、真实断电恢复、数据库旧格式迁移、
大工程写入/打开性能、全部导入格式和着色器、主平台 GUI/IME/菜单、依赖安全数据库。
这些是明确的未覆盖项，不削弱已复现问题，也不应被误写成已经验收。

源码位置更新：上述旧 math SVG/UI Mesh 入口已在 G1 迁至 cell_graphics；历史结论仍对应文首基线。
