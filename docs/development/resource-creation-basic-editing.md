# 普通资源创建与基础编辑闭环

2026-10-29，基线 `59b2f13a26f5e6c4bf791035bdb72feca3e4709e`。
分支 `codex/resource-create`，源码工作树 `/Volumes/App/worktrees/resource-create/Cell`。
主目录中上一轮注释修复的未提交修改保留，未混入本分片。
决策见 [ADR-0050](../adr/0050-resource-creation-basic-editing.md)。

## 当前缺口与实施范围

原文件菜单已经声明 Blueprint、UI、Scene、Prefab、RenderRecipe 五项；资源浏览器
右键只有前四项，且全部共用聚合可写状态。除蓝图之外的原工厂虽存在，但缺少
Reference profile／canonical／初始预算或真正 owning state，不能靠增加菜单 enabled
恢复创建。共享项目还将 active owner 限为 2，创建、保存证明与冷恢复同时受限。

本分片补齐这五类资源在同一默认项目中的创建、打开、基础编辑、Undo/Redo、
保存和冷重开。模型、纹理、动画、Effect、ImportRecord、外部函数包及 raw source
保留原导入合同；当前无独立 blank 工厂的 Material 不伪造空描述符。

## 作者能力与预算

| 领域 | 本阶段实际能力 | 初始工厂上界／正文／Delta／配对 Diff |
| --- | --- | --- |
| UI | 原属性两操作，Widget create／replace content／delete／reparent／reorder，父边 layout | 64 KiB／8 MiB／4 MiB／8 MiB |
| Scene／Prefab | 普通 Entity 与基本几何／曲线／灯光／Camera／安全组件，TRS、名称、启用和层级 | 64 KiB／64 MiB／4 MiB／8 MiB |
| RenderRecipe | 合法未绑定配方，camera／settings／environment／definition，引用集合保持 | 16 KiB／256 KiB／1 MiB／2 MiB |
| Blueprint | 沿已交付普通节点、连线和属性能力 | 原预算保持 |

不将 UI clone／paste／binding／资源实例／Plot，空间实例化／Shared／新行为或 Recipe
source_set 等未接 producer 标为支持。各领域完整 supported operations 见模块 README。
结构修改复用完整 owning reducer 和严格冻结增量，不宣称已经做到大图稀疏性能优化。

共享 active owner 上限按原单 leaf 证明成组扩为 16，known identity 上限 2048 保留。
Saved 差集与最终物理集合分别核验；不通过只改 CreateAsset 上限绕过保存和冷恢复。
原工作量／字节预算保留，超限原子拒绝，`normal_project_ready` 仍为 false。

## 菜单与空间编辑接线

文件菜单及资源浏览器统一五种模板，预设件以“创建预设件”显示。创建能力由
`ProjectEffectiveCapabilitiesQuery.create_kinds` 查询，按 kind 返回 implemented／
authorized／supported／reason；查询不执行工厂、不读取作者正文、不分配 ID。
Host 独立只读队列按 Session、binding、epoch、ProjectRevision、cursor 和访问事实
缓存结果，退休后迟到回执拒绝。未知状态关闭入口，真正创建仍经原命令验证。

Prefab 使用已有 SceneDocumentView／层级／Inspector，但 Record、Catalog 与来源
domain 保持 Prefab；正式 planner 仍生成 prefab.*。缺省 parent 映射 mandatory root
的现有实体入口，显式 parent 保留；错误编辑器切换不能借旧空间缓存发读或提交。

新资源先“保存项目”发布出生及目录元数据。已发布资源独立保存后，其它资源的
未保存修改应保持。新资源立即选存明确拒绝并提示保存项目，不自动扩大保存范围，
不丢已确认作者修改。

## 验证与生成物

自动化使用 Sol 轻度，实际 ComputerUse 使用 Terra 高。生成物统一在
`/Volumes/App/codex/resource-create-2026-10-29`，共享 Native cache 位于
`/Volumes/App/codex/cell-runtime/native-target`。Cargo 使用锁定工具链和 `--locked`。

独立自动结果（日志均在任务 `logs/`）如下。最终源码的 Core、应用及 Web 编译结果
已取得；最终签名包的同项目 Native 冷复验亦已完成，单列在末节。

| 门禁 | 实际结果 |
| --- | --- |
| Core 16→16 完全替换、32 条 Saved 差集、两排序各三次冷恢复 | 1/1，`core-replacement-hydrate-r10.log`，53.04 秒；原预算与断言保持 |
| Catalog 完整克隆与归档实际输出 native 计费合同 | 2/2，`core-hydrate-native-contracts.log` |
| 原有 8 项 Reference 预期修正＋活租约临时文件正反例 | 9/9，`core-nine-baseline-expectations-r2.log` |
| 最终 Core 完整 lib，不预过滤 | 376 通过、212 旧入口前态失败、2 忽略，`core-full-lib-final-r2.log`，186.14 秒；详见下文 |
| 默认 App 同项目五类＋重复类型、基础编辑、作者 Undo/Redo、保存和新 Controller 冷开继续 | 6/6，最终源码 `app-final-six-r3.log`，21.32 秒 |
| UI 受影响全库 | 104 通过、2 个既有 ignored、精确排除旧前态 1，`ui-all-lib-tests-r2.log` |
| Scene 受影响全库 | 96 通过、精确排除旧前态 2，`spatial-all-lib-tests-r3.log` |
| Recipe 最终全模块 | 12/12，含原 7 actions 和新 profile／helper，`recipe-final-tests.log` |
| EUI ProjectBrowser 全模块 | 74/74，含新逐模板能力及原菜单／指针回归，`eui-browser-tests-r2.log` |
| 默认 App wasm 编译 | 最终源码通过，`wasm-final-default-check.log`，1 分 41 秒 |
| CLI 默认编译 | 通过，`cli-default-check.log` |
| Blueprint 新 query 调用方 | settings 3/3、folders 可运行 3/3；见下文环境限制 |

App 六门使用正式默认 Product Provider 并核 Reference HEAD。同一项目创建五类和
重复 UI，不绕过原命令；每类编辑使用统一 Project Undo/Redo，Undo 确认正文实际
变化、Redo 恢复精确字节和身份。新 Controller 冷开先逐类比较作者正文，再继续编辑
并保存。空项目无 active document 时真实 capability worker／Host waker 可完成五种
类型查询，cursor／Catalog／Head 不变；填到 16 后真实容量禁用，只读冷开全部禁用。

三条旧领域前态失败均在已废弃且基线无条件 Unsupported 的
`ProjectResourceSession::create`，尚未执行本分片 owning root，分别是 UI 的
`real_ui_embedded_accept_undo_recovery_save_reopen_uses_zero_warm_host_codecs` 和 Scene
的 `real_scene_embedded_accept_undo_recovery_save_reopen_uses_zero_warm_host_codecs`／
`real_prefab_embedded_accept_undo_recovery_save_reopen_uses_zero_warm_host_codecs`。
已保留原失败日志、核基线源码并精确排除；不借本轮证明 embedded warm 性能门通过。
Blueprint folders 的 `legacy_none_cli_project_first_create_materializes_exact_seed_and_cold` 门需要外部
`CELL_R4B_LEGACY_PROJECT_PATH` 原封闭旧 seed，未提供时按原测试明确失败，未伪造
Some 或改原 seed。CLI check、其它六条调用方实跑结果分别记录，不混为该环境门通过。

最终 App 回归构建曾两次因 `ENOSPC / No space left on device` 停在 LLVM／链接
阶段，尚未执行测试，原日志 `app-final-six.log`、`app-final-six-r2.log` 保留。清理仅
涉及本任务日志证明的旧测试程序、编译单元明确指向该工作树且已有同功能新 profile
替代的旧库；文件 hash、大小、mtime、无使用检查及归属清单保存在任务 `logs/`。
归属不明的共享缓存、源码、验收项目和初候选包保留。后续构建使用单作业与关闭
增量缓存，继续使用 dev 构建；工具链、默认 features、调试信息级别、优化级别和
测试断言均未因空间问题改变。
最终重试的真实结果单列，不把前两次空间失败记成测试通过。

## Core 全库结果与旧验证夹具

首次未预过滤的完整 Core lib 实跑为 367 通过、220 失败、2 忽略，共 589 项，
日志 `core-full-lib-final.log`。逐项首错与原始摘录保存在
`core-full-lib-failure-classification.json`。

其中 212 项停在旧 `ProjectResourceSession::create` 入口。该入口在本次基线
`59b2f13a` 的 `history.rs` 已无条件返回 `Unsupported`，要求显式 owning writer 与
领域 registry；这批测试没有进入本次资源创建／编辑逻辑。本轮未迁移这些旧夹具，
也不将完整库报告为全绿。这里的基线归因来自逐项日志和源码核对，未声称另行实跑
了基线完整 Cargo。

另 8 项已逐条核对当前及基线语义：活 writer 的独立租约心跳不能当作作者正文变化；
组合文件夹投影 `source_token` 不能与 `folders_token` 对象身份互换；目录未变化而
归档变化时应验证 Archive SavedSelection；成功 Undo 保持 Catalog 更新时间单调。
修订只针对这些测试预期，保留全部作者字节、权限拒绝、篡改副本、实际 effect 和
冷恢复断言。修改后原 8 项和新增的精确临时文件正反例共 9/9 通过，日志
`core-nine-baseline-expectations-r2.log`。最终完整库再次不预过滤实跑，590 项中
376 通过、212 个上述旧入口前态失败、2 忽略，用时 186.14 秒，日志
`core-full-lib-final-r2.log`。根代理独立解析全部失败块，212 项全部含相同的旧创建
入口 `Unsupported`，没有剩余的 Reference 失败；逐项分类另存
`core-full-lib-final-r2-classification.json`。原 32 差集六次冷恢复也在此次完整库中再次
通过。最终完整库命令仍返回失败，不能写成完整库全绿。

## Host 回归中修复的隐藏读取循环

同一五域流程在 UI 独立保存后真实出现 30 秒 pending。原日志表明保存发布已结束、
UI 无 refresh，却有非活动 Recipe 的 read／reading 和空 snapshot。原完成端会因
Recipe 不再活动而退休读取结果，但 wanted 仍保留；原 requested 谓词因此反复启动
同一隐藏读，永久阻塞全局作者门。

现只将 active document 精确 asset／kind 且 lease session generation 匹配的 Recipe
显示意图视为待读。不清 wanted、不丢真实任务、queued write、unknown 或已受理回执。
相同五域输入修后通过，UI 选存保留 Scene dirty，冷开后再进入 Recipe 仍可读取并
继续此前成功内容，见最终 `app-final-six-r3.log`。

## 初候选 Native

正式独立包 Bundle ID 为 `dev.cell.resources.20261029`，主程序已签名 SHA-256：
`691800fce25f285eac6449da94bcb81b99292d82c5d2ff8b463da7cea660ee80`。
构建记录 `package-initial.log`，来源快照 `source-initial-snapshot.json`；当时 Core
32 条 Saved 差集的冷恢复压力门尚未完成，不将其称为最终包。

实际在同一 `projects/ResourceCreateQA.cell` 项目中，从文件菜单创建 Blueprint、UI、
Scene、Prefab，从 Browser 五类子菜单创建 Recipe 和第二 UI。UI 添加 Label 并改
文本为 `Resource QA`，实际 Undo/Redo；Scene Entity 位置 X=2、Prefab 唯一根下
Entity 位置 Y=3；合法 unbound Recipe 曝光为 1、最大反弹为 8；Blueprint 添加
Print String。保存项目 Clean、正常退出，新进程冷开逐类恢复，UI 继续改为
`Resource QA Cold` 并保存。

组件定点复验通过 Scene 和 Prefab 实体的可见“添加组件→相机”菜单；Scene Camera
实际 Undo/Redo，保存冷开两者均恢复 Camera 及原 TRS。之前仅 AX 没看到弹窗，截图
确认实际菜单存在；未将其误报为生产失败。Prefab Camera 的 Native Undo/Redo 未
单独执行，自动语义历史门包含该操作。

完整现场步骤、PID 退出核对及未验范围见任务 `native-acceptance.md`。未执行实际
Recipe 渲染、只读／Busy Native 矩阵或浏览器运行；不把作者合法与渲染准入混同。
最终 Core 冻结后的更新包及关键冷开结果见下节，初候选仅保留其实际验收范围。

## 最终签名包

官方 `package_macos_app.py --update` 已完成，独立 `codesign --verify --deep --strict`
通过。包路径仍为任务 `apps/Cell Editor.app`，Bundle ID
`dev.cell.resources.20261029`；实际 `Contents/MacOS/cell_editor_desktop` 签名后 SHA-256：
`9e95df8b553351dc006dff2726db3675d3a87b17ea0849228bc495821cad135a`。
初候选哈希仅代表前面的初验，不用于最终包验收。

正式日志 `package-final-update.log`，身份回执 `package-final-identity.json`。
打包前不可变清单 `source-final-pre-package.json` 覆盖 89 个源码、配置与文档文件，
包括 12 个新增 Rust 文件和锁文件／工具链；打包后没有生产源码漂移或新增文件。
收尾追加的验收文档由 delivery 清单另行比较，不覆盖原构建清单。

最终包由 Terra 高实际冷开同一 QA 项目，新进程 PID 1771 逐类核对六个原有资源：
Blueprint 的 Event／Print 两节点，UI 的 `Resource QA Cold`，Scene Entity X=2 与
Camera，Prefab 子 Entity Y=3 与 Camera，Recipe 曝光 1／最大反弹 8，以及第二 UI。
随后将原 UI 文本确认为 `Resource QA Final`，通过正式文件菜单创建第七个资源
`New Scene 2.scene`，保存项目后 Browser 七项均 Clean，正常退出并确认 PID 消失。

同一路径新进程 PID 3793 再次冷开：七项均 Clean，新场景可打开，原 UI 文本为
`Resource QA Final`，原 Blueprint、Scene／Prefab TRS 与 Camera、Recipe 参数均保持。
再次正常退出，确认 PID 消失；签名后 Mach-O 哈希在验收前后相同。现场步骤和初／
最终候选分界见任务 `native-acceptance.md`。未重复 Prefab Camera Native Undo/Redo、
只读／Busy Native 矩阵、实际 Recipe 渲染或 Web 浏览器运行；这些未验范围不计通过。

最终工作区格式检查、文档检查、依赖边界和 `git diff --check` 的实际结果保留在任务
日志；交付源码、正式包及 Native 记录共同构成本次限定功能的验收依据。
