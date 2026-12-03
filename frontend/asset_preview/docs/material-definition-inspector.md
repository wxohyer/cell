# 完整材质属性表单

材质资源在工作台的属性页使用 `MaterialDefinitionInspector` 编辑完整 PBR 定义。
Host 持有 ProjectSession、授权来源、命令与回执。
材质定义沿用 UI Inspector 的标题、分组头和双列字段样式。纹理用途使用次级分组头，参数标签与上方 PBR 字段对齐。
实现见[属性面板](../src/material_definition_inspector.rs)和[字段挂载与投影](../src/material_definition_rows.rs)。

打开模型时，`ModelDocument` 的视口从模型资源快照读取原始材质用于浏览。
场景中的材质槽引用和固定版本由 Scene Inspector 管理。
见[模型预览来源](../src/model_preview.rs)和[Scene 属性面板合同](../../scene/docs/inspector.md)。

## 字段与核心类型

| 类型/字段组 | 职责 |
| --- | --- |
| `MaterialDefinitionInspector` | 管理有界完整 Draft、字段交互和提交反馈 |
| `MaterialDefinitionBaseline` / `MaterialDefinitionInspectorFrame` | 冻结作者游标、版本、指纹、saved/dirty、会话/视图租约及授权纹理选项 |
| `MaterialDefinitionApplyRequest` | 一次完整 `material.definition_set` 请求，保留未编辑字段 |
| `MaterialApplyRequest` | Host/Project 调用方可发出基础 `material.pbr_parameters_set` 请求 |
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
来源、cursor、权限、选项代际或租约冲突时退役不再有效的未提交草稿。
同一材质收到正常确认后保留已挂载控件，更新作者游标和权威值。
确认暂时锁定输入动作和确认按钮；实际只读权限由对应编辑器状态显示。
预览 proof 可缺失：像素加载失败、闭包过大或 GPU 不支持，不阻止合法作者编辑。
完整预览使用 `definition_preview_candidate` 与[草稿资格管道](material-draft-preview.md)；
旧 scalar 消费者只预览基础字段变化，其它候选保持原已确认作者图像，不混用旧纹理。

Unknown 保留原 submitted 请求，禁止 Apply/Cancel，不盲重试。
确定完成后才解除 submitted；过期基线的 Rejected 不恢复旧草稿。
表单 `Applied` 也可表示 Host 已确定的 `AcceptedInSession`，不代表耐久发布。
会话接受未知不能冒造 durable ticket 或用发布恢复重置历史；切视图后仍由原 Host 消费迟到回执。
保存、Undo/Redo 后重新读取正文、cursor、saved revision 和 dirty，不能仅靠 Published revision 判定有效。

## 分组与字段更新

默认展开基础 PBR 和表面与透明。高光与折射率、各向异性、清漆、布料光泽、透射与体积吸收、
次表面散射以及七类纹理可单独展开。字段行使用共享 `InspectorPanel` 保留控件，
`InspectorController` 在读取之前按已挂载的字段订阅路由变化。

基色、自发光、高光色、清漆染色、布料染色和体积透过色各用一行 EUI `ColorPicker`。
点击色块会在字段旁展开 RGB 通道和一排常用色。基色支持 Alpha。调色器在显示用的 sRGB
与材质的线性 RGB 之间转换，未改动的通道保留原始精度。展开「HDR 精确线性值」可直接输入
自发光和高光色超过 1 的分量。展开时色块和对应通道联动，收起时仅更新颜色行。
次表面散射的三个自由程分量以世界长度计量，使用数字输入。

普通参数编辑只读取自己的字段。透明方式与其 Alpha 截断值、纹理绑定有无与其 UV 和采样设置
使用显式依赖。折叠组移除字段控件和订阅。重新展开读取同一作者版本或当前草稿，
已经完成的草稿修改保留；收起正在编辑的字段取消该段连续交互。
视口滚动保留展开组内控件的身份、焦点、原生弹层和草稿，按视口裁剪绘制。

`CELL_INSPECTOR_TRACE=1` 在桌面端记录本面板的字段读取数、实际控件写入及键、
按钮写入和行的挂载变化。输入控件已自行回显的值无需重复写入。

## 验证入口

```bash
cargo test --locked -p asset_preview material_definition --lib
cargo test --locked -p asset_preview material_inspector --lib
```

第一组检查当前面板的完整请求、字段精度、连续编辑/取消、基线退休和 Unknown。
第二组检查基础请求的命令 schema、数值精度和原定义字段保留。
正式命令、权限和保存重开由领域/Host 测试验证；CPU 表单检查不等于 Native/Web 或 GPU 验收。
