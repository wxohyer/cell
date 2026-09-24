# 单次蓝图修改事务实测 — 2026-09-17

## 基线、方法与范围

产品代码基线为 `a82c95a68c2c53afe1e028721cb2dcbe240a6f5a`（fix/scene-loading-inspector-stability）。
仅在独立 perf/transaction-stage-profile 分支加入测量工具和本报告；不改变 main 或原测试分支。

后端成功运行 GitHub Actions 35187180194，实验提交 c02674ee80409aed0aa20f8598f97f0349905b11。
同一台 Ubuntu x86_64 虚拟机、2 vCPU、AMD EPYC 7763、ext4、Rust 1.90.0，对比仓库原有 Debug 与 Release 配置。
真实 DesktopProjectSession.prepare_command/apply_prepared 路径；保留权限、版本、Undo、外改、文件写入和 fsync。
后端夹具仅注册 Blueprint 适配器，以正式 fragment_paste 构建图，每次改为不同有效值，连线和断线也经正式语义命令。

属性每组预热3次，统计18次关闭阶段记录的样本；连线/断线各预热3次、统计15次。
另取每组3次属性、2次连接操作开启细分记录；不混入分布，避免嵌套计时记录成本干扰。
关闭记录时仍有轻量埋点检测分支。P95为小样本线性插值诊断值，不代表长期SLO。

事务时间=同一次prepare+apply的墙钟时间，先按次相加再求分位数。
回读总耗时=事务+作者读取校验+展示用解码+Explorer/History查询；不包含控件布局、GPU、显示器上屏或完整GUI帧。
100节点算术链使用Float+Add，具有更多引脚，并非仅改变边数的严格A/B。
1/100/1000节点无连接图的作者正文分别为364/27795/277640字节。

## 事务耗时

单位毫秒。P50为中位数。每列独立统计，不应把各阶段中位数直接相加。

|场景|样本/构建|Debug事务P50|Release事务P50|Release事务P95|Release回读总耗时P50|
|---|---:|---:|---:|---:|---:|
|1节点改值|18|12.190|7.802|8.368|7.912|
|100节点改值|18|56.187|14.747|15.197|15.155|
|100节点新增连线|15|55.995|14.342|14.712|14.782|
|100节点断开连线|15|56.222|14.481|14.909|14.880|
|100节点/99边算术链改值|18|94.080|19.732|20.626|20.418|
|1000节点改值|18|457.503|74.001|75.178|76.976|

Release改值分阶段中位数：

|节点数|Prepare|Apply|作者读取校验|展示解码|Explorer/History查询|
|---|---:|---:|---:|---:|---:|
|1|0.615|7.233|0.074|0.004|0.032|
|100|6.485|8.197|0.232|0.142|0.024|
|1000|57.722|15.992|1.566|1.379|0.027|

## 前台派发与确认不同

独立Controller运行35186669043，实验提交a5dbe27c79a8610bd946d9ffff930b5610d8bc19，使用现有真实应用测试夹具，Debug，18个计时样本。
提交函数P50=0.045406ms、P95=0.061889ms；提交至Controller安装权威快照P50=13.468580ms、P95=14.248697ms。
不同runner与夹具，不能和上表相减推断UI额外开销。未测真实窗口或1000节点完整GUI帧。
此前的待确认显示解决视觉交接，不代表事务已经亚毫秒；提交期间的只读仍影响连续编辑。

## 1000节点Release细分

下列为3个开启记录样本的均值，含子调用时间；嵌套行不能累加。完整日志另有exclusive时间。

|阶段|每次调用数|累计平均ms|
|---|---:|---:|
|port.prepare_command|1|61.047070|
|port.apply_prepared|1|17.089351|
|adapter.apply_action|1|56.629313|
|adapter.apply_semantic_request（实际修改）|1|0.002294|
|adapter.snapshot|2|12.812710|
|adapter.diff_forward|1|9.167788|
|adapter.diff_reverse|1|9.038597|
|adapter.decode|4|6.151766|
|state.serialize|2|3.878138|
|history.clone|1|3.904316|
|storage.write_atomic|9|6.329150|
|storage.fsync_file|9|3.581671|
|storage.fsync_parent|9|1.822389|
|storage.flush|4|0.420766|
|external.scan|2|0.324293|

适配器apply_action占相同细分样本prepare时间约92.8%。真正修改约2.294微秒，周围全量工作却是几十毫秒。

## 根因与优先级

### 1. 局部修改反复构造全图语义并求全图Diff

blueprint_editor/src/semantics.rs的target_exists与target_affordances各调用all_nodes；
blueprint_editor/src/project_adapter.rs的apply_action再构造before/after完整语义快照，并计算正向和反向完整Diff。
一次有效操作至少构造四遍全图语义数据，包含无关节点、引脚、属性、关系、操作描述。
两份快照12.813ms、两次Diff18.206ms均属于56.629ms适配器总成本。
port_snapshot还会按引脚遍历连接和查找对端节点。

应优先直接按稳定ID定位和校验目标，复用schema/registry，由局部命令同时生成精确正向及逆向变更。
先覆盖非结构性单值修改；参数数量和拓扑改变保留完整正确路径，不能漏掉受影响引脚与关系，也不能使用分页快照计算不完整Diff。

### 2. 整份项目状态序列化与深拷贝

project/src/history.rs的prepare_command和apply_prepared各序列化self.state计算指纹，包含工作副本文字节；两次合计3.878ms。
commit_change_set克隆state和history，history克隆3.904ms；ProjectChangeSet::from_states比较完整前后状态。
应使用ProjectSession内不可变快照/COW、可信指纹缓存和定点变更集，保留原版本/权限/内容身份检查。

### 3. 小图主要是多文件持久化固定成本

细分记录每次9次原子写、9次文件fsync、9次父目录fsync、4次mount flush，以及3次journal更新。
1节点Release细分均值：write_atomic共6.004ms，内含文件fsync3.216ms、父目录fsync1.882ms；另有mount flush0.402ms。
storage/src/desktop.rs::write_atomic包含临时文件、同步、rename、目录同步；staging和publication负责CAS、session、Head、journal/归档。

应评估保持安全语义的事务级批量发布、去除无关metadata更新和重复读取；进一步分层需明确内存已应用/日志已耐久/完整检查点，设计关闭、失败、恢复和Undo边界，不能只关闭fsync或提前宣称Applied。

### 4. 同一作者图四次解码

分别位于修改前、修改后校验、回读校验、展示解码。1000节点Release累计6.152ms，部分已包含在适配器成本中。
应交付版本严格匹配且已验证的类型化作者投影，复用Project/领域层缓存，不在GUI建立第二份可写权威。

### 5. 外改检查仍有目录规模成本

之前缓存减少未变文件内容读取，但prepare/apply仍各遍历目录并检查元数据。本轮小工程两次扫描约0.3ms，不是主项。
大量资源和Windows保守Hash回退需要单独测量，不能从零内容读取推断零扫描成本。

## 结论和限制

要求CPU编辑热路径低于1ms是合理的优化目标；当前仅前台发单已达此量级，完整事务远未达到。
实际数值修改已在微秒级，主要问题是一个字段触发全图、全状态、多文件发布。
下一步应优先消除全量语义构造/Diff、整状态序列化、深拷贝与重复解码，再处理剩余耐久化固定成本，而不是继续叠加视觉反馈补丁。

未测macOS/Windows/Web实际窗口、大量资源、多文档及长Undo历史。
探索性的2000个未登记Content文件夹具被正常外改检查拒绝，已排除，不计为性能样本。
较早另一台EPYC9V45的Debug测量绝对值较低；本表只使用最终同一主机的Debug/Release，不混合硬件做比较。

复现入口为实验分支两份transaction-profile工作流和.github/transaction-profile.py；workflow在隔离工作树生成并修正夹具，不把埋点发布到测试/main分支。
原始证据为backend-debug.log、backend-release.log、controller.log、环境记录，以及由其解析的trials/summary/nested-spans/stage-summary JSON。
