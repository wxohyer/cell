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

独立 Draft Texture 依赖闭包、Frontend 完整显示与 Host 实时任务是后续实现边界。
不得把候选正文伪装为 Author 工厂根，或将私有 view ID 当作 Saved revision 传给 Project IO。
