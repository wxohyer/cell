# M6E5a 合并产品作用域验收

2026-10-18，本版相关回归与双端实际验收已完成。源码基线为
`15e7ad2cd666d35cd9ed36d51cf90c974a803bdb`，分支 `codex/blueprint-function-library`；
本版限定当前合并产品的项目/Run/授权接缝，不改变实例资格、预算、作者格式或默认 Fresh。
[实施范围](../../development/blueprint-function-library-m6-plan.md#2026-10-18-收尾分版)与
[App 合同](../../../app/cell_editor/docs/sync-instance-reuse.md)继续有效。

## 已提交阶段与原报告

| 提交 | 范围 | 本版引用方式 |
| --- | --- | --- |
| `1ecf815b` | D4 同步声明错误及 Capture | [原阶段证据](../blueprint-sync-business-d4-2026-10-17/README.md)，不改写旧 2ms 失败 |
| `e562ff4c` | D5 同步函数受控调试 | [原阶段证据](../blueprint-sync-debug-budget-d5-2026-10-17/README.md)，不重挂原产品矩阵 |
| `0ef01e41` | E4 显式实例复用与共享 Console | [原阶段证据](../blueprint-app-instance-reuse-e4-2026-10-17/README.md)，与当前合并产品分源 |
| `15e7ad2c` | 合并组合入口与已有 main 能力 | 提交说明报告 Native 测试构建、105 项相关 Rust、15 项打包及 wasm32 检查通过；本轮未重跑这些门，不能以此代替实际窗口 |

相对第二父 E4，同步 backend、factory、runtime_options 和 advance 预算生产文件未变；
application_run、项目生命周期、run_output 与 UI/Scene 打开/读取路径有合并增量。
因此本版采集当前产品的最小组合运行，不重做无变化的 D4/D5/E4 全矩阵。
[源码审阅](source-review.json)逐一保存六个生产文件的当前 SHA/大小与 E4 第二父等价结果，
并列出受控回归的实际覆盖边界；这不是本轮测试执行或全工作区等价证明。

## 原 Native 产品与隔离重打包

[产品交接](native/product-handoff.json)绑定当前 `15e7ad2c`，原交接 SHA 为
`05d54d66b8d4cbfd3cfe61710777ff13adffe3ab6e3b5c1293058996527c1a3d`。
正式 Debug 打包实际 174.51s、exit0、source_equal；[构建小字段](native/build-selected.json)
保留原 argv、时刻与全来源记录的 SHA。已签名 App executable 为
`b86e6ef76a711f3d55d66b4e2e2dabc82ddaabe0ff93d99887a8482898f5be4a`，新打包并固定的 helper 为
`89e33502d0f3da77d72e41211777edfd34a148f87a7bfffefe1f75a3c466f655`，strict 签名校验通过。
这是新产品，不沿用 E4 旧 helper 身份；没有以构建替代窗口或成本验收。

产品 metadata 的 `source_dirty=true` 如实保留：[LFS 记录](native/lfs-materialization.json)
说明 79 个已跟踪证据图实体化至已提交 OID/大小，851 项资源环境检查通过，文本源/index tree
保持；不能称整个 tree clean，也没有源码编辑、stage 或 commit。

为保留 first 的未保存窗口，后继使用[隔离身份重打包](native/isolated-product-handoff.json)，原交接 SHA
`7ca3b3990b0834dd69bda04845590f204da8ac21d413b1dc6bce74e9f032b6d2`。
先完整复制原产品，再仅调整 bundle ID/managed metadata 并调用原官方签名及校验；没有 Cargo 或生产源码变化。
新 ID 为 `dev.cell.blueprint.m6.e5a.isolated.20261018`，签名后 executable SHA 为
`da03df7eb9d14d131cb092064ebd280ef0b69f5859725d631036e6838cb82d88`；签名改变意味着不能称完整 EXE 字节相同。
源代码仍为 `15e7ad2c`，原 helper `89e33502…6f655`、签名和 manifest 逐字保持，原包复核未变；
该重打包只提供后继实际的产品来源，不能单独补填运行结果；当时切换失败见下文原观察。

## 原合并 Web 产品

[交付](web/delivery.json)原 SHA 为 `54232d04364410a58141cd945b846fac03a0eafcc729e5567cf8cd188d4fbe24`，
固定当前 `15e7ad2c` 的正式 web-dev 构建，Trunk 651.78s、exit0、source_equal。
[构建小字段](web/build-selected.json)、[真实编译行](web/actual-compilation-proof.json)分别保留原日志的身份及
29 个本地 crate 的实际重编，含 App/EUI/render/runtime/scene；不把缓存命中写成新编译。
[产品](web/web-product-receipt.json)与[HTTP14](web/HTTP14.json)绑定 module `c42f1612bb52a77f`，
WASM 为 102897485B、SHA `57c56d6560ca80258f4463c71882e2a50e092647bede72521c558f8413820031`。

本轮服务使用独立 origin `http://127.0.0.1:18211/`，未主动更改旧18210，不清旧 IndexedDB。
[环境小字段](web/environment-selected.json)、[LFS实体化](web/LFS-materialization.json)和
[stat刷新](web/LFS-stat-refresh.json)分列环境恢复；完整源映射与 Rust log 保留外部。
该交付不含 E5b 后继 test/tool 改动，只由其原A阶段实际反馈，不用编译替代项目接缝验收。

## c8a Native 产品及后继 Copy 产品

[最终交付](native/final/product-handoff.json)原 SHA
`16abb853916a304d2d171655676249238433635734f3a8ad8a09f8a08d946f68`，基于15e7加已审 guard、
Native 原生命周期回执及 Output Copy 请求修补；物理树内 E5b 测试/工具单列，不声称 clean15e7。
正式[打包](native/final/build-selected.json)35.77s/0/source_equal，新 bundle
`dev.cell.blueprint.m6.e5a.final.20261018`，executable SHA
`c8a50b8d05e90003766638ac740ec2d91a2c47dbc84219a50819c808fb81174f`。
本次官方 prepare/sign/hash/pin 的 helper SHA 为
`37e104833b023b5639746f08073be18708cb1b296ac1759e6cb20628ebab9173`，App/helper strict 校验通过；
不沿用旧89e helper，不在 pin 后重签。旧现场未主动清理、QA 原件保留；本产品A/B实际与冷开失败如下分列。

Copy 修补将原输出面板选中文本交给既有 `request_clipboard_copy`，把返回的正式请求送入 frame 请求队列；新 Host 执行该队列，
legacy clipboard_text 写入不能替代。没有直接执行 OS/浏览器剪贴板、第二套选区或绕过平台 Host。
[同一整合回归的旧红/新绿](lifecycle/copy-red-green-selected.json)为旧 requests0vs1 的0/1，
新唯一1/0/source_equal；新编译9.00s、测试10.21s，不能算新增 busy 门或产品实际 Copy 通过。
与原 recent2+retained1/最终busy13合计17项相关绿各保原来源，不称一套同binary新17项。
[c8a 产品阶段七路径核对](final-source-correspondence.json)记录当时 Main 七个 E5a Rust 文件全字节等于该 Native 输入；
Web r03 的两个有效生产增量 guard/ui 也全字节相同，Native 生命周期分支受非 wasm cfg，测试不进入生产。
其他 Web 文件差异及缺失测试不伪称全文件相等，不扩大为全工作区/所有配置等价。

后继[Web Copy r03 产品](web/copyfix-r03/delivery.json)仅在 r02 的有效生产代码上增加同一 ui.rs 请求修补，
Trunk87.67s/0/source_equal，module `5d934f6d6417cdb4`、102903129B，WASM SHA
`cdc139837d6ee77be3d16ca777576de99648fdff94e2217a0dfd21dd2f67be8c`。
[产品库存](web/copyfix-r03/web-product-receipt.json)和[origin补充](web/copyfix-r03/receipt-origin-addendum.json)
分列固定来源及计划18212续接；后继[实际交付](web/copyfix-r03/served-handoff.json)与
[HTTP14](web/copyfix-r03/HTTP14.json)已齐，不能把 r02 A/B 矩阵改挂 r03。

### 分源实际与 Native ColdFix

Native final [阶段原收据](native/final/partial-receipt.json)与[实际启动](native/final/launch.json)明确设 `CELL_SYNC_REUSE=qualified-one-slot`；
A、B 首轮正式 Open 均 completed，A完整作者Query为P8/D17 exact。
A Run `2485f08dbf63`/Owner `b821732f7d79/1` 单mount0/Stop，切 B 后未授权准备拒绝原精确包，
授 B 后 Run `c99715bf6d10`/Owner `c9b7b4f6ba2f/1` 单mount0/Stop，Save为空Diff/validated、项目Revision4保持clean。
[原文792B无损gzip](native/final/A-B-raw.txt.gz)与[真实选择Copy图](native/final/A-B-selected-Copy.png)
匹配，Native OS原文回读通过。正常Quit exit0后冷开 B，原 operation
`fb20f385-8352-42e4-a50d-08b17c89b3f7` 的[读回执](native/final/root-original-operation-read.json)
仍为 retired-grant `known_error`，后继[状态](native/final/root-late-state.json) `pending=true`；
没有重发写入或把它改成 completed。该旧c8a产品的冷开未通过，不能因后继ColdFix成功改写原结果。
后继源码分析发现 Native 初始 activation 前已启动 Recent reader，`query_local_project_root` 在 Head I/O
期间持有同一 SessionMutex，原 `activation_probe_admitted` 未排除该已知 reader，可能耗尽有限探测前沿后锁存 Busy。
晚时点 sample 的 worker idle 支持“并非持续运行中的锁占用”，不能证明当时每次 probe 的具体持锁者，
不宣称持续死锁或把缺失动态采样补成确定时序。
Root 随后实施 Native-only 排除 `recent.pending` 的原准入门及真实 TaskHost/原 sequence 回归，红绿与新包如下。
[r05 源审](lifecycle/cold-reader-r05-source-review.json)明确只在 `activation_probe_admitted` 排除
`recent_projects.is_pending`；初始加3次前沿及10/20/40ms均不变。新正式回归真实调用 RecentTaskHost
的 `source.query_local_project_root` 后受控保留完成150ms，等待期间 probe 不消耗前沿，释放后原一次Open/原sequence完成；
受控保留的是完成交付，不宣称额外持有真实 Session 锁，也不改 Web 行为。
[最终红绿](native/coldfix-r02/red-green-selected.json)取得旧生产真实probe2vs1的0/1因果红，
同最终模块14/0/source_equal，新no-run12.45s、模块9.59s；此前受控lane未启动的Disconnected准备红只留外部，
不当因果证据。最终14取代同组旧13，不能14+13累计；连同原recent2+retained1+Copy1为18项分源相关绿，非同binary新18。
[ColdFix产品](native/coldfix-r02/product-handoff.json)原交接SHA
`155570e7304ad43e119e0f94be3f0e83b994f9db185a6ff323ccfc1a955c118d`，
[正式打包](native/coldfix-r02/build-selected.json)24.35s/0/source_equal，新bundle
`dev.cell.blueprint.m6.e5a.coldfix.20261018`、EXE `0c84ad0e…fd1cd5`、helper `53420872…76caa7`实际pin和strict通过。
[七路径核对](coldfix-source-correspondence.json)全等当前Main/Native最终输入，Web两个有效生产增量保持不变，
Native-only与测试差异不冒充全文件等价。产品显式使用Codex专用 `CELL_USER_DATA_PATH`、qualified与TMPDIR，
first/cold复用同一user-data；默认真实用户目录未修改或迁移。
新包只复验 fresh B37 的正式 Open/grant0/Save、正常Quit0、同B冷开/重授0/OS Copy/完整Query；
不重复旧 A/B 矩阵，不改旧失败或Web有效行为，也不新建Web产品。
新ColdFix first短窗wait仍曾返回retired-grant，不能写成首次wait无错误；Root随后独立
[state](native/coldfix-r02/first-root-late-state.json)已见同B/gen1/pending=false，
[观察同原operation](native/coldfix-r02/first-root-original-operation-observe.json)确认原
`ce3bde00-1c6a-400f-96cb-55aad1a22f3f`、sequence1/gen1/ProjectB/status opened已经completed。
这是同ID的后继最小生命周期绑定证明，不重发Open、不改Bridge或重建产品；与旧c8a冷开持续Busy锁存分列。
最终[小字段收据](native/coldfix-r02/final-receipt-selected.json)保留原大收据路径与SHA，未复制完整schema/正文：
first PID27527、Run `607d3cba2d52` 单0/Stop、Save P4/D10 clean，正常Quit/exit0后新PID27910，
在相同Codex user-data/qualified下正式冷开同B。cold原Open `bdc4c92f-e88a-44a9-a375-00d1549ca1b1`初wait窗口仍保原退役错误，
后继同原ID已completed/pendingfalse，无Open重发；精确重授首Run `5c20c3d7ac78`，Owner `5c43b9067ea1/1`，
单0/Stop。完整Query与first保存基线及运行后全等，25nodes、P4/D10 clean，canonical SHA
`20a8afe0f457a32c5fabccc7856d1be57b6e59a753b536859584a818085df110`保持。
[first图](native/coldfix-r02/first-mount0-Output.png)与[cold真实选择Copy图](native/coldfix-r02/cold-mount0-selected-Copy-stable.png)
分别留源；[cold原文295B](native/coldfix-r02/cold-mount0-raw.txt.gz)由OS回读匹配，SHA
`0d4cd43488e9e1e0fc64b3128664f8da71c98ea5fcb09ea5e32841897413a370`。
原大收据SHA为`11ef41ba2a065e42b8a80bc776b931678f862b85e10a369479a67cd426e7bec0`。

Web r03 [最终原收据](web/copyfix-r03/final-receipt.json)只补Copy所需的新 Run `a15f057337dc`/Owner `106f1411b55a/1` 单mount0/Stop，
[图](web/copyfix-r03/mount0-selected-Copy-stable.png)保真实选择及Output稳定。
TabClipboardAPI 空串本身不代表产品Copy失败：Root独立读OS剪贴板[结果](web/copyfix-r03/root-os-clipboard.json)
为295B，SHA `1283d03e5272b7c48a5ccb1cd77930bbbc78585ebaaf70dd31b7b3945a3d4a14`，
[完整原文](web/copyfix-r03/root-os-clipboard.raw.gz)包含新Web Run、不含旧Native `c997`，实际Copy通过。
该通道范围与r02的原缺口/空回读分列；r03不重复或重标r02 A/B/cold矩阵。

## 验收清单

| 门 | 当前状态 | 接受条件 |
| --- | --- | --- |
| Native 产品来源 | 最终产品已交付 | 新最终 App/helper 字节及严格签名见上；不以旧产品替代 |
| Web 产品来源 | r02作用域/r03Copy均已交付 | 对应正式 web-dev 产品与 HTTP14 字节一致，实际分源报告 |
| 原合并产品 A 按钮 | 原产品分源保留 | Web 原 c42f 产品同 Run 三条0原文完整；Native first 两物理输入/AX可见0但无全部 Console 原文，不推三零或全接纳 |
| 修后产品 A 最小正向 | 已完成，保持产品分源 | Native final/Web r02 各显式 qualified、精确授权、mount0/Stop；Copy Native final/Web r03另有原文，不重复原 A 按钮矩阵 |
| A → B 作用域隔离 | Native final/Web r02已完成 | 正常项目切换、B 未授权拒绝/精确授权后成功；不借用 A 的 grant/Owner/来源，原产品/Run分别保留 |
| 原撤权/取消边界 | 沿原分源证据，不新增重复窗口项 | E4 原实际撤权拒绝及 E2/E3/E4 受控退池/取消/接纳回归按原范围引用，不称本版新实际撤权通过 |
| 修后保存与冷开 | Native ColdFix/Web r02均完成 | Native正常Quit0/同B新进程、同原Open后继completed/pendingfalse、fullQuery exact/cold0/OSCopy；初wait原错保留。Web Save无更改/cold重授首0，不补完整作者 Query/history/cursor |
| 身份/取消接缝回归审阅 | 原回归保源，实际缺陷有最窄补充 | 原E2/E3/E4不重跑；最终busy14+recent2+retained1+Copy1共18项分源通过，旧13不叠加，失败准备与因果红分别保留 |
| 文档与差异检查 | [静态收据](static/doc-gates.json) | 格式基线/七Rustfmt按原收据，文档链接及本版差异分列；不把静态检查当作运行证据 |

## 切换缺陷的最窄修补及原阶段结果

原 guard 将所有 `saved_revision=None` 都当作未保存作者状态，但正式创建并发布的干净初始
NewBlueprint 可以不产生正文版本：目录已发布、D0/dirty=false、saved=None 与未发布目录创建须区分。
修补保留完整作者集/global dirty 及原 ProjectRevision/cursor 检验，仅在干净初始无保存版本的集合存在时，
额外要求原精确 author cursor 和既有 `session_is_fully_published` 证明；缺证明/错误仍拒绝。
不改 SaveAll、不伪造 Content，也不把全局 fully-published 条件强加到原 all-saved-body 的正常目录退休路径。

第二个缺陷在 Native 的原生命周期回执：B 的只读 activation 暂态 Busy 曾先把原 operation
终结为失败，之后 ProjectOpened 尾部才完成，不能以“B 已打开”或放宽 observer 断言冒充原操作成功。
[回执修补审阅](lifecycle/receipt-fix-source-review.json)限定 Native：已有相同 activation 续接待办时，
保留同 sequence/session/generation 的原 pending 操作，只执行剩余尾部后完成原回执；终态错误仍按类型失败。
这不重放 provider Open 或作者 Command，也不增加第二份作品/授权权威。
该 r01 审阅为早期阶段；[最终 r02 源审](lifecycle/receipt-fix-r02-source-review.json)进一步覆盖公开显式 retry
返回终态失败时立即完成原回执，不依赖未来 poll。最终单个回归包含成功、自然续接 PermissionDenied、
显式 retry PermissionDenied 三样本，不能按样本或红绿阶段叠加为多个通过测试；实际门按后继明确来源报告。

原 red 首轮是 cold observer fixture 失败，并非目标 guard 红；后继 red-r02 才实际到正式 Open B 的
未保存拒绝。guard green-r02 的 recent 两项为1通过/1失败，新用例因 B 的中间 Busy 原回执问题失败，
后续身份/作者断言未执行，不能列3绿。最终严格回归必须同时验证原 `8101` operation 的成功回执、
恰一次 generation 递增、ready Session/无 activation retry，以及 A 的 Head/catalog/cursor/history/正文全保持。
Root 随后安排 Native 最窄红绿及新产品；分阶段结果如下，不以旧成本正常 close 或新 Web 编译补填。

[Native 分源门](lifecycle/native-gates-selected.json)已取得 recent2/0、retained-catalog1/0，以及最终 busy
模块13/0，各门 source_equal；13只计最终一次，不累计旧5/8、11/2或内部三个分支样本。
recent 回归包含原 `8101` 成功回执，busy 新回归验证原 `8102` 的成功、自然及显式 retry PermissionDenied。
原 guard 真红在 formal Open B 未保存拒绝；原 receipt 旧生产加新测试也为0/1，分别保原 binary/source 与日志。
busy 模块早期那轮13项的初始 Create Busy observer，以及随后样本把最近项目通知当终态等测试观察准备失败
独立保留，不描述为产品新回归或叠加通过数；最终要求未放宽原 sequence、一次 Open 和作者保持。
这些为当时16项相关门跨来源，不是同一新 binary 全套；最终busy14取代旧13并合Copy后共18项，产品及实际见前文。

## 已有回归的准确边界

### Web guardfix r02 作用域已通过，Copy 原文未通过

[r02 产品](web/guardfix-r02/delivery.json)在原 `15e7ad2c` 加已审 guard 上实际 Trunk 190.37s/0/source_equal，
module `66f15132ff9abbc7`，WASM SHA `e99e6f19e127ecaebefe2f5bc366633ce4898686eab86f63cf5d82ed9ea032fc`。
[有效生产源码](web/guardfix-r02/production-source-proof.json)与[独立18212交付](web/guardfix-r02/served-handoff.json)
保留来源；物理树内的 E5b test/tool 不进入该正式产品。不把后继 Native-only 回执修补移挂为新 Web 行为。

[本轮原收据](web/guardfix-r02/final-receipt.json)记录同页 A61 的首 Run `fa30e105f6eb`，
Owner `b867bca5e1e6/1`，仅 mount0/Stop。其[三条日志图](web/guardfix-r02/A-mount0-Output.png)
为 start/INFO0/Stop，不是三条0，也不是 Scene 加载验收。随后正式导入 B37 并从标准 Open 选择
项目 `01a14909-1b9a-75e3-8c83-3b08914d12cf`，与 A `01a148a9-814d-7482-8c2d-31b711616dea` 不同，
[项目身份图](web/guardfix-r02/B-selected-project-id.png)保留；未出现 guard 拒绝。

B 没有 grant 时准备明确拒绝精确 `04b6a693…6110b` 包，没有启动 B Run，
[拒绝图](web/guardfix-r02/B-ungranted-rejected.png)证明 A 的执行批准没有带入 B。
正式批准 B 后新 Run `d61d66778a8c`、Owner `d63ec1082c06/1` 单 mount0/Stop，
[结果图](web/guardfix-r02/B-granted0-Output.png)保留。正常打开原 New UI.eui 作者页后 Save 显示
[无更改](web/guardfix-r02/B-save-nochanges.png)，可见 Revision5；此前无活动作者页时 Save 禁用，没有 operation。
页面正常 reload、标准 Open 同 B，[再次要求批准](web/guardfix-r02/B-cold-regrant-required.png)，
精确重授后首 Run `03042113b319`、Owner `032821d4a4ca/1` 单 mount0/Stop，无重试。

冷开后[真实全选及Copy按钮图](web/guardfix-r02/B-cold0-selected-copy-stable.png)证明 Output 仍稳定，
但[Copy 原回读](web/guardfix-r02/final-receipt.json)为 TabClipboard.readText 空串，`raw_match_passed=false`。
不能写 Copy 原文通过或推断 OS 权限限制。Root 已定位 App 仍写 legacy clipboard_text 而新 Host 执行
clipboard_requests 的接缝，随后完成最窄请求修补和整合回归；r03仅补实际Copy已通过，不重做本轮作用域矩阵。
Web 本轮没有完整机器 author/history/source Query，仅据完整 QA 来源、公开项目选择、可见 Run/Asset/Revision 报告。

### 原合并产品的 Web A 阶段

[原 A 收据](web/original-A/A-stage-receipt.json)记录 `15e7ad2c`/module `c42f1612bb52a77f`
在新18211 origin、显式 qualified 模式下正式导入独立完整61文件 A 副本并精确授权。
首 Run `00e5d2e2141e` 实际 mount0 加两次真实 Button0，同 Owner `f41524e2fe43/1`，正常 Stop。
[Output 图](web/original-A/A-two-events-Output.png)和[原文无损 gzip](web/original-A/A-two-events-raw.txt.gz)
证明同 Run 三条0；无活动作者页时真实点击/全选/Copy 保持 Output。
该原A阶段未发送作者修改或 Save，B 没有导入、打开或运行；后继r02作用域另有完整实际，
旧 A 结果不改挂后继新模块，也不推完整 Web 作者/history/cursor 或机器 Instance 身份。

### Native 原观察与未通过的切换

Native 第一次正式 Open A 的 operation `b436d49f-af60-4e39-a689-748cc5da4893` 等待收到
`instance_changed / receipt belongs to a retired project grant; do not replay`；
[原 operation](native/original-open-A-error.json)保持 `known_error`，未重放或改称 Applied/completed。
后继独立[完整只读 Query](native/observed-A-after-original-open-error.json.gz)确认当前 A 为 P8/D17、
dirty=false、read_only=false；它证明当时可读的当前作者状态，不能倒推原 Open 回执已经成功。
当前 A 的授权/运行可沿现有正式路径继续；不把该回执错误扩写成作者数据丢失或整个阶段无错误。

随后 first 窗口 A 首 Run `01a14ab2-6464-73c2-a751-7d40adf2faef` 有 mount 及两次真实按钮物理输入，
各次 AX 可见 0、同 Instance/fault0，随后 Stop。该轮未取到六条 Console 的原文，不能据预计条数
推成三条零或声称全部事件被接纳；行中可能有 Audio 信息。Stop 后窗口工具返回 `userchanged`，
后继作者状态为 P9/D21、dirty=true。Root 对完整 Query
`read-0030-A-full`（P8/D17 clean）与 `read-0042-A-full` 解开内嵌 JSON 作了
[精确差异](native/root-author-change-precise.json)：六个既有节点的 presentation 位置变化，
连同 dirty 投影、字节数及 revision 变化；没有拓扑、输入、包或来源改变。
该轮不再宣称作者保持，原因不归因用户、工具或产品。当时保留旧窗口和未保存副本，未 Save/Discard/Quit；
随后用同代码来源、独立 bundle identity 的隔离窗口和新 A/B 副本续接，原两个按钮结果只留 first 范围。

隔离 Native 的 A 已完成 mount0/Stop，并取得 Output 可见0及 Copy 原文；其后
[Open B 原 operation](native/isolated-original-open-B-failed.json)
`2118d993-8578-415f-a766-39cfd266afbc` 终态 `failed`，报告存在未保存作者状态。
只读检查发现未使用的 NewBlueprint 为 saved=None/dirty=false/D0，已发布 P8 的目录也未给它 current_revision；
UI 与包已有保存版本。一次正式 [SaveAll](native/isolated-reviewed-save-selected.json) 已知完成且 validated，
仍保持 P8/UI D17 和完整 UI snapshot 不变，NewBlueprint 仍无已保存 revision。
这不标成 Bridge 阻塞或切换通过；随后原guard因果红、最窄修补与实际作用域通过分别保源，未覆盖本次原失败。
E5b 独立成本夹具的正常 close/租约释放不替代这个真实项目切换门。

### 已有组件回归

- E2 `sync_reuse` 真实 Wasmtime 的循环 charge 取消、接纳取消竞争、完整身份/source/grant
  改变与失败退池，见[组件合同](../../../blueprint_function_wasm/docs/instance-qualification-e2.md#中心验证入口与边界)。
- E3 Chrome pool 五组含真实 Instance、charge 取消、撤权/接纳竞争、meter 清理和独立 bit oracle，
  见[实际测试](../../../blueprint_function_wasm/docs/web-instance-pool-e3.md#实际测试与同发布-oracle)。
- E4 `sync_instance_factory_tests` 使用实际 Native 实例覆盖每个 scope/source/grant 维度，
  以及预先取消 token 不归池；后者不是运行中的 App GUI 取消。
- E4 正式 Project/VM 测试覆盖撤实际 grant 后 idle 清空、Owner 退休、新 Run、terminal gate、
  Business/trap 及作者正文/history/cursor 不变。源文件为
  `app/cell_editor/src/project_controller/sync_instance_reuse_tests.rs`。

这些受控测试不等于当前合并产品的项目 A/B 导航实际证据。Web 同步调用期间无法处理新的 UI
输入，调用间 Stop 不得写成调用中异步抢占；未知非局部退出的全部动态注入未提供。

## 保持的限制

Root 本轮[格式基线检查](static/root-format-baseline.json)已实际 exit0：76 format families、79 header types。
此一次共享结果供 E5a/E5b 按原收据引用，未由文档 owner 重跑；它不代替实际验收或文档/差异检查。
[r06 最终七 Rust 文件格式](static/root-e5a-final-rustfmt-r06.json)由 Root 检查exit0，含精确argv与最终七SHA；
[r05阶段](static/root-e5a-final-rustfmt-r05.json)及[此前格式收据](static/root-e5a-final-rustfmt.json)保留原来源，文档owner未重跑。

Root 后继只读 ps 未见早期旧 Native PID，未发送终止或 Save/Discard，不能保证旧窗口当前仍运行，
退出原因未知；原 QA、快照与日记保留。18212 原监听后继也曾自然未见，不推断因果；
新服务按产品逐项 HTTP14 校验后才交实际验收，不因换服务重写旧结果。

Native2ms/Web4ms 跨 builtin/sync 共用 advance，8192/poll256、首次实际工作一次锚定保持。
新预算政策不是性能优化，不保证硬实时、零超时、完整 OS 沙箱或任意图都命中池。
E5b 同发布成本比较与回退判定仍待完成，本版不能关闭整个 M6 或宣称复用收益。
旧 Native Quit unknown、Audio Xrun 及 Web 不具完整机器作者查询的限制仍按原证据保留，
不因本版后继成功倒写旧失败。所有本轮大原件/产品/日志位于
`/Volumes/App/codex/cell/blueprint-function-library/m6/closeout-2026-10-18/`。
