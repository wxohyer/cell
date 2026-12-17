# 可移植资源包

`.cellpack` 是资源交换格式，与完整 `.cell` 工程文件夹导入不同。包包含所选资源、所选目录
内资源及其传递依赖；不包含编辑器设置、项目权限或 Undo 历史。当前 schema 1 保留源项目身份作为声明来源证明，
不把它作为目的项目身份。空目录不单独打包。

## v3 文档项目导入

`import_resource_package` 接收选择文件前的项目版本、目的目录和原包字节。文档项目经
`ProjectDocumentSessionPort::prepare_portable_package_import` 检查写权限、版本和授权目录，
复用同一传输解码器、已注册领域及完整身份映射；不使用旧会话的暂存句柄。通过校验的整组资源
形成一个冻结的 `ImportDocumentResources` 计划，用原计划和原票据一次发布。准备阶段或冲突
不写入任何资源，成功时新资源同时进入 Author 和 Saved，不替其他脏文档执行保存。
这是项目级发布，**不是**打开文档的 Undo 步骤。

v3 每项资源仅保留一个 Saved 镜像。支持全新、无保存基线的作者正文，或与其唯一 Saved
镜像正文、辅助块及依赖一致的资源；允许包内精确指向该版本的引用。含额外历史版本、作者正文
与保存基线不同、引用缺失、类型不符或无法完整重映射时拒绝整包，不把历史引用降级到 latest。
除原包传输上限外，还受 v3 导入预算（最多 256 项，每项 48 MiB，合计 128 MiB）和来源及
目的描述符各 64 MiB 的预算约束；作者与 Saved 镜像分别计量。

## 统一入口

- `export_resource_package` 从活动 `ProjectSessionPort` 读取一个固定 ProjectRevision 的
  作者正文和完整依赖。已确认、未保存的修改会被导出；导出不创建工作副本、不改历史。
  Domain Adapter 可通过 `packages_with_referenced_assets` 声明关联产物的归属记录；
  `resource_package_companions` 按已授权的目录关系反向发现这些记录，并以固定点展开其
  正向依赖。单独导出模型也携带来源记录与关联动画；项目层不识别具体领域格式名称。
- 非文档会话的 `prepare_resource_package_import` 解压、验证并暂存资源，返回原 `ImportRun` 和不可改写的
  `ProjectPreparedCommand`，准备本身不接受作者修改、不发布 Head、不推进作者游标或历史。
- 非文档会话的 `import_resource_package` 复用上述准备入口并显式发布；其内存作者调用方
  使用 `accept_prepared_session_edit` 接受原计划。该会话的全部资源及生成目录可一次 Undo/Redo。
- Host 负责本机文件选择、保存和浏览器下载。GUI、CLI、Agent 传相同 bytes、目的目录和
  expected revision，不能直接写项目目录。包导入失败不回退到普通文件复制。
- Cell Editor 在改变项目之前先完整校验包及当前领域正文，以冻结 revision 提交一次资源图。
  旧 magic、缺基线、未知版本和损坏包在任何作品写入前拒绝。

每次导入在目的位置生成 `Imported Package` 目录，重名时使用编号，目录内保留源资源相对
Content 路径；已有资源不覆盖。Session 为所有候选分配新资产和版本身份，领域 Adapter 的
`prepare_package_document_with_sources` 接收同一 sealed 包验证的完整原始来源正文和精确
版本映射，按类型重映射跨资源引用、域内身份和固定版本引用。普通项目复制的对应入口为
`duplicate_document_with_sources`，来源仍经过统一受授权读取，并纳入 apply 时的权限复验。
包提供的
依赖不是权威，规范正文会再次经过领域引用、权限、关系和保存校验。

导出使用同一个有界 unique frontier：initial selection、当前/历史引用与 companions
都在入队前检查唯一资产总数，seen 包括排队和已处理，最多2048，第2049个新ID明确
BudgetExceeded。重复 Root/重叠 Folder/Asset 不重复入队，相同 selection 不重复扫描；
取消检查贯穿展开。去重不减少正文、精确 pin、metadata 或逐资产/role 权限核验。


## 延迟交付的原闭包证据

`ResourcePackageExport.source` 从同次实际导出结果产生非 wire 的
`ResourcePackageSourceEvidence`，绑定原 opaque Session/Head/PR/cursor、当前目录 metadata、
实际内容摘要和最小精确 pin/blob 库存；不保存正文、不编码到包或回执，也不是权限 grant。
`verify_fresh` 在 staging 后沿原授权读口核原 Head 与内容，`verify_current` 在最终安装
安全点非阻塞核原 Session、metadata、当前 project.view 与 actual closure asset.view。
CAS 物理内容可以按 hash/len 去重，逐资产/版本/role 的 metadata/ACL 核验不去重。
两种 export 都保留同次当前 Catalog selection/path/name/tags；Saved 仍只选择保存内容，
不可称为历史目录快照。App `.cellpack` 外部交付与 GUI/CLI 当前待验证范围见
[C5b 记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/cell-editor-cli-c5b-evidence.md)。

## 密封计划与未保存作者状态

内存作者调用方在准备前捕获原 Session 的完整编辑游标，并保留原 provider、项目身份和
发布版本。准备结果的 Preview、导入身份和计划来自同一次 sealed graph，不能在确认后
重新生成计划、替换身份，或将普通 durable command 伪装为密封导入。

`accept_prepared_session_edit` 复核原游标后返回真实 `ProjectSessionEditResult`；
成功只增加一次会话作者事务，Head 和发布版本保持不变，其他文档的 dirty 正文与保存
版本不变。Undo/Redo 复用已经分配的目的身份；之后由显式保存发布，再按正式入口重开。
Prepared 阶段不推进作者历史，不要求先 SaveAll，也不清空其它未发布修改。

准备失败沿原入口清理暂存。收到明确的未接受状态时，调用方可用返回的原 `ImportRun`
清理暂存；派发后发生 transport/provider 错误可能是未知写结果，必须保留 run 和原来源
用于核对，不自动 cancel、不重试、不把 Accepted 冒充 Applied。现有 Published wrapper
继续保持显式发布语义，不作为未发布作者状态的绕过路径。

本接口复用现有资源包格式、预算、授权、依赖和 CAS 规则，没有第二套资源或连接权威。
它不提供普通作者命令的 reviewed-author prepare/apply；该协议仍需单独实现。

Image、Audio、Font、Binary 和 `gaussian-splat` 是明确的原始字节资源，沿现有 content-only
发布路径整体复制，不创建领域 WorkingCopy，也不改变资源打开方式。`.ksplat` 与 `.ply`、
`.splat` 均分类为 `gaussian-splat`。带辅助块的模型、纹理等继续复用领域验证和暂存块。

## 传输格式与限制

传输容器仍是单个 gzip 流：8 字节 `CELLPKB1`、8 字节小端 JSON manifest 长度、manifest、按
manifest 顺序排列的原始对象字节。manifest 包含版本、来源资产/版本身份、路径、类型、
正文、依赖及对象摘要/长度；对象使用 SHA-256，JSON 拒绝未知字段。压缩包不能包含额外
gzip 成员或尾随字节。路径使用 `AssetPath` 校验，从不作为宿主磁盘解压路径。

压缩输入和内容各最多 512 MiB，最多 2048 个资源、4096 个对象、16384 个块/依赖引用。
领域正文每个最多 2 MiB、总计 16 MiB；manifest 编码最多 80 MiB。辅助块继续遵守每块
4 MiB 的正式暂存上限。读取声明长度、总量、摘要和源/目标版本均须验证；缺失依赖、重复
身份/路径、未知 schema、损坏对象和不支持的领域会在发布前失败。

当前 schema 1 的 manifest 包含 `source_project` 和每个资产的 `saved_images`：每个保存镜像
记录原始 AssetRevisionId、正文摘要、完整引用和辅助块。当前作者正文独立保存，历史 pin
经只读 `read_saved_author_document` 读取对应的确切 CAS 正文；该入口验证项目、资产、版本
归属、asset.view 权限、固定 ProjectRevision、长度、摘要及领域保存规则。保存版本与当前
作者镜像使用同一完整 Asset/Revision 映射；未包含的旧 pin 不得改成当前或 latest。
只有原始当前保存版本与作者全文逐字节一致，且所有唯一辅助 role、长度与同一 sealed
对象身份完全一致、领域重映射后正文及完整 role 集合也一致时，两镜像才复用目的当前
Revision，保留模型来源记录的精确基线/动画关联。旧版本和不同作者正文继续分配独立
Revision；不以主正文摘要相同代替辅助块证明，也不回退到任意历史版本。

只读写当前 magic CELLPKB1 与必填 schema 1，不写入格式代际标记。所有包都携带源项目身份和完整保存镜像。
导出允许已确认未保存作者正文；固定引用指向有未保存修改的当前版本时仍要求先保存。
历史 pin 与独立当前作者正文可以同时打包。旧 magic/信封在导入前明确拒绝。

原始来源描述符校验与跨领域关系使用最多 2048 个描述符、64 MiB 的受授权上下文；多个
完整保存镜像也计入领域正文的 16 MiB 总预算。原始字节资源沿用现有完整 content 的发布和
Undo 内存记账；默认项目历史预算为 64 MiB，超过预算的单次原始资源包会拒绝导入。
导入目前在内存中持有有界包内容，不宣称任意大文件流式零拷贝。

## 验证

`cargo test --locked -p cell_project --lib v3_cellpack` 验证文档项目整包发布、精确引用、重开、
过期计划、只读和不兼容包拒绝。`cargo test --locked -p cell_editor --lib v3_cellpack` 通过
项目浏览器控制器验证特效和蓝图一起跨项目交换，不代替原生系统文件选择器的手动验收。

`cargo test --locked -p cell_project --test resource_package` 验证传递依赖、固定版本、共享
辅助块、新身份、单次撤销/重做、保存重开、8 MiB 原始高斯源及损坏包不改变项目。
`cargo test --locked --offline -p cell_project --test package_history` 验证同资产旧 pin、
当前保存版本、未保存作者镜像三者独立，源项目/摘要证明与一次导入、Undo/Redo 和重开。
`cargo test --locked -p cell_project --features memory-first-authoring --test resource_package_session`
验证准备不变更权威、原 Preview/命令/目的身份、其他 dirty 正文保留、一次历史、Undo/Redo、
显式保存重开，以及旧作者游标拒绝后较新编辑不丢失。测试遵守标准 `TMPDIR`，本机 Codex
门禁将其设置在统一生成物目录，CI 不要求存在本机绝对路径。
主编辑器和 Web 还需验证实际选择、下载/保存与右键入口；编译不代表交互验收。
