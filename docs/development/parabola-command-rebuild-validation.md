# 二次函数课件命令重建验证

## 本轮范围

- 日期：2026-11-06。
- 源码基线：`89ccf10c98802bea67501414480fcc369b33a3aa`。
- 工作分支：`codex/parabola-command-authoring`。
- 用户已批准必要代码修改，要求分阶段接入正式命令并完成测试，再从空项目通过命令重建课件、优化排版与交互；不导入旧项目。
- 可控生成物：`/Volumes/App/codex/cell-parabola-initial-20261106`。

本轮沿用初始 1.0 作者格式与统一 Project Command / ProjectSession。领域规则归 UI 和
Blueprint Adapter，Project 编排身份、权限、事务、历史、保存与恢复；Storage 不识别
二次函数、具体节点或函数库。旧课件只作功能参考，其正文、旧容器和历史不作为新的
作者输入，也不通过可信模板或整正文 setter 安装到新项目。

## 阶段门

| 阶段 | 实际目标 | 退出证据 |
| --- | --- | --- |
| S1 确认身份 | 新附件、声明、图、节点、Pin、Handler 和 Plot series 的身份绑定原 Project CID、source cursor、owner 与完整请求 | 同请求重准备/冷重放相等；新 CID 分叉身份不同；错误 owner/source/birth 拒绝；嵌套与错误路径恢复身份 scope |
| S2 领域命令 | 复用已有领域 reducer，接入本地 inline 行为、变量、函数、事件、图构造、Plot 和必要样式编辑 | 一次确认一次事务；取消零作者变化；完整双向 Diff；失败原子性与预算边界 |
| S3 局部持久记录 | 增量只保存实际改变记录，保留原请求和确认来源，冷重放重执行相同领域规则 | 禁根/整图替换；严格字段、路径、旧值和顺序核对；原 source reprepare；Undo/Redo 与保存重开 |
| S4 命令创建课件 | 从空项目逐正式命令创建 UI、数学行为、绑定和曲线，使用每步返回的实际身份 | 可审阅命令/回执记录；无旧项目导入；完整课件保存及新进程重开 |
| S5 使用验收 | 检查改进后的布局、交互和数学结果 | 实际 Native/浏览器证据、不同窗口尺寸、错误输入/取消/切换/重置、曲线与性质一致性 |

静态 schema 中出现操作名不证明当前项目可写。退出门须使用真实有效能力、原 context
和正式 prepare/apply 路径；不能以测试 fixture 直接修改作者正文代替命令接入。

## 独立审查关注点

1. `ProjectDomainPrepareContext` 不是授权凭据，delta 内的 context 只是声明。冷路径必须
   从原存储 Author 请求重建可信来源，再重新 prepare 并比较完整结果，拒绝 caller 自报
   的 CID/cursor/owner/revision 冒用。
2. 局部 patch 需要封闭路径与严格形状：拒绝根替换、已有附件或图整体替换、重复或祖先
   重叠路径、非规范数组索引/转义、缺失的必填可空字段，以及错误旧值或跨 owner Ref。
   小 patch 不能取代完整当前作者不变量和完整双向 Diff。
3. 新创建身份需要 scoped、确定性分配，不能仅依靠 `request_id`。scope 必须经 RAII 在
   嵌套、错误和 panic 展开时恢复，不跨异步等待保留进程状态；恢复与重准备使用相同来源。
4. 新结构动作若执行全 host 校验、JSON 树构造或完整重编码，应在原作业预算内为实际
   工作与留存预付。增量字节小不意味着正文扫描免费；不提高预算、不为课件或节点加特判。
5. 现有 scalar/property typed 路径继续优先。合法 `Some`、原 `Err` 和预算失败保持原
   语义，不通过宽结构 producer 或 DomainFull 吞错。新 batch 限定一个明确图范围，并
   对动作数、编码字节与工作量设界，不接收作者 `GraphData` 或任意现有节点正文。
6. 不重新引入格式兼容、能力协商、自动迁移或第二作者权威。运行时 Host 的执行能力
   要求仍是独立合同，不与已删除的项目格式协商混同。

## 代码审查对应

以下为进行中的源码审查位置，不作为运行通过收据：

- `editor/blueprint/src/behavior_author_identity.rs` 为完整同步 reducer 建立确认身份 scope；
  请求由 256 KiB bounded Writer 编码后取摘要，namespace 还绑定原 Project/CID/source
  cursor、owner 和作者 revision。纯候选保持既有临时身份；确认创建必须经当前 source。
- `editor/blueprint/src/graph_actions.rs` 只处理一个现存图中的闭合普通动作集合、局部别名
  与完整现有 Ref，子请求身份从同一确认 scope 发行；没有 GraphData/NodeData 安装入口。
- `editor/ui/src/authoring_effect.rs` 使用明确 `Missing`/`Present { value }` 区分不存在和
  显式 JSON null，记录原请求及不授予权限的 Birth 声明。严格 decode 做形状准入；
  transition 的原 reducer 重演和 Core 的 original Author 重准备共同完成来源校验。
- `project/src/reference_format/load.rs` 的原 typed cause 路径按真实项目、owner、原 CID
  和原 source cursor 重新建立 `ProjectDomainPrepareContext`，再调用
  `prepare_action_with_context` 并比较确切持久 Delta。此共享路径不识别 UI/二次函数类别。
- `ProjectDomainWorkingState::requires_transition_budget_for` 为一个固定局部 discriminator
  选择原 transition 费用合同，默认继续委托原 root-wide 方法；它不做预付前的正文扫描或
  验证。复用还要求 Adapter 独立声明纯规则合同和本作业已完成的真实 transition 证明。
- `reference_format/load_transition_reuse.rs` 的私有证明保留已经鲜读、核 hash、完成 reducer
  和后验验证的实际 payload。测量与 clone/codec/scope 留存先由原预算预付；再次消费时
  核对相同 resolver scope、Adapter、完整对象引用、owner/image/revision/codec/方向和
  source/result Arc，并以该实际 payload 重新查询两端的选择资格。读取、原 cause/Diff、
  当前权限与领域规则仍走原检查；Core 不识别 UI/二次函数标签，不向其它 delta 借信用。

## 同作业预算与当前内存源审查

`supports_native_typed_cause_settlement_for(request)` 是通用的逐请求强合同，默认仍使用
原 root-wide 声明。UI 的实现只读取固定操作名与当前缓存的 sparse 资格；只有新的
authoring record producer 且未走既有 sparse 路径时选中。旧 property、structure 与
普通 sparse 修改不会因同一 root 增加新能力而获得该结算。非空成功 producer 的新增
留存限于返回的 Delta 和双向 Diff；临时确认身份 scope、候选编辑器与临时 JSON 同步释放，
不得在其它全局或私有缓存中保留新的作者数据。

该结论只覆盖当前固定 `UiBehaviorHost` 与经正式完整 opener 建立的 UI 根。schema
环境沿原 `prepare_authoring_environment` 预付；全局空字体 cache 控制块已由来源根的
完整 opener 创建，当前 cause 不插入 faces。Plot 的全局 SOURCE 不在当前 authoring
调用链上。任意第三方 Host 的副作用不能由此自动获得纯度声明。no-op 分支会保留
`authoring_noop` request/proof witness，因此明确排除在非空 producer 的强合同外，
也不能生成作者历史。

`reference_domain_full::replay_typed_cause` 仍先核当前 typed 上界的原 Hot 可行性，再锁定
原完整 escrow 峰值，运行当前 persistent-action validator 和真实原请求 producer。
`load.rs` 以原 Author 请求的真实 Project、owner、CID 和 source cursor 建立 context，
重新生成的确切 Delta 必须匹配刚读取且核 hash 的存储对象。新的强合同成功分支只对
实际新保留的双向 Diff 和局部 ChangeSet shell 收 Resident；已由外层 codec 付费的原
decoded Delta 直接移入 operation，临时 `prepared.delta` 随原调用释放，缓存的旧/新
根不能再冒充新增留存。原作业已经消费的 Resident 不退，Work 和 Stage 的原额度全部
收取；失败消费原锁定峰值。Full、缺少强合同、缺少完整界限和已有 metrics 路径保留
各自原费用与失败行为。无 producer 的已验证同作业借用检查仍有独立准入合同，不能把
这项有限信用转成免费 producer 或跨作业的来源证明。

`reference_native_typed_source.rs` 新增的是私有、不可序列化的 Session 源协议，
`Capture` 只能从实际 `ProjectResourceSession` 取得，不能由 DTO/调用者自行声明。
当前适用范围为确切当前内存根、无 Saved 选择、无 tombstone/active Archive/selected
Archive、无引用/pins/auxiliary，以及独立的逐请求
`supports_native_typed_source_validation_for` 显式 opt-in。该合同默认 false，只承诺
已准入 typed 请求的当前 persistent-action validator 为有界、确定性、纯借用；
它与 cause 留存结算及 transition 复用分开，不能为旧 sparse 请求授予这两项信用。
`DomainTypedAttempt::Typed` 只由原作业的真实 producer 生成，携带已经付过的 typed A；
只有实际 `Some(A)` 可选择新源协议。无 A 时继续原 `WithWitness` 路径，Full 与资源
动作也不借此进入 typed 新路。source selector 只是候选 opt-in，不能单独证明当前请求
合法或 A 存在；实际 A 为 None 时保留前置 capture 已消费的费用，不能写成零费用保证。
未 opt-in 的 Adapter/请求仍沿默认 false，不产生该 capture 费用。完整 fresh
`FrozenResourceSource` 仍核 StateRoot、
Saved 表、owner/Image/codec/revision 与原请求；完成时再核相同 root/Adapter Arc、
root id、cursor、当前权限/规则及已有 physical read 的 HEAD/ACK/owned-plan lineage。
完成端再次查询独立 source selector，并要求当前 A 确切等于本作业已付 A 且仍符合原
Hot 上界；当前 A hook 的输入扫描先按其声明预付，borrowed-validator 的测量另预付
完整请求扫描。任何这些条件撤销都不能安装新作者结果。
只有这些条件同时成立才避免重新构造已经由 Session 持有的当前作者历史；后续新进程
冷开仍须完整认证历史，不继承该内存证明。未知、Full、资源动作或不满足条件的请求
继续使用原路径。该模块没有新的持久 envelope 或版本。

UI 旧局部 property A 使用新的 `property_scope.rs` 数字缓存：每个 scope 仅保存当前
node/完整 widget semantic row 的编码字节计数、class 数量和原局部 reducer 资格。
初次构造不能借 wide opener 的 `None` 免费分配；`working_open_upper` 在已有严格
source-shape 的实际 node 计数之后、宽 profile 返回 `None` 之前，明确向原池预付
这份缓存的 Work/Stage/Resident。构造上界使用现有公开 PersistentMap 分配合同，
最终留存按每个 key 的真实 branch 和 Arc<CopyScope> 布局计量，后续副本仅复制已改
路径。新 authoring A、完整 retained bound 和原受控 metrics 均包含对应缓存留存。
属性 A 的 hook 只扫描已预付的请求，读取确切 owner/target 的缓存 scope，不物化
Blueprint 或未编辑后代；原 reducer、完整属性 Diff、根属性/资源/Host 敏感回退继续
负责准入。S5 冻结候选的局部 A 两项边界测试，以及正式 Command 32 次未保存属性
编辑和 authoring 合集结果已记录在下方中间收据；它们不代替最终宽课件或 GUI 门。

capture 的前置资格已按通用逐请求 selector 排除未选中的旧请求，再尝试建立 physical
observer；不再等实际 Delta 产生后才排除。`try_capture_physical_read` 在同一 lane 锁内
先核 observer 数、有限 HEAD 窗口和当前 HEAD 上界；容量或 optional 资格不足时，在
任何新证明收费/分配前返回 `None`，继续原 `WithWitness` 路径。SavedPresent 原分支
仍使用 strict `capture_physical_read`，没有把其必要来源观察改成 optional。新增回归
源码比较未选请求和禁用新协议的原 allowance，并覆盖 256 observer 饱和时的原路径；
`logs/s3-native-request-capture-tests.log` 已实际通过 15 项，包括这个压力回归。
随后独立 source 合同和 paid-A 检查的
`logs/s3-native-independent-source-tests-2.log` 实际通过 17 项，包括 source=true、
cause=false、transition=false、Adapter reuse=false/retained-validator=false 时连续
16 次真实 Command 仅执行 16 次 producer/16 次 reducer 并保留完整历史，无 A 时回原
`WithWitness`，以及完成端 source selector 撤销和当前 A 改变的拒绝。

当前生产 UI 的 `supports_same_job_saved_image_reuse` 已明确返回 true；Frozen Save 和
Checkpoint Save 仍为 false。SavedImage 选择沿原 Core 合同，只借本次冷恢复中已完整
验证的确切闭合 Image；仍核最新 profile、权限、实际物理来源与最后 RawBody 的 fresh
读取。测试包含开关前后完整状态相等、末次 raw corruption 拒绝和当前 profile 缩窄
拒绝。Frozen/Checkpoint 的测试专用开关结果不授予生产 opt-in。

原 smoke06 已保存项目在生产默认开关下的只读冷开，得到 91,764 字节确切作者作品，
见 `logs/s4-existing-ui-saved-image-true.log`。这收口了该中间 smoke 项目的此前 cold
预算失败，不能冒称更宽的最终课件已创建、保存或冷开通过。原失败与后续成功均应
保留；最终课件的完整命令记录、文件 hash 比较与新进程验收仍按最终阶段门记录。

格式登记把新的 `AuthoringEffect` 作为 Project typed history 内部 DTO 审查，不伪造新的
作者 envelope。请求 hash、临时 JSON record 视图、严格 shape witness 和 canonical 比较
分别登记实际 Serde 边界，所有当前格式仍使用整数 `1`，没有格式迁移或兼容 reader。

## S6 未发布 record path 的变更范围

S6a 为 `Segment` 增加 `Node(UiNodeId)`。当前完整枚举是 `Key(String)`、`Index(u32)`、
`Node(UiNodeId)`；只有根 `nodes` 数组的第 2 个 segment 可以是 Node。作者 codec 的
节点数组按完整 typed NodeId 唯一规范排序，新增或删除一个节点据此记录一条稳定
Node 路径，不再因序列位置变化重写后续未变节点。其它有序数组继续使用 Index，
child/Pin/声明顺序的含义没有交给 Node 查询替代。

源码审查确认：拒绝根节点数组整体替换、`nodes/Index`、其它位置的 Node segment、
Node 路径下的 `id` 改写、整节点记录与路径 ID 不一致、非唯一/非规范节点排序，以及
重复/祖先重叠 patch。已有 compound record 仍只能按实际局部字段修改；读取原 record
必须确切相等，新增要求原记录不存在。完成 patch 后仍经当前 UI canonical codec，
重新执行原确认请求，并比较完整规范结果和确切 recomputed effect；Core 的原 Author
context、Delta 对象与双向 Diff 校验保持。对应语义负例与 fresh 正式项目的执行结果
须在最终门记录，不能用这段只读审查代替。

这是尚未发布的初始 schema 1 形状收口，不提供从 S5 的 `nodes/Index` effect 自动
转换或兼容读取。S5 的测试、已保存 QA 和完整检查器结果只证明其阶段范围，不能
冒称旧 QA 对 S6 reducer 冷兼容；S6 必须从空项目重新通过正式命令生成和验证。新增
持久 enum variant 属于格式边界变化，待 S6/effect DTO 最终冻结后再执行最终自测。
仅进程内样式/数值预算优化没有新 Serde 或持久 DTO 时，不因此无故重跑完整格式自测。

## S6 EUI 样式数字形状审查

EUI 新增公开 `StyleParseShape`、`StyleSheetShape`、`StyleResolveShape`、
`StyleDeclarationShape`、`StyleMatchWork`，均为 Copy 数字结构，没有 Serde、版本、
Project/Storage/历史/权限依赖，也不能授予预算或作品写入。三个查询成功路径不构造
AST、String、Vec 或 Map；错误仍可能生成普通 CSS String 诊断，调用方须提前支付。
解析与查询共用 comment/block/selector/declaration visitor；resolver 与查询共用同一
借用 matcher，保留 tag 大小写、完整 id、ASCII class 分隔、重复 class、特异度与
同级源顺序。block tail 判空已使用首个非空白即短路，不反复 trim 剩余全文。

费用范围严格限于原始样式规模。`clone_staged_bytes_upper` 只覆盖声明表 clone 的
原生 BTree 节点、String key/value 与分配余量；不覆盖级联插入。规则引用数组是逻辑
字节，Vec 增长/排序 scratch 另付；`cascade_upper` 是最终单表上界，不是累计插入
费用。`StyleMatchWork` 的规则访问/字符串比较/class 扫描/排序分项不能冒称完整
resolver Work，attribute BTree lookup 和查询自身扫描也需由调用方组合支付。
完整 Builder 的属性覆盖、binding/Slot 来源、element/children/subtree clone、工厂、
Widget、style adapter 与 token 格式化费用明确另付。此次 EUI slice 本身未降低 UI
预算，后续 UI 接线必须证明其完整费用组合。

独立核对的冻结源码和原日志见 `audit/s6-eui-style-shape-review.json`；语法/selector
oracle 5 passed、独立 allocator 2 passed、同最终测试二进制 declarative 141 passed。
`cargo check --locked -p eui --target wasm32-unknown-unknown` 也已完成，原日志
`logs/s6-eui-style-wasm-check.log`。最后仅追加公开 Rustdoc 的 raw Work 范围说明，逻辑
和 DTO 未改，最终 hash 已在审查收据刷新。这些是 EUI 库的 Native 测试、分配与 Web
编译证据，不代表浏览器运行、UI Command、保存冷开或 GUI 通过。

## 生产代码与具体作品的边界

S5 冻结时独立审查覆盖当前修改和新建的 29 个生产 Rust 文件，并把 13 个独立测试文件
另外列出；逐文件 hash、生产区域范围与检索结果保留在
`audit/s5-production-business-boundary-review.json`。这是 S5 候选的源码收据，不是
最终二进制或语法解析证明。人工复核配合生产区域关键词检索未发现二次函数公式、
系数预设、具体课件项目路径、作品名称或作品身份选择分支。

- Project 的新增内容只定义逐请求预算/当前 Session 来源合同、exact typed A、物理
  observer 和同作业复用证明；不读取 UI、Blueprint 节点种类、函数库或课件名称。
- Blueprint 的新增内容是原确认 context 下的确定性身份、一个现存图内的普通动作
  batch，以及共享的 target/affordance/reducer/全 Definition 校验；没有数学图或
  整图模板构造器。
- UI 的新增内容是通用作者 record effect、控件创建、样式命令、当前函数的 Plot
  binding 与既有 sparse 优先选择。Plot 函数和参数由正式作者输入提供，不在产品代码
  里安装二次函数或固定课件结构。
- App 的改动限于通用 owner 刷新回归与现有测试 API 的机械适配；没有新增作品业务
  分支。用于创建课件的客户端、命令计划、输入与阶段产物留在本轮任务生成物目录。

测试模块中使用任务生成物路径符合本机目录约定；该路径不进入生产作者入口。
检索的一个 raw `quadratic` 命中是“不做 O(n²) 去重”的算法复杂度注释，经人工核对
不含二次函数业务。最终冻结后若生产改动继续增加，需刷新这份范围收据，不能把
本轮 29 文件数当作
之后候选的自动证明。

## 新 record Diff 的展示消费边界

新增 `ui.authoring_record` 是完整局部作者记录见证，不冒称与旧富快照 Diff 相同。UI 和
Blueprint 展示快路径遇未知记录必须回到完整 owner 投影，不能只推进旧视图的 cursor：

1. `project_controller/automation_port.rs::consume_automation_session_result` 校验当前绑定
   和 edit epoch 后，将实际接受结果交给 `production_authoring::apply_session_history`。
2. `project_session_blueprint_fields`、`project_session_blueprint_content`、
   `project_scalar_receipt` 与 `project_accepted_ui_fields` 仅接受各自明确证明的局部
   字段/几何变更。`ui.authoring_record` 不属于这些形状，返回 `None`/`false`。
3. `author_body_assets` 将任何 `Semantic { asset, .. }` 视为该 owner 的作者变化。
   无有效局部投影时，`install_session_blueprint_receipt` 退休 Blueprint snapshot、声明
   投影和 root lease；`invalidate_session_ui_changes` 请求 UI 正式刷新并清旧资格/lease。
4. 下一次 `poll_async` 经 `start_scene_refresh` 调度已有的 Blueprint/UI reader，从
   当前 Session 的完整作者根重新取得声明、图与布局。刷新期间旧 UI 图片可以用于显示，
   但不得获得新作者 cursor/租约或成为后续写入基线。

`tests/initial_ui_authoring_record_tests.rs` 使用正式产品 Provider 和 Controller 创建
通用 UI/Number 函数，通过实际 Command 产生 record Diff；断言旧快路径拒绝、旧 Blueprint
投影退休、UI 刷新请求成立，再检查完整 reader 的 canonical 作品、cursor、函数声明与
新图内容。随后从 GUI Controller 入口继续一次普通节点创建，核对一次事务与新上下文。
该回归的最终执行结果须另填下表；源码审查本身不代表 GUI/运行通过。

## 中间候选验证收据

下列结果均来自本轮未冻结候选，不能替代后续修改后的最终门禁。日志路径均相对于
本轮生成物目录。

| 范围 | 实际结果与证据 |
| --- | --- |
| 通用 App owner 投影回归 | `cargo test --locked -p cell_editor --lib authoring_record_receipt_reloads_ui_and_blueprint_from_the_current_owner -- --test-threads=1`：1 passed、0 failed、1805 filtered；`logs/s2-app-record-refresh-tests-2.log`。实际产品 Provider/Controller 的无窗口测试，尚不代表真实窗口交互。 |
| Core native cause 选择与结算 | `logs/s4-selective-native-cause-tests.log`：12 passed、0 failed；覆盖 request-scoped 选择、原峰值准入、已消费 Resident 保留、只新增双 Diff/shell、全 Work/Stage、错误烧尽、无 opt-in/metrics 原行为。独立审查已核原始日志，最终候选需由整合门确认。 |
| Core native source 与 selective transition | `logs/s3-native-independent-source-tests-2.log`：17 passed、0 failed，含独立 source=true/cause=false/transition=false、已付 A/无 A、来源/规则/selector/上界撤销、fresh 物理损坏拒绝、非空 Archive 原路径、同 resolver 与确切 payload/身份/方向、optional observer 饱和和原费用保持。 |
| 无 A 的合法 typed Some | `logs/s3-native-source-paid-none-typed-test.log`：1 passed、0 failed；Full capability=true、typed A=None 仍合法返回 typed Some 时保持完整 `WithWitness`，唯一 producer 贯穿任务/Ready/接受，前两阶段不改 cursor/history，接受只加一次历史；validator 撤销时 producer 不执行。 |
| UI 生产 SavedImage 候选 | `logs/s4-ui-production-saved-image-tests.log`：10 passed、0 failed、2 ignored；其中默认 saved-image=true、frozen/checkpoint=false，完整源/UI/Plot/取消/确认/新进程回归及复用错误矩阵通过。Ignored 用例需要父测试或显式项目输入，不能当作默认套件已执行。 |
| S5 UI 局部 property A 边界 | `logs/s5-ui-local-property-scope-tests-2.log`：2 passed、0 failed；相同 UI 局部编辑在 1／128 节点 Inline 图下 A 相同，保留旧 property Delta、反向确切恢复、source opt-in 而无 cause/transition 信用，敏感属性和根 metadata 原回退；首次 wide opener 实际预付 cache 三轴。 |
| S5 UI source 与 authoring 合集 | `logs/s5-ui-source-selector-authoring-tests-2.log`：11 passed、0 failed、2 ignored；32 次真实未保存 property Command 仅 32 次原 property prepare，未触发 authoring producer/transition 或 cold opener；其它正式 source/Plot/保存冷开、身份与复用故障门同时通过。 |
| S6a keyed record 合集 | `logs/s6a-ui-keyed-authoring-tests-2.log`：12 passed、0 failed、2 ignored，新增稳定 NodeId 的首/中/末插入、反向删除、Diff mirror、身份/位置/排序拒绝；其余正式 source/Plot/保存冷开等门通过。只适用于 fresh 当前 S6 数据，不证明旧 S5 QA 可读。 |
| S6 EUI 样式共享逻辑 | `logs/s6-eui-style-shape-tests-final.log`：5 passed；`logs/s6-eui-style-shape-allocation.log`：2 passed；`logs/s6-eui-declarative-native.log`：141 passed；均 0 failed。`logs/s6-eui-style-wasm-check.log`：EUI 库 wasm 编译完成。原生声明表 clone 规模为 0/1/5/6/11/12/31/128，三个成功形状接口连续八次零分配；不外推完整 Builder 或浏览器。 |
| 原中间 smoke06 只读冷开 | `logs/s4-existing-ui-saved-image-true.log`：1 passed、0 failed，生产默认 flags，完整作者字节 91,764。不是最终宽课件或 GUI 运行验收。 |
| 格式登记快查 | `python3 scripts/check_format_baseline.py --check`：exit 0；136 families、115 envelope/codec header types；`logs/format-authoring-progress-check-5.log`。这是快查，未运行完整自测。 |
| 格式初始策略回归 | 6 passed；`logs/format-authoring-policy-tests.log`。这是早期候选收据，后续完整检查器见 S5 门。 |
| S5 格式冻结门 | `TMPDIR=/Volumes/App/codex/cell-parabola-initial-20261106/tmp PYTHONDONTWRITEBYTECODE=1 python3 scripts/check_format_baseline.py --check --self-test`：exit 0，136 families／115 headers，43 项 enum-parameter 回归及 scanner/header/nested/Python producer/PinShape/Reference1/registry 负例全部通过。日志 `logs/s5-format-baseline-check-self-test.log`，收据 `audit/s5-format-checker-self-test-receipt.json`。检查器与 registry 的起止 SHA 相同，执行期间仅后续 S6a `authoring_effect.rs` 开始变更；此门不证明新的 Node path 语义或此前 S5 QA 的冷兼容。 |

App 测试首次编译暴露的旧测试调用差异已作机械适配：SemanticName map lookup 明确
类型，以及当前 `validate_persisted_delta` 的 `Result<()>` 成功断言。未改变断言的
准入/拒绝含义；原失败保留于 `logs/s2-app-record-refresh-tests.log`。

## 2026-11-18 课件交付

《抛物线实验室》由空项目通过正式命令创建，交付工程为
`/Volumes/App/Cell Projects/Parabola-1.0.cell`。发布修订 5，作者游标 3581，
含 100 个 UI 控件、19 张内嵌行为图及 8 条 Plot 示例曲线。配方、项目和发布包作为
作品或任务生成物交付，生产模块提供通用命令和运行能力。

下列收据相对于本轮生成物目录的 `audit/style13-combined-20261118`。

| 验证 | 交付候选结果 |
| --- | --- |
| 正式命令交互 | `course-pr5-cli-run-02/runtime/summary.json` 记录 53 项全部通过，Run 和会话正常关闭；测试前后的 166,012 个文件哈希一致。 |
| 保存与正式路径冷重开 | `course-pr5-delivered-01/verify/cold-verify-6017.json` 在独立进程核对主入口、发布修订、作者游标及逐字节相同的已保存正文，未超批准的 Cold 预算。 |
| Native 运行 | `course-pr5-packages-01/native-verify.log` 和 `native-headless.log` 记录发布包完整性检查及 120 帧运行。Native 窗口实机完成课件挂载。 |
| Web 运行 | 正式 Web 发布包在 Chrome Player 实机挂载，答案开关连续点击完成显示和隐藏，验证顶点、对称轴、判别式与实根。 |

用户取消了 600／700 控件和 1000 次 Undo／Redo 压力验收。课件保留的 1000 项 Undo
历史是单独的保存事实。代码阶段验证在 2026-11-19 的本地提交收尾中单独记录。

## 2026-11-19 代码收尾

提交从 `ab5d199e6` 起按依赖排序。先修复受影响测试的编译与回执断言，再依次提交
Project 冷开、Blueprint 定义与编译、Blueprint 编辑、EUI、UI／App，最后同步格式登记
和交付文档。收尾日志和独立检出的命令收据位于 `/Volumes/App/codex/cell-code-closeout-20261119`。

| 验证 | 实际结果 |
| --- | --- |
| 分阶段构建 | 在独立检出中逐层叠加本地提交的精确源码。测试夹具编译、Project、Blueprint 定义／编译、Blueprint／Scene Editor、EUI 最小／全量、UI／App 的锁定构建均通过。见 `phase-checks.json`。 |
| Native UI | UI 库 189 项通过，5 项原有忽略，按范围排除 4 项大规模夹具。Plot 集成 3 项通过，1 项原有忽略。 |
| App、Project 与 Blueprint | App Controller 的 Plot 定向测试通过，覆盖正式命令等价、Undo／Redo、显式 Save checkpoint 和独立进程冷重开。Project 的转换复用与辅助预算定向用例共 19 项通过。Blueprint 的 3 项普通 Reference 生命周期集成通过。 |
| EUI 与 wasm | EUI 最小／全量构建各有 4 项相关集成通过。两个完整 EUI 套件都复现相同的两项既有菜单失败，已与旧基线原始回执和源码哈希核对。共享 wasm 锁定构建通过。 |
| 格式与文档 | 初始 1.0 格式检查与完整自测通过，覆盖 138 个格式族和 117 个头类型。文档、依赖、diff 及此次变动源码的格式检查通过。工作区整体 fmt 仍报告 14 个未改动的基线路径。 |

通用 Native 套件在自动启动旧 Blueprint 长历史用例后中止，保留部分运行日志。
Blueprint 库的 29 项失败与旧基线的测试名和第一失败原因一致。另有 100 项集成失败，
其中两项资源路径断言和一项 UndoSave 后 Preserve 修订断言在本轮起点的隔离检出中
复现。Preserve 基线只执行到该断言，随后千次编辑的测试段已排除。其余集成未完成
逐项基线对照。新 UI 压力验收继续按已取消范围排除。课件正式项目和运行包沿用
2026-11-18 交付成果。

## 证据边界

实现、编译、自动化、后端运行、GUI 交互、窗口截图和数学/教学效果分别记录。
尚未执行或被环境限制的门不得记为通过；失败保留原命令与原始错误。正式课件只在
命令创建、保存与冷重开完成后交付，空项目或静态壳不算完成互动课件。
