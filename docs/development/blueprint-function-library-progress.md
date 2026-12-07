# 蓝图函数库阶段进展

> 2026-10-11 开始实施；分支 `codex/blueprint-function-library`，起点 `5730aef2`。
> 用户已批准按阶段实现、测试、运行、同步文档并提交，全部完成后统一检查。
> 2026-10-17 早期阶段快照（以下原状态保留）：M0–M5 已完成分阶段验收。用户随后确认继续 M6 五类全部能力、
> 逐版验收；用户已批准方案，从 M6A 开始实施，整份路线图未完成。
> M6A compute Task 捕获、Inspector Bridge 和 M6B1 受控诊断 Task 已完成双端验收；
> M6B2a 已完成同Owner UI数值绑定、正式授权与双端实际验收；最终全量原红和修后模块结果分列；
> B2b 已完成分层回归、Native/Web v3 实际运行与保存冷重开；B2c 已完成本版双端功能运行与保存冷开，
> Web作者操作/Query限制与Native未知同正文事务另列；M6C–M6E 正集中验收，M6整体保持开放。
> 下方按阶段保留当时的待办/失败状态，后续验收不会改写这些历史记录。
> 上述M6早期快照保留；2026-10-17本轮D4/D5必要流程已提交，E4后端双端及共享Console最终双端实际已完成，
> 详见文末对应阶段。路线图其它能力不据此关闭，冷首2ms拒绝与性能结论限制保持。

2026-10-18 当前：批准的M6五类受限方案实现与逐版验证已完成。E5a分源作用域/双端实际已独立
提交`5693864b`；E5b新的Native/真实Chrome同包App各十二行及pair核对通过，本次独立交付。
Fresh保持默认、Qualified显式，五正式样本不称Release或稳定全产品收益。当前范围及原限制见
[批准范围矩阵](blueprint-function-library-m6-plan.md#2026-10-18-批准范围收口矩阵)；下方历史记录不倒写。

## 2026-10-13 基线同步

函数库提交重放到 `d4e861fc`。保留基线的共享执行内核、准备缓存、公开同步调用与调试行为，
函数库调用作为增量接入；原 M1A 检查点仍不代表作者流程已经完成。
所有当前文档格式沿用统一版本 1，不重新引入格式代际字段、schema 3 或旧迁移入口。
库契约摘要投影相应移除旧字段，独立黄金向量重新核算；端口 UUID 派生向量不变。

合并复验：核心四包合计 371 项测试通过，`blueprint_editor` 与 `cell_editor --lib` 编译检查通过；
文档、格式登记及依赖图检查通过。运行/GUI 和 M1A 完整创作验收没有由这些检查替代。
本机记录位于 `/Volumes/App/codex/cell/blueprint-function-library/rebase-20261013/`。

## M0 契约与接入准备

已完成静态契约阶段。当前增量包括纯标量 CallableSpec/LibrarySpec、精确实现引用、稳定端口与参数身份、
约束及预算验证、静态 JSON Schema、互操作样例与独立 ID 黄金向量。
这是新函数库描述格式，不改变现有 Blueprint/UI/Scene/Prefab 作者信封版本。

准备材料包括[源码接入清单](blueprint-function-library-source-map.md)、
[标量契约 v1](../architecture/blueprint-function-library-contract-v1.md)、
[契约结构 Schema](../architecture/schemas/blueprint-function-library-v1.schema.json)和
[后续里程碑](blueprint-function-library-milestones.md)。

当前环境已将本地缓存中的全部 LFS 资源实体化，字体文件大小及摘要通过检查；
锁定 Rust 工具链与 Native/wasm32 目标均可用。环境恢复没有改变资产内容或依赖版本。

验证结果：

| 验证 | 结果 |
| --- | --- |
| `cargo test --locked --offline -p blueprint_definition` | 35 个单元测试、4 个集成测试通过；doc-tests 通过 |
| `cargo check --locked --offline --target wasm32-unknown-unknown -p blueprint_definition` | 通过 |
| `function_library_contract` 实际运行 | 接受合法 fixture、输出稳定 PortId；拒绝缺失确定性的 compute Function |
| 严格解析运行复验 | 根/函数/字段/标量数组及 none 额外字段五种原先被接受的非法形状全部拒绝 |
| JSON Schema | Draft 2020-12 结构检查及共享 fixture 通过；语义仍由 Rust 校验 |
| 文档、依赖政策、`cargo fmt --all -- --check`、`git diff --check` | 通过 |
| 全库格式登记检查 | 未通过，见下方已核实的基线差异；本次新增格式无新增登记诊断 |
| GUI / 真实 guest 执行 | 不属于 M0 静态契约范围，未以编译检查代替验收 |

本机证据目录：`/Volumes/App/codex/cell/blueprint-function-library/m0/`。
主要记录为 `tests.log`、`contract-run.log`、`contract-invalid-run.log`、`strict-contract-run.json`、
`wasm-check.log`、`environment-after-lfs.json`、`format-check.log`。
审查修复了普通 Serde 派生接受数组，以及无参数 enum 变体忽略未知字段的问题；回归使用原始 JSON，
不先转换为会丢失重复键的 JSON Value。新契约生产依赖仍仅 cell_id 与 serde。

全库格式检查发现起点提交已有的登记差异：`app/cell_editor/src/automation/engine.rs` 的
`wire_value`/`run` 实际序列化位置与机器登记中的部分 `pump` 项不一致。
已用 `git show HEAD:<path>` 与原登记逐项复核，本阶段未修改该源码或重写这些既有登记。
新函数库格式仍纳入同一个机器登记，不豁免检查或降低全局规则。

M0 提交：`74a3d22f`，建立蓝图函数库标量契约与验证基线。

## M1 内置 SDK 与调用机制

已完成 SDK、标签宏、精确注册、LibraryFunction/LibraryTask 运行协议和 RuntimeHost 接入。
SDK 通过受限类型 trait 支持类型别名，输入/属性/完整输出、Host 传输和调用次数共用预算；
Query 必须跟踪 epoch，write 按执行到达一次生效。错误保留 code、field、实现和真实节点来源。
完成门先验证 Task 全部输出，错误候选只接纳一次；暂停不推进 VM，停止后拒绝迟到结果。

实际运行 `tagged_library` 示例的结果：普通 Rust 与已注册插值均得到 `15`；tuple 得到 `30` 和
`当前值：15`；中文输入得到 `你好，蓝图开发者！`；受控写入将值改为 `42`，writes 为 1、epoch 为 2；
负数输入返回声明过的 `org.example.sdk_demo.negative`，没有默认成功结果。

| 验证 | 结果 |
| --- | --- |
| SDK 全部测试 | 18 项通过，包括 12 项真实调用、5 项 JCS/摘要与 1 项宏编译 harness |
| 宏包 | 8 项通过 |
| 宏真实消费者 | 1 个成功、16 个拒绝用例；SDK 重命名、类型别名、cfg 与符号卫生通过；改用锁定 Cargo artifact 事件确定 rlib 后再次通过 |
| blueprint / cell_runtime / blueprint_editor | 369 项通过，含调用方回归、真实 SDK 经 RunSession 调用、多输出、epoch、失败、取消和完成门 |
| SDK / blueprint / cell_runtime wasm32 check | 通过 |
| 文档、依赖、格式登记、fmt、diff 检查 | 通过 |
| 作者 GUI / 保存重开 / 后台 guest | 未在 M1 提供，分别在 M1A 与 M2/M2A 验收 |

证据在 `/Volumes/App/codex/cell/blueprint-function-library/m1/`，主要为 `sdk-full-tests.log`、
`macros-test.log`、`macro-compile-final.log`、`caller-tests.log`、`tagged-library-run.log` 与 `wasm-check.log`。
构建缓存与新增依赖下载统一使用任务的 `build/`、`cargo-home/`；原锁定依赖没有升级。

随新增 JCS 投影登记，逐行核对并修正了 M0 发现的既有自动化序列化登记位置/次数，
没有改自动化执行行为或放宽检查；全库格式门禁已恢复通过。Query/Effect 当前为作用域绑定标量，
跨 Owner/global 写入的失效广播须随相关 Host 能力接入，不能套用本阶段的单实例 epoch。

## M1A 作者与编辑器接入

本阶段已将同一契约接入正式节点创建、Inspector、图编译、GUI 和无窗口 Command，
完成 Undo/Redo、保存冷重开与两端实际运行。所有当前格式保持统一版本 1，
不引入旧格式迁移或新的格式代际字段。

2026-10-13 完成整合：创建与输入/属性覆盖共用正式 Command/reducer；
覆盖值通过稀疏 NodeDelta 维护，确认投影借用当前定义的库声明；
片段携带选中节点的精确 library_imports 闭包，粘贴重新分配本地身份并保留外部端口身份。
Inspector 支持声明约束、Reset、已连线 fallback，失败确认保留原租约。
内置应用目录提供六个计算函数；字符串拼接另有不带连线口的 separator 属性，
默认空字符串且限制 256 字节。Query/Effect 的作品对象绑定随后续类型/Host 阶段完成，
不把 Self 或字符串伪装为 UI Handle。

Editor 214 项、Frontend 237 项、应用 Blueprint 相关 128 项、标准库 3 项测试通过；
相同作者 Command 回归在 Chrome wasm 环境中 3 项通过。Frontend 2 项、应用筛选中的
7 项既有显式跳过用例保留跳过状态。Native 与 Web 实际创建、输入/独立属性编辑、
连线、Undo/Redo、Reset、运行和保存冷重开均通过。插值输出 12.5，Reset 后 15，
连接常量 4 后 8，撤销连线恢复 12.5；独立 separator 属性输出 Hello / Cell，重开后相同。

详细范围、源码/构建收据、实际画面与限制见
[M1A 作者流程验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m1a-2026-10-13/README.md)。
下一阶段为 M2 同一真实 guest 的 Native/Web 标量探针；M2A 项目导入与 Task bridge 仍待实施。


## M2 外部标量双宿主探针

2026-10-13 完成本阶段。SDK 增加严格标量 Wire、真实类型驱动的静态 raw record 和一次调用
的 guest ABI；显式库表 `guest: true` 选择 compute Task 导出。静态 seal 不运行客体，
生成最终 JCS section 后才计算模块摘要。新增包/profile 校验、ZIP/目录打包器和有界
Native/Web 执行后端；纯定义、Blueprint VM 与 Project 不依赖 Wasmtime。

同一个七函数 release guest 在 macOS arm64 Wasmtime 49.0.2 与 Chrome 155.0.8059.40
各通过 82 项共享向量，包括四类标量、零输出、多输出、声明业务错误、真实算法溢出、
ABI/静态故障和非法请求。两端成功/业务错误 Wire 一致；各完成 50 次热调用，Web 另通过
超时、运行中取消、2 活动加 16 排队及排队取消。验收修复了 V8 栈耗尽分类、跨 realm
绝对时钟比较、Native 排队取消延迟回收、热缓存受冷编译阻塞及目录待处理队列预算。

73 项 Rust、25 项 Node 回归通过；ID 默认/无默认 feature 分别 9/7 项通过，Scene 格式
5 项通过。全工作区 all-targets、Cell 编辑器与后端 wasm32、格式登记、依赖、文档、fmt
和 diff 门禁通过。ID 的系统生成器 feature 隔离保留默认 API，同时使实际裸 guest 无导入。
已有锁定依赖没有升级；Native 引擎精确锁定 Wasmtime 49.0.2，静态 parser 为 0.258.3。

完整原始摘要、构建收据、跨端结果、CSP、画面、复现方法与平台限制见
[M2 双宿主验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m2-2026-10-13/README.md)。
下一阶段 M2A 将外部包接入 sealed Project import、正式资源依赖、冻结运行与真实 Task。
当前 M2 探针不代表编辑器外部插件产品闭环完成，也不包含 Bytes、复合类型和发布验收。


## M2A 项目外部包闭环（完成）

2026-10-14，基线为 M2 提交 `8bf7e4d9`，本阶段源码与精选验收证据一并提交。已接入不可变函数包 Domain
Adapter、sealed import 的聚合 blob 校验、完整来源与实现发布比较键、资源复制映射、
正式来源恢复/兼容升级 Command、冻结 archive/module 闭包及实际 Application Host Task。
执行权限属于当前应用会话/项目/精确 digest，由 GUI 和 Native Automation 共用原 Session
核验 proof 后应用，不写作品。静态 Editor 依赖不启用 Native/Web 引擎后端。

自动化已验证真实 Rust guest 的正式 Controller 导入、作者创建与连线、无授权拒绝、
运行 12.5、保存冷重开和重新授权执行；暂停 FIFO 不消费 VM/clock、背压、撤销、迟到结果、
Stop/Owner 退休有独立实际 guest 回归。函数目录对 Busy 使用固定基线的有界只读重试，
不重放已经完成的目录、不回退 trusted Catalog、不重试权限错误或作者写入。
新来源/恢复与坏包的共享作者回归在 Native 和 Chrome headless WASM 各通过 9 项。

Native 实际 GUI 已通过选择 `.cellfn`、目录与授权、Palette 外部 Task 创建、创建 Undo/Redo、
a=10/b=20/t=0.25、三根连线和真实 12.5 输出。新 Native 进程完整作者查询与关闭前逐值相等，
无授权试跑明确拒绝，正式 CLI 重新授权后同图再次输出 12.5。真实键盘逐字符 1→0 与 Enter
保留完整 10；此前批量自动化输入有截断观察，未据此虚构产品根因或修改输入路径。

Native 正式 CLI 已完成同一窗口 Session 的 prepare/cancel 和 prepare/apply：取消确认 staging
已清理，准备不隐含执行授权；apply 返回 AcceptedInSession，一次事务只创建一个函数包资源。
随后正式 Undo 移除同一资源，原蓝图完整作者查询与导入前逐值相等，项目目录恢复原包集合。
这里的会话接受未被记为新的持久发布。

Editor 全量首轮为 1120 通过、10 失败、26 个既有显式跳过。失败证据保留在
`app-all-tests.log`：四项旧 Domain/浮层集合断言未纳入新增入口，五项只读重开被目录视图
持有的旧 Session 阻挡，另一项 UI 资源作者测试遇到共享 Session 的 Busy。
已同步集合断言，并将完成目录投影与执行授权 proof 改为原 Session 的弱身份引用；
关闭/切换项目立即退休旧目录和授权，完整授权 Explorer 快照确认无函数包时不另开目录读任务。
原 10 项失败逐条复验全部通过，最终函数相关测试 46 项通过，包含真实包保存、关闭、
只读重开及旧 proof 拒绝，以及空项目投影不启动后台读取且不改作者状态。
本阶段未将定向复验冒充重新运行完整 Editor 全量；源码审查和实际 GUI 状态分别记录。

Web 实际界面已通过文件选择器导入、目录授权、外部 Task 创建 Undo/Redo、参数和三根手工
连接，真实执行得到 12.5。保存后关闭原页面，新页面和新 WASM 实例重开原 IndexedDB 项目，
恢复三节点、三连接、相对布局和 10/20/0.25。未授权试跑明确拒绝，重新授权后再次输出 12.5。
本项是 GUI 可见字段/连接/来源比较，不宣称完整 Web 作者 JSON 逐值比较或 Chrome 进程重启。
新增导入项原位于长菜单末尾、默认高度下不可见；已移到文件菜单上方，实际页面和窗口菜单测试通过。

最终 Native 签名包和 Web Trunk 均构建通过并完成实际复验。Native 正式恢复核对后可以试跑，
GUI 重新授权输出 12.5；正常退出后由新进程重开，完整作者查询与退出前逐值相等，
再次拒绝旧授权并在 GUI 重新授权后输出 12.5。恢复自动保存使 ProjectRevision 29→30，
蓝图 document revision 保持 10，其余完整作者字段与原值一致，不能将 publication stamp 差异隐去。
Web 最终新页面重开同一个 IndexedDB ProjectId，原参数、三根连接和来源恢复，重新授权后输出 12.5。

本轮还取得真实函数包语义查询的 Unsupported 回执，补齐严格校验后的只读摘要快照；
只读查询不改作者游标/历史/正文，完整身份、权限、不可变和保存冷重开 Native 8 项通过，
共享 WASM 作者与查询最终 11 项通过。Restore Applied 后隐藏核对重试入口的问题已用相同输入
先复现失败再修复，25 项恢复窗口回归通过。恢复 fence 仍须原 Session/项目/generation 的
完整授权核对完成才释放，不跳过领域验证，也不重发已成功 Restore。
系统锁屏和可移动卷权限由用户处理后已解除，精选证据见
[M2A 作者与运行验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m2a-2026-10-14/README.md)。
完整使用方式见[项目函数库](../../app/cell_editor/docs/function-libraries.md)。
原始日志、截图与 QA 项目在 `/Volumes/App/codex/cell/blueprint-function-library/m2a/`；
本阶段门禁已完成，源码、文档与收据一并提交；后续继续 M3/M4/M5。

## M3A 窄整数与 binary32 数值扩展

2026-10-14 完成六种窄整数和 f32 的 SDK、宏、静态记录、VM、作者与双端实际验收。
窄整数通过真实 Rust trait 的固有范围与声明范围交集校验，输入检查转换，不截断或回绕。
f32 使用独立 `number32` 合同声明，仍通过 Number(f64)/Float 传输；默认值、输入、输出和
契约摘要共用 finite → binary32 舍入 → finite → 负零归一 → 声明约束的规则。
Number 的既有 binary64 行为与 Wire/raw 版本 1 保持不变。

独立内置库 `org.cell.numeric` 提供六个整数检查与一个 32 位浮点舍入节点，标准库原六个
函数保持原身份。目录按完整 library identity、冻结精确引用及完整签名授权，不按名字回退。
真实 Rust guest 在 Native 与 Chrome Worker 使用同一 module digest 完成 31 个向量；
最终源码重建与被测模块逐字节相同。SDK/宏/static WASM 76 项、定义 23 项、fixture 1 项、
应用内置库 5 项、作者 Command 4 项、Blueprint 139 项、Runtime 152 项均通过；
数值专项最终 4 项复验与已有测试重叠，未重复计入总数。

Native 与 Web 均由实际 GUI 创建项目、添加节点、确认 0.3、Undo/Redo、手工连接和执行。
两端确认值与实际输出均为 `0.30000001192092896`。Native 正常退出后由新进程重开，
完整作者查询前后逐值相等，运行停止后的查询仍相等；Web 关闭原页面，新页面和新 WASM
实例重开同一完整 ProjectId，原三节点、两连接、参数与资产短 ID 恢复，再次实际输出相同值。
Web 比较是 GUI 可见字段与运行证据，没有宣称完整作者 JSON 相等或整个 Chrome 进程重启。

Native 应用打包、Web Trunk、环境、wasm 数值实际测试及文档/依赖/格式/fmt/diff 门禁通过。
详细收据、源码摘要、原始日志入口与最终画面见
[M3A 数值验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3a-2026-10-14/README.md)。
本机完整生成物位于 `/Volumes/App/codex/cell/blueprint-function-library/m3/numeric/`。
本阶段没有实现 Bytes，也未将数值 guest 的双宿主执行冒充 Editor 导入 GUI；
M3B/M3C/M3D、M4 和 M5 继续实施。

## M3B Runtime Bytes 所有权与原子接纳

2026-10-14 完成具体 opaque lease、RunSession 唯一发行权威、完整 Run/Owner/allocation 校验、
递归接收边界、分开的 resident/staging/copy/control/处理预算与原 Scheduler 整批完成门。
完成候选冻结实际输入、签名、scope/ticket 与全部输出；预检后一次发布/入队/消费。
队列暂满保留同一候选，重交付不重跑算法。Owner Closing/Run Stop 撤权并退休 completed
真值，后台 pin 在实际 drop 前继续计物理费用；最后消费者回收实体。

相同 8 MiB Task 复现了累计处理预算与集合限额混用的问题，现已拆开；同一数据最终通过。
Host slice 中暂时移出 Scheduler 的真实 VM 费用也进入预留门。原失败、修复后与独立审查
均留证。普通 scalar 单值 1 MiB、retained 16 MiB 不变，Bytes 单块 8 MiB、集合 16 MiB、
累计处理 128 MiB；实体 32 MiB、staging 32 MiB、peak 64 MiB，配置只能收紧。

Blueprint Native 167 项、Runtime Native 164 项、Chrome 低层/VM 14 项与 Chrome Runtime
同源 12 项通过。Editor/Frontend all-targets 221/263 项通过，Frontend 两个既有跳过。
定义最终 59 项、SDK/宏/static 联合 122 项和 SDK default 38 项通过，组间有重叠不累加。
App bytes 过滤 9 项通过，Native/wasm32 调用方编译与 8 MiB 无窗口生命周期实际运行通过。
不透明构造/FromVec/读取的三项 compile-fail 通过；文档、格式、依赖、fmt、diff 门禁通过。

Bytes 仅为流值，无作者默认/参数。Inspector 提供只读连线提示，安全调试投影不读正文。
当前 scalar SDK/Wire/raw/profile 继续显式拒 Bytes；结构 Schema 补齐 Bytes 与 M3A 遗漏的
Number32 枚举，版本仍为 1。详细结果和明确未验证范围见
[M3B Runtime Bytes 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3b-2026-10-14/README.md)。
本阶段没有 actual buffer guest/gzip、真实 guest 退出确认或 Bytes GUI/视觉/保存重开证据；
这些继续在 M3C/M3D，M4/M5 仍未完成。

## M3C scoped buffer 与真实双宿主算法

2026-10-14 完成独立 cell.buffer.v1、有限 SDK Context、opaque marker/slot、混合标量/Bytes
输出、真实 trait 共源宏/static/raw、严格八个 imports 与 Native/Web 后端。
旧 scalar ABI/Wire/raw、零 imports 和 Bytes 拒绝保持，当前格式均为版本 1。
buffer Wire/raw 两个新固定角色协议人工登记，全库格式门当前为 71 类、77 个 header。

同一 2211402 字节模块 sha256:6dd7e139…da9d2 在 Native 与 Chrome 各完成 25 个实际向量，
16 个成功的完整 control/全部 payload SHA 与 Direct SDK 相同；5 个声明业务错误、3 个
SDK 本地系统 ABI 拒绝与 1 个入队前错误类型也按契约拒绝。gzip/gunzip、CRC/头/截断/尾随、
解压上限、空/二进制/随机/1 MiB、Unicode/非法 UTF-8 均为 guest 内真实算法。
没有凭 SDK 本地 return2 推断未观察的 Host Budget，也没有声明 8 MiB 压缩性能已验证。

SDK/macros/fixture 57 项、Native/static 43 项及容量增量 1 项、最终 Node 40 项通过。
共享同字节恶意 guest 双端各 16 项通过；Chrome 最终实际 wasm-bindgen 1 项显式启用，
25 个算法向量及 5 个生命周期/saturation 通过，容量专项 5、intrinsic 伪装专项 4 通过。
Native/Web transport 总量各有 32 MiB 接纳门，返回数据实际容量持到 drop/detach；
取消的终态与退款等待实际退出/终止。源码独立审查提出的 held output 无总额度门和
TypedArray 容量伪装均已正式修补并用实际 Chrome 复验。

Root profile/retained LibraryImport 5 项通过，Native/wasm32 Editor/Frontend/App 调用方编译
通过；共享调用方与 App function 回归、环境、文档、格式、依赖、fmt/diff 最终结果见
[M3C 算法验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3c-2026-10-14/README.md)。
Cargo.lock 只新增本地 buffer fixture，原锁定包逐项相等，无第三方升级。
App 的 buffer Task 启动与 Runtime staging 尚未接入，没有以旧窗口冒充 Bytes GUI 运行或重开。
下一阶段 M3D 将在原安全点取得真实挂起 ticket/permit 和完整 credits 后启动 guest，再实际
验证双端导入、连线、运行、保存冷重开；整个 M3、M4、M5 仍未完成。

## M3D App 与作者闭环

2026-10-14 完成 App 原安全点的 buffer Task 接入。begin 仅排有界意图，真实 Runtime
suspended ticket 才能取得 permit/pin/完整信用并提交同一模块。Native 等实际 job/Store 退出，
Web 等标准 Worker 终止与 owned buffers detach；结果经原 staging、完整候选和 FIFO 接纳。
撤销、暂停、取消、迟到、一次接纳和有限失败均沿用原 Run/Owner 权威。

独立源码审查发现的运行中 revoke 归因、终态控制信用和非 FIFO Budget 无限重试问题均已
修复。实际 GUI 导入还发现 Editor 的旧 scalar-only predicate，窄修为共享精确 profile
校验，新增真实 package/archive/Adapter 重开正反例，未知 profile 与伪 scalar Bytes 仍拒绝。

Native App 18 项、Node bridge 18 项、App-linked Chrome 2 项及 Editor import Chrome 5 项
通过；额外相关 Native Editor/frontend/作者回归去重 35 项通过，组间重复不累计。
Native 验收包与 Web 实际产物构建通过，fmt、依赖、格式登记及文档/diff 通过。

双端均通过真实创建项目、文件选择器导入同一 buffer.cellfn、会话授权、节点库添加和
Inspector 文本参数、撤销/重做、实际连线、运行与停止。六节点九连线为
BeginPlay → 文本转字节 → gzip → gunzip → 字节转文本 → Print String，输出
`Cell Bytes：你好，世界！1234567890`。Native 正常 Quit 后新 PID 的完整作者查询相等
（Project/document Revision 17，clean），重新授权后复跑成功。其后用户手动修改了布局，
保留该修改，未把它计入原重开相等证明。Web 明确关闭旧 tab 后从新 tab 打开同一 ProjectId，
参数、包、六节点九连线保留，重新授权并复跑相同输出；未宣称 Chrome 进程重启或完整
Web JSON 权威比对。详细来源与截图见
[M3D 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m3d-2026-10-14/README.md)。

M3 作者闭环已完成，M4 复合类型与 M5 发布/产品验收继续实施，整体功能库尚未收尾。


## M4A 完整类型来源基础（验证收尾中）

2026-10-14，生产基线 `5f07fdd9`。同一 TypeKey/TypeTable 使用显式 Definition/Library
TypeSource，完整不可变库身份与发布/provenance 按内容判等；TypeKey/ValueType 改为 Clone
和借用调用，DefinitionSourceKey、持久 ID 与代码/调试来源保持原身份。
有限 Record/List/tag Enum 在 Core 实际 Native/Chrome VM 中构造、读取并返回 `2.5`。
来源 backing 纳入 frozen Program/Prepared 预算，稳定引用 slice 预检与复制预约在 payload clone 前完成。

Runtime 明确在缓存查找和入值前拒绝 Library 来源。本阶段没有开放可信库类型 manifest、
动态 source backing Run 记账、SDK 复合导出、作者复合控件或公开 library ABI；
这些必须在 M4B/M4C/M4D 完成后才可称 M4 交付。

Core Native 178、Core Chrome 25、Runtime Native 169、Runtime Chrome 5、Definition 60、
Editor 222、Frontend 263、App scalar/buffer Host 18 项通过；Frontend 保留 2 项既有跳过。
workspace all-targets 与 App/Core/Runtime wasm32 编译通过。Native 新 M4A 包正常重开
用户修改后的 8 节点、10 连线图，project 27/document 51/clean 保持，真实 gzip/gunzip
输出“这是一个压缩,解压缩的测试”，运行后作者完整查询 exact 相等。

完整 App 最终受控回归为 1134 通过、3 失败、35 跳过，尚未记为通过。
三项测试前提修补已独立提交 `a1fd7a20`，每项精确通过：cache-only 只读调度、
保存重开前真实 Session 最后 owner 释放、gizmo 显示等待作者 handoff 的确定性 writer gate。
完整修后套件仍在复验，不能将精确通过写为全量通过。原始失败与冻结 M3D 基线证据均保留；
仅实际完成对应修复/复验后更新门禁，不能以单个精确通过改写全量结果。
详情见 [M4A 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4a-2026-10-14/README.md)。


M4A 基础实现与精选证据提交 `d5d42afd`。修后全套补记为 1133/4/35，旧五项 fixture
回归在本轮通过，新四项分别已在冻结 M4A binary 独立通过，原全量错误仍保留。
完整 App 门禁继续待关闭；M4B 已按单声明/单 TypeTable、可信 Host manifest 和
预算先行 canonical 来源路径实施，不以基础提交宣称 M4/M5 完成。


## M4B 类型声明与可信接纳（基础门禁完成）

基线 `d5d42afd`。现唯一 LibrarySpec 增加有限 types，函数字段用 Named(TypeId)，
作者用真实 LibraryType/ImportedLibraryType，不复制为本地可编辑类型。公开合同保留完整库
声明与真实 reference_owner，Shared 使用实际代码来源，复制不按裸 TypeId 或结构猜身份。
SDK 的同一 JCS helper冻结全库类型合同；旧标量投影与 raw/Wire 黄金保持，旧 ABI 明确拒
Named/非空类型表。

Run在Owner之前通过默认拒绝的Host批准完整实际catalog来源/布局；两种安装入口均在缓存前
核验，类型专用图也需要批准。动态值归到接收Program的实际TypeTable；无堆预检在正式
复制/构造预约之前，canonical值复用。公开Endpoint使用共享不可变lease正文及到最后
别名释放的费用；停止/Owner退休即撤销访问。

Native/实际Chrome基础回归与组合根编译通过；组合根实际type-only ApplicationRun安装、
Shared真实public缓存/BindingPlan、forwarded ResourceInstance constructor进入child VM
已执行。最终 Native：Definition70、SDK58、Core191、Runtime178、Editor254、Frontend271；
实际 Chrome：Definition10、Core38、Runtime26、Editor8。App authority3与run_compile14
通过；最终workspace all-targets、App wasm、fmt、依赖与格式登记通过。
完整回执与限定见 [M4B 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4b-2026-10-14/README.md)。

新增typed SDK derive/static raw/profile/Wire和同一个真实guest双宿主仍是M4C；compound
function default/parameter/override的单AuthorValue权威、实际typed GUI编辑与冷重开仍是M4D。
完整App门禁的四项原始失败继续保留，最终M5收尾必须复核，不能以本轮专项通过替代。


## M4C1 数值成员基础（基础门禁完成）

基线 M4B `e3aeaa8e`。唯一类型声明加入可选 NumericContract，Struct.numeric / Array.element_numeric
保留 f32 与窄整数范围，普通 None 声明不改字节。Core/两类compiler/Runtime raw-layout同步消费，
dry scalar归一进入rebuild与复制/临时容量门；VM首次clone前保守预约scratch。
正式变量/local/inline与Shared Slot/attach初值Command接纳调用同一作者归一helper；本地type_set
保留同FieldId/同类型的numeric，隐式改变受约束类型拒绝，name-only编辑不能清空合同。
Inspector Record默认值和Array新增元素读取合法建议值，没有binary32可用值的区间拒绝。

最终Native：Core195、Definition76、Editor255/3ignored、Frontend272/2ignored、SDK50、
Runtime183；实际Chrome数值专项Core4/Definition6/Editor1/Runtime5，真实fanout三个同体双端
通过。App run_compile14、workspace all-targets/App wasm与基础检查通过，
回执见 [M4C1验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4c1-2026-10-14/README.md)。UI公开constructor的source-aware持久归一
仍须在M4D补齐；其现校验/Runtime归一不作为持久canonical证明。
M4C2 typed derive、Color/Vector SDK、新raw/profile/Wire及真实双宿主尚未实现，M4/M5未完成。


## M4C2A Native typed SDK基础（基础门禁完成）

2026-10-15，基线`82237e1e`。实现显式数据derive、typed函数/库表、Native注册/调用与
Color/Vector适配，复用AuthorValue候选、TypeDeclaration和Definition唯一派生helpers，
不伪造Definition或授予来源。复制预算、完整默认tuple预检、metadata费用、immutable context、
no-heap验证、公开tuple转换入口以及宏卫生/规范default审计项已修。

Native SDK60/Macro9/Definition76/Core196、Editor255/Frontend272/Runtime183通过；
实际Core Chrome组件1、App run_compile14与workspace/SDK-App wasm门通过。
详情见 [M4C2A验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4c2a-2026-10-15/README.md)。typed guest/raw/profile/Wire/双宿主与App/GUI未实现，M4C未完成。

## M4C2B typed raw / Wire / 双宿主执行器（本阶段门禁完成）

2026-10-15，基线 `9ddcb7d9706bf5603e997d5770a2ec3906b6e7b3`。显式 `guest:true` 从
同一 typed 函数/类型 static 表导出 `CELLBTF1` 编译记录和零 imports ABI，静态封包生成
最终 JCS section。共用 Definition profile 门、完整类型表等价检查、JSON 分配预算、
规范 i64 字符串和完整 tuple 接纳已接入，旧 scalar/buffer 的类型与字节边界保持。

Native submit_typed 与 Web invokeTyped 复用原缓存/队列/新实例/取消/截止；Native
staging 与输出同寿命，typed 取消 receipt 等实际 Store/Job 退出；Web 在 typed response
验证前 terminate Worker，其后 JS 返回值由 Runtime 另行收费。raw 关键闭包/重复键
const 负例、消息预算与编码对称、完整类型表篡改和真实 ABI/lifecycle 回归通过。

真实 Rust guest 的直接 Rust 对照、Native Wasmtime 与实际 Chrome Worker 执行同一
封包字节，6 个向量与热调用10次通过。包括嵌套 Record/List/Enum、Color/Vector、f32/+0、
i64::MAX、声明业务错误及拒绝向量；阶段证据见
[M4C2B 验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4c2b-2026-10-15/README.md)。

本提交尚未接入 App typed Task bridge；现 App 仍明确只 dispatch scalar/buffer。
M4C2C 应从 Core 共用候选投影与 Runtime 实际 ticket/manifest/credit 接入，不能仅放宽
profile 字符串或沿用 scalar 1 MiB reservation。M4D 的单 AuthorValue default/parameter/
override、public constructor 持久归一、实际 typed GUI author/run/冷重开与 M5 发行/故障/
性能/完整 App 门继续推进，M4C、M4、M5 均未完成。

## M4C2C typed Task 的 Core / Runtime / App 桥接

2026-10-15，基线 `eec8446750eba9f7e92f9adf925d651a28d0b4fc`。Core以接收方实际
TypeTable执行整个tuple的无复制预检与来源匹配；Runtime捕获原VM输入，签发原悬挂ticket
的opaque permit，预约后才投影。App两端走原backend、执行grant与completion FIFO。
候选只stage一次，背压保同候选与credit；撤销grant或失去批准来源不能写成功值。

Native先退出Store再解析typed候选，caller lease保留到实际退出或output Drop；Web在Worker
退役后接纳候选，取消不提前退款。默认64MiB Run会拒绝两个各约36MiB同时保留的调用，
不隐式扩大额度。正式包、编译器、Runtime与Native App链，以及实际Chrome App-linked
backend/Worker链均已执行；具体回执、源码与限制见
[M4C2C验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4c2c-2026-10-15/README.md)。

本阶段不代表compound默认值/参数/override作者编辑或GUI冷重开完成。后续M4D继续统一
AuthorValue权威和窄整数codec，完成source-aware公开constructor持久归一、正式Command
与Inspector，以及实际双端运行/保存冷重开。M5发行、故障、性能和完整App门仍待完成。

## M4D1 单作者值与库字段codec（本阶段门禁完成）

2026-10-15，基线 `2bda292534243d6d44342dc627cda8e88e53b23b`。库default与两类override
统一为AuthorValue，保留唯一map、稳定字段ID与primitive字节；窄codec递归保i64十进制，
普通Blueprint值编码保持。根有界syntax解析先于kind缓冲，严格名义地址与分量检查，
scalar/buffer窄adapter与typed整tuple默认预算继续使用原执行入口。

相关包all-targets1119通过/0失败/2既有跳过；另测实际memory-first Editor255/3既有跳过，
文档示例9通过。codec同体Native16/实际Chrome16通过。冻结旧typed包真实Native App7、
原scalar9、冻结旧buffer包9、App run_compile14通过；workspace/App wasm与基础检查通过。
回执见 [M4D1验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d1-2026-10-15/README.md)。

这一步只切换作者权威与codec，复合default/parameter/override的合同接纳、static/raw、
编译、来源归一与正式Command/Inspector继续在后续M4D；没有将codec回转或旧包运行
记作新的typed GUI、保存或冷重开验收。M4/M5仍未完成。

## M4D2 复合默认/参数 SDK 与同源 guest（本阶段门禁完成）

2026-10-15，基线 `c2ef67e5a9722fa60743ef62dbaaab46ccb147b6`。Definition提供完整实际
上下文的borrowed预检、copy计划与原地数值归一；库允许非Bytes复合默认/参数，parameter-only
Named也冻结类型摘要。单StaticAuthorValue与显式default_value常量路径贯穿Native/guest
宏与typed raw，legacy scalar alias仍拒新种类且黄金字节保持。注册全metadata/default
在Spec clone前预检，所有profile均接入，原tuple/default复制与稀疏map预算补齐。

相关all-targets：Definition99、SDK87、Macro9、Wasm53通过。独立同体Chrome为Definition6、
SDK复合6、静态4、注册预算10；Native私有counter实证迟Missing/低额0clone、完整值1clone。
SDK依赖改名/遮蔽和Native unused声明、default字段/范围/路径的真实正反编译通过。
最终封口guest `de00507f…81f03c`在Native与真实Chrome Worker同体9向量+warm10通过，
包 `b8cc6eee…58e91b`保留于生成物；详情见
[M4D2验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d2-2026-10-15/README.md)。

Core编译参数、Runtime原始参数投影、owner-aware override Command/Inspector、公开UI
constructor持久归一与实际GUI保存冷重开继续后续M4D。SDK/guest门不替代这些产品门；
M4、M5未完成，原完整App历史失败继续保留到M5诊断/复验。


## M4D3 编译/Runtime 参数与作者 Command（本阶段门禁完成）

2026-10-15，基线 `c73a4772`。Core 冻结同一 AuthorValue 参数并记录实际 Source 解析类型，
完整结构/实际复制份数先预检再复制；输入默认经真实 binding/Program table 生成 Const。
参数专用 Named 同样进入完整闭包、manifest 与 Program 校验。Runtime 整批预检输入和
参数、检查实际来源并取得 copy credit 后才投影，由原 suspended ticket 一次 move 两组。
App 不再另行复制参数；旧 scalar/buffer 后端显式窄转换。

作者字段经 owning Definition 的完整库导入地址归一，完整/incremental Command 共用入口，
失败保留已确认值；小 scalar replay 缺少复合上下文时回实际作者 snapshot。复制只改本地
导入，保外部成员身份；所有 import defaults+override 共用 Definition 结构/文本预算。
审计修复 compiled metadata 同完整来源不同 Arc 的误拒及深层单项 List 的容量计费。

相关 Native all-targets 757通过/0失败/0ignored；该轮编译在最后两项审计修正前完成，
最后 Core11、Runtime11、Definition8、Editor3 另在 Native/真实Chrome同体通过。新冻结包
正式 App5 在修正后复跑通过，旧 scalar9/buffer9/typed7通过，App wasm all-targets通过。
格式基线移除已删除的 metadata JSON 计费 serializer 登记；fmt/docs/环境与依赖检查通过。
[M4D3证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d3-2026-10-15/README.md)分列实际命令和限制。

Inspector 复合表单、public UI constructor 持久归一、实际 Native/Web GUI 作者操作及
保存冷重开继续 M4D4；M5发行/离线/故障/性能及历史完整 App 门仍未关闭。无窗口编码回转
不当作 ProjectSession 磁盘冷重开或窗口验收。


## M4D4A 公开构造参数的实际来源与持久归一（本阶段门禁完成）

2026-10-15，基线 `bbc3e3c4`。UI constructor 写入保留授权 descriptors，从真实端点及
Inline/Shared Definition 重建 actual code owner ABI，再归一同一 AuthorValue。公开查询
保留实际库 reference_owner；独立 Origin→Forwarder→Parent ImportedLibraryType 根已通过
正式 Session/Native/Chrome 同源验证。保存/重开/paste/整正文替换对库构造值使用同一
borrowed canonical walker，普通 Definition 原政策不变。

Null清除校验完整成员身份，来源发现只投影本次修复的旧关系、不分配作者ID或写作品。
Project 增量适用性 hook 在权限之后、旧缓存验证之前决定 byte fallback，最终候选/来源/
revision门保持。UI只读JSON投影保留i64，MAX与MAX−1完整Diff及冷开精确。

最终真实Session默认Native5、memory-first Native5、实际Chrome5通过；转发根另Native1/
Chrome1通过。Definition107、UI原lib91、Project历史2、原constructor同源/Kind1通过，
App wasm all-targets与基础门通过。默认发布拒绝制造孤儿；memory-first两端断言真实退役
后接受修复并SaveAll。详情与早期fixture失败见
[M4D4A证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4a-2026-10-15/README.md)。

新Session重开使用MemoryStorage，不替代实际GUI或磁盘冷重开；函数Inspector复合编辑与
Native/Web作者运行闭环继续M4D4B，M5及历史完整App门仍未完成。

## M5A 已保存版本的精确资源包导出（独立基础门完成）

`export_saved_resource_package` 复用现有 CELLPKB1/schema 1 与导入身份映射；原作者资源包
导出策略保持。新分支只读确切 current saved／历史 pin 的正文、引用和完整 content／aux
角色，资源可见性授权先于保存状态查询，逐项核返回身份、长度和 SHA。结束时复核调用方
原 ProjectRevision 与 author cursor，防止目录、选区或未发布作者变更混入另一份快照。
版本清单来自同一个实际编码包；路径、名称和标签是稳定捕获的当前 Catalog 元数据，
不宣称旧版本保留历史路径，也不自动保存草稿。

Native 新增 6 项实际资源包回归与 1 项 Desktop 权限拒绝通过，原包／历史／Session
回归 6 项通过；`memory-first-authoring` wasm32 检查通过。首次权限 fixture 的注册
位置及缺少保存前置均保留原日志，修正测试准备后复验，没有把准备问题冒充生产缺陷。
具体命令、6 个源文件与限制见
[M5A 证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5a-2026-10-15/README.md)。

这只是 App 发布器可复用的 Project 基础。M4D4B Inspector 与实际双端作者闭环仍继续，
M5 的 App 静态核验、离线分发、故障／性能及完整 App 门没有由本阶段代替。

## M5 UI Save 成功回执与只读回显交接（专项门完成）

同一真实 Session 的 DocumentSave 已 Applied 后，精确 UI metadata 调用点注入一次
Busy，复现 Core clean 而 UI 保持 dirty 且未安排读取的缺陷。保留错误分类的 metadata
helper 与原有有界 UI reader 接续，沿原 Session、binding generation、UI request key、
command ID 和 saved-through 读取真实当前作者状态；不重复保存、不抹掉新编辑。
非 Busy 或读取耗尽保留原 Applied，并显示回显读取失败；旧 owner 不改当前 UI。
Validated／empty 保存仅核对当前 UI，不记录新发布或推进无关 saved prefix。

原受控红 0/1 转为新交接组 7/7，既有 titlebar、SaveAll 与 scoped-save 11 项通过。
Logic Save 增加真实 publication lane 接纳与作者队列已排空断言，未改变 handled bool
的事件消费含义。原失败和 fixture 修正均见
[专项证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5-ui-save-2026-10-15/README.md)。
这不反推历史完整套件的原失败原因；完整 App、实际 GUI 与 M5 总门继续验证。

## M5B App 静态保存发布与正式菜单路由（专项门通过，产品验收未完成）

正式发布器沿 `SavedPublished resolve_main → prepare_run → 同 PR SavedOnly export`，完整核验
codec 实际输出中的所有确切函数包版本、模块、合同、license 与 retained files。允许原有 dirty
作者状态且不 Save，不改 PR/history/cursor。静态 publisher 与正式 Task dispatch 共用精确
`cell.scalar.v1`、`cell.buffer.v1`、`cell.typed.v1` predicate；拒未知 profile，不创建执行授权。

File 菜单 Native/Web 命令已接 Controller；成功回包核 ProjectId 与 Session pointer 后复用既有
`.cellpack` 保存/下载器。交付沿原 CELLPKB1/schema 1，派生报告 `cell.run_release_report` schema 1
已登记，采用 4 MiB 无输出分配计数再精确编码。报告当前内部验证，未宣称 GUI 单独下载报告。

Native publisher **7/7**、Controller **3/3**（含 dirty 主入口只读与跨项目/同项目新 Session 拒旧结果）
通过。首次包环境/Port 委托、compressed magic 断言和未先保存正文的 Controller fixture 失败均保留；
实际记录、逐份 source/log SHA 与正式路由范围见 [M5B 证据草稿](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5b-2026-10-15/README.md)。

先前第四次完整 App **1157 passed / 0 failed / 50 ignored，422.60s，exit0**；前三次完整失败日志、
四项focused测试修正及来源限制均保留，见M5B四轮报告。没有把原始未复现的错误统一归因autosave，
也没有把50项ignored记作执行通过。完整App门通过不代表M4总完成或所有GUI/离线门完成。

Root实际FileSetMain/Save后Native/Web导出两包均260601字节，物理SHA `482801de…f71def`；
独立静态151项审计与后继实际GUI证据见 [M5C](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5c-gui-release-2026-10-15/README.md)。
Native新项目正式导入先拒无grant、批准后运行；正常退出后新PID78268、无HOME/Cargo/Rustup环境、
新user-data且PATH无Rust工具链，重新grant后Run65b81171e48e输出成功。此为冷缓存门，未证明OS断网。
Web已有新项目导入编辑/冷reload再grant/run；CDP全面offline阻断loopback Worker的失败原件保留。
允许形态为完整本地静态服务；原recipe/inventory与11文件230320933字节库存已补链，45静态检查及
11文件真实HTTP GET长度/SHA/header/MIME通过。该HTTP门不运行guest，不宣称airplane可reload。

M5C补充浏览器实际落地下载：CUA download事件等待超时、且混有用户Chrome操作，触发者不确定；
之后实际Downloads条目与Finder路径、Q归档和软链接可证文件已落地。WebBrowserExport.cellpack
为260429字节、SHA `3ed95b2f…f56cc65`；独立有限解码两资产、已保存Webcaption与9155精确包，
不与Native导出的260601字节包混同。原receipt/UI摘录与限额核验见M5C。
constructor摘要限额后续修补由另owner完成；其后full首轮1158/1/50，唯一recipe-worker旧setup未先
显式publish的测试修正只调用既有publish_fixture并补诊断，原真实gate/32次zero/15秒均保留。
再full最新 **1159 passed / 0 failed / 50 ignored，367.14s，exit0**。六轮完整原件与源前后SHA见M5B；
1157只保留历史快照。Root20项最终M5源清单不吸收UI修补；wasm all-targets终态也已由Root收exit0、12.73s；D4F GUI与兼容升级/missing/restore全生命周期
由各自owner继续收证，M4整体结论待Root确认。

constructor后新Web库存另收11文件230326384字节、65静态检查及11文件HTTP重放通过；旧230320933字节库存、六件旧报告/helper与旧dist归档均保留，M5C清楚分列身份，不代替D4F GUI。

M5当前选定源码新增21项清单（原20项+recipe-worker测试），旧清单保留且不称全source；M5B/M5C补收wasm完整警告原件与Root终态来源，未提前关闭M5整体门。

## 2026-10-15 M4 作者与公开构造参数整合验收

M4D4B 已提交 `412f7b08`：函数 Inspector 的 Record/List/tag Enum 编辑使用临时 Draft，
完整所属来源参与字段归一，确认一次正式 Command，取消不改作者状态。公开查询中的
稳定 JSON 字段键崩溃另由 `85d33248` 修复。Native/Web 实际函数创作、真实 typed Task
运行与重开证据见 [M4D4D](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4d-gui-2026-10-15/README.md)。

公开 UI 构造合同超过旧 16 KiB 展示摘要限额时曾被截断，`46c30e6c` 沿原查询总预算提供
完整操作合同，缺失/截断/超预算明确报错；没有增加另一套作者权威或无界查询。
[M4D4E](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4e-constructor-query-2026-10-15/README.md)
记录 Native 8、实际 Chrome 8 与 App 定向 5 项通过。

[M4D4F](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m4d4f-constructor-gui-2026-10-15/README.md)
另证 Native 实际 UI 资源实例的 Settings 五种叶值和 Samples 列表编辑、Draft 取消、
一次确认、完整 Undo/Redo 及保存新进程冷重开。正式 Query 提供 clean/Revision，实际
保存正文补足展示摘要省略的复合值；重开后完整保存字节 SHA 保持相同，界面测试有
3 个 ready owner、0 fault。运行接口值已脱敏，不能把它称为逐值 runtime readback。

截至 `46c30e6c`，M4 已实现批准的复合类型、真实 guest、参数作者与公开构造归一范围，
并完成上述平台矩阵。Web 构造参数共享回归已测，整套 Web 构造表单窗口未另行复跑；
这项限制与 Native 的实际表单验收分别列出，不扩大为未执行的平台声明。

## 2026-10-15 M5 高频调用与字节任务性能

`9dbdc9d5` 的 [F22 证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5-f22-2026-10-15/README.md)
记录真实 release SDK 的直接调用/SDK/JSON 分解，以及同一 buffer guest 的 Native/Chrome
长度阶梯、预算拒绝和热 gzip/gunzip。高频标量每路 100000 次、25 个 batch，百分位属于
batch 均值，不是逐次尾延迟。Native 与 Chrome 的 backend 时钟口径分别保留，不作不公平
平台倍数比较；该数据也不代表整个 App/Blueprint VM 的高频吞吐。

## 2026-10-15 M5D 恢复验收与 M0–M5 整合结论

本次没有再改 Rust。最后生产实现仍是已验收并提交的公开构造合同与精确保存发布路径；
`812f0a15` 同步使用指南。[M5D](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m5d-recovery-2026-10-15/README.md)
补齐实际窗口恢复链及完整作者比较：

- 同一模块、同一完整合同的许可修订包使精确 package digest 从 `9155be81…` 变为
  `af96d558…`；GUI 兼容升级只改变 LibraryImport 的实现摘要与来源，Undo/Redo 完整 snapshot
  分别等于升级前后。实际输出历史保留 Run `368a0d3fb65e` 的 caption 和停止记录。
- 独立 Missing QA 通过公开 Command 准备缺来源图，正式补齐零参 `blueprint.ready` Handler。
  旧 bare Begin 的入口拒绝不计为缺包拒绝；新图实际试跑明确拒绝可信库类型来源不可用。
- 保存基线 PR7/doc12/clean，正常退出后新 Native PID88892 重开；完整查询 result 与退出前
  完全相等，含库、参数、Pin、连线、布局与未绑定来源。一次 CUA 退出后读取意外拉起空窗口
  的采集插曲独立保留，空窗口已正常退出后才显式受控启动原项目。
- 实际 FileImport af96 后 PR8/doc12，整份作者 snapshot 保持原值，导入没有自动恢复来源。
  GUI “用此包恢复选中函数库”形成一次正文变更，PR9/doc13/clean；完整作者正文只有
  `LibraryImport.package_source` 从 None 变为真实项目/资源/保存版本，其他全部相等。
- 恢复后未授权试跑仍拒绝 af96；GUI 明确授权后 Run `7067ccccd553` 实际打印
  “Native typed：复合参数已生效”，正式观测 completed、0 fault、无诊断，随后停止。
  grant/run/stop 前后的完整作者查询 result 完全相等，没有改作品历史。

窗口截图存在延迟一帧的原件，按实际画面归属保存；缺来源错误由实际 AX 原文证明，
升级输出和恢复输出分别有正确可见历史，不按文件名推断成功。新窗口经一次系统 zoom
后正确重绘，未为采集问题改生产代码或重发未知写入。

批准范围的 M0–M5 已完成，可供用户最终检查；M6 仍需单独需求和评审。
当前综合证据分层如下，不把自动化、运行或视觉互相替代：

| 层次 | 最终结论 |
| --- | --- |
| 编译与静态门 | 最终 Native/Web 产品构建通过，最新 wasm all-targets exit0；文档、fmt、格式登记与依赖检查通过。 |
| 测试 | 最新完整 App 1159/0/50；六轮完整历史、fixture 准备修正和警告均保留。各共享包和真实 Chrome 定向门按阶段独立留证。 |
| 实际运行 | 标量、Bytes 与 typed 的 Native/Web 真实 guest；Native 导入隔离冷缓存复跑、Web 最终构建重载授权复跑，及本轮 Missing exact restore 后运行通过。 |
| 实际作者与视觉 | Native/Web Blueprint 作者链及重开；Native UI 构造参数五叶/List、Draft/历史/完整保存冷重开通过。Web UI 构造表单整套窗口未复跑，运行属性脱敏不记为逐值 readback。 |
| 发行生成物 | `.cellfn`、两目标 `.cellpack`、Native 验收应用、Web 完整静态目录与同源 HTTP 配方均保留任务目录，精确身份见 M5C/D。不是独立安装器或 PWA，不宣称 OS 断网或禁用 loopback 后启动。 |

本机最终查看入口：`m4d/d4c/native-app/Cell Editor.app`、
`m4d/d4c/NativeTypedReleaseQA.cell`、`m5/upgrade/NativeMissingSourceQA.cell`，
以及 `http://127.0.0.1:18125/`。相对路径均位于
`/Volumes/App/codex/cell/blueprint-function-library/` 下；Web 分发配方为
`m4d/d4c/OFFLINE-README.md` 与 `start-offline.py`，完整库存身份见 M5C。

## 2026-10-15 继续 M6 五类全部能力

用户指出 M6 尚未完成，并明确选择“五类全部推进，逐版验收”。M0–M5 的完成仅代表
前述阶段，不再作为整份路线图的关闭结论。当前五类均未实现；代码审计已确认同步
WASM、可捕获失败、外部业务 Host、Native 子进程和实际实例复用各自仍有明确边界。

[M6 实施方案](blueprint-function-library-m6-plan.md)给出当前事实、候选实现顺序、作品/
合同/profile/授权/缓存的映射及逐版验收条件。该页为方案，不是实现或测试收据；重大
运行架构和作者格式先按根 AGENTS 规则审查。后续继续遵守每版测试、实际运行、文档
同步及独立提交，五类各自通过后才关闭 M6。

用户随后已批准“按方案实施，从 M6A 开始”。当前实现错误模式与稳定附加端口、
Core 分支接续和编译支配检查、正式作者 Command 及 Inspector；对应门禁尚未完成，
不沿用 M5 的 1159 项完整 App 结果作为 M6 测试通过证据。

## 2026-10-15 M6A 显式声明业务错误捕获

M6A 的 compute Task 切片已实现并通过本版验收；M6B–M6E 仍未实现，整个 M6 保持开放。
[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-function-library-m6a-2026-10-15/README.md)保留全部失败候选、
最终源码和原始回执，不能把不同快照的专项通过数叠加成当前完整门。

调用点显式选择 `capture_business` 后增加稳定 failed 与 code/message/field 端口，原成功
端口不变；缺省仍传播错误。只有真实合同声明且核验通过的 Business 可以捕获，系统故障
沿原分类终止。编译器和 Core 共同检查全部入口、传递数据依赖、循环结果退休及完整 Return。
作者变更使用同一正式 Command；取消不写作品，合法确认一次事务，连线保护明确拒绝，
同模式的正式 prepare/apply 不推进正文、游标、dirty 或历史。

本轮还修复实际 App 验收发现的两条必要路径：Project 在判定无变化前补齐实际来源闭包，
并在权限、CAS、预算与严格领域证明内判定；后台 Task 提交/完成由 Host 通知接续原票据。
Host 每轮快照待办、每窗服务一次，Web 补足安全点之后的通知预取调度，避免同轮自唤醒
阻塞输入或丢通知。准备阶段仍只安装并排队；首次普通 tick 前的旧提示不提前执行新 Run。
显式调试派发的真实 Task 仍可在 Paused 状态接纳回执，不自动续步或增加模拟时钟。

| 层次 | 本版最终结果与准确边界 |
| --- | --- |
| 编译与产品 | Native/Web 产品重建通过且记录前后源一致；App/Host wasm 全目标检查、fmt、环境/LFS、格式与依赖门通过。 |
| 完整回归 | App **1172 passed / 0 failed / 52 ignored，353.27s**；Host **50/0/5，6.72s**。App 内部受控子进程的单项输出不另加总数；默认忽略项未执行。 |
| 共享与作者专项 | Definition 117；Core+Runtime all-targets 437；Compiler、Frontend、Runtime 及作者三域的 Native/实际 Chrome 门分别留证。最终 Project default205、memory-first294。各行重叠，不相加。 |
| 实际 Native | 新产品正式 Bridge 冷重开，整份作者 result 等于保存基线 PR15/doc9；新 Run `…c87e3e29c29c` 在 Stop 前自然 completed，tasks/waiting/fault 均0、诊断为空。完成及 Stop 前后作者结果全等，caption 在实际输出中可见。 |
| 最终 Native 交互 | 新产品 Escape 在同一行恢复；辅助功能确认真正返回 NeedsRebind、保留全部连线；辅助功能取消即时恢复。Draft、拒绝及取消后的完整作者结果均等于基线。较早成功 GUI 确认、Undo/Redo、保存新进程重开和最终 Native EUI Activated 回归分开记录。 |
| 实际 Web | 同源新页面重开保留三节点三线、模式及参数，重新授予本次权限后 Run `d792d4254d26` 打印正确 caption。后继显式 Stop；不据截图推断 Web 自然终态或完整作者 JSON 相等。Escape/确认连线保护/取消的实际窗口证据及其源码快照分别保留。 |

Native 最终输出另有一次音频设备 Xrun 警告，与函数库诊断为空分列；长 NeedsRebind 文本
在属性面板中存在视觉截断，实际 AX 保留完整文字。后台通知本身使用零时间片；实际普通
帧仍会推进 active clock，不能把整个 App 的 elapsed/active 秒数断言为零。

后续按已批准顺序推进诊断/可信绑定、Native 子进程、外部 Host、真正同步 Function 与复用。
用户补充要求 UI 优先 `cell_editor_bridge`、缺能力直接修补；Inspector EUI 观察/输入的窄
Adapter 已完成源码映射，仍未实施，不将只读方案算作本版产品功能或后续 M6 能力完成。

## 2026-10-16 Inspector Bridge 输入与双端验收

用户要求优先使用 `cell_editor_bridge`，缺少能力直接补齐后继续。本版已实现窄范围的
独立 Blueprint LibraryCall Inspector 观察、节点选择及受控输入；CLI/MCP 走相同 schema，
真实控件仍经原 Draft 和 Project Command，不新增作者写入权威。
[精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-inspector-bridge-2026-10-16/README.md)记录源码、原始门和实际窗口。

实际验收修复 Observe 首帧需求、Select 同正常帧渲染后的回执收尾、Pending 读取的锁竞争、
typed Busy 与原终态保护，以及 Native 同平台轮迟到通知丢失下一轮唤醒的问题。
窗口背景中的原 Query 曾超时并在 Raise 后完成；最终 v4 在未进行 CUA 置前/输入时完成
32 次空闲查询及三组 ACK 后原观察 Focus，所有作者结果相等。

| 验证层 | 本版结果 |
| --- | --- |
| 自动化 | EUI 646/0/1 ignored、组合控件 279/0、Frontend 267/0/2 ignored；App 完整 1194/0/52 ignored；最终 Host 51/0/5 ignored；Host 修补后 App 接入 20/0；真实 Chrome Inspector 10/0。各项重叠，不相加。 |
| 编译 | Native v4、CLI、Web 产品通过；App/Host wasm all-targets 与 EUI/组合控件生产 lib 通过。Host 最后修补另重验 wasm，原警告和忽略项保留。 |
| Native 作者 | 选择、Draft、取消、连线保护保持全文；临时无连线节点确认一次 revision，旧 Pin 保留；正式 Undo/Redo 全 attachment 相等，保存新进程重开相等；正式删除临时节点并保存，原全文恢复为三节点三线。 |
| Native 实际运行 | 新构建原精确包授权后自然 completed，tasks/waiting/fault=0；随后 Stop，作者正文不变，实际输出 caption 正确。 |
| Web 实际页面 | 原项目冷开、模式 Draft/取消、NeedsRebind 连线保护、重新授权后真实打印、显式 Stop、冷 reload 重开模式与参数恢复。未从截图推断 Web 自然终态或全文 Query 相等。 |

完整 App 门早于最后的 Native Host 唤醒修补；App/EUI/Frontend 源码此后未改。
Host 最后改动以完整 Host、wasm、重编译 App 接入专项及实际 Native v4 验证，未冒称完整
App 又重跑一次。所有生成物在 `/Volumes/App/codex/cell/blueprint-function-library/m6/bridge-inspector/`。

本版是 M6A 后的验收支持切片，不计作 M6B–M6E 完成。下一版按已批准方案开始 M6B 的
有界日志/进度和可信内置绑定，再推进 Native 子进程、外部业务 Host、同步 Function 与复用。


## 2026-10-16 M6B1 有界诊断与可信内置分片 Task

本版已完成实现、测试和 Native/Web 实际验收；
[精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-diagnostic-task-2026-10-16/README.md)记录最终源码、原始门、
真实按钮操作与保存重开。该结论只覆盖诊断/进度和确切可信内置计算，不关闭整个 M6B。

SDK 增加 owned Context 与有限 fold Task，取消、系统 fatal、Host 次数和字节预算共用一次
调用状态。Runtime 从原真实 Suspended 调用签发 opaque permit，逐候选核验来源、能力、
序号和累计配额；App 只批准 `org.cell.diagnostic` 的确切发行。前后 drain 共享 8192 units、
每 poll 最多 256，2ms 是软停止边界，不能抢占可信 Rust callback。

进度只读显示真实完成轮数，暂停不计算；100% 等待输出接纳和最终成功分开。撤权按钮
与 Bridge 使用同一当前 Run/授权代次入口。验收修复 toolbar padding 导致 Button 超出祖先
命中区、进度滚动容器裁字、独立 Cancel 未终结进度行，以及真实 Session 读争用消耗最后
继续通知的问题。Busy 后的只读 worker 只请求重新核准，不授予执行；Stop 后的实际迟到
回执不能恢复旧 Run。真实 pointer Down/Up、同 Session 确定性读争用及取消回归保留。

| 验证层 | 本版最终结果 |
| --- | --- |
| SDK/Runtime | SDK/macros Native **110/0**、实际 Chrome **9/0**；Runtime **224/0**。Native-only fixture cfg 后专项与 wasm all-targets 通过，生产源码冻结不变。各专项不叠加。 |
| App | 最终全 lib **1216 passed / 0 failed / 52 ignored**，测试 372.63s；真实 Output pointer/几何 **17/0** 已包含在全量门。忽略项未执行，原警告保留。 |
| 编译 | App wasm all-targets、Runtime wasm lib、SDK wasm all-targets、Native v3 包、Web v3 产品与 Bridge CLI 均通过；记录前后源码一致。 |
| Native 运行/视觉 | 最终新进程自然完成默认 65,536 轮，tasks/waiting/fault=0，完整进度与参考 c73…bb5c 可见。真实百万轮暂停后点击撤权，授权 1→2/false，恢复得到 `cell.builtin.diagnostic_revoked`，无本次完成日志/digest；完整作者查询不变。 |
| Native 保存重开 | 正式输入 Reset 清除百万轮 override 并 Save，完整 attachment 字节恢复原默认正文；PR5/doc7 为有意编辑产生的新修订。退出、新进程冷开后完整 Query 等于此已保存基线，默认计算与 Stop 后全文仍相等。 |
| Web 实际窗口 | 正式 UI 创建三节点三线、设置 main、保存；最终产品冷开默认计算成功。百万轮暂停于 31,250，实际点击撤权并恢复得到相同权限码；Reset/Save 后 cold reload 重开仍为 Cell/65,536，新的默认 Run 再次实际 completed 并打印相同摘要。截图不等于 Web 全量作者 Query 相等。 |

历史失败均保留：较早 App 候选有一次 debug 超时但未捕获足够状态，不作精确事后归因；
独立确定性读争用已从红验证为绿。旧 v2 的裁字和未命中撤权不计作通过。Native 一次保存后
Bridge Start 返回已知拒绝且 Observe 证实无 Run，随后正式启动成功；未把脱敏错误猜成具体原因。
验收中的一次 Undo 针对 Save 历史而未清输入 override，已 Redo 后用正式 Reset 恢复；
不以该次失败断言替代最终完整 attachment 与冷重开检查。

全部可控生成物在 `/Volumes/App/codex/cell/blueprint-function-library/m6/b1/`。
后继按已批准顺序推进 M6B2 的真实绑定/公开属性/UI/Scene 值能力、M6C、外部 Host、M6D/M6E。


B1 最终格式门另补上版 Bridge 的序列化审计库存，74格式族/78头通过；此清单以
include_str! 编译进发现结果。故在无执行/解析源码变化的前提下另建 Native/Web v4，
422个含登记的产品观察文件前后相等。Native 的实际完整清单等于审阅源，两个平台新包
均冷开相同作品并自然完成默认计算、打印参考摘要；v3 的完整按钮验收证据仍独立保留。

## 2026-10-16 并行开发与集中验收

用户要求加快推进，本对话改为主调度、集成和测试中心，开发代理在独立工作区并行实现。
M6B2a 的最终测试、双端运行和提交继续进行；B2b 已分为契约/SDK、Runtime、Editor、Scene Host、
App组合五个开发工作区，公共合同由中心冻结，代理直接对齐接口。它们的开发状态不能算作
已集成、测试通过或已发布。C1子进程协议与D1同步探针已准备独立工作区，按空闲开发槽接续。

隔离基线快照 `87169fb0f0d0d9babc0ac8907c8d00a5c1c5a76b` 只用于并行开发输入，包含待验收B2a工作；
它不是B2a完成提交，也不替代本页各版验收记录。主分支没有因创建快照而移动。
各代理只提交自己阶段增量，中心依次集成；每版仍提供受影响测试、真实Native/Web运行、文档
和正式中文提交。旧失败保留，源码/产品对应关系单独核验，不能用并行开发速度代替验收。

## 2026-10-16 M6B2a 可信控件数值与对象绑定

已接入org.cell.ui_value/read_number与write_number，复用正式BindingId作者Command和原Runtime UI模型。
Runtime签发真实短借用对象证明，App精确发行/来源/Run授权核验。撤权会失效同一待消费Query，
实际红轮Cached0.25撤权后错误Print0.5已由原VM回归修复；修后Permission且无新Print，已提交值保留。

[最终证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-value-2026-10-16/README.md)分列机器门和Native/Web v2实际操作：
绑定/Draft取消/一次确认/同选/UndoRedo/保存冷开；指定Slider读写，另一目标为0；撤权后拒绝原调用。
Native v2保留用户三个节点的位置调整，以P7/D27另立比较基线，不覆盖v1。Web鼠标实际读值
0.24870465695858002、写后读0.75，Stop回作者布局0/0；不从截图推断Web完整Session字节或历史。

Definition123、SDK/macros124、Core212+integration13、Runtime237、Editor最终91等分层门通过，
各重叠门不相加。最终完整App v5为1233/1/52（4threads），唯一首次只读Prepare Busy；仅cfgtest
等待修补后整个socket模块9/0，未再重跑全lib，不能写成一次1234/0。App数值/撤权4/0、grant1/0、
read-lease10/0、UI契约13/0均独立留证。Native/CLI/Web产品和shared wasm通过。
feature-off test/check的cfg编译限制、App通知耗尽Stop分支仅源码复核等限制如实保留。

中心继续集成独立B2b实现并测试/实际运行；C1/C2子进程和D1循环计费探针已交开发提交，均尚未
中心验收，不能算作M6C/M6D完成。B2c统一PublicEndpoint context与真实Write Task正在并行实现。

## 2026-10-16 M6B2b Scene Animator 与 Bridge 双端收口

已实现可信Scene Animator read_seconds/seek_seconds、完整Binding/组件来源、真实场景推进与Query epoch，以及独立read/seek授权。Native/Web v3已实际运行、保存冷重开；证据见[本版验收](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-scene-animator-2026-10-16/README.md)。本版实现与精选证据同次提交，静态门由中心完成；不据源码候选关闭B2c或M6C–M6E。

Core212+integration13、Definition128、SDK119/macros9通过；同一复合命令Runtime原249/1使整体exit101，修正测试调度后Runtime独立250/0。Editor93、Frontend268/0/2ignored、SceneEditor82、SceneView82/0/3ignored，以及Scene正式作者2/0。App Scene专题8/0后增冷导航，最终绑定专题3/0；Bridge owner2/0、原UI值4/0等分层门通过。所有专项重叠、不相加；未重跑当前完整App，零测试命中过滤器不计覆盖。

Nativev3实际打印0.25/0→3.4413818679749966/3.1913818679749966；read授权1→2，旧代次seek拒绝、当前代次seek→3。Stop前后完整Query相等。绑定A→B为D47→48；Undo/Redo/Undo+Save后P6/D47，全节点回初始。Model/Prefab实际预览再回Logic三选项/A；新进程冷开完整Query相等、SaveValidated与popup取消零改变。Webv3实际打印0.25/0→2.2516699796542525/2.0016699796542525；保存冷开显示9nodes/10wires/A、Delay2、Scene三实体clean。Web截图不扩称完整Session历史相等。

v1→v2有17路径变化，v2→v3有生产editor_documents.rs与绑定回归两文件变化，最终按v3复验。Web build仅监399个App文件，Native/Bridge监8626；重叠hash相等，不扩大Web监视范围。构建后仅格式registry新增两处登记，Rust未变，但该清单include_str进入产品，故v3产品与新登记静态门分列。原unsupported/stale观察失败和后续fresh成功均保留，不作无证事后归因。

## 2026-10-17 M6B2c 公开 UI Number（本版双端功能出口通过）

可信公开Number Query/Write Task、完整公开import与Owner/Instance目标、原FIFO/typed回执及
独立read/write撤权已实现。Definition16、SDK1/macros7、Core214、Runtime262、Editor97、
Frontend268/2ignored通过；App8含6功能、1SDKfactory与1默认导出no-op，另显式QAexport1、
metadata3、revokePolicy1、B2b绑定3通过。wasm all-targets及Native/Bridge/Web v1构建通过，
各原gate source_equal=true，原红轮和修补保留，未代表完整App全量绿。

Native已实测同选/取消零作者变化、清空import与Undo/Redo/Undo+Save后69节点恢复；
同Run两个不同Owner child实际值42.5/0，预撤write为0/0，预撤read为42.5/0且保留原撤权诊断；
旧代次拒绝、新Run重置、各Stop后Root/Child fullQuery精确不变。Native首次冷开P4/D43 Root/Child fullQuery exact、冷Save0/0 seq0已完成；后续未知同正文
事务P4→P5保留且不归因，freshP5独立popup取消的fullQuery/history精确不变。Web31files
已正式导入，正向42.5/0、预撤read/write均实显原撤权诊断；Web缺完整Query，不推断负向值。
Web Save后reload并选择确切Project，冷开13nodes/18wires，新Run再实际42.5/0，
本版双端功能运行/保存冷开通过。Web同选/UndoRedo未做、无完整作者Query，Native及共享
自动化作者证据分列；M6整体仍开放。证据：[B2c](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-ui-public-number-2026-10-17/README.md)。

## 2026-10-17 M6C1 进程协议与父监督阶段收口

独立候选基于正式 B2b `e14b555e`；主树在 B2c `4605c93c` 上整合可选父监督与 bounded IPC，
中心补测协议 5/0、父监督 fault6/0、shared/Web wasm library 编译通过，三个原始门均
exit0/source_equal=true。[范围与证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c1-2026-10-16/README.md)
分别保留原开发树首次编译红/修复后结果及本次实际主树收据。故障 peer 真实覆盖 OS 子进程
生命周期但不执行 Wasmtime；原独立整合只静态验证的记录仍属历史，不代替本次实跑。
未切换 App backend，未验收产品发行、GUI、Linux 或完整 OS sandbox；C1 切片完成不等于
整个 M6C 完成。完整 docs/依赖/格式静态门另按最终提交源记录，不由这三个门推断。

## 2026-10-17 M6C2 真实三 profile helper 阶段收口

在正式 C1 `a4f13357` 上整合 scalar/typed/buffer 专用 Wasmtime 子进程及父端完整候选重验。
主树联合门 fault peer6/0、实际 helper8/0，旧 API native_backend 8/0/0ignored、native_typed 4/0/0ignored、native_buffer 6/0/0ignored，
以及 shared/Web wasm library 编译通过，三个门均 exit0/source_equal=true。
[阶段证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c2-2026-10-16/README.md)保留原开发树 SDK 引用/
导入编译红、6/2 运行红、sender 诊断、readiness/capacity 修补和新主树实际结果；不将两轮
重叠 fault6 相加。原独立整合未调用 Cargo 的记录保留为历史，不替代本次新依赖闭包验证。
C2 执行器切片完成；App 默认后端未切换，App 发行/GUI/Linux/OS sandbox 与完整 M6C
收口仍未验收。最终文档/依赖/格式静态门由 Root 随提交源另行记录。

## 2026-10-17 M6C3a App 子进程本机验收闭环，平台与UX边界保留

主树 `35d85b7a` 加当前 staged 变更接入正式 App 外部 scalar/buffer/typed Task helper，
保留原完整来源、授权、ticket/permit、FIFO 与回收边界。中心父端 SDK 错误身份专项 **1/0**、r05 正式 source **2/0**、
全部 Task 适配 **38/0/0 ignored**、共享 wasm32 all-targets check、原 Native API **18/0**
（backend8、buffer6、typed4）和 packager Python **13/0** 均通过。
Native 构建及 manifest/签名检查、Bridge 构建冻结、实际 Trunk Web 构建和 dist 检查五门
全部 exit0；签后 helper、签后主程序与 Cargo 签前字节身份各自保留。
[精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-process-c3a-2026-10-17/README.md)收录 compact 来源元数据、
原日志无损压缩、QA 原字节复制收据和产品库存，不复制巨大 source 清单或二进制。

原失败保持独立：r02 scalar10/2且Stop通过；r04 APFS clone scalar sequence11/1、
同 artifact 隔离 Stop1/0；r04全适配36/2、r05新编译38/0。Buffer FIFO 的实际 Budget
由夹具双链资源竞争触发，新 idle 夹具保持原预算、期限、三次同候选、两输出和八调用。
Stop 旧失败根因仍未证实，外部 cleanup 未应用，不将新组绿写成全局槽问题已修复。

后继 Main cfgtest 清理版使用独立 `build-main`，APFS CoW 复制后对全部56个 workspace
包执行官方 `cargo clean --locked --offline`；原共享 `build` 未被重验任务写入。实际全部
Task **38/0/0 ignored**、正式 source **2/0/0 ignored**。首轮 `-vv` 的39个
Compiling/Running workspace root 均为 Main，无 workspace Fresh/错误 root；9084项源
在完整窗口相等。签后 v1 helper 原件与新缓存副本同为 d9fefbe5…4135，strict 签名均 exit0。

新 C3b 实际满槽 `Budget / cell.wasm.staging` 与原 r04 未证原因分列；修补仅 cfgtest
有界等待自己8个 jobs 实际终态/reap 与原槽账本归位，C3b scalar12/0 后静态 forward 到
Main，再由上述独立门验证。去掉只读 cfgtest getter 后，native.rs 与 v1 构建输入字节相等；
tests.rs 整模块不参与正常产品与 wasm，其他差异只有文档/证据，因此无需仅为该修补重建
v1 产品。wasm 按 not-wasm 整模块守卫继承 r05 all-targets 绿，未新跑 wasm；精选证据保留
原 source 摘要与压缩日志，不复制9084项大清单。

fmt、依赖、格式登记及环境 r05 门已绿；本轮新增文档与证据的最终静态检查另记。
Scalar Web 实际运行与冷重开复跑已通过：18127的 C3a v1 新 dist 正式打开原
WebM6CaptureQA，同 ProjectId `01a13e57-d2ef-7543-8961-2ddbf2b8cde0`。首轮无 main
的 NotFound 保留；正式 SetMain＋保存建立基线后，全局 Run 输出
`Web M6A：声明业务错误已捕获`。Root reload 后正式重开同项目，授权重置后重新授权，
再次全局 Run 完成；新 Run 可见短标识 `8a8ed62f914b`。两轮 Stop＋Save 均显示原3节点/
3连线与 `no changes to save`；页面 DOM 精确引用本版 JS/WASM，截图及产品绑定收录于
上述精选证据。可见图数/clean-save 不扩写为完整作者/history/cursor 精确相等。

Typed Web 首轮与冷重开复跑亦通过：18125的同版产品正式打开 WebTypedReleaseQA，完整
ProjectId `01a13d69-1dc0-7a01-87bf-5cb28e519e67`，原包可见摘要9155be816ce1、2函数。
原 main 已存在，本次未 SetMain 或修改作品；两轮实际输出均为
`Web typed：发行包导入后编辑成功`，Run 短标识分别46714b9dc761、6fadc3bb2455，同
Asset d83581c88d98。两轮 Stop＋Save 均显示原3节点/3连线与 no changes to save；
独立 Typed DOM 及精确 v1 库存核验与截图已收录，不扩称完整历史精确相等。

Buffer Web 首轮与冷重开复跑亦通过，同 ProjectId
`01a139a5-dac9-7852-964f-0dc9a6b661e3`。当前作者基线为8节点/9连线，额外 Print/Format
节点和当前图文本保留；旧6节点历史不适用。首 KnownRun 无 main 错误保留，正式
SetMain＋Save 建立运行基线属有意作者变更；Inspector 当前输入前缀 `Cell Bytes wxohyer`
与 Console 对应，标点转录不冒称 Unicode 字节等价。两次全局 Run 输出当前文本并完成，
冷 Run 短标识 `ccc5da1345ea`、同 Asset `b5d6b6535ed6`，两次 Stop＋Save 均为原8/9与
无更改。输入输出同屏、首轮与冷重开终态及独立产品绑定已收录。

三类Native首轮亦已完成，仍是原签后v1产品/Bridge身份。Scalar、Typed、Buffer各自自然
completed、无task/wait/fault，完整Query在运行前/终态/Stop前后/Save后五点精确相等，
本session history/cursor与最终validated空Diff Save也精确。Native实际Console分别为
`Native M6A：声明业务错误已捕获`、`Native typed：复合参数已生效`、
`Cell Bytes：你好，世界！1234567890`，由Root实际截图/proof确认。Buffer机器FullQuery
证明的是blueprint.value中的作者输入精确字符串，不是机器Console字节读取。Typed/Buffer
正式SetMain后才建运行基线，P19→20和P29→30的有意作者变更分列。

Scalar还完成正常退出旧PID16301后同bundle的新进程冷开，instance1edf15b6…/PID63745，
Run `bprun:01a146f6-4788-7110-a889-86a8b8ef9d84`；完整Query/PackageSource与首轮相等。
旧/新session的saved-through.session不同，各session内部运行历史/cursor分别精确保持，
不声称跨session游标UUID相同。全部收录于上述精选证据。

Typed与Buffer在同新进程也完成正式冷开、重新授权、新Run及Stop/validated Save；其
完整Query/PackageSource对照首轮精确，session内历史/cursor不变。新Run分别以
4e6677843ca5、cd8f8591f054结尾，完整来源与转换收据独立保存。Stop前自然终态来自
run-observe；Root先queryexact再完成唯一Stop，之后截图查看原Run日志，finish不重发。
Typed两次菜单show未显示面板、Stop后恢复的UX仍pending，不归因丢注册。另有Run为空的
AudioXrun INFO，不写成全应用无任何日志。

Missing helper故障也已完整验证：Buffer Run c0401ed6f8af的实际UI ERR为
`cell.wasm.helper_unavailable: helper missing/unreadable`，机器仅脱敏host diagnostic；
原作者Query/history/cursor、Stop和最终validated空Diff Save精确。受控缺失窗口finally恢复
原signed helper bytes/d9摘要/模式，helper及bundle签名verify均0、未重签。继续Query/Save
可用不扩写成已提交新的作者编辑事务。

Tamper机器failure＋Stop及helper恢复已证，但Mac再锁、缺实际UI原文/截图，仍pending。
Crash首轮ps watcher未捕获短child、未发信号，实际正常完成且无diagnostic；已Stop并核
作者/history/noopSave，closed_not_accepted，不算crash验收通过，等待更精确观察后独立重验。

后继libproc实际核定child67519/PPID63745/startidentity、一SIGKILL，原Run6056228e5bde
机器host诊断1、0tasks/wait、source不stale；Stop/Query/history/finalSave精确，原child消失、
App仍在且原d9双签0。tamper机器终态也补齐；两项仍缺实际UI proof/继续编辑，不增加完整
Native接受数量。旧pswatch未观察到child的negative不被覆盖，guest预算/产品未改。
指定两源码README deny及两个可读manifest的4项实际对照通过，profile38cef…；旧脚本/proof
hash和仅改TMPDIR后的未跑新脚本分列，不称App已在该环境运行或物理无checkout。

Root后继在原63745实际解锁并展开保留Console，tamper与crash-libproc原journal都complete。
实际UI分别是helper_unavailable/helper digest differs与process_protocol/input transport failed；
child crash归因还依赖原67519精确SIGKILL receipt，不改成Unavailable。两项Query/history/
cursor/Stop/finalvalidatedSave精确且原Stop未重发，旧pending/psnegative不覆盖。
继续编辑recovery7phase及cleanPATH/source-deny新进程三profile由Root后续实际完成再收口。

过去TCC/锁屏/pending未覆盖，tamper锁屏及原进程后继解锁读取原日志分别保留。当前已接受三类Web运行/冷重开、
三类Native首轮/新进程冷开及missing故障；tamper/crash原RunUI与Query/Save证据也已闭合，
后继Root完成故障后7phase作者恢复：唯一标题改名/恢复恰好两正式Command，完整review/
accepted Diff一致、history/cursor推进0→1→2、最终语义恢复，逻辑reopen不称冷进程。初生成
脚本漏aggregate投影首红与修补、draft_active已知失败/Escape新operation全部保留，未重发
已接受作者事务。Buffer PR30→32/D53→55为有意变化，不再套用旧header。

清洁PATH=/usr/bin:/bin、emptycwd、codexTMPDIR、同38cef已知两source根read-deny的受监督
新PID85011/instance3fa76e71…实际跑三profile均complete，launcher/inspection/Runtime身份
相等，最后正常Quit/exit0，helper无直系残留、d9及双签0。r02读取脚本真实4/4；r01启动
无活instance/无exitcode及r01原读取门分别保留，不能把r02绿重标旧源。Buffer新旧Query仅
Root批准的PR/Doc/snapshot三header差异，无semantic，当前Run内Query/history/Stop/Save精确。

本机macOS/Web运行/冷开、故障及作者恢复、指定源码不可读环境实际运行已有闭环证据。
源码物理仍在/profile其它allow default，不称物理无checkout或完整OSsandbox；Console截图
不称机器Unicode字节读回，跨session cursor UUID不同分列。Linux实机未跑、Typed面板UX及
无Run AudioXrun观察未做生产修复/根因确认。最终9010-source生产闭包复核只是旧v1字节等价
与Main38确切cfgtest来源，不是新重建/重测；C3b与整个M6C/M6继续开放。

## 2026-10-17 M6C3b 外部诊断进度 Task（Main 自动门与本机双端运行/冷开通过）

在C3a正式提交上接入显式 `cell.host.task.v1`：真实SDK有限循环通过有界让出、原opaque
permit与ACK接入既有Runtime观测、Console和进度投影；原完整来源、授权、FIFO、暂停、
撤权、Stop和实际reap信用边界保持。SDK/profile/helper/Worker/App实现与实际门配方见
[外部Host进度](../../app/cell_editor/docs/external-host-progress.md)和
[平台合同](../../blueprint_function_wasm/docs/controlled-host-task.md)。

同时回植实际Web App暴露的factory接缝修补：Host session由同一个已链接wrapper创建，
不再索取App未注入的全局constructor；保留profile、函数、token、序号和回执校验。
加入生产App桥与runner组合回归，不能以Node传输适配代替正式Web Editor运行。

本轮Main在C3a提交18ae30b2+63 staged、9315项冻结源c1563232…上实际通过129项，
0 failed/ignored：合同21、真实平台19、同App binary16、JS73；每门source前后精确一致。
SDK首-vv确认正确Main rustc来源、无unexpected Fresh/错误root；原protocol配方7→本版实际5
计数红和纠正proof保留，不补未来测试。App仅一次no-run，后续同binary跑12+2+2。

原冻结Native/Bridge的10文件hash/size及4strict签名实际复核，Main正常Native生产闭包相等，
仅wasm-only与cfg(test)模块排序差异不进入Native产品，原fa5签名helper受控部署/pin不重签。
据此保留原产品来源复用；不冒称新Native构建/重跑。原Native正向与正常Quit后的新进程冷开
已实际验证8390656、4096/4096 Accepted，每轮6完整Query/history/cursor/Stop/noopSave精确；
QA漏17空目录knownfailed、新明确open及唯一SetMain/Save作者基线单列，原QA24文件不变。

真正Main Web r2已构建。Trunk原中断无exitcode，只续同源同BASE/build新label至exit0，
旧129/sharedvalidator/bindgen不重复；原partial日志不覆盖。旧Host context实际红及最窄
factory修补来源保留，最新C4组合Web正向/cold为其独立反馈；真正Main r2首轮/冷开现已实际完成：新Run suffix068a6d71f070/80a81d2a9fe7均
8390656一次、4096/4096 Accepted/项目完成，授权拒绝与确切grant、Stop/Save分列，
HTTP12/12身份绑定，冷footer无更改。六原图路径含两组相同bytes别名，四唯一图与Root
运行收据分别保留；不称Web机器Query/history/cursor精确不变。
当前本机本阶段必要门、产品、双端正向及冷开证据闭合，Linux实机/完整OS边界与其它M6版本
不在此结论内；源码尚由Root最终review/commit。详见
[本版精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-external-host-progress-c3b-2026-10-17/README.md)。
C3c公开Number、C3d外部Animator、C4资源策略及D/E源码没有提前接入。


## 2026-10-17 M6C3c 公开Number外部Task（Main变化门与r2实际窗口通过）

在C3b正式提交2911e6e4之上按67路径接入C3c；9450冻结源c9f62de0…，不提前包含
C3d外部Animator、C4资源策略或D/E。本轮实际Node80及原HostQA真实guest接新Rust
validator+Main生产JS链2项通过，shared validator/bindgen和properMainr2Web构建exit0/
source_equal；Node transport与正式Editor窗口门分开。原Hostfactory修补随C3b基线保持，
旧候选Web结果不改挂带该修补的新Main产品。

Native采用原组件严格继承：2870输入正规化hash02f3b8ff…，40本地包dev/build/模块正文/
macro/manifest/lock/toolchain/cfg/helper边界不变，仅cfgtest声明排序和两份不编译文档单列。
原r04 original16、r06 Number2PASS所在2/1组、r07 queued1、Core11/Compiler14各自原source/
退出码保留，不制造Main App19或新App编译/运行。原Native/Bridge10文件及4strict签名复核、
signed1bba实际SHA/部署/pin分列，不重签、不用fa5/88。

原候选Native/Web首轮/冷开实证留原产品：Native机器公开模型A42.5/B0、Root同RunConsole，
首轮22/cold18完整root/childQuery、各会话history/cursor/Stop/noopSave精确，33文件不变；
旧Native未接受轮、两脚本守卫修正及Web断连coldnegative保留，不倒推生产根因。
真正Mainr2当前51064实际首轮428dfdd79821/coldb48fe3a9d464各Console42.5/0、三个按钮，
每Run唯一RootActivate，授权重置/重新确切grant及StopSave闭合。第三新Run32b2002d5567
先GUI撤write再首次Activate，实际`cell.builtin.ui_public_property_revoked`拒绝，StopSavefooter无更改。
负向只证首次写路径拒绝，不称guest执行/回滚/read撤权/中途race或Web机器模型；原App自动负向
与旧candidate分源。当前本机本阶段必要变化门/产物/Native继承及properMainr2实际首轮冷开/
该首次write拒绝证据已齐，待Rootreviewcommit；其它M6阶段、Linux/完整OS及未提供专项不关闭。
完整门、闭包和原件见
[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-external-public-number-c3c-2026-10-17/README.md)。


## 2026-10-17 M6C3d 外部AnimatorTask（Main继承与固定Web实际双轮收口）

在C3c正式提交07c5b24a上按80路径接入最终同版C3d，冻结9561源3eb917c2…。
本轮没有新测试/编译/Trunk：Native2890输入正规化hash8d03cd9f…和有效Wasm9059
hashed09f8cb…严格等价，原组件与产物身份继承。App19、Scene2、r06export1所在1PASS3FAIL组、
Console1、r07Actor3各保原source/exitcode，不混合成MainApp24；旧合同/helper/SDK与
原JS87/Rust2分别列scope，未把Node探针当Editor。

原r07Native/Bridge10文件/4签实际复核、signed30e固定身份。Native诊断r03与普通cold
PID8137→9144均complete/监督exit0；同作者基线，每轮8完整Query、77原QA/copy、
Stop/validated空Save/各会话history/cursor精确；跨session cursor不混同。
r01clean+savedNone正式打开拒绝及startup副本证据、r02AX/present异常未接受保留。
后两轮成功不称生产修复或旧异常根因已证；五Print为各轮实际采样，不声称精确延时/同时采样。

本轮复用的固定14文件Web产品仍保留原C4global+Hostfix身份，有效Wasm组件同当前Main，
NativeC4代码未接入。Root在18135重新绑定14HTTP，固定产品已实际同ActorQAfirst79bd5a5cbd4b/cold0873d266f5dc，
两模型与各五Console samples、未授权拒绝/精确7cb授权、Stop/nochangesSave闭合，cold实际
reload+正式Open完整project验证。每轮只有一runtime帧，不claim时序运动/完整Web作者Query/history，
不称新Main构建；原02c68候选窗口、r02Native未接受异常仍独立。当前本阶段继承身份与本机
实际窗口证据已齐，待Rootreviewcommit；未提供的专项、Linux/OS边界与其它M6阶段不关闭。详见
[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-external-animator-c3d-2026-10-17/README.md)。

## 2026-10-17 M6C4 可信helper资源策略（Main接入，待Root最终review）

在C3d正式提交020c5e7f后仅接入三Native生产路径及本版文档。固定策略在Job/Engine/线程前降低并回读限制，失败封闭；父App无该生产调用，原IPC、deadline、业务grant/FIFO及实际reap信用保持。Native2891源码/配置与原signed88产品有效闭包等价，不为cfgtest独立mod排序重编App；原profiles10、SDK5、App风险19、资源suite4/raw4及signed88空Jobcontrols2各保留原scope。

Root两Native首轮/新进程cold均complete、监督exit0、五Console采样及每轮8完整Query/Stop/validated空Save/会话history-cursor保持；cold独立机器empty-state未提供，单runtime帧不称时序运动。controls返回70不是失败71，Python父limit读数不是GUI App RLIMIT。硬内存、FD/子孙/文件网络完整沙箱、Linux及GUI failure71仍不claim。Web9059有效输入与同14fixed产品不变，沿C3d新字节first/cold继承，不做无变化Trunk/Chrome重跑。

当前仅本阶段源码/证据待Root复核提交，不把组件或正常业务运行扩写为全部M6/DE完成。见[C4证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-resource-policy-c4-2026-10-17/README.md)。


## 2026-10-17 M6D2 正式同步 Number 合同（Main 组件16与共享wasm检查通过）

在正式 C4 提交 c3f5876d 上仅接入 D2 的独立 cell.sync-number.v1、闭集SDK源语言、原包
证书/派生政策和 Core/Runtime 真同步接口；旧三 Task profile 与已接受 C3/C4 保留。
Main 实际 SDK4、IEEE1、宏1、certificate4、原meter5、VM直接同步求值1，共16/0/0，
每门 source/index/lock 保持；首-vv编译来源为09ff。静态包与cell_runtime的共享wasm32 lib
检查exit0，无EUI/App依赖或编译。

这是已批准的底层合同/组件阶段，没有新增Editor作者、Native/Web执行器或实例池；
不将共享wasm检查记成Chrome运行，也不把既有C3/C4 GUI改称新D2运行。同步作者与双端
实际运行由D3/E3接续；E1/E2及D4/D5/E4尚未提前接入。原证据与范围见
[D2精选组件记录](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-number-d2-2026-10-17/README.md)。


## 2026-10-17 M6E1 成本工具与实例资格库存（Main接入）

在D2正式提交057acbdc后仅加入原成本工具/三profile独立oracle与Web测量页，
Main三工具构建exit0。既有Native36calls/真实Chrome18rows与同包full-byte核对
保留原19ae release组件身份，不改挂Main或重测成本。四个最窄负向已实际闭合，
同源码原工具的oracle/module/package错误拒绝与真实1s监督超时/directchild wait
有原始记录，不声称新Main二进制或完整孙进程回收。

本版没有Editor产品行为变化，双端GUI沿原C4实证；不把成本工具等同生产池或App收益。
E2资格、D3/E3同步双端与后续D4/D5/E4尚未接入。范围与原件见
[E1成本组件证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-instance-cost-e1-2026-10-17/README.md)。


## 2026-10-17 M6E2 正式 Native 实例资格（Main 组件15通过）

在 E1 正式提交 bbf37707 后仅接入 D2 证书消费、共有调用身份/预算与 Native 默认 Fresh、
显式单槽复用。实际 Wasmtime sync_reuse 14 项、Engine feature 闭集1项均通过，共15/0/0；
共享 wasm32 lib 检查 exit0，逐门 source/index 保持，首-vv出处为 Main09ff。

本阶段只开放受限同步 Number 的 Native 后端资格；旧三 Task profile 不取得复用资格。
没有 Editor 产品变更，双端 GUI 沿原 C3/C4 证据；没有新增 Web 执行或成本收益结论，
D3/E3 双端同步与 D4/D5/E4 尚未接入。见[E2组件证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-native-instance-qualification-e2-2026-10-17/README.md)。


## M6D3 同步Number Function（r3必要流程完成，截止拒绝保留）

同步Number Function使用数据引脚，沿用原包/来源/授权和作者Command。r3同一次advance首次
真实factory/poll/sync admission锚定2ms且不续期，空队列不计时、8192不变，不预称D5同frame。
本次受影响17项为6+9+2，factory不重复计；数学4仅原r2纯函数继承，旧最小8也不叠加成新总数。

Native/Web实际3→7、4→9、Draft/同值、Undo/Redo、保存冷开和执行撤权必要流程已完成。
Native保原review未apply/一次事务及完整baseline，正常双Quit0；Web blur实际确认4一edit，
后续显式Esc取消、同值确认分别补验，不把切换当取消。手动Save检查点与作者Undo分清。
Web无机器完整Query/history/cursor，原Native机器证据不移用。

saved0首Run e14032fec76f得到charge检查点Deadline拒绝，唯一新Run555507b0bce1输出1/Stop；
同saved0两结果和原r2超时保留，不称每次Run成功或推测GC/调度因果。2ms/8192未调整、无硬实时保证。
旧r1产品/Native实际、Palette1/1/E0433及Save误序均保原来源。Root最终fmt/deps0；format初红漏
prepare_override_noop两次临时序列化登记，Root仅补registry count2后75families/78headers通过，
不改Rust/API或重建产品。用法见[同步Number](../../app/cell_editor/docs/sync-number-functions.md)，
范围和原件见[本阶段证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-number-d3-2026-10-17/README.md)。


## 2026-10-17 M6E3 Web同步实例池（组件与本阶段实际闭合）

在D3正式提交c83e2bc0后仅接E3八源码路径，与b47fb2f9新Web产品源逐路径相等，
保留数学/first-work修复与原registry，默认Fresh。早期Native12 rows、实际Chrome5与
三类篡改拒绝保留原组件来源；Debug并发时间不作release收益结论。Native有效cfg沿
D3r3产品身份。E3r3两次quiet实际Deadline拒绝已保留原始收据，不写成通过；
现接入Web-only一次性保守调用窗口，保持原2ms、Core deadline和Fresh。r4 clock3/0、新ChromePool5/0/0通过；
新Web先有一次同步browser trap Deadline拒绝，唯一同saved3独立Run输出7，Save冷开再Run7并Stop；
原红保留；原digest撤权后prepare拒绝，可见saved3/3nodes2wires及原包保持。
loaded a2349f44d66ca9f2模块与新产品/HTTP14匹配，Native沿D3r3原产品身份。Web未提供完整
authorQuery/history/cursor，不声称任意机器2ms必成功，也不宣称App复用收益。见
[E3本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-web-instance-pool-e3-2026-10-17/README.md)。


## 2026-10-17 M6D4 同步声明错误与显式捕获（必要功能验收闭合）

在E3正式522efcc6后接独立errors profile、冻结错误索引、显式Capture同步分支与原成功数据支配。
普通Propagate纯数据、首技术失败、完整source/grant/原预算保持，Business必退池，不含D5/E4。
Native r06首CODE/7/9及新进程冷CODE；Web r10三固定样本全保，3→7/4→9、连接Propagate拒绝、
恢复-3Save/冷开source/精确regrant与撤权拒绝已实际闭合。**Web冷首和保存冷开首Run均有软2ms系统Timeout，
后继有限独立Run CODE不改称冷首成功，无零超时/无条件冷可用保证；系统Timeout不可捕获为Business。**
Web无full作者Query/history/cursor；Native edited_runs也不扩成完整paired checkpoint或矩阵重跑。

原组件54、r5pre2/business5、opt3 exportpass/旧leasefail及修后exact1、r09独立2+5与r10独立3+1
保留原来源。Native预链接仍每call新Store/Instance；正式web-dev整体2+SDK/blueprint3保开发安全检查，
无权威Host imports最多1份一次性移取，GuestInstance/收费/原2ms仍invoke；不是预热或新复用模式。
旧Native/Web红、Audio INFO、QA37来源和ignored打包guard限制见
[D4最终精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-business-d4-2026-10-17/README.md)。未重新测成本、不称根治超时。


## M6D5 同步Function受控调试（Main接入与必要实际收口）

D4正式提交1ecf815b后只接D5七Rust文件，preimage准确，after分别等Nativeab9和Web9f2
对应代码；保D4prelink/profile/testlease/r10诊断/preparedbindings。原13项保r03 source，
新r06父2项单列、nested child不重复计；未重跑整套或伪Main新15项。
旧r03首次Deadline保留，唯一新DebugRun四步单Print7/ContinueStop/paused0/完整作者historycursor/
旧lease拒绝及cold普通7是其原实际范围；新r06只普通7/Stop/baseline，不换挂旧矩阵。
Webr10 served18210的本阶段必要实际已完成：规范高层4Step866353b602b4各步一次，
第四步后无active调用但Runtime仍Paused，手动Stop后展开Output可见同Run唯一7；
独立高层Continue Run880592f9a7bf从首暂停一次Continue得到7/Stop。Save/cold标准Open/重授
确切包后的首普通Run4e1e82971ee5输出7/Stop，最终可见input3/3nodes2wires/P5D9保持。
原普通首Deadline及唯一独立control7保留；旧CDP4step与来源unknown的3额外Run不当规范Continue，
不归因用户/产品/工具，也不宣高层未复现就根因已定。旧步进/Continue截图为空表面，
7只由原同RunOutput文字证明；新高层4步Stop后图才可见7。Web无数值clock/完整authorQuery/
history/cursor，不借Native补填；2ms/8192不变，无硬实时或全部Run成功保证。
用法见[同步调试](../../app/cell_editor/docs/sync-debug-budget.md)，
范围见[本阶段证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-debug-budget-d5-2026-10-17/README.md)。


## 2026-10-17 M6E4 App显式同步实例复用（必要实际与共享Console收口）

D5正式e562ff4c后接13个App Rust/Python路径，保D4预链接/lease/profile/Hostbindings/诊断与D5driver；
另接批准的App policy1file及Workbench UI3file。Main17code对最终Native2bad/Webc46各16全文件相等，
两例外分别是cfgwasm失败detail和cfgtest-only causal补充，不称全workspace或新Main二进制等价。
默认Fresh；显式资格单槽按完整Run/Owner/Instance/source/grant保留，原VM最终门、累计账本与退池保持。

Root已向用户明确平台政策：Native仍2ms，Web改4ms跨builtin/sync共享advance，8192/poll256/epoch/一次锚定
保持，不按call续期，非性能优化，无ABI/作品迁移。原Webr10两Fresh各六0+一typed Deadline、Qualified七0保历史；
D4/D5旧2ms结果不改绿。确定性双策略1/0、UI相关8/0及后继直接Bubble因果旧0/1→真重编新1/0分源，不叠总数。

Native旧274同binary7/0、新r06组件1/0、两模式同Run六Button七0及fullauthor/保存冷开各留原scope；
内部Fresh6/qualified1+5只引组件1。Webr11v1源3a9c首Freshf570/Qualified0c06各七0/Stop、无active作者页Output
选Copy稳定，Save/cold3747两0、精确重授与撤权拒绝完成。Webv2源c46仅UI补验：唯一mount4a4d输出0/Stop，
真实Move/press/release/SelectAllCopy仍Output，不重标或重跑v1后端。Nativev2唯一4356e406af99 mount0/Stop、无作者页Output真实点击/SelectAll/Copy持续稳定，OS原文匹配。
其9条含6AudioXrun INFO；旧65507 Quit超时unknown未重发/kill/删lock，不称无诊断或crash。

共享Console修复使Activity变化才覆盖panel，记忆前先传播未处理选择，保Project重选/toggle/初始化。
原UI红3387/3389是初始fixture；真正旧生产3411背景Move/Bubble因果红另列，0.66s旧artifact复测不算通过。
当前Button Web源61，NativeR6快照63排两lease后61/61同；37仅最初无Button导出。mount变量default0连线优先override3，
P8D17clean、SavedHeadg8保持。Web无fullquery/history/cursor/机器Instance，GUI七0不推内部池计数。
原坐标miss/首3误期/遗漏grantFailed不重放/43s发现延迟及AudioXrun各保原件，不称crash或Bridge缺功能。
不保证零超时、硬实时、无条件冷可用或性能收益。见[App用法](../../app/cell_editor/docs/sync-instance-reuse.md)和
[E4最终证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-reuse-e4-2026-10-17/README.md)。

## 2026-10-18 M6E5a 合并产品作用域验收（实际验收完成）

合并基线 `15e7ad2cd666d35cd9ed36d51cf90c974a803bdb` 已包含 D4/D5/E4；本版只补当前组合入口的
Native/Web 修后各最小 mount0/Stop、项目 A→B 未授权拒绝/精确授权、保存冷开/重授与 Output 选择/复制。
原合并 A 按钮结果保留原源；原 E4 撤权实际与受控回归仅按原来源引用，不额外重跑。合并说明中的 105 项 Rust、
15 项打包测试、Native 测试构建和 wasm32 检查沿原报告引用，本轮未重跑。
后端/factory/预算源码相对 E4 不变，应用打开/生命周期与 UI 组合路径有合并增量，不能把旧产品窗口
结果直接改挂到该合并产品。

已有 E2/E3 取消/接纳、完整身份和来源回归以及 E4 实际实例退池回归继续保留准确来源；
本版不靠新增镜像测试增加计数。Web 同步调用无法处理新的 UI 输入，调用间 Stop 不当调用中抢占。
本版修补已发布干净初始正文 savedNone 的预检、Native原Open在只读Busy后的回执续接、
已知Recent reader准入及Output的正式Clipboard请求。最终busy14、recent2、retained1、Copy1共18项
相关绿各保原source/binary，旧13不重复计入；真因果红与准备失败分列。
Native旧final完成A→B deny/grant及OS Copy，后继Native-only ColdFix仅复验同B：first27527正常Quit0→
cold27910，同Codex user-data/qualified；首Run607d与cold5c20各0/Stop，Save P4/D10 clean、
完整Query等保存基线，OS Copy295B相同。两次初wait退役窗口错误保留，后继同原Open ID已completed/
pendingfalse，未重发Open，不宣首次wait无错误。Webr02完成A→B deny/grant、Save无更改及cold重授0；
r03仅补必要mount0/Stop和Copy，Root OS回读295B匹配新a15f，TabClipboard空不当产品失败。
七Rust格式及格式基线由Root实际通过，文档/差异结果随本版证据记录；见[E5a最终证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-merged-scope-e5a-2026-10-18/README.md)。
E5b 的真实性能比较另版推进，不因本版功能验收关闭整个 M6 或宣称复用收益。


## 2026-10-18 M6E5b App同包成本与Fresh回退判定

E5a已单独提交`5693864bf54d230b2f78fee4b93cdc82a0e58b93`。本版仅测试/工具与文档，不改生产遥测、
公开GUI、预算、作者格式或默认开关。Native沿原正式Project/Run/AppHost/VM；Web以同一正式保存37文件
副本的只读ProjectCore适配走原准备与AppHost/VM，每样本独立RAF/driver epoch。不是物理GUI帧成本。
Native2ms/Web4ms、8192/poll256、一次锚定和同epoch不续期保留，完整原包/source/独立IEEE754 oracle、
逐调用收费及累计ledger均通过严格pair。每模式warmup1+正式5；Fresh创建6/丢弃6，Qualified创建1/复用5。

| 本轮观察（ms） | Fresh p50 | Qualified p50 | Fresh p95/max | Qualified p95/max |
| --- | ---: | ---: | ---: | ---: |
| Native backend total | .021542 | .006917 | .054042 | .014458 |
| Native VM advance | .153042 | .144666 | .191917 | .276459 |
| Web backend total | .065 | .025 | .2 | .025 |
| Web VM advance | .25 | .205 | .61 | .27 |

Native复用VM尾部更差；五样本、Debug/web-dev与不同平台时钟不构成Release或稳定全产品收益。
保持Fresh默认、Qualified显式，不算跨平台倍率。原NativeABB/Webr02样本不改挂后继E5a项目预检、
lifecycle receipt、Recent准入与UI Copy修补；这些不在原cost tick/只读Web准备路径。

新Native实际1/0、Chrome r02实际1/0/0/6filtered、两端各十二行和最终pair均通过。原Web首编
519.77秒/101及最窄test-only修复保留；原1.19GB Host LoadingWasm 396.95秒超时/零realm报告，
不是guest4ms拒绝，不推断绝无guest指令。经完整section/header/payload SHA证明，仅移除六个Host
DWARF custom派生92,229,829B后，独立ChromeDriver155/profile单轮成功；不是guest性能优化。
原typed-ID与HeadlessChrome UA工具拒绝也保留，原报告不修改。最终八组Python工具门不叠历史轮；
导出器五合成控制与正式37文件导出分列。Root最终四test-only Rustfmt与格式基线76/79已0，
仅最终文档/差异门按本次提交前收据记录，不重跑构建、成本或窗口。

精确源码/产品/原失败和31份精选原件见[E5b证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-cost-e5b-2026-10-18/README.md)，
测量口径见[App成本](../../app/cell_editor/docs/sync-instance-cost.md)。批准范围的受限完成与未测限制见
[M6矩阵](blueprint-function-library-m6-plan.md#2026-10-18-批准范围收口矩阵)，不扩大任意Host/类型/旧ABI池或完整OS沙箱。
