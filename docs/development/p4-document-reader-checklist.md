# P4 正式文档消费者接线清单

> 日期：2026-10-29。状态：已批准读取合同/消费者接线清单，实施与运行门待验证；**不表示 P4 完成**。
> 当前基线：`cb2e7972`（含蓝图界面 V3）；本次未复跑旧验收。代表性入口须在接线时重新
> 搜索其实际调用者，不宣称已穷尽 transitive callsite。三条首片见[进展账本](large-document-p4-p6-progress.md)。

2026-10-29 后续[三类生产消费者源码复核](p4-consumer-source-audit.md)已沿CLI/Agent、Run与
资源交换导出追踪正式来源/预算/取消；仅静态准备，不将A0接口片计为生产接线或局部读收益。

统一语义见[文档根读取合同](../architecture/document-root-read-contract.md)。阶段依赖与容量范围见
[大文档实施计划](large-document-authoring-implementation-plan.md)，格式范围见
[ADR-0035](../adr/0035-single-project-format-baseline.md)，canonical Saved 见
[ADR-0036](../adr/0036-canonical-author-documents-and-staged-persistence.md)。
较早审查中“保留外部作者 raw 为 Saved pin”的建议已被 ADR-0036 调整：外部 raw 独立保留，
新 Saved 绑定经领域 canonical 的不可变表示；R2 的精确 canonical Full Saved anchor 已实现，P4-A0 只冻结未来表示映射，不重定义旧 revision。

## 1. 依赖与证据规则

- P3-R1/R2/R3 先形成可运行基线：原接受/完整结果、不可漂移的 Saved anchor、两个真实恢复
  checkpoint、Save tail/Unknown/原 CID 确认；本文不占用共享 Core 或唯一 QA。
- P4-A0 可提前做受限、默认关闭的 Full reader/只读计数与累计作业协议；不增加 writer、格式、
  配额或容量。相关 R4D Blueprint producer/身份/Saved/恢复事实稳定后才进入 A1 生产页，
  不等待无关 UI/Scene。B1 接 R4C 元数据生命周期，B2 逐域接 R4D/E/F，C 随 A1 逐项接线。
- D0/D1 欲开放的领域/拓扑仍依赖 R4E 多 owner/依赖与所有必要消费者，不能将两 owner/
  无依赖首片当作正常项目闭包。GUI/属性/渲染后置；下列 GUI gate 属于 P6-gui 待验行，
  本轮 Core/CLI/Agent、Native 文件与真实 IDB 门独立登记，不因此恢复刷新或 Preview 优化。
- 下列十类每项最终记录精确候选 SHA/文件清单、来源/pin、命令/入口、预算计数、结果、生成物
  和未验证项。所有“应”均为待做验收，接口存在与旧报告不能填成 Passed。
- 局部热读记录触达页/字段/依赖、全文请求/编码次数、逻辑与物理 I/O、CPU/主线程及峰值内存。
  Run/Publish/完整导出可保留明确全源冷物化，单独报告线性成本，不纳入局部收益。

## 2. 十类正式消费者

### 01 Editor 作者视图与 Inspector：局部热读

**文件/入口。** [session_edit.rs](../../project/src/session_edit.rs) 的
`session_author_root_lease/read_component/materialize`、
[ui_author.rs](../../app/cell_editor/src/project_controller/ui_author.rs) 的 UI 刷新/属性命令与 typed
读取、[author_read.rs](../../project/src/author_read.rs) 的完整正文读取。

**已有/差距。** 已有精确内存 root 与每次读取授权；没有据此证明持久页读取或 Inspector 只投影
目标字段。完整 author API 和全字段过滤仍可能物化全文；PreviewDocumentSync 优化继续暂停。

**适配。** 活动图/节点/字段通过原 Port 读取固定 root 的必要页/typed component；不新建 Editor
正文。保留 Input→Draft→一次 Command/Transaction 与完整结果消费；整源复制/导出显式物化。

**Core gate。** 当前支持 producer 的 source/权限/旧 root/累计预算/取消与结果消费；
Full 完整物化计线性成本。**后置 GUI gate。** 正式 UI text/width 与结构用例，Draft 更新/取消零作者变化、确认一次事务，
Undo/Redo、Save/冷开；旧 root/撤权/切换选择/迟到结果不污染新视图，固定可见量下计数可解释。
**Web gate。** 同候选真实 Chrome IDB 的读取/保存恢复与实际 value/page 成本独立验证；
真实 GUI 重复上述交互属后置门，编译不代验。

### 02 CLI / Agent 查询：局部热读

**文件/入口。** [local.rs](../../app/cell_editor_cli/src/local.rs) 的 `LocalTransport` 及
`Request::Query/Discover/ProjectSettings/Catalog` 的 Author/Saved 分派，
[automation/engine.rs](../../app/cell_editor/src/automation/engine/mod.rs) 的 `query_domain/query_projected_domain`，
[session_port.rs](../../project/src/session_port.rs) 的共享查询入口。

**已有/差距。** 已通过正式 Provider/Session 选择来源；协议分页或 projection 不证明底层局部读取。

**适配。** 让 query continuation/结果绑定精确 source、cursor/Saved revision 与预算；按需读取
必要页，不自行解析 CAS/Content。保留完整 SemanticRef、权限、引用与分页终止语义。

**Native gate。** CLI 与 GUI/Agent 读取同根/同字段等价；并发编辑与撤权明确冲突/拒绝；有界分页
最终无漏项，查询失败不重发作者 CID。**Web gate。** 真实 Chrome 内 Agent/共享 Port 查询同样
绑定 source，切换项目/Tab/取消无串页，IDB 页成本与协议响应字节分别留证。

### 03 Run 冻结输入：允许有界全源冷作业

**文件/入口。** [publish/input.rs](../../publish/src/input.rs) 的
`resolve_main/resolve_asset`、`FrozenRunInput`、`RunReadPolicy` 与 `read_payload_at`；
[run_compile.rs](../../app/cell_editor/src/run_compile.rs) 的冻结输入编译消费。

**已有/差距。** ConfirmedAuthor/SavedPublished、完整依赖及精确 pin 已有正式边界；当前
FrozenRunAsset 持完整 bytes，不能称为 root/page 懒读或跨进程 reader pin。

**适配。** 先可使用明确 full materializer，固定入口/依赖闭包/source/pins 与累计 RunInputLimits。
后续若保留 root handle，由同一 Project 解析依赖；不让编译器自行选择 latest。保持读取与运行授权。

**Native gate。** Author 与 Saved 两策略、历史 pin/浮动引用、Save tail、取消启动/编译、源变动
不混版本，运行结果与完整 DTO 基线等价；记录全源成本和 reader 持有时间。
**Web gate。** 真实 Chrome 同输入/结果、取消和超限；长同步 decode/hash/compile 分批或按测量
决定 Worker，不能将 spawn_local 标为后台 CPU。

### 04 Publish 构建：允许有界全源冷作业

**文件/入口。** [publish/build.rs](../../publish/src/build.rs) 的 `build_from_compiled`、
UI/Blueprint/library 完整 bytes 解码，以及同 crate 的冻结输入；输出进入唯一发布链。

**已有/差距。** 当前 compiler 消费完整 DTO；无证据证明所有领域能直接消费页。

**适配。** 第一版显式有预算、可取消 materialize；固定 Saved/允许的 Author 策略及整个依赖
闭包，schema/摘要/关系不因表示变化弱化。后续局部 compiler 为独立优化，不新建 Saved 选择器。

**Native gate。** 同源 Full 与新页表示的发布语义/内容闭包等价，旧 revision anchor 稳定，缺页/
错 pin/超限拒绝，取消不发布部分包，Unknown 仅确认原计划。
**Web gate。** 真实 Chrome 构建/导出实际包并读回验证；记录峰值/主线程与 IDB 实际字节，失败
保持原作者和原 Saved，不将 transaction complete 描述为 fsync。

### 05 发行包 / Player：独立运行格式

**文件/入口。** [release/reader.rs](../../release/src/reader.rs) 的
`ReleaseReader::read_chunk/verify_all`、[release/writer.rs](../../release/src/writer.rs) 的
`encode_package`、[Player](../../player/README.md) 与 [Native Cell](../../app/cell/README.md)。

**已有/差距。** 发行索引/分块与预算已有独立合同；运行包 chunk 不证明可编辑作者页已实现。

**适配。** 发布转换负责把精确作者根导出为完整运行输入，Player 继续读取发行格式；不强迫
Player 依赖 Project 作者 reader，也不将运行包返回成可编辑文档 descriptor。

**Native gate。** 从新根发布的实际包可打开/执行；hash/解压/缺块/未知版本拒绝；与前项精确
source 绑定核对，运行/媒体证据单列。**Web gate。** 同包真实浏览器加载、执行与取消/损坏拒绝；
支持的媒体/运行功能按实际范围记录，不由 reader 单测推断视觉或听觉通过。

### 06 ResourceReadPort / 3D / 音频 / 媒体：精确资源读取

**文件/入口。** [resources/read_port.rs](../../resources/src/read_port.rs) 的
`ResourceReadPort/read_exact`、[project/resource_read.rs](../../project/src/resource_read.rs) 的
`read_resource_blob/read_saved_publication_blob`、[runtime_source.rs](../../resources/src/runtime_source.rs)
的原始媒体 parts/完整组装路径。

**已有/差距。** project/asset/revision/role 与长度/摘要有正式检查；Vec/parts 不是作者 node 页。
read_exact 的身份/长度检查不替代 descriptor 绑定的领域内容证明。

**适配。** 结构描述走精确文档根，二进制沿原 blob/block；保留原字节与 role/pin。按实际需求
增补有界 block/range，不将全部媒体拆成作者页；缓存命中仍验权，媒体准备明确作业 reader 生命周期。

**Native gate。** 同 hash 多 owner/历史 pin、role 混淆/撤权/坏摘要/解压超限均正确，实际模型与
音频准备/释放，计逻辑、物理和驻留峰值。**Web gate。** Chrome/IDB 实读与取消、切换资源后
不交付旧准备结果；播放/视觉/听觉需各自真实证据，不由 metadata 成功替代。

### 07 资源包 / 整源导出：显式闭包冷作业

**文件/入口。** [resource_package_source.rs](../../project/src/resource_package_source.rs) 的
`capture_resource_package_source/ResourcePackageSourceEvidence::verify_current` 与其完整作者/
精确 revision 读取，[package_source_read.rs](../../project/src/package_source_read.rs) 的 Saved 正文入口。

**已有/差距。** 已有来源证据、Author/Saved 策略及 owner/pin 核对；现完整 bytes 比较不是新页闭包。

**适配。** 明确完整 canonical 源导出与封闭资源包/新格式导出动作。覆盖所选根、必要页、媒体
role、依赖及历史 Saved pin；去重对象不去掉 owner 授权。不得隐式混 Author/Saved 或返回 manifest
当正文。只导出产品所选历史范围，不凭本文要求额外导出全部项目历史。

**Native gate。** 导出后在独立新项目按受支持动作导入，语义/身份映射/顺序/精确依赖完整；
原 Saved anchor 与外部 source 原件不变，预算/取消无半包成功。**Web gate。** 实际浏览器导出/
重导入同样验证闭包与坏 pin 拒绝，内存/IDB 实际读量单列；下载成功本身不算内容通过。

### 08 导入 / 新外部内容：原子新内容准入

**文件/入口。** [import_staging.rs](../../project/src/import_staging.rs) 的
`begin_import/stage_import_blob/seal_import/cancel_import`、
[project_import.rs](../../project/src/project_import.rs) 的来源路径/内容校验，正式 Project Command 应用。

**已有/差距。** 已有 ImportRun、字节/块数预算与 sealed staging；不是语义页准入或所有领域新
格式已支持的证明。含 Content 假设的路径须逐条复核可达性，不能目录整体豁免。

**适配。** 原 hash/身份/权限/映射/预算先验证；领域 canonical 后生成新目标 Saved anchor，源
原件不改。复用 staging、no-clobber、原计划/CID/Unknown。拒绝不支持的 kind/version/操作；
不恢复旧项目 reader、history/recovery 转换或旧 capability 升级握手。

**Native gate。** 正式新建/支持源文件及包导入、重名不覆盖、错 owner/循环预算/坏块/取消和
Unknown 故障恢复，原子接受后保存/冷开。**Web gate。** Chrome/IDB 相同内容和故障语义，
导入中止/Tab 生命周期保留正确保护根，不把源数据漏进另一个项目或留下可见部分资产。

### 09 外部编辑 / Content reload：经 Command 接纳

**文件/入口。** [external.rs](../../project/src/external.rs) 的 `DesktopProjectWatcher::poll`、
[external_plan.rs](../../project/src/external_plan.rs) 的源绑定 plan、
[open.rs](../../project/src/open.rs) 的 Desktop reload，Web 对应原 generation/Session 端口。

**已有/差距。** 已有磁盘变化检测与 clean/dirty 分流；当前 Content 假设不能自动推定为新格式
权威。新根与旧 Content 路径的可达操作仍需逐条确认。

**适配。** 明确 Content 若存在是派生输出或显式新来源；变化重新解码/验权/预算/canonical，
审阅绑定原 source 后经 Command 原子接纳，不直接用外来 root descriptor 替换 HEAD。未接通
操作明确 Unsupported，不静默采用 external/latest 建第二 writer。

**Native gate。** 实际外改 clean reload、dirty conflict、旧 plan、校验失败与恢复；接纳一次历史、
拒绝保留已确认作者、Save/冷开正确。**Web gate。** 浏览器以正式支持的外部导入/重载及跨 Tab
generation 流程验同类语义；没有 Native watcher 的平台明确不适用项及替代入口，禁止伪报通过。

### 10 Thumbnail / 资源预览：低优先级精确任务

**文件/入口。** [asset_thumbnails.rs](../../app/cell_editor/src/project_controller/asset_thumbnails.rs) 的
`request_idle_asset_thumbnail/request_asset_thumbnail_cache_lookup/accept_asset_thumbnail_result`、
其 `AssetResourceSnapshot::load_with_cache`，以及原 thumbnail coordinator/cache。

**已有/差距。** 已有 source key、低优先级 OperationContext、缓存检查和资源快照；完整 Catalog/
FULL demand 不证明分页或局部成本，缓存不具授权效力。

**适配。** 任务注册固定文档根与所需媒体 pins，必要目录/资源按预算读；源变化取消旧任务，
迟到结果不装入新根缓存。完成/取消/出错释放 reader。保留现有预览范围，不重启
PreviewDocumentSync/GPU/视觉优化作为此包内容。

**Native gate。** 真正生成及命中缓存两路径的 source/撤权、快速选择与项目关闭、取消、迟到
结果、有限读量；作者/history 不变。**Web gate。** Chrome/IDB 同样核缓存与实际资源读取、
主线程/峰值/任务释放；视觉只判断实际拿到的缩略图，不将性能接线扩大为渲染质量结论。

## 3. 收口与不在本前置中的工作

实施时逐项补调用者覆盖清单，搜索裸 Content/直接 CAS/完整 bytes 的正式可达路径；逐条标
局部 reader、显式全源 materializer、明确 Unsupported 或已不可达的证据。源码关键词命中不等于
违规，可达路径消失也不能只靠整目录 allowlist。保留原 Command/历史/发布/恢复路径。

P4-A0 先 Full reader/源绑定/累计账本及未来表示映射，A1 再 Blueprint 真实页与 Native/IDB
保存重开；B1 单列 Catalog/Folders/Archive 三层根与 retired/墓碑/revision 增长，B2 推广
其它领域，C 从 A1 开始逐消费者闭合。D0 冻结 profile，D1 才按证据开放 5k/10k、2/20/100 MiB
目标行。当前 Blueprint 32 MiB 正文、4 MiB delta、8 MiB 正反 Diff 不变；100 MiB 总项目含
附件与单正文是不同声明。1k 控制、文本/附件/大值、单/多图及稀疏/密集依赖分别计费。
容量仍需相关 R4E 与消费者，完整物化成功不能直接开放其它维度。

P4 reader 接线与 RAM lease 不代表 P5 跨进程/Tab 删除保护已验收；对象可先只增不删。
P5 必须覆盖 reader/SaveFlight/Unknown/import 等根与维护 fence 后才做真实删除；本前置不
新增删除实现或授权。OPFS、pack 按瓶颈另包；Worker 按主线程门选择，不强加为先行条件。
P6-core 与后置 P6-gui 分账，P6-final 需同候选串起上述全部必要门；输入/构建/执行/运行/GUI
收据见[核验工具外围账本](acceptance-candidate-verifier.md)，文档检查、编译、codec 或旧报告不能替代。
