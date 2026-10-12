# 最终源码冻结审计 03

基线：`3bdeae45b8f59866faf6348c592217a637afa2ec`。
最终唯一修改文件：`app/cell_editor/src/web_pipeline_lifecycle_tests.rs`。
冻结审阅 SHA256：`f860724307a6c0b70aeef4ce4a149ce2e60c982952150414fa9b1e58de5d8362`。
原始第一阶段与02报告保留；本03报告替代02中的辅助断言缺口/跨Reader准入限制判断。
对应结构化证明：`frozen-source-proof-03.json`。

## 结论

Root已补齐02审计提出的辅助断言与跨Reader分配前预算。未发现未解决的阻断问题。
Production/Cargo/Shader/ABI/queue未改，仍仅wasm test source。审计没有改代码、运行GPU或浏览器。

## 本次已解决事项

1. `prepare_named_inputs:424-436`新增additional_retained，组内retained从调用者既有上界开始。
   `build_trace_recipe_input:495-503`在构造前把这个retained作为现有TraceRecipeBudget的
   additional_old_trace_bytes，接入正式来源、准备和分配准入。
   multi body:1012-1024按checked sum计算Advanced已持有量传Thin，再按Advanced+Thin已持有量
   传Coat；各组后checked累加与512MiB检查、最终五source合计和readback admission仍保留。
   这些使用managed peak作保守既有上界，可能重复覆盖暂存/旧owner，不声明为精确驻留量；
   保守重复计入不弱化准入。Opaque backend/fixture HTTP/报告输出仍在原明确范围之外。
2. 首项QueuePush:1152-1161完整关联creation[0]的state/index/cache/domain，head0->0，
   Start、active_before0、len0->0。后三项仍精确len0->1->2->3以及各ticket映射。
3. Native spy:1230-1234新增entry==trace_main，继续检查原Promise、同device、四transport
   constants、实际start/settle序列。没有修改Spy调用/返回原Promise的方式。
4. Creator ReadyLease:1302-1306新增cache/domain关联，并且自身NativeCallReturn事件在Ready
   观察之前。不同owner Ready顺序仍不作为producer timing；FIFO仍由Begin/Return/Take与
   真实nativecall/settle共同证明，same-key interest仍关联真实共享资源。

## 继续成立的02结论

旧两个用例继续固定Adv171/PR27与advanced参数门。Generic source读取/freeze/build/dispatch
保持完整原saved DTO；三个项目原件分别171/110/53、PR27/19/7，其02独立source/copy hash proof
保留。四个原Compact4 key仍为10/1/2/8，正反序为10,1,2,8与10,8,2,1；不改recipe/quality/ABI。
全四producer与三waiting计数、精确state/key/head/len/Take、两个真实same-key joins、原生
顺序、实际Ready资源和正式Job不额外编译检查均保留。没有人工delay或native Promise替换。

## 本次实际静态门

| 实际命令 | 结果 | 日志 |
| --- | --- | --- |
| `cargo fmt --all -- --check` | exit0 | `fmt-03.log` |
| `python3 scripts/check_docs.py` | exit0；558 Markdown files | `docs-03.log` |
| `python3 scripts/workspace_dependencies.py --check` | exit0 | `dependency-03.log` |
| `git diff --check` | exit0 | `diff-check-03.log` |

末次source SHA复核仍为f860…，没有审计时漂移。

## 运行证据仍独立

Root报告最终源码lockedbuild03通过16.43s；审计没有重跑编译。
Root报告旧d678源码的initial serial通过47.65s，这只属于旧源码运行证据。
最终f860源码正在fresh profiles重跑serial/asc/desc/旧shared/旧queued五用例；本报告没有将它们
写成通过。Root应以最终source对应的实际Browser raw/诊断/Promise/ticket证据封版。
