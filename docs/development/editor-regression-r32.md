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
| R5 | 8 | 剩余后台任务/缩略图/Scene 等待和同窗口同步预算；最后完整 Editor 门 | 待实施 |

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

## 最终门

完成各阶段后，通过正确固定 helper 的同一正式入口运行完整 `cell_editor` lib（包含可选
Headless Runtime），保留原测试线程设置与本轮受控设置、原始三流、二进制/源码身份、总结果
与 ignored 数。普通成功、负例、GUI/Headless、Saved 冷读及视觉范围分别记录。
