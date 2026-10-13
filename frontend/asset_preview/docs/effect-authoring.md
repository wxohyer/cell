# Effect 参数作者编辑

Effect 文档在预览旁提供可滚动的参数表单。通用参数按体积层选择：采样质量、消光系数、
密度、噪声尺度、流动频率和颜色曲线已有关键帧的线性 RGB。高级参数包含随机种子、
烟气密度、烟灰、翻卷、平流、噪声旋转/扭曲、管道密度/基础流速和点火暖色/高温色。
未提供相应层、管道或点火定义的控件禁用。此表单不解释具体课件阶段或模型节点。

字段编辑只改变可丢弃 Draft，不编码整份文档、不发 Command，也不更新 Project Revision、
dirty 或 Undo。Effect 参数 Draft 与打开的 Scene Effect 绑定表单共同接入应用现有自动保存交互门禁；
确认或取消后经过正常静默间隔再允许自动发布，恢复日志仍照常同步。应用时才校验完整 Effect 定义，经 `effect.replace_document` 进入现有
EffectAdapter 和 ProjectSession。资源引用、曲线未编辑项、路径、遮罩及锚点完整保留；
无变化的完整定义被 Adapter 明确识别，不新增事务。

作者读使用 `read_author_document`，按 Project、Asset、Published Revision、作者 revision、
Session 绑定 generation、原 edit cursor、原正文 hash 及视图 lease 冻结基线。确认不改用最新
游标绕过冲突。Session 模式确认形成 AcceptedInSession，随后由显式保存或既有自动保存策略发布；持久模式沿正式
prepare/apply 路径。切换视图或取消只退役 Draft。已发出的写入仍消费原 Session 的确定回执。

表单提供“重读作者参数”和“核实写入结果”。未知写入保留原 Session、Command 与可用的
opaque outcome ticket；核实不会重放。没有 ticket 的 provider 明确返回不支持核实，保留未知
状态并禁止再次应用。保存、Undo/Redo 和权限变化退役投影或 Draft 后重新读取。

预览将当前授权 Author 或 Draft 编译为独立临时 EffectProgram。只允许原授权资源快照的
Project/Asset/Published Revision 和相同资源引用集合；资源闭包变化时等待重新加载。候选
不会改写 Saved ResourceVersion，取消恢复当前作者参数。Volume 样本通过静态渲染器的
opaque depth snapshot 接口在同一个 Host encoder 中绘制；Gaussian、体积、粒子使用独立
的受控 pass，最后执行显示映射。

自动回归入口：

- `effect_author_inspector_tests`：大量 Draft 更新、一次 Apply、原身份/hash、取消、权限降级、
  作者版本变化和未知写入核实。
- `effect_preview_tests::author_and_draft_effect_overlay_preserve_saved_source_and_reject_changed_resource_closure`：
  临时像素来源与资源闭包身份。
- `scene_editor` 的 `effect_adapter::author_tests`：无变化与完整正反 Diff。

这些 CPU 回归不等于实际 GUI 或 GPU 视觉验收；最终运行证据由应用验收记录提供。
