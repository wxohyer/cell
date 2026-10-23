# 字体内存重构当前验收结论

截至2026-10-23，生产文字路径已切换为 Skrifa／Harfrust／Vello CPU，测量与像素准备分离，
工作集优化、真实Native未确认编辑故障保护、普通Editor同进程十轮及最终Web运行已取得证据。
本页报告本轮已验范围和未关闭的产品项，不把阶段提交解释为全部平台与产品目标通过。
详细过程、旧失败与原始路径见[实施记录](font-memory-refactor-progress.md)，规则见
[施工方案](font-memory-refactor-plan.md)，非字体问题见[后续事项](font-memory-refactor-followups.md)。

## 实现与来源

| 阶段 | 提交／状态 |
| --- | --- |
| F0 基线与冻结语料 | `988b72b7` |
| F1 三库候选与独立oracle | `e31257a2` |
| F2 生产接入与测量分离 | `3f1738db` |
| F3 工作集、故障与生命周期 | `b29b80b7` |
| F4 最终Native/Web范围与剩余边界 | 随本文归档 |

最终测试源 FULL 为 `e88fb1d05ca27124562a1ddf4385f9fe388b74ee74c906604c095b64ea6a03b3`。
主代理核十项base／post摘要，将其中九项变化原样整合到正式源码；来源、预算、完整身份与
缓存退休合同保持。实际普通Native包、CPU探针和Web产物均绑定这份冻结源。
见[字节一致整合](evidence/font-memory-f3-2026-10-23/coordinate-owner-integration-r1.json)。

F3在原逻辑LRU项内附带有预算的sampling projection，逻辑结果只持Weak locator；
实际准备按来源批次借用并在scope结束后退役闲置face，全命中避免重复准备。
默认空variation坐标不分配owner，非空共享值保持内容Eq/Hash并保守计费；不是公开variable轴作者能力。
详见[EUI字体合同](../../eui/docs/fonts.md)和[ADR-0033](../adr/0033-demand-driven-font-shaping-and-raster.md)。
私有Native QA仅作为可复现证据补丁归档，没有进入正式应用feature接线；通用Inspector WIP未合入。

## 最终字体隔离性能

固定1000唯一中文字形、18px、DPR1、宽360，经原公开FontManager／FontAtlas／Renderer入口。
“字体增量”是文本后footprint减同模式目录后footprint，不是完整Editor／Player或精确字体分配器账本。

| 指标 | 本批F0 | 最终候选 | 原门结论 |
| --- | ---: | ---: | --- |
| 60s字体增量footprint | 185,557,148B | 12,541,964B | 下降93.2409%，超过70%目标 |
| 冷准备经验P95 | 86.591ms | 9.382ms | 下降89.165%，超过50%目标 |
| 合并热调用经验P95 | 10µs | 10µs | 比值1.00，满足≤1.10 |
| 各进程热P95的经验P95 | 11µs | 11µs | 比值1.00，满足≤1.10 |
| 合并热调用中位数 | 7µs | 9µs | 完整保留中位数增加，不以P95覆盖 |

CPU是预登记AB／BA各20个独立进程，共40个有效样本，无替样、追加或尖峰剔除。
每进程30次热调用有相关性，600个调用不当作600个独立进程；微秒整数、有限样本与背景负载均保留。
冷区间是目录完成至首measure＋首CPU paint，不含窗口／GPU。主代理独立重算全部1200个warm值、
40个cold／PID／顺序与geometry，并保留源map字段遗漏的原件及补证。
见[固定CPU对照](evidence/font-memory-f3-2026-10-23/coordinate-owner-final-ab-r1.json)。

驻留为固定6进程、5／15／60s共18次有效采样；每后端文本2进程、目录1进程，不报告内存P95。
5／15s增量下降93.1085%，60s下降93.2409%。来源与原ledger见
[资源证据](evidence/font-memory-f3-2026-10-23/coordinate-owner-resources-r1.json)。
旧P1热门比值1.20／1.333失败、empty-copy等探索失败均保留在历史与独立JSON，没有回写为通过。

## 生命周期与资源解释

| 独立对象 | 暖机低水位结果 | 解释 |
| --- | --- | --- |
| 原公开CLI保留完整stage报告 | cycle2→10增长36.0508% | 原<5%门失败，保留 |
| 同工作负载流式报告控制 | 增长32,768B／0.7434% | 本控制<5%且<20MB；不覆盖原失败 |
| 普通Editor PID48415正式RunProject十轮 | 117,884,032→118,408,320B，增长524,288B／0.44475% | 本批Native物理观察<5%且<20MB |

CLI对照的101条完整owner／统计记录仅按预登记atlas UUID双射归一化，其余字段、geometry和配置一致。
十次drop后仍保留3个idle backend face、2个shaper／hint owner与7份静态来源；scope／lease为0，
不把暖缓存或opaque heap写成0。新owner保守费用已含旧capacity费用，不重复相加。
见[实际保留资源](evidence/font-memory-f3-2026-10-23/coordinate-owner-retained-owners-r1.json)。

Native十轮是同一PID和Session，正式运行项目入口，逐轮实际Running、终止可用，再主动停止。
原日志恰10次run.project；首末真实输入Cycle01 QA／Cycle10 QA可见。停止AX确认后
2.0036–2.0051s取足十组原ledger／RSS，header与ledger一致，无替换／补轮。
作者前后完全一致，PR17／doc13／cursor0／Clean，正常CmdQ退出。
主代理重算10组数据与AX资格并查看首末图。
[Native十轮证据](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-ten-cycles-r1.json)
不替代EngineLesson十轮、长期泄漏或Native字体allocator／owner统计；后者无公开观察入口，保持未知。
旧不完整周期和空窗／OpenPanel准备0cycle不拼入本批。

## 编译与自动回归

- 最终EUI完整25 targets：982 passed／9 ignored；ignored不计执行。新增7项owner普通回归及真实variable用例另有显式执行。
- 真实Metal Host字体容量失败、共享atlas GPU、poststamp拒绝与projection资格门已实际执行；wasm EUI tests检查通过。
- F2调用方回归440 passed；最终候选Showcase48项、Editor字体5项及Cell Release检查通过。
- Player两项Plot Sampling断言在旧Fontdue控制中同样失败；保留106 passed／2 failed／26 ignored的原组结果，不写成全通过。
- 私有Native QA八项回归实际通过，覆盖原五项与新增正常数字输入／取消；其编译和宏展开均实际完成。
- 三个普通Native包及独立QA包构建、签名与来源核对通过。最终Editor wasm lib、Showcase／Player Trunk均exit0；
  Player保留原wasm-opt=z，固定Binaryen123／wasm-bindgen0.2.128，锁与源码未改。

见[最终正确性](evidence/font-memory-f3-2026-10-23/coordinate-owner-correctness-r1.json)、
[QA构建](evidence/font-memory-f3-2026-10-23/native-font-fault-qa-build-r5.json)、
[Web构建](evidence/font-memory-f4-2026-10-23/coordinate-owner-web-build-r1.json)。
格式、依赖边界、文档与作者diff空白检查通过；F2导入vendor的53处原版上游空白已逐文件核对原crate，
作为保留原始字节的例外记录，没有整库格式化或伪报完整diff检查通过。

## 真实Native与作者保护

最终普通Showcase已验混合文本、选区修改、数字提交、根式／分式／上下标、公式编辑与正常关闭重开；
当前候选Native Light未验，旧P1结果不代替它。
见[Showcase子集](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-showcase-r1.json)。

最终numeric-buffer场景：唯一真实长度控件AXFocus，Cmd+A→逐字2.9（不Enter）→Cmd+A。
实际EditStarted和SceneDraft成立，选区0..3／buffer2.9，stored与Scene candidate仍2.8；
它是未确认输入缓冲变化，不冒称参数preview已改变或drag场景通过。
原公开measure在physical ppem4098返回并自锁存AtlasCapacity，raster383不变；原Host一次回调取消
Draft与选区、保留焦点与完整作者cursor／history，随后原service无pending。
原Session Save completed／validatedNoChange，PR6／cursor0；正常退出后普通无QA新PID重开同项目，
完整7节点无分页snapshot保持PR6／doc4／Clean、原marker与Cube length2.8，再正常退出。
主代理核九事件、保存／全量文档并亲看故障与重开两图。
故障图显示保留的旧2.9完整frame，不能当退役后全文buffer回读；正常cancel同步buffer由独立输入测试另证。
见[Native故障闭环](evidence/font-memory-f3-2026-10-23/coordinate-owner-native-numeric-fault-r1.json)。
Native迟到Applied注入未执行，原生产保护由Editor回归与已确认状态故障保存／修复历史分别支撑。

最终普通Player准确加载Native PR58包：3D模型、中文标题／说明／控制文字、压缩观察与播放推进、
正常关闭／新进程重开初始0均已观察。压缩180来自独立测试代理的原CUA恢复回传，原先未生效0°文件保留；
播放321与暂停尝试后224→188有独立AX文件。稳定暂停未证明，未重复尝试或扩修窗口／AX路由。
Stop只证明正常应用Quit，不冒称独立PlayerShell Stop。
见[最终Native Player范围](evidence/font-memory-f4-2026-10-23/coordinate-owner-native-player-r1.json)。

## 最终Web实际验收

同一最终源已在浏览器完成Showcase逐字中英文输入、中文选区、数字125、根式／分式／上下标、
编辑y=x^2+2x+1、Dark→Light与reload。准确PR58 Web包已实际Start→running，模型／中文可见，
压缩控制、Shell paused→running→stopped，以及reload再Start→running后Stop完成。
主代理查看全部13图并核全部17项HTML／JS／Wasm未变。

DPR2→1的canvas为3420×1792→1710×896；清override后原记录dpr=2但buffer仍为1710×896，
所谓恢复图与DPR1逐字节相同，故明确更正为live恢复2未验。最后一次有界补观测被能力文档／
标签页会话工具门拒绝，实际新DPR切换命令为0；不把工具拒绝判为字体失败，也不再追加轮次。
原始图／JSON与勘误都保留，具体恢复原因未知。
见[Web运行与DPR边界](evidence/font-memory-f4-2026-10-23/coordinate-owner-web-runtime-r1.json)。
两原服务器仅favicon.ico404，其它请求未见4xx／5xx；dev.logs零项不当作连续console覆盖。
三个分类符号是独立HarfBuzz已核的bundled字库覆盖缺口，没有换字体或改demo掩盖。

## 当前产品总量

下表是两个独立进程的当前绝对值，MB为十进制；footprint、RSS、共享映射和GPU相关子账不能相加。
没有F0同内容完整产品A/B，不据字体探针收益计算整应用降幅或字体占比。

| 样本 | footprint | 采样时报告峰值 | RSS |
| --- | ---: | ---: | ---: |
| 无项目Editor，launch+15.005s | 79.73MB | 191.84MB | 119.28MB |
| Native PR58 Player首屏初态，稳定等待15.004s后 | 389.94MB | 574.95MB | 76.20MB |

Player实际采样在launch+148.929s，初始未播放；没有为可选playing样本重开补测，不声称覆盖全部冲程活跃态。
这两个当前样本低于争取的400／900MB，不证明产品P95、整个课件所有阶段或最终全寿命峰值。
原ledger／header逐项一致，vmmap图形／Malloc／映射分类单列，不能反推精确字体分配器账本。
见[产品当前总量](evidence/font-memory-f4-2026-10-23/coordinate-owner-product-totals-r1.json)。

## 仍未关闭的产品项与收尾

真实IME marked／candidate／提交／取消、Native跨显示器DPR、当前Native Light、Web live DPR恢复2、
Native Player稳定暂停／独立Shell Stop、产品startup／首次交互P95、音频听觉、Web linear memory／JS heap
以及完整课件CPU／GPU／字体精确归因均未由本轮证明。CJK粘贴或逐字输入不作真实IME证据，工具往返不作产品时延。

按用户字体优先的范围，通用bounded查询、窗口／面板工具路由、Player暂停观察与既有Plot测试冲突只记录，
不扩大源码修复。自有Native验收进程、采样器与服务器已退出；临时caffeinate的已知PID也确认不在，
没有改持久电源设置或终止其它应用。所有可控原始生成物保留在
`/Volumes/App/codex/cell-font-refactor-2026-10-22/`，正式摘要、可复现QA源补丁与来源SHA纳入版本控制。

## 合并到 main 的集成复核（2026-10-23）

本次从 main `cb1e45d20` 合入字体分支 `b92a4a3f`，保留双方提交历史。
五个重叠文件已做双向逐字差异审查；main 新增的 Button、Checkbox、ColorPicker 和
InputNumber 拖动光标行为保留。原性能与完整产品验收仍绑定上文冻结源，未冒充合并后二进制的新测量。

main 新增的三个 Native 像素测试原来将整份 PingFang TTC 复制为 Application 源，触发
64 MiB 准入限制。本机系统 regular TTC 为 78,222,888 bytes；测试现使用正式系统字体入口，
显式检查 PingFang SC、Exact、System 以及注册 Inter 前 application_bytes=0。
原来的 7 项像素、裁剪、DPI、主题和容差断言完整保留，系统与应用字节预算未改。
系统注册会增加显式 PingFang SC → Inter 后的系统 fallback，未声称所有缺字行为或 face ID 不变。

完整 EUI 回归 1054 通过、1 失败、9 忽略；唯一失败为 main 已有的 Button 主题失效标记，
源码确定性归因和未单独运行旧 main 的限制见[后续事项](font-memory-refactor-followups.md)。
最初复用的构建缓存曾报告源码中实际存在的方法缺失，干净 target 重编后消失；
原缓存失败及测试适配前的 AtlasCapacity 日志均保留。

合并树还通过 Showcase 库测试（56 通过、1 忽略）、Editor `font_` 回归（5 通过）、
真实 GPU `shared_ui_atlas` 同步测试（1 通过，非跳过），以及 eui/eui_winit/render/ui_showcase
四包 wasm32 release 检查。普通 Native Showcase release 可执行程序构建成功。

合并版普通 Native Showcase 已真实启动，独立测试代理观察到中文首屏和 PingFang SC System。
下一步 UI 工具调用超时并重置会话，输入送达未知；本次输入及公式交互未验证，不以旧二进制的
交互记录替代，也未把工具超时判为字体故障。合并验证的父提交、命令、原日志摘要与 SHA 见
[合并集成收据](evidence/font-memory-f4-2026-10-23/merge-main-integration-r1.json)。

主代理已查看恢复后的窗口截图，中文与英文清晰可见，运行栏显示 PingFang SC / System；
独立测试代理正常关闭应用，主代理另核 PID62393 已退出。
