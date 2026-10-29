# 普通独立蓝图受限属性 R4D-P1

日期：2026-10-29。起始基线 `07b90056`，checkout `/Volumes/App/worktrees/86d3/Cell`，
分支 `codex/large-document-p1`。本片Core/领域、Native真实文件、真实Chrome IndexedDB及
实际CLI核心门已通过；最终文档与差异收据另列，GUI/属性面板/渲染后置。

决策见[ADR-0048](../adr/0048-restricted-blueprint-properties.md)，正常项目状态见
[R4 矩阵](large-document-p3-r4-capability-matrix.md#13-r4d-p1普通独立蓝图受限属性)。
节点／连线／基础 GUI 的旧交付只证明各自候选与范围，不自动继承为本片属性通过。

## 1. 准入合同

本片仅默认 Reference 项目的普通独立 Inline Blueprint Program，使用正式
`blueprint.property_set` 与原 Project Command／Session。连续交互仍遵 Input → Draft →
一次确认 Command；本轮先验证无窗口核心，GUI 属性面板不在本次实际运行范围。

| 属性 | resident 模板／NodeProperty | SemanticValue |
| --- | --- | --- |
| `blueprint.title` | 沿原目标范围／标题规则 | `Text` |
| `blueprint.enabled` | 沿原目标范围；required_enabled 的函数图入口／返回保持启用 | `Bool` |
| `blueprint.value` | `Float / Float` | `Number` |
| `blueprint.value` | `Integer / Integer` | `Integer` |
| `blueprint.value` | `Boolean / Boolean` | `Bool` |
| `blueprint.value` | `Text / Text` | `Text` |

value 三元组同时核对，不以 String／Name 共用 Text property 或 scalar() 包含其它类型而
扩大范围。String、Name、Object、Color、Vector、Duration、Library 输入／参数／上下文、
声明及复合值均不在本片；Library／Shared 与 UI／Scene／Prefab 内嵌 producer 不放开。
完整 Asset／Definition／Graph／Node Ref、expected_revision、原 owner、权限与字段验证保留。

Descriptor 列出 `property_set` 后，`supports_incremental_action` 仍按请求字段／类型准入；
Working 再核实际模板／property／value。Core command preview 同样准入，并在判定原来源
verified no-op 后才执行持久 delta 校验；它不是图形 PreviewDocumentSync 优化。

## 2. 变化与临时同值证明

真实变化沿原 schema 1 NodeDelta 和完整正反 Diff；不新增持久 wire。浮点不归一负零，
`+0.0 → -0.0` 按精确 JSON 是变化，不能用 PartialEq 或语义快照忽略它。

合法精确同值的临时 `property_noop` 封存原 revision、完整 request、NodeDelta，要求双空
Diff、整体 64 KiB 内，并由原 Working 完整重新准备后精确比对。接受只产生原 ResultOnly，
不改作者 cursor／文档 revision／Undo／Redo；CID／binding／结果事实及费用继续遵原协议。
Persistent validator 与 transition 拒绝 proof，不能作为可回放空 effect。

最大作者 revision 下合法同值仍完整核验，真实变化用 checked_add，溢出拒绝。
只读、旧来源、坏 Ref、错模板／错值类型或 required_enabled 禁用不因同值绕过拒绝。

正文 32 MiB、owner／身份／quota 保持。属性快路为 64 KiB delta／proof、128 KiB paired
Diff 及原 touched-node／文本预算；4 MiB／8 MiB descriptor 总体上界不扩大这些局部限额。
有效能力只在原 limitations 中注明本受限范围，不增加新字段或能力信封，normal_project_ready
保持 false。存在 operation 不能证明任意 property 或节点均 supported。

## 3. 冻结候选与实际验收

实现范围为 Blueprint 的请求准入／原 Working 属性与 proof，以及 Core command preview／
有效能力 limitations；相关代码、测试清单、候选 SHA／文件 hash 和实际二进制由唯一 QA
冻结后归档。独立源码 review 已完成的事实不填入下列 PASS 列。

| 门 | 本片需证明 | 状态／收据 |
| --- | --- | --- |
| 三项 no-run／编译准备 | QA 冻结精确名单与 binary／profile；no-run 仅证明编译，不计功能通过 | PASS；qa/r1三项编译，后续仅重编受影响测试目标 |
| 独立 oracle 4 项 | 完整 reducer／inverse 对照、临时 proof／signed zero、类型与完整身份拒绝、revision ceiling | PASS；qa/r3四个exact |
| Native public 1 项 | 正式普通创建与全部允许属性、同值 ResultOnly、历史／保存／冷开及继续编辑，真实 Native 文件 | PASS；qa/r4 Native exact |
| Web public 1 项 | 同合同真实 Chrome IndexedDB，含重开、历史与 Saved 边界；不以 wasm check 代替 | PASS；qa/r4真实Chrome exact，9.70s仅本次功能耗时 |
| 受影响 Core／capability 与静态门 | command preview 同准入、no-op／持久解码顺序、limitations；受影响测试及 fmt／格式／docs／diff | PASS；公共case覆盖preview/只读；qa/static-r1 fmt/current-format/P5 inventory；最终docs/diff单列 |
| 实际 CLI | 当前正式 CLI 原命令链、错误／同值／保存／关闭／新进程冷开／继续编辑；完整作者／Saved／history | PASS；cli-actual-r1/result.json及三次真实父close退出码0 |
| Native／Web GUI、属性面板与视觉 | 独立的实际交互和效果门 | NOT RUN，当前后置 |

测试源入口为 [property_reference_oracle.rs](../../editor/blueprint/tests/property_reference_oracle.rs)
与 [reference_project_properties.rs](../../editor/blueprint/tests/reference_project_properties.rs)。
它们的存在、源码中的断言及候选预期数量均不证明执行；以实际精确名单／原 stdout／退出码、
后端和候选绑定核验。Native public 与 Web public 分账，不把新 Session 统称新进程冷启。

本片生成物根 `/Volumes/App/codex/cell-r4d-property-20261029`；合同工作在 `docs/`，
构建／测试／CLI 日志由 QA／主线在同任务目录留存。最终交付须补候选身份、原始命令和
收据路径、通过／失败／继承范围、首红及修后补验；缺证据保持 NOT RUN／BLOCKED。

## 4. 交付限制

本片不声明整个 R4D、normal-project、其它领域、任意属性、更多 owner／跨资产依赖或
P4 容量完成。GUI／属性刷新／渲染后置，Preview 优化继续暂停，P5 真实删除不开。
未运行门不能由旧蓝图 V3、完整 Adapter 可识别 property、静态检查或新测试文件替代。
本片与此交付记录一同独立提交；未变化的R3/V1/V2/V3路径按实际分支复用，不重新计数。

## 5. 实际证据与首红保留

编译、领域oracle及正式Provider验收由独立Sol低档QA执行。四生产源及测试源到CLI
运行期间3331项Rust/Cargo/工具链指纹无漂移；源码review见生成物`review/`。
完整旧reducer以attachment/graph记录描述修改，稀疏路径以node字段记录描述同一修改；
测试逐项核各记录的完整target/前后像及计数，只剥离这些已证明的表示差异，再按字节
比较剩余全部语义changes，同时核整正文、唯一字段隔离和反向恢复，不以Value相等吞负零。
Float默认1、Boolean默认true的夹具误设及初次birth错误Document保存均已按源码合同
修正，原qa/r1–r3失败不覆盖。普通新资产首次保存按原规则使用Project/SaveAll。

Native/Web公共case均覆盖普通创建、四literal实际value修改及同值、Float enabled及同值、
完整字节/Node-Pin身份、title同值、Undo/Redo、Save/UndoSave、已保存checkpoint后的tail、两次新Provider
重开和继续编辑、只读拒绝及不支持字段预览纯度。不把Provider重建计作OS或浏览器进程重启；
广义撤权/预算矩阵未新增，保留原Core授权/预算守卫及未变证据，不冒称已完整重跑。

实际CLI始终同一默认空项目，正式创建一次Blueprint和四literal；28个原作者/保存/导航
CID唯一且原结果逐项消费。PID40097、51233、51450三次正式close均由真实Popen父记录
exit0；两个新进程冷开前原facts和完整history一致，均继续编辑保存。最终独立CAS审计
Undo20/Redo0，20个logical ID和creatorCID唯一，完整顺序与原apply/facts应保留修改相等；
排除六个属性同值、Undo导航及分支退役SaveM。完整纯read ACK76，writer ACK0。
CLI冻结SHA `626347f1ab5fe3f7434b094f409f18d8332a1fa2fdcf5d631919f4b06555285d`。

CLI --source saved 的document query原合同是Published，UndoSave后正确返回M；逻辑Selected
身份N由原UndoSave.after与SaveN.revision相等证明，独立有界/hash/role/project/length
CAS审计读取精确N、M canonical正文，并核完整Def/Graph/Node/Pin与全部literal字段。
当前Author及该CLI Published查询的完整attachment均与M相符，N只替换唯一title恰好等M。
这是显式来源加离线CAS证据，不是新增Selected正文RPC；本片公共case也未新增该RPC。
原错误来源期待、纯读Busy和负例退出码5配方误设均保留，沿原facts/原Host续接，未重发
已接受创建/属性/保存，未重建项目。原父监督只保旧脚本异常trace，子Host实际close为0。

运行收据：`qa/r3/`、`qa/r4/`、`cli-build/`、`cli-actual-r1/`及
`cli-continuation-r1/r2/r3/`（各目录均在本批生成物根下）；来源纠正与解码证据为
`cli-continuation-r3/source-correction.json`和`cli-source-audit/result-r3.json`。
P5登记只重绑定已独立审阅的reference_lifecycle准入/校验顺序变更，另外26项原hash不变；
不增加root/格式/GC能力，root覆盖与删除授权保持原BLOCKED/false。
