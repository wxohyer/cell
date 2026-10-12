# Material 作者根与 Draft 来源

`AuthorMaterialAnchor` 是只读、封闭的真实作者根 metadata 资格。`load` 使用原
`ProjectSessionQueryPort` 核对 Project／Material 身份、原 ProjectRevision／author cursor、
domain、作者 revision、正文指纹、saved revision 与 dirty；读取开始、返回之前均核实权限和根。
没有 Texture 像素读取，因此旧贴图像素缺失或过大不阻塞合法 Material 根的读取。
Project 对引用资源身份的正式校验仍保留；不存在／已删除资源不能通过 Anchor 绕过 Core。

公开 `AuthorMaterialRootKey` 只是并发前提，不是 proof，也不含伪造的 closure fingerprint。
Anchor 私有字段只保留有界解析 metadata 和 key，不持 JSON、WorkingCopy、History 或新 Revision。
完整的 `AuthorMaterialResourceSnapshot::anchor()` 可以从已核实资料派生 Anchor，复用 metadata Arc。
该同步派生不续期权限；Host 仍持有和核对当前来源、会话／视图 lease。

`reauthorize` 重新通过真实 Project 读取当前根并核对冻结 key，适用于 warm reuse。
Root Descriptor 读取与结束复核共享 8 MiB 预算并遵守调用方 OperationContext 的更小预算。
正常根仍受 AssetDocument 的正式结构预算限制。

`MaterialDefinitionEdit::validate_against_material` 提供 Command 与临时预览共享的纯 typed
候选校验：最多七绑定、保留真实 ID／用途／相对顺序、新项只追加；复用 MaterialAsset 参数规则。
校验没有 IO、序列化、作者修改或持久 ID 分配。`None` 所需的局部验证 slot 从不离开函数；
真正 Apply 继续由 Project nonce 分配身份。

## 独立 Draft Texture 闭包

`MaterialDraftDependencies::load_with_readers` 读取候选中的最多七个完整 AssetRef；按 asset＋pin
去重，浮动与多个固定版本分别保留。`MaterialDraftTextureReaders` 对每个完整引用提供一个独立
Texture-root `SceneSnapshotReadPort`，其投影必须恰好包含一个 asset／view／provenance。
Reader 是传输入口，不是资格：工厂通过真实 Project 核对 descriptor/hash/provenance，检查真实
发布记录中的每个 payload role/hash/length，再复用正式 Texture-root loader 和 ResourceCache。
固定 pin 不回退 current，浮动 dirty metadata 对应真实 saved payload owner；没有正式可读发布
载荷时明确不可用，不凭私有 view ID 猜测 Project IO。

全体来源先做共同预检，再开始任何像素解码：8 MiB 描述账本覆盖根核实、Reader metadata 编码计数、
descriptor 与结束复核；64 MiB raw 内容按 blob hash 去重，decoded pixel 输出按 mip fingerprint
去重后也不得超过64 MiB。每个根只取得它已经通过总账准入的大小，不能每个都取得独立64 MiB。
Host 若先冻结各 Reader 的作者 headers，必须从同一读取任务的描述总额度扣除该工作，再将
剩余额度放入工厂 SceneSnapshotRequest；不能先给每个 Reader 独立8 MiB再额外给工厂8 MiB。
共享 ResourceCache 继续控制实际 resident layout、解码 scratch 与跨请求占用；这些并不等于 raw
内容字节数。较小 OperationContext budget 收紧描述总账；已有 canonical loader 继续对单次 IO 生效。

非空引用在 cache=None 时返回明确 Unsupported，因为没有封闭 VerifiedTextureMips 就不能宣布
像素就绪。无纹理修复候选允许 cache=None。结束前重新核对每个 Texture 及根 PR/cursor/hash/权限。
`previous` 必须属于同一 whole Anchor owner，warm reuse 仍重新获取实际授权描述；只复用已封闭
raw/mips Arc，不因缓存命中免授权。错误 Reader header/provenance/payload、未发布 role、取消、
撤权或读取期间来源变化都不会返回资格。

`reuse_author` 可以从真实完整 Author proof 派生 metadata-only 依赖；保留 whole owner 的弱资格。
只有 Published 来源可以满足显式 pin，private Author view 不能碰巧用同一 ID 冒充固定版本。
`subset` 仅复用精确已合格引用。`validate_owner` 是无 IO 的 owner/key 检查；`check_current`
额外检查同步权限／PR／cursor；需要物理 Head 与来源复核时调用 `reauthorize`。Host 仍须绑定
session/view lease、候选 generation、选项 generation，过滤取消后的迟到结果。

### Provider 内存边界

工厂结果、候选引用、描述与 payload/decode 有上述预算。现有 `current_catalog()` 返回整个
受信任 Project Catalog，工厂为真实发布 payload 所有权核对调用一次；这个 provider 的 Catalog
克隆/布局分配不受本闭包8 MiB控制。Reader 的 owned catalog 也先由 provider 返回，随后才计数拒绝。
这里没有每次 metadata Update 读 Catalog，但不能声称临时 provider 内存全部已经由8 MiB封闭。
若要消除此边界，应单独增加 Project 的有界单 revision manifest 查询，不能信任 Reader 自报 manifest。

Frontend 完整 Draft 显示、material-only GPU 更新和 Host 实时任务仍属于各自独立边界。
依赖资格证明 canonical Texture 内容，不证明某个 renderer/shader 已支持该格式或材质特性。
不得把候选正文伪装为 Author 工厂根，或将私有 view ID 当作 Saved revision 传给 Project IO。
