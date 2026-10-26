# UI 前端两条基线与文档链接收尾

## 范围与基线

本轮基线为 `30543066`，仅修复两条此前明确保留的 UI frontend 失败和两处历史文档链接。
生产 Runtime 容量预算及其回滚实现不变，不修改作品格式、Project 生命周期或旧创建夹具。
测试由 GPT-6.1·轻度独立执行。生成物根为
`/Volumes/App/codex/eui-frontend-baseline-fixes-2026-10-27/`。

## 可创作控件图标

正式 `author_widget_tags` 在本轮 feature 路径下返回27项；未映射的正好是
BorderBeam、ColorPicker、ProgressBar，均落入普通节点后备。

本轮为三项补齐 Cell-owned symbolic SVG（24默认、16光学源），通过正式manifest/生成器
发布 `builtin::widgets::{BORDER_BEAM,COLOR_PICKER,PROGRESS_BAR}`，前端复用它们的稳定引用。
没有把它们映射成无关控件来消除断言，也保留未知扩展的后备。
原覆盖测试继续检查全部正式可创作tag和布局别名，并增加三项精确语义key及实际嵌入包可解析性。

## 容量回归为何调整夹具

旧例先给TextInput写入1MiB长文本，再追加4字节，期望Runtime容量错误。
独立反例证明本机该事务先命中字体`AtlasCapacity`：Scene拒绝不可呈现输入、返回空动作，
尚未走到运行状态候选容量验证。因此原断言测到了不同层，不代表容量回滚失效。

修后保留并加强以下边界，不降低生产上限、不绕过字体呈现验证：

1. 超过1MiB的Host写入仍返回`runtime.capacity`，恰好1MiB可写入；渲染前恢复短值。
2. 输入段使用正常可呈现的`seed`，按正式`set_state_budget(retained_value_bytes())`
   分配当前占用的预算，再追加`over`，稳定触及真实总状态容量门。
3. 错误字段必须是`runtime.capacity`且字体没有错误；模型三节点、TextInput控件和保有字节均回滚。
4. 失败前的输入lease退休，迟到输入以`runtime.lease`拒绝。
5. 后续空帧的业务事件、actions和ui_events全部为空，原值和字节账保持。

## 两处文档链接

历史光追评审中的 `navigation_diagnostics.rs` 和 `cpu_budget.rs` 链接由旧worktree绝对路径
改为仓库相对路径，均指向现存正式源码；原评审正文、历史基线及未验限定保留。
不依赖已移除的 `/Volumes/App/worktrees/ca75/Cell`。

## 验证结果

| 门禁 | 结果 |
| --- | --- |
| 两条原exact回归 | 2/2通过 |
| UI frontend完整lib，无skip | 203 passed、1 ignored、0 failed、0 filtered |
| cell_icons builtin/test-fixtures | 44 passed；doctest实际0 |
| 图标生成器同步 | 通过 |
| 生成器Python回归 | 6 passed |
| 全库check_docs | 通过，两条既有失效链接已关闭 |
| fmt与diff检查 | 通过 |
| UI frontend wasm32 | 通过 |

实际 `IconRegistry::prepare_raster` 生成三glyph×16/24/32逻辑尺寸×DPR1/2共18个非空结果，
深浅背景诊断图由独立QA和主代理复核，轮廓可辨、未见裁切。诊断图按物理像素原大展示，
DPR2列更大不是UI逻辑尺寸变化；本轮不将其说成Native/Web完整交互验收。

修复边界提交：图标`a71cdca8`、容量夹具`fe64336b`、相对链接`92281dd4`。
QA验证快照与提交后源码/资产SHA一致，原失败日志、独立probe、命令/返回码与光栅清单
见[证据记录](evidence/baseline-closeout-2026-10-27.json)。

此前验收文件中的201通过/2失败、两条排除及文档阻断属于其原代码快照；本记录是后续收尾，
没有追溯改写旧包、旧测试或旧平台限制。未扩大到旧Project创建夹具、全workspace门或新GUI操作。
