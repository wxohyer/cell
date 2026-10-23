# 字体迁移中发现的后续事项

本页收集与字体后端本身无关的问题。按用户 2026-10-23 的范围要求，本轮不扩大修复，
不把未完成的通用控件改动混入字体阶段提交。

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

当前字体故障验收使用具体 Native 控件的最新 AX/窗口图像与实际输入轨迹核对目标，
保留原字体故障、Draft、Input、Project Command 和作者状态保护规则；不声称上述通用查询已恢复。

## 公开探针报告保留与内存观测

最终候选原CLI十轮暖机低水位净增36.0508%，保留为失败；相同工作负载的流式报告观察控制
净增0.7434%，且101条owner/统计记录按预登记atlas身份双射后一致。原CLI会在输出之外
继续保留完整stage JSON Value，报告器的分配应在后续诊断工具任务单独处理。
不修改已冻结CLI工作负载来重写本轮通过，不把控制组结果覆盖原失败，也不将物理差额
未经分配归因全部归为字体缓存。详见
[资源对照](evidence/font-memory-f3-2026-10-23/coordinate-owner-resources-r1.json)。

## 自动化窗口与选中态观察限制

早期物理指针验收的窗口顺序门拒绝了动作，后续发现Inspector已无选中对象；该批CG送达为0，
没有形成新的字体故障或作者变更证据。本轮保留原拒绝与状态记录，没有放宽全局窗口门，
没有修复窗口路由或推断选中态变化的产品根因。字体专用最终场景已通过真实AXFocus与键盘输入闭环，
不据此宣称通用指针自动化问题解决。

本轮空窗采样后的OpenPanel准备还出现预定路径未可靠投递：原自有PID46914后来显示另一
ProjectID（标题为抛物线实验室），先前“未接入旧项目”的瞬时判断已明确更正。只读回执为
PR5/cursor0/fullyPublished、无pending；没有发作者编辑／Save／Run后正常关闭。后续以明确路径
新PID48415完成10轮，不把面板准备计入轮次，不按窗口标题推断真实根路径或外部行为原因。
