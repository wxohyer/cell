# 领域跨资源关系校验

`ProjectDomainAdapter` 可显式启用只读关系校验。例如作者文档引用另一个资源中的稳定成员，
Project 检查资源权限和保存版本，领域检查该成员确实属于所引用的描述。
通用框架不依赖 Scene、Model、UI 或渲染类型。

此能力默认关闭。Scene/Prefab Adapter 已显式启用，v2 稳定成员绑定的格式与项目屏障见
[领域格式](../../three_d/docs/material-bindings-v2.md)；材质编辑与预览仍按后续批次交付。

## 领域协议

Adapter 的 `validates_relations()` 返回 `true` 后，Project 调用 `validate_relations`，
传入本资产 ID、作者正文和只读 `ProjectDomainDescriptors`。

- `Complete` 表示领域关系成立。
- `Require(Vec<ProjectDomainAssetReference>)` 声明需要的描述；Project 完成授权、版本归属、
  资源种类和摘要检查后再次调用同一验证器。领域可先读 Definition，再请求其使用的 Model。
- 每轮 Require 必须至少新增一个可用的 `(AssetId, RevisionId)`；空请求、只有缓存命中
  或超出轮数均拒绝，不能无限循环。
- 描述包含实际 AssetId、保存 RevisionId、资源种类、摘要和共享只读字节。领域读取成员前
  仍需验证其格式和完整身份；缓存可能包含其他根已加载的描述，不能用缓存存在性代替领域校验。
- 同一资源种类存在多个匹配 Adapter 且其中有关系校验器时，明确拒绝歧义，避免注册顺序
  隐藏校验器。未启用关系校验的既有领域保留原来的匹配行为。

本协议不自动枚举或展开依赖资产的全部引用。多跳语义由当前领域验证器判断，
`referenced_assets` 继续负责正式引用索引和删除保护，二者应描述一致的领域身份。

## 保存版本与作者根

关系依赖只读候选 Catalog 的当前保存 revision，或明确指定的精确 revision。
即使依赖资产另有未保存草稿，也不能替换该保存描述。固定版本必须属于该资产，
要求的资源种类在缓存命中时也重新核对。

解析依次使用完整候选的 `new_objects`、摘要与长度精确匹配所选 revision 的工作副本、
对象存储。工作副本只提供已知字节；它不能证明对应 CAS 文件仍完整，因此边界还会独立
复核已发布描述对象。缺失、长度错误和摘要错误均明确拒绝。

写操作保守扫描全部活动且启用校验的领域资产，校验保存 baseline 和不同的草稿/初始正文。
这能覆盖“修改依赖却未修改引用方”和旧项目缺少引用索引的情况。当前不以索引做增量裁剪；
操作者必须具备这些根及实际读取依赖的 `asset.view` 权限，缺少权限时拒绝整次候选操作。
大项目或分区权限场景的优化需要后续完善的入边索引与明确授权策略，不能直接跳过未知引用方。

单文档读取采用相同的两份根规则：保存 baseline 无效时，修好的 dirty draft 不能让重开
校验通过。只返回请求的作者文档，不把内部依赖描述透出为查询结果。
已保存快照只通过关系验证，不会因读取而创建工作副本或推进历史。

## 候选、发布和恢复

| 路径 | 关系门禁 |
| --- | --- |
| 普通 Action、保存、导入文件、复制 | 在完整候选操作应用到隔离状态后校验；prepare/dry-run 无写入 |
| 候选图导入 | 所有描述和 revision 完成后校验，读取尚未发布的新对象，结果不依赖导入顺序 |
| 应用已准备命令 | 重验授权、状态、Head 和关系；关系读取的资产/对象集合须与准备时一致 |
| 外部修改接收 | 接收后的完整候选执行同一检查 |
| Undo/Redo | 在候选恢复状态上重验；dry-run 同样检查，失败不移动游标 |
| Checkpoint | 对当前领域根校验后保存，包含所读取描述的发布守护 |
| 作者读取、语义查询、文档重开 | 同一领域根和保存依赖规则，读取前后固定 Head |
| 领域迁移 | 准备与应用检查候选，描述守护进入可恢复迁移记录与最终发布日志 |

校验结果保存读取资产、描述摘要/长度及最低项目 epoch。准备命令将资产读取加入授权需求，应用时再次授权。
发布把已存在的描述加入只读 retained targets，新对象由不可变写入目标保护。
已存在的 CAS 描述不会被相同字节的工作副本偷偷修复：它必须通过原对象完整性检查。
这些守护在进入 Applying、安装内容及恢复时继续生效，不能只依靠准备阶段的一次读取。

发布途中发生故障时，内存状态与历史不推进；有持久意图的未知结果要求恢复。
恢复可能完成已经审阅的发布，不等同于取消操作。描述仍损坏时不能推进 Head；
修复损坏后只继续日志中的确切候选，不重新计算另一组领域绑定。

未超过 epoch 4 的领域迁移沿用 schema 1（无关系证据）或 schema 2（含证据）。
目标 epoch 5 使用 schema 3 并持久化 target_epoch=5，旧恢复器不能忽略新目标后按旧版本恢复。
pending 与恢复共用版本规则；已完成的意图不会阻止再次迁移或重开。

`minimum_document_epoch(bytes)` 默认调用原 `minimum_project_epoch()`，让兼容多个作者格式的
领域按每份正文声明要求。启用关系校验的候选保存 baseline、不同作者正文以及已加载的
精确版本均累计要求；写入、Undo/Redo 和领域读取需满足当前 Head 屏障。
原始 content 读取也检查已注册 Adapter 的正文要求，此检查不依赖关系校验的 opt-in。
显式迁移用该要求计算 target_epoch，准备时不写入；当前支持 Head 2–9，新建仍为 4。
基本内嵌行为格式最低 epoch 8，其迁移 Intent 使用 schema 6 和 `target_epoch=8`；旧 writer 的
Head、Journal 和 Intent 版本接受范围均拒绝这一屏障。既有文档不因打开或注册 Adapter 自动升级。
第一条屏障 Journal 即声明目标 epoch，Journal/Head 祖先链不得倒退。epoch 5 继续使用
既有引用式 Session 格式，不升级 db 资源描述或引入具体领域数据。

项目 MetadataOnly 打开仍先恢复通用状态、随后注册 Adapter，不声称打开项目即全量领域验收。
受信宿主替换策略不改领域正文/版本，因此不调用需要用户读取授权的关系检查；
之后的领域读写使用新策略重新授权。未注册/未启用的领域不会自动获得关系保障，
新作者格式须声明其项目 epoch，并通过显式迁移阻止旧写入者绕过协议。

## 预算与验证

每次候选校验最多使用 16 MiB 单描述、64 MiB 累计描述字节、2048 份描述、16384 次读取要求，
每根最多 32 轮（含最终 Complete 回调）。保存 baseline 和不同作者正文均计入预算；
缓存按完整资产/revision 去重。每轮及 I/O 边界检查取消，资源预算失败拒绝整个候选。
仅解析必要的 `content` 描述，不为验证成员下载几何或纹理数据块。

边界对已发布 CAS 的独立复核使用另一份同样有上限的读取预算；准备、应用和发布还会重查。
这些是明确的重复校验成本，不宣称一次 I/O。调用者更小的 `OperationContext` 字节预算仍有效；
作者读取的 `max_bytes` 限制也会约束该次关系校验，依赖较多时可能要求更大的读取预算。

回归入口：

```bash
cargo test --locked -p cell_project --test domain_relations
cargo test --locked -p cell_project --lib domain_relations::tests
cargo test --locked -p cell_project --lib relation_publication_tests
# 使用匹配版本的 wasm-bindgen-test-runner 与 ChromeDriver：
cargo test --locked -p cell_project --target wasm32-unknown-unknown --test web_domain_relations
```

项目集成使用小型成员引用领域，独立于三维格式；覆盖保存版与草稿、无索引入边、联合复制、
精确版本、Undo/Redo、各作者读取入口、迁移、权限及故障恢复。
Web 回归使用真实 Chrome/IndexedDB，关闭该测试数据库的连接后只读重开，检查保存依赖与
baseline/draft 不变量；不把此存储测试算作编辑器页面或画布的视觉验收。
构建和测试的实际结果由[本批实施进度](../../docs/development/three-d-implementation-progress.md)
记录，GUI 与三维材质效果另行验收。

M3 动态 Pin、Handle/Resource、函数和任务要求 epoch 9，迁移 Intent schema 7。
新版行为适配器以 9 为新建/迁移目标，保持原正文 schema 3/4/6；正文已有 basic 字段
仍可声明最低 8。Head 和恢复 Intent 在任何作者修改前拒绝不兼容 writer，不依赖旧 decoder
是否忽略未知 JSON 字段。只读 `author_cursor` 端口在 memory-first provider 中返回完整
Session/seq，在 published-only provider 中为 None，用于运行闭包的一致性复核。
