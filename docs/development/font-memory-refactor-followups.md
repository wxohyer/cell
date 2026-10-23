# 字体迁移中发现的后续事项

本页收集与字体后端本身无关的问题。按用户 2026-10-23 的范围要求，本轮不扩大修复，
不把未完成的通用控件改动混入字体阶段提交。

2026-10-23 合并后的源码复核、重点排序与旧代码清理范围见
[重点收尾实施计划（已批准）](font-memory-followups-closeout-plan.md)。
用户已批准编码及计划列出的旧代码清理；各项修复状态以[实施记录](font-memory-followups-closeout-progress.md)为准。

## Inspector 的有界结构查询

实际 Native 诊断已确认：`with_widget_bounded` 查询 Cube 长度控件返回
`SemanticsSnapshotError::UnsupportedWidget`。原 GUI PID26572 的 `TargetGeometry` seq4
记录这一类型；seq5 的失焦是之后的独立记录。关闭前原 Session 查询成功，仍为
Saved PR6、原 fresh cursor0、fully published；全程 CG0、字体注入0，正常关闭。

实际模板路径包含 `Collapse`、`Visibility(scene-component-parametric)` 和
`Visibility(scene-geometry-length-row)`。这些祖先没有实现既有 bounded child 访问方法，
默认返回 `None`；正常 Native 输入仍走原 Input 路由。现有简单 ScrollView/VBox fixture
通过，不等于真实 Inspector 的这条有界路径可达。

后续独立任务应补真实包装链回归，再处理固定 slot 的常数时间访问、header-extra、
开合动画、Hidden/Collapsed、索引/焦点/身份/预算拒绝，以及 Collapse 逐项 body 裁剪。
结构可达不能代替实际可见性，不应通过 legacy fallback、自动重建索引或缓存旧路径放开查询。

诊断与提案、原运行证据 SHA 见
[已确认并延期的查询问题](evidence/font-memory-f3-2026-10-23/bounded-inspector-deferred-r1.json)。
任务生成目录中的 `inspector-bounded-structure-staging-r1/` 只保留撤回授权时的 WIP：
未格式化、未编译、未测试、未审查，也未接入 QA。正式源码、字体候选及已测二进制均未覆盖，
不得把它当作可合入补丁或已修复结果。

原字体故障验收使用具体 Native 控件的 AX/窗口图像与实际输入轨迹核对目标，
原记录保留，不回写为通用查询通过。后续 C3 已补齐实际 Cube 字段包装链的有界访问、
逐项正文裁剪和 InputNumber 只读语义；集成回归及本次 Native 观察/正常重开已通过。
Web 通过正式新建 QA 项目完成字段观察与重开，目录导入和完整 Session 查询仍有明确限制；平台结论分列，见[收尾实施记录](font-memory-followups-closeout-progress.md#c3inspector-有界观察)。

## 公开探针报告保留与内存观测

最终候选原CLI十轮暖机低水位净增36.0508%，保留为失败；相同工作负载的流式报告观察控制
净增0.7434%，且101条owner/统计记录按预登记atlas身份双射后一致。原CLI会在输出之外
继续保留完整stage JSON Value，报告器的分配应在后续诊断工具任务单独处理。
不修改已冻结CLI工作负载来重写本轮通过，不把控制组结果覆盖原失败，也不将物理差额
未经分配归因全部归为字体缓存。详见
[资源对照](evidence/font-memory-f3-2026-10-23/coordinate-owner-resources-r1.json)。

后续 C4 已删除历史报告 Value 累积与最终整份复制，改为逐 stage spool 和有界回读，
同时移除恒零旧诊断生产接口。原失败报告保留，最终集成十轮实测独立归档；
验收状态见[收尾实施记录](font-memory-followups-closeout-progress.md#c4流式报告与旧诊断接口清理)。

## 自动化窗口与选中态观察限制

早期物理指针验收的窗口顺序门拒绝了动作，后续发现Inspector已无选中对象；该批CG送达为0，
没有形成新的字体故障或作者变更证据。本轮保留原拒绝与状态记录，没有放宽全局窗口门，
没有修复窗口路由或推断选中态变化的产品根因。字体专用最终场景已通过真实AXFocus与键盘输入闭环，
不据此宣称通用指针自动化问题解决。

本轮空窗采样后的OpenPanel准备还出现预定路径未可靠投递：原自有PID46914后来显示另一
ProjectID（标题为抛物线实验室），先前“未接入旧项目”的瞬时判断已明确更正。只读回执为
PR5/cursor0/fullyPublished、无pending；没有发作者编辑／Save／Run后正常关闭。后续以明确路径
新PID48415完成10轮，不把面板准备计入轮次，不按窗口标题推断真实根路径或外部行为原因。

## 最终Native Player控制观察

当前coor普通Player的模型／中文与播放推进、新进程重开均有实证。一次暂停AX操作返回后，
原只读角度224→188仍在变化，故稳定暂停未证明；不把已发操作当效果通过，不将未知原因归为字体。
先前键盘调用超时后先只读恢复确认压缩180，未盲重复。Stop仅正常应用Quit，不冒称独立Shell Stop。
后续应先固定真实输入送达与当前状态证据，再决定是否存在产品控制问题。见
[最终Native Player范围](evidence/font-memory-f4-2026-10-23/coordinate-owner-native-player-r1.json)。

## 既有Plot Sampling断言

Player两项 `pending_author_handler_blocks_parameter_freeze_until_its_queue_quiesces` 与
`two_curve_parameter_generation_replaces_old_geometry_together_without_advancing_runtime_in_pump`
分别在 `plot_tests.rs:541`／`:319` 的Sampling空点断言失败；旧Fontdue e312控制同样复现，
字体迁移阶段保留失败而未改政策或测试期望。后续 C2 已按现行 last-valid 合同修正这两项旧预期，
并加强完整分段/参数冻结/错误清理回归，见[收尾实施记录](font-memory-followups-closeout-progress.md#c2plot-合同回归)。
原控制回执位于任务生成物
`f2/player-plot-e312-control-receipt.json`，详细结果见[实施记录](font-memory-refactor-progress.md)。

## main 合并回归中的 Button 主题失效级别

2026-10-23 将字体分支合入 main 的完整 EUI 回归中，
`declarative_theme::color_tokens_only_repaint_while_metric_tokens_relayout` 对 Button
期望 Paint，实际得到 Layout。当前相关六个文件与合并前 main `cb1e45d20` 逐字一致；
独立源码审查将原因定位到 main 的 `c6838be49`：主题 patch 先 `set_size(Medium)`，
将显式字号 16 暂改为 14 并锁存 `layout_dirty`，随后恢复作者样式仍保留该标记。
这条状态更新不依赖字体排版；本轮未另建旧 main 二进制重复运行，也未修改其断言或控件。

完整 EUI `--no-fail-fast` 回归为 1054 通过、1 失败、9 忽略，唯一失败即此项。
按字体优先范围留待独立控件任务处理。原日志与独立审查保留在任务生成目录
`merge-main-2026-10-23/eui-all-tests-r4b.log` 和 `fixture-audit-r4.md`。

C1 已在独立收尾分支修复上述 Button 最终样式应用问题，完整 EUI 回归恢复通过。
具体提交阶段、Native/Web 观察与保留限制见[收尾实施记录](font-memory-followups-closeout-progress.md#c1最终样式一次应用)。
