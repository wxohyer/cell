# 有界资源导入暂存

`ProjectResourceSession` 拥有显式的 `begin_import` / `stage_import_blob` / `seal_import` /
`cancel_import`。它们暂存数据，不改 Catalog、Project Revision、Content 或 Undo。
领域转换器只应获得这些高层能力；不应获得存储写入或原生路径。

## 当前合同

- `ImportRun` 由创建它的 Session 实例绑定，同项目的另一个 Session/Provider 也不能使用；
  每次调用重新核对当前权限和 principal。Run/Seal 不能由请求 JSON 构造。
- 开始时绑定完整 Head；Revision 或 Head 变化后，暂存/封存失败，取消仍可执行。
- 每块最大 4 MiB，每任务最多 4096 次提交，默认累计 512 MiB；同 Session 最多 8 个活跃任务。
  `&mut Session` 将块写入串行化；累计预算按每次尝试计费，缓存命中和失败重试不返还预算。
  完整 Head 已过期的任务释放活跃名额，旧句柄继续无效。
- 只有验证过 SHA-256 的 CAS 对象才返回 `StagedBlob`。封存重新逐块核对长度和摘要，
  `SealedImport` 仅持有引用和统计，不持有几何/纹理字节；封存后不能继续追加或重复封存。
- `seal_import` 借用 Run，失败后仍可重试或取消，成功后也保留取消凭据。
- `.cell/imports` manifest 保留项目、principal、Head、统计与对象引用，是保守 retention 根。
  重开不恢复可写 Run；未发布的 manifest/CAS 可供诊断，不会成为作者状态或阻止打开。
  当前无删除 GC，取消只使令牌失效并记录状态，不删除可能被其它资源引用的对象。

存储按块验证后复制；IndexedDB 在浏览器中仍需取得整个单值。预算不包含已有后端存储的
驻留内存，也不代表上游解码器已经具备 worker、流式来源解析或 GPU 上传预算。

## 引用式发布

发布内核接收 `{BlobId: length}` 引用并复核暂存 CAS；ChangeSet 与 Undo 保留这些元数据，
不复制数据块。引用必须属于候选 Catalog 的非 `content` 角色并具有一致长度；正文描述仍走
既有 Content / 工作副本路径。该内部能力仅由 Session 编排，领域工具无存储写权限。

- 所有发布固定使用当前 journal schema 1，不写入格式代际标记。
- 当前 journal 的不可变目标只能是 `.cell/objects/<前两位>/<完整摘要>`，不可删除或改名，
  新导入每块最多 4 MiB、每次最多 4096 个唯一引用；已存在目标必须有相同长度和摘要。
- Undo/Redo 激活已有版本时，日志保留 non-content 块的只读依赖并在恢复/发布前复核；
  不依赖暂存 CAS，不重写已有块。此类依赖最多 100,000 个；旧大块仍按原声明长度逐块验证，
  不套用新导入的 4 MiB 上限。
- 新生效的依赖同时保留目标确切版本的全部块（包括正文）；pinned 版本独立于目标的当前
  版本。浮动引用的目标版本改变时同样复核，不能用完好的当前版本掩盖损坏的历史版本。
- Prepared 不安装目标；Applying 先逐块安装并 flush，全部校验后才发布 Content / Head。
  有原子 batch 的后端只将小描述和 Head 放进最后一个 batch；逐文件后端保留原有恢复协议。
- 最终发布前再次核对目标和 Head；安装期间发现外改则保留外改和旧 Head，要求恢复处理。
  Applying 缺块或损坏不会伪装成取消；可重试的部分安装只留下不可变块，不提前推进版本。
- 已提交请求重试及待归档日志恢复均重新验证已安装块；较旧日志不回滚后续 Content。

数据块的内存随最大块大小变化，不随总导入体积累计。校验本协议的新导入块时最多同时保留两个块
的 Rust payload（当前上限约 8 MiB；旧保留块可能更大），另有目录、日志、正文描述和存储后端开销。
既有可变正文仍按原路径聚合，此处不宣称所有项目数据都已流式化。
候选图、完整发布、Undo/Redo 与重开的原生测量见
[D1d 验证记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/three-d-implementation-progress.md#d1d-验证记录)。

## 候选资源图

`ImportCandidateGraph` 包含导入局部 key、相对路径、资源类型、小型描述、暂存块和具名绑定。
ProjectSession 从 CommandId 与局部 key 确定性分配 AssetId/RevisionId；准备结果返回映射和
精确 Diff，实际应用使用相同身份。路径、已退休身份、重复 key 与新资源之间的依赖环都必须拒绝。
所有新资源、所需目录、Revision 与依赖作为一笔 ChangeSet 发布，Undo/Redo 保持同一边界。

`ProjectDomainAdapter::prepare_import_document` 接收分配后的身份、Blob 元数据和绑定。
领域解释 slot 并生成规范正文；`validate_import_blob` 检查逐块数据布局，
`referenced_assets` 返回真实正文引用及可选 pinned revision。项目层核对所有绑定确实进入正文、
资源类型/版本归属与读取权限。未实现导入 hook 的 Adapter 默认 Unsupported。
此处验证直接资源引用和新候选图；具体格式的历史引用展开由领域 resolver 负责。

需要跨块验证的领域可实现可选 `begin_import_blob_validation`，返回拥有本次状态的
`ProjectImportBlobValidator`。每个 canonical candidate 与每个 package saved image 独立执行
begin → push → finish，包括没有辅助块的镜像和 saved-current 版本复用路径。
`push` 接收确切 `BlobReference` 及已通过摘要校验的单块借用；既有
`validate_import_blob` 仍在每个 role 上先执行，不会被新 hook 替代。`finish` 消费校验器，
必须在候选正文／Revision 插入及 saved-current 复用前成功；任何失败都拒绝整个准备，
不接受部分作者状态、不推进 Head 或历史。读取失败、push 失败、取消及 future 丢弃通过
Drop 释放尚未结束的校验器状态。默认 begin 返回 None，现有 Adapter 保持原逐块合同。

Core 仍逐块读取并借用，不为新 hook 收集整图或全包 bytes。领域如需跨块保留字节，必须
自行声明并执行独立的累计保留预算与计算预算，不能将暂存／Core 流式读取预算当作领域
驻留内存保证；领域保留内存应另计，超限拒绝并在 Drop 中释放。该通用端口不依赖具体
领域格式、执行引擎或平台。

`prepare_import_graph` 不写 manifest/CAS/Content/Head，返回不可序列化的 Prepared。
准备与应用均重新验证 Seal 的 Session 实例、principal、完整 Head、phase 和全部暂存对象；
准备后取消、换会话、权限变化或块损坏不能绕过应用检查。应用消费令牌，只推进一次 Revision。
导入 marker 不能作为普通 `execute_command` 或 JSON 请求跳过这些步骤。

上限为 2048 个候选资源、单描述 2 MiB、输入/输出描述各 16 MiB、16384 个块/绑定引用，
真实正文引用在两轮校验中累计计费，同样最多 16384 次；路径深度最多 32，新增目录最多 4096，候选文本元数据及
展开目录路径各最多 4 MiB。准备还预检 History 容量。已有版本校验最多 16384 个块引用
（同一版本只计一次，块摘要去重不减免引用数量）、
单对象 64 MiB、总计 16 GiB；超过预算在读取前拒绝。新块继续受暂存的 4 MiB 上限约束。

Desktop 入口核对只读、写租约和外改，成功发布确认本次实际路径；Web 入口在 await 期间
独占会话操作，暂存不会提前标记 Head 发布状态，应用才进入原有恢复与 generation 广播边界。
取消允许清理已过期/外改任务。Remote 在没有可信上传协议前返回 Unsupported。

普通正文提交、外改接收/保留本地、格式迁移目前只支持 content-only Revision；
遇到已有辅助角色时明确拒绝，保留原版本与草稿，避免另存为单正文版本时丢失几何或纹理。
普通文件导入/外改/正文保存还调用 `validate_content_only_commit(kind, bytes)`；
默认沿用领域提交校验，带辅助块的领域必须拒绝不能独立发布的描述，并校验正文与种类一致。
新 `.cellmodel/.cellmaterial/.celltexture/.cellimport` 扩展在缺少领域 Adapter 时拒绝进入目录。
[Model/Material/Texture v1](../../three_d/docs/asset-format-v1.md)与
[来源记录](../../three_d/docs/import-record-v1.md)通过 scene_editor 接入；完整多块更新仍待实现。

Prepared command 的准备仍不写持久状态；显式暂存与发布日志的写入是单独阶段。
大块数据不得再进入 `ProjectWorkingCopy` 或每份 `ProjectChangeSet` 的 Vec。

## 已发布资源读取

`ProjectSessionQueryPort::read_resource_blob` 接受 project、asset、exact revision、role、
max_bytes 和可选 expected_project_revision。共享资源快照对每次读取传相同 ProjectRevision，
拒绝混入不同 generation。返回核对后的身份、BlobId 与单块 bytes。

读取先从活动会话策略授权 asset.view，检查活动身份、完整版本归属与 role；
再在读取前检查 metadata/长度/预算，读取后检查长度/摘要/取消，并前后复核已确认 Head。
不打开第二个 Catalog，不创建 WorkingCopy、历史或磁盘写入。只读会话支持相同读取；
过期只读会话也拒绝继续拼接资源。Remote 未提供可信读取协议时返回 Unsupported。

Web 在 await 期间借用同一 Session，future 被丢弃时归还 busy slot。当前 API 读取一个
完整有界块；IndexedDB 浏览器侧单值的内部取得/分配仍先于 Rust bytes 复制预算检查，
不声称完整浏览器存储层是零拷贝或任意大文件流式读取。
