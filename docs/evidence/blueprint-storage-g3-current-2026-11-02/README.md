# G3 当前根、稳定顺序与回执调度

2026-11-02，基线 `e07d1fd3`。本片建立普通 Program 的稳定 NodeId 顺序与当前附属根，
并修复实际 GUI 验收暴露的能力重试阻挡已接受回执分页的问题。Native、真实Chrome、
Main SDK、新包GUI编辑／运行／保存／新PID功能门已通过；限定阶段完成，未关闭项分别保留。

## 代码与格式边界

- OrderedMembers 用同一持久槽表保存当前值、前后 NodeId 与退休值，删除 ordinal
  顺序树及 NodeIndexes 的重复 tail／previous。NodeInsert2 和显式物化共用该顺序。
- comments、groupPins、events、handlers 进入 Working 当前持久根。借用查询、
  App 显示 DTO、canonical／Run 物化从这些当前根取值，不另建作者正文或历史。
- 当前根提供 Node→comment／group／groupPin／handler／event.entry、Pin→groupPin、
  Group→children 的精确定位；连线继续使用原 Pin adjacency／EdgeKey／route 根。
- 冷费用从真实字段与字符串形状取得，合法 object／struct-sequence 使用同一 owning
  字段位置模型；普通 Node／Pin 数组不冒充附属数据。构造前预算不足不得 decode／安装。
- `changed_nodes` 非空时不再保留不会被使用的旧原文字节上界；已有投影统计保留到真实
  重测完成，最终指标相同的编辑不再先清零再改写缓存根。正文、顺序与 Arc 共享断言保留。
- SignatureMetrics 的事件参数仍绑定原 Base。本片没有原地修改这些参数的 producer，
  原完整拓扑操作会重建 Base；以后局部事件声明修改须同步处理签名来源失效。

Reference4、Program1、working2、descriptor6、NodeInsert2、WireDelta1 保持。
PinShape／descriptor7 和局部删除属于后续子阶段；PropertyTopology1 及有界全文删除
尚未替换。本片没有旧版本 reader、迁移器或节点／SDK 名称专属存储算法。

## 实际测试与来源

| 门 | 实际证据 |
| --- | --- |
| Native 当前根与稳定顺序 | 2 passed；fresh canonical 后中间／多段恢复、旧 lease、完整附属引用与物化一致 |
| 原 NodeInsert | 9 passed；逆操作前后字节及精确计数、出生／恢复等原断言保留 |
| 原集合共享与费用 | 2 passed；变长属性5笔实际写，同指标3笔，Arc 共享／业务顺序／正文一致；真实冷开行投影 oracle覆盖32/256/1024 |
| 新 object／sequence 预付 | Native 1、真实 Chrome 1；三种合法布局真实 owning decode、独立附属费用、实际 retained 上界与拒绝原子性 |
| Chrome 当前根 | 2 passed；与 Native 同逻辑，在真实浏览器执行 |
| Main SDK 保存新 PID | 父45158→子45168及资格重编后的父50401→子50423；两真实 SDK、历史、保存、冷开继续创建通过，各窗口分别记录 |
| 调度修复前 | Main 1 failed、exit101；Core 已接受，期望cursor5而GUI仍4，receipt offset0，worker=false、retry_due=Some |
| 调度单行修复后 | Main 1 passed、1.76s、exit0；115949B真实 Reference 完整分段消费，原CID只接受一次，历史一次，真实worker在途仍阻挡 |

Web lib 测试最初因 Native allocator spy 的13个引用点编译失败，实际0 tests。
已仅给对应10个测试函数加 Native 条件，函数体逐字不变，平台无关语义测试保留。
不能把编译失败或0 tests计为浏览器通过。

共享 target 曾在切换隔离源码后因旧 mtime／dep-info 把旧 Core／DB误判 Fresh，
表现为当前源码有 records API、编译器却报告不存在。随后对实际差异的本地 crate
入口／manifest 做定点 mtime 刷新，内容摘要不变，并核编译路径及45份 dep-info 来自
Main。旧包保留，资格重编后 App／helper摘要改变，因此旧包 GUI 结果不替代新包。
后续跨工作区沿该构建资格规则，不清整个 target。

## 实际 GUI 与保留异常

旧 G3 包功能门曾完成移动、标题、Undo/Redo、Run8、保存及新 PID 冷开。正确来源
资格包再次冷开完整快照相等，接受移动／标题到cursor30，但重现“完整变更待读取”。
该现场的 Core 已 RecoverySynced30，GUI 分页未完成，未把后续动作当作无输入完成。

源码与真实 Reference 回归证明存在以下循环：能力的 retry timer 被
`background_read_in_flight` 当成真实工作；receipt 使本地 pending，能力重试又要求
没有 pending；双方无法前进。修复仅改用已有 `worker_pending()` 判定忙碌，
`needs_poll()` 继续负责唤醒与重试，不放宽作者权限或丢弃回执。S2 其余14个字段回显、
Draft、ACK 文件没有混入此片。现场没有直接记录 retry_due，所以不宣称它解释全部
桌面异常；真实回归的红绿结论分别成立。

另有卷掉线后旧 PID52660 的 IPC拒绝、FD revoked、正常Cmd-Q未退出及高CPU。
只读诊断无法得到可用栈；身份核对后仅SIGTERM终止，原exec实际exit143，未用SIGKILL，
不计normal0。旧私有项目、IPC、日志和失败采样全部保留。该环境异常不改写成代码失败
或正常退出通过。

最终固定包位于任务 `gui/apps-scheduler-fixed/Cell Editor.app`，新独立副本由正常关闭
的 Saved28／revision19 项目复制，878文件三份摘要一致。标题后无额外作者输入，精确
GUI instance 的 `project info` 返回 `pending:false`，确认 receipt 已清；底栏仍残留旧
文案，已核源码是同轮成功 refresh outcome 被丢弃，留 S2 状态传播，不称文案已修。

最初 Undo31／Redo32 操作的是 Title 后的 checkpoint Save，并非标题。只读核验29个
CAS对象与HEAD前后相同，证明其 `saved_selection` 效果和作者正文不变相符；该对动作
不计 Title Undo／Redo。后续从UndoSave后的cursor33基线，真实GUI撤销至34，attachment
与move29精确相等；Redo35与title30精确相等。GUI Run
`bprun:01a1988c-64f3-77a1-905e-216ff326929a` 输出8，零诊断／故障／丢弃。
显式Save35／revision25后PID57180正常退出0，新PID57444冷开完整snapshot逐字相等，
重新授权运行 `bprun:01a1988f-a867-7e40-a43b-ed1055948291` 仍输出8且零诊断／故障／丢弃，
第二PID正常退出0。旧观察CLI仅不变协议客户端，GUI作者动作均为实际界面。

**保留的平台异常：**另一次菜单点击使PID54549在muda0.19.3的macOS图标PNG编码处
发生 `ZeroWidth` panic、exit101。开启full backtrace的独立单次复现未再发生，随后上述
完整功能门通过；不能把未复现当作崩溃已修。只读源码审计找到菜单替换／原生回调的
裸指针生命周期风险，但未取得该次完整堆栈证明根因，没有提交猜测性依赖修复、升级或
catch_unwind。原失败、审计与后续通过分别保存；S5整体可靠性不据本片豁免。

## 最终固定候选

源码冻结61项摘要：
`a61706fd8417907750f2502168dab03e3964abad93eea49f217bd96a5ce3bbee`。
App／helper顶层dep-info指向Main，构建前后源码内容相同，无额外入口touch。

| 产物 | SHA256 |
| --- | --- |
| App，`dev.cell.g3current.fixed.qa20261102` | `587b01d960ee6512656ed0a73697c23c9feb23705f11453150d65c6c8f1abe7d` |
| 官方签名 helper | `eec86bd3793e8ed34222680e85e31fa93fc2ad0dbc5e6d596f7e368c60664dce` |
| Bundle7文件清单 | `8075352d44daef2c2676722562e65f5405ecd3b7696f39d93097878c9355d107` |

完整生成物在 `/Volumes/App/codex/cell-blueprint-storage-700-20261030/s1-g3-20261102/`。
源码／测试收据、GUI与诊断按独立窗口保存，二进制、缓存、完整项目不提交仓库。
CLI沿用G2 runtime构建`d453de3d…`，仅作不变协议的只读观察客户端，不冒称G3同源CLI。

小型版本化证据为[源码冻结](source-manifest.json)、[构建摘要](build-artifacts.json)、
[验证收据](verification-receipts.json)、[最终GUI记录](gui-result.md)、
[GUI本地空闲状态](gui-idle-host-state.json)和[保存历史对照](save-history-comparison.json)。
原菜单panic和退出143的环境异常日志均在任务目录，不重写为通过。

本片不关闭600/700长历史、页表示、精确Saved新表示、GC或S5；Debug时间不是最终
Release性能结果。后续阶段及未关闭门仍以[交付清单](../../development/blueprint-storage-s5-delivery-checklist.md)为准。
