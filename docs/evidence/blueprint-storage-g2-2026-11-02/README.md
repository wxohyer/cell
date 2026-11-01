# G2：通用创建与真实 SDK 验收

2026-11-02；基线 `61194171803d037f8f5f4dfd3f82aec7c45aa925`。
本轮生产源码、测试及 SDK fixture 共 37 个文件，冻结清单摘要为
`30e06ad196ea61bdbe47245daf6910a4268a1f382c4a4c97cf9f3c7df82725d3`。
本轮已完成 Native、真实 Chrome、同源打包、GUI 创建／运行／保存与新 PID 冷开，
并只读核对 GUI 自身物理历史。G2 限定阶段可交付，后续阶段仍按原计划推进。

## 范围与代码边界

GUI 节点库和无窗口使用同一 `BlueprintAuthorPlan → blueprint.library_call_create →
Project Command`。共享领域 CreationPlan 与签名 recipe 核对真实 package、module、
callable 和原 CID／source cursor；节点与 Pin 出生、完整 Ref、原值、权限及回放均保留。

- 新增 import 或同包新增 callable 是真实 metadata 变化，使用原有界
  ResourceTopology，一次事务安装正文与精确依赖。该路径仍有真实 Full 成本。
- 已保留完整精确来源与 callable 的重复创建使用 NodeInsert2，只携实际新增
  node／pins／presentation／稳定顺序锚；不携完整 graph 或 attachment。
- Core 只执行一次原 typed prepare；错误原样拒绝。仅合法 None 且显式声明资源动作
  才进入原通用资源事务；没有 typed 上界的中立资源 Adapter 保留原入口。

新增复用均不序列化：PreparedCanonical 绑定原 prepare 任务及完整前后根、codec 与字节；
VerifiedResourcePins 移动原 witness 已核的完整相等来源闭包并重新核当前 Principal；
FunctionPackage OpeningSuccess 绑定成功 opener 的 owner、规则、canonical backing、
摘要与 metrics。后者的值 Clone 清除证明，原 Arc 共享不扩大授权。冷 Images 中的
descriptor 数据载体不合并不同 owner／Image／revision，命中前仍 fresh read／hash，
aux、关系、权限、原 cause／双 Diff 和精确 Saved 验证保留。

已初始化环境的重复 prepare 只借 OnceLock，无新分配或留存，去掉该空分支重复
resident 收费；首次工厂、每个工作根 opening／retained 上界与原预算池不变。
新缓存的 owned metadata 在实际文本与容器布局预约后构造。独立源码审查已关闭该
预约顺序问题；没有通过提高配额、清历史或跳过冷验证取得通过。

Reference4、Program1、working2、descriptor6、NodeInsert2、SemanticDiff2 及
函数包 schema 保持，不加旧格式 reader、迁移器、双写或新依赖。

## 实际验证

| 门 | 结果与边界 |
| --- | --- |
| 正式双 SDK 创建／保存／新 OS 进程 | 父 35789 → 子 35795；第二来源、同包新增 callable、重复创建、非法 module／来源拒绝、Undo/Redo、精确 Saved、冷开继续创建通过 |
| 原失败项目副本只读冷开 | 1 passed，4.14s；author／Saved 27024B，cursor／history 核等；原及副本各 258 文件摘要不变，无作者 Command |
| 重复环境准备与首次拒绝 | 各 1 passed；实测重复 allocations／calls／work／stage／resident 全为 0，初次拒绝不安装环境；工作根仍含实际环境费用 |
| 同闭包 100／700 创建 | 2 passed；delta 3283B、配对 Diff 19640B，全文重构／编码均 0；仅为局部门，不是 700 长历史冷开 |
| 真实 Chrome SDK | 1 passed；首次／重复创建、Undo/Redo、保存、reconnect 与继续创建；reconnect 不称新浏览器进程 |
| 共享 Core 必要门 | 前一冻结窗口六门通过，含 12 种 canonical 凭据篡改、完整 root-set 关系、中立 Native／Web、原身份权限及真实 SDK Web；未伪称全部在最后窗口重跑 |
| GUI palette 创建／历史 | 首次 cursor1→2：1 import／1 call；重复 cursor2→3：1 import／2 calls；Undo／Redo cursor4／5，完整语义快照与 Node／Pin 身份恢复 |
| GUI Run4 | `bprun:01a197fe-3484-7031-9cb6-9bc2d55c7e67`，ConfirmedAuthor cursor19，输出 `SDK affine=4`，诊断／丢弃／faulted 均 0 |
| GUI 未保存 Run8 | `bprun:01a197fe-a243-7ff1-abda-765a07290bd8`，ConfirmedAuthor cursor20，Saved-through19、unpublished=true，输出 `SDK affine=8`，诊断／丢弃／faulted 均 0 |
| GUI 保存／退出／新 PID | Saved cursor20／revision13 后 PID37408 正常退出0；新 PID39492 冷开完整语义快照逐项相等，重新授权 Run8 零诊断／故障／丢弃 |
| GUI 冷开续编 | 第三次真实拖放 cursor20→21，仍1 import／3 calls；补输入后再次 Run8，最终 Save cursor／Saved24、revision15，第二 PID 正常退出0 |

GUI 从仅有包与空 Blueprint 的隔离种子开始，通过真实节点库拖放创建；CLI 仅做只读
查询、运行观察及控制，不替代 GUI 作者写入。种子未设 main、未接执行的重复任务缺
必填输入分别触发明确失败，已由 GUI 设置入口、补输入；两次失败保留，不计 Run 成功。
默认 CLI 未启 runtime 时返回 Unsupported，未执行授权；观察工具以同源 runtime
feature 重建，GUI 实际授权由正式菜单完成，旧工具及其收据保留。

本轮只读物理证明核验 303 CAS 文件 SHA、项目 308 文件读前后相同。按原 semreq →
HistoryEntry → Effect 追踪，首次、第二来源、扩 callable 为 resource_topology；
重复、第二 callable 重复、冷开继续创建为 domain → NodeInsert2，delta 分别
4888／5288／4889B。GUI 关闭后另核 731 个 CAS SHA、项目 735 文件读前后相同；三次
真实 palette 的原 semreq 分别落入 resource_topology、domain NodeInsert2、domain
NodeInsert2，后两次 delta 4890／4940B。没有用无窗口路径代替 GUI 自身证明；未再冷开
最终第三节点。

版本控制的小型收据包括[源码冻结清单](source-manifest.json)、
[构建产物摘要](build-artifacts.json)、[验证收据](verification-receipts.json)、
[Native物理路径](native-physical-path-proof.json)、[GUI物理路径](gui-physical-path-proof.json)
与[完整GUI记录](gui-result.md)。物理路径摘要保留完整原始收据的 SHA，逐文件清单留在任务目录。

预算读数不是 RSS 或物理 IO；Debug 测试执行时间不代表 Release 的最终性能指标。
600／700 长历史、PinShape／删除、连续输入与慢盘、页表示、GC 及 S5 联合交付仍未关闭。

## 产物与复验入口

本机完整日志、项目、截图和验收包在
`/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g2-20261101/`。
版本控制仅保留小型摘要，不提交二进制应用、构建缓存或完整 QA 项目。

| 产物 | SHA256 |
| --- | --- |
| 官方 QA App 主程序，`dev.cell.g2.qa20261102` | `bb10e56e8315368c534eaf2a6eca04139790faca7b6641789d7b4802f8bf7614` |
| 官方签名 function helper | `40b0511b7f81bcaf234ca58b48f114d06f6365c015054bb5996ca220be02a890` |
| 默认 CLI，已只读归档 | `c064c4a062d38cc163f4a091a736788351d66f06ad054fb8d0cad09ce09ef878` |
| 同源 runtime CLI | `d453de3d07b56901fc35ca0112132a0465d3e72b9c35587e8c4a3b933cd2af4e` |
| Bundle 7 文件清单 | `b2537bcc73f97dcdbdc938e751b1753ae6ea7c43e503d0dbd5a02d6eafc2fe0e` |

原始收据为 `qa/empty2-{repeat,deny,readonly,formal}.json`、最终 SDK 局部／Web
回归、`qa/delivery-package.json`、`qa/delivery-artifacts.json`、
`qa/delivery-bundle-files.json`、`qa/runtime-cli.json` 与 `gui/*`。完整正式双 SDK
项目为 `formal-sdk-acceptance/g2-projectcmd:01a197ef-dead-7041-9cb3-03c1e8f62762/`。
`extract-g2-physical-path.py` 只读提取原 semreq／entry／effect，不能替代领域、
运行与持久性验证。

复验使用锁定工具链 1.99.0、`--locked -j1`，构建缓存与 TMPDIR 均在任务目录。
Native 入口为 `blueprint_editor --features memory-first-authoring --test
generic_sdk_reference g2_formal_sdk_create_save_new_process -- --ignored --exact`；
Web 为 `--target wasm32-unknown-unknown --test reference_sdk_creation
browser_real_sdk_first_repeat_save_reconnect_and_continue -- --exact`，由真实 Chrome
runner 执行。源 fixture 的构建、归档与许可见
[SDK fixture](../../../editor/blueprint/tests/fixtures/g2-sdk/README.md)。
