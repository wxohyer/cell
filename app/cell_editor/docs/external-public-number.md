# 公开 Number 外部 Host Task（M6C3c）

> 历史设计。该独立业务 Task 已退役，文中的 Web 脚本、探针与部署步骤已失效。当前可用接口见 [WASM 函数包](../../../blueprint_function_wasm/README.md)。

本切片将 [B2c 真实公开 Number](ui-public-property-library.md) 端点接到显式外部 profile
`cell.host.public_number.task.v1`。Child/Worker只发送一次 read 或 write Number intent；
不接收 Runtime handle、ImportId、目标地址、代码来源或授权声明。唯一 metadata/raw/SDK
握手见[公开 Number Task 合同](../../../blueprint_function/docs-public-number-host-task.md)，
平台 transport 由 [WASM 模块](../../../blueprint_function_wasm/README.md)负责。

App 沿正式已安装包、精确 module/entry/release/source、当前 execution grant 启动。
具体 public read/write 权限仍由原 Run-local `ObjectLibraryAccess` 单独控制和撤销；capability
恰为 read 或 write 决定操作，不因 Task 标记就推断是写入，也不把 token 当作授权。
原 UI 公开接口 import/QualifiedInterface/ExportId、definition source、binding owner、
实际目标实例及冻结版本均留在原 Runtime opaque Task permit 中。

主线程帧 safe point 从已挂起的原 LibraryCall 取得该许可；read 在当前授权下只读原
公开行为变量一次，返回有限 Number，不读 Widget 属性。write 只向原 target FIFO 提交
一次，执行前由原 B2c 路径再次校验 current grant，实际 typed ACK 被取出后才回复同一个
child 请求。SDK原 Task 恢复并输出 Ready 后仍走原 completion FIFO，Child 自报成功不能
替代 SDK factory/ACK，也不能覆盖父侧保留的 typed system failure。Host callback 不重入
RunSession，没有第二套目标解析或作者状态。

每次只有一个未完成 intent，seq 恰1；父 token32+request24、token32+reply16共104字节，
驻留在原 scalar staging slot。Native仍是同一个 App-wide Supervisor，原admission/deadline/
fuel不续，执行信用持有到实际reap，输出信用持有到 Runtime接纳或取消。Web以同 Worker
实例 message yield/resume，运行页发布 `number-task.js`，没有 SAB/新部署条件。

Paused 保留请求和许可，Resume才继续裁决；Stop/Owner退役/取消清理原Setter FIFO和原
helper/Worker。排队 setter 执行前撤销 write 权限保持零写入；已经成功的写入不会被之后
失败补偿或重放。父系统状态1..6有确定类型，不转成 Business；包执行授权和业务 grant
任一失效都会拒绝当前调用。来源/权限在 ACK 和最终候选之间也再次检查。

## 中心门和实际 QA

本轮Main在已正式提交的C3b上接入最终C3c源码，保留完整来源、SDK错误映射、回收账本及
最新Web Host factory修补。冻结候选的Native/Web首轮和冷开已有原源实证；Native生产源及
cfgtest模块正文经完整闭包和机械声明顺序核验，可按原组件身份继承。原Core11/Compiler14、
Number两项PASS所在的r06 2/1组、r07 queued1各保留原source/退出码，不合成新Main App19。
候选精确结果和原失败轮次封存在外部 `parallel/c3c-closeout-prep-r02`。

Main本轮在C3b提交2911e6e4+67 staged、9450冻结源c9f62de0…上实际通过Node80，
新Rust shared validator及bindgen、原HostQA真实SDK guest+Main生产AppJS/runner/worker链2项，
真正Main Web r2构建exit0/source_equal。Node只适配Worker transport，不代替正式Editor窗口。
原Host99a35/module d2b和原Number3a4f…模块来源分别核对，算法/请求计数/oracle不改。
旧候选Web没有后补Host factory修补，不能替代本阶段r2；Root现已对51064真正产品完成first/cold及首次write撤权拒绝，窗口事实与限制分列如下。实际门和原log见
[本版证据](https://github.com/wxohyer/cell/blob/41343e6c11923e351eaba16f63021bcdcfe09c79/docs/evidence/blueprint-external-public-number-c3c-2026-10-17/README.md)。

Native保留原source与测试scope：40本地包完整dev/build输入，父/子模块正文、macro作用域、
manifest/lock/toolchain/cfg/helper均受保护；仅两条cfgtest模块声明排序机械正规化、两份不参与
编译的新专题文档单列，实际2870输入同hash02f3b8ff…；不称全Main源码相同或新App编译/运行。
原Native/Bridge10文件SHA/size及4strict签名实际复核，原signed1bba helper受控deploy/pin不重签，
不能借fa5或88替代。包、SDK模块和oracle保留原封包身份；默认ignored不会变成通过。

`CELL_PUBLIC_NUMBER_HOST_QA_PACKAGE` 指向正式封包的同一原 SDK guest。实际App门为：

```sh
CELL_PUBLIC_NUMBER_HOST_QA_PACKAGE=/Volumes/App/codex/cell/blueprint-function-library/m6/c3c/public-number.cellfn \
cargo test --locked --offline -p cell_editor --features memory-first-authoring --lib \
  ui::library_external_number_tests::external_public_number_real_app_targets_fifo_and_author_authority \
  -- --ignored --exact --nocapture --test-threads=1
```

它正式创建根/子UI、子公开变量/Property、真实Resource绑定和接口import；主UI Button
创建并挂载两份同源child，外部write(A,42.5)→外部read(A)→Print→外部read(B)→Print，
期望42.5、0；只读Property另跑read-only两目标0、0。正式Save、真实来源proof核对后才授予
执行，断言作者bytes/revision/dirty/cursor/history均不变化。

`external_public_number_queued_set_rechecks_write_revoke_before_effect` 使用真实原caller和
original FIFO，在原外部setter已经入队而未执行时撤销write权限，验证typed Permission和
两个实际目标变量仍为0；`export_saved_external_public_number_qa_project_from_formal_commands`
另支持 `CELL_PUBLIC_NUMBER_HOST_QA_EXPORT` 导出正式保存项目/完整原文件sha256回执，
不覆写既有QA，也不生成作者JSON。包执行grant不持久化，Native/Web冷重开须通过正式包
执行授权再Run。Bridge沿原 `run.public_number.revoke` 的Run+generation+read/write入口。

本版保留同源包/两个目标、撤权、取消、暂停恢复、Stop和保存冷重开的验收边界。
候选Native/Web正向和冷开证据不扩写为Web机器作者/历史精确查询；原服务断连冷轮和Native
Audio Xrun日志保留。真正Main r2及当前source-input已收齐本轮实际证据，待Root最终review/stage/commit。

## 候选实际运行与证据范围

原候选Native首轮r02 PID96889和正常Quit后新PID3442/instance冷开均complete。
正式公开接口返回同Run两个独立Owner/Instance：A42.5、B0，完整definition/endpoint source
及QualifiedInterface签名保持。Root同Run实际Console42.5/0单独保存，不冒称Bridge机器Console。
首轮22、冷开18次完整Query，root/child各自精确等于作者基线且next_cursor=null；原QA/副本
33文件不变，Stop/validated空Save/history/cursor分别保持。跨session UUID不同不作相等结论。
UI Run在Stop前仍running而任务/事件/等待已归零，不称全局自然终止。

原native-r01 ready/transport轮未接受；16KiB聚合省略与occupied region.available=false的
验收脚本守卫修正保留原红/补丁，不外推生产来源丢失。被省略聚合没有机器全文，核正式省略
标记、完整分解投影及独立33文件hash。原Web服务断连cold未接受，新cold另Run成功；
原记录不覆盖。原candidate runtime和当前properMainr2来源分列，Web完整Query/history/cursor
没有机器证据时不借Native补写。Native同Run Audio Xrun INFO另保留，不称全日志干净/音频通过。


## 真正Main r2实际窗口

原product receipt ef69e0bf…与13资源HTTP精确绑定当前51064/Main产品，不借同origin旧候选。
首轮可见Run suffix428dfdd79821、冷开b48fe3a9d464，各在授权重置后重新明确授确切e4e594…包，
各一次RootActivate后Console42.5/0、三个按钮；Stop/Save已做，冷footer no changes to save。
这是Root实际UI/Console，Web机器A/B值及完整Domain Query/history/cursor未取得。

第三新Run32b2002d5567在首次输入前由GUI撤write，随后唯一一次RootActivate得到
`cell.builtin.ui_public_property_revoked: the exact object function capability was revoked for this Run`。
原拒绝图与StopSaved图保留，footer无更改。该门只证明本Run首次写路径被拒，不能推断guest
已经执行、对写值做回滚、读取撤权或中途竞态；原App queued-set撤权自动门按其实际scope另列。
原runtime12图路径中StopSave/未授权图有两组samebytes别名，精选8张唯一必要图并公开映射，
不将别名或无Run未授权ERR当独立Run失败。上述窗口不扩写暂停/恢复或其它未测专项。
