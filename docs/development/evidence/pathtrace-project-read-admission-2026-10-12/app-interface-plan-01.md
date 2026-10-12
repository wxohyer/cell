# V06a2.1 App samekeeper接口方案

基线f33f4c28。只编辑指定CLI/JobCLI与对应tests、CLI文档；resource_cache仅新增Scope原子追加方法及对应tests，不动producer/LRU/retirement路径。

1. `ManagedCacheScope::atomic_add_known(bytes)`：在同一keeper receipt mutex内读取其真实amount，checked_add，再调用同域cover替换；任何失败旧receipt/peak/active完整保留；退役consumed witness在锁外drop。不用snapshot+add；不建立第二ledger或新permission。
2. `ManagedCliAdmission::new`在首次App owner/IO前创建原512MiB domain，原H/report/typedcontrols reserve；严格cache与keeper一并前置，真实entry+C0 atomic cover成功后entry consumed。cache强owner与最后scope字段保留；freeze复用原cache并走既有consumed entry分支，不二次merge。
3. privateProjectReadAdapter只持sameScope，实现Project窄readonly数值port。actualArc/header Layout在Arcnew之前由atomic_add_known计费；Project handle若只是Arc/Rc alias不另创建authority。provider registry控制需要Project pure witness/预算构造入口，不能App猜private字段或构造后补费。
4. freshstrictReadonly Provider通过Some(handle)走唯一现open/recovery/permission/format实现。每次已知Native raw读取N/Vec/helper已知金额逐次atomic追加，不inputlen冒充JSON heap、不unknown0；Session/openfuture实际持handle，同keeper域身份不被旧None/foreignSession伪复用。
5. Factory P若先前保守Scope历史grant更大继续取max，不P+C0、不refundgap。Inspection/Trace/cache/Session/failedOwner强持samekeeper。原8MiB/64MiB/256KiB、512MiB、作者/采样/质量与11Missing保持；JSON/catalog/descriptor/WebJS/bareArc/async尾部仍Missing。

测试仅CPU：atomic并发/overflow/quota失败无变；构造早期费用与entry消费；真实savedReadonly source samekeeper/providerhold；原bounds/no mutation/failure持有。Cargo --locked --offline串行，TMPDIR与日志Q/v06a21；GPU/Native/commit归Root。
