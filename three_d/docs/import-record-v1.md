# ImportRecord v1

`cell.import_record` 是普通 Project Custom 资产，通过 `ImportRecordAdapter` 进入同一
候选资源图。扩展名 `.cellimport`；持久描述只保存有界 JSON 与 Blob metadata，完整来源
字节放在版本具名块中。历史与保留根遵循通用 Project 多 Blob 规则。所有独立描述、导入 Draft、SourceMap/ImportReport
和生成侧车的格式身份明确，schema 固定为 1，不写入格式代际标记。

- `recipe`：明确档案 `gltf.static.v2`、`gltf.animated.v1` 或 `hdr.texture.v1`，以及 root_name、必需的 selected_scene 键、snapshot_digest 和 locator/SourceIdentity sidecar。
- `sources`：原始 root、外部依赖、嵌入图像、生成 sidecar 的路径、身份、完整文件摘要/长度与顺序 BlobSpan。
- `blocks`：不大于 4 MiB 的 role/BlobId/length；源文件之间可以复用相同块。
- `source_map`：来源对象映射到真实 AssetId/稳定 local_id/已固定的 baseline Revision。
- `report`：转换器版本/档案、输入依赖摘要、outcome/损失/警告、预算与统计。

所有来源与 outcome 使用同一个 namespace，并属于 recipe sidecar；文件身份精确对应
`file/<name>`。glTF 生成 sidecar 对应 `generated/sidecar`，非空 selected_scene 对应 `scene/<index>`；
HDR 使用唯一真实根文件 locator，不构造 Scene、Prefab 或第二个同身份定位。
locator 上限 1029 字节以容纳 1024 字节来源路径。SourceMap 与含目标的 outcome 必须一致，
同一资产不能混用不同 baseline 版本。一个 source identity 不能被多个 locator 复用。

最终 ImportRecord 的读写描述预算为 1 MiB。编码优先使用易读的缩进 JSON；
若只有缩进使完整记录超出预算，改为确定性的紧凑 JSON，保留全部字段与完整身份。
紧凑正文仍超限则拒绝，不删减 SourceMap 或报告，不扩大读取上限。
ImportRecordDraft 维持现有编码规则。空白布局不改变 schema、语义或解析政策。

root/外部依赖摘要清单重新计算 snapshot_digest，并与报告输入字节和 dependencies 比较。
来源块范围/长度、manifest/摘要、输出统计下界均在提交前校验；跨块完整文件摘要应在以后
重构文件时再次校验。当前逐角色读取不会一次重构所有来源，因此不声称已进行跨块全文校验。

`ImportRecordDraft` 只属于导入过程，target_slot 必须在 Project 分配真实且 pinned 的版本后
一次解析；不会作为最终资产存储。独立文本提交、缺失/额外绑定、缺源块和未知 schema
被拒绝。复制和资源包通过显式资产/精确版本身份映射重绑 baseline；不存在映射时不得
把固定版本降为 current，外部引用依原引用策略保留。

来源转换合同见 [static glTF](../../three_d_tools/docs/static-gltf.md)。

`PreservedOnly` 可没有转换目标：例如未选 Scene 和仅留存原始文件。它仍需明确损失说明，
且来源身份必须属于留存的同一 snapshot。Exact/Baked/Approximate 必须有目标；
Unsupported/Failed 必须没有目标。保留来源不计作已转换资产。

## 当前 Prefab 生成档案

容器为新基线版本1；当前 recipe `gltf.static.v2` 接受 `cell.static-gltf-v2` 或真实灯光 `cell.gltf-punctual-v1`；
动画 recipe 对应 `cell.gltf-animated-v1` / `cell.gltf-animated-punctual-v1`。这些标识描述
转换算法与单位语义，不是可接受的旧文件版本。
所选 `scene/<index>` 保持映射 Model 根；`generated/prefab/scene/<index>` 映射不同的 Prefab 根，
两个目标均没有 local_id，且生成 Prefab 的 outcome 必须 Exact、无损失条目。
所有目标继续具备一致的 pinned baseline；缺少生成身份、映射、版本或混用 profile 均拒绝。
旧静态 recipe 不再接受。

当前侧车 schema1 为全部源 Scene 建立生成身份；输入必须与当前完整 locator 集、namespace
和 snapshot 摘要一致，不补齐旧表或猜测新来源。见 [static glTF](../../three_d_tools/docs/static-gltf.md)。
ImportRecord 固定各资产 baseline，Prefab 内 Model 引用仍浮动；重建历史导入图使用记录中同时
固定的 Model 版本。

## HDR Texture 来源档案

`recipe.format = "hdr.texture.v1"` 严格对应 importer profile
`cell.environment-hdr-rgba16f-v1`。复用完整当前 schema 1 envelope；
不是把 HDR 包装为 glTF。其完整约束为：

- `selected_scene` 键必须存在且为 JSON `null`。glTF 的同名键仍必须为原有 u32 数字；
  missing 不等于 null，不推断默认 scene。四种既有 glTF importer 档案的 Record/Draft
  当前 JSON 字节由固定摘要回归约束，序列化次序和数字表示保持不变。
- 恰好一个非空 Root SourceFile；`root_name`、文件名和根身份一致。
- 恰好一个 `file/<root_name>` locator，使用 Host 提供的真实 SourceIdentity；
  禁止伪造 `scene/0`、Prefab、重复身份 locator 或未实际留存的 sidecar 文件。
- 恰好一个转换 outcome 和一个 SourceMap 映射；源身份就是该 Root 身份，目标没有
  local_id，必须 pin 正式 baseline Revision。input_objects/output_assets 均为 1。
  HDR outcome 只接受 Exact/Approximate，继续遵守对应损失规则；带 source 的 warning
  必须指向同一 Root。转换器量化和 EXR alpha 丢弃均保留原报告。
- `ImportRecordAdapter` 对该档案的全部资产引用声明 `expected_kind=Texture`；
  Project 检查真实 Catalog 类型和 pin 的资产归属。记录的 metadata 校验不冒充像素或
  跨块源文件全文校验。
- snapshot_digest 仍按既有 source_snapshot_digest 算法计算，HDR 恰好包含一个原 Root
  的 `(name, SHA, len)`；SourceMap/报告、依赖摘要、来源块和统计闭包使用共同校验。

来源工具的 `HdrTextureImport::source_record_draft()` 返回未解析 ImportRecordDraft。
它将每个 SourceChunk 通过 BlobId 去重为 `source-n` DataBlock，检查相同 hash 的长度，
再按原文件顺序构建 `BlobSpan { role, offset: 0, len }`。SourceChunk 不是 BlobSpan。
唯一 target_slot 是转换结果的 Texture candidate key；工具不分配正式 AssetId、Revision
或 UUID。Host 以 `pinned: true` 绑定同图的 Texture candidate，Project 解析为真实目标。

`ProjectHdrTextureImport` 将 Texture 和 Record 放进同一候选图，像素块由 Texture 引用，
原来源块由 Record 引用；没有未引用的 sealed staging 块。report.output_assets=1 统计
转换产物 Texture，Project 图实际发布两资产，额外 Record 不冒充第二个转换产物。
取消、权限、事务、Undo/Redo、保存和重开仍归唯一 ProjectSession。

包策略保持明确：选择 HDR Record 导出会沿其引用包含 Texture 和原来源；单选 Texture
只导出 Texture，不把已有 glTF Texture 的导出扩大成整个 Model/Prefab 导入图。
复制一对 Record/Texture 时，两处报告/映射目标一起重绑到复制后的精确版本，来源 bytes、
摘要和真实 SourceIdentity 保留。

来源数值与预算档案见 [HDR Texture 转换](../../three_d_tools/docs/hdr-texture.md)。
该档案和项目桥不等于环境引用、RenderRecipe 或实际 GUI/GPU 消费已接通。
