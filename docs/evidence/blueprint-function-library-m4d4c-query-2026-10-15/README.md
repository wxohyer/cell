# M4D4C 复合作者 Query 崩溃修复与 Native 编辑证据

2026-10-15，读取时 HEAD `6a176cdc10e558e04b018aacc23a8a84ebd76c47`。这是提交前共享工作树证据，
仅覆盖 Query 投影修复及已经完成的 Native 编辑步骤。源码逐项 SHA见
[快照](source-sha256.json)，原件/副本逐项 SHA见[manifest](manifest.json)，
结构化状态见[receipt](receipt.json)。本目录仅记录Query与当时已完成的编辑步骤；
后续GUI运行与Native/Web重开结果见D4D，不由Query测试本身推断。

## 故障、修复和正式边界

[原始 Native runtime 日志](native-runtime.log.txt)原样保留：后台完整 Query 在
`public_interface.rs:225` 将合法 `bpfield:…` JSON map key 直接拼成 SemanticName，
因 `InvalidSegment` panic；随后主线程因 Project session mutex poison 退出。
日志没有完整 backtrace；不虚构更深调用栈。作者 JSON 和 FieldId 本身合法。

[生产修复](../../../editor/blueprint/src/public_interface.rs)让对象 key 投影采用单一、
可逆的 `behavior.json_` UTF-8十六进制 escape；普通合法 key 保持可读，保留prefix自身
也escape。公开反向入口复核canonical形式，拒绝坏hex、无效UTF-8、错误namespace、
别名和重复decoded key。没有迁移作者JSON、改变FieldId或另建一套公开decoder；
Query/DTO与参数投影继续走原 `semantic_json` / `semantic_to_json` 权威入口。

[公开 Adapter 回归](../../../editor/blueprint/tests/compound_query_projection.rs)从真实
Inline Program、create_call、库导入、Record/List/Enum 默认/覆盖构建完整 Query，
核快照与public signature/readonly类型metadata、精确来源及相同ID不同owner不混淆，
并断言查询前后作者原bytes不变。详细原测试说明保留于[原始回归说明](query-regression.md)。
该说明是早期独立测试记录，其“仍待重建”时间状态由本目录后续事实更新，不改写原记录。

## 测试与构建

| 门 | 结果 | 证据 |
| --- | --- | --- |
| 公开 full Query Native | 2通过，0失败 | [日志](query-native-first.log.txt) |
| 公开 full Query 实际Chrome | 2通过，0失败，0.13s | [日志](query-chrome-first.log.txt) |
| 私有key投影 Native | 2通过，0失败，66 filtered | [日志](query-keys-native-first.log.txt) |
| 私有key投影 实际Chrome | 2通过，0失败 | [日志](query-keys-chrome-first.log.txt) |
| Editor Native lib | 68通过，0失败，0.71s，包含上述私有key2项 | [日志](editor-lib-query-final.log.txt) |
| 修复后 Native包更新 | exit0，实际生成签名app包 | [命令](query-rebuild-commands.json)、[日志](native-package-query-fixed.log.txt) |
| 修复后 Web构建 | exit0 | [日志](web-build-query-fixed.log.txt) |

两份Chrome日志均明确 `Running headless tests in Chrome`。不要把 Native68 与私有key2
相加为70个不同测试，也不要把 Native包或 Web构建当成 GUI 全流程完成。
命令环境与准确命令见原脚本、原回归说明及[重建命令](query-rebuild-commands.json)。

## 已完成的实际 Native Query、Draft与历史

修复后实际 Native应用返回[完整作者 Query](native-author-query-fixed-baseline.json)，
其receipt.result包含完整schema/snapshot，无分页残留；不是仅pending或空查询。
[修复后runtime日志](native-runtime-query-fixed.log.txt)在采样时没有旧panic，但新增运行准备拒绝：
外部精确函数包尚需本项目批准；此WARN属于Root继续中的运行链，不能记为运行通过。
成功依据仍是完整Query与以下作者对照，而不是“日志没有错误”。

本轮逐项重读原始JSON并独立比较，结果为：

- [baseline](native-author-query-fixed-baseline.json)、[Draft中](native-author-during-cancel-draft.json)
  和[取消后](native-author-after-cancel.json)完整snapshot相等；document revision保持1，
  project revision保持4。[取消证明](native-cancel-draft-proof.json)与原数据一致。
- [确认前](native-author-before-settings-confirm.json)到[确认后](native-author-after-settings-confirm.json)
  document revision从1到2，project revision从4到5。完整attachment仅在选中节点的一个
  parameter_overrides字段改变；caption为“Native typed：复合参数已生效”，f32 scale为
  `0.10000000149011612`，HDR Color为`[2,0.5,0,1]`，Vector为`[1.25,0,2.5]`，
  Enum保留实际LibraryImportId和VariantId。[确认证明](native-settings-confirm-proof.json)
  同时列明真实FieldId，不以标签/同形数据代替。
- [Undo后](native-author-settings-undone.json)完整attachment等于初始值，document revision1、
  project revision6；[Redo后](native-author-settings-redone.json)完整attachment等于确认值，
  document revision2、project revision7。[历史证明](native-settings-history-proof.json)一致。

[最初的before-draft响应](native-author-before-draft.json)只有pending，单独保留但不计为
成功投影。dirty=false只表示响应中的当时状态，不足以证明保存、退出及冷重开。

这里核验原JSON与测试日志，没有重新运行Cargo或代替Root操作GUI。完整复合表单所有字段及视觉/焦点等未列覆盖仍分别验收；
后续实际运行、Web正式包GUI链和Native/Web重开门见D4D；
[D4B前端与同封口guest门](../blueprint-function-library-m4d4b-2026-10-15/README.md)
和本次Query修复证据分开计量。

## 其它构建记录与证据自检

[原build命令记录](build-commands.json)保留最初 Web build 的exit2：
[日志](web-build.log.txt)是环境 `--no-color=1` 参数不合法；后续修复后Web build exit0如上。
[最初Native打包编译失败](native-package-test-only-query-first.log.txt)为正式调用方缺
`has_pending_publication` 方法，后续包更新成功日志另存，没有覆盖失败。
[App wasm all-targets](app-wasm-alltargets.log.txt)编译检查完成（29.56s），
它早于Query修复后重建，仅记历史编译门，不视为新的实际Web GUI验收。
[环境检查](environment.log.txt)中failures为空。

[本次证据自检](evidence-verification.json)记录逐文件SHA、JSON/链接及Native作者
快照比较。源码SHA是文档收集时的读取快照，无法反向证明所有历史编译输入；
生成物运行日志仍可能继续增长，manifest的SHA限定本次观察到的版本。
没有重新执行Cargo、完整check_docs或GUI。

## GUI后续状态（D4D）

[实际GUI补充证据](../blueprint-function-library-m4d4d-gui-2026-10-15/README.md)
已补Native作者确认/运行/冷重开完整snapshot相等及新会话重新授权复跑；Web完成
正式包导入、GUI编辑、未授权拒绝及批准后实际caption输出。此前“仍待GUI”的表述
是当时范围，以上已完成项目由D4D更新。Web后续冷reload、同项目重开后的caption保持、
新会话重新授权复跑均已有D4D可见证据（无Web全snapshot比较）；本阶段测试/Query本身不扩称完整里程碑验收。
