# V06a.1 cache/App owner 独立只读审阅

## 结论与身份

基线 `2c6190e3c7806b96f46492c52590a21d9c4ea5ae`；最终源码逐一对照Root `final-source-01.json`、App8文件handoff与cache sourceproof一致。审阅原件/SHA见同名JSON及 `independent-owner-review01-source/`。本代理只读cache/App与Root modelbridge接线，未编辑源、未运行Cargo/GPU。本代理先前自己实现的domain foundation单独标为原责任与原CPU证据，不冒充fresh independent reviewer。

**当前已知子集的准入、原子移交与真实Owner保活接线未发现未解决阻断。** 这不关闭完整SourceLoader或任何其他Missing，也不授整个512MiB CPUheap/RSS或RT0–RT9完成。

## 逐项复核

- **same-domain-control**：Actual domain Arc/state/Mutex control charged before construction; constructor keeper/cache/tree/vector controls precede allocation; only one domain. Fixed domaincontrol stayscharged, cover totalP subtracts it once; existing cache defaults/locks/manifests unchanged.

- **global-local-atomic**：Strict gate lookup ready/flight first; leader reserves temporary amount before local planning. Local/global cap failure precedes LRUcommit. Plans/scratch/retired entries declared before guards; failed witnesses drop outside locks. Successful actualcover precedes oldentries detach and producer execution.

- **same-key-once**：Ready/follower paths alias original entry/flight and do not charge anotherproducer; concurrency governed by same keeper gate, originallocalcaps/FIFO producer interest unchanged.

- **future-and-retirement**：Actual producer Future dropped before completion; conservative aggregate never refunds admitted histories on cancel/abandon/error/evict. Last cache/Scope caller controls lifetime. Strict candidate/payload/waiter/waker retirement outside cache/gate/keeper locks; barepayload/Weak/privateactor tails remainMissing.

- **capacity-and-order**：Resolved small-Vec minimumcapacity issue with max4or2n plus ReadyEntry, perflight/wholewake/flightscan types. Strict total(tick,key) unstable noheap sorter equals original stabletick over BTree key order; None path unchanged.

- **atomic-P-transfer**：Entry+realC0 consumed by same private cover; newreceiptmax(oldowned, P-fixedcontrol), global adds onlydifference, no refundgap/P+C0. Keeper historical upper remains conservative, successful oldDrop cannot refund twice.

- **actual-peak-and-smaller-caller**：Source/factory/inspection/render stats retain max(originaltypedP,domainactualpeak); smaller caller cap rejects preexisting scopepeak before mutation. None oldnumericgate retained; covers remainwithin536870912.

- **wrapper-fieldorder**：Frozen/Inspection hold sameScope last. PhaseBase and TraceRecipeInput finalScope fields keep charges after original/configured/prepared/plan payload fields. Derived/new constructors propagate sameScope; outerManagedCliAdmission lives afterslot/worker and RenderFailure finalfield holds afterjob/denoise.

- **failure-drain**：Render handler and retry_drain use originalJob/worker, no replay. Managedowner retained even afterInspection drop and emptydrain; no async completion inferred from directpublicfailureDrop. Unsettledjob/worker/callbacktails notgranted.

- **model-bridge-beforeallocation**：Old planner wrappers enter sameimplementation with no-op observer. Newcaller admission called before borrowedmeshlookup, projection/plan metadata and descriptor validation scratch. App passes base+unchangedtypedpeak to same scope; cancellation checked aftercallback; noProject/UI/toolsdependency or shader change.

## 已解决的具体审阅风险

- 小n Vec最低容量不是2n，已采用max(4,2n)并纳入candidate/victim/真实ReadyEntry退休Vec；Wake的perflight/whole/FlightArcscan也有分项界限。
- strict LRU候选按(tick,key)全序，不需要稳定排序heap scratch；原BTree遍历key次序下的stabletick结果一致，None路径保留原代码。
- PhaseBase original可能先于configured/prepared析构：最终两个typedwrapper均追加最后sameScope字段，保留到自己的实际字段退休，不新authority/heap。公开裸Arc的进一步逃逸仍Missing。
- Source已有scope但caller预算较小时，最终factory在更新scope/stats之前拒绝既有domainpeak超限；None不改变旧数值边界。

## 执行证据与精确边界

以下为owner/Root实际运行，审阅者核对原日志/源码身份；审阅者没有重跑。

- Cache最终47 CPU通过/0失败：domain10+原cache27+strict新10；日志 `cache-tests-02.log`。
- App最终managed6通过、affectedTrace17通过/0失败，其中2项重叠，不能合计成23unique；显式TMPDIR归Q/tmp。日志 `app-managed-cpu-final-04.log`、`app-trace-cpu-final-05.log`。
- Root modelbridge10 CPU通过/0失败，新增caller planning拒绝发生读取/投影之前；日志 `model-bridge-tests-02.log`。
- Root当前完整同源正式CLI build、wasm所有App tests编译与featureoff三命令均exit0，`build-results-01.json`。早先App52 CPU及31秒wasm发生在最后caller-cap/field-order改动前，未倒填成最终source通过。
- GPU只引用Root在本次审阅快照时已终态exit0/actual_one_test_pass的条目，列表见JSON；不把运行中状态当通过，不代替独立完整图像/门限检查。原mirror/历史/emissive/pendingcancel门由Root保持原阈值与原件。

## 仍开放的11项

- `NativeDriverAndExternalActors`
- `HistoricalCallbackAndSignalTails`
- `RegisteredLedgerExternalWeakAndOrdinaryDropTails`
- `LedgerOpenAndRetiringFrameLifetimes`
- `PipelineExternalOwnersRetirementAndEviction`
- `AdditionalDomainServicesAndScopedRegistryOwners`
- `WgpuOwnedWrapperAndCallbackStorage`
- `ReadbackNativeErrorStorage`
- `StatsResultCountAndRetainedLifetime`
- `HostCallbacksReportsAndFailureStorage`
- `SourceLoaderPhaseBeforeFactoryAdmission`

Provider/open/catalog/descriptor、barepayload/Weak/回调/worker/destructor尾及opaque SDK/private heap都没有由本基础片获得完整界限。这里的fixed金额和历史保守hold可能使多次失败/驱逐先耗尽同域cap；这是安全保守策略，不是提高原限额。公开泛用API保持其原authority与Missing，不用某一strict caller证明外推全部Platform/Heap。

Root可以继续完成同版其余原运行与文档门，然后整合提交；本审阅无源编辑或提交。完整RT0与RT0–RT9仍未完成。
