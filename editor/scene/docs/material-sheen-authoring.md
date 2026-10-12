# 布料光泽作者合同

`PbrExtensions::sheen` 保存 `PbrSheen { weight, roughness, tint }`，共五个 f64。
默认是 `0 / 0.5 / [1,1,1]`；所有分量在 `[0,1]` 且有限。tint 是线性 RGB。
权重 0 或全黑 tint 关闭视觉层，仍保留其它已设置参数。只有完整默认块才省略序列化。
沿用当前 schema 1，没有新增资源引用、纹理用途、持久 ID 或转换器。
wire 只接收对象，未知字段、重复字段、显式 null 和列表别名拒绝；缺字段补当前默认。

完整 `material.definition_set` 必须包含九个扩展键：ior、specular_weight、specular_color、
transmission、clearcoat、volume、anisotropy、sheen、subsurface，键名沿用 `material.` 命名空间。
Sheen 对象必须恰好包含 weight、roughness、tint；完整 Command 不采用 wire 缺字段默认。
完整 snapshot 与正反 Diff 由既有 `extension_value` 包含所有字段，休眠参数变化也是作者修改。
旧三字段 `material.pbr_extensions_set` 只修改 IOR/specular 并保留完整 Sheen。
基础参数与纹理操作继续保留所有扩展。

Inspector 追加 `ma-author-sheen-weight/roughness/tint-r/tint-g/tint-b` 五控件，复用既有
f64 Draft / Apply / Cancel。连续更新不改变 Project 正文或历史，Apply 发送一个完整
`MaterialDefinitionEdit`，由默认生产会话的 `prepare_session_edit` /
`apply_prepared_session_edit` 一次接受，显式 Save 才发布；PublishedOnly 继续使用
`ThreeDResourceAdapter::prepare_material_action` 的发布计划。
Undo/Redo、冲突、权限、保存与重开由原 ProjectSession 承担，没有 UI 专用作者入口。
合法但当前渲染不支持的组合可以保存，由 Renderer 给出明确原因。

Optional glTF `KHR_materials_sheen` 的无纹理字段映射为 weight=1、tint=sheenColorFactor、
roughness=sheenRoughnessFactor；来源默认是黑色 / 0。导入结果明确标记 Approximate 并报告
Charlie 参考与 Cell LTC 微纤维模型的差异。required 扩展继续拒绝；有任一 Sheen 纹理时
整块只保留来源 snapshot 并报告 loss，不做静默半转换。作者自有五参数独立于来源能力。

材质运行模型、派生 lane 和数值边界见[布料微纤维光泽](../../../render/docs/cloth-sheen.md)。
首版的 CPU 回归覆盖严格 wire、完整 Diff、旧操作保留、准备取消、一次事务、Undo/Redo、
保存后只读重开，以及真实挂载控件的 100 次 Draft 更新、Cancel/Apply 和七用途纹理保留。
这些检查分别证明各自层的行为；Native GUI、Web、GPU 与 Cycles 实际画面需要单独证据。
