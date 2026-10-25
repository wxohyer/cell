# 完整材质属性表单

`MaterialDefinitionInspector` 编辑完整 PBR 定义，`MaterialInspector` 保留基础参数入口；
同一 `ma-author-rows` 容器只挂其中一种。Host 持有 ProjectSession、授权来源、命令与回执。
源码：[完整表单](../src/material_definition_inspector.rs)、[基础入口及重导出](../src/material_inspector.rs)。

## 字段与核心类型

| 类型/字段组 | 职责 |
| --- | --- |
| `MaterialDefinitionInspector` | 管理有界完整 Draft、字段交互和提交反馈 |
| `MaterialDefinitionBaseline` / `MaterialDefinitionInspectorFrame` | 冻结作者游标、版本、指纹、saved/dirty、会话/视图租约及授权纹理选项 |
| `MaterialDefinitionApplyRequest` | 一次完整 `material.definition_set` 请求，保留未编辑字段 |
| 基础/扩展 PBR | 基础六字段、IOR/specular、清漆、各向异性、布料光泽、次表面散射 |
| 透射/体积 | ThinSheet/Solid、透射量、RGB 透过率及世界衰减距离 |
| Alpha/纹理 | opaque/mask/blend、cutoff、双面与七用途纹理；精确 pin、UV0–3、变换和采样器 |

不接受任意 LocalId、任意 JSON 或 Texture 像素写入。数字保留 f64，IOR 为 0 或 ≥1，
HDR emission/specular color 允许大于 1。合法作者参数与 renderer 可消费能力分别判定。

## 草稿与命令

连续输入只更新 Draft；Apply 沿 `MaterialDefinitionEdit` 发出一次完整命令，Cancel 只丢弃未提交值。
默认 Cell Editor 使用 `prepare_session_edit` / `apply_prepared_session_edit`，
先接受修改、保存时发布；PublishedOnly 调用者沿正式发布计划入口。
未触碰字段、纹理角色、稳定身份、顺序与精确引用均保留，前端不改写作者 JSON 或中性块省略规则。

各向异性强度 [0,1]、旋转 [-π,π] 弧度；关闭强度保留旋转。透射量 [0,1]，
体积 RGB [0,1]、距离 >0；切换薄片/实体不联动其它材质字段。布料与 SSS 沿同一 Draft/Apply。
部分 InputNumber 对有限越界值按控件范围夹取，typed/Command 仍严格拒绝非法数值，不能混同两层规则。
详细作者与渲染资格见[各向异性](../../../editor/scene/docs/material-anisotropy-authoring.md)、
[布料光泽](../../../editor/scene/docs/material-sheen-authoring.md)、
[光栅透射](../../../render/docs/raster-transmission.md)、[实体玻璃](../../../render/docs/solid-glass.md)和
[SSS](../../../render/docs/subsurface-scattering.md)。

## 基线、来源与回执

正文只在 owner/baseline 变化时解码，不逐帧解析或 hash。纹理选项最多 512 项、标签最多 512 字节。
来源、cursor、权限、选项代际或租约变化退役旧输入及未提交草稿；控件禁用不代替正式授权。
预览 proof 可缺失：像素加载失败、闭包过大或 GPU 不支持，不阻止合法作者编辑。
完整预览使用 `definition_preview_candidate` 与[草稿资格管道](material-draft-preview.md)；
旧 scalar 消费者只预览基础字段变化，其它候选保持原已确认作者图像，不混用旧纹理。

Unknown 保留原 submitted 请求，禁止 Apply/Cancel，不盲重试。
确定完成后才解除 submitted；过期基线的 Rejected 不恢复旧草稿。
表单 `Applied` 也可表示 Host 已确定的 `AcceptedInSession`，不代表耐久发布。
会话接受未知不能冒造 durable ticket 或用发布恢复重置历史；切视图后仍由原 Host 消费迟到回执。
保存、Undo/Redo 后重新读取正文、cursor、saved revision 和 dirty，不能仅靠 Published revision 判定有效。

表单根启用视口绘制裁剪：只绘制滚动裁剪附近 32 逻辑像素内的行，
保留完整测量、几何、Widget ID、焦点、租约和 Draft；不是卸载或回收作者控件。

## 验证入口

```bash
cargo test --locked -p asset_preview material_definition --lib
cargo test --locked -p asset_preview material_inspector --lib
```

检查完整请求、字段精度、连续编辑/取消、基线退休、Unknown 与原基础 API。
正式命令、权限和保存重开由领域/Host 测试验证；CPU 表单检查不等于 Native/Web 或 GPU 验收。
