# V06a2.1 最终整合独立只读审阅

基线f33f4c28。Root final-source01的16个Rust文件与当前实际源SHA逐一一致；App5与Project5生产+1doc owner收据、原日志SHA也一致。23个源码/文档/锁文件的审阅快照与SHA见同名JSON/source目录。未改源、未跑Cargo/GPU；本代理之前自写read_admission基础代码明确单列，不能冒称自身代码另有fresh独立review。

**最终已知子集整合未发现未解决阻断。** 本证书不授整个sourceLoader、JSONheap、所有512MiB CPU/RSS或RT0–RT9完成。

## 逐项复核

- **none-compatibility**：OldProjectStoreProvider/open/Registry wrappers delegate sameimplementationNone; defaultunsupportedprovider None delegatesold; readhelperNone originalfsread; DB callback retainsunique topology/serde/validation, noformat/schema or64KiManifestcap change.

- **strict-open-result**：Somedefaultunsupported synchronousResult, no unadmitted errorFutureBox. DesktopSome ReadOnly andactualCtorhandle only; actualunboxedfuture sizeof+handle admitted beforeBoxpin. Invalidlocator remains originalauthorityerror; noProjectpermissions granted.

- **actual-handle-registry**：same_handle compares actualArcptr, nevercalleridentitystring. ExistingNone/foreignSession rejected ratherthanretagged; sameactualreuse preservesoneArcSession. Callback/check afterRegistry lockrelease; candidate budgetcallback beforeArcallocation; loserSession drop afterlock.

- **regular-finite-reader**：Some prepathregularcheck andUnixO_NONBLOCK open preventsFIFO wait beforeFDcheck; actualFDmetadata n/inputcap/checkedaddressspace/knownVec+controls beforetryreserve/exactinitializedread;1stackbytegrowthprobe andfinalmetadata/truncation checks. NoJSON/privateheapqualification inferred; Noneoriginalentry.

- **head-storage-authority**：PublisherSome retainsStorage.metadata/read_async path, originalsymlink/path/cancel authority, original64Ki beforeknownrawreserve, thencontextN andpostsize/parsevalidation. Desktopdirectimages usefiniteFD path, DBgenericManifest callback doesnotintroduceProjectdependency oralternatepublicationauthority.

- **quota-classification**：ProjectReadAdmission budget/overflow reachesStoreBudget/SessionBudget/ProjectBudget throughnestedCommit andpreciseRemote/Web mappings; UnavailableUnsupported. Genuinequota isnotRecoveryRequired; originalHead64Ki InputCap separatelyremains originalHeadpolicyRecoveryRequired. Failedreads cannot triggerrecovery/write/retag.

- **early-one-keeper**：ManagedCliAdmission createsstrictcache/scope beforeprovider/IO, atomicallyconsumestrueentry+C0 once, beforeconstructingreadadapterArc chargesactualLayout+Arc header. Earlyconsumedentry freeze followsgrow branch, no secondcover/authority orP+C0addition.

- **atomic-add-and-peak**：atomic_add_known holdsonekeeperreceipt mutex aroundcheckedadd+sameDomaincover, no snapshot-add race; retired consumedreceipt dropsoutsidelock. Same536870912domain/fixedcontrolonce, oldP cover maxexisting notshrunk, actualpeak preservedinSource/factory/ledger/report.

- **lifetime-holds**：Provider futurecapturesoneHandle; SessionreadAdmission lastfield, realSessionlaststrong lifetime assertion. Adapter retains samekeeper; cache/Scope/Inspection/Frozen/PhaseBase/Trace lastscope fields andouterManaged/failureowner unchangedhold. DirectpublicescapedArc/failureDrop callbacktails remainMissing.

- **scope-missing**：Onlyselectedknownprovider/future/rawVec layouts added; RegistryBTree/canonicalPath/platformroot, JSON/Catalog/session/journal/recovery/internalotherHead, Publicescape/Weak/JS/native/runtime/RSS unboundedremainexplicit. RendererManagedMissing list unchanged11.

## 实际证据与边界

- Project最终生产source完整lib186通过；之后只增强已有第一test的真实Sessionlaststrong保port断言，final02五Provider tests通过。不是将旧测试覆盖倒填到新生产源。
- App/cache34distinct CPU通过（新增5已包含），5ignored；对应日志SHA核对。原JobCLI生产与shader/sampling未变。
- Root DBworkspace9、Remote错误映射1、History持久化错误映射1 CPU通过；port模块此前9 CPU与wasm是自己实现责任的已验结果，本次不重跑。
- Root最终同源正式CLIbuild、fullAppwasm所有tests编译、featureoff三exit0。编译不是Web/Native实际运行证明；RootGPU门独立继续。
- 真正portquota拒绝精确BudgetExceeded/UnavailableUnsupported；原HEAD64Ki坏数据保原RecoveryRequired格式/政策路径，Root要求的区别已落实。Manifest大于64Ki合法输入没有新增cap。
- all11Missing仍在；JSON/Catalog/session/journal/descriptor、canonical/Registry私有增量、IO/allocator/native/JS/SDK/裸Arc/Weak/析构尾部没有填0或悄悄改Complete。原限额/权限/Revision/发布与恢复权威维持。

Root可继续原运行门、文档与同版提交。没有-source-edit/cargo/GPU由本审阅者执行，runtime复核另行原件后处理，不替代本证书的源/Owner范围。
