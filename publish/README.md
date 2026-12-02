# Cell Publish

`cell_publish` 是制作侧唯一的冻结读取、正式编译与发行构建服务，不依赖 Player 或 App，
不创建运行授权、不执行 VM 或函数，不拥有作者状态与写入历史。

- `input`：已确认作者映像或确切已保存版本的完整闭包、预算、来源身份、读阶段重试和迟到基线校验。
- `catalog`：从冻结确切函数包读取静态合同；不注册或执行实现。
- `compile`：纯编译器及领域 Adapter 的组装、共享行为/接口/类型/绑定校验、闭包预算和中立试跑选择。
- `legacy_release`：原有 `.cellpack` 已保存资源交换与派生报告，保留原语义。

App 的 `PreparedRunInput` 只是 `CompiledRunInput` 的包装，额外拥有会话函数执行准备、场景准备
与编辑器试跑上下文；这些不进入公共编译输出。设备无关 `TrialSelection` 保留 Project、Asset、
作者 Revision、Definition、Graph 与选中节点的完整来源校验，仍使用唯一 compile 内部路径。
`FrozenAssetKey` 与 `RunEntryKind` 分别重导出中立资源模块类型，避免与 Player 重复定义身份。

Host、builtin catalog、实际builtin检查和目标函数profile支持由组合根以只读合同注入。
制作侧首期复用现有 editor 领域 Adapter，独立运行器不依赖本包。

制作服务已提供 `.cellapp` 编码、领域验证、完整读回及显式动态集合；独立 Cell 使用同一发行格式加载。
`.cellpack` 的兼容资源交换导出保持独立，容器或单包测试通过不替代 P4 产品验收。
详见[设计](../docs/architecture/cell-player-and-release-design.md)与
[阶段计划](../docs/development/cell-player-refactor-plan.md)。本包的构建、测试与Native/Web实际
运行由专用测试 Agent 统一验证；文档不将尚未执行的门禁记为通过。

C5b 的 `.cellpack` 资源交换继续由 Project 原 export/prepare/sealed-import 拥有；App
只复用同一次 Core closure evidence 与严格外部文件交付，不把资源交换改称运行发行或执行
授权。两种 Saved metadata 合同的差异与本阶段未验收范围见
[C5b 记录](../docs/development/cell-editor-cli-c5b-evidence.md)。

## 运行发行构建

`build::publish_saved_main` 从最后保存入口调用唯一冻结器/编译器，输出真正 `.cellapp`：
Blueprint 显式程序与实例计划、UI 中立运行树、Scene/Prefab 运行描述、类型专用来源锚点、
静态三维运行描述及精确载荷，以及原始已核验 `.cellfn` 归档/许可。它不把 `.cellpack` 改后缀，
也不在独立运行器中重新调用作者编译器。

UI 子资源构造值在制作侧由 `compile::constructor_overrides` 编译一次，每个父资源/实例/目标
对应独立 binding-plan 块；发行 UI 树清除原 `AuthorValue` 构造表达。运行器只应用解码后的初值
覆盖，保留目标默认值和其它绑定。逻辑 content_id 包含这些实例到精确目标和计划的关系。

现有 UI/EUI 控件、CSS 与 Slot 语义由 `PublishOptions.validate_ui` 注入共享纯校验入口；
内置实现目录、builtin 精确检查及外部函数 profile 支持同样由实际组合根只读注入。
Host 与函数实现摘要通过 Blueprint 领域 codec 的同一显式编码计算，运行加载复用该入口复核。

`RunReadPolicy::SavedPublished` 通过同一 ProjectSession 的 `saved_publication_snapshot` 读取
最后发布的 Catalog 和入口；存在 Accepted 作者改动时，Session 使用自己保留的
`published_state`，没有未保存改动时使用当前状态。main、资源路径/类型、浮动引用选择、
Revision 与辅助载荷库存都来自这个保存根；正文和原始载荷统一使用
`read_saved_publication_blob`，不拼接当前作者 Catalog。已接受的改名、移动、创建、删除或
入口切换在保存前不会进入运行包。保存后下一次发布才采用新基线。

文档分区工程从 Saved 入口按资产 ID 读取确切修订，保留同一会话游标，以有界遍历建立依赖闭包。
主正文在冻结时由已校验的确切修订物化并计算摘要，辅助载荷沿原资源角色读取。交付前复核当前权限、
Saved 修订、路径和辅助角色摘要。CLI、Editor 和 Web 使用同一发布服务。

这些只读接口始终以当前 Principal/策略核验项目和资产权限，并验证 Head、期望修订和
恢复状态；保存根中的旧许可不能授权访问。没有实现保存接口的 provider 返回 Unsupported，
禁止回退当前 Catalog。作者预览的 `ConfirmedAuthor` 仍读取当前已接受状态及工作正文；
两种模式只共用后续冻结/编译能力，不混用 metadata 权威。

所有作者资源必须是同一 Project/Revision/cursor 的确切保存版本；载荷读取后再次核对基线，
不因作者变化重试成另一版本。每块服从容器 16 MiB 上限，制作侧累计保留载荷另限 128 MiB，
并服从更紧的宿主文件/块数预算；格式理论最大文件 2 GiB 不代表内存发布器可无界分配。
当前 API 返回完整验证的字节，不写输出路径。目的文件暂存、取消清理与原子替换由应用交付层负责。
`RuntimePublication.source` 新增进程内 `PublicationSourceEvidence`，来自本次实际 Frozen
Saved closure，私有 metadata 保存原 Project/PR/author cursor、fingerprint、asset 与 exact
pinned key/kind/path/blob inventory；它不保存正文、不 Serialize、没有 wire decoder，也不是
执行或读取 grant。构造该 evidence 本身不要求既有 builder caller 支持新的同步授权口。

延迟交付的 App 必须在原 Session pointer/generation 上复核：typed `verify_current` 通过
原 manifest/cursor 与 `authorize_saved_publication_asset_views` 检查 Project/PR/recovery
和当前 Principal/policy；在 Saved 存在性前检查 project.view，再核实际 asset.view，允许
未保存的作者删除；不放宽 CurrentAuthor
授权，也不调用可能阻塞 Native mutex 的 Explorer snapshot。该短同步口不做 Storage/正文
读取；Busy/Unsupported 不是允许交付的证明。异步 `verify_saved_head` 在 staging 后使用
原 Saved snapshot/Head 和 exact pinned metadata/blob inventory 再核来源，不重读正文、
不重新 freeze/compile，不改成最新来源。最终安装仍由原 Host 安全点完成。

App 的同一产品装配 `publication_service` 将标题也绑定到同 expected PR 的 Saved Catalog
`project_name`，不使用 cached opening Manifest 或 dirty 作者 Settings，并核开始 cursor 与
builder source cursor 一致。CLI/GUI 新接入与当前验证限制见
[C5a 记录](../docs/development/cell-editor-cli-c5a-evidence.md)；本轮 Native 实际交付/Cell
读回与headless120、共享wasm/自动及真实GUI保存后空闲交付、连接Checked/LocalSaved同字节
已记录；Canvas文字、声音/浏览器运行未计通过，旧资源错误不靠UI业务修复掩盖。
`publish_saved_main_with_dynamic` 接收有名字的显式资源集合，逐根复用同一保存读取器；
合并时核对同 Project/Revision/cursor、重复确切键的完整字节/引用/块以及全局累计预算。
显式集合与其完整传递闭包进入目录，startup v1 保守全部急加载。未声明来源不能在运行时
到作者目录补齐，重复集合/资源、缺保存版本或读取基线变化明确拒绝。

真实 Project 测试位于 `app/cell_editor/src/run_release_tests.rs`，复用原权威读取夹具验证最后
保存 Scene 转运行 DTO、dirty 作者状态与历史不变、无作者读写、取消和未保存来源拒绝。
实际 Saved Project 发布测试已覆盖普通 Scene、显式动态集合、原始函数归档、共享 Library /
两端点 / 三挂载构造值及 40 MiB 原始源。独立 Cell 的共享行为回归实际得到 `[1, 6, 12]`，
同时验证程序 Arc 共用与 Ready/Closed 生命周期；新增真正外部 Task 发布用例保留
TypeOnly 静态归档用例，执行和授权退休由独立运行验证器检查。最终验收以总实施记录和
专用测试 Agent 的当前日志为准，新增合同修复须单独验证，不沿用先前快照的通过状态。

原始 Gaussian、音频、字体、图像和 Binary 统一使用
`cell_resources::runtime_source::RawRuntimeSource`：小源与大源都写一个严格元数据块，原始字节
按最多 16 MiB 分块，顺序、每块摘要与完整来源摘要同时保留。Native 加载按同一描述核验并
有界组装，然后交给已有领域 decoder；没有另一条小文件读取规则。

冻结读取现在分别计作者 DTO `document_bytes`（默认/硬上限 32 MiB）和原始来源
`opaque_bytes`（默认/硬上限 128 MiB）。128 MiB 是单个原始来源的上限，实际仍受完整闭包
128 MiB、其它资源占用、制作暂存和解码 CPU 总预算限制，不能理解为任意 128 MiB 来源都
可成功发布。Material 的专门收紧调用同时限制两种字段，不扩大已有读取能力。
单块、VM/Bytes、领域解码与 Host 总 CPU 预算各自生效，未因源分块而放宽。

共享行为代码按完整编码字节和块角色复用一个物理程序块；摘要只用于候选索引，命中后还比较
实际字节。摘要相同而字节或角色不同明确拒绝。各宿主 ResourceKey、行为 Slot、端点与实例
计划保持独立，独立运行器使用相同程序 Arc 和分别安装的实例状态。

构造参数的作者缓存可以声明浮动来源。保存发布时，原 `None` pin 通过正式冻结结果对应到
精确 `Some(revision)`，复用与接口导入相同的完整来源/ABI 缓存校验；不会因为表示变化误拒。
已显式声明的错误或过期 pin 不会被归一化成最新版本，端点、声明身份、类型和读写合同仍严格核对。
此行为由真实保存 Project 的共享 Library / 两端点 / 三挂载用例与错误 pin 拒绝覆盖；
独立 Cell 测试直接读取其正式 `.cellapp`，不引入作者编译器或第二份加载实现。
