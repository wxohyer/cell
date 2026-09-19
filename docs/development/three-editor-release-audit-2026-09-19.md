# 三编辑器事务审查：Release 实测（2026-09-19）

产品代码基线 a82c95a68c2c53afe1e028721cb2dcbe240a6f5a。实验分支 perf/three-editor-transaction-audit，实验提交 942ae64112adffda68365b6e25a477df1c7a0287，GitHub Actions run 35415044955。本轮仅审查和测量，不修改 main 或原测试分支的产品代码。

## 方法

同一台 Ubuntu x86_64、AMD EPYC 7763、2 vCPU、ext4、Rust 1.90.0，仓库原有 Release 配置。真实 DesktopProjectSession prepare_command/apply_prepared 和文件存储，保留权限、版本、关系校验、Undo、外改检查与 fsync。每组2次预热、12个正式分布样本；另2个详细计时样本不计入分布。P95为小样本线性插值诊断值。

蓝图为N个Float加固定BeginPlay→PrintString执行链，实际N+2节点；UI为N个Label加OverlayPanel根，实际N+1控件；Scene为N个独立根实体及Transform，无模型、纹理、材质、特效。请求构造和测试目标解析不计入prepare；Scene Helper则包含实际prepare_scene_edit内部的读取。各操作组顺序运行，历史长度不同，不可简单相减当作某个函数的独立耗时。

事务=每样本prepare+apply，先相加再求分位数。回读总计另含作者读取校验、展示解码、UI额外IR/CSS/控件树构建、Explorer/History查询；不含实际应用排队、完整布局、GPU或显示器上屏。UI额外build复用已解码文档，不人为再解析JSON。下表不能视作实际窗口帧时间。

## 毫秒级结果

|操作|对象数|事务P50 ms|事务P95 ms|回读总计P50 ms|
|---|---:|---:|---:|---:|
|蓝图改值|1|9.387|11.516|9.564|
|蓝图改值|100|17.801|21.083|18.212|
|蓝图改值|1000|71.224|75.584|74.271|
|UI字号|1|9.835|10.448|10.544|
|UI字号|100|70.417|72.729|84.007|
|UI字号|1000|656.881|666.016|784.712|
|UI Slot宽度|1|10.168|11.464|10.912|
|UI Slot宽度|100|80.511|84.911|94.317|
|UI Slot宽度|1000|779.756|818.656|914.645|
|Scene TRS直接语义入口|1|7.813|8.360|8.042|
|Scene TRS直接语义入口|100|20.069|21.550|23.397|
|Scene TRS直接语义入口|1000|134.613|202.138|167.451|
|Scene TRS编辑器Helper|1|7.826|9.126|8.092|
|Scene TRS编辑器Helper|100|23.082|24.719|26.421|
|Scene TRS编辑器Helper|1000|168.678|172.356|201.734|
|只改1实体，项目另有未修改1000实体Scene，直接入口|1|35.096|36.751|35.337|
|同上，Helper入口|1|35.232|38.055|35.513|

1000对象各阶段独立P50：蓝图Prepare59.650ms/Apply11.446ms；UI字号643.983/13.204ms；UI宽度678.740/97.235ms；Scene Helper122.503/46.022ms。不同阶段中位数不能直接求和当总中位数。

## 不含项目持久化的Adapter CPU对照

另每组2次预热、10次正式计时，仅调用整个领域adapter.apply_action，仍包括解码、领域校验、完整语义快照、正反Diff及编码。1000对象P50：蓝图改值55.390ms、UI字号588.389ms、UI宽度607.604ms、Scene TRS53.314ms。输出Diff数量分别为1、1、2、2。故只看Diff条数不能证明工作局部化，也不能把全部耗时归咎于磁盘。

## 详细样本定位（均值；嵌套行不可相加）

UI1000字号：adapter.apply_action592.406ms，其中两份ui.layout.snapshot408.634ms，两次Diff33.545+32.371ms。整个含回读/展示解码链路内validate_build共5次163.055ms、decode_layout共4次185.500ms（彼此包含，不能相加）。单独展示树build未埋入该validate_build函数计数。

UI1000宽度：两份snapshot410.559ms；history.clone76.999ms（详细样本位于顺序编辑后段，不等同于全部样本Apply中位数）。源码的ui.child_links是父节点完整children/Slot数组：修改一个Slot会产生父集合和子Slot两份变化，2条Diff也可能携带大量未变兄弟数据。此轮未统计序列化Diff字节数，不能把条数当成字节量。

Scene1000 Helper：整个事务及作者回读/展示解码链路，Scene decode46次、累计118.286ms；其中prepare_scene_edit121.242ms、adapter.apply_action49.470ms、两次validate_candidate_relations合计38.999ms，属于嵌套时间，不能重复相加。

跨文档对照：活跃文档始终1实体。增加未改的1000实体场景后，直接事务P50从7.813增至35.096ms。详细记录两次候选关系校验由0.313增至24.743ms；总差异还含项目状态/存储校验，不应全部归为关系检查。此例未加载任何模型或贴图。

普通标量路径仍有约8至9次原子文件写（具体与路径/对象复用有关），文件和父目录同步均保留。UI字号详细样本9次原子写6.718ms，只占整链路很小部分；小文档则主要表现为持久化固定成本。

## 功能检查与额外发现

Release三个测量程序均exit=0：204个正式事务样本、34个排除于分布的详细事务样本、170个Adapter样本；10组Undo/Redo/保存/重开字节一致性检查通过。这不是全仓回归数量。

初始化时发现原有正确性问题：已保存且Content字节未变的Blueprint/UI/Scene首次打开后，poll_external_changes报告ReloadAvailable；原样关闭重开后Unchanged。源头为trusted-policy初始化生成部分publication receipt，而initialize_from_publication先清空Content基线，再按部分receipt重建。夹具先记录首次打开状态再重新打开，只测稳定会话，没有接受外部修改或关闭保护；此问题应独立修复，不计为修改属性的耗时。

## 审查结论

领域层对局部修改构造全量语义/全量Diff、Project层复制/序列化整体状态并检查所有opt-in关系根、展示层收到回执后整份文档/控件树替换，共同放大了操作。蓝图/Scene的临时反馈补丁不能替代事务内核局部化；UI仍有busy/revision取消输入、set_document重建预览的路径。

下一步方案：共享ProjectSession事务内核，领域持有经验证的类型化状态，稳定ID索引和局部可逆Delta；精细化Slot/集合元素Delta而不复制整个父数组；结构共享和点变更集；带完整性证明的增量关系索引；消费现有ProjectCommandResult/ProjectChange::Semantic并分区更新界面，保留焦点和新草稿；当前Applied耐久语义不变，WAL/检查点分离另立协议。先做正式内存编辑与局部界面更新的亚毫秒目标，不以去掉fsync或先显示成功冒充达标。

尚未测macOS/Windows/Web实际窗口、完整帧时间、大量真实资源、长Undo历史、多领域混合项目。独立领域夹具每次只注册相关适配器，实际混合项目可能有额外关系检查。数据是重构前基线，不是性能提升结果。
