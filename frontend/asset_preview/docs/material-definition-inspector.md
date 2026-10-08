# 完整 Material Inspector

`MaterialDefinitionInspector` 是当前 PBR 作者输入的临时展示与 Draft。它使用
`DEFINITION_INSPECTOR_TEMPLATE` 和原 `INSPECTOR_STYLES`，与 `MaterialInspector`
基础参数入口分别可用；同一 `ma-author-rows` 只能挂载其中一种实例。
Host 保留原 ProjectSession、作者读取、Command、异步回执与恢复责任。

## 完整字段与一次确认

表单编辑基础 PBR 六字段、IOR / Specular 三字段、光学薄片的透射混合量、Alpha（opaque / mask / blend）、
mask cutoff、双面，以及七用途完整纹理绑定。每个角色固定合法色彩空间和通道，
可选当前授权浮动或精确 pin 来源、UV0–3、UV 偏移／缩放／旋转、U/V 寻址、min/mag/mip。
不存在任意 LocalId、任意 JSON 或 Texture 像素写入入口。

数字输入使用 f64；IOR 只允许 0 或 >=1，HDR emission 与 specular color 允许大于1。
未触碰字段原值保留。每次连续输入只更新有界 Draft，最终 Apply 发出一个
`MaterialDefinitionApplyRequest`，沿 `scene_editor::MaterialDefinitionEdit` 构造
`material.definition_set`，再复用 `ThreeDResourceAdapter::prepare_material_action`。
取消只清尚未提交 Draft，已确认作者状态和历史不受影响。

原 `MaterialInspector`、`MaterialApplyRequest` 与基础操作仍保留，原调用者不必构造完整定义。

## 光学薄片作者参数

`ma-author-transmission-factor` 编辑 `PbrExtensions.transmission.factor`，使用 f64、
范围0–1、步长0.01。profile 保留原 `PbrTransmissionProfile::ThinSheet`；不提供玻璃预设，
不联动 roughness、metallic、IOR/specular、双面、Alpha、基础颜色 alpha 或纹理绑定。
薄片透射混合与 Alpha 覆盖透明度是不同参数。0 表示关闭；neutral 块的省略由 Domain
序列化负责，前端继续传递完整 typed Definition，不改写作者 JSON。

当前阶段仅支持这些作者参数的编辑和保存意图，预览尚不支持大于0的薄片透射，
表单在字段旁明确说明这一能力边界。Renderer 的 Unsupported 由视口报告；
普通反射或 Alpha Blend 画面不代表薄片透射已实现。

该字段复用原数值 segment、完整 Draft、取消与一次 `material.definition_set` Apply。
修改只写 factor，原 profile 与其余字段保留；已有正 factor 的材质编辑其他字段也保留新块。
通用 InputNumber 对有限越界输入按 min/max 夹取；这不是 Domain 放宽合法范围。
直接 typed 输入和正式命令仍拒绝负数、大于1以及非有限值，失败保留上次合法 Draft。
新字段自然进入 `same_nonbase` 的完整 extensions 比较；旧 scalar 预览不混用这类 Draft，
完整 Definition candidate 则带上原 baseline、source key、options generation 和完整透射块。

## 基线、权限与预览

Host 在作者读取完成时提供 `MaterialDefinitionBaseline`：完整 MaterialAuthorVersion、
author cursor、saved revision、dirty、一次计算的正文指纹及 session/view lease。
`MaterialDefinitionInspectorFrame` 同时携带现有 author、权限／pending、授权 Texture 选项和
options generation。正文仅在 owner／baseline 改变时解码，表单不每帧重新解析或 hash JSON。
选项最多512项，每个 label 最多512字节。来源或基线变化退休旧 Widget 输入与未提交 Draft。

`source: Option<&Arc<AuthorMaterialResourceSnapshot>>` 只影响预览资格。
像素闭包过大、加载失败或 GPU 不支持，不妨碍合法 Material 作者编辑。
有正式 proof 时，Draft Begin 冻结完整 source key；不得提交时换成最新闭包 key。
proof 的完整 owner 或依赖 key 改变使未提交 Draft 退休。

原 scalar 消费路径仅为基础参数变化复用已确认闭包；包含 IOR、Alpha、双面或纹理变化的候选
显示原已确认作者来源，即使同时改了基础值也不混用旧 texels。
表单只说明草稿尚未确认，预览的真实来源与可用效果由视口单独报告。
新 Host 可改用 `definition_preview_candidate` 与
[完整 Draft 预览](material-draft-preview.md)的独立 Anchor/Texture 依赖资格。
该 getter 保留原 Begin baseline/source key/options generation，Submitted 不套用最新 Frame。
独立消费者支持完整 metadata 覆盖及材质槽更新；它不伪造 Author proof，
前端 CPU／GPU验证也不代表某个 Host 已安装此新路径。

prepare 前后核实冻结 author cursor，正式准备与结束读取核实 Project/root revision；
Host 校验原 baseline 指纹／lease／options generation，Project prepared state 继续保护 apply。
表单控件禁用不代替 Project 的写权限与全部 Texture 读取授权。

## 未知与迟到回执

`MaterialSubmissionResult::Unknown` 保留精确 submitted 请求，禁用再次 Apply 与 Cancel。
同视图的选项／权限刷新不把未知结果转换成可重试 Draft；Host 必须在原 Session 查询正式 outcome。
仅确定 Applied／NoChange／Rejected 后才能解除 submitted。已过期基线的 Rejected 不恢复旧 Draft。
切换视图后，Host 仍须消费原项目确定的 Applied，表单返回 false 不表示作品未被修改。

## 验证边界

CPU 回归覆盖无 pixels proof 的完整表单、七用途一次请求、合法数字精度、非法值、取消、
完整 key/whole owner、cursor／lease／options 退休、Unknown 禁重试以及原基础 API。
薄片字段追加真实挂载控件的100次语义更新、完整 Cancel/Apply、GUI clamp 与 typed 拒绝分离、
readonly/stale、原七角色 pin/LocalId/UV/sampler 保留及 neutral omission 回归。
前端只断言作者状态未修改且更新期间没有发出 Apply；未据此前端检查宣称 Host History 已验证。
Command 的真实 Project／权限／保存重开回归由 scene_editor 的 material_actions 提供。
编译与 CPU 回归不代表 CellEditor 实际控件操作、GPU 画面或 Web 浏览器验收；Host 接线后的
这些证据应分别记录。
