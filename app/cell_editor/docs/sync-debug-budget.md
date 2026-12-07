# 同步Function的运行与受控调试预算（M6D5）

同步Function沿用现有调试入口，可暂停、逐次步入、继续和停止，不新增作者字段或调度入口。
同步Number与精确包授权用法见[同步Function](sync-number-functions.md)。

## 使用

1. 正式打开项目并重新授予确切包执行权限，从现有调试入口启动，等待实际暂停和当前调用显示。
2. 逐次步入并等待步骤完成。验收例输入3应只Print一次7；控制请求接纳不等于步骤已经完成。
3. 完成后继续、停止。保存关闭后重新打开并授权，可普通运行同一保存输入。

旧Run或旧调用的lease不能复用。暂停时active运行时钟不推进，调试和运行值不写作者正文/历史。
正常推进、受控调试和同driver epoch的服务共享原预算；同epoch不补8192、不延长截止，
首次实际factory/poll/sync工作才计2ms。空闲观察/授权不启动计时，Cancel/Continue不误当VM工作。
2ms/8192定量结论来自各自原自动门，不能用GUI步入时间证明硬实时或零偶发截止拒绝。

## 实际验证与范围

Main在D4提交1ecf815b上只接7Rust增量，各目标文件与Native ab9及Web9f2相应代码精确一致；
D4的prelink、profile、lease夹具、r10Web诊断及prepared bindings保留，未重新运行整套测试。

旧Native r03的13项与完整Debug实际保原source：首次instance-setup Deadline仍是失败，
唯一获准新DebugRun四次StepInto只Print7一次，Continue/Stop、paused active0、作者/history/cursor
不变、旧lease拒绝及正常Quit后新进程cold普通7均有原收据。新Native r06只新增父级2项及普通
3→7/Stop/完整baseline实际，不把旧Debug/lease/cold矩阵换挂，也不将nested child重复计数。

Web r10已完成本阶段必要实际：规范高层4次StepInto后无active调用但Runtime仍Paused，
手动Stop后展开Output图可见同Run866353b602b4唯一7；独立新Run880592f9a7bf从首次暂停
一次Continue接续7再Stop。Save/cold标准Open/精确grant后的首普通Run4e1e82971ee5输出7并Stop。
最终可见input3、3节点2线、P5/D9保持；Web没有机器完整Query/history/cursor或activeClock数值，
不能借Native paused0补填。旧helper4步与未知3个Run不顶替规范证据，也未确定因果；
旧空白表面图不称可见7，Continue7由原同RunOutput原文证明。

原普通首Run的instance-setup Deadline与唯一独立control7都保留，不能说每次Run成功或旧故障全部消除。
这不是新的Main构建或重跑全部测试，来源与限制见[本阶段证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-sync-debug-budget-d5-2026-10-17/README.md)。
