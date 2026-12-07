# App 同步实例复用（M6E4）

App 默认仍为 Fresh；仅显式选择 `qualified-one-slot` 后，才为已有无状态 Number/Number Errors 证书保留一个实例。
原包认证、完整来源、权限与 VM 累计账本保持。当前平台策略是 Native 每 advance 默认2ms、Web默认4ms，
跨 builtin 和同步 Function 共享；8192、poll256、driver epoch及首次实际工作只锚一次保持，同advance后续调用不续期。
这是平台预算政策调整，不是性能优化，无ABI或作品迁移，不保证零超时、硬实时或任意图都命中实例池。

## 启动与使用

2026-10-18 合并基线为 `15e7ad2c`。E4 下列实际记录继续绑定各原产品；E5a 已完成当前合并
修后产品的最小 mount0/Stop、项目 A→B 未授权拒绝/精确授权、保存冷开/重授和 Output 选择/复制，见
[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-merged-scope-e5a-2026-10-18/README.md)。
Native ColdFix在同Codex user-data/qualified下正常Quit0后冷开同B，P4/D10 clean和完整Query等保存基线，
cold0/Stop及OS Copy295B通过。两个初wait退役窗口错误保留，同原Open后继completed/pendingfalse，未重发。
Webr02作用域与r03Copy分源，18项相关绿也保各source/binary，不叠旧13或改挂旧后端矩阵。
原合并 A 按钮与原 E4 撤权结果保留原产品范围，不增重复窗口项或重标来源。
E5a已独立提交`5693864b`；E5b [App成本比较](sync-instance-cost.md)已完成新Native/真实Chrome
各十二行及严格pair，详见[E5b证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-cost-e5b-2026-10-18/README.md)。
两端均Fresh创建6对Qualified创建1/复用5；仅每模式五个正式样本，Native复用VM advance
p95为0.276459ms，高于Fresh0.191917ms。保持Fresh默认/Qualified显式，不从计数、
Web4ms政策或backend中位数推出稳定全产品或Release收益；原样本继续绑定原产品来源。

Native 在进程启动前读取 `CELL_SYNC_REUSE`：未设置或 `fresh` 为默认，`qualified-one-slot` 为显式选择。
Web 在页面启动时从 URL 读取 `sync_reuse`，例如 `/?sync_reuse=qualified-one-slot`；缺省或 `fresh` 使用 Fresh。
空值、未知值和重复参数拒绝启动。选项在 Project 打开前冻结，不是作品偏好，同一进程/页面不能换模式。
`run_with_runtime_options(RuntimeOptions)` 是同进程正式组合入口，未经过启动配置的库调用默认 Fresh。

函数包仍沿原导入、正式 Project Command、保存和精确执行授权；关闭进程/页面后正常 Open，并重新授权原包。
复用配置不写入正文、Revision、Undo或包权限，也不新增 GUI 技术设置。
真实 Button 可用 ui.activate→Print 执行线消费同步 Function 结果，Function 本身只有数据口。

## 资格、所有权与退池

不可变编译 Module 可以共享。每个实际 Run 的 App Host 独立持有 factory 与累计 Ledger，至多一个有主的 slot。
完整证书 binding、Run/Owner/Instance、两代 generation、精确 package Project/Asset/revision 与 grant generation
不同即退休旧 runtime，不把旧实例重标给新调用。Invocation/Task 不进入保留 key，每次调用仍完整校验。
Task profile、Host context及任意 WASM 不因此获得资格，App不复制后端或自行解释证书。

调用先 take slot；只有本次成功、原 VM 最终门和当前 grant 都通过才保留。frame/meter/信用由原 E2/E3 后端清理，
App不保存输入或输出。失败、取消、超时、trap、Business、非法输入/输出、撤权、Owner/Run/项目退休均退池；
捕获 Business 也不能归池。无工作准入的提前返回同样退池，未知非局部完成不恢复借出的 slot。
每次复用仍收初始化费，原 VM pre/post preflight、账本与 post-finish check_gate 保持；Web失败详情不能绕门。

## 本轮实际与来源

| 范围 | 已验证结果 | 限定 |
| --- | --- | --- |
| 旧 Native274 / 新 Native r06 | 旧同binary7/0保原source；新正式组件1/0及完整12rows IEEE/累计账本。Fresh created6、qualified created1/reused5仅来自该组件1 | 不叠成新Main同binary8门，不由GUI推内部计数或性能收益 |
| Native r06 实际 | 两模式各同Run六真实Button、七0、正常Stop/Quit；qualified同Instance/0fault/fullquery等保存P8/D17。cold正常Open/精确grant后mount0+Button0，前后fullquery相等 | 原2ms Native产品身份保留，未重复后端矩阵 |
| Web r11 v1 / Web4ms | 首Fresh f5702541d496与首qualified 0c061711bbf9各mount+六真实Button七0/Stop；无active作者页且Activity旧Project时Output选择/Copy稳定。Save/cold374740759d78两0/Stop，重授与撤权拒绝完成 | 这是v1源3a9c47e9，不改挂v2；Web无完整query/history/cursor或机器Instance身份 |
| Web r11 v2 UI-only | 源c46aba50/module4f65ded1d99c205，正常Open保存61文件作品及精确grant，无active作者页，唯一mount4a4db8603f6c输出0/Stop；真实Move/press/release/SelectAllCopy保持Output | 仅补UI初始化/稳定性，没有重跑或换挂v1两模式后端 |
| Native r11 v2 UI-only | d58f产品正常无项目启动、Open独立61文件保存Button副本/精确grant；唯一Run4356e406af99 mount0/Stop，无作者页Output真实选择/Copy持续稳定，OS原文匹配 | 9条日志含6个Audio Xrun INFO；不是无诊断或新后端矩阵，不替代r06范围 |

原Web2ms r10两Fresh各六实际Button、六条0和一系统Deadline，instance2755/2500us超过旧窗口；
Qualified同Run669e6ca62874七0。原typed拒绝和D4/D5已提交2ms结果保持历史，不能以新Web4ms重标通过。

## 共享 Console 与回归

旧Workbench在无活动作者页、Activity仍为Project时，于任意Bubble把独立Output切回Project。
现缓存activity(key,target,visible)，仅同步真实选择变化；记忆前先传播未处理的key/target，保初始化及visibility夹入。
真实Project重选、同页toggle、独立Tab选择保持。它是共享view-state修复，无作者格式、权限或依赖变化，不是Bridge扩展。

相关UI8/0保原27be9044来源；最终causal fixture显式选Project后，旧生产在3411真实editorLabel Move/Bubble
将Output切回Project，0/1；同测试v2明确重编eui_components9.23s后1/0。旧3387/3389只是初始fixture断言，
原0.66s恢复源码复测命中旧artifact，均不称修后通过或直接因果红。后继1与原8不叠为9个独立用例。
双策略确定性门在2bad0033实际1/0，覆盖2/4ms锚定、同epoch不续期及8192/poll256耗尽；不是额外Web UI测试。

## 作者与保留限制

Button通过正式Command创建、连线并保存P8/D17 clean。最初无Button导出37文件；当前保存Web源61，
NativeR6对比快照63仅多session.lock/heartbeat，排两非作者lease后61/61全hash相等，SavedHead generation8。
旧mount override3保留，但已连接变量default0优先；新activate用独立entry/call0/Print，所以预期七0。
原Print非法enum的terminal Failed、新合法enum新operation续接、前四步缓存与Save原回执保留，没有重建成功节点。

原Native逻辑坐标36,51六miss与首3错误预期不覆盖，运行截图像素72,103后六事件被接受；遗漏grant的Failed
operation未重放。cold PID65507约43s发现延迟后未重启即正常Open/Run，live sample不当crash或永久死锁；
qualified Audio Xrun另列警告。Web不能借Native补完整作者/机器身份，实例化仍不可抢占，不承诺完整sandbox或性能收益。
精确产品、原失败、实际与静态检查见[E4精选证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-app-instance-reuse-e4-2026-10-17/README.md)。

最终v2双端UI原收据与可见0/原文已齐。Native使用独立61文件正式保存Button副本，不是handoff内37文件初始导出；旧65507的Quit调用超时仍属unknown，未重发、kill或删除lock。该未知退出与先前cold成功分列，不推断crash；新PID85776已正常启动完成本轮唯一UI Run。
