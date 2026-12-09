# ADR-0040：目录三层持久根与正式创建命令

- 状态：Accepted，接续用户于2026-10-28授权的P3-R4B首片。
- 日期：2026-10-28
- 范围：R4B1，目录三来源、CreateFolder、原Undo/Redo、保存与冷恢复。

## 背景

R4A已提交`5352f371`。目录唯一作者值为`ProjectResourceState.folders`，原初始化
从标准目录与资产父路径补集合；Catalog、Content物理目录及Explorer缓存均不能恢复
用户创建的空目录。已有CreateFolder Command和资源规则，但reference尚无目录effect。
本片沿[正常项目矩阵](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p3-r4-capability-matrix.md)接入，
不建立另一作者、History或文件写入器。GUI、属性面板与渲染验收后置，Preview不动。

## 唯一作者与三种来源

保留原作者集合，新增typed canonical Folders对象。Author对应当前已确认目录；
SelectedSaved是可被UndoSave/RedoSave改变的逻辑保存选择；Published来自实际
PublishedCommit。StateRoot和原结果snapshot、WAL/CP、保存proof均携准确目录引用。
UndoSave不改作者目录或撤回物理发布；查询显式绑定原project、PR、cursor、source和token。
目录查询只代表folders，不冒充完整历史Catalog/资源布局或Saved Explorer。

v1使用完整严格排序且唯一的路径向量，不在反序列化时静默去重。上限为2048目录
（包含标准目录）、总路径UTF-8字节1MiB、单路径1024字节、深度512；目录Role编码
上限8MiB涵盖JSON转义。沿用原名称最多255字节与AssetPath规则，先创建父目录再创建
子目录，不自动补用户指定的缺失祖先。该深度/集合界覆盖旧合法双owner路径的seed，
不是P4分页容量或复杂度承诺。clone、编码、Diff、闭包、重放及查询沿原有限预算计费。

旧合法None映射限本分支早期reference对象，按其原Catalog与标准目录推导seed，不声称能恢复未编码的用户空目录。
旧seed的查询计算token但不写原项目，explicit_root=false且给出原seed Catalog token；
explicit_root=true只表示显式根，不能推断已经耐久。新初始化及首次目录演化写显式根；
任何引用旧seed的effect都须将真实字节纳入原ObjectBatch和声明，不能把计算出的ref
当作已读CAS。已显式的后继state/CP/Save不得退为None。保原VERSION，旧reader在安装
前拒绝未知字段/effect；不承诺旧reader读取新目录能力，不另设旁路格式。

## 创建、历史与确定性

正式CreateFolder复用原父位置、名称、冲突和完整正反Diff规则；从旧事务包装抽出共用
纯候选函数，旧包装保其时间策略，reference目录effect不改Catalog时间或其它metadata。
冷开用同纯函数重建候选，不能读新时钟或事后删掉Catalog时间操作来制造相等。

Folders effect绑定原Single request、真实before/after根、正反Diff、权限及原逻辑History ID。
接受一次原Command/Transaction，保原CID/终态/ordinal与HistoryAdmission；prepare取消、
拒绝与预算不足不安装部分目录。Undo/Redo用原SetFolder和当前权限，不另建目录撤销栈。
实际CAS存在、长度、hash及typed decode验证后才能登记verified闭包，不能只重编码引用。

## 保存及尾部

SaveAll选择冻结N的目录，并与原owner/Settings选择组合；仅目录dirty、owner K空时也
必须真实发布。Settings与Document scope不隐式发布目录，原scope来源、全项目前缀与
fully_published分别验证。Settings-only遇dirty目录时保持原全项目前缀，不能因正文clean
宣称整个项目已保存。保存目录沿原project.view与project.domain.commit当前授权。

物理发布N、已接受作者M与logical选择各自保留。Checkpoint按原N→Save→M历史插入，
Preserve不新增checkpoint；原Entry ID/creator CID/顺序、redo分支与原plan恢复合同不变。
目录独立选择边和冻结时间进入原SaveCompletion与witness，不把它借写到Settings选择。

## 冷恢复的有限堆容器边界

真实Chrome混合BP/Settings/目录保存后冷开出现越界，静态frame与单点因果试验支持
debug wasm同步嵌套poll的线性栈布局风险。
原候选栈指针初值1MiB，多层Provider/Session/load/history poll存在较大的固定frame；
不能用外层Future的8KiB布局推断实际调用栈。诊断中捕获future的局部变量还会扩大上层
frame，因此原候选和诊断候选的source/wasm hash及静态frame单独登记，不能跨hash
解释故障地址，也不将静态减量称为动态峰值测量。

共享`state()`仅增加一个有预算的Future堆容器边界：同步generic factory在调用前求
实际Future与PinBox大小，合计不超过32KiB；先扣原cold Budget的work、stage、resident，
全部成功后才构造Future并分配Box。后轴失败不退还前轴费用，不重置原作业预算。
所有平台同路径，原参数、实际CAS读取、校验、结果和格式不变，不提高stack/timeout。
这项修正后，本片实际mixed cold-open及清诊断复验通过；原故障确切指令和动态SP峰值
未独立测量，不声称穷尽全部合法深度或所有浏览器栈容量。

## 接入和退出边界

Native/Web Port薄转同Core查询与Command。Host在原来源guard和当前read授权下交付；写需求中的project.view仅接受当前项目
精确scope，仍受原writer、operation与scope祖先门约束，不接受任意子scope冒充，
CLI普通project folders只降低到同typed query；命名saved读取SelectedSaved，Published
通过显式source请求。只启用真实CreateFolder producer，normal_project_ready仍为false。

Rename/Move/Delete/Restore、tombstone、含资产子树、稳定FolderId、多owner和依赖未在
本片开放；标准目录未来改名/删除政策须在对应片明确。Create的Undo不代表通用删除已接入。
R4B2/B3及其它R4阶段继续按矩阵推进。

本片需要Native真实文件、必要真实Chrome IDB、CLI实际创建/查询/保存/关闭冷开，及
freeze N/tail M、scope隔离、实际缺坏材料拒绝/还原正控。未受影响的R4A/R3证据按影响
复用，源码、编译、测试与实际运行分别登记；最终结果见[阶段记录](https://github.com/wxohyer/cell/blob/92fdd4a8417a2a6cf4fa816f6df1a68f6a500772/docs/development/large-document-p2-p3-progress.md)。
