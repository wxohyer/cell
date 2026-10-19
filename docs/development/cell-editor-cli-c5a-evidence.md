# Cell Editor CLI C5a 保存来源校验与 `.cellapp` 交付记录

## 范围、隔离与当前状态

2026-10-20，实施目录为 `/Volumes/App/codex/Cell-editor-cli/c5a/source`，起点为私有隔离
snapshot `41a844dd6be1ccd47acd68bd14a3a63c5939bdf0`。该snapshot只供隔离，**不是验收
提交**。C4c已由Root在正式worktree完成其作者/Inspector范围并提交
`f75fe4baf4734e23ed059bc7c8683f1b26e5ac1b`；本阶段不改写其旧退出/视觉限制。

**C5a 已完成本轮macOS Saved来源校验与发布交付验收：原非视觉/自动/共享wasm、正确
资源新候选的真实GUI Native空闲交付、LocalSaved/连接GUI Checked同字节结果及受控
正常退出均有证据。Canvas文字、Web浏览器与听觉不计通过。代码与本记录按同一C5a
独立提交交付，实际commit身份见Git，不预填未产生的hash。** 本阶段按[批准计划 C5a](cell-editor-cli-plan.md#7-c5资源操作运行包与配方)
接入保存 main 的 `validate` / `publish --output`，复用正式 Publish 构建/读回与原产品合同。
不是作者保存、资源导入、recipe 渲染或 Run/执行授权；C5b/C5c/C6 按各自范围推进。

本机日志、请求/回执、QA 项目、输出包、暂存文件与候选位于
`/Volumes/App/codex/Cell-editor-cli/c5a/`；正式文档在隔离源码的仓库路径内。最终编译 registry
须在 CLI/GUI 候选构建前冻结并登记 SHA，不能用未重编译的 C4 候选或旧 registry 代替。

## 已落源码入口

| 所有者 | 当前实际入口与边界 |
| --- | --- |
| App 产品装配 | `publication_service::PublicationProfile` 只接受 `native.raster` / `web.raster`；`build_saved` 调唯一 `cell_publish::build::publish_saved_main`，注入实际 builtin、Player 函数 profile、EUI registry/public slots/UiTree 校验 |
| Core Publish | `RuntimePublication` 返回包字节、原 `PublicationReport` 与 non-wire `PublicationSourceEvidence`；Evidence 来自本次实际 Frozen closure，不重新 freeze、不持有正文、不创建执行批准 |
| Project | 新同步 `authorize_saved_publication_asset_views` 先核当前 project.view，再按 Saved 目录存在性与当前 asset.view、完整 project/PR/recovery 验权；Desktop/Web 转发同一 Core，默认 Unsupported；原 CurrentAuthor 接口不放宽 |
| Native 交付 | `publication_delivery` 只暂存/同步外部输出，在原 Host 安全点核原来源后安装；默认 atomic no-clobber，显式 overwrite 才替换；不提交项目/作者状态 |
| 连接 GUI/headless | 原 Checked `ValidateSaved` / `PublishSaved`，原 SourceLease/operation/回执；完整 caller context 与 expected PR，不补最新来源 |
| 单次本地 | 命名 `--project validate/publish` 为可信 CurrentSaved adapter；一次惰性 ReadOnly Provider 与原产品服务/交付，无 wire CurrentSaved、历史 context、writer lease 或另一回执 registry |

标题来自同一 expected PR 的 `saved_publication_snapshot(...).catalog.project_name`，不取
opening/cached Manifest 或未保存作者 Settings；开始 cursor 与 builder evidence cursor
严格相同。允许开始时已有 dirty 作者状态，但不把未保存的标题、改名、移动、新建、删除或
入口混入保存包；冻结后作者来源变化仍拒绝，不按最新状态重新构建。

`PublicationSourceEvidence` 的私有 metadata 绑定 actual closure 的 Project/PR/author cursor、
fingerprint、资产及确切 pinned key/kind/path/blob inventory，不 Serialize、不接受 wire decoder，
也不是权限 grant。构造 evidence 不强迫所有现有 builder caller 支持新同步口；需要延迟交付
的 Host 必须显式复核，Unsupported 不能当作通过。

短同步 `verify_current` 用原 manifest/cursor、Saved 专用同步授权口与再次 cursor 检查，
在 Saved 存在性之前核当前 project.view，再核实际 asset.view，不放宽原 CurrentAuthor asset-only API；
不调用可能阻塞 Native mutex 的当前 Explorer snapshot，不读正文或 Storage；typed Busy
保留。异步 `verify_saved_head` 在 staging 后沿原 Saved snapshot/Head 端口复核 exact pinned
metadata/blob inventory，不读正文、不编译、不换新基线。Host 仍要核原 Session pointer/
generation；已有未保存删除不阻止仍存在且当前允许读取的 Saved 资产。

## CLI 与输出阶段

当前命名接口为 `validate [--profile PROFILE]` 和
`publish --output ABS_UTF8_CELLAPP [--profile PROFILE] [--overwrite]`。默认 profile 为
`native.raster`；profile 标签不授予运行能力。连接模式 JSON 只提交原
`expected_context, expected_revision`，profile/output 来自 flags；raw/batch 使用完整正式
Checked Request。`--project` 命名模式默认 Saved，拒绝 author、文件/JSON 与等待控制，
非空 pipe body 在 Provider 打开前拒绝；不会将失败的连接请求降级成本地打开。

NativeOutput 为原 Request 内的严格 `{path,overwrite}` DTO：UTF-8 绝对 `.cellapp` 路径，
最多 4096 字节，拒绝 `.cell` 项目内及解析到项目/目录的别名。不是新独立文件格式。
原始大包字节留在进程/暂存文件内，不经 JSON/operation wire 传输；worker 完成 build/
stage/write/sync 后，只将 report、private evidence 与暂存 guard 交回原 Host 单槽。

| 阶段结果 | 必须保留的含义 |
| --- | --- |
| validate 成功 | 真正运行 saved-main closure 的构建与完整读回；delivery 为 not_requested，不交付文件 |
| build 完成、stage/install 失败 | `build.status=completed` 与原 report 保留，delivery 单独 failed；不能抹成构建未发生或输出成功 |
| install 后 cleanup/fsync 失败 | 保留 `delivered=true`、原 receipt(output/bytes/sha256)，必要时 `durability_unknown=true`；不能称文件未写入 |
| Source Busy | 连接 Host/GUI 保留原 candidate/Pending，不丢已交接工作、不自动重建；最终安装在原安全点完成 |
| close、timeout 与换绑 | close 排空已准入任务；timeout 只返回原 Pending/ID，不是取消；换绑取消原 token 后仍消费完成；无 CLI operation-cancel/replay |

构建完成后的阶段结果保留 `source_policy:saved_published` 和 `retry_safe:false`；早期构建/输入错误
仍为原 BridgeError，不虚构 report 或已交付证明。CurrentSaved
一次只读绑定使用同一个 D5/交付服务，不能自建 builder、writer 或状态机。GUI Native picker
只选新路径，不覆盖；GUI Web 继续用浏览器下载 Adapter，不承诺 Native filesystem 的原子/
目录同步保证。真实GUI入口/保存弹窗与无后续输入的Native交付已在本轮补证，见后文独立GUI窗口；
Web下载/浏览器与Canvas文字仍不据此通过。

DeliveryError 的 `code` 保留正式 Port→BridgeError 映射的已知来源错误，例如
permission_denied、revision_conflict、recovery_required 或 cancelled；phase diagnostics
使用同一 code，不一律改成 generic I/O。普通 stage/install I/O 则为
publication_delivery_failed。已安装后的 cleanup/fsync 失败仍保留 delivered/receipt，不
改造成“执行结果未知”；具体 CLI 语义退出码沿用原 code 分类，自动故障覆盖与实际交付结果按下文各自范围报告。

## 格式与序列化调查

本阶段暂未新增文件格式族或版本。Profile enum、NativeOutput、DeliveryError、DeliveryReceipt
属于原 Request/Reply 内部 DTO；build report 仍由 `publish/src/build.rs` 拥有
`cell.runtime_publication_report` v1。App `result_value` 只把该原 scalar report 放入原
automation reply 的 build/delivery 投影，不传大字节、SourceEvidence、作者正文或执行许可。

当前精确新增 free serde 调用是
`automation/publication_engine.rs::finish_publication` 的一次 `serde_json::to_value`，仅序列化
原 SourceLease AuthorContext。相关格式的 codec sources/entrypoint 审计已按新增 nested
producer 更新，未增加宽泛 scanner 豁免；纯 Rust Saved 验权 Port 不登记成 wire family。
原 Native decode_envelope 的真实负例曾证实 derive Profile 受理单键 map、derive NativeOutput
受理位置 array；不能仅凭 CLI roundtrip 拒绝就声称 Native 严格。现只对这两个新 DTO 改为
手写 Deserialize：Profile 经 deserialize_str(ProfileString) 调同一 FromStr，NativeOutput 经
deserialize_map(OutputVisitor) 逐字段读取并保留 duplicate/unknown/missing 拒绝，无 Value
中转或序列 visitor。Serialize 标签/形状不变，也未放宽旧 DTO 或另建 family。
这两个 trait 方法在原 Request 的 codec-entrypoint 审计中精确登记；没有新增 free serde_json
调用，不伪造 scanner 可见的序列化调用行。最终候选已编译修后 registry，身份见下文。

## 已核验收门禁与剩余范围

本节的初轮非视觉窗口以 `validation-summary.json`、旧 `candidate-manifest.json` 与原始
日志为准；新增正确资源候选/GUI门由后文单列原证明补齐，不回填旧计数或manifest状态。
自动回归、Native 实际运行和 GUI/CUA 分开记录，不把自动 handoff 当作实际 picker 操作。

| 门禁 | 当前结论 | 证据与范围 |
| --- | --- | --- |
| strict CLI/Profile/NativeOutput/CurrentSaved | 已通过本轮自动与 Native 检查 | CLI 初轮 95；两 DTO 修后 Native 生产 codec 4、CLI publication 5 + batch 1；真实显式 author 为 Unsupported5，无 CurrentSaved wire 旁路 |
| Saved closure/metadata/入口与查询纯度 | 已通过本轮 Native 实际 | 六类完整 metadata/main/UI 案例；独立冷开与真正未保存新根两组完整 Current 查询，原 Saved-A 发布后作者状态不变 |
| Saved 标题与当前权限 | 已通过定向自动回归，live wire 范围单列 | Controller 6；Project Saved 3 + Desktop forwarding 1；Native 没有 Settings/title readback 端口，不加私有正文/文件绕行证明 |
| 原 source evidence/安全点与阶段错误 | 已通过本轮自动/实际范围 | Publish 11 含 SourceEvidence 6；Editor delivery 8；实际 no-clobber、overwrite、旧 cursor 冲突4、Pending7 原 ID 后等完成、项目内路径拒绝 |
| 共享D5/GUI handoff | 自动及真实GUI空闲交付已通过 | 原46+1ignored/Controller6/GUI自动9与idle三次独立记录；新增CUA保存后无输入即交付/项目镜像不变 |
| Native 产物与 Cell 读回/无窗口运行 | 已通过本轮实际 | 17 个最终产物（16 Native + 1 Web）；每个 Native 各 inspect/verify/headless120，共 48 次 exit0；不代表视觉、音频或浏览器运行 |
| Native/共享 wasm/静态 | 已通过 | post-shape CLI/Cell 与已签名 GUI 构建；Project/Publish/Editor wasm lib；docs823/format86族89headers/deps/fmt/diff |
| GUI/CUA | 本轮Native保存发布/只读冷开范围已通过 | 正确资源App两次原Popen wait0；真实菜单/保存/idle toast与连接Checked交付同字节；Canvas文字不计通过 |
| 独立QA/阶段交付 | 原有限复核通过；GUI补证由Root独立核对；本轮验收完成 | 原review不重算总数，新增六hash/codesign/PNG/GUI文件证明单列；代码与记录同批独立提交，身份见Git |

## 自动测试、已修缺陷与计数

原非视觉窗口必要成功执行为 **192次、172个不同通过测试名**，保持该窗口原统计。这是有意聚焦复跑/交叉筛选的
执行汇总，不是 192 个互异测试定义：related publication 组与 delivery/codec/GUI 重叠，
SourceEvidence 初轮 6 是 Publish lib 11 子集，未再次加入总数。没有补做全 workspace/
全 Core 重跑；Release lib harness 实际 0 tests，只能证明编译与 harness 可运行。

| 范围 | 已核结果 | 原始日志（均在 artifacts 根目录下） |
| --- | --- | --- |
| CLI 初轮 | 95 passed：32 lib + 10 batch + 17 process + 5 publication + 31 receipt | `logs/test-cli-initial.log` |
| Publish lib | 11 passed，含 SourceEvidence 6 | `logs/test-publish-lib.log`；focused 初轮另存 `logs/test-publish-source-evidence-initial.log` |
| Project Saved/Native forwarding | 3 + 1 passed，包含当前 project.view 的第三个 Saved 回归 | `logs/test-project-saved-authorization-final.log`、`logs/test-project-desktop-authorization-final.log` |
| Editor delivery | 8 passed | `logs/test-editor-delivery-rerun.log` |
| Editor publication 相关组 | 46 passed、1 ignored | `logs/test-editor-publication.log` |
| Controller export/title | 6 passed | `logs/test-editor-controller-export.log` |
| GUI 自动 handoff | 9 passed；不是实际 GUI/CUA | `logs/test-editor-gui-handoff-fixed.log` |
| idle-only 修复后稳定性 | 同一项连续 3 次 passed，约 3.61 / 3.18 / 3.19 秒 | `logs/test-editor-idle-fixed-1.log`、`logs/test-editor-idle-fixed-2.log`、`logs/test-editor-idle-fixed-3.log` |
| Native 严格形状修后 | 4 passed，走生产 decode_envelope | `logs/test-native-publication-shape-after.log` |
| CLI 修后 publication/batch | 5 + 1 passed | `logs/test-cli-publication-post-shape.log`、`logs/test-cli-batch-publication-post-shape.log` |
| Release lib | 0 tests；不记作行为通过 | `logs/test-release-lib.log` |

被忽略的 `runtime_publication_retains_actual_cellfn_and_license_without_editor_descriptor`
需要实际 `CELL_TYPED_PARAMETER_TASK_PACKAGE`；本轮未用合成 guest 冒充，不记作通过。
整合初轮 CLI check 的 25.35 秒只作为编译检查记录，见 `logs/check-cli-initial.log`。

GUI idle 原始证据曾有两次真实 timeout、一次修前通过。修复 Writing 阶段的 Core polling
结构后，才得到上述连续三次通过与 GUI 自动组 9，通过组包含确定性 100 service-turn
不触发 Core read 的回归；没有用重绘、新输入或模拟步掩盖空闲服务问题。

Native 形状问题也保留真实失败：`logs/test-native-publication-shape-before.log` 走生产
`decode_envelope`，规范输入 1 passed，但 profile-map/output-array 两个负例因被受理而
**2 failed**。只对本阶段两个新 DTO 改为 string-only/map-only Visitor 后，修后 4 passed
还包含原始 JSON duplicate path/overwrite 拒绝；不经 Value 去重，也不扩大旧 DTO 修复范围。

初轮 registry `615d463449e838782b23de0aa7984edf0a91c22e680ab8eb962cd41dec07dd46`
及其二进制完整保留为 **pre-shape 历史**。修后 registry 冻结为
`2adb1da31d02aa482b5e3fe81c5ac0e0da9526bcf79a2641c59a38271e9f813e`；精确审计
`logs/check-format-post-shape-freeze.log` 为 86 族/89 headers，无新 family 或宽泛豁免。
最终候选编译这一输入，不能用历史候选或磁盘 registry 文件单独替代编译身份。

## Native 实际保存来源与交付

原非视觉current-candidate窗口记录共 **859次CLI调用**，其中 **818 次 final + supplement**、
41 次历史 rename/cleanup；调用包括只读、等待、明确 ACK 与拒绝，不能称为 859 次作者事务。
完整分类见 `validation-summary.json` 的 records_per_scope 与各原始 JSONL。另有两个边界
probe 和一次 manual local project-info 独立文件捕获，JSONL 加独立捕获合计 **862 次调用**；
上述 859/818 的原分类不变，不能把新三次又计入 JSONL。

`metadata-evidence-verification.json` 后验核对 rename、move、main、create、delete、ui
六类实际案例：未 Save 时 Current metadata/入口/正文已改变，Saved-A 发布仍用原保存根；
显式 Save 后完整冷读 Current inventory 与完整 Saved 相同。每组包保存完整 manifest 和所有
fixture decoded chunks，并核 stored/decoded 长度与 SHA。rename/move 的 runtime 包可能
字节完全相同，因为运行包不保留这些编辑 metadata；该结论由原完整来源 metadata/回执
证明，不能仅凭 package SHA 相同断言查询纯度或 metadata 未变。

两组补证各有明确作用：

- `create-root-purity-proof.json` 是已保存新 main 的独立冷开，完整 Current/Saved 查询与发布前后 clean 状态一致，PR4/cursor0。
- `create-dirty-root-purity-proof.json` 使用另一独立项目/作者 ID，真正未保存的新 selected root 与 ALL Current assets 在原 Saved-A 发布前后均完整查询；PR3/cursor4、saved_through0、recovery_synced4、unpublished=true/fully_published=false 保持，随后显式 Save 到 PR4，clean close exit0。它补足未保存新根范围，不能拿前一个冷开 case 代替。

live wire 没有通用 prepare 前 Undo/history 查询口；本轮只断言捕获的完整查询、cursor/PR、
原 Accepted 历史及正式代码回归所证明的边界，不将它扩写成任意远端完整历史快照比较。
Native 也没有 Settings/title readback 口，未绕过到 raw 作者 JSON/私有文件；同 Session
保存标题更新与 dirty 标题隔离由真实 Controller 6 项覆盖，未来 lifecycle/readback 缺口另列。

`delivery-cases-summary.json` 记录实际默认 no-clobber exit1 且 sentinel 原字节保持；显式
覆盖成功；同 Host 旧 cursor 为 revision_conflict/exit4。`--no-wait` 的客户端以 Pending7
退出后，新客户端等待同一个原 operation，得到原完成包；没有重发 publish 或刷新 context。
项目内 output 实际拒绝 exit1。`local-readonly-proof.json` 证明 CurrentSaved 本地调用前后
项目文件 SHA 保持；显式 `--source author` 是 Unsupported5，不是 malformed input2。
这些原始 QA 错误预期和诊断均保留，未伪造成功或对未知写做重放。

两个最终边界 probe 未改产品源码：`probes/nondirectory-parent-proof.json` 将普通文件作为
output parent，实际 stage 遇 ENOTDIR(20)/exit1，保留 build completed/report 与
delivered=false；原项目和 parent 文件字节保持、无输出。
`probes/no-suffix-project-proof.json` 则由正式 Provider 在 validate 时以
invalid_request/exit2 拒绝非 `.cell` workspace，因此按条件没有派发 publish、没有输出，
不将该例称作 staging 已验证或发明无后缀项目的兼容能力。

原非视觉窗口最终 **17个成功产物：16 Native + 1 Web**，包括 baseline、六类 metadata/UI 的 12 个、
冷开新根、未保存新根、显式覆盖及原 disconnected operation；另有一个历史 rename 产物
保留但不算 final。16 个 Native 分别用最终 Cell 执行 inspect、verify、headless --ticks120，
**16 + 16 + 16 = 48 次均 exit0**。QA 完整解析器只读取实际 Scene/UI fixture 的 JSON chunks，
核固定 header/schema/codec 白名单与全量长度/hash；正式领域 DTO/引用验证仍由 Cell
`--verify` 完成。Web profile 构建不等于浏览器运行，headless120 不等于画面/声音验收。

共有 12 个 C5a server，10 个捕获到正常 session_stopped/exit0。另两个旧 QA Python parent
wrapper 因错误预期中断，原 Save/Close 已 completed、PID 已不存在，但原进程 exit 未捕获；
以fresh writer冷开与close0补证，**不回填旧exit**。该非视觉窗口无存活server；当时C4
只读GUI PID21438不在其清理结论中。其后C4c另由正式阶段记录核退PID/endpoint并保旧
exit未知，C5a新增GUI两个原Popen exit0及额外空QA unknown也分别见后文。

## 原非视觉候选身份与静态窗口

原 `candidate-manifest.json` 在非视觉构建窗口核2496项输入、mismatches=[]。
编译使用上述 post-shape registry；以下 SHA/尺寸绑定本轮实际 CLI/Cell 调用和已签名 App，
私有 snapshot HEAD 本身不能表示这些未提交变更已验收提交。

| 候选 | SHA-256 | 字节 |
| --- | --- | --- |
| `candidate/bin/cell_editor_cli` | `d45dece9aaf6148b7a1cf39e2863ed1f3e8107aa485b47ddef689e2044d8d017` | 202445376 |
| `candidate/bin/cell` | `e1761da21c9232c65d6275ec47ffd014f5c80a68b061c2714ad7ba2f63ea3990` | 206227288 |
| `app-bundles/Cell Editor.app/Contents/MacOS/cell_editor_desktop` | `51c9b5d29f54007955e9099cd6092d62cc55c3bdd299321ae636287781c552aa` | 392900640 |
| 同 App 的 `Contents/Helpers/cell-function-runner` | `a88e6e810c66bcf391a3dd244f30eb9f22c1b3b432daf1b62ffc2a272d76a57c` | 37047264 |

Native build 日志 `logs/build-candidate-post-shape.log`，App bundle ID
`dev.cell.cli.c5a.qa`，签名校验见 `logs/codesign-editor-final.log`。

最终静态汇总为 docs **823**、format **86 族/89 headers**、deps/fmt/diff 全通过。
共享检查 `cargo check --locked -p cell_project -p cell_publish -p cell_editor --lib --target
wasm32-unknown-unknown` 通过。环境检查实际实体化 82 项，剩余 812 个 baseline LFS pointers，
原命令 exit1；未全量拉取 LFS，不将该环境检查记作全通过。C4b 的可选 Editor
no-default-features 基线 source-profile 两错本轮未重复，也不声称修复或该 profile 已通过。

该旧候选当时只是built/signed、GUI尚未启动；锁屏与未验收是那个时点事实。后续首次
真实启动exit101、重建正确资源及GUI门的完成如下文，旧manifest/旧snapshot不回填。
C4c也已在自己的阶段完成作者/Inspector重开并提交f75fe4ba，不把C5a补证移作旧C4结果。

独立 Core reviewer 的 `independent-final-qa-review.json` 结论为
**pass_with_explicit_limits**：以标准库只读独立断言 archived 原始 JSON/完整 package bytes，
不导入原 QA harness、不再次执行产品。覆盖六类确切 metadata/保存前后 inventory、原包
完整 chunks、冷开与未保存新根各 5 份完整查询、同一个 Pending 原 operation、交付拒绝/
overwrite/只读字节与原未知 exit；独立核对 16 条产物路径及完整 TRS、owner/component
引用与 Native/Web UI Label 的确切 name/text/visibility。该有限复核没有重算全局测试/
产物总数，也没有证明 GUI/浏览器、Native title wire、任意 prepare 前完整 Undo 长度。

## 正确资源新候选与旧GUI失败

锁屏解除后的旧App首次真实启动panic/exit101，`gui-live/exit.json` 与
`gui-live/embedded-icon-cache-failure.json`保留原错误：embedded app icon Invalid PNG
signature。Root在该旧二进制找到130B Git LFS pointer，当前源DARK_PNG却是有效64184B
PNG，不能把源码已实体化等同旧产物已正确嵌入。之后只清cell_icons与五个下游package，
沿原源/锁文件重建、重新绑定helper pin和签名，没有UI业务源码修复。

正确资源候选在 `source-icons-fixed-candidate/candidate-manifest.json`：2496输入/82实体
均drift=[]，registry仍2adb。Root独立核六份交付代码SHA与codesign，完整DARK PNG在新
binary可定位，130B pointer不在该位置；`embedded-icon-proof.json`记录原字节边界，不
把LIGHT未找到完整literal误称已完整嵌入两图。新增icon exact **1 passed**由该候选manifest
单列，旧192/172不改、不盲目重跑或合成新独立总数。

| 正确资源候选 | SHA-256 | 字节 |
| --- | --- | --- |
| signed App main | `5144f7fabf0eba81d7f2c0d182cc2d8009d2c6478e20f87b34aaf775cff1fafa` | 392966320 |
| CLI | `857936a9ab476e10385137b0bda87e3afe8bd884137764ab677e67fbeec7f443` | 202445376 |
| Cell | `b4432e64e53f9808a27627cf7a75ba8d50753991671a529bc84ec3a90b183403` | 205443864 |
| Bridge | `a5321ca558d50e082537588d26d09ff9d6ea72ff6e862c7b2b424181367729ae` | 14527072 |
| App与candidate固定位置两份helper | `7791bdba74fe3253bf4521c4b486fca6cfbcdd2f7c22fbbfc10db06814751b97` | 各37047264 |

新App bundle ID为 `dev.cell.cli.c5a.icons.qa`，helper摘要同原build-time pin。
app metadata的source_binary_sha256仍是签前artifact，不能与signed main直接判摘要冲突。
此candidate manifest的gui_launched=false是打包时点，后续真实GUI proof/退出另列，不能
从该历史字段否认或假造后来执行；旧post-shape四份SHA也不换写成这份新候选。

## 真实GUI菜单、空闲交付与同字节对照

正确资源App的第一轮PID59383以只读项目打开，CUA File菜单选择
“发布已保存项目（Native）…”并在保存对话框选择**新**
`gui-live-fixed/outputs/gui-native.cellapp`。确认Save后停止一切UI输入，Root只用FS观察
交付；没有新焦点/绘帧输入来推动完成。`gui-live-fixed/gui-publication-proof.json`记录
2304B、SHA `1b757a8b5e5243fbdcec5a2cb1702bf8a11538950205ce115d1d1cc0259d572b`，
与新同源CLI LocalSaved控制输出**全字节相等**，项目完整文件镜像before/after相同。
FS poll观察约2.79秒不是GUI wall latency，不把它写成端到端性能值。

Root已view原 `gui-live-fixed/screenshots/gui-native-idle-delivered.png`，底部真实显示
cellapp已发布；`gui-publication-readonly-ui.png` 的Inspector显示 `C5a real factory saved`
和只读，Canvas仍没有文字。该门证明正式GUI菜单/保存对话框、空闲worker交付及Saved
来源，不宣称UI Canvas文字或RuntimeUI渲染效果。

同一新Cell对该GUI包实际执行inspect、verify、headless --ticks120，三次均exit0，原
命令/输出在上述proof的cell_workflow。它们与旧16×3=48窗口分别记录，不以headless120
当视觉/听觉验收。PID59383随后正常CUA CmdQ，Root原Popen真wait0、项目镜像不变，
见 `gui-live-fixed/exit.json`。

该轮正确GUI的automation endpoint路径过长，未能建立Bridge；这是QA路径配置错误，
不是本轮D5交付失败，也不把CUA发布成功冒充当时CLI attach/Bridge已通过。之后另用短
endpoint冷开，原配置错误和App自身直接CUA发布结果都保持原窗口。

## 连接同GUI的Checked发布与冷开退出

第二轮同exact App受控Popen PID60119/startup
`edc9b391-4823-4034-9cfb-b95e1c1cbd13`，使用短endpoint，实际attach与原Checked publish
成功。`gui-connected/connected-publication-proof.json`记录原operation
`84f9d2f8-694e-44c5-b43f-142e9fb37d0c` completed，build/delivery均completed、delivered=true，
同2304B包全字节与前GUI/LocalSaved相等，hash仍为1b757a…；不是只比较report字段或hash。

proof标明readonly=true；正式before/after session status整体相等：fully_published PR4、cursor/saved/recovery
均seq0，无dirty、save_in_flight、publication_uncertain或recovery_required。回执沿原
host/project/session_generation与caller context，未刷新基线；原包与正式状态/文件镜像
证明不以GUI发布产生作者修改。原endpoint_path按proof保留，实际成功，不回填第一轮
SUN_LEN失败为Bridge成功。

CUA只读Inspector冷开原图为 `gui-connected/screenshots/gui-connected-cold-readonly.png`。
之后正常CmdQ、Root持有的原Popen实际wait0、源项目全镜像保持，见
`gui-connected/exit.json`。post-quit盘点曾发现额外空QA PID60200；随后该进程也正常CmdQ，
最终 `gui-connected/final-qa-app-retirement.json` 为target executable processes=[]、
endpoint_remaining=[]。PID60200不是可wait的原Popen，其exitcode保持null/unknown，
不从消失回填0，也不把原60119的wait0套给它。

## 本轮阶段交付与限制

原17产物、862调用、192执行/172不同名、旧两server未知exit保持原非视觉窗口；新增
GUI/Local/Connected包路径、icon1、两原Popen退出与额外unknown分别列，不造去重总数。
原独立QA pass_with_explicit_limits不改成当时已经核GUI；新增GUI/二进制/状态/包证明由
Root逐项独立复核后才补齐。原严格形状/idle失败、旧资源panic、endpoint过长均不删除。

本轮完成的是macOS Saved-main validate/publish、GUI/Headless/可信Local产品装配及
阶段化外部交付范围。Web只证明profile构建，浏览器运行/听觉未验；UI Canvas仍无文字，
不声称RuntimeUI渲染通过；Native title wire缺口仍按旧范围保留，不借C5b新API回填C5a。
C5b/C6仍按各自范围推进，不在本次Docs收口标完成。源码、registry、依赖没有因GUI补证
改变；本记录与C5a阶段delta交由Root基于C4c f75做三方整合、独立中文提交，身份见Git。

本轮GUI文档收口 `logs/check-docs-gui-closeout.log` 为docs823通过，
`logs/check-diff-gui-closeout.log` 通过；registry保持2adb且未改Rust/Cargo/依赖。
正式Root/C5b/C6源码未在本次Docs任务写入，后续三方整合须保留f75真实前序事实。
