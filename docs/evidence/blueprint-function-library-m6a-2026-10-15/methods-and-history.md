# M6A 测试方法、历史失败与来源解释

> 历史分批记录：其中draft/pending/拒绝是该时点状态。当前M6A通过结论见 [最终v3验收](final-v3-acceptance.md)；原失败与误判原件不倒写。

本页整理已有原件，不执行新测试、不修改source/guest/profile。当前状态以 [receipt](receipt.json) 与各owner manifest的原始采样时点为准，不把源树HEAD当通过的提交。

## Definition：静态合同而非执行器

[原README文本](definition/README.md.txt)与[manifest](definition/manifest.json)保留命令、五源SHA和117Native/10Chrome结果。验证默认Propagate的旧JSON不变，未知/null/重复/额外字段拒绝；CaptureBusiness只在Compute Task且errors非空可选；exec/completed与真实成功PortId维持，追加failed Flow及三个宿主String PortId。

碰撞private unit直接向生产guard提供冲突PortId，不声称找到真实UUIDv5碰撞；普通514动态口与capture518、whole Definition预算未放宽。全Native含旧数值/复合/标量黄金，Chrome9+1是测试Rust WASM中的同一合同，不执行外部guest或产品编辑器UI。

[早期只读Core/Runtime/compiler审计](definition/core-runtime-compiler-audit.md.txt)及[其源摘要](definition/core-runtime-compiler-audit-source.json)保留手写nested wrong-kind和隐式last_value返回等观察；它描述发现当时的链路与尚待实测边界，不能拿其“未关闭”段代替后继真实结果。晚修的Core10与Runtime8已进入Root all-targets437原件，本阶段最终整合状态仍待总门。owner稍后追加审计原件，另收 [late审计](definition/core-runtime-compiler-audit-late.md.txt) 与 [late源摘要](definition/core-runtime-compiler-audit-source-late.json)，保留首次版本而不倒写其时间点。

## Compiler：实际作者入口与共同Core分支分析

[原validation文本](compiler/validation.md.txt)列出十种实际BlueprintProjectAdapter Definition、真实声明的Builtin Task目录与完整compile_definition路径。成功/失败数据经pure节点、其它entry绕过、合流、循环均复用Core唯一分支可用性分析，没有第二套Editor支配规则。有输出entry必须completed/failed都显式typed Return，零输出Handler保留原政策。

原始历史分别保留：

- [native-compile-first](compiler/native-compile-first.log.txt)：其它切片字段未接齐，未执行测试；候选error_mode后来保原值，没有用Propagate替换丢字段。
- [native-compile-second](compiler/native-compile-second.log.txt)：Core helper写入中间态，owner要求暂停。
- [native-first](compiler/native-first.log.txt)：8项fixture全在库业务错误namespace门失败；仅改合法namespaced测试码，未改校验。
- [native-second](compiler/native-second.log.txt) / [chrome-first](compiler/chrome-first.log.txt)：早候选8项通过，尚无后加implicit-return两项门。
- [native-final](compiler/native-final.log.txt)：8/2，新增两个fixture错误复用main_event_graph而被正式图隔离门拒绝，仅修独立main/callable图。
- [native-third](compiler/native-third.log.txt) / [chrome-final](compiler/chrome-final.log.txt)：实际最终10/10。

[source-before-final-native](compiler/source-before-final-native.json)对应之前失败fixture轮次；[source-after-native-before-chrome](compiler/source-after-native-before-chrome.json)记录最终Native10后、Chrome10前的八条源，Chrome后重读相等。保留原文件名及含义，不混时点。

## Frontend：retained EUI，尚非真实窗口

[最终命令](frontend/focused-final-second-command.json)携四文件源码SHA、locked/offline argv与显式TMPDIR。六项覆盖资格、连续选择/取消零queue、一次typed确认、Busy/临时context缺失/旧revision、正式NeedsRebind拒绝与提交后取消仍保pending receipt。无需虚构node或pin预览，作者实际handoff才显示新口；Hint明确code/message/field。

[首次编译](frontend/focused-first.stderr.txt)是fixture对Result/graph_mut接口的错误假设；[第二轮](frontend/focused-second.stderr.txt)为fixture缺业务错误库前缀；[第三轮](frontend/focused-third.stderr.txt)是新XML把Select直接置于exact slot-height被EUI LegacyIntrinsic门拒绝，改用现有SizeBox包裹。[第四轮](frontend/focused-fourth.stdout.txt)六项先过。

随后保留真实[Busy取消红0/1](frontend/busy-cancel-red.stdout.txt)/[stderr](frontend/busy-cancel-red.stderr.txt)：临时无snapshot时本地Cancel被早退吞掉。修本地取消先于author admission后，[green1/1](frontend/busy-cancel-green.stdout.txt)通过，原Command/receipt不取消。新增Draft期间其它控件只读/晚到text保原lease后，[focused-final](frontend/focused-final.stderr.txt)暴露row可变借用后的E0502；把纯editable flag前移，最终[final-second6/6](frontend/focused-final-second.stdout.txt)通过。没有把fixture错误当生产缺陷，也没有把真实Cancel缺陷删掉。

## App：三个原profile的真实guest与原队列背压

[原报告](app/actual-validation.txt)、[精确命令](app/commands.txt)、[artifact manifest](app/artifact-manifest.json)明确Native正式Command与保存冷重开，及真实Chrome App-linked方法。Scalar fail的code/message/field接到三个真实Print；pair7成功7/14，i64MAX走声明integer_overflow而不执行成功Print；Propagate仍fault。运行前后比较Graph/DocumentRevision/ProjectRevision/dirty。

Buffer原包gunzip捕获codec业务错误，成功压缩/解压的FIFO满保原ticket、copy/staging/retained与sealed输出；3次drain不退款/重提，恢复后原to_utf8/Print一次。Typed原包transform的range失败只发三String，不发布Samples/maximum；成功完整tuple在背压中保至少36MiB peak与原ticket/seal，恢复后数据正确并回收计费。实际执行grant撤销仍Permission fault。

Native负向是合法声明A、实际返回未声明B的等长内存WASM vector，或非法UTF8；分别严格Protocol/cell.sdk.undeclared_error与Output/cell.sdk.invalid_output，fault无failed continuation。它们不改三个正向原包、不重封ABI。App单一Chrome async包含三profile共11次实际调用，计**1个通过用例**。

Chrome使用WBT正常静态服务，[harness-source](app/chrome/harness-source.json)记录production runner/worker逐字节源SHA；[package copies](app/chrome/fixture-package-copies.json)记录原包同字节拷贝。测试仪器沿原worker_diagnostic临时使用同Realm native Worker constructor，结束恢复；产品runner/worker/validator/guest及截止不改。不能隐去该测试方法，也不能把它写成Promise假回执。

[strip receipt](app/chrome/app-m6a-tests-stripped.strip-receipt.json)记录仅删除App测试WASM的.debug_* custom sections，约1.46GiB降170821017字节，标准section与guest bytes不改；这是App测试二进制，不是重封外部guest。本目录保留[脚本](app/strip-debug.py)、receipt和[工具版本](app/chrome/tool-versions.json)，不复制巨型WASM/Native binary/build。

App历史：native-first Core WIP缺符号、native-second Box收集编译误用、native-third7/1缺失败显式Return的非法fixture、后负向把两种系统错误当同kind的断言、frontend并行E0502均原样保留。最终负向改为各自精确kind+code，不改生产错误分类。[最终统一8项](app/native-frozen-binary.log.txt)是精确test binary直接执行，非拿之前分组数量拼总数。[Chrome actual-first](app/chrome/actual-first.log.txt)是0passed/1ignored；只有[include-ignored实际运行](app/chrome/actual-include-ignored.log.txt)计通过。

## Runtime与后继Core/Runtime总门

原六项从真实RunSession/HostTask队列验证pause、FIFO、stop/owner退役、late receipt、系统与未声明错误、Propagate，Host响应受控，不据此声称运行了外部guest。早期missing helper/PortId编译错误与namespace/retryable非法fixture均保留在runtime原日志，最终原6Native/6Chrome通过只指当时六项。

新增[budget-red0/1](runtime/runtime-capture-budget-red.log.txt)确实未得到期望的structured library Budget错误，属于应修的生产分类链，不当作无效fixture跳过。Root后续[Native8](runtime/runtime-capture-final-native.log.txt)、[实际Chrome8](runtime/runtime-capture-final-chrome.log.txt)均通过，新增budget及仅精确内部预算错误映射的两门包含在内。

[Core+Runtime all-targets](runtime/core-runtime-alltargets.log.txt)独立数结果为212+7+1+5+212=437，failed/ignored均0，另一个样例0不加通过数；Core capture_tests十项与Runtime capture八项名字实际存在于本log。它们是该437的子集，不再叠加。Root [JSON记录](runtime/core-runtime-alltargets.json)提供locked/offline精确命令、环境与watched源前后SHA。

三份后继Root记录的before/after各自相等；Runtime Native之后仅Core测试文件变更一项live漂移，Core四生产文件graph/invocation/library/program仍相等；Chrome及all-targets在当次整理live对照无漂移。选定watched范围不是整个仓库，Project/作者/GUI/最终整合还在继续，因此不能宣称当前source全部冻结。

## Core晚修独立focused来源

[最终receipt](core/receipt-final.json)与[六文件manifest](core/owned-source-sha256-final.json)对应structured-budget-final的[Native10](core/native-structured-budget-final.log.txt)和[实际Chrome10](core/chrome-structured-budget-final.log.txt)。前9项Chrome不是最终预算修复源的验证；全部早日志保持原件。首次PreparedProgram构造接口编译误用，以及8/128byte预算先拒绝setup Value的两轮fixture失败，只描述其实际结果；最终在真实resume边界测试早晚Budget归因、无partial error outputs和无重跑。

[实现review](core/implementation-review-final.md.txt)登记完整Return schema、legacy wrongkind/隐式return拒绝、共同分支可用性以及先预检再分配的结构/工作量预算。Core测试不运行外部算法；与Root runtime预算红和后继8项另立来源，也不把focused数量再加进437。

## Project Noop与saved-only闭环

[最终manifest](project-noop/manifest.json)、[validation](project-noop/validation.md.txt)与[独立review](project-noop/review-final.md.txt)对应最终九文件及34 targeted通过。领域opt-in默认关闭，权限、完整request/target、真实正文及source relation先检查，双空Diff后仍需领域严格proof。正式no-op返回Validated或AcceptedInSession且保原cursor，不推进历史、revision、seq、allocator、dirty或恢复/保存；真实空Diff mutation继续原流程。review冻结实际候选与原fence，apply不重跑reducer。

独立审计发现saved-only无WorkingCopy路径丢失proof分类，owner窄修为私有进程内marker，普通与恢复构造为false，getter另核空operations与正反changes。新增回归先正式SaveAll、读真实Blob并核摘要，再用同catalog和精确Blob建立新Storage合法冷Session；direct/review在seq MAX均保无WorkingCopy及所有原状态。[history-final-v2](project-noop/native-history-final-v2.log.txt)12项、[review-final-v2](project-noop/native-review-final-v2.log.txt)9项、[prepared-final](project-noop/native-prepared-final.log.txt)13项才是最终34。

首次冷fixture误用MemoryStorage Clone、次轮在已published Storage上Session::create被正式拒绝，原件保留。`native-review-final`错误module filter只跑0项，未计通过。[旧Project all-targets](root-final/project-alltargets-default.log.txt)虽有多组局部通过，但[中断note](root-final/project-alltargets-default-interruption-note.json)明确晚修后Root SIGINT，exit -2、source_equal=false，不作完整最终门。原JSON内log_sha256与实际raw最终字节不匹配，两者均原样保留；FSmtime显示log比JSON晚约0.68s，仅记录差异而不推断原因，准确双SHA见[记录核验](root-final/record-verification.json)。新[default library196](root-final/project-final-default-lib.log.txt)和[memory-first285](root-final/project-final-memory-lib.log.txt)各自完整exit0、source_equal=true；当次live对照watched107文件相等，具体范围见[记录核验](root-final/record-verification.json)。

新增Noop字段不新增序列化字段或保存/recovery格式；Editor proof delta的私有序列化与格式登记由作者owner/Root审查。此处不另造wire/schema，也不将Project fake-domain冷状态测试写成实际Blueprint产品GUI重开。作者晚修前9默认/9memory/9Chrome只在原独立review中作为历史观察，最终Project后的27项由后继正式原件关闭，见下节。

## 作者最终Project后的27项重跑

[最终receipt](author-final/final-project-receipt.json)、[manifest](author-final/final-project-manifest.json)和[后继说明](author-final/final-project-validation.md.txt)是前述历史候选之后的正式终态。三组实际命令均为blueprint_editor/ui_editor/scene_editor同一 `library_error_mode_authoring` target；默认Native9、三个host显式memory-first Native9、三个host显式memory-first实际Chrome9，各由Blueprint6/ScenePrefab2/UI1组成，failed/ignored/filtered均0。Chrome有三个实际headless harness，没有运行default Chrome。

每组单独保留argv/env、log SHA与33文件before/after；三组map相互也全等，其中作者24仍等原freeze、Project9等最终source-final；没有在本次rerun中改源码。[旧authoring-validation](author-final/authoring-validation.md.txt)末尾“Project晚修尚待复跑”是当时历史，被final-project后继原件关闭，不倒写旧报告。全部早编译/fixture/overlay/no-op失败、旧候选9×3与0 test/采样日志保持原件，不能把旧通过反推为晚修后源。

同模式零history/cursor/revision与真正切换Applied/Accepted严格区分，实际Session连failed/code后关闭拒绝、UndoRedo、断线关闭、保存冷重开均由正式作者集成测试覆盖。此组从WorkingCopy开始，不冒充saved-only无WorkingCopy回归（后者由Project34单独证明），也不是App GUI或真实外部guest验收。

## Native/Web产品构建及未完成窗口项

[native-package](root-final/native-package.json)的实际argv是cargo check，即使exit0也不是打包；[标签note](root-final/native-package-label-note.json)保留该事实。真正[Native bundle](root-final/native-bundle-build.json)运行package_macos_app.py、exit0、107.35s，原log包含stage签名与Cell Editor.app输出，watched741文件前后相等。此处不复制巨型app，也不宣称窗口已验。

Web第一次[NO_COLOR=1](root-final/web-bundle-build.log.txt)在参数解析时exit2；第二次[原log](root-final/web-bundle-build-second.log.txt)实际Cargo wasm已编译，但离线找不到wasm-bindgen0.2.128，pipeline exit1。第三次仅把现有准确CLI目录放入PATH，[trunk --offline --locked](root-final/web-bundle-build-third.json)exit0、26.82s，watched742文件前后相等，未升级工具链或下载依赖。三次独立保留；构建成功不推导Chrome产品GUI成功。完整App门尚待Root终态；窗口后继采集见candidate小节，最终产品复跑仍pending。

## 实际Bridge与GUI候选的后继更正

[observation-and-correction](gui-candidate/observation-and-correction.json)逐项登记Root操作报告和本整理独立复核边界。`native-bridge-same-mode`的start/wait只包含Bridge回执，没有原CLI request参数；“同模式”操作归属来自Root执行报告，不伪称从回执重建参数。review本身可独立读取到空semantic diff却提议doc9→10/dirty，且只有prepared token，尚未apply；因此未通过正式产品no-op门。

Root曾推断产品较旧，此后owner指出Native产品构建在06:44，晚于Project final manifest06:42。整理直接比较Native build watched输入与Project最终九源，全部精确相等；旧产品推断已证伪，保留其历史而不按该理由豁免实际Bridge缺口。此前Project34/default196/memory285和作者27的通过仍只证明对应路径与快照，不覆盖这个新实际产品prepare异常。

[业务捕获输出截图](gui-candidate/native-bridge-capture-output.png)已独立目视，failed flow及error-message线进入Print，输出行Run3001cb74ec23与[settled](gui-candidate/native-capture-settled-wait.json)完整Run相符；completed、diagnostics空、0fault/0tasks/0waiting、author_history_changed=false。截图同时保留此前grant拒绝及audio underrun warning，不隐藏环境信息。Guard关闭捕获的正式prepare failed/invalid_request/NeedsRebind；完整before/after Query result全等。所有这些GUI材料均为candidate，等待Bridge缺口和Escape/Activated可见状态修复后最终产品复跑。

源码仍在窄修，旧source快照的live对照只代表其标注采样时点。本次另记最新live漂移，不把预期后继修改当作旧运行源码被覆盖，也不宣称当前全部source冻结。

## 审核入口

[manifest](manifest.json)逐原件记绝对Q路径与原/副本双SHA；[source snapshots](source-snapshots.json)区分owner记录与live观察；[receipt](receipt.json)保留当前pending。[输入身份](inputs/package-identities.json)将物理ZIP、canonical包与WASM module摘要分开。原始报告文本中的source行号只作为历史原件，本文可点击repo内链接均相对路径且不带行号。
