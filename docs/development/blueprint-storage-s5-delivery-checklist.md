# Blueprint 存储：推进至 S5 的交付清单

2026-11-01，用户明确授权继续直到 S5，**一个可验收功能阶段一次提交**。
继续遵守[实施计划](blueprint-storage-700-implementation-plan.md)的原性能／安全门，
不降低 600／700、长历史、恢复、精确 Saved、回收及真实输入要求，不做旧格式兼容。
业务细节仅在阻塞所属阶段时处理，阶段内不靠逐节点存储特判补过。

## 当前里程碑

| 阶段／功能 | 状态 | 提交／下一实际门 |
| --- | --- | --- |
| G1 通用费用与真实 SDK | 完成限定门 | `87c0a615`，Native／GUI／guest／保存新PID |
| P1/P2 不可变对象确认 | 完成 | `87a56099`，Native/IDB同源六项、N/M/故障/SDK/GUI |
| 通用领域正文／精确依赖事务 | 完成 | `61194171`，原v4 ResourceTopology，中立Native/Web/安全/新PID |
| G2 通用创建／正式 SDK 创建 | 限定阶段完成 | `e07d1fd3`；双SDK多callable、原失败副本、真实Web及同源GUI创建／Run4／未保存8／保存新PID续编均通过；原预算不变 |
| G3 当前顺序／附属根／PinShape | 当前根与PinShape限定阶段完成 | PinShape1／descriptor7、Native旧调用方／Chrome／完整格式门、新包真实SDK文件导入／Pin与wire历史／Value2／保存新PID通过；600/700长history与D联合继续 |
| G4 局部删除 | 限定阶段完成 | LocalNodeDelete1／descriptor8；Main Native／Chrome及600/700局部规模、新包真实SDK删除／完整历史／Run2／Saved／新PID／续编通过；正式长history待D联合 |
| S2 回显／连续输入 | Main输入及真实Mutex限定片完成；慢盘联合门未关闭 | r17与本轮三态/真实锁红绿/Main四项、默认新包SDK草稿取消/确认一次/Run3/Saved/新PID通过；真实系统IME／Writing P07／Web GUI未验；原声明profile整例FAIL单列 |
| S3-D 通用记录页骨干 | 隔离候选Native/Web各5项通过，未集成 | 完整验证资格与point/range分开，不信磁盘自报范围或root hash；尚未切换生产表示 |
| S3-D 领域映射／生产切换／恢复 | 生产联合候选实施，未集成Main | Ref5／完整context／Records／精确Saved／P原任务已联合；批量页/共享目录后正式100+12编辑warm通过，Saved105/tail111新PID仍resident拒绝，正复用已有cause候选保完整actualrecords；600/700/1000操作/两CP仍未关门 |
| S3-P 余下联合门 | 待S2接口 | 真背压、失败保作者、关闭与Unknown，保原队列／原任务 |
| S4 保护来源／回收 | 隔离候选关键门已验，Main尚未集成 | 25role/Native/Storage原收据保原标签；r12 WebGC六项含literal第二window及Native普通重开新PID实际通过；完整joint与空间门继续，不回收用户项目 |
| S5 同候选最终交付 | 未开始 | 原固定负载、两SDK正式创建、故障／GC后恢复、性能／空间／真实GUI联合验收 |

## 执行与证据规则

- 主工作区 `/Volumes/App/worktrees/3dc9/Cell` 的阶段提交保持独立；并行源码工作只在
  独立 worktree，完整阶段接入前复核 patch、源基线和受影响调用方。未集成 WIP 不算交付。
- Cargo 由一个独立测试协调者串行调度；编译／运行窗口明确冻结实际读源码，前后摘要
  校验。结果先保留退出码与实际测试数，再写磁盘收据，环境中断不得推断通过。
- 不把新Provider或同进程reconnect称为新OS进程；Native／真实IDB／GUI／视觉／性能
  分别报告。性能计时期间暂停竞争性构建。
- 仅因新源码、真实错误或未解风险追加门；不无故重复已证明且未受影响的旧矩阵。
- 本机生成物、日志、QA项目与构建缓存均在 `/Volumes/App/codex`；需要版本控制的
  小证据进入 `docs/evidence`，二进制、缓存和完整项目不提交。
- S4只对隔离QA项目演练，用户原项目清理需要明确具体计划；Weak、TTL、心跳或窗口
  关闭不能证明没有读者，未覆盖强根不允许 sweep。
- 不在阶段提交后结束整体推进；继续下一依赖阶段，直到 S5 通过，或确有外部条件
  使工作无法推进。阶段完成以源码和实际收据为准，不按子项数量折算百分比。
