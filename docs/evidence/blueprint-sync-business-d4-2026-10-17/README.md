# M6D4 同步声明错误与显式捕获

本版必要功能验收已完成，Main以E3正式 `522efcc6` 为基线。**Web原2ms为软截止：r10初次冷Run和
保存冷开首Run均出现系统Timeout，全部保留；后继有限独立Run的业务CODE不改称冷首成功。
本版不保证无条件冷可用或零超时，时长不归因于单一JIT/GC。** 系统Timeout保持技术失败，不能误捕获为Business。

独立 `cell.sync-number-errors.v1` 使用冻结声明索引内部终止；仅显式Capture Business增加同步成功/失败流，
普通Propagate仍纯数据。未知索引/Trap/取消/权限/预算不可捕获，首系统fatal优先，Business必退池。
原完整Run/Owner/Instance/Invocation/source/grant、原包digest及原预算保持，不含D5epoch/E4开关。

## 实际产品与功能

- **Native r06**：[最终收据](native-r06/native-receipt.json)、[签名产品](native-r06-handoff.json)。首CODE、
  3→7、4→9；恢复-3一次正式Command+Save，正常Quit0、新instance冷开CODE及完整baseline核对。
  编辑后两Run只核对下一prepare前body/value，不称独立完整paired runtime checkpoint；作者模块沿r01。
  4→9图有Audio Xrun INFO，不称全App无诊断。QA为原r3的37文件精确copy，非opt控制36文件导出。
- **Web r10**：[最终收据](web-r10/final-receipt.json)、[产品交付](web-r10/delivery.json)，loaded
  `cell_editor-9cae7ae8b2d4f23f_bg.wasm`，HTTP14身份保持。固定三次全部保留：首系统Deadline、后两CODE；
  独立3→7（d3d102e98dff）、4→9（9e19e2f6a1fc）。连接状态确认Propagate被NeedsRebind拒绝，
  取消Draft/reselect仍Capture/input4/4nodes5wires。恢复-3并Save，reload/标准Open/精确授权后首系统Deadline，
  唯一独立控制Run63f8714db1fa输出原CODE。撤销精确1451…包后新准备拒绝，所有Run均正常Stop。
  最终可见-3/Capture/4nodes5wires与原source；没有完整Web作者Query/history/cursor，不扩称权威精确不变。

关键原图与无损raw在native-r06/及web-r10/。恢复-3时曾有未确认的minus-only Draft，完整粘贴后确认一次；
最终Save/cold可见值核对-3。这些输入事实、原失败及有限控制次数均保留在正式收据。

## 组件与实现边界

[原组件54](component-closeout.json)保留各段受测来源，精选[Native5](native-business5.json)/原log。
[r5 split记录](native-r5/split-gates.json)：prelink2/business5绿，旧QA2为0/2；仅opt3对照export通过/旧lease失败，
测试close/drain/Weak0修复后原exact1通过。不称同源QA2全绿或根治超时。Wasmtime dev opt3不改预算；
准备期store-independent Linker/InstancePre保留，每call仍真实新Store/Instance。原helper8f不重建/重签。
打包ignored __pycache__使外层全文件guard停止，原product gate source_equal=true、编译输入未变；不扩大修补。

正式Web使用独立web-dev整体2、SDK/blueprint3，断言/overflow与release入口保持，Native dev不变。
Prepared最多储备一份无Frame/Owner/Run授权的Host imports，通过原门后一次移取，活跃时储备已空；
正常缺货走原工厂，污染/借用冲突拒绝。GuestInstance、收费、2ms仍在invoke，非实例预热或新复用模式。
失败后有界Core/SDK时序诊断不延长预算，不改变首错误优先。

[r09两个独立harness](web-r09/components-receipt.json)分别bindings2=2/0、Business5=5/0；
[r10两个诊断harness](web-r10/components-receipt.json)分别Core3=3/0（86filtered）、SDK1=1/0（2filtered）。
不把它们合成同harness或新成本结果，旧r4/原54保原身份。Native旧r3、Web r4/r08等原红均保留，
r08[首冷拒绝](web-r08-unaccepted.json)不改绿；r09 App首Run的原advance Timeout保留在外部原收据，r10不回填其未采到的阶段。

## Main与检查

初始42代码路径按[接入映射](Main-source.json)等于be11；后续批准的Native预链接、测试租约/profile、
[r08](r08-applied.json)、[r09](r09-applied.json)、[r10](r10-applied.json)各按真实source单列，未伪造全树等价。
Root依赖/格式登记门已通过；全fmt及后继受改Rust定向fmt按各自收据保留，不重复Cargo/成本或既有组件。
本轮最终文档和新增文本空白检查见checks.json，Root负责stage/cached diff与正式提交。
