# M6B2a 可信控件数值函数证据

基线提交 `76ab9662bd8a904be3579ceab0d2390b6d547771`。本页记录其后的 B2a 切片，
**Native/Web v2 实际复核已完成；最终全量原红与测试夹具收尾另列**。
本页随 B2a 功能与验收代码提交；它不代表全部 B2 或 M6 完成。
范围与合同见 [B2 方案](../../development/blueprint-function-library-m6b2-plan.md)及
[函数库合同](../../architecture/blueprint-function-library-contract-v1.md)。

## 交付范围

可信内置 `org.cell.ui_value`，namespace `028c07fe-e352-4d33-aa69-beeefa0bf613`，
实现发行 `cell-ui-value-1`：

- `read_number` 是 Query Function，只声明 `ui.get_value`，读取同 Owner 实际绑定 UiWidget 的有限 Number。
- `write_number` 是 Write Function，只声明 `ui.set_value`，经原 UI 数值模型与归一化写入运行实例。
- 作者保存原 Definition `BindingId`，没有 Handle/Widget/Run/grant 引脚。Runtime 从原调用与冻结绑定计划
  构造短借用对象证明；App 核验精确发行、完整冻结合同、当前读写授权和完整对象来源。
- 撤权沿 GUI/Bridge 同一 Run 与授权代次检查；不补偿或重放已发生的运行效果，不修改作者正文与历史。

Scene、外部 guest 业务 Host、Native 子进程隔离及后继实例复用不在本次已验证范围。

## Native 作者操作

实际产品为 `native-app-v1/Cell Editor.app`，Bridge 报告 build
`cell_editor 0.1.0:363632304:1792141502851974270`，首进程 PID `69326`。
作品是本机 QA 项目 `NativeM6UiValueQA.cell` 的 `BoundUiValue` UI；作品正文不随证据入库。

[Inspector 回执](inspector-acceptance.json)记录正式 Reference picker 的一次绑定确认：
Document revision 恰增 1，Undo 与 Redo 分别恢复完整 semantic snapshot，再次选择同一目标时
整个 query response 相等；Save 后 `P5/D23`、`dirty=false`。

实际 Name Draft 使用 CUA 键盘输入 ASCII 临时名后按 ESC 取消。
[Draft query 回执](draft-query-equality.json)记录 Draft 阶段 semantic query 不变；
随后 Run 的作者不变检查与 Saved 正文字节比较确认临时名未成为作者事实。
Bridge Name TextInput 当时广告 `actions=[]`，该尝试被已知 unsupported 拒绝，未接受作者 action；
不能把本次实际键盘取消写成 Bridge Name action 已支持。

![Native 键盘临时 Name Draft](native-draft.jpg)

## Native 真实读写与撤权

[读写回执](native-runtime-values-focused-read-write.json)中，实际运行 Slider 先设为 `0.25`，
事件调用 `read_number` 并输出；激活 Button 后 `write_number` 将原绑定 Slider 写为 `0.75`，
后继读取输出 `0.75`，另一 Slider 保持 `0`。运行期间没有 Host 故障，semantic author query 相等，
独立 Saved source 全字节比较也相等。下图可见两条实际数值日志及两个 Slider 的状态。

![Native 读写与输出](native-read-write.jpg)

[撤权回执](native-runtime-revoke-readback-button-revoke.json)记录实际 CUA 点击“撤销对象函数权限”，
原 Run 的 grant generation 从 1 变为 2、`enabled=false`。后续原 Button 事件被拒绝并产生
`cell.builtin.ui_value_revoked` Host 诊断，原已写值保留，另一 Slider 不变；作者 query 与 Saved 正文仍相等。
拒绝的是当前事件调用，UI Owner 仍为 Ready，`faulted_instances=0`，不能描述成整个实例故障。

![Native 撤权后的事件 Host 诊断](native-revoked.jpg)

## Native 保存与新进程冷重开

[冷重开回执](native-cold-new-process.json)记录 PID `69326 → 70778`、新的 automation instance
与新的 Run。冷读作者 query 相等，Saved source 全字节相等；
[冷启动 UI 原始观察](native-cold-initial-ui.json)中的两个 Slider 都为 `0`。
新 Run 独立授权 generation 为 1，没有继承前次撤权；激活原 Button 后第一个 Slider 为 `0.75`、
另一个仍为 `0`，输出 `0.75`。

![Native 新进程冷重开后再次运行](native-cold-run.jpg)

Saved source 基线为 22,581 字节，SHA-256：
`469841a180955fc91e0a1eb02290eedff67307e38ad358b97afebe4c2b3d304f`。
完整基线只留在本机 `m6/b2/native/author-raw-baseline.eui`，未复制到仓库。

## 作者权威证据的边界

这里有三类独立证据，不能互相替代：

1. Native 完整 **semantic query response** 比较仍包含原有有界投影规则：`ui.attachment` 等超过
   16 KiB 的作者字段用 omitted 元数据表达，不能称为完整 Session 正文字节比较。
2. Native **Saved source** 另外从原发布正文做完整字节比较，证明磁盘已保存正文保持一致；
   它本身不能证明全部未保存 Session 正文、History 或 Cursor。
3. App 正式 Command 集成测试直接验证真实 **Session 作者正文、History、Cursor**，覆盖准备/取消、
   一次确认、同目标 no-op、Undo/Redo、保存与新 Session 重开。实际窗口证据与此测试分列。

## 机器门摘要

集中收据、原始日志哈希、各门 watch manifest 的摘要、来源路径与精选文件 SHA-256 均见
[machine-gates.json](machine-gates.json)。各聚焦结果已包含在完整包/整合门时，不再叠加总数；
wrapper 的子进程输出也不重复计算。

| 层或门禁 | 当前结果 |
| --- | --- |
| Definition Native 包 | 123 passed / 0 failed；wasm all-targets check 通过 |
| SDK/macros Native 包 | 最终 124 passed / 0 failed；wasm all-targets check 通过 |
| SDK 隔离真实 Chrome | bound_context 13 passed、owned_task 9 passed；不是 Web Editor 产品验收 |
| Blueprint/Core 与 Runtime | Blueprint unit 212、integration 13、Runtime 237，全无失败；共享 wasm all-targets check 通过 |
| Blueprint Editor | v1 完整 lib 90/0；最终显示修补后91/0；含 context/fragment 与新label回归；wasm all-targets check通过 |
| Blueprint frontend | 267 passed / 0 failed / 2 ignored |
| UI Editor / UI frontend | 92 passed / 0 failed；163 passed / 0 failed / 1 ignored |
| Scene Editor | 82 passed / 0 failed |
| App v1 业务整合 lib | **1232 passed / 0 failed / 52 ignored**，启用 memory-first-authoring；source_equal=true；显示修补前源码 |
| App shared wasm all-targets | 最终v5 check exit0、source_equal=true；门后仅排除于wasm的cfgtest断言与Prepare夹具改变；仅编译 |
| 最终 App 全量与修后模块 | full-v5 **1233/1/52**；唯一最初只读Prepare Busy，修后完整socket模块**9/0**。未再重跑完整lib，不写成1234/0。 |
| Bridge CLI / Native v2 / Web v2 | 构建通过，分别记录source_equal=true；Native最后差异仅3个cfgtest文件，Web最后差异仅cfgtest，文档更新另列；实际运行按平台分列 |
| 环境 / 文档 / 格式登记 / 依赖 / diff | 通过；检查时 646 个 LFS 全部大小与 SHA 校验正确、716 Markdown、74 格式族/78 codec headers |
| 整仓 Rust 格式 | 首轮两处纯格式差异已修；最终只读 fmt check exit 0，修前原红保留 |

所有 Cargo 门使用锁定依赖与离线缓存，没有借本版升级工具链或第三方版本。各 `source_equal`
仅指对应门记录的 watch 范围，不声称早期分层门与最后全仓任意后继修改都逐字节相同。
52 项 App ignored 明列，不能写成已执行通过。完整原始日志与缓存继续留在
`/Volumes/App/codex/cell/blueprint-function-library/m6/b2`。

## 保留的失败与已知限制

- 作者脚本初次误把 semantic `ui.*` 与 JSON list-pairs 形式混用，或把 omitted 元数据当正文；
  修正读取与比较方法后取上述有效回执，原始失败日志保留。
- Runtime 控件操作先需要实际 Focus；早期未 Focus 的拒绝未计为成功写入。
- 撤权脚本早期预期 `faulted_instances=1` 不符合事件故障与 Owner 生命周期语义；已修正断言，
  没有重放事件或改变生产语义，正式回执保留该更正。
- App 首轮全量暴露既有测试夹具在 Accepted 链中途包裹 Session transport，形成双 recovery source。
  只把观察器安装移到首编辑前并精确退休空原来源，保留全部隔离/Undo/read/error 断言；
  exact 修补门及最终全量通过。原红与恢复审计保留；日志未记录具体 prepared ack 字段，不指定哪条谓词失败。
- Web 构建先因 `NO_COLOR=1` 与离线 wasm-bindgen 工具定位失败，最终匹配工具后构建通过；
  v1 Web 实际窗口结果另由下节独立回执证明。
- Some 绑定节点片段没有 Binding 声明闭包，复制/粘贴安全拒绝，包括同 Definition；不回退到名字或 Self。
- 外部 JSON Schema 解释器校验未执行，当时 Python 缺 jsonschema；Rust/serde 正负例与 JSON 语法检查通过。
- 可信 Rust 函数和 Host 仍是协作执行，不提供任意回调抢占或堆内存沙箱；旧 raw/WASM profile 未开放业务 Host。

## Web v1 实际窗口

[Web v1 回执](web-acceptance-v1.json)来自实际 Chrome 的 `web-dist-v1` 产品。
前台系统目录选择器成功导入原 Native QA 项目 40 个文件，并由正式项目生命周期注册同一 ProjectID；
没有向 IndexedDB 或作者 JSON 注入内容。首次 chooser.setFiles 未导入的尝试保留为失败，不计成功。

作者图为 6 节点、5 连线。实际清除 read 节点的对象绑定，Undo 恢复，Redo 再清除，再从真实
下拉框选回正确的 `ui.value_changed target`，这条序列有 4 次 accepted 作者操作。
下图是清除后的未配置状态。ASCII Name Draft 尝试实际只输入可见的 `W`，图标题未改变，
ESC 恢复原名后保存；不能写成整段预定字符串都已进入控件。保存后可见作者版本为 `P10/D25`。

![Web 清除绑定后的作者状态](web-binding-cleared.jpg)

![Web 实际只输入 W 的 Name Draft](web-draft.jpg)

实际鼠标 Slider 输入后的读值打印为 **`0.24870465695858002`**，不是精确 `0.25`。
Button 写入并读取打印 `0.75`。一张早期截图中第二 Slider 非零，但缺少足够输入来源，
不归因于函数错误或任何特定操作。之后明确以实际输入将第二 Slider 置 `0`，再次点击 Button，
确认其仍为 `0`，因此本页使用这一受控状态的 stable 截图与后续干净冷 Run 复核。

![Web 受控第二 Slider 为零后的读写](web-read-write-stable.jpg)

实际点击对象权限撤销按钮后按钮禁用，后继原 Button 调用显示 `cell.builtin.ui_value_revoked`，
没有产生新的 `0.75` 打印。原 Run Stop 后共 6 条输出：start、鼠标读值、两条撤权前 `0.75`、
错误与 stop；不能把撤权前已有打印认作撤权后的成功。截图中可见 `P10/D25` 原调用故障现场。

![Web 撤权后的原事件错误](web-revoked.jpg)

页面 reload 后，从正式 OpenProject 注册表重新打开原 ProjectID；作者布局两 Slider 都为 `0`。
新 Run 从 `0/0` 开始，点击 Button 后第一个 Slider 为 `0.75`，第二个保持 `0`，Console 打印
`0.75`；随后已 Stop。此证据证明可见 UI、公开 Console 与保存后页面冷重开，
**没有声称 Web 完整 Session 正文字节、History 或 Cursor 相等**。

![Web 页面冷重开后的作者布局](web-cold-author.jpg)

![Web 冷重开新 Run 再次写入](web-cold-run.jpg)

## 显示修补与 Native v2

v1 验收发现 Binding 下拉选项显示完整 UUID，导致文字换行、重叠。显示已修补为正常名称；
重名或与 Null 占位冲突时用全局序号消歧，选项值仍是原 BindingId，不改变作者协议。
新增单元用例涵盖重名、空白与占位冲突，Editor 全 lib 91/0，Bridge 专项 9/0。
任意自定义长名称的普遍像素布局不在本次修补的承诺内。

[Native v2 picker 回执](native-v2-picker.json)来自新产品进程 PID 76281，实际 CUA 打开后
可见三行清楚的选项，没有 UUID 重叠。

![Native v2 绑定选项](native-v2-picker.jpg)

重开 v2 时发现 QA 作品中三个 Blueprint 节点的位置已被手动调整；
[来源记录](native-v2-source-origin.json)列出精确位置差异，全部保留，没有重置作品。
新 Saved 基线为 `P7/D27`，SHA-256
`34a6b352f0810465e1a3654fc737db5f09bcbd6915da432d5884804ec8475e65`。
旧 v1 基线保留为历史，两次验收分别比较各自基线，不跨基线声称相等。

[读写回执](native-v2-runtime-values.json)再次验证 `0.25` 读取、`0.75` 写入和另一 Slider 为 `0`。
[撤权回执](native-v2-revoke-result.json)记录实际 CUA 点击撤权、grant 1→2，后继受控 Button
事件被 Permission 拒绝，query 与 Saved 正文均保持新基线。该单次事件后当时
`faulted_instances=0`、Owner Ready。

![Native v2 读写](native-v2-values.jpg)

![Native v2 撤权](native-v2-revoked.jpg)

[更晚的观察](native-v2-late-observation.json)出现累计三条 Host 错误、`faulted_instances=1`；
两个额外错误的输入来源未记录，不能归因于特定点击。Runtime 原 `instance_faults=3` 会在
累计故障达到阈值时终止实例；不把较早的瞬时 0 泛化为整个运行永不 fault。
[最终停止回执](native-v2-stop-final.json)确认 Stop 成功、完整 semantic query 及 Saved 字节仍相等。

## 撤权后的待消费 Query 缓存

额外审计发现：同一 VM demand 已缓存的 Query 在撤权后仍可能被后继消费者读取。
[实际红轮](pending-query-red.json)通过正式 Command 建图、原 VM/debug watch 观察 Cached `0.25`，
调用真实 App revoke 后 Resume，错误输出 `0.5`，没有 Permission 诊断。
这不是纯源码推测。修补在真实撤权改变授权状态后通知原 Session Query epoch；若通知失败，
使用原停止路径，避免继续运行旧缓存。

修补后的 App 四项整合回归通过：待消费 demand Resume 后得到 typed Permission 且不 Print；
已提交的输出保留；迟到旧 grant 不停止有效新 Run；新 Run 正常输出。直接比较真实 Session
作者正文、History、Cursor 均不变。grant 耗尽会先关闭权限并触发失效；Host MAX 单测通过。
App 的 Query 通知耗尽→Stop 分支仅完成源码复核，没有强制注入 MAX 的实际 App 运行证据。

## 全量中的旧 UI 配置差异

默认并发 full-v4 已保留为 1229/5/52 的失败结果。四项图片/材料/曲线/gizmo 用例各单跑
一次通过；这只能说明隔离配置未复现。[只读审计](full-v4-readonly-audit.md)分列各项实际
失败边界，不把它们猜成 CPU、共同根因或已修复。第5项 resize 的单跑仍失败，基线跨过
独立作者发布，从未保存变为已保存；已通过正式保存排空发布建立稳定完整基线，保留作者、
历史并新增游标全等断言，默认单项及13项模块通过。feature-off test/check另有cfg编译失败，
原日志保留，不算通过。最终完整门使用明确的4线程配置，结果尚待记录。

## 最终测试与源码对应关系

最终完整App v5在明确4线程配置下得到**1233 passed / 1 failed / 52 ignored**，691.84秒。
唯一失败日志明确指出**最初 Request::Prepare** 的operation终态Busy，而不是Apply。
原PR、source、cursor及history不刷新；修补将已有只读准备helper用于最初Create与最后Save，
仅已知terminal Busy可ACK后重新Prepare，Pending轮询原op，所有Apply/History仍严格一次。
修后整个Socket模块**9/0**（102.64秒含编译，测试17.76秒），实际保存/重开与原source pointer保留。

最后变化只有cfgtest夹具，因此采用完整全量原结果加修后整个受影响模块，不进行第六次全量。
不能把两行合并写成一次1234/0。四项旧UI红在此完整4线程轮均通过，但原默认配置失败仍保留，
没有宣称已定位共同原因。52项ignored未执行。详细等待/来源/发布前置条件见
[测试夹具边界](test-stability.md)。feature-off的test/check编译限制仍开放，不计通过。

Native v2与完整监测输入的差异只有read-lease、Socket、UI契约三个cfgtest文件；最终Prepare
修补继续只改同一Socket测试文件。Web v2构建后的差异也仅此测试夹具。相关README最后同步为
文档变化，不进入产品；其余已监测生产输入相同。所有source_equal仅指各收据明确watch范围；[最终来源对应](product-source-correspondence.json)列出逐文件比较和例外。
新版本实际运行的显示、read/write/revoke、保存冷开与作者状态边界在上下节分别报告。

## Web v2 最终实际复核

[最终窗口回执](web-acceptance-v2.json)与[服务切换收据](web-server-v2-switch.json)确认同源服务
已切换到新产品，index响应与v2产物全字节相等。页面reload后，经正式OpenProject注册表重开
同一ProjectID；作者布局两Slider为0/0，Logic仍为6节点5连线，read保留原对象绑定。

实际下拉框三行短标签清楚显示，再选当前绑定后图保持原状态。本次不借截图声称Web完整作者
Query或零历史，正式no-op与完整作者状态由Native及App Command回归独立验证。

![Web v2 绑定选项](web-v2-picker.jpg)

真实Slider输入打印`0.24870465695858002`，Button写入并读回`0.75`，另一个Slider仍0。
实际撤权后按钮显示权限已结束，后继只激活原Button一次，Console新增
`cell.builtin.ui_value_revoked`，没有新的成功打印。输出四行是start、鼠标读值、0.75、错误。

![Web v2 读取与写入](web-v2-read-write.jpg)

![Web v2 撤权后拒绝原调用](web-v2-revoked.jpg)

实际Stop后输出第五行stopped，回作者Layout两Slider恢复0/0。故障只读面板显示作品版本
P10/D25。这里的保存冷开、可见值与Console证据不替代Web Session全文、History或Cursor校验。

![Web v2 停止后的作者布局](web-v2-stopped-author.jpg)
