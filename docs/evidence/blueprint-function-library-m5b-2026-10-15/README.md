# 函数库 M5B：App 静态已保存运行发布证据草稿

日期：2026-10-15。状态 **draft**，`phase_commit: null`、`head_verified: false`。静态 publisher **7/7**、正式 Controller **3/3** 已通过；最新constructor修复后第二次完整 App **1159 passed / 0 failed / 50 ignored，367.14s，exit0**。此前1157通过快照、其后的1158/1/50及更早失败原件全部保留。Root原20项M5源码清单保留，另新增当前21项清单纳入recipe-worker测试，不吸收另owner的UI constructor/D4F边界；M4整体结论与兼容升级生命周期待Root分别确认。

## 生产边界

[run_release.rs](../../../app/cell_editor/src/run_release.rs) 走正式 `SavedPublished resolve_main → prepare_run → 同 ProjectRevision SavedOnly export`。允许当前已有 dirty 作者状态，读取最后保存正文，不执行 Save 或作者 Command。编译结果使用组合根的正式 Host 合同、真实类型来源与当前内置精确发行注册；外部实现只做不可变验证，不创建执行批准，不准备 guest、Worker 或 Wasmtime。

保存导出器可能同时带入旧 pin、当前保存镜像及所有权 companion 的引用闭包。publisher 对实际 codec 清单中的**每个函数包版本**，经 Session exact saved document / blob 接口核对 project、PR、asset、revision、kind、hash、长度、引用及完整 content/aux 角色，再执行完整归档、模块、profile、合同、capability 和许可校验。Source 取自已核验的真实保存返回身份；旧 pin 和 current mirror 不互相冒充。必需包与额外包共享 32 包、64 MiB 归档、64 MiB 模块和 4096 合同预算。

实际交付继续复用原 `.cellpack` 的 CELLPKB1/schema1 压缩 codec。`cell.run_release_report` schema1 只用于伴随诊断，不改变资源包格式；输出先核 schema header，以无输出分配的 4 MiB 序列化计数预检后按精确长度分配。报告区分编译所需版本与 codec 额外版本，并明确 path/display/tags 是捕获的当前 Catalog 元数据，不能称作历史路径。

## 已验证范围

最终 Native **7 通过、0 失败、0 忽略**：[原始日志](publisher-native-final.txt)。[精确命令与环境](commands.json)、[测试与输入身份回执](receipt.json)、[首次16项源码SHA](source-sha256.json)与[Root最终20项M5源码SHA](source-final-sha256.json) 一并保留。

- 真实 Project authority 上的已保存主入口通过正式编译，输出正式资源包；dirty 正文保留，PR、历史和状态不变，作者正文读取计数与 Command 计数均为零。
- 缺失保存版本、陈旧 PR、取消失败关闭；文档、引用/Blob 库存、重复版本和来源修订不匹配被拒绝。
- 报告 schema_id/version 错误拒绝；4 MiB 精确边界接受，再多一次写拒绝且计数不增长，整数溢出拒绝。
- 真实冻结 `.cellfn` 作为 type-only 依赖仍完整验证全部模块、许可与保留文件；移除实际许可文件的包被正式验证器拒绝。
- 真实旧 pin 加不同 revision 的 current mirror，在同一资源包中保留三个镜像版本，报告两个确切函数包 Source；两者分别接受完整校验。
- 旧 pin 正常编译、资源包 codec 合法，但额外 current ZIP 已损坏时，完整发布仍拒绝。未伪造 PreparedRunInput、Definition 来源或执行授权。

其中 Native/Web 两个 `LibraryTarget` 均在**同一 Native 测试进程**调用静态发布 API。本目录没有实际 Web/Chrome 进程执行证据，不能称作 Web 执行通过。3 项真实归档测试使用 `--include-ignored` 显式执行，没有 synthetic fallback。

冻结输入 canonical package：`sha256:9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f`；`code/typed.wasm`：`sha256:5ba35a945ace5290d7451b7ca5b52f42c50d26cab6257c4f33f357b5baacbc22`，704190 字节。实际归档 physical SHA256 为 `220576c36b8e721eb477934bf2dad1832b1a757306f7d254f21c0f950639fff7`，206036 字节；canonical 包摘要与物理 ZIP 摘要是不同身份。

## 保留的失败及修正

1. [最初 2 通过、5 失败](publisher-initial-fixture-failures.txt)：Root 首次运行漏传真实包环境，导致 3 项显式 artifact 测试拒绝；2 项普通 fixture 尚未委托新 SavedOnly 同步 `authorize_asset_views`，返回 Unsupported。测试 Port 随后委托同一真实 Authority/Principal，未盲目返回 Ok，生产 permission gate 未放宽。
2. [随后 6 通过、1 失败](publisher-final-first-fixture-magic.txt)：测试错误地把 CELLPKB1 内层标记当作 gzip 文件开头；正式资源包验证已通过。改为核对报告记录的实际包摘要与长度，未修改 codec。
3. 最终 publisher 7 项全部通过。Controller 首次 [0 通过、3 失败](controller-first-fixture-failures.txt) 是 fixture 仅创建 Scene 却没有保存内容版本；补真实正文编辑并显式 Setup Save 后，[3 项全部通过](controller-native-final.txt)，没有削弱 SavedPublished gate。
4. 格式登记首次拒绝未登记报告和未审计序列化边界，随后拒绝非显式 String 的 identity 字段；[首次](format-first-unregistered.txt)、[第二次](format-second-header-type.txt)、[最终通过](format-final.txt) 都保留。最终核验 74 个格式家族、78 个 envelope/codec header 类型。
5. [原 publisher 草稿的文档检查](docs-check.txt) 是当时的记录，不能视为本次扩展后的全库检查；本次仅做不调用 Cargo 的静态文档/摘要/空白检查。构建日志保留已有 macOS linker 的 `__eh_frame` compact-unwind 大小警告。

## Controller 与正式菜单交接

[Controller 原始命令/环境回执](original-records/parent-and-scene-receipt.json) 同时包含其它 Scene 专项；本阶段只纳入其中的三个 `run_release_export_tests`，不把另外 11 项算成 publisher 验收。最终 **3 passed / 0 failed / 0 ignored，1.16s**：

- 在真实 dirty 主入口上分别请求 Native/Web 目标，输出包经正式 codec 校验，PR、history、cursor、Catalog 与作者正文均不改变；包只取出一次。
- 真实发布结果在跨 ProjectId 切换后，不进入新项目文件保存交接。
- 即使 ProjectId 相同，换成真实独立只读 Session 后也拒绝旧结果。

菜单 XML 的“文件 → 导出已保存运行包 → Native… / Web…”映射到两个正式 `CellEditorCommand`，再调用 `ProjectController::export_saved_run_package`。任务回包同时核 ProjectId 与 Session pointer，成功字节进入原 `package_export`，由 UI 原 `package_picker.save` 处理 Native 外部路径保存或 Web 下载。Controller 和 UI 都有各自的任务/保存器互斥检查。具体源码、predicate 与登记对应见 [源码路由审计](source-route-audit.md)。

源码路由存在且相关 lib tests 已编译，不能替代实际窗口点击、保存文件、下载、重开或离线执行。伴随报告当前在内部生成并验证；GUI 交接提供 `.cellpack` 字节，没有单独报告下载或独立可执行发行包的完成证据。

## profile 与格式登记

静态 publisher 与正式 Task dispatch 共用 `supports_release_profile`。两个目标均只精确接受 `cell.scalar.v1`、`cell.buffer.v1`、`cell.typed.v1`，未知字符串拒绝，不按前缀或 ABI 版本推定支持。实际 dispatch 还独立核 abi_version=1、绑定 profile 与实际 module section 一致等证据。静态核验不会创建执行授权或运行 guest。

`cell.run_release_report` schema 1 已在格式登记中列明 owner、identity/version 字段、codec、encode-only policy 和两次 `to_writer_pretty` 边界审计；4 MiB 无输出分配计数通过后才按精确长度分配。交付包继续复用原 CELLPKB1/schema 1 `.cellpack`，不是新 author/import 信封。格式完整来源见 [登记文件](../../../docs/architecture/format-baseline-registry.json)。

## 完整 App 最终通过与保留的失败历史

先前第四次完整 App **1157 passed / 0 failed / 50 ignored，422.60s，exit0**：[原始日志](full-app/default-final-fourth.log.txt)、[source-before/command](full-app/default-final-fourth-source-before.json)、[终态回执](full-app/default-final-fourth-result.json)。首次1155/2/50、第二与第三次各1156/1/50完整原件及四项 focused 测试修正均保留，见 [六轮复核报告](full-app-review.md)。后三项涉及真实 writer barrier或测试观测/setup 边界，明确保留原错误未完全复现的限制，不把所有失败一律归因 autosave。

Root 实际 FileSetMain/Save 后导出两种 target包、Native新项目导入/重新批准/冷缓存运行与 Web既有GUI导入编辑/冷reload复跑，见 [M5C GUI 发布证据](../blueprint-function-library-m5c-gui-release-2026-10-15/README.md)。Native/Web 两包均260601字节、SHA256 `482801deee6870236dcc05f8b97d00380b2be084ce9d7951240fe182b9f71def`，独立只读字节审计151项通过。

原 Controller/lib tests 不能单独当成GUI；现在的GUI结论来自独立实际图像/运行/查询原件。完整 App仍有50项ignored。Native新进程/环境/user-data隔离不等于OS断网；Web `CDP offline=true`连loopback Worker也阻断的失败原件保留，不宣称airplane可reload。Web允许的形态为完整本地静态服务；[M5C所收recipe/inventory/HTTP重放](../blueprint-function-library-m5c-gui-release-2026-10-15/README.md)已记录45静态检查与11文件真实GET通过。M4总完成与M5最终阶段提交仍由Root核对。

## 证据复制与身份

原生成物目录完整路径为 [/Volumes/App/codex/cell/blueprint-function-library/m5](/Volumes/App/codex/cell/blueprint-function-library/m5)，本次文档整合生成物位于 [/Volumes/App/codex/cell/blueprint-function-library/m5b](/Volumes/App/codex/cell/blueprint-function-library/m5b)。[日志复制清单](log-copy-manifest.json) 逐份记录原绝对路径、原始 SHA256 与末尾空白规范化后的副本 SHA256；原 combined stdout/stderr 不伪拆成两个独立流。

初始仅两源码文件的 [receipt](original-records/publisher-first-draft-receipt.json)、[命令](original-records/publisher-first-draft-commands.json) 和 [源码摘要](original-records/publisher-first-draft-source-sha256.json) 均保留。扩展后的 [源码身份](source-identity.json) 对比 publisher/Controller 原 receipt 与 full App 前置记录；首次整合的16 个选定文件中，full App 第一轮原记录涵盖的 13 个文件当时逐份相等。其余三个既有常量/保存器来源只作当前核对，未冒充原运行单独记录。该清单不是整个 dirty tree 的通过证明。

最新整理校验见 [final-doc-check.txt](final-doc-check.txt) 与 [M5C verification](../blueprint-function-library-m5c-gui-release-2026-10-15/evidence-verification.json)：7份Markdown、JSON、63项原件/副本SHA、11个实际dist文件及空白检查通过；未运行Cargo或完整 `check_docs`。前次 [draft-doc-check.txt](draft-doc-check.txt) 保留为历史整理结果。

## Root 集成复核

Root 已逐项读取发布器、精确 Source/归档校验与 Controller 原会话过滤入口。
[最终来源快照](source-final-sha256.json) 补入四份调用方测试及本轮旧基线后的小范围观测窗口修正；
历史 source-sha256 继续保留采样时含义。
[App wasm all-targets](app-wasm-alltargets-final.txt) 在 Query 修复之后通过，21.65s；
其后发现的 UI 公开构造合同摘要缺陷按独立边界修复，不把本条反向称为后续源码门禁。

后续浏览器实际落地Web包与download事件超时/混合操作归属限制见 [M5C补充](../blueprint-function-library-m5c-gui-release-2026-10-15/README.md)。第四次full后发现的constructor摘要限额问题已由另owner修补；其后首次full1158/1/50、recipe-worker仅测试准备修正、再full1159/0/50均已收原件。1157不再作为最新App门；UI修补/D4F GUI与完整M4结论另有owner。

最新1159 full的 [log](full-app/constructor-final-second.log.txt)、[source-before/command](full-app/constructor-final-second-source-before.json)、[exit0](full-app/constructor-final-second-result.json) 均保留；recipe-worker先前唯一失败原件和测试源前后SHA见六轮报告。后续wasm all-targets终态也已由Root session2167收为exit0，12.73s；[原始警告完整日志](app-wasm-constructor-final.txt)保留，不由App lib通过推断。

后继constructor构建的Web静态身份已在 [M5C刷新库存](../blueprint-function-library-m5c-gui-release-2026-10-15/README.md) 另收：11文件230326384字节、65静态检查及11文件真实HTTP重放通过；旧库存/旧dist完整保留，不套用旧WASM SHA。

最新文档核验见 [constructor-final-doc-verification.json](constructor-final-doc-verification.json)：83项副本SHA、20项Root选定源码、7份Markdown、当前与归档Web dist各11文件、JSON及空白检查通过；全程未Cargo或改源码。

当前M5选定源码21项见 [source-final-current.json](source-final-current.json)：原Root20路径加recipe-worker测试；该测试前后SHA与正式范围在清单单列，不称为全部构建源码。M5C同样携带这份21项来源；Native missing/restore实际GUI仍由owner收证，不提前关闭M5。

## Root 提交前原件与副本核对

日志副本仅移除文件末尾多余空白行；原始运行文件保持原样。
[规范记录](root-terminal-log-normalization.json)与各copy manifest分别保留原件及当前副本SHA。
历史自检是当时快照；本次依当前副本重新核对，不改变任何测试结果。
