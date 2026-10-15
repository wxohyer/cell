# M4D4D 实际 GUI：Native 冷重开与 Web 发行包编辑运行

2026-10-15，收集时 HEAD `6a176cdc10e558e04b018aacc23a8a84ebd76c47`，共享dirty工作树、未提交。
本目录新增实际 GUI 原件的逐项 SHA 与独立作者快照复核；不改变源码、Cargo或UI。
[receipt](receipt.json)区分已完成与待补门，[manifest](manifest.json)列原件/副本
SHA256，[独立比较](independent-comparison.json)保留完整JSON比较结果。
[D4B前端与同模块guest门](../blueprint-function-library-m4d4b-2026-10-15/README.md)
及[Query修复/设置Draft历史门](../blueprint-function-library-m4d4c-query-2026-10-15/README.md)
继续各自限定范围。

## Native：实际表单、运行与冷重开

Root在实际Native应用完成复合settings Draft取消、确认、Undo/Redo；上游Query证据
已独立证明Draft/取消完整snapshot不变，以及settings一次确认只改变一个parameter
override、document revision1到2。这里补入[实际取消界面](native-cancel-draft.png)、
[settings打开](native-settings-open.png)、[确认前](native-settings-before-confirm.png)。

[samples Draft截图](native-samples-draft.png)显示真实列表路径`值[1].gain`与录入`0.3`，
页面明确“修改只保存在本地草稿，确认后提交一次字段修改”。
[确认前原查询](native-author-before-samples-confirm.json)为document revision2、
project revision7；[加入Print后的原查询](native-author-with-print.json)为document
revision4、project revision9。逐个稳定node id比较实际库节点，唯一变化是一个
`input_overrides`项；列表保存2个Record，第二项integer7、规范f32 gain
`0.30000001192092896`，其它settings参数保留。后者同时多出真正Print String节点，
不能把整个attachment差异说成仅samples变化。

没有document revision3/project revision8的samples-only独立查询原件；不由截图或
后继revision反推该中间步骤已经实测一次事务。settings的一次确认门已有独立证据。

![Native初次运行输出](native-typed-output.png)

初次运行截图可见Event BeginPlay→Compound author values→Print String及3条连接，
日志保留最初未授权拒绝，随后运行开始、输出“Native typed：复合参数已生效”、停止
并保留记录。截图还显示音频buffer underrun警告；这不作为声音验收通过，亦不隐去。
[AX原件](native-typed-output-ax.txt)仅摘要计数，没有日志正文文本；caption依据截图
可见行与作者JSON，而不是据AX摘要推断。

Root退出并重新启动Native应用后重新打开同项目。
[冷重开前](native-author-before-cold-reopen.json)与[冷重开后](native-author-after-cold-reopen.json)
完整snapshot完全相等，`next_cursor=null`，document revision8、project revision13、
dirty=false；查询26个语义节点，实际图保留3个作者节点、3条连接。比较包含真实库
来源、compound overrides、pins和presentation，没有只抽样几个字段。
[Root原证明](native-cold-reopen-proof.json)与独立比较一致；原证明记before PID72595，
[新runtime日志](native-runtime-cold-reopen.log.txt)记录新进程75104。

新会话先试跑仍[要求批准精确包](native-cold-reopen-requires-grant.txt)，digest为
`sha256:9155be816ce1fd976525e75bbc17c2d7ea9e2f203e0a8fc2ada2e2b0533d529f`；
作者保存与执行授权没有混为一体。Root重新批准后实际复跑，以下截图再次输出Native
caption并显示停止记录。因此Native冷重开/重新授权/复跑这一条已完成。

![Native冷重开后复跑](native-cold-reopen-output.png)

## Web：正式包导入、编辑、授权和运行

Root在干净Web项目通过正式WebTarget cellpack导入，再经GUI编辑settings.caption为
“Web typed：发行包导入后编辑成功”。[Draft原图](web-typed-settings-draft.jpg)显示
同一有界复合表单和本地草稿提示；输入框横向截断了左侧文本，完整caption以输出图
可见日志为准，不根据被截断的框臆测。

[未授权原图](web-import-needs-grant.jpg)明确拒绝运行并展示同一9155…精确包digest。
Root批准后，以下实际Web图可见3节点3连线、运行开始、完整Web caption、运行停止
且记录保留。这是作者编辑后的真实运行结果，和旧包内Native caption区分明确。

![Web导入、编辑及批准后输出](web-typed-output.jpg)

`NativeTypedRun.cellpack`与`WebTypedRun.cellpack`本次读取均260601bytes、SHA256
`482801deee6870236dcc05f8b97d00380b2be084ce9d7951240fe182b9f71def`，
本机原件路径与哈希见manifest。cellpack字节身份与其中函数包的9155…内容身份是
不同摘要，不互换。正式导出/导入target行为来自Root实际操作，本次不新增格式decoder。

Web后续冷reload已完成：Root reload后经File > 打开项目重新打开同一项目
`project:01a13d69-1dc0-7a01-87bf-5cb28e519e67`。
[冷重开后拒绝图](web-cold-reopen-needs-grant.jpg)仍显示3节点3连线且要求重新批准
同一9155…精确包；重新批准后，以下截图显示新Run `5707a3fdbd76`，caption仍是
“Web typed：发行包导入后编辑成功”，随后运行停止并保留记录。新Run与初跑
`a1bc4faad359`不同，没有用旧输出当作新运行成功。

![Web冷重开后新授权与复跑](web-cold-reopen-output.jpg)

因此本轮Native冷启动重开及Web页面reload后重开、重新授权和可见输出复跑均已
完成。Web尚无完整作者JSON前后比较，截图证据只核可见图拓扑、caption和运行/授权
行为，不声称与Native具有相同的整份snapshot逐字段校验范围；Web本次新增编辑仅
caption，未把导入时已存在的其它settings字段或samples2项算为新增Web编辑测试。

## 复核范围

截图均读取原图目视核对后按字节复制，没有裁切、重绘或覆盖。每个原件和副本的SHA
独立记录；GUI操作由Root执行，本证据收集者仅做文档、原件阅读及JSON比较。
源代码身份沿用上游D4B/Query快照，不因新增运行截图宣称所有历史二进制可由当前
工作树完全重现。整体里程碑、M5发行/故障/性能门及最终commit仍单独验收。
