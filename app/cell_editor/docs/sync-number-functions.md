# 同步 Number Function（M6D3）

同步 Number 函数可以直接连接数据口计算结果，无需 Task 的执行线或等待完成。
本版支持一个 Number 输入、一个 Number 结果；沿用项目函数包、节点库、Inspector和执行授权。
本版r3已完成17项受影响测试、Native/Web产品及必要实际流程；一次真实截止拒绝独立保留，不承诺每次Run都成功。

## 使用

1. 从“文件 → 导入函数包…”导入符合 `cell.sync-number.v1` 的 `.cellfn`，确认导入并保存项目。
2. 在节点库找到导入的函数并创建节点。同步 Function 只有数据引脚，不连接 `exec/completed`。
3. 在 Inspector 设置输入并确认；取消未确认输入不会提交作品。失焦可能确认输入，不能把切换面板当取消；需要取消时用明确取消或Esc。参数与连线可随项目保存，支持 Undo/Redo。
4. 用事件驱动消费结果的节点。例如验收函数 `2x+1`：输入3，连接 Function结果→Print，
   BeginPlay→Print；运行时应显示7。输入改4并确认后应显示9。
5. 在“运行 → 函数包执行授权…”核对确切包后允许本次执行，再运行。关闭应用/页面后，
   正式重开项目并重新授权；旧会话授权不会随作品保存。

导入、参数编辑、Undo/Redo及保存沿用正式 Project Command；未保存的已确认编辑也属于作品。
同值确认不产生新的作者变化；真实修改确认一次事务。建议先做作者Undo/Redo再手动Save；若已Save，先区分UndoSave检查点与作者修改，自动保存不新增该检查点。完整操作见[项目函数包](function-libraries.md)。

## 支持与限制

- 原包来源、发布、模块、入口和合同必须匹配；同名或同摘要的另一资源不能替代当前绑定来源。
- D3不提供同步业务错误捕获；权限、预算、取消、trap与非法输出按原系统错误处理。
- D3 r3使用Fresh实例。当前App仍默认Fresh，后续[E4显式单槽选择](sync-instance-reuse.md)另列完整身份与清理条件；
  准备阶段编译模块，同步求值不等待Worker或Promise，不能将模块缓存称为实例复用。
- 同一次advance首次真实factory/poll/sync admission才锚定2ms，后续工作共享原截止、不续期；
  空队列不计时，8192步预算保持。2ms是检查点之间的预算，不是任意实例化/导出调用可抢占的硬实时保证。即使普通输入，也可能在执行检查点因原截止被拒绝。

上述2ms为D3 r3的原验收政策；当前App在[E4平台政策](sync-instance-reuse.md)中区分Native2ms与Web4ms，
均跨builtin/同步Function共享原advance且不按call续期，8192/poll256/epoch保持，原D3失败记录不重标。

底层证书与受限guest规则见[同步profile合同](../../../blueprint_function_wasm/docs/sync-number-function-d2.md)。
D3原阶段记录不扩大到[D4错误分支](sync-number-business-errors.md)、[D5调试预算](sync-debug-budget.md)
或[E4实例复用](sync-instance-reuse.md)，后续接入与实际证据在各阶段单列。

## 验证记录

r3已完成17项受影响测试（6+9+2，factory已计在9内）和Native/Web必要实际流程：
3→7、改4→9、取消/同值、正式Command、Undo/Redo、保存冷开和执行撤权拒绝。
Web失焦曾确认Draft4为一次作者修改；后续显式Esc取消和同值确认分别补验，不把切换当取消。
Native先做作者Undo/Redo再Save，并正常Quit后用新进程冷开；两次正常退出均为0。
Chrome3是独立后端测试，不代替正式Editor。

同saved0的首次Run在charge检查点得到Deadline拒绝，唯一获准新Run才输出1并Stop；
原红保留，不能说每次Run都成功，也不据此推测GC/调度原因。2ms/8192未放宽、调用内不续期，
无硬实时或零偶发超时保证。旧r1实际、r2超时与Palette/Save误序均留原scope；数学4仅继承
原r2纯函数，不计为额外r3测试，也不预称D5同frame。

结果、来源和限制见[本阶段证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-number-d3-2026-10-17/README.md)。
