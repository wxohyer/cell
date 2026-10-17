# M4D4F 实际Native UI构造表单：取消、确认、历史与实例就绪

2026-10-15，收集时HEAD `9dbdc9d584386bd74830e20d977b963b2058289a`，共享dirty工作树、未提交。
本目录把真实产品GUI与[D4E正式命令准备/fixture测试](../blueprint-function-library-m4d4e-constructor-query-2026-10-15/README.md)
分开。原始查询、截图和保存Content镜像逐项SHA见[manifest](manifest.json)，
独立比较见[结果](independent-comparison.json)，当前范围见[receipt](receipt.json)。
收证者只读原件和写文档，没有操作GUI、作者Command、Cargo或源代码。

## 真实GUI与Draft取消

Root使用重建后的Native产品正式打开Typed Constructor Host.eui，选择真正
PublicCtorInstance，左侧UI资源组合现在能读到Settings/Samples构造条目。
这是D4E完整合同进入产品表单后的实际操作，区别于早先仅完成正式CLI创建/Save。

[baseline Query](native-constructor-form-baseline.json)、
[Draft中Query](native-constructor-during-cancel-draft.json)与
[取消后Query](native-constructor-after-cancel.json)的完整`receipt.result`完全相等：
project revision12、document revision1、clean，未产生作者修改或revision推进。
[Root取消证明](native-constructor-cancel-proof.json)与原件独立比较一致。

![实际Settings确认前界面](native-constructor-before-confirm.png)

截图显示真实选中节点、公开构造属性、Settings的值.mode、Done选项及确认/取消参数
入口。其余叶值按后续保存镜像核实，不从单张mode截图推断所有输入点击过程。

## Settings五叶确认与Undo/Redo

[确认前](native-constructor-before-confirm.json)为doc1/PR12；
[确认后](native-constructor-after-confirm.json)为doc2/PR13；
[Undo](native-constructor-settings-undone.json)为doc1/PR14；
[Redo](native-constructor-settings-redone.json)为doc2/PR15，全部clean。
Undo的整份snapshot等于baseline，Redo整份snapshot等于确认后。

正式Query的`ui.resource_instance`展示正文超过16KiB仍合法摘要为ui.omitted，
而`ui.resource_contract`操作合同保持完整；不能据这些摘要声称Query包含所有覆盖值。
Root在对应正式clean revision读取实际保存Content镜像，以下据完整保存文件复核：

- [确认保存镜像](native-constructor-after-confirm-saved.eui)与
  [Redo镜像](native-constructor-settings-redone-saved.eui)逐字节完全相同，SHA256为
  `8b4987fbe4298add3528f44a68dbd5edb78c85cbbc62ae99411ca61b7258218e`。
- [Undo镜像](native-constructor-settings-undone-saved.eui)到确认镜像的整份UI差异，
  只有PublicCtorInstance.content.properties新增一个实际Settings export，
  其它节点、children、layout、resource source及样式均相等。
- 实际稳定FieldId下，scale=`0.30000001192092896`，Color=`[2,0.5,0,1]`，
  Vector=`[1.25,0,2.5]`，Enum实际VariantId为Done，caption为
  “UI 构造参数：来源与保存已验证”。签名保留真实child source与LibraryImport。

[Root确认历史证明](native-constructor-confirm-history-proof.json)与保存文件比较一致。
本轮完整文件比较没有直接改写QA作品；镜像是读取原件，不是额外作者权威。

## Samples真实GUI追加与单字段保存

Root在Samples实际GUI追加一项，输入count9与gain0.1并确认。
[正式确认后Query](native-constructor-after-samples-confirm.json)为doc3/PR16、clean，
相对Redo的doc2/PR15推进一次文档revision。
[最终保存镜像](native-constructor-final-saved.eui)相对Redo保存镜像，整份UI只新增
一个Samples export，Settings及所有其它UI字段完整相等。列表含一个Record，count
为UI作者codec的JSON i64整数`9`，gain为规范f32 `0.10000000149011612`。

[Root原证明](native-constructor-samples-proof.json)保留说明：最初本地验证误把UI
integer9当Blueprint AuthorValue的字符串`"9"`；纠正验证后通过，未改变生产编码或
源码。本证据独立检查实际JSON数字类型，未为了通过而转成字符串。

## 实际界面试跑与来源

![实际UI测试窗口](native-constructor-ui-running.png)

Root实际点击“测试当前界面”，窗口显示测试界面Typed Constructor Host.eui。
窗口本身内容为空，不由此图声称caption已经渲染或可见消费了全部constructor值。
[正式run observe请求结果](native-constructor-ui-runtime-observe.json)及
[等待完成观测](native-constructor-ui-runtime-ready.json)记录真实run
`bprun:01a13da7-4a87-75d2-84c9-0e9fe7af054a`为running，3个owner均ready，
1个实际child Blueprint实例，无fault、`source_stale=false`、diagnostics为空。
child source实际为
`asset:01a13d80-335c-7851-b5bb-d7a1cbc4b381` /
`bpdefinition:01a13d81-0680-7483-8e42-a84cba3dda7e`。

[实例公开接口](native-constructor-runtime-interfaces.json)保留Settings/Samples两项
PublicProperty签名、真实child DeclarationSource与所需LibraryType来源。两项property
均`redacted=true`，所以只证明真实实例/来源/接口就绪，不扩大为运行值已回读、
guest已调用或运行时可见文字效果通过。

## 当前剩余门与全量App历史

Root正常退出并冷重开本次Native应用后，
[重开前作者Query](native-constructor-before-cold-reopen.json)与
[重开后作者Query](native-constructor-after-cold-reopen.json)的整份`receipt.result`
完全相等：PR16/doc3/clean，`next_cursor=null`。这比仅比较snapshot或抽查两个
字段更完整，但仍不把展示摘要描述为原始全部值。

[最终保存镜像](native-constructor-final-saved.eui)与
[冷重开保存镜像](native-constructor-cold-reopen-saved.eui)逐字节相等，SHA256为
`44e047775b1ff9d28b53ac37e8b659a76fc36dd2aff46717bd683e640aff27fb`，实际
resource instance属性map包含Settings/Samples两项override，整份UI与来源属性
全部保留。[Root冷重开证明](native-constructor-cold-reopen-proof.json)与独立比较一致。
因此本次冷重开后的正式作者查询和保存字节保持门已经完成。

[重开前实例身份](native-constructor-instances-before-reopen.json)记录PID82426、
instance `2e2e13d2-571a-40df-ab15-f29b3241274e`；
[重开后实例身份](native-constructor-instances-after-reopen.json)为PID83462、
新instance `f1681dc0-2688-45cb-b291-84b06a1a2b42`，build与可执行路径一致。
这两份原件证明产品进程/instance已更换，而非只刷新同一表单缓存。

![冷重开后实际caption字段](native-constructor-cold-reopen-caption.png)

Root重开后仅导航查看原字段并点击测试，没有确认新字段修改。截图在实际
PublicCtorInstance的Settings/值.caption下显示原中文“UI 构造参数：来源与保存已验证”，
与完整保存镜像一致。因此作者保存字节保持和实际GUI字段恢复两条均有独立证据。

[冷重开后正式Run观测](native-constructor-cold-runtime-ready.json)记录新run
`bprun:01a13db1-78a1-7bf0-b340-70479ab61671`为running，与重开前
`bprun:01a13da7-4a87-75d2-84c9-0e9fe7af054a`不同；3个owner均ready，
1个实际child实例，source与重开前精确相等，0 fault、diagnostics为空、
`source_stale=false`。本次Native GUI冷重开、原值可见及新会话UI复跑就绪门完成。
运行property回读仍未开放，不由新run观测扩大为constructor正文已回读或可见输出
消费已验收。

Web UI constructor产品GUI未验收。本轮只有Native产品GUI与D4E UI实际Chrome8
自动化，D4D Web Blueprint GUI链也不替代Web UI constructor产品交互门。

[首轮全量App原日志](app-full-first.log.txt)保留1158通过、1失败、50ignored，
[进程结果](app-full-first-result.json)为exit101。唯一失败为
`recipe_worker_pending_baseline32_queries_zero_then_fresh_ready_actual_input`；Root已
在其fixture补setupPublish，第二轮全量仍在进行。这里不把focused5通过或首次
全量的大部分通过当成全绿，不复制活动second日志为最终结果。

Root实际GUI范围、保存镜像、Query及运行观测分别报告；本目录不宣称M4D/M5整体
完成。最终source review、提交及提交后SHA核对继续由Root收尾。
