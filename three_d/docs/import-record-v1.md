# ImportRecord v1

`cell.import_record` 是普通 Project Custom 资产，通过 `ImportRecordAdapter` 进入同一
候选资源图。扩展名 `.cellimport`；持久描述只保存有界 JSON 与 Blob metadata，完整来源
字节放在版本具名块中。历史与保留根遵循通用 Project 多 Blob 规则。所有独立描述、导入 Draft、SourceMap/ImportReport
和生成侧车必填 `format_generation: "cell-baseline-1"`，格式身份明确，schema 固定为1。

- `recipe`：当前静态档案 `gltf.static.v2` 或动画档案 `gltf.animated.v1`、root_name、selected_scene、snapshot_digest 和 locator/SourceIdentity sidecar。
- `sources`：原始 root、外部依赖、嵌入图像、生成 sidecar 的路径、身份、完整文件摘要/长度与顺序 BlobSpan。
- `blocks`：不大于 4 MiB 的 role/BlobId/length；源文件之间可以复用相同块。
- `source_map`：来源对象映射到真实 AssetId/稳定 local_id/已固定的 baseline Revision。
- `report`：转换器版本/档案、输入依赖摘要、outcome/损失/警告、预算与统计。

所有来源与 outcome 使用同一个 namespace，并属于 recipe sidecar；文件身份精确对应
`file/<name>`，生成 sidecar 对应 `generated/sidecar`，selected_scene 对应 `scene/<index>`。
locator 上限 1029 字节以容纳 1024 字节来源路径。SourceMap 与含目标的 outcome 必须一致，
同一资产不能混用不同 baseline 版本。一个 source identity 不能被多个 locator 复用。

root/外部依赖摘要清单重新计算 snapshot_digest，并与报告输入字节和 dependencies 比较。
来源块范围/长度、manifest/摘要、输出统计下界均在提交前校验；跨块完整文件摘要应在以后
重构文件时再次校验。当前逐角色读取不会一次重构所有来源，因此不声称已进行跨块全文校验。

`ImportRecordDraft` 只属于导入过程，target_slot 必须在 Project 分配真实且 pinned 的版本后
一次解析；不会作为最终资产存储。独立文本提交、缺失/额外绑定、缺源块和未知 schema
被拒绝。复制牵涉 baseline 目标重映射时，需要显式版本身份映射；当前拒绝该操作。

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
