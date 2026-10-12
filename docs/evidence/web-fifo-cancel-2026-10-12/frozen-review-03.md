# FIFO取消/重启：最终源码冻结复审03

基线 `feb261839b65558d67d85564ea967354c74cbe4f`。
唯一修改 `app/cell_editor/src/web_pipeline_lifecycle_tests.rs`，冻结SHA256：
`5177a8ae9ac37d48453969b2c4c825611eb62a48affc6172078c832529a024e8`。
审计没有编辑源码、运行GPU/浏览器或重跑编译；Root负责最终实际九用例。
结构化证明：`frozen-source-proof-03.json`；独立原件证明：`fixture-proof-03.json`。

## 结论

无未解决的阻断问题，不需要Render修复。生产/Cargo/Shader/ABI/queue实现未改；
新测试按既有实际取消合同验证状态、FIFO和budget count，不制造delay/Promise结果/配方。
第一阶段报告中的关键预期均被正确纳入；最初7da版本两个有意义的断言缺口已修复。

## 原门与fixture共用

FifoFixture提取原load_fifo_fixture逻辑，持有三个真实ReadOnly reader、完整原文件checks、
catalog/history快照、五个正式prepared inputs和其跨Reader逐步512MiB预算。
原multi serial/asc/desc仍用同inputs/held、原key和最终verify_originals；旧两cases未放宽。
原prepare/freeze/renderPlan/Job/submit/readback/quality门复用，没有改output、sampling、
depth或device qualification。三个项目334文件重新独立比较source/new副本/manifest：
Adv171 PR27、Thin110 PR19、Coat53 PR7全部exact，manifest SHA未漂移。

## 四case行为核对

| 模式 | 第一epoch实际native | 取消与排空 | 重启 |
| --- | --- | --- | --- |
| middle | key10,1,8（取消key2） | 单reader取消；ticket2仍Take/skip，无该ticketNative/Ready；phys最终3/res0 | Idle后fresh key2；head保持3；最终四resident，原五source Jobs |
| all drain | 仅active key10 | 六old owners全cancel含两个joins；三个queued逐项skip；phys0/res0 | 无重启，无Job/raw，避免从取消owner构造假Ready |
| pending restart | 原四key10,1,2,8 | 六old owners取消；同步四fresh WaitingJoin恢复原states，无新QueuePush | 复用原四producer/Promise，fresh四Ready，old六无Ready；phys4/res0，原五Jobs |
| idle restart | first仅key10 | 六old全取消，原epoch完整drain/Idle，phys0/res0 | 同cache/domain fresh key8,2,1,10；head3->6；新四Ready，old六无Ready，原五Jobs |

全部使用Compact4与原saved配方；first natural window只await一次resolved microtask，
后三ticket与cancel/rescue同步执行，窗口没命中即失败，没有人工delay/hold或改变gates。

## 断言与原实现对应

- 队列admit实际fourCreation+twojoins，key序列10,1,2,8,10,8；不同producer state、同cache/domain，
  joins关联原state与独立interest。Budget delta准确为10 reservations/4 physical keys。
- public cancel直接作用于owner：middle reader释放后9 reservations；all六reader释放后4，
  phys仍4，因为Creation持到轮次/原native settle。
- 最终source增加 `!old[i].is_settled()`：原native仍pending的同步batch内，取消不能伪造完成。
  CallerCancelled marker同时记录is_cancelled/is_settled、原native snapshot和ledger count。
- pending救活四interest新增四waiting reservation，准确检查8 reservations/4 physical；
  Stage均WaitingJoin相同旧producer身份、新interest不与old重用，QueuePush总数仍4。
- verify_queue_epoch精确检查各push identity/head/len及Take previous/next，最终Idle。
  第二epoch使用head3，推进到6，不错误要求head复位。
- verify_actual_execution精确native数量、state/key/cache/domain、trace_main、原Promise、
  同device、transport constants、spy start/settle奇偶序列与NativeReturn之后交接。
  未执行的unwanted ticket明确无Begin/Return。
- verify_cancelled_owners要求is_cancelled/is_settled且无旧interest ReadyLease；poll true不当Ready。
  verify_live_ready关联实际ticket与resource、native return之后观察，并验证同state共享、
  不同state不混淆资源；不将不同owner Ready观察先后当producer timing。
- first drain预算严格恢复resbaseline，phys middle3/all0/rescue4；最终recovered再次严格检查
  resbaseline、phys all-drain0其余4。info.bytes=0的管线使用实际count而非“字节0”证明release。
- 旧取消owners保留到newstate身份核对后，避免allocator复用旧pointer伪失败；consumer尚活着
  不要求归零，ledger结果不冒充完整driver显存清零。
- mode1 raw为空是该case的正确不提交行为，其他三个模式跑原五Job；完成后要求无额外nativecall
  或准备event，全部author/body/catalog/history再验证，GPU scopes原诊断要求保留。

## 已解决的初轮建议

初轮7da只有最终settled门，未直接拦cancel瞬间提前publish终态；冻结source已补同步batch
!is_settled。初轮fresh-idle阶段预算只记录；冻结source已统一recovered res/physical精确门，
并加pending rescue精确8/4门。没有剩余必要source修复。

## 本次实际静态门

| 实际命令 | 结果 | 日志 |
| --- | --- | --- |
| `cargo fmt --all -- --check` | exit0 | `fmt-03.log` |
| `python3 scripts/check_docs.py` | exit0；560 Markdown files | `docs-03.log` |
| `python3 scripts/workspace_dependencies.py --check` | exit0 | `dependency-03.log` |
| `git diff --check` | exit0 | `diff-check-03.log` |

这轮仅按Root通知的最终5177源码运行一次freeze检查；fmt执行中的7da/9bc快照不当最终证据。
结束再核源码SHA仍5177…。

## 未验证范围与运行证据

Root报告冻结source locked build03成功11.69s，审计未重跑。
最终九actual Browser cases正在Root执行，本审计没有将其写成通过。
本次新case直接测试public cancel；Drop调用相同cancel的源码边界已只读审查，未另外运行
独立Drop-before-settle用例。失败/device-loss/多线程Native不由这些成功Browsercases外推。
最终docagent若继续增文档，Root封版后再跑文档/差异门。
