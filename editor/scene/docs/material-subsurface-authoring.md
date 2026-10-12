# 次表面散射作者合同

`PbrSubsurface` 属于 `cell_3d::asset`，是完整 Material 作者定义的一部分：权重、
RGB 平均自由程、尺度、HG 方向性。参数定义、支持范围与近似见
[次表面散射渲染](../../../render/docs/subsurface-scattering.md)。

作品写入沿现有唯一入口：`Input → MaterialDefinitionInspector Draft →
MaterialDefinitionEdit → material.definition_set → ThreeDResourceAdapter →
ProjectSession prepare/apply → 一次 Transaction → 完整语义 Diff / Revision`。
六个 Inspector 数值项只改临时候选；应用才冻结原基线并发送一次完整命令。
取消、无修改、过期基线和权限拒绝沿已有 Project 合同，不增加 GUI 专有存储或历史。

无窗口调用者使用相同 `MaterialDefinitionEdit` 与正式会话语义请求。默认生产路径经
`prepare_session_edit` / `apply_prepared_session_edit` 一次接受，显式 Save 才发布；
PublishedOnly 保留 `prepare_material_action` 计划入口。
完整 extensions 要求恰好 IOR/specular 三键及 transmission、clearcoat、volume、anisotropy、sheen、subsurface 共九键。
必须提供完整 `material.subsurface` 对象及 weight/radius/scale/anisotropy，不填缺省字段
来覆盖已接受内容。旧 `material.pbr_extensions_set` 只编辑已有 IOR/specular 三参数，
完整保留 transmission/volume/clearcoat/anisotropy/sheen/subsurface 作者值。

作者正文的默认 SSS 块省略；非默认关闭参数仍编码。未知／重复字段、数组代替对象、
显式 null、非有限值、非正半径／尺度以及超出方向性区间都被拒绝。
原生 ResourceImportDraft 保留完整定义；glTF 当前没有映射到本物理参数模型的已支持
SSS 扩展，因此普通 glTF 导入保持中性 SSS，不推断颜色或把透射改解释为次表面。

编译和语义草稿回归不能替代实际窗口操作。GUI 验收应创建闭合双面非金属材质，
调整散射参数，应用、撤销／重做、保存、关闭重开，再分别运行光栅与光追预览。
