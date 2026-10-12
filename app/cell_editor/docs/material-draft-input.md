# Material Draft 输入冻结包装

`material_draft_input` 是只读 worker 输入，不装中央任务、GUI 或渲染器，不产生作者 JSON、
新 Session、持久 Revision、LocalId、Command 或 History。它复用正式
[Anchor 与 Draft 工厂](../../../editor/scene/docs/material-draft-resources.md)，不构造伪 Material
`AssetResourceSnapshot`，也不把 Draft 正文作为 Project 作者根读取。

## 冻结合同

`MaterialDraftInputRequest` 包含实际 `AuthorMaterialRootKey` 与完整 typed
`Arc<MaterialDefinitionEdit>`。前者只是并发前提，实际 Anchor factory 会核对原 Session 的
Project/PR/cursor、root kind/domain/revision/fingerprint/saved/dirty 与当前权限。
Definition 通过现纯 `validate_against_material` 校验，绑定至多七项；新绑定的 `None` ID
保持为候选，不分配作者身份。

`freeze_material_draft_input` 先取得独立真实根 Anchor，不读旧贴图像素。候选可移除或替换
缺失旧 payload 的引用；依赖验证仍走真实 Project 与正式 factory，不豁免无效 Asset 身份。

共享描述总额是原 `MaterialReadLimits.descriptor_bytes`、8 MiB 与调用方 context budget
三者的较小值。Anchor 实际两次根响应先收费；每个独立 Texture reader 按当前剩余额度冻结，
成功后按真实 header bytes 收费。factory 的 descriptor/author limits 只得到余量，不再独领
8 MiB。context 保留原预算/取消/优先级，不将 header 余量错误作为像素 IO 新上限。

- Floating 引用通过原 `run_input::resolve_asset(ConfirmedAuthor)` 得到恰一个 Texture 根，
  含真实 dirty author descriptor、saved payload role/hash/length 映射。
- Exact pin 冻结指定真实发布 revision 的 header 与 manifest，绝不回退当前保存版。
  使用真实 asset/pin 构造单 Texture `FrozenRunInput` transport，输入 summary 字段只记录
  single-root content identity，不作为 Runtime compiler 或资格身份。资格由 factory 独立复核。
- 所有 reader 使用原 `FrozenResourceReader::build(strict_current=true)`。私有 Author view
  仅作 cache 身份；Project payload IO 沿原 `read_payload_at` 的真实 saved/pin/role 映射。

候选的每个完整 asset＋pin 分开，最多七个，引用重复去重。B factory 先共同检查再解码，raw
按 blob hash 去重、decoded 按 mip fingerprint 去重，总额度最多64 MiB并受更小 caller limit
约束；共享 ResourceCache 另管实际布局、resident、scratch。不是每个 root 再领独立64 MiB。
Trusted Project Catalog provider 的克隆仍不受描述8 MiB的硬 RSS约束；不要把账本声明成全部
进程临时内存上界。

## 快速路径与所有权

结果私有字段保存 Anchor、Dependencies、Definition Arc，Session/Cache 为弱 owner。借读
`root_key/anchor/definition/dependencies/sources/statistics`，不复制作者正文或建立另一权威。

`derive_material_draft_input` 只接受 exact whole Session/Cache owner、原 actual root key 和
完全相同的 asset＋pin 引用集合；纯候选校验、同步权限/PR/cursor检查通过后复用原 Arc。
没有 Catalog/header/payload IO、Model/texel hash、decode 或 cache preparation。
新增、移除、改 pin 的引用都返回 Unsupported，须重新走 worker full factory。该 factory可
在原 whole owner/root 下复用 Anchor 和已封闭 raw/mips，但会重新取得实际授权来源。

`reuse_material_draft_input_from_author` 允许第一次 same-reference Draft 从真实完整 Author
proof 零 IO派生；要求 actual root key、原完整 refs 和真实 prepared.cache Arc匹配，调用正式
`proof.anchor()` / `Dependencies::reuse_author` 并做当前同步授权检查。**调用前 Host 必须核对
原 Begin full-input 的 exact Session/Cache/Author owner资格。** Domain proof本身不记录其创建
Session，这个 helper不能单独证明该来源事实；它保存所传 exact Session身份，后续derive严格
拒绝其他handle。根或引用修复时不调用此 helper，也不能将 None Begin后来补绑定Author proof。

## Host安装责任

Factory证明实际根与 canonical Texture来源，不证明当前UI可编辑或某renderer支持所有格式。
Host另行核对原 RootSelector完整SemanticRef、当前作者投影、Project/author/cursor/hash/
权限、session/view lease、options generation、candidate/projection generation，处理取消及
迟到结果。current_root必须来自新鲜权威投影，不能从last-good preview反推。

## 验证范围

本地 `material_draft_input_tests` 使用真实 `ProjectResourceSession<MemoryStorage>`；转发器只
提供观察、取消/实际并发命令与无IO陷阱。覆盖dirty floating＋两个历史pin、坏旧像素修复、
共同header余量、共同raw/decoded预算、100次无IO派生、whole owner/root/cache/refs/撤权、
取消和读取期间真实root变化；原Author factory tests保持不改。Native与memory feature分列，
wasm编译、中央Host接入、实际窗口和GPU效果各自验收，CPU证明不替代后三项。
