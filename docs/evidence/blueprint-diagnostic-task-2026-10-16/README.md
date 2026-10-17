# M6B1 有界诊断、进度与可信内置 Task 验收

日期：2026-10-16。实现基线 `fd21f14566190c0812e2399b5ca532c7777d92ed` 加本版变更。
本版实现和双端实际验收已完成。范围是确切可信内置 `org.cell.diagnostic` 的
`sha256_chain` compute Task；M6B2 对象能力、M6C 隔离、M6D 同步 Function、M6E 复用仍开放。
实施合同见[M6B1 方案](../../development/blueprint-function-library-m6b1-plan.md)。

## 实现和边界

SDK owned Context、finite fold 和 Runtime 原调用 permit 连通真实日志/进度。授权只批准
完整冻结合同/精确发行；原调用、来源、序号及累计 Host/字节配额均再检查。每 poll 最多
256 units，每 App advance 前后 drain 共用 8192 units；2ms 是软边界，不提供任意 Rust
callback 的抢占、硬实时或堆沙箱。旧 WASM 三 profile 和对象能力不因本版获得新权限。

暂停不启动 factory 或 poll；Stop、独立 Cancel、Owner 退休和撤权终结旧工作。FIFO 满保留
唯一结果，不重复算法或日志。100% 算法完成与真正输出接纳分开，最多八行、10Hz 只读投影。
实际 Output 输入发现默认 toolbar padding 把祖先命中框缩为4px，而 Button 绘制32px；本地
布局修复保留 EUI 祖先命中规则，两项实际 Down/Up 回归及完整内容几何通过。

真实 Session snapshot 后 cursor 读争用曾消耗唯一继续通知并误标 source stale；确定性红绿
回归使用同一真实 Mutex/Adapter。修复以单槽只读 worker/Web timer 请求下一次正式核准，
不会自行授予执行。Stop 后实际迟到通知不能复活旧 Run。
[确定性绿色门](lostwake-green-summary.json)、[授权重试审计](authorization-retry-audit.json)
与最终 App 门共同闭合此问题；历史审计里的 pending 是当时状态，由本版后继实际门关闭。

## 编译与自动化

[门禁摘要](gate-summary.json)保留命令、原日志 SHA、源码比较及准确范围；
[最终测试源码](tested-source-manifest.json)记录421个受观察文件，归档时全部匹配。
[候选比较](source-v3-comparison.json)明确较早 cancel candidate 有10个过时文件，不冒充最终源。

| 门 | 结果和范围 |
| --- | --- |
| SDK/macros Native | 110 passed / 0 failed；其后只有 Native-only fixture cfg，定向1项及 wasm all-targets 重验通过，生产13文件清单匹配。 |
| SDK 实际 Chrome | 9 passed / 0 failed；真实浏览器 owned Task 测试，与人工 Web Editor 门分列。 |
| Runtime Native / wasm | 最终完整 lib 224/0；最终 outcome/revalidation 的 wasm lib 通过。 |
| App 最终 Native lib | 1216 passed / 0 failed / 52 ignored，测试372.63s，完整命令373.883s，source_equal=true。 |
| App wasm all-targets | 通过，source_equal=true。 |
| Output 真实 pointer / 几何 | 17/0，已包含在 App 全量，不另加总数。 |
| Native v3 / Web v3 / Bridge CLI | 产品和 CLI 构建通过，source_equal=true；[执行文件与来源](native-v3-launch.json)保留包 hash。 |

Native source未读字段、平台未用项和 linker compact-unwind 警告保留在原日志；52忽略项未执行。
不宣称无警告，也不把专项相加成另一次完整门。

[最终交付检查](delivery-checks.json)另列 fmt、文档、依赖与 diff；格式门最初暴露上版
Bridge 拆分解析入口后遗漏的库存登记。[同基线调用证明](bridge-baseline-call-proof.json)确认
相关实际调用在 fd21f145 与本版相同；逐项审查后只修
[机器登记](../../architecture/format-baseline-registry.json)，未改 codec、格式族或检查器。
此登记会以 include_str! 进入运行发现 JSON；因此另做 v4 增量产品重建及双端冷开运行，
[v4 产品门](audit-v4-products.json)记录包含登记的422个观察文件，全部前后相等。
[Native v4](native-audit-v4.json)实际能力查询完整登记等于已审源，默认新Run自然完成，
冷开/Stop后全文仍等；[Web v4](web-audit-v4.json)同项目冷开仍为三节点三线/Cell/65536，
实际新Run `…28d5f422d1be` 自然完成并打印相同摘要。其元数据修补与 v3 完整按钮验收分列，
不把 v3 包说成已含新清单。
[原红](format-before.log)与[修后绿](format-after.log)保留，最终74类/78头通过。

## Native 实际运行、按钮与保存重开

第一次最终v3冷开保留PR2/doc5/clean，默认运行自然完成，tasks/waiting/fault全0。
另一次原 debug VM 在factory前Suspended，正式Bridge撤权后恢复并终结；
[最初作者比较](native-author-equality.json)、[默认原回执](native-cold-default-receipt.json)和
[queued revoke](native-queued-revoke-receipt.json)保留其脱敏限制。

实际窗口百万轮测试在0/1,000,000暂停，真实指针点击撤权，grant1→2且false；继续后
`cell.builtin.diagnostic_revoked`，任务清零，完整作者Query等于原百万轮保存基线。
[真实按钮回执](native-pointer-revoke.json)与下图对应 Run `…83684e86eb90`，该Run无结束日志或digest。
图中历史百万轮成功 `…19c6f774abb5` 的输出不能冒充撤权调用结果。

![Native实际暂停](native-paused.jpg)

![Native真实按钮撤权及本次错误](native-revoked.jpg)

正式 Reset 清除 rounds override 后 Save，完整 attachment 原字节恢复默认正文；
[作者恢复收据](native-author-restored.json)记录PR5/doc7是实际编辑产生的新版本。
退出旧进程，再启新进程冷开后[完整Query等于已保存新基线](native-final-cold-query.json)。
[最终默认Run](native-final-default.json) `…92de27d2de5b` 自然 completed、0tasks/waits/faults，
真实Console显示参考摘要；[Stop后完整Query](native-final-stop.json)仍相等。

![Native最终新进程的默认计算](native-default.jpg)

## Web 实际作者与运行

[实际操作收据](web-acceptance.json)串联正式UI创建三节点三线、main、Save、最终产品冷开和按钮。
页面为本机18128，服务器root明确指向最终web-dist-v3。恢复默认参数并保存后cold reload、
正式打开同Project，仍为Cell/65,536和三节点三线；项目名WebM6DiagnosticsQA也实际持久。

![Web最终冷开作者值](web-cold-defaults.jpg)

默认计算自然completed、65536/65536已接纳，输出
`c73d5601f9946f1ad3444b516e45f66605000a4f52323723165c07ffa401bb5c`，与Native及独立SDK参考一致。
最终冷开后的新Run `…7792aabefb8a` 也再次完成，四条记录完整可见。

![Web最终冷开默认计算](web-default.jpg)

百万轮暂停于31,250，数秒后保持；真实点击按钮后禁用，继续运行得到同一撤权错误。
当前Run `…bba704751924` 只有开始/factory/error，没有本Run完成日志或digest。
随后Stop，Reset、Save、cold reload恢复默认作者；Web仅主张实际界面和可见保存重开，
不将截图延伸成Native式全量作者Query相等。

![Web真实暂停](web-paused.jpg)

![Web真实撤权后恢复拒绝](web-revoked.jpg)

![最终审计清单构建的Native实际运行](native-audit-v4.jpg)

![最终审计清单构建的Web实际运行](web-audit-v4.jpg)

## 历史失败、限制与生成物

全部原日志、请求/ACK语料、应用、QA项目、缓存和旧候选留在
`/Volumes/App/codex/cell/blueprint-function-library/m6/b1/`。本目录只保留精选小型回执、
源码/原日志hash和原字节JPEG截图；源截图虽部分名为png，实际JPEG，未转码或编辑图片。

较早App候选有一次debug Timeout，没有当时足够状态，不作精确事后归因；最终整合完整门已通过。
旧v2裁字和未命中撤权为失败证据，未计通过。Native一次保存后Bridge Start已知failed、
Observe确认run=null，随后正常启动成功；脱敏回执不足以断言其确切原因。验收曾尝试Undo，
实际Undo的是Save历史而未清工作副本输入，已Redo后用正式Reset恢复；没有重放未知写结果。
本版不把这些旧结果改写为通过，也不因最终结果覆盖其原始日志。
