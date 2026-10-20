# Editor 32 项完整回归修复

本轮起点 `76096195`，分支 `codex/cell-editor-cli-c4c`。原完整门来自 Agent A4：
1488 passed / 32 failed / 42 ignored，原日志与逐项审计分别保存在
`/Volumes/App/codex/Cell-editor-cli/agent/a4/20261020-build/editor-accepted-tests.log` 和
`editor-failure-audit.json`。它是历史输入，不能将隔离通过或正确配置后的结果回填为原门通过。
本轮逐项对应表在 `/Volumes/App/codex/Cell-editor-regression/r32/original-32.json`。

目标是修复真实产品缺陷、失配的测试夹具或明确缺失的构建前提。保留 helper 固定摘要、
权限新鲜性、原操作回执、作者状态和执行预算；不删断言、跳过失败、伪造来源或自动重放。

| 阶段 | 原失败数量 | 范围与退出门 | 当前状态 |
| --- | ---: | --- | --- |
| R1 | 10 | Native helper 构建、签后固定、真实测试二进制布局与外部函数执行；缺失/篡改负例继续拒绝 | 专项及实际运行通过，独立提交 |
| R2 | 9 | 会话恢复 epoch 与能力激活探针分清；保持有界 Busy/Pending/错误门；项目路径错误与正式分类一致 | 专项及实际运行通过，独立提交 |
| R3 | 2 | Saved 发布测试 Port 委托真实来源捕获/复核；冷开与精确 Saved 资源证明 | 专项及实际运行通过，独立提交 |
| R4 | 3 | 材质与 UI 资源权限新鲜性；合法 Busy 恢复、不复用旧资格、不吞终态错误 | 专项及实际运行通过，独立提交 |
| R5 | 8 | 剩余后台任务/缩略图/Scene 等待和同窗口同步预算；完整 Editor 门 | 原32全部通过，完整门另发现1项UI回显Busy，交R6 |
| R6 | 0（新增1） | UI已完成读取在最终游标资格化时遇到恢复IO Busy | 11项专项、wasm及实际新包通过，独立提交；调用方另见R7 |
| R7 | 0（原R5的1项再次失败） | 冷Scene导航的Blueprint读取与末次资格化；最终完整门 | 专项、实际新包、wasm及完整Editor门通过，独立提交 |

每阶段独立测试、实际运行验证、文档与提交。新增失败按当前证据处理，不要求最终数量机械
等于历史 32。构建使用锁定工具链/依赖；本机生成物全部在上述 Codex 目录，源码保持仓库位置。

## R1：Native 测试构建前提

原 test binary 的依赖记录显示 `CELL_FUNCTION_HELPER_SHA256` 未赋值。当前产品只认可构建期
固定摘要及相对可执行文件的固定 helper 布局；运行时设环境变量不能补回此见证。正式路径见
[Native helper](../../app/cell_editor/docs/native-function-helper.md)。先修测试入口，再用同组原测试
验证，不更改产品的 fail-closed 规则。

R1 结果：当前未固定 helper 的真实捕获测试重现 `helper_manifest` / exit101；新入口原组
27 passed / 0 failed，包含原 4 项执行/捕获与 6 项后台完成失败。没有修改生产 Rust/helper
策略。已固定测试二进制的 missing-helper 专用负例 1/0；Player hosts 固定策略的 missing/
modified/unpinned 负例 1/0。最初缺少 hosts feature 的筛选为0项，原日志保留，不算通过。
入口编排10项单测在Python3.14和系统3.9.6通过；最终入口又由系统Python真实构建/运行原
捕获测试1/0。默认单线程的功能组耗时31.72秒，不据此宣布其它22个历史失败已解决。

本轮测试二进制 SHA `67003d24ef68d66e7559dd79bd37624c0c66676b553a0062d95fa16ac70f58ee`，
helper `9ee7b4413e32fd3c672ee7a4f0efb29104bcf03c17067a9b68f3d9b2ed79412b`。运行时清空
编译pin环境，实际VM/helper成功；日志/manifest在 `r32/r1/pinned-01/` 和
`final-system-python/`。入口HEAD/status仅为来源记录，不冒充完整源码快照。

实际产品对照 `r32/r1/native-product/` 明确复用A5已签安装artifact，不声称本轮重新编译
产品。正常包真实`C6_GUEST_OK`双channel/healthy，缺helper独立副本仍真实
Host/Unavailable/helper_manifest，diagnostics_total1，即使Run completed/fault null也检查失败。
两个原Popen58435/58500均wait0，Stop/revoke、原作者/非租约文件字节与Saved冷语义保持，
原包和策略SHA不变；2552份Rust/Cargo/toolchain输入前后无漂移，4个签名检查通过。
本阶段没有GUI/视觉/声音行为修改，不将无窗口对照称为窗口视觉验收。

## R2：会话激活与路径错误

基线 `b3a49509`；新固定 helper 的不可变测试二进制先重现14项中8个失败，locator原测试
也重现InvalidLocator与旧InvalidRequest预期冲突。没有将恢复epoch读取从生产路径删除。

故障夹具新增activation专用hold/release，恢复的raw cursor读取不再消耗要注入正式能力判定
的Busy。仅cfg(test)在实际inspect调用点计量probe_attempts；原raw读取只诊断，原有限
metadata/Scene Busy计数仍保留。初始+3次严格=4；ensure不刷新耗尽预算，显式retry与新binding
重新从1开始。automation等待原Session/首次能力探针/原lifecycle Busy后释放同故障门，仍只
消费原Open。拒绝权限/recovery/faulted/unsupported和零正文/codec/blob/Command不变量保留。

locator测试改为共享生命周期已经采用的确切InvalidLocator，并增加零目标创建、无Session、
generation不变和忙门释放断言。生产行为未改；不能说这是一次生产Busy恢复逻辑重写。

验证在 `r32/r2/`：Busy族14/0、locator1/0、原能力判定4/0、生产作者能力族8/0、恢复Host
19/0，wasm32检查通过。第一次用文件名而非真实module名过滤恢复测试得到0项，原日志保留；
随后正确session_recovery_host::tests的19项才计通过。

实际产品对照复用原签dc1c/9ee安装及解包SDK，Native新会话metadata/query→完整review→唯一
Print属性事务(cursor0→1，未保存PR2)→明确Save完整PR3→原59373wait0；再以新59422
重开同Project/PR3/完整Saved graph同值、两轮Saved冷读同值、wait0。正式local create的.zip
输入得到InvalidLocator/exit2及原command ID，零目标文件/零端点/无新Session。未注入或
宣称观察了生产Busy，故障顺序由上述真实Port自动回归分开证明。源码/产物身份与三流见
`r2/native-product/`，不称窗口视觉或声音验收。

## R3：Saved 发布来源 Port

基线 `07fd7956`。原不可变测试二进制重现发布族11通过/2失败/4忽略，两失败都是测试Port
落入capture_resource_package_source默认Unsupported。只为run_release_tests::Port增加原
capture/verify两个方法，委托同一真实authority与同一principal；没有伪造SourceHead、返回空
成功、修改生产出版校验或物化author正文。

正确pin的新发布族13通过/0失败/4忽略，包含精确Saved资源、缺main/旧PR/取消、编译冻结字节
篡改以及Saved读取中实际接受metadata导致的来源失效。原author_reads/commands零计数断言
继续通过。4个要求真实typed包环境的ignored未自动运行，不能记作通过。

实际产品 `r32/r3/native-product/`：CurrentSaved原PR2包、已接受但未保存Print修改后的
Checked validate/publish_saved包、另一CurrentSaved包，三者完整bytes/hash相等且Source/
content ID仍PR2。发布不save/undo/discard，前后完整author/context/status/项目非租约文件
不变；Saved冷读完整旧图保持。独立既有C5a Cell artifact明确记录来源，真实--verify和
headless ticks2均成功，输出旧C6_LOGIC_STARTED而无未保存marker；没有扫描包文本冒充
正式解码。随后才明确Save一次到PR3/close，并新Host重开已接受文本，原Popen返回0。
本阶段复用产品artifact、无生产代码改动；不称新窗口、像素或音频验收。原包、源输入SHA
与完整三流、delivery、publication纯度证明均在上述目录。

## R4：权限新鲜性与合法 Busy

基线 `dd903ecf`。正确pin后的旧不可变binary，三项历史失败本次exact串行均通过，不能
将它们重写为当前已确定的三个生产缺陷。材料fixture已有明确注释：第一次getter成功后，
后台Core读取可短暂占锁，消费者立即第二次getter必须Some的假定存在竞争窗口。

最小修改仅材料测试：使用原2秒有界wait_parameter_permission取得真实新proof，且把原Arc
一直保留到全部closing-cursor Busy、authorization Busy、identity Busy及实际view撤权负例
完成后。旧view仍在也必须返回None；未缓存旧permission、未改生产getter或增加等待预算。

单线程材料族18/0；两线程材料族18/0和UI actual resource族4/0（包含原两qualification项）
均通过。原UI资格化夹具没有为数量而修改；当前正确构建/受控调度的结果与旧完整门分别保留。
实际产品验证与对应范围见 `r32/r4/native-product/`；材料故障门和UI资格化的真实Port测试不
冒充生产中实际注入Busy或撤权，也不把Native源码夹具称为视觉验收。

实际R4新UI会话唯一apply的DocRev7→8/cursor1。旧context+旧DocRev和已接受context+旧
DocRev两臂分别得到Conflict4，后者为原failed receipt.error，完整消费后释放；全query/status/
文件均无新事务。fresh plan/cancel仍无历史变化，单独Save PR3、原60533wait0、新60737
重开完整UI同义/PR3/wait0。独立Saved只读query/schema在明确2MiB预算下返回read_only、
空写operations/affordances；真正CLI project作者入口Unsupported5、无operation/新端点，
尝试前后文件逐字节相等。首次64KiB预算不足与QA误读failed receipt形状的原件保留，
未重放作者修改或stale请求。351份证据有SHA索引，2552输入前后零漂移/原包与SDK字节不变。

## R5：后台等待器与完整门

基线 `5e331162`。旧固定helper的不可变binary中，剩余8项本轮exact单线程均通过：HDR全case
65.18秒（不是单次drain耗时）、Scene gesture 3.03秒、五项UI/冷Scene以及sync用例3.02秒。
原完整门与本轮隔离结果分列，不将它们宣称为新复现的8个生产缺陷。

只改测试等待器：Blueprint/Scene/HDR drain的未满足循环末尾使用1ms backoff，让原worker
继续进展；保留原完整Frame、自动保存政策、错误/dirty/身份/geometry断言。Scene仅在已经
fully published、无作者/Session/recovery工作、唯一债务是尚未资格化的thumbnail metadata时
调用正式cache lookup入口（不生成GPU资源），随后重读原background gate。真实source/thumbnail
IO、其它Controller债务仍阻塞；新增负向边界锁定该分类，不用函数bool冒充完成。

原Blueprint/HDR drain10秒、Scene30秒均未扩大；sync两次advance之间不插等待，仍严格原
2ms、8192、同epoch不续期与唯一输出7。实际HDR小块的Core测试与CLI facade可用范围、真实
窗口/项目操作分开记录，不通过新增旁路接口拼装产品验证。

实际产品 `r32/r5/native-product/proof-final.json`：复用原签App/CLI/SDK，新GUI实例61358
通过正式入口唯一修改UI文本、明确Save至完整PR3/cursor1；已有Bridge的ActivateDocument/Fit
成功且不改作者内容。正常AppleEvent退出、原Popen wait0，Saved冷读完整作者语义同值。
CLI闭集不提供View，原Unsupported5保留；只用已有Bridge执行View，没有增加作者写入口。
正式import3d只接受glTF/GLB，49B合法HDR输入实际得到InvalidRequest2，零准备/作者变更；
没有将这个格式拒绝称为实际HDR导入，HDR小块/1024以上读取由原Core回归单独证明。

窗口截图未通过：原CGWindow1998截图返回1/无图，系统只读会话明确
CGSSessionScreenIsLocked=true，没有绕锁或伪造视觉通过。301份证据有SHA索引；2552份
Rust/Cargo/toolchain输入零漂移，原签App/CLI/helper/SDK/Bridge字节保持，四项严格签名检查
通过。退出后旧实例不可达，但端点json/sock仍在，未声称删除或重建产品artifact。

用户随后要求解锁后补做画面检查，追加只读补证于`r32/r5/visual-supplement/`，不覆盖旧
301份原件。原App同0c90、新Popen64510以只读方式重开Saved PR3，仅View Activate/Fit和
完整query；作者/Saved语义保持，正常退出原wait0。原PID窗口2065截图实际成功，主代理已
独立查看：Controls.eui、root/button/label层级、只读属性和Revision3已保存可见；画布顶部
夹具有裁切，不能据此声称R5 SAVED UI文本完整可读。67份追加证据与旧索引分别保存。

首次完整门 `r32/r5/full-serial/`：1520通过/1失败/42忽略，1310.40秒，原32名称逐一
核对全部通过，新thumbnail边界用例也实际执行。额外失败为
`ui::ui_behavior_tests::contract_tests::t07_getter_then_actual_vm_fault_keeps_output_and_cleans_temporary_host`，
在共享Blueprint等待器消费异步结果时遇到edit cursor Busy，但作者pending已清、恢复IO仍在途。
相同不可变binary的exact重跑再次失败（5.53秒），证据在`late-busy-before/`。没有把它
归入历史32、忽略或宣布完整门通过；其来源与有界资格化交R6处理。

同一测试binary和固定helper的受控双线程复跑33通过/0失败/0忽略（69.55秒）：原32全部
通过，另含新增thumbnail边界用例，完整精确名称/argv/摘要在`original-32-threads-2/`。
这个专项结果不能替代上述仍失败的完整门。R5按原问题类别完成后独立提交，R6继续收口。

## R6：完整门新增UI回显Busy

保留R5完整失败门和exact重现，先锁定返回Busy的原结果来源。不得把所有后台Busy笼统视作
成功，不重放作者Command，不用放大超时或重读全文来掩盖末次身份资格化的竞争。

确定性Port先真实读取/解码UI并保存，随后仅令原Loaded的末次author_cursor返回一次Busy。
旧实现0通过/1失败（0.62秒）：pending已清、候选丢失且返回错误；原件在
`r32/r6/red-qualification/`。加测试诊断后的旧生产binary，T07四次新fixture都通过且无
UI错误stage tag（`red-t07/`）；不能把这个结果宣称为已抓到原T07失败的确切事件标签，
也不抹去R5两次失败。确定性UI缺陷与调度敏感的完整门输入分开保存。

生产修复仅`project_controller/ui_author.rs`：保留原Session、binding、UiRequestKey和
同一Arc候选，沿原start_ui_refresh完成有界只读资格化。最多8次实际proof，包含首次；
真实原task、来源IO、Save与退避未就绪不扣次数。每次核Published身份、实际资产view授权、
原author cursor；非Busy终态不回退、不安装旧候选，来源/key变化退休原请求。成功仍沿原
选择与保存交接尾部；终态只退休同key/source/binding的publication_read，原Save事实与
作者历史不变。详见[UI读取租约](../../app/cell_editor/docs/ui-read-leases.md)。

首轮专项7通过/1失败的原件保留在`green-qualification/`：退休测试把Recovery/activation
合法raw cursor读取计入资格化次数。后续在实际proof调用点做仅cfg(test)的窄stage计量，
不减固定常数、不修改生产门。独立审阅补充真实authorize_asset_views与保存终态清理；
`qualified-02/`正式固定helper门11通过/0失败/0忽略（6.69秒），涵盖同Arc恢复、真实
Native pending task、8次耗尽不续期、fresh授权Busy/Denied/Unsupported、来源和游标/PR冲突、
保存交接与零正文重读/Command/Save。专项通过不替代实际新包及完整Editor门。

受影响调用方同一binary双线程复测71通过/1失败/1忽略（90.74秒，`ui-callers/`），UI行为
与资格化相关组通过；冷Scene导航再次在Blueprint末次资格化失败，保留完整错误和
source_probe_pending/Recovery观察，交R7继续处理。该组不是全绿，不能重写成72通过。
默认feature的wasm32 lib检查通过（9.15秒），现有warning未顺带修订。

实际重新构建/签名新App，Main `f8e47242…5734`（不是旧0c90），helper签后固定d6ed、
bundle `dev.cell.editor.r32.r6.qa`；2553份Rust/Cargo/toolchain输入构建及QA窗口内均零漂移。
`r32/r6/native-product/`原first Popen65017确认三次唯一UI文本Command，cursor/undo每次
仅增1，Logic/Layout正式View metadata与完整作者内容逐轮核实，明确Save至完整PR3；
正常退出wait0并完整Saved冷读同义。新66430重开，零作者Command/Save，同Saved内容、
再次View检查及原wait0。793份证据经主代理逐SHA复核，新App/helper与原CLI安装树保持，
严格签名通过。精确末次Busy未在真实产品注入，确定性Port证明单列。

视觉原件分臂：first窗口2102两张旧图仍Logic/未保存，正式状态已Layout/published；仅正常
OS activate后，同窗口新图显示Layout和自动化保存，完整作者/status未变，无重复Command/
Save。主代理已查看上述新图及reopen窗口2171，Layout层级可见，夹具顶部裁切，不能称
修改文字完整像素可读。Host源码已有view_changed→request_redraw链；原事件日志不足，
不把旧图原因写成已证Occluded/失焦或R7缺陷。前台PID辅助探针因QA缺少ctypes失败也保留。

## R7：Blueprint末次资格化与最终门

原32中的冷Scene导航在R5完整门及双线程33项专项都通过，但R6受影响调用方双线程再次
失败。当前错误保留于`r32/r6/ui-callers/stderr.log`，pending已清且source_probe_pending
存在，不能用仅扩大测试Busy容忍或删除该测试处理。先只读锁定Blueprint的原读取/末次
proof与初始加3次frontier，R6运行验收期间保持源码冻结。

R6提交后，定向回归仅让已解码Blueprint候选的Loaded closing author_cursor Busy一次，
正式固定helper门`r32/r7/red-closing/`为0通过/1失败（1.03秒）：trace明确ClosingCursor
Busy后转defer_full_read并丢弃候选。原coldScene在同一旧生产binary本次exact通过
（10.24秒，`cold-before/`），只见原预期Unsupported，无实际Busy stage；不能把它写成
已锁定原失败发生于closing，而非worker捕获游标。两类证据分别保留。

已有可选Scene Animator正式导出器补充一个正式Prefab创建与Scene Logic回到原资源的
操作，receipt记录Scene/Model/Prefab身份。仍只有显式`CELL_SCENE_ANIMATOR_QA_EXPORT`
才导出，先真实Command/import/Save、排空恢复并等待原writer退休，再复制原Saved字节；
不新增作品写入口、测试skip或手工序列化数据。实际导出与新应用三类导航结果见下文。

另一个确定性red在`red-worker/`：未知cursor失败后None→Some被误当新epoch，每轮
retries重置为0，第5次实际worker读取仍继续（0通过/1失败，1.39秒）。修正保留实时
author_cursor查询，同binding仅两个已知完整cursor不同才证明变化，未知值不续期；新
binding/key/显式刷新仍有各自frontier。未增加重试次数或内层预算。

最终候选保留同Arc、原key/cursor/Session/binding/view generation，仅延后closing，
每次重验实际资产授权与原作者映像元数据，成功沿原安装尾部。未解码reader失败与候选
资格化共用原初始+3预算，真实IO等待不扣，第4次reader已解码但尚未closing时可完成
本次第4次proof。规则已同步[Blueprint读取租约](../../app/cell_editor/docs/blueprint-read-leases.md)。

`green-leases/`首轮21通过/1失败保留：新保存用例没检查原publication任务完成就在
注入前断言dirty。仅该用例加原10秒严格等待、消费原Save结果，不重发保存或修改dirty。
`green-leases-02/`正式固定helper门22通过/0失败/0忽略（21.04秒），涵盖原读取族及
新增保候选、共享预算、实际恢复IO、授权终态、退休身份、Save与未知游标不续期。

受影响调用方组合首轮69通过/3失败/1忽略（113.80秒，`r7/ui-callers/`），原coldScene及
T07已通过；三失败都在同一个`ui_scalar_projection_setup`准备等待器，尚未安装观察Port或
进入目标故障。原等待器仅poll Controller却等待全部background，CPU/EUI fixture没有
DeviceResources，无法消费受GPU Host门限制的thumbnail metadata。旧错误未带分类，不
反推三次超时已逐一锁定为thumbnail。仅修测试准备：完整Frame、独立root/author/publication/
recovery门和真正fully published，唯一thumbnail metadata债务才cache lookup并重采；真实
I/O继续阻塞，仅已资格化可选呈现需求可退出，原10秒未增。四项原后续断言分别单线程
4/0（8.63秒，`fixture-drain/`）及双线程4/0（6.27秒）通过，未改生产或放松故障断言。

正式三类项目导出1通过/0失败（10.99秒），完整原Saved 68文件经SHA复核；wasm32 lib
检查通过（11.32秒）。新签App Main `6b2bcd83…3134`、固定helper d6ed，默认read-only
Startup。实际`native-product/`两个新Popen77797/78311顺序执行Scene Layout→Model→
Scene Logic→Prefab→Scene Logic，三资产完整分页作者/授权Catalog/status前后同义，零
Command/Save/Run；原68文件及副本原68文件不变，两个原wait0，退出后完整Saved冷读
及跨Host typed节点语义等值。1274份证据经主代理逐SHA复核，App/CLI/SDK身份及严格签名
保持；2553源码输入为官方构建前与QA结束比较零漂移，未冒称独立QA启动前快照。

Model正式文档query实际Supported且完整；其资源预览不注册author active_view，因此
metadata为null。首轮针对作者view的60次等待断言作为QA假设失败保留，同Host继续且不
重发Model导航；第二轮按实际资源边界完成。主代理独立查看Scene Logic两张图和原单次
Model步骤图：真实9节点/10线（视口只含局部），Model有PBR网格、6材质、1动画静态预览；
未请求播放、未声明Prefab独立像素通过，也未在公开产品强注末次Busy。当前GUI均已退出。

## 最终门

最终完整门于2026-10-21通过：**1544通过/0失败/42忽略/0 filtered out**，1486.71秒。
使用正式`run_editor_native_tests.py`、默认feature加`headless-runtime`、Native
`aarch64-apple-darwin`、单测试线程，未通过筛选或新增ignore排除失败。42项ignored与原门
数量保持，不计通过。本次不扩大为全workspace/all-features或浏览器运行验收。

原1488通过/32失败/42忽略的32个完整名称已逐项核对，全部实际执行通过；本轮新增24项
回归也在完整门执行。逐项对照保存在
`/Volumes/App/codex/Cell-editor-regression/r32/final-32-results.json`，正式命令、构建/运行
回执、复制后二进制与helper摘要、stdout/stderr文本日志均在`r32/r7/full-serial/manifest.json`
及同目录logs。该manifest的HEAD/status为来源记录，不宣称完整源码快照；本轮独立保存的
构建输入及实际App证据另列。原失败门、错误假设和修正前red均保留，不回填历史结果。

每阶段专项、实际运行、文档均先完成再独立提交；最终R7等待此完整门通过后提交。Native
真实进程、Saved完整冷读与Model/Scene Logic像素证明分开记录。Web仅完成wasm编译；
42项特殊环境/GPU回归未在本门自动启用，UI夹具文字裁切和Prefab无独立像素等限制仍保留。
