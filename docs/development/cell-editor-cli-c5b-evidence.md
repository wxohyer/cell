# Cell Editor CLI C5b 项目生命周期与资源交换记录

## 隔离、范围与当前状态

2026-10-20，本阶段实现先在 `/Volumes/App/codex/Cell-editor-cli/c5b/source` 隔离，起点为私有
snapshot `d5bfaec1c433ae32efe3418ef003ef9d88a49d83`。隔离清单在
`/Volumes/App/codex/Cell-editor-cli/c5b/isolation-manifest.json`，预检 API 映射在
`/Volumes/App/codex/Cell-editor-cli/c5b-preflight/api-map.txt`。私有 snapshot 链只用于隔离，
不能当作C4c/C5a/C5b验收提交。本次正式Main以E355为父逐批整合，Root已核2504编译index
与新候选零差；代码与本轮验收记录纳入同一个独立提交，不整快照覆盖前序收口。

**C5b本轮macOS有界验收已完成**：原自动增量197/193+2ignored、Native九组、1065检查/
14 canaries与GUI三类导入保存冷开均有证据；Busy修后两来源完整交付、原GUI71606正常
Quit0、82项目文件完整字节镜像与formalCold补后态经Root独立确认。旧export/status
FailedBusy与未取得live-after full status的限制保留；代码与本轮验收记录纳入同一个独立提交。

C4c已由Root提交 `f75fe4baf4734e23ed059bc7c8683f1b26e5ac1b`，C5a已提交
`e3556a20f8b435a62961a9ff79493e2da8188ff2`，不再把它们标为当前锁屏待验；历史日志/初轮
隔离文案保留当时状态，不回填为当时通过。前序验收不自动成为C5b证据，C5c/C6/C7各自
范围和门禁另行推进，不由本页宣布完成。

本阶段接入同 Provider 生命周期创建、原 GUI ProjectIntent attach、固定绑定 headless open，
以及 glTF、`.cellfn`、`.cellpack` 的正式准备/审阅/确认/取消和资源交换导出。作品权威仍在
ProjectSession；不把 `.cellpack` 资源交换称为 `.cellapp` 发行构建或函数执行授权。
生成物、日志、QA 项目、包及候选统一位于 `/Volumes/App/codex/Cell-editor-cli/c5b/`，
正式文档留在隔离仓库中。[阶段计划](cell-editor-cli-plan.md#7-c5资源操作运行包与配方)
与[输入、Command 和作品权威契约](../architecture/editor-interaction-command-contract.md)
继续约束本阶段。

## 初轮源码源检（后续验收与限制见末节）

本表只登记可在当前源中找到的入口；模块引用、接口存在或代码审阅不表示编译/行为通过。
CLI 的实际命名、输入与两个可信本地例外已源检，见
[CLI C5b](../../app/cell_editor_cli/README.md#项目生命周期与资源交换c5b-本轮macos验收完成)；
预检提案未落地的内容不写成当前能力。

| 所有者 | 当前实际源码 | 需继续核对的边界 |
| --- | --- | --- |
| 产品生命周期 | `project_lifecycle_service::execute_create` 调原 `ProjectLifecycleCommands::trusted_local(...).execute`；`initialize_new_editor_project` 仅配置共享 Adapter 并检查 schema1/空 Catalog | 保留原 command ID 和 Created/CreatedNeedsOpen/Rejected/Unknown；创建已发布后的装配失败不能改称未创建或自动重试 |
| 单次 create | `project_lifecycle_service::create_closed` 投影终态、closed_terminal/retry_safe:false | 不发布假 live endpoint；create 后 serve/open 是另一个显式动作，未确定创建须保留原结果 |
| GUI 生命周期 | Controller 原 lifecycle 委托共享 create/初始化；原 `ProjectIntent`/sequence/generation 保留 | 只有原请求对应的新 session/目标项目可完成原 operation；不转移其它旧 payload |
| glTF prepare | `start_import_with_source` 接原 Checked SourceLease；完成使用 `PreparedPlan::Import {expected_edit:原cursor}` | 同一次正式 converter/密封候选身份；准备不改作者状态，显式 Apply 一次会话事务，不在完成时捕获新 cursor |
| `.cellfn` prepare | `start_function_import_with_source` 继续原 reader/原 ImportRun cleanup 与 SourceLease | 导入不授予执行权限；原函数运行批准回调不随 CLI 自动开放 |
| `.cellpack` 原引擎 | 原 Request 的 ResourcePackagePrepare/Cancel/Export、`resource_package_engine` 与 ResourcePackage(ImportRun) cleanup；原 service retained prepare/export | Core 密封候选、原 SourceLease/Apply/完整 review；失败保留清理未确定的原 Run；不调立即 published wrapper 绕过作者确认 |
| Settings 读取 | 原 Request 增加 ProjectSettings；`strict_settings_query` map-only 读取恰好 project/expected_revision；engine 调正式 `query_project_settings` 并核同 Project/PR | 返回正式 SettingsView/manifest_hash 和原 whole context；只读，不准备或应用作者命令；独立 saved 投影不可冒充 Current Settings |
| Headless 能力 | 原 supported_operation 已登记 imports/catalog/package/settings 操作 | Host 固定原 project/session，不放行 ProjectIntent rebind；独立 open 只作原前台 serve --write 别名 |

`.cellfn` 原 FD reader 仍按逐级 openat/O_NOFOLLOW/O_NONBLOCK 核正规文件及长度，保留
16 MiB wrapper；新增资源包 reader 可委托同一私有 bounded backend，不能把函数包上限
放大。资源包服从 Core 原预算和 Host 原总暂存预算，不在 CLI 读取作者正文/写项目目录。
新 `resource_exchange_service::ResourcePackageSource` 以 string-only Visitor 只解 author/saved，
`resource_exchange_delivery::NativeOutput` object-only 解 path/overwrite 且只允许 `.cellpack`。
原 `.cellapp` wrapper 保持；二者委托私有 `native_file_delivery` 的同一 stage/install 机械层，
DeliveryError/Check/Receipt/StagedFile 由真实定义 reexport，不扩大任何 public 扩展名。
service 的 scalar ResourceExchangeReport 保留 Project/PR/source/asset_count/bytes/sha256/
creates_execution_approval:false，phase reply 分开 export/delivery，失败保留原已完成导出证明。
上述源码初冻时尚未编译/运行；其后自动、候选、Native与GUI窗口见下文，不能把初冻源审查本身当验收。

## 批准后必须保持的合同

- prepare 使用原 Session、generation、Project/PR 与 author cursor；候选身份和完整 Diff 来自同一次原密封计划。确认消费一次原 opaque plan，Accepted 不代表 Saved；失败不能丢弃已接受 suffix。
- cancel、TTL、close 复用原 staging cleanup/reservation。Applying/Unknown 不自动取消、重 prepare 或释放占位；ACK 只退休允许的终态回执，不是清理或重放授权。
- import 未知结果要查询原 Core 完整 edit_receipts/原 command 事实。Published Head 或旧 outcome ticket 不能重建完整 Accepted/Diff，确证未接受前不能把未知当作可取消。
- 资源包导出的 evidence 必须由 Core 同一次 actual closure 产生，私有非 wire、不持正文或 grant。不能从 CLI 重 freeze、重解析包或重新遍历最新目录伪造原来源。
- 原 Saved 资源包合同保持：正文取确切保存版本，但 selection/path/name/tags 来自同次当前 Catalog；这与 C5a 保存 main 的历史 metadata 根不同，不能混称 Saved metadata 快照。
- Native `.cellapp` 和 `.cellpack` 各自保持严格 wrapper，私有文件交付后端可共用；no-clobber/显式 overwrite、原来源安全点、Busy 保原 candidate、原 build/delivery 阶段事实不变。大包字节不传 JSON。
- local project create 走同一 Provider 原 lifecycle command；GUI attach 走原 ProjectIntent；headless binding 不重绑，不引入第二 writer 或隐式接管。

## 本阶段新增窄口的准确含义

Core `ResourcePackageExport.source` 来自同一次 actual export closure，绑定原 opaque
Session/Head/PR/cursor、当前资产 metadata、正文 hash/len 与最小精确 version/blob 库存，
没有 Serialize/decoder/body/grant。`verify_fresh` 沿原授权读取器复核原 Head 与内容，
物理 CAS 按 (hash,len) 去重；每资产/每 pin/每 role 的 metadata 与当前 ACL 仍逐项验证，
读后再核。最终 `verify_current` 非阻塞核原来源/当前权限，不再 export 或 expand 新闭包。
Project/实际资产验权预算为 (actual assets+1)×rules ≤4M 与编码策略4MiB；旧 CurrentAuthor
运行路径不改。

`prepared_session_edit_outcome(ticket, expected_edit)` 将原 edit_receipts 与 exact opaque
preparation 关联，返回原完整 ProjectSessionEditResult；无匹配/外来/过期的 None 仍未知，
不是 NotApplied。读回前核当前 project.view 和受影响/引用目标 asset.view。Consumed import
不再通过磁盘 Head 不变而退休。原 forward Diff 在导入接受前，以既有 bounded_json
检查 ≤8MiB−64KiB；失败不安装作者状态/消费 seal，也不截断成功回执。retained prepare
错误只把清理未确定的实际 Run 交回原 Host，legacy facade 与新口共用同一主体。

本阶段关闭/切换进一步区分已知清理与未知结果。只有本次 exact、已授权的显式 close
确实为原 Prepared import 排了清理时，原 operation 终态为 Completed，内层 result 明确
`status:failed, close_accepted:false, cleanup_queued:true`，diagnostics.code=busy，保完整原
context/retry_safe:false，CLI 退出1。此时没有调用 close Host callback、没有进入关闭，也
不是 Unknown；待原 cleanup 排空后，客户端须用保留的原 context **显式再发一次 close**，
不刷新 cursor 或由 CLI 自动重放。普通作者工作仍 active 的 Busy/Pending 继续退出7；
可信 GUI/signal pause 可自动排原未消费准备并 drain，不能因此自动解决 Unknown。

GUI ProjectIntent 在原请求授权之后、Provider/Host callback 之前检查未解决 import/
publication：Unknown 拒绝切换并保原来源；Known Prepared 先排原 cleanup、返回 Busy，
Provider callback 未调用。清理完成后必须另一次明确生命周期请求，不用换绑、ACK 或磁盘
Head 不变消除原未知状态。这里没有新 schema/family/free serde 调用或第二清理账本。

原 ImportLease 现在另保 `failed_preparation` 与 `apply_operation` 两项非 wire metadata，
不另建账本。failed_preparation 只在 prepare 返回其原 cleanup ownership、且从未暴露
Apply handle 时设置；同 run 清理确证成功后，才允许把原父 prepare 的同一 operation
由 Failed/unknown 改为 Completed result：status=failed、
phase=preparation_failed_cleanup_confirmed、完整 original_error、cleanup_confirmed=true、
完整原 context、diagnostic preparation_failed、retry_safe:false。它可显式 ACK 回收，
不提供 Diff、不假称 Accepted/Applied，也不授权重新 prepare 或自动 apply。

显式 cleanup 子 attempt 若失败，自己的原 operation 为 Completed result：status=failed、
phase=cleanup_failed、完整 original_error、reservation_retained=true、diagnostic
cleanup_failed、retry_safe:false（CLI1）。该 attempt 可 ACK，但父 lease 仍 CleanupFailed，
占位/Session/来源保留并阻止 close；只有对同 run 的显式 cleanup 重试成功才能解除父。
这是已知“清理未确证”的阶段结果，不把原错误 code/message/operation 改写成不确定成功。
Unknown Apply 从不走上述 prepare-failure 分支，不能 cleanup/ACK；apply_operation 独立
保 exact 原 operation，使 Applying 转 Unknown 后仍可由原 Core 完整 Accepted receipt
reconcile，仅退休匹配的那个 lease并消费一次，不自动重放 Apply。

local create 返回原 command ID/closed_terminal/retry_safe:false；CreatedNeedsOpen 明确
error.code=created_needs_open、Unknown 为 unknown，两者额外保 provider_error_code，不能
把已经创建或未确定结果变为可重试失败。GUI 仍通过原 ProjectIntent sequence/generation
attach；headless 固定 binding，独立 open --write 仅为原 serve 别名。GUI lifecycle 在 batch
必须末步，不能让新 binding 继承旧步骤的回执/作者来源。

local package export 是新批准的可信 CurrentSaved 窄例外：同 ReadOnly Provider 一次捕获，
同产品 helper，仅收 strict selection-only JSON，默认 Saved、显式 author Unsupported5；
拒历史 context/PR/source/output/method 与 wait 控制。它允许 file/stdin selection，区别于
C5a local publish 不收 JSON；没有 Native CurrentSaved wire，也不让 raw/batch 降级过去。
Settings query 是正式 author read/manifest_hash/whole context；本地 saved 明确 Unsupported5。

同一原 `ProjectCommand::UpdateProjectSettings` 现经 command.prepare.settings 准入到原
Checked prepare/opaque review/Apply，GUI/MCP/Native/Headless 共用该 Command 字段 decoder。
调用方须保留 SettingsView 原 manifest_hash 作 expected_manifest，并保原 context/PR；
不能自动重读 hash/context 修复旧来源。settings 只接完整 name/author/description/version/
icon/main 六字段 map，main 必须出现且可 null；遗漏不是清空 main。确认一次作者事务，
Undo/Redo 沿原历史，Accepted 与后续显式 SaveSettings 发布分离。

实际 custom codec 为 `project/src/command.rs::deserialize_whole_project_settings`，只挂在
这个 Command 的 settings 字段，使用 deserialize_map(WholeSettings)/visit_map，保
required/duplicate/unknown/sequence 拒绝，不经 Value。原 db::ProjectSettings 的 Serialize
顺序/值、DB/Manifest defaults 均不改，无新 Request/header/family 或 free serde_json。
共享 nested Command 的原 cell.remote family 也登记该 decoder，但 Remote 原拒绝/权限门
不随登记扩大。

## 格式、依赖与序列化调查

C5a registry `2adb1da31d02aa482b5e3fe81c5ac0e0da9526bcf79a2641c59a38271e9f813e`
只作为本阶段起点保留，不是 C5b 候选编译输入。原 `.cellpack` family 由
`project/src/resource_package.rs` 拥有，原 Request/Reply family 与版本保持归属；新 nested
source/output/phase DTO 若无独立文件身份，不单建 family。实际 free serde/手写 Deserialize 入口已按初冻源精确登记，无 scanner 豁免；
纯 Rust closure evidence 不新增 wire family。精确 free serde 变化为：

| 入口 | 精确调用与范围 |
| --- | --- |
| `automation/engine.rs::run` | to_value 3→4，新增正式 SettingsView 投影 |
| `automation/import_protocol.rs::tool_request` | from_value 2→3，原 typed Request/执行 Intent 与新增原 AuthorContext；移除旧 strict_destination 的 Value/from_value 审计，实际改手写 visitor |
| `automation/resource_package_engine.rs::complete_resource_package_import` | from_slice 1，读取原有界完整 review，不是新包 decoder |
| 同文件 `finish_resource_exchange` | to_value 1，仅最终来源检查后的原 context |
| CLI `lib.rs::decode_local_selection` | from_value 1 + to_value 1，selection-only typed roundtrip 拒未知键，不持作者 bytes |
| CLI `local.rs::execute` | to_value 3→4，正式 author SettingsView，saved 明确 Unsupported |

手动 codec-entrypoint 还精确记录 Settings query map-only、StrictEntry exact 两字段 map、
strict_selection 非空且至多2048项 sequence、strict_destination 拒 asset、source string-only
与 `.cellpack` output map-only，均保 duplicate/unknown/missing 拒绝。全局 Core
ProjectEntryRef codec 不改，Native 与 CLI 同原协议。生命周期和阶段 json! 投影经单独
entrypoint 源检，不伪造 scanner 可见的 free serde 行。

跨 crate 继续复用已有 Editor/Project/Publish/Storage 入口；只有实际增加依赖或改变边界时
才更新机器政策、理由与图，不能以架构提案冒充新 manifest 边。Settings command 新放行前的 registry 为
`efe15f40048498022f60fa52acf689f41eb05bbe44d5c4bfdb7f4dde92f4b475`；原 Native codec6
测试窗口与 `logs/check-format-registry-first.log` / `logs/check-format-registry-final-freeze.log`
保留其实际历史身份，不能回填为新增 Settings decoder 已覆盖。

新增字段 decoder source 审计后，本阶段正式候选的最终 registry 冻结为
`7dc29cc0c166445736ad3d7bb4d70a913b487a56f16bdf7daee481310756b2fb`，
`logs/check-format-settings-freeze.log` PASS **86 格式族/89 headers**。已通知主代理/唯一
验证路径，正式 CLI/Cell/GUI 候选须编译这一输入；后续候选实际source identity另列于本页，不改写这次冻结时的状态。
最早 `logs/check-format-docs-initial.log` 的未登记 Settings to_value 与后续 prefreeze 精确
缺漏日志保留，不被改写为当时已通过；源码未因此加 scanner 豁免。

## 本阶段门禁与证据

| 门禁 | 当前状态 | 所需证据 |
| --- | --- | --- |
| strict named/raw/batch/Native codec | 定向自动通过；CLI113、Native边界6、Settings2/schema4等按原日志分层 | 增量197/193汇总不是单个最终binary全组重跑 |
| Provider create/open 与 GUI attach | Native lifecycle组通过；GUI原菜单导入在同原项目进行 | 固定绑定、writer拒绝、原sequence/generation；菜单没有Native operation receipt时不伪造 |
| glTF/`.cellfn`/`.cellpack` prepare/apply/cancel | Native九组与GUI三类确认已有实际证据 | 完整Diff/UndoRedo/保存冷开按Native原Accepted保留；GUIdirty seq1/2/3与读取/包证明分层 |
| 资源包 export/evidence/交付 | Native Author/Saved/V4及1065检查通过；两个旧GUI FailedBusy保留；新candidate两来源已delivered，后态补验待 | 原attempt/ACK/未重放保留，不以其它成功包替换原失败 |
| Settings只读与来源 | 正式Settings/manifest_hash/原Command闭环已有Native证据 | 保原hash/context，不自动刷新；saved明确不支持 |
| Native实际、Undo/Redo/Save/冷开 | 九组有界范围通过；21个formal Host原Popen wait0，含baseline/cold，不重复计数 | 2614 JSONL=1182初始+432budget+660icons+340busy；旧2274/1614窗口保留，不重复累加 |
| GUI/CUA/保存冷开 | 三类菜单导入/保存、旧GUI两窗口及最新71606 Quit0，82项目文件镜像/正式cold81504 Close0已核 | 12 Catalog资产、Settings exact、10支持领域完整query、2 import-record Unsupported5；无假全领域/渲染/运行授权证明 |
| Native/共享wasm/自动 | 原自动增量窗口及后续Nativebuild/wasm有日志 | 197成功/193不同名+2ignored；budget修后exact1+1+3另列，不盲加unique |
| docs/format/deps/fmt/diff | 历史静态窗口保留；本轮仅Markdown docs/diff收口 | 当前registry为8376，旧7dc29窗口保留；本轮Docs不改Rust/Cargo/Python/registry，不运行Cargo |
| 完成/提交 | 本轮macOS有界验收完成；代码与本轮验收记录纳入同一个独立提交 | 71606正常Quit0/82项目文件镜像/cold81504关闭0与完整查询后态经Root核；无live-after状态相等假证 |

当前源码接线静态检查日志为 `logs/check-docs-source-freeze.log`、
`logs/check-format-source-freeze.log`、`logs/check-dependencies-source-freeze.log`、
`logs/check-diff-source-freeze.log`，分别通过 docs824、format86/89、依赖机器图/理由与 diff。
Core owner 已只读复核 Project README/资源包段落；该 source review 不代替实际运行门禁。

Host 最后两处 known-cleanup close/Provider-switch 硬化后，窄检查日志为
`logs/check-format-close-hardening.log`、`logs/check-docs-close-hardening.log`、
`logs/check-diff-close-hardening.log`；只校验当前登记与文档，行为执行仍待唯一验证路径。

## 当前执行事实与尚未通过的门禁

`logs/test-cli-final.log` 实际 **113 passed、0 failed**：37 lib + 11 batch + 8 exchange +
19 process + 5 publication + 33 receipt。初步接口冻结时的 111/预期计数不替代该执行结果；
普通 Busy7 与已知 close-cleanup phase1 有独立分类回归，CLI 没有自动 close/replay。

Editor `logs/test-editor-import-engine-final.log` 原批次是 **8 passed、1 failed**，失败为
`original_unknown_import_reconciliation_reads_full_core_receipt_without_replaying_apply`。
实际原因是 Applying(original operation) 转 unit Unknown 后丢掉关联；修复在同一 lease
保留 apply_operation，不能删断言或将原批次写作通过。后续 `test-editor-original-unknown-fixed.log` exact1与
`test-editor-import-engine-fixed.log` 9/0已通过，保留该原批8/1与产品缺陷，不把旧批改成全绿。
实际Native/GUI/候选identity按下列后续窗口登记，不由该回归单独推导。

导出 frontier 最后收紧已实际验证：所有 initial selection、当前/历史引用与 companions
共用原 unique ExportFrontier；seen 含已排队和已处理，最多2048个资产，第2049个唯一ID
入队前 BudgetExceeded。重复 Root、重叠 Folder/Asset 不重复排队，相同 selection 不重复
扫描，展开保 caller 取消 checkpoint，正文/pin/metadata/ACL/codec 不改。
`logs/test-project-export-frontier.log` **2 passed**、
`logs/test-project-export-integrations-frontier.log` **15 passed**；旧 Core7+15 的历史 SHA
不冒充该修后源结果，owner 源检见 export-frontier-implementation-review.json。

Settings 新字段 codec `logs/test-project-settings-strict-codec.log` **1 passed**，测试包含
raw duplicate/null-main、原 Serialize 与 DB defaults 不变；Host 原回路
`logs/test-editor-native-settings-final.log` **2 passed**。source 冻结清单见
host-settings-freeze.json，codec owner 只读复核见 settings-command-codec-review.json。
这些是定向自动/Native codec 回归，不是新 candidate 的实际 CLI 项目操作或 GUI/CUA；
其它 Editor/schema/Blueprint 验证按实际日志另行汇总。


## 自动增量汇总与真实候选身份

`automatic-test-summary.json`保留其生成时“尚无最终candidate/GUI”的历史状态；汇总为
**197次选定成功执行、193个group-qualified不同通过名、2 ignored**：CLI113/113、
Project28/25、Editor54/53、Scene与Blueprint调用方各1。Project source3与整组重叠、
exact Unknown1与import9重叠；两个外部包GUI测试被明确ignored，不算成功。各原日志绑定
自己的增量source窗口，不称所有测试均在同一个最终binary重跑，也不与历史旧15/codec2相加。

实际V3 poststage发现了关系读取预算缺陷：原operation
`a7a55003-cbeb-4999-a873-6e6c1e3c454f`的export已完成，但fresh来源校验把原2MiB
关系descriptor预算缩成单一正文长度，遇同资产Saved/Author/历史pins便BudgetExceeded。
这是实际产品bug，原失败保留；不是“未执行”或改成成功。修复只沿原IMPORT_DESCRIPTOR_BYTES，
原精确hash/len、版本/metadata/ACL和512MiB总预算不变。`source-relation-budget-fix-review.json`
中的pending是审查当时状态；后续source-budget-fixed-candidate/steps.json实际记录
package_history两个exact各1与resource_session source3全部通过，分别保留，不盲加到193独立名。
之后新V4请求使用冷开原基线，未重放原失败op或热替换正在运行的候选。

已实际运行的icons-corrected GUI/CLI候选在 `source-icons-fixed-candidate/candidate-manifest.json`：2504项编译输入与
82实体零漂移，编译registry为7dc29cc0…；签名/Pin与实际输出hash如下。

| 交付件 | SHA-256 |
| --- | --- |
| CLI | 5123f8b2654176bf7f02b1e489c49cd10e192e20ddb979ca06254ee41b1e1cc1 |
| GUI main | 3f1130ec0b179e033724629e990b4d9556f3255a0549ffe148099b85e62adcbc |
| Bridge | 63b826c03b60418467dabfb5158d6329ca40946e9a238db463d469e55e91b3fb |
| 原helper/编译pin | d0929978336b8592ed9b7582b009c5a0370697b98fe7ce6bc92051c719fd6af4 |

该manifest在build时的gui=false保持；后来的实际CUA/请求/退出证据另列，不回写为当时已启动。
共享wasm修后 `logs/check-wasm-fixed.log`实际完成；此前wasm缺口/对应原日志保留，
不以Native结果替代共享检查。C5a旧LFS图标问题属于其历史；本候选实体/嵌入证明沿本次清单核验。

## Native九组与包的完整身份/版本证明

`validation-summary.json`按窗口记录九组有界实际范围与后来的GUI补证：lifecycle、正式Settings、
双色GLB、外部buffer glTF、无执行grant的标量cellfn、Author/Saved当前metadata与历史pins、
新ID资源包导入/完整Diff/UndoRedo/Save/冷开、三类明确cancel与unusedPrepared首次close1→
drain→第二次close0、腐坏cellfn/symlink/外部glTF URI负例。ACL race仍只按定向自动证据，
不造Native撤权竞态通过。截至该icons窗口19个formal Host均原Popen真实close exit0，含baseline与cold，不重复相加；
另两个GUI原Popen均exit0，writer拒绝另列。当时2274 JSONL=初始candidate1182+budget-fixed432
+icons-final660；早期1614窗口仍有独立身份，不冒称所有调用属于最终候选或全为成功。

该索引早期groups6/7独立proof pending，后来的 `package-v4-all-versions-proof.json`已补全。
原643检查/11 canaries证明当时没有直接读取目标不可达V3，这一限制保留。新增正式
ReadOnly Provider/Session读取目标完整7个versions，39042B、exit0，补齐原V1 pin/保存V3/
作者V4的精确正文、引用、role/hash/len、版本provenance与重写身份；最终**1065检查、
14 canaries**通过（包含继承重核，不是643+1065个独立检查）。新增反例验证不能用同长度V4
或PinnedV1代替V3、不能改V3 Transform scalar；remaining_source_identity_gap=null。
这不是新增产品endpoint/持久格式，也不表示GUI/渲染/声音或无关阶段通过。

旧dirty-current pinned拒绝是原合同，原operation known failed/no output；旧V3预算失败则是
真实缺陷。两类分别留在exchange-pinned-author-refusal.json与exchange-v3-source-budget-failure.json，
不把其中任何原attempt改成后来的成功，也不盲重试Unknown。

## GUI原菜单、保存与冷开范围

同exact签名GUI原项目上，CUA依次使用glTF、函数包、资源包菜单完成导入，正式status分别
捕获dirty seq1/2/3、fully_published=false；原后续保存使PR依次3/4/5，最终File保存为
PR5/seq3、fully_published=true、无save_in_flight/uncertainty/recovery_required。
`gui-live-gltf-imported.json`、`gui-live-function-imported.json`、`gui-live-package-imported.json`
与 `gui-live-after-save.json`保留原before/after。Accepted与Saved分开，GUI现有保存策略不被
误称“只有CLI显式Save才能发布”。

Root已独立查看三张实际截图：`gui-live/screenshots/gltf-prefab-preview.png`见橙青双色Prefab；
`function-import-static-library.png`见7 functions静态库；`package-v4-prefab-preview.png`见V4
橙青预览。函数导入没有execution grant，预览不证明函数运行、物理音频或运行时UI。
Main场景没有自动放置资源，正式完整snapshot保持。GUI菜单调用没有独立Native operation
或history-read API，不把它们编造成原CLI Accepted/Diff receipt；完整语义查询、原cursor/PR与
原作者导出包的对照，配合Native原Accepted/真实UndoRedo及Core/Engine定向回归分层证明。

原GUI PID60596经CUA CmdQ，`gui-live-original-close.json`持原Popen wait0且endpoint退休。
随后独立冷开PID68464，`gui-live-cold-equivalence.json`核12个Catalog资产与Settings exact、
10个支持领域完整query均相等（只允许新Host/author epoch/seq0等明确冷开context变化）；
另2个import-record资产正式domain discovery返回Unsupported5，不能写成12个资产全领域
query通过。完整pre-save author包与post-save cold包、全部package objects均相等，
Main无自动placement。`gui-live-cold-close.json`持原close_accepted/session_stopped与wait0。

## 保留的额外GUI导出诊断与阶段出口

GUI File保存后两个额外connected whole-cellpack export attempt为
`c49dae7c-31e1-4637-b10b-46fa96189086`、`b55f29fb-ca0c-44ec-af69-94b3b63964ca`，
均原Failed Busy（another operation owns the resource session）、CLI7；已记录原结果并明确ACK，
未盲目重放。原status仍PR5/seq3/fullpub，c49 ACK后的正式staging投影jobs/reserved/unresolved均为零；
该观察不代替第二次争用的因果诊断。冷开导出与已有包字节相等
不会把这两个原失败改成成功。Core/Root在 `gui-export-busy-review.json` 已确认：原worker的pre-export/source-check或Core
assembly单次不可变读取遇Busy便直接变终态Failed，是connected-GUI共享Session读锁争用下
的可靠性缺口。原raw未保typed Port operation，不能唯一归因锁持有者，也没有永久持锁或
RefCell递归重入证据。既有poststage/final-install Busy保candidate路径与此缺口须分开。
三个生产文件的窄修已落，原integration exact1已通过；该时刻新candidate实际仍待，后来两来源成功另见末节，旧两个FailedBusy不抹去。

新增同exact App只读GUI冷开PID68842，实际看到资源包Prefab橙青预览1entity/2materials，
函数库1.0.0/7functions元信息；`gui-live/screenshots/cold-readonly-package-prefab.png` 与
`cold-readonly-function-metadata.png`保留原图。操作者没有Grant/Run/Save，不声称存在GUI
批准列表wire可直接证明清空。`gui-live-readonly-cold-close.json`持原Popen wait0与endpoint退休。

该早期窗口C5b未完成、未提交；后续Busy exact/新candidate与两来源导出成功见末节，
当前剩余为正常退出和后态补验，不新增wire history API或用GUI私有控制绕过。当前通过范围如上；
原截图、操作/错误和source身份都保留，不用未来修复结果回填旧候选。

C4c f75与C5a e355已完成事实不回退；C5c/C6/C7各自验收/提交不由C5b推导。


## Busy窄修exact与当时冻结（历史窗口）

原 `retry_immutable_session_read` 仅对同一个不可变Session Port读的Busy重试，最多九次，
捕获原project/PR/cursor/asset/pin/role/max_bytes并保原OperationContext取消/预算。
失败Busy不追加正文/资产/role、不推进frontier或累计成功数据计费；RevisionConflict/
PermissionDenied等非Busy立即返回，取消在再次读前生效。没有whole-export retry、refreeze、
替换source/context或任何写重试。service早期snapshot/cursor也用该helper后仅调Core一次；
worker原SourceLease.check_state_on_worker保持原lease和30秒外层限制。原poststage/final
atomic-install Busy保candidate策略不变，wire family/version/Serde调用数没有新增。

`test-project-connected-export-busy-exact-fixed.json` 与对应raw log实际为 **1 passed、0 failed、
0 ignored、exit0、2504输入零漂移**，必须启用memory-first-authoring。首轮测试脚手架E0308
仅因adapter计数返回值缺Ok包装，原失败保留；修正只在test，三个生产SHA保持handoff。
正式Desktop Session Author/Saved包与无争用基线全字节相等，同读输入完全一致；永久Busy
确切九次失败、非Busy仅一次、Busy中取消不发第二次读，完整catalog/history/cursor/Head保持。
该exact不与原197/193增量汇总盲加unique，也不当作GUI实际成功导出。

当前三个生产SHA分别为resource_package.rs `69060d9a…`、resource_package_engine.rs
`e33ffadb…`、resource_exchange_service.rs `fc5a58cb…`，最终test为 `296081ba…`；完整值在
新 `final-busy-registry-freeze.json`。原7dc29候选/自动/GUI窗口保持旧身份，新manual审计
只准确补不可变读Busy合同，没有新schema/header/freeSerde。该冻结时新候选编译与实际
connected-GUI export尚待，后来结果在下节独立绑定，不回填旧冻结；该历史窗口尚未提交。


## Busy修后新候选交付：成功与尚缺的live后态分开

当前新候选为 `source-busy-fixed-candidate/`，candidate-manifest.json绑定2504编译输入、
82实体，input/resource mismatches=[]，编译registry为8376e10f…；Root在同目录
root-binary-review.json实际核五binary SHA全部一致、六项codesign全部exit0。旧icons
候选与其GUI/冷开证明保持原身份，不把下面的新结果倒填旧binary。

| 新候选文件 | SHA-256 |
| --- | --- |
| CLI | 4ce24c0d14f4fa023125ed83ab3b0b93d906e1b008aa97c5a5a3adf7eb78a5fb |
| Bridge | 95103c8e151eda88a07a61f6601fc897eca526a73807c0f1b3b3399a1b202b33 |
| GUI main | eae48956f6cca5f67231c8a7318506db805814733f34e44274ba6d7766d1cba0 |
| App/copy helper与pin | 704330b7751637d97daca727b1482a4b075c4bd71d4bebdbe8cab179310f01e9 |

`gui-export-busy-fixed-delivered-proof.json`记录原GUI PID71606、startup
f8609282-d0d4-400b-9d45-add911d9536e、before PR5/seq0/fullpub。以同一已读取原context，
Author与Saved各显式一次请求均CLI0、export completed、delivery completed且delivered=true，
creates_execution_approval=false、retry_safe=false。两文件各208232B、SHA均为
`eb018c11a94ac0e34c5c5e4b734b4a7a15a7659b95a873d859863e388b2e1e38`，完整manifest与
全部objects等于已确认cold baseline，不只比资产计数或名称。这是本新候选的真实交付证明，
没有客户端whole-export盲重放；原c49dae/b55f29两个FailedBusy仍保持原失败。

交付后两次独立session status读为原FailedBusy/CLI7：
`eaa74853-ce79-4301-85b1-d890975f7018`、`e176e6bd-e6bc-41d1-ad10-b7031fb08131`。
两者已明确ACK，原错误/请求在gui-export-busy-fixed-post-read-*.json及records.jsonl保留；
没有取得live after full status，**不能写成导出前后live status完全相等**。原export返回的
context/前态/包相等也不能伪装成一次成功后态读取。不据此推断永久锁或新增Bug。

Root选择正常Quit后完整文件字节镜像与formalCold读取来补后态验证；该记录时Mac第三次锁屏，
原Popen71606保持且退出/cold尚待，阶段当时Open；后来用户明确解锁并完成末节收口。此前19formalHosts和两个GUI的exit0属于各自早期窗口，不
回填给71606；2274旧JSONL总数也不偷偷并入这批独立记录。随后按原Host正常收口，
不以杀进程、重发未知写或虚构live查询代替，原等待记录保持其当时状态。


## 最终正常退出与正式cold补证：本轮范围完成

用户明确解锁后，Root独立查看gui-live/screenshots/busy-fixed-export-closeout.png：中央
没有active Main，ProjectBrowser保留PackageGui/Imported Package/VersionFour既有Prefab选择，
状态Clean。该App窗口并非ReadOnly/R界面；本次只做brief观察与正常CmdQ，**无作者操作/
Save/Run/grant**，不把旧68842只读窗口的结论套给71606，也不声称此图新做了Prefab渲染。

`gui-export-busy-fixed-original-close.json`持原Popen71606真实wait0与endpoint退休；
Root在 `root-busy-fixed-closeout-review.json` 独立重算全部82个项目reference文件的完整
bytes/SHA，对照launch前、GUI退出后、formalCold退出后均exact。此82项目文件不同于
候选源码的82个LFS实体，未混作同一检查。

`gui-export-busy-fixed-final-closeout.json`用同final CLI正式cold：PR5/seq0/fullpub，
无unpublished/save_in_flight/publication_uncertain/recovery_required；12资产Catalog、
Settings及manifest_hash相等。10个支持领域的完整query包括full/pages包装，Root核20处
明确新context，只有host startup/author session identity变化，其余schema/PR/docrev/
snapshot等逐字段exact。两个ImportRecord领域仍Unsupported5，正文/所有package objects
由原两份成功导出与实际formalCold reference完整相等、再由全82文件镜像链补持久后态，
不伪造12个领域都能query或GUI原history/ProjectChange readback。

Cold原Popen81504亦close_accepted/session_stopped、真实wait0。**此次没有重新export**：
原Author/Saved各一次delivered成功及208232B/eb018c11…包全比较保其原请求；旧c49dae/b55f29
导出失败与eaa74853/e176e6bd status FailedBusy/ACK仍完整保留。新证据证明正常退出与持久
poststate，不改成“已成功取得live-after full status”。Root最初按直接query假设比较，后
按实际full/pages包装显式复核，未改产品或原证据；不把QA结构假设当产品差异。

最新validation-summary为2614 JSONL=1182初始+432 budget-fixed+660 icons+340 busy-fixed；
21个formal Host（含baseline/cold）及3个GUI原Popen均有exit0，seed/启动拒绝/旧失败窗口
另存，不把全部attempt称全成功，也不与旧2274相加。Root最终pass=true确认本轮macOS
C5b生命周期/Settings/三类导入交换及Busy修后交付的验收门已闭合。无浏览器/听觉/新VM
执行授权结论；C4c/C5a范围/历史限制保持，C5c/C6/C7待独立阶段整合。
代码与文档由Root同阶段独立提交，实际commit以Git为准；文档owner没有创建commit。
