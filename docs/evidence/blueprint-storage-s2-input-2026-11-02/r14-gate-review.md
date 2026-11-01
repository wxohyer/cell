# S2 r14 Run gate 窄审

2026-11-02；只读 Main `c54cce5d + S2 r14`，未改源码、未运行 Cargo。
冻结清单：`qa/main-s2-run-gate-r14-freeze-manifest.json`，95 rows，digest
`4346d36ed5d097c751537012a0f0c38a3424bc6eeea563d41006ac82ea6a98b8`。
95 个路径实际 SHA 全部匹配；相对 r13 原81路径仅 `ui.rs` 改动，其余80一致。

**结论：本次限定改动未发现确定 P1/P2，Run gate 静态接线可签回。**

- 原 update 开头的输入批次 gate冻结、`author_start_gate` 对冻结值与live事实的保守合并均保留；没有在Esc处理过程中提前把本批执行门改为Ready。
- `settle_application_run_gate` 位于 `process_frame` 中作者actions、可用receipts、settings/navigation、布局处理之后，且在最终titlebar投影之前。它重取完整 `current_live_gate`，真实Pending、Draft、settings阻断不被强行清空。
- 结算后剩余主要是投影/render。`editor_ui_after_frame` 的后置工作为观察/已派发输入回执/有校验的选择处理，不是同批Run执行旁路；其后palette同步也不直接执行运行或作品命令。
- gate实际变化时仅刷新三个既有explicit Run菜单项，仍经原 `explicit_run_command_enabled_with_gate` 核target、live/pending及activeRun；没有调用全 `sync_command_states` 增加额外作者查询，也没有新常驻唤醒或Muda生命周期变更。
- 菜单使用普通 `with_widget_mut`，与 `Menu::set_item_enabled` 会重建行/水平弹层的行为相符，未错误使用preserving_structure接口。

测试源码边界已核：新测试检查完成的真实update/process_frame后的保留Run widget，不再手动调用titlebar同步或补输入；覆盖未确认字符串、Esc恢复、同批raw Run activation拒绝，以及作者bytes/cursor/revision/dirty/history不变。另一个测试使用实际暂停writer，结算后仍为Pending且不能启动。两条automation lifecycle预期从旧DraftActive改为实际Pending，并新增确切回执错误/未运行断言，没有放宽为Ready。

此结论只证明源码位置与门禁逻辑，**不声明测试已运行、Runtime已通过或新App已验收**。r13的SDK输出16、保存与新PID闭环是旧候选证据，不能替代r14新包的原Esc复现及回归。QA首编/测试/实际GUI结果独立记录。
