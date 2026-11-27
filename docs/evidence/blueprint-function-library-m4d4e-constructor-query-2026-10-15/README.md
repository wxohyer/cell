# M4D4E UI公开构造合同：完整有界Query与消费者拒绝门

2026-10-15，源码及收证基线 `9dbdc9d584386bd74830e20d977b963b2058289a`。仅本目录为本轮新增证据，
不改源码、Cargo、UI，不提交。状态见[receipt](receipt.json)，五文件快照见
[source SHA](source-sha256.json)，原件/副本哈希见[manifest](manifest.json)。
所有证据来自授权共享工作树和共享target，不是独立干净阶段构建。

## 实际阻断与正式准备的边界

修复前Root授权的Native唯一ProjectSession已正式创建并保存child/parent QA UI。
[原准备manifest](formal-preparation/preparation-manifest.json)记录project
`project:01a13d71-20f4-7551-a426-a76339b9d179`；child为
`asset:01a13d80-335c-7851-b5bb-d7a1cbc4b381`，parent为
`asset:01a13d83-b428-7721-82b1-d5016fdf9ea6`。准备使用实际9155…库包来源和真实
LibraryImport，创建Settings/Samples变量及公开Property，再建立PublicCtorInstance。
未直接写作者文件；正式命令准备及Save不冒称GUI作者交互或guest运行。

[沿表单同入口的原始scoped Query](formal-preparation/42-parent-exact-form-contract-wait.reply.json)
返回project revision11/document revision1、一个实际节点、`next_cursor=null`，
`ui.resource_contract`却为`ui.omitted=true, ui.bytes=62679`。精确大小62679字节
（约61.2KiB），超过当时16KiB展示摘要门。这不是“没有公开属性”，也不是分页丢项。
请求和pending响应一并保留，成功观测以wait返回的真实result为准。

准备过程中真实拒绝未删去：

- [Prepare review失败](formal-preparation/09-child-ensure-review-wait.reply.json)：
  `revision_conflict`，`request differs from its original published lease`。
- [Apply失败](formal-preparation/23-settings-variable-apply.reply.json)：
  `revision_conflict`，`original author lease changed`。
- [Samples review busy](formal-preparation/27-samples-review-wait.reply.json)：
  保留实际错误原件，不以拒绝充当成功Apply。

后续准备按确定失败后的新查询/新request进行，没有将Unknown写重放。具体过程与
未执行的GUI配方见[原配方](ui-constructor-gui-recipe.md)，不能把配方步骤当成实测。
[独立复核](independent-verification.json)检查准备manifest列出的全部原件SHA，
并从原Query提取上述事实；没有根据准备manifest的摘要值代替读取原reply。

## 最窄source map

| 正式文件 | 行为与权威入口 |
| --- | --- |
| [UI Project Adapter](../../../editor/ui/src/project_adapter.rs) | `bound_ui_query_projections` 对`ui.resource_contract`/`ui.constructor_exports`保留完整操作合同；serialized SemanticValue超过现有`cell_project::DOMAIN_QUERY_MAX_BYTES`显式BudgetExceeded。 |
| `editor/ui/tests/constructor_contract_query.rs`（历史基线 `cce021c8`，当前已删除） | 真实MemoryStorage ProjectSession、正式UiProjectAdapter/内容Command保存child、resource_instance_create建立parent；actual public signature及完整LibraryType来源进入同scope/limit1 Query与constructor setter。 |
| [UI README](../../../editor/ui/README.md) | 说明操作合同预算与展示摘要的边界。 |
| [App消费者](../../../app/cell_editor/src/ui/ui_resource_author.rs) | `resource_contract`严格读version1三字段schema_version/constructor_exports/public_slots；`consume_ui_resource_read`继续复核project/asset/revision/node/分页身份，成功后才install并标verified。 |
| [App focused回归](../../../app/cell_editor/src/ui/ui_constructor_contract_tests.rs) | 复用actual UI adapter signature与SlotTypes/SlotInspector，验证复合Draft/取消零请求、确认一个候选请求；另测omitted/缺字段/畸形/超预算不可当空exports。 |

完整合同改为服从已有2MiB领域Query预算；整份响应仍算schema/node开销、分页及总预算，
没有新建更大的传输口。`behavior.attachment_record`、`ui.attachment`、
`ui.resource_instance`三类展示正文仍采用16KiB摘要。UI预算回归同时验证64KiB合同
完整保留和超过2MiB显式拒绝，不以截断“成功”消去公开接口。

App仍保留query_json的深度/节点/文本限制及exports/slots各1024项上限。实际引用实例
缺合同也拒绝；本地builtin无引用合同可合法无exports。错误路径清verified、exports、
properties，并替换为可见错误Label，不能伪装成已验证的空构造表单。

fixture含冻结9155库原始声明，按实际owning import限定复合默认，使用现成类型与
constructor DTO。测试中声明没有package_source、guest安装或执行grant，不证明VM
已读取constructor值；真实准备资产的来源回执与测试fixture分开记录。

## 已完成的测试、文档门与产品重建

| 门 | 实际结果 | 原件副本 |
| --- | --- | --- |
| UI Native既有compound5+forwarded1+新增Query1 | 7通过，0失败/ignored | [日志](constructor-contract-ui-native-final.log.txt) |
| UI Native预算/旧摘要门 | 1通过，0失败/ignored，90 filtered | [日志](constructor-contract-budget-native.log.txt) |
| 同7项实际headless Chrome | 7通过，0失败/ignored | [日志](constructor-contract-ui-chrome-final.log.txt) |
| 预算门实际headless Chrome | 1通过，0失败/ignored | [日志](constructor-contract-budget-actual-chrome.log.txt) |
| App ui_resource_author focused Native | 5通过，0失败/ignored，1204 filtered，12.88s | [日志](constructor-contract-app-native-final.log.txt) |
| 实现阶段check_docs | 694份Markdown通过 | [日志](check-docs-final.log.txt) |
| Native新包构建及签名 | exit0，编译18.14s | [日志](native-package-constructor-fixed.log.txt) |
| Web新包构建 | exit0，编译54.76s | [日志](web-build-constructor-fixed.log.txt) |

Native共8、实际Chrome共8；UI7的三组分别5/1/1，不重复叠加首轮单Query通过。
App5含新增消费者/SlotInspector2、原metadata/geometry2、原真实App/EUI+Project
Command资源表单1；原表单测试覆盖公开Number与事务历史，不能扩大为本次真实
复合产品窗口已完成。自动化候选请求、正式setter/history与实际GUI是不同门。

原实现报告和准确命令保留于[validation](ui-constructor-contract-validation.md)及
[原manifest](ui-constructor-contract-validation-manifest.json)。其中“尚未重建bundle”
是实现代理交回时状态；Root随后[重建命令](constructor-rebuild-commands.json)两项
exit0已补入。旧产品`native-app-query-fixed`/`web-dist-query-fixed`仍在本机保留，
不拿旧进程或旧发行目录的结果代替本次新产品GUI。

## 首次失败保留

[首个Query fixture编译](constructor-contract-query-native-first.log.txt)因parameter/port
类型不符及Named tuple写法E0308/E0769失败；[修正后单Query](constructor-contract-query-native-second.log.txt)
通过，最终仍重跑全部相关UI门。[App首轮](constructor-contract-app-first.log.txt)为
未直接依赖blueprint_definition的import错误，改用现有正式reexport。
[错误filter那轮](constructor-contract-app-second.log.txt)实际为0 tests/1209 filtered，
不计通过；最终正确filter才执行5项。

[早期budget wasm日志](constructor-contract-budget-chrome.log.txt)只有wasm执行，
缺实际浏览器配置，不计Chrome；最终日志明确`Running headless tests in Chrome`。
编译警告与Chrome初始化提示保留，没有为了清warning修改其它owner源码。

## Root复核与未完成范围

五项文件路径、大小和SHA全部与实现代理manifest一致，原manifest七项最终日志亦
全部匹配；源码聚合SHA按source-sha256中规则计算。此读取验证不能倒推整个共享
工作树所有历史编译输入已冻结。收证者未运行Cargo/check_docs、GUI或作者Command。

Root正在新包继续真实UI constructor Settings/Samples GUI表单、Draft取消/确认、
保存及冷重开验收；本目录没有新增截图或运行输出，不提前记为通过。
App全量`m5/full-app/constructor-final.log`仍作为进行中的独立门，收证时没有最终
结果，不复制活动日志为最终报告，不宣称全量App或M4D/M5整体完成。Root source
review、最终commit和提交后SHA核对仍待收尾。

## 实际Native GUI后续（D4F）

[真实构造表单GUI证据](../blueprint-function-library-m4d4f-constructor-gui-2026-10-15/README.md)
现已补Native Settings取消、五叶确认、Undo/Redo、Samples追加及实际UI实例就绪；
正式Query摘要与保存镜像的证明范围分别写清。Native UI冷重开完整receipt/保存字节、字段恢复与新进程复跑证据也已补齐；第二轮
全量App仍待Root最终结果，不以原fixture自动化扩大这些门。

## 提交证据空白门

八份日志副本仅移除文件末尾多余空白行；原始运行日志完整保留在manifest列出的生成物路径。
manifest分别保留原件与规范副本摘要，未改诊断、计数或任何正文行。此规范不改变源码和执行结果。
